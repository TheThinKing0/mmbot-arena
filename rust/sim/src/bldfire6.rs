//! Ranged attacks on structures and the damage they take as cover (Core pp.66, 73, 135-136).
use std::borrow::Cow;

use crate::bld6::{self, BRIDGE, CIVILIAN, STRUCTURE};
use crate::bldsight6::Cover;
use crate::fire6::{self, HexShot};
use crate::fire_smoke::HexAttack;
use crate::hex::{Board, Coord};
use crate::mech::{HeatDice, Mech, WeaponSpec, WeaponType, LOC_LA, LOC_LL, LOC_RA, LOC_RL};
use crate::rng::Rng;
use crate::x6::HexAttackX6;

/// `HexAttackX6::kind`.
pub const AT_GROUND: u8 = 0;
pub const AT_BUILDING: u8 = 1;
pub const AT_BRIDGE: u8 = 2;

/// Target number of an attack that hits by itself; modifiers added later do not matter.
const AUTOMATIC: i32 = -40;

/// How a structure in this hex is attacked, `None` without one.
pub fn target_kind(board: &Board, hex: Coord) -> Option<u8> {
    if !board.has_bld() || !board.in_bounds(hex) {
        return None;
    }
    let b = board.bld(hex);
    match (b.class, b.kind) {
        (0, _) => None,
        (_, BRIDGE) => Some(AT_BRIDGE),
        _ => Some(AT_BUILDING),
    }
}

/// A weapon that can hurt a structure, or heat it (p.136).
pub fn may_attack(w: WeaponType) -> bool {
    let s = w.spec();
    crate::narc6::is_launcher(w) || (s.damage > 0 || s.target_heat > 0 || s.heat_dice != HeatDice::None) && !w.is_tag()
}

/// Core p.56. Same wrapping 64-bit mix as CoreBuildingAttacks.isLeftOfBorder.
pub(crate) fn left_side(board: &Board, att: &Mech, hex: Coord) -> bool {
    let (turn_seed, board_id) = board.structures_of().and_then(|x| x.sight).unwrap_or_default();
    border_left(turn_seed, i32::from(att.id), board_id, hex)
}

pub fn border_left(turn_seed: i32, attacker: i32, board_id: i32, hex: Coord) -> bool {
    let mut mix = 0u64;
    for part in [turn_seed, attacker, board_id, hex.x.into(), hex.y.into()] {
        mix = mix.wrapping_add(part as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix = (mix ^ mix >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mix = (mix ^ mix >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        mix ^= mix >> 31;
    }
    mix & 1 == 0
}

/// The bin that the shot names, `BIN_AUTO` for none.
fn bin_of(m: &Mech, w: usize, x: &HexAttackX6) -> u8 {
    HexShot::declared(m, w, x.bin, x.shots).bin
}

/// The unit as the shot `x` has it: with no other munition than that of the bin it draws from.
fn shooter<'a>(m: &'a Mech, w: usize, x: &HexAttackX6) -> Cow<'a, Mech> {
    if !fire6::special(m) || fire6::munitions(m, w).len() < 2 {
        return Cow::Borrowed(m);
    }
    Cow::Owned(fire6::with_munition(m, w, fire6::munition(m, w, bin_of(m, w, x))))
}

/// The weapon's row for the shot `x`: its munition, the level of a Bombast laser, a charged capacitor. `None`: no such shot.
pub fn shot_row(m: &Mech, w: usize, x: &HexAttackX6) -> Option<WeaponSpec> {
    if x.level > 3 || x.level != 0 && !crate::special6::bombast(m, w)
        && !(crate::mek_group_d::pulses(m, w) && x.level <= crate::mek_group_d::PULSES) || x.shots > full_rate(m, w, x) {
        return None;
    }
    let bin = bin_of(m, w, x);
    if x.bin != 0 && (usize::from(bin) >= m.num_ammo as usize || !fire6::bin_feeds(m, w, bin.into())) {
        return None;
    }
    let mut s = fire6::altered(m, w, bin).map_or_else(|| crate::special6::declared(m, w, x.level), |s| s.spec);
    let more = crate::special6::extra(m, w, x.level);
    if more != 0 {
        s.damage += more;
        s.damage_by_bracket.iter_mut().for_each(|d| *d += more);
    }
    Some(s)
}

fn full_rate(m: &Mech, w: usize, x: &HexAttackX6) -> u8 {
    if crate::ac6::rotary(m, w) {
        return HexShot::declared(m, w, x.bin, 0).shots.max(1);
    }
    crate::combat::rapid_fire_shots(m, w, false)
}

/// Shots of one attack: the rate it names, else the weapon's full rate. The guns of an array fire together.
pub fn rate(m: &Mech, w: usize, x: &HexAttackX6) -> u8 {
    let full = full_rate(m, w, x);
    if x.shots == 0 || crate::table6::is_array(m.weapons[w].wtype) { full } else { x.shots.min(full) }
}

/// Damage of a hit by the shot `x` at this distance (p.135).
pub fn hit_points(m: &Mech, w: usize, x: &HexAttackX6, dist: i32) -> u32 {
    shot_row(m, w, x).map_or(0, |s| full_damage(&s, m.weapons[w].wtype, dist, rate(m, w, x)))
}

/// `to_hit_shot` for a shot that names nothing.
pub fn to_hit(board: &Board, att: &Mech, w: usize, hex: Coord, twist: i8, secondary: bool) -> Option<i32> {
    to_hit_shot(board, att, w, hex, twist, secondary, &HexAttackX6::default())
}

/// pp.56, 64, 135: the structure is an immobile target without terrain of its own; from an adjacent hex every attack hits. The
/// level of a Bombast laser is counted.
pub fn to_hit_shot(board: &Board, att: &Mech, w: usize, hex: Coord, twist: i8, secondary: bool, x: &HexAttackX6) -> Option<i32> {
    shot_in(&[], board, att, w, hex, twist, secondary, x)
}

pub(crate) fn shot_in(units: &[Mech], board: &Board, att: &Mech, w: usize, hex: Coord, twist: i8, secondary: bool, x: &HexAttackX6) -> Option<i32> {
    target_kind(board, hex)?;
    let wt = att.weapons[w].wtype;
    if (hex == att.pos && wt != WeaponType::MPod) || !may_attack(wt) { return None; }
    let row = shot_row(att, w, x)?;
    // Only explosive pods deal damage directly (pp.188, 193).
    if crate::narc6::is_launcher(wt) && row.damage == 0 { return None; }
    let los = if hex == att.pos {
        crate::los::LosResult { has_los: true, ..Default::default() }
    } else {
        crate::los::structure_los(board, att, hex, left_side(board, att, hex))
    };
    let firer = shooter(att, w, x);
    // p.70: a shot that names a spotter is indirect, and only a weapon without a line of its own may be.
    let spot = (x.spotter != 0).then_some(i32::from(x.spot_mod));
    if los.has_los == spot.is_some() || spot.is_some() && !fire6::may_fire_indirectly(&firer, w) {
        return None;
    }
    let mut t = crate::fire_smoke::stand_in(att, hex);
    t.x6_mut().stand = STRUCTURE; // its highest level is what is shot at
    let mut pair = crate::ecm6::own(att);
    if spot.is_none() && board.switches.on(crate::equipment_switches::C3) && crate::c3net6::linked(att) {
        let mut target = t;
        target.id = u8::MAX;
        pair.0 |= crate::c3net6::sightings(board, units, att, &target);
    }
    let shoot = || {
        let tn = crate::combat::weapon_to_hit_precomputed(board, &firer, &t, w, twist, secondary, los, spot, pair)?.0;
        Some(tn + crate::special6::level_mod(att, w, x.level)).filter(|&tn| tn <= 12 || crate::attack_rules::no_cap())
    };
    if att.pos.distance(hex) == 1 { crate::attack_rules::uncapped(shoot).map(|_| AUTOMATIC) } else { shoot() }
}

/// pp.62, 70: what the friendly unit `s` adds as the spotter of the structure in `hex` for unit `a`, its own attacks left out. `None`:
/// it may not spot. A unit that hit with TAG spots that target and no other.
pub fn spotter_mod(board: &Board, mechs: &[Mech], a: usize, s: usize, hex: Coord) -> Option<i32> {
    let (att, m) = (&mechs[a], mechs.get(s)?);
    if s == a || !m.alive || m.walk_on != 0 || m.team != att.team || m.ally && !att.ally || m.shutdown || m.pilot_unconscious || m.charge.is_some()
        || m.tagged.is_some() || m.pos == hex || crate::narc6::carries(m, crate::narc6::HAYWIRE) || target_kind(board, hex).is_none() {
        return None;
    }
    let los = crate::los::structure_los(board, m, hex, left_side(board, m, hex));
    if !los.has_los {
        return None;
    }
    let mut t = crate::fire_smoke::stand_in(att, hex);
    t.x6_mut().stand = STRUCTURE;
    Some(m.spotter_move_mod() + los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover)
        - crate::probe::spotter_relief(board, att, m, &t))
}

/// The modifier of `spotter_mod` in each attack that names a spotter, +1 for one that attacks as well (p.70; p.203).
pub fn note_spotters(board: &Board, mechs: &[Mech], attacks: &mut [HexAttack], attacking: impl Fn(usize) -> bool) {
    for a in attacks.iter_mut().filter(|a| a.x6().spotter != 0) {
        let s = usize::from(a.x6().spotter) - 1;
        if let Some(cost) = spotter_mod(board, mechs, a.attacker, s, a.hex) {
            a.x6_mut().spot_mod = (cost + i32::from(attacking(s) && !crate::equipment_rules::console_active(&mechs[s]))) as i8;
        }
    }
}

/// The target number of any attack on a hex. That of a structure has the level of a Bombast laser in it, that of a hex has not.
pub fn attack_to_hit(board: &Board, att: &Mech, a: &HexAttack) -> Option<i32> {
    attack_in(&[], board, att, a)
}

pub(crate) fn attack_in(units: &[Mech], board: &Board, att: &Mech, a: &HexAttack) -> Option<i32> {
    let kind = a.x6().kind;
    if kind == AT_GROUND && !(board.has_bld() && crate::bldburn6::owns_hex(board, a.hex)) {
        return crate::fire_smoke::hex_to_hit_in(board, units, att, a.w_idx, a.hex, a.twist, a.secondary);
    }
    // p.136: where a structure stands, the attack is one on it.
    if kind == AT_GROUND || target_kind(board, a.hex) != Some(kind) {
        return None;
    }
    shot_in(units, board, att, a.w_idx, a.hex, a.twist, a.secondary, a.x6())
}

/// pp.73, 135: a cluster or rapid-fire attack that hits a structure scores the largest result.
pub fn full_damage(s: &WeaponSpec, w: WeaponType, dist: i32, shots: u8) -> u32 {
    let row = w.spec();
    let each = u32::from(if s.damage_by_bracket == row.damage_by_bracket && s.med_range == row.med_range {
        w.damage_at_range(dist)
    } else {
        s.damage_by_bracket[usize::from(dist > s.short_range) + usize::from(dist > s.med_range)]
    });
    if s.cluster_rack > 0 {
        // p.189: how many clusters an M-pod has depends on the distance.
        each * u32::from(crate::special6::at_range(*s, dist).cluster_rack)
    } else {
        each * u32::from(shots.max(1))
    }
}

/// p.135: the damage each attacker has done to each structure in this phase; p.136: the heat from all of them.
#[derive(Default)]
pub struct Ledger {
    rows: Vec<Row>,
    heat: Vec<(Coord, u32)>,
}
#[derive(Clone, Copy)]
struct Row {
    attacker: usize,
    hex: Coord,
    points: u32,
}

impl Ledger {
    pub fn add(&mut self, attacker: usize, hex: Coord, points: u32) {
        if points == 0 {
            return;
        }
        match self.rows.iter_mut().find(|r| r.attacker == attacker && r.hex == hex) {
            Some(r) => r.points += points,
            None => self.rows.push(Row { attacker, hex, points }),
        }
    }

    /// Heat done to the hex by a hit. The hexes keep it until the end of the phase.
    pub fn add_heat(&mut self, attacker: usize, hex: Coord, heat: u32) {
        if heat == 0 {
            return;
        }
        match self.heat.iter_mut().find(|h| h.0 == hex) {
            Some(h) => h.1 += heat,
            None => self.heat.push((hex, heat)),
        }
        // The attacker has an attack to settle even if it did no damage: heat alone destroys a civilian hex (p.135).
        if !self.rows.iter().any(|r| r.attacker == attacker && r.hex == hex) {
            self.rows.push(Row { attacker, hex, points: 0 });
        }
    }

    /// Every hex heated in this phase, with the sum from all attackers.
    pub fn heated(&self) -> &[(Coord, u32)] {
        &self.heat
    }

    pub fn points(&self, attacker: usize, hex: Coord) -> u32 {
        self.rows.iter().find(|r| r.attacker == attacker && r.hex == hex).map_or(0, |r| r.points)
    }

    /// An attacker's last attack of the phase is done: its Destroy Checks, and its damage is gone (p.135).
    pub fn finish(&mut self, board: &mut Board, attacker: usize, rng: &mut Rng) {
        let mut mine = vec![];
        self.rows.retain(|r| if r.attacker == attacker { mine.push(*r); false } else { true });
        for r in mine {
            let b = board.bld(r.hex);
            // MegaMek makes no second check of a hex that is to fall already.
            if b.class == 0 || b.doomed != 0 || b.class != CIVILIAN && r.points < bld6::row(b.class).threshold {
                continue;
            }
            if crate::bldfall6::destroy_check(b, bld6::destroy_mod(r.points), rng) {
                board.bld_mut(r.hex).doomed = 1;
            }
        }
    }

    /// The attackers that declared before `next` have made their last attack.
    pub fn finish_before(&mut self, board: &mut Board, order: impl Iterator<Item = usize>, next: usize, rng: &mut Rng) {
        if !self.rows.is_empty() {
            order.take_while(|&a| a != next).for_each(|a| self.finish(board, a, rng));
        }
    }

    pub fn finish_all(&mut self, board: &mut Board, rng: &mut Rng) {
        while let Some(attacker) = self.rows.first().map(|r| r.attacker) {
            self.finish(board, attacker, rng);
        }
    }

    /// A hit on location `loc` of `t`, which stands behind `cover`: a building takes a hit on any leg (p.239: a quad has four) in place
    /// of the target (the caller lets the target take none); a civilian one breaks, whatever the hit does, and the target is hit
    /// all the same (p.135).
    #[inline]
    pub fn strike(&mut self, attacker: usize, cover: Cover, t: &Mech, loc: usize, points: u32) {
        if !t.is_leg(loc) {
            return;
        }
        if let Some(c) = cover.building {
            self.add(attacker, c, points);
        } else if let Some(c) = cover.civilian {
            self.add(attacker, c, points.max(1));
        }
    }
}

/// The structures that leg hits of this attack strike. Indirect fire knows only the building the target is in (p.66).
pub fn cover_of(board: &Board, a: &Mech, t: &Mech, indirect: bool) -> Cover {
    if !board.has_bld() {
        return Cover::default();
    }
    if indirect {
        return Cover { building: crate::bldsight6::half_hidden_unit(board, t).then_some(t.pos), civilian: None };
    }
    crate::los::struck_cover(board, a, t)
}

/// Resolves one weapon at a structure: attack roll, ammunition, heat, the limb it uses, damage. `before`: the unit as the phase
/// began, since the shot may already have emptied its capacitor, and earlier shots a bin.
pub fn shoot(m: &mut Mech, before: &Mech, a: &HexAttack, tn: i32, ledger: &mut Ledger, rng: &mut Rng) -> Option<i32> {
    let w = a.w_idx;
    let limb = m.weapons[w].limb();
    let spec = shot_row(before, w, a.x6())?;
    let munition = crate::munition6::hex_shot(before, a);
    let roll = i32::from(rng.roll_2d6());
    let hit = roll >= tn;
    if spec.is_streak && !hit {
        crate::combat::streak_unlocked(m, limb);
        return None;
    }
    let mut fired = 1;
    if crate::table6::draws_ammo(m, w) {
        fired = crate::heat6::take_rounds(m, before, a, if spec.is_streak { 1 } else { rate(before, w, a.x6()) });
        if fired == 0 {
            return None;
        }
        crate::ac6::jam(m, w, roll, fired); // p.135: the roll for a jam counts although the attack hits by itself
    }
    crate::table6::spend(m, w);
    crate::special6::discharge(m, w);
    m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(spec.heat.saturating_mul(fired));
    crate::cooling6::note_shot(m);
    match limb {
        LOC_LA => m.arm_fired_this_turn[0] = true,
        LOC_RA => m.arm_fired_this_turn[1] = true,
        l @ (LOC_LL | LOC_RL) => m.leg_fired_this_turn[usize::from(l == LOC_RL)] = true,
        _ => {}
    }
    // p.191: a caseless feed breaks on the attack roll, whatever the target; that shot is lost.
    if crate::munition6::feed_breaks(m, w, munition.as_ref(), roll, rng) {
        return None;
    }
    if crate::area6::cannon(m.weapons[w].wtype) {
        return Some(tn - roll);
    }
    if hit {
        let (damage, heat) = crate::bldburn6::effect(before, w, a.x6(), m.pos.distance(a.hex), fired);
        ledger.add(a.attacker, a.hex, damage);
        ledger.add_heat(a.attacker, a.hex, heat.roll(rng));
    }
    None
}
