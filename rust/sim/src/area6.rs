//! Core pp.73-74, 155, 181-182 (E22/E23), 197 (E31). Keep one impact per
//! attack. Occupancy and direction use the phase snapshot, damage uses live armour.
use crate::armour6::{HitClass, Source};
use crate::combat::{roll_on, ARMS_REVERSED};
use crate::hex::{Board, Coord};
use crate::los::{self, Arc};
use crate::mech::{Mech, WeaponType, LOC_CT, LOC_LA, LOC_LL, LOC_RA, LOC_RL};
use crate::rng::Rng;

/// Set once per bot process. BOT_ARTILLERY=0 refuses artillery designs, as release 0.1.4 did.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::mek_groups::on("BOT_ARTILLERY"))
}

pub const fn cannon(w: WeaponType) -> bool {
    matches!(w, WeaponType::ThumperCannon | WeaponType::SniperCannon | WeaponType::LongTomCannon)
}

pub fn armed(m: &Mech) -> bool {
    m.weapons[..m.num_weapons as usize].iter().any(|w| cannon(w.wtype))
}

pub fn on_board(ms:&[Mech]) -> bool {
    ms.iter().any(armed)
}

/// Saved at launch, including turret facing and reversed arms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launch {
    pub origin: Coord,
    pub facing: u8,
    pub twist: i8,
    pub loc: usize,
    pub rear: bool,
}

impl Launch {
    pub fn new(m: &Mech, w: usize, posture: i8) -> Self {
        let gun = &m.weapons[w];
        let flip = posture == ARMS_REVERSED && m.can_reverse_arms();
        let reversed = flip && matches!(gun.loc as usize, LOC_LA | LOC_RA);
        if crate::mek_turrets::mounted(m, w) {
            return Self { origin: m.pos, facing: crate::mek_turrets::weapon_facing(m, w, posture), loc: LOC_CT, rear: false, twist: 0 };
        }
        let (facing, loc) = if m.is_tripod() && m.is_leg(gun.loc as usize) {
            ((m.facing + match gun.loc as usize { LOC_LL => 4, LOC_RL => 2, _ => 0 }) % 6, LOC_LL)
        } else if m.is_quad() {
            (crate::quad6::weapon_facing(m, w, posture), crate::quad6::arc_location(m, gun))
        } else {
            (m.facing, gun.loc as usize)
        };
        Self { origin: m.pos, facing, loc, rear: reversed || gun.rear_mounted,
            twist: if m.prone || m.is_quad() || posture == ARMS_REVERSED { 0 } else { m.twist_limit(posture) } }
    }

    pub fn covers(self, hex: Coord) -> bool {
        hex != self.origin && los::weapon_in_arc(self.origin, self.facing, self.twist, self.loc, self.rear, hex)
    }

    /// Core p.182. Test every step, not just the endpoint. Direction zero is north.
    pub fn scatter(self, mut hex: Coord, margin: i32, dir: u8, distant: bool) -> Coord {
        let steps = if distant { margin } else { (margin + 1) / 2 };
        for _ in 0..steps {
            let next = hex.neighbor(dir);
            if !self.covers(next) { break; }
            hex = next;
        }
        hex
    }

    pub fn impact(self, aim: Coord, margin: i32, distant: bool, rng: &mut Rng) -> Coord {
        if margin <= 0 { aim } else { self.scatter(aim, margin, rng.d6() - 1, distant) }
    }
}

/// A building or a wall stands in this hex. A bridge has no inside: what is on it and under it counts by its level.
fn walled(board: &Board, c: Coord) -> bool {
    board.has_bld() && board.bld(c).class != 0 && board.bld(c).kind != crate::bld6::BRIDGE
}

/// The unit stands on a roof, which is where a shell aimed at it bursts.
pub fn on_roof(board: &Board, m: &Mech) -> bool {
    walled(board, m.pos) && crate::bld6::place(m).1 == crate::bld6::ROOF
}

/// Hit rolls are collected before any handler scatters. Keep the actual last
/// hexside from the declaration, independent of the eventual occupant.
#[derive(Clone, Copy)]
pub(crate) struct Shell {
    launch: Launch,
    pub(crate) aim: Coord,
    margin: i32,
    incoming: Option<Coord>,
    grid: bool,
    roof: bool,
}

impl Shell {
    pub fn unit(board:&Board, a:&Mech, w:usize, twist:i8, t:&Mech, margin:i32) -> Self {
        Self { launch:Launch::new(a,w,twist), aim:t.pos, margin,
               incoming:los::chosen_side(board,a,t), grid:false, roof:on_roof(board,t) }
    }

    pub fn grid(board:&Board, a:&Mech, h:&crate::fire_smoke::HexAttack, margin:i32) -> Self {
        let mut incoming = None;
        let side = if h.x6().kind == crate::bldfire6::AT_GROUND { board.hex_side(a,h.hex) } else { 2 - u8::from(crate::bldfire6::left_side(board,a,h.hex)) };
        crate::hex::sight_line(a.pos,h.hex,|step| {
            if let Some(alt)=step.alt {
                incoming=match side {1=>Some(step.primary),2=>Some(alt),_=>None};
            }
            true
        });
        Self {launch:Launch::new(a,h.w_idx,h.twist), aim:h.hex, margin, incoming, grid:true, roof:false}
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resolve(self,board:&Board,before:&[Mech],units:&mut [Mech],shooter:usize,mount:usize,
                   covered:Option<usize>,ledger:&mut crate::bldfire6::Ledger,rng:&mut Rng) -> Coord {
        if apollo(&before[shooter], mount) {
            let rack = before[shooter].weapons[mount].wtype.spec().cluster_rack;
            saturation(self.aim, rack, i32::from(rng.roll_2d6())).resolve(
                board,before,units,shooter,self.launch.origin,None,ledger,rng);
            return self.aim;
        }
        let center=self.launch.impact(self.aim,self.margin,false,rng);
        crate::mines6::clear(board,center,rng);
        crate::artillery_log::impact(shooter,mount,if self.grid {"grid"} else {"unit"},self.aim,Some(center));
        let line=if self.aim==center && crate::move_rules::on(crate::move_rules::BORDER_HIT_ZONE) {
            self.incoming
        } else {None};
        Blast { roof: self.roof && self.aim==center, ..Blast::shell(center,before[shooter].weapons[mount].wtype) }.apply(
            board,before,units,shooter,self.launch.origin,None,covered,Source::Cannon,line,ledger,rng);
        center
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Blast {
    pub center: Coord,
    pub damage: u8,
    pub ring: u8,
    /// Aimed at a unit on the roof of the building in the struck hex (Core p.136).
    pub roof: bool,
}

impl Blast {
    pub fn shell(center: Coord, w: WeaponType) -> Self {
        Self { center, damage: w.spec().damage, ring: if w == WeaponType::LongTomCannon { 10 } else { 0 }, roof: false }
    }

    /// Core p.181. A lower hex needs the Mek's LOS level in the band.
    /// These weapons have no second ring, hence no intervening cover test.
    pub fn points(self, board: &Board, m: &Mech) -> u8 {
        if !m.alive || !board.in_bounds(self.center) || !board.in_bounds(m.pos) { return 0; }
        let points = match self.center.distance(m.pos) {
            0 => self.damage,
            1 => self.ring,
            _ => 0,
        };
        if points == 0 { return 0; }
        let air = crate::charge_dfa::air_level(board, m);
        let stand = crate::bld6::place(m).1;
        // pp.135-136: in the struck hex the blast reaches either the units inside the building or those on its roof.
        if m.pos == self.center && walled(board, m.pos) {
            let up = air.is_some() || stand == crate::bld6::ROOF;
            return if up == self.roof { points } else { 0 };
        }
        if air.is_none() && crate::table6::submerged(board, m) { return 0; }
        let base = i32::from(board.get(self.center).elevation);
        let floor = i32::from(air.unwrap_or_else(|| crate::bld6::floor_at(board, m.pos, stand)));
        let level = if floor < base { floor + i32::from(m.height_levels()) } else { floor };
        if (base..=base + 1).contains(&level) { points } else { 0 }
    }

    /// The buildings, walls and bridges that take damage, and how much (pp.135, 181): all of it, wherever a part of one is on a level that
    /// the blast reaches.
    pub fn structures(self, board: &Board) -> Vec<(Coord, u8)> {
        if !board.has_bld() || !board.in_bounds(self.center) { return vec![]; }
        let base = i32::from(board.get(self.center).elevation);
        std::iter::once((self.center, self.damage)).chain((0..6).map(|dir| (self.center.neighbor(dir), self.ring))).filter(|&(c, points)| {
            if points == 0 || !board.in_bounds(c) || board.bld(c).class == 0 { return false; }
            let (ground, b) = (i32::from(board.get(c).elevation), board.bld(c));
            let (foot, top) = if b.kind == crate::bld6::BRIDGE { (ground + i32::from(b.deck), ground + i32::from(b.deck)) } else { (ground, ground + i32::from(b.levels)) };
            c == self.center || foot <= base + 1 && top >= base
        }).collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resolve(self, board: &Board, before: &[Mech], units: &mut [Mech], shooter: usize,
                   from: Coord, except: Option<usize>, ledger: &mut crate::bldfire6::Ledger, rng: &mut Rng) {
        self.apply(board, before, units, shooter, from, except, None, Source::Area, None, ledger, rng);
    }

    #[allow(clippy::too_many_arguments)]
    fn apply(self, board: &Board, before: &[Mech], units: &mut [Mech], shooter: usize, from: Coord,
             except: Option<usize>, covered: Option<usize>, source: Source, incoming: Option<Coord>, ledger: &mut crate::bldfire6::Ledger, rng: &mut Rng) {
        for (c, points) in self.structures(board) { ledger.add(shooter, c, points.into()); }
        // MegaMek Coords.allAtDistance(1) starts NW then goes clockwise.
        // Break stacking ties by stable identity, never by the order in a policy view.
        let mut victims = Vec::new();
        for (i,m) in before.iter().enumerate() {
            let points = self.points(board, m);
            if Some(i) == except || points == 0 { continue; }
            let rank = if m.pos == self.center { 0 } else { 1 + (self.center.direction_to(m.pos) + 1) % 6 };
            victims.push((rank, m.id, i, points));
        }
        victims.sort_unstable();
        for (_, _, i, points) in victims {
            let m = &before[i];
            let origin = if m.pos == self.center { from } else { self.center };
            let arc = if m.pos == self.center && incoming.is_some() {
                los::relative_arc(m.pos,m.facing,incoming.unwrap())
            } else if origin == m.pos { Arc::Front } else { los::hit_arc(m.pos, m.facing, origin) };
            let water = !crate::charge_dfa::airborne(m) && m.water_cover(board.get(m.pos).water);
            let cover = water || covered == Some(i) && self.center == m.pos;
            damage(board, units, shooter, i, points, arc, source, cover, rng);
        }
    }
}

pub(crate) fn damage(board: &Board, units: &mut [Mech], shooter: usize, i: usize, mut points: u8,
                     arc: Arc, source: Source, cover: bool, rng: &mut Rng) {
    let enemy = units.get(shooter).is_some_and(|a|a.team != units[i].team);
    let target = &mut units[i];
    let start = target.damage_taken_this_phase;
    while points > 0 {
        let group = if matches!(source, Source::Area | Source::Cannon) { points.min(5) } else { points };
        let (loc, rear, tac) = roll_on(board, target, arc, rng);
        crate::melee6::external_hit(board, target, loc, rear, u32::from(group), HitClass::of(source), tac, cover, false, rng);
        points -= group;
    }
    let dealt = target.damage_taken_this_phase.saturating_sub(start) as u32;
    crate::artillery_log::loss(units,shooter,i,dealt);
    if enemy {
        units[shooter].total_damage_dealt = units[shooter].total_damage_dealt.saturating_add(dealt);
    }
}

pub fn apollo(m: &Mech, w: usize) -> bool {
    let gun = m.weapons[w];
    gun.has_apollo && gun.wtype.spec().is_mrm
}

/// Core p.197: one cluster result, no MRM penalty, normal rounding.
/// An intercepted roll below two destroys every missile (p.206).
pub fn saturation(center: Coord, rack: u8, modified_roll: i32) -> Blast {
    let hits = if modified_roll < 2 { 0 } else { crate::mech::cluster_hits(rack, modified_roll) };
    Blast { center, damage: (hits + 1) / 3, ring: 0, roof: false }
}

/// A planning constraint, never a damage filter. Include the shooter even
/// when the planner is pricing a hypothetical move away from its old hex.
pub fn safe(board: &Board, units: &[Mech], shooter: usize, a: &Mech, target: Coord, w: WeaponType) -> bool {
    if !cannon(w) { return true; }
    let blast = Blast::shell(target, w);
    blast.points(board, a) == 0 && !units.iter().enumerate().any(|(i, m)|
        i != shooter && m.team == a.team && blast.points(board, m) != 0)
        && !board.bystanders.iter().any(|e| e.struck(board, units, a.team, blast).any(|(friend, loss)| friend && loss > 0.))
}

/// Last check for plans assembled from cached pair scores. Never call on
/// accepted declarations: a player's explicit shot may risk friendly damage.
pub fn bot_proposal(board: &Board, units: &[Mech], d: crate::combat::WeaponDeclaration)
    -> crate::combat::WeaponDeclaration {
    let a = &units[d.attacker_idx];
    if !armed(a) { return d; }
    let mut drop = 0u32;
    let mut selected = d.weapon_mask | d.secondary_weapon_mask;
    while selected != 0 {
        let w = selected.trailing_zeros() as usize;
        selected &= selected - 1;
        if w >= a.num_weapons as usize { continue; }
        let wt = a.weapons[w].wtype;
        if !cannon(wt) { continue; }
        let t = if d.weapon_mask >> w & 1 == 1 { Some(d.target_idx) } else { d.secondary_for(w) };
        if t.and_then(|i| units.get(i)).is_some_and(|t| !safe(board, units, d.attacker_idx, a, t.pos, wt)) {
            drop |= 1 << w;
        }
    }
    if drop == 0 { d } else { crate::spotter_plan::withdraw_weapons(d, drop) }
}

pub fn ambiguous(m: &Mech, w: usize) -> bool {
    cannon(m.weapons[w].wtype) && (0..m.num_ammo as usize)
        .filter(|&k| crate::fire6::bin_feeds(m,w,k)).nth(1).is_some()
}
