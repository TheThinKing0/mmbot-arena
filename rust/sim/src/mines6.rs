//! Core pp.156, 181–182, 193. A field keeps its attack number as it spends groups.
//! A game owns its fields. Cloning a board for a search branch takes an independent
//! snapshot. No allocation or locking on a board that has never had mines.
use crate::armour6::{HitClass, Source};
use crate::fire_smoke::HexAttack;
use crate::hex::{Board, Coord};
use crate::los::Arc;
use crate::mech::{Mech, Munition, WeaponClass, WeaponType};
use crate::rng::Rng;
use std::sync::{OnceLock, RwLock};

#[path = "mine_payload.rs"]
mod payload;
use payload::*;
pub use payload::Stock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub at: Coord,
    pub id: u64,
    pub controller: i32,
    /// Side in this view, independent of the stable controlling player.
    pub owner: u8,
    pub tn: u8,
    pub groups: u8,
    /// Non-Core payload as received from MegaMek, with unrounded damage.
    pub stock: Option<Stock>,
    public: bool,
    seen: Vec<u8>,
}

impl Field {
    pub fn known(&self, team: u8) -> bool {
        self.public || self.owner == team || self.seen.contains(&team)
    }

    pub fn row(&self) -> String {
        if let Some(payload) = self.stock {
            return format!("MINE\t2\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",self.id,self.at.x,self.at.y,
                self.controller,self.owner,payload.kind,payload.damage,payload.setting,u8::from(self.public));
        }
        format!("MINE\t1\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", self.id, self.at.x, self.at.y,
            self.controller, self.owner, self.tn, self.groups, u8::from(self.public))
    }
}

#[derive(Debug, Default)]
pub struct Fields(OnceLock<Box<RwLock<Vec<Field>>>>);

impl Clone for Fields {
    fn clone(&self) -> Self {
        let copy = Self::default();
        if let Some(fields) = self.0.get() {
            *copy.write() = fields.read().unwrap().clone();
        }
        copy
    }
}

impl Fields {
    #[inline]
    pub fn active(&self) -> bool { self.0.get().is_some() }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Vec<Field>> {
        self.0.get_or_init(Default::default).write().unwrap()
    }

    /// Restrict a private copy to the observer before giving it to a player.
    pub fn restrict(&mut self, team: u8) {
        if let Some(fields) = self.0.get_mut() {
            let list = fields.get_mut().unwrap();
            list.retain(|f| f.known(team));
            // No observable difference between an unseen mine and an empty board.
            if list.is_empty() { self.0.take(); }
        }
    }

    pub fn snapshot(&self) -> Vec<Field> {
        let mut list = self.0.get().map_or_else(Vec::new, |v| v.read().unwrap().clone());
        list.sort_by_key(|f| f.id);
        list
    }

    pub fn visible(&self, team: u8) -> Vec<Field> {
        self.0.get().map_or_else(Vec::new, |v| {
            v.read().unwrap().iter().filter(|f| f.known(team)).cloned().collect()
        })
    }
}

/// Preserve main's rollback for structures. Mine observations and depletion
/// on a hypothetical path must never mutate the next path or its parent.
pub fn trial<T>(board: &mut Board, team: u8, f: impl FnOnce(&mut Board) -> T) -> T {
    if !board.mines.active() && !board.switches.on(crate::equipment_switches::MINES) {
        return crate::bld6::on_trial(board, f);
    }
    let mut branch = board.clone();
    branch.mines.restrict(team);
    f(&mut branch)
}

/// A borrowed plain board, or an isolated simulation limited to the observer's information.
#[inline]
pub fn forecast(b: &Board, observer: u8) -> std::borrow::Cow<'_, Board> {
    if !b.mines.active() { return std::borrow::Cow::Borrowed(b); }
    let mut copy = b.clone();
    copy.mines.restrict(observer);
    std::borrow::Cow::Owned(copy)
}

fn add(b: &Board, at: Coord, owner: u8, tn: u8, groups: u8, public: bool, controller: i32, id: Option<u64>) -> Result<(), &'static str> {
    if !b.switches.on(crate::equipment_switches::MINES) || owner > 1 || controller < 0 { return Err("mines disabled or invalid owner"); }
    if !b.in_bounds(at) || !(7..=9).contains(&tn) || groups == 0 || groups > 2 * (10 - tn) {
        return Err("invalid minefield");
    }
    let mut fields = b.mines.write();
    let observed = id.is_some();
    let id = id.unwrap_or_else(|| next_id(&fields));
    if id == 0 || fields.iter().any(|f| f.id == id || f.controller == controller && f.owner != owner) {
        return Err("duplicate field or inconsistent controller");
    }
    let used: u8 = fields.iter().filter(|f| f.stock.is_none() && f.at == at && f.controller == controller).map(|f| f.groups).sum();
    if used + groups > 6 { return Err("more than six mine groups for one controller"); }
    fields.push(Field { stock: None, id, at, owner, controller, tn, groups, public, seen: if !observed || public || owner == 0 { vec![] } else { vec![0] } });
    Ok(())
}

// A published id must not count private selections, including one's own
// preplacements. Use disjoint namespaces for public and private identities.
fn delivery_id(fields: &[Field]) -> u64 {
    (1u64 << 63..).find(|id| fields.iter().all(|f| f.id != *id)).unwrap()
}

fn next_id(fields: &[Field]) -> u64 {
    (1..).find(|id| fields.iter().all(|f| f.id != *id)).unwrap()
}

/// Pre-designated strikes remain independent even in a shared hex (p.156).
pub fn place(b: &Board, at: Coord, owner: u8, groups: u8) -> Result<(), &'static str> {
    if !b.in_bounds(at) || b.get(at).water > 0 || !matches!(groups, 2 | 4 | 6) {
        return Err("invalid pre-designated field");
    }
    add(b, at, owner, 10 - groups / 2, groups, false, i32::from(owner), None)?;
    // Secret pre-game choices are not client observations.
    Ok(())
}

/// A request is already filtered to one player's knowledge. Never reconstruct hidden fields.
pub fn read_row(b: &Board, row: &[&str]) -> Result<(), &'static str> {
    if let ["MINE","2",id,x,y,player,side,kind,damage,setting,public] = row {
        let num = |s:&str| s.parse::<u8>().map_err(|_|"mine number");
        let at = Coord::new(x.parse().map_err(|_|"mine x")?,y.parse().map_err(|_|"mine y")?);
        let payload = Stock { kind:num(kind)?, damage:num(damage)?, setting:num(setting)? };
        let visible = match *public { "0"=>false,"1"=>true,_=>return Err("mine visibility") };
        let id = id.parse().map_err(|_|"mine id")?;
        stock_field(b,at,num(side)?,player.parse().map_err(|_|"mine player")?,payload,Some((id,visible)))?;
        return Ok(());
    }
    let ["MINE", "1", id, x, y, controller, owner, tn, groups, public] = row else { return Err("MINE fields") };
    let num = |s: &str| s.parse::<u8>().map_err(|_| "MINE number");
    let coord = |s: &str| s.parse::<i16>().map_err(|_| "MINE coordinate");
    add(b, Coord::new(coord(x)?, coord(y)?), num(owner)?, num(tn)?, num(groups)?,
        match *public { "1" => true, "0" => false, _ => return Err("MINE visibility") },
        controller.parse().map_err(|_| "MINE player")?, Some(id.parse().map_err(|_| "MINE id")?))
}

/// Core p.156, erratum E21. Refresh jamming at the end position before calling.
pub fn reveal(b: &Board, m: &Mech) { reveal_in(b, &[], m); }

pub fn reveal_in(b: &Board, units: &[Mech], m: &Mech) {
    if !b.mines.active() || !m.alive || crate::fall_risk::watching() { return; }
    let range = crate::probe::range(m);
    if range > 0 {
        for f in b.mines.write().iter_mut() {
            if f.known(m.team) || f.at.distance(m.pos) > range { continue; }
            if units.iter().any(|e| (m.probe_range != crate::probe::BLOODHOUND || e.x6().ecm_kind == crate::mech::ECM_ANGEL)
                && crate::ecm6::reaches(b, e, m.team, f.at)) { continue; }
            let slot = if m.probe_in_suite { crate::mech::CritSlot::ECM } else { crate::mech::CritSlot::BAP };
            let wet = (0..8).any(|l| m.crits[l].contains(&slot) && crate::combat::is_location_submerged(b, m, l));
            if wet == (b.get(f.at).water > 0) { f.seen.push(m.team); }
        }
    }
}

/// Attack at the actual step, before later terrain or movement. Return true if
/// movement has been interrupted. Do not consume fields in a dry PSR forecast.
#[inline]
pub fn enter(b: &Board, m: &mut Mech, at: Coord, immediate: bool, rng: &mut Rng) -> bool {
    if !b.mines.active() || !m.alive || crate::fall_risk::watching() { return false; }
    if above(b, at, m.x6().stand) { return false; }
    attack(b, m, at, immediate, rng)
}

/// A critical can reduce MP without causing a fall (Core pp.44, 86, 99).
pub(crate) fn step(b: &Board, m: &mut Mech, at: Coord, before: u8, planned: u8, rng: &mut Rng) -> bool {
    if !b.mines.active() { return false; }
    if enter(b, m, at, true, rng) { return true; }
    let now = crate::move_window::mode_limit(m);
    if now < before && now < planned {
        m.pos = at;
        return true;
    }
    false
}

pub(crate) fn above(b: &Board, at: Coord, stand: u8) -> bool {
    matches!(stand, crate::bld6::DECK | crate::bld6::ROOF)
        && b.has_bld() && b.in_bounds(at) && crate::bld6::floor_at(b,at,stand) > b.get(at).elevation
}

fn attack(b: &Board, m: &mut Mech, at: Coord, immediate: bool, rng: &mut Rng) -> bool {
    let mut fields = b.mines.write();
    if !fields.iter().any(|f| f.at == at) { return false; }
    let before = *m;
    m.pos = at;
    for f in fields.iter_mut().filter(|f| f.at == at) {
        if let Some(payload) = f.stock {
            if payload.attacks(m) && (payload.kind == VIBRA || rng.roll_2d6() >= f.tn) {
                f.public = true;
                stock_hit(b,m,f,payload,immediate,rng);
            }
            continue;
        }
        f.public = true;
        if rng.roll_2d6() < f.tn || !m.alive { continue; }
        for _ in 0..f.groups {
            if !m.alive { break; }
            let loc = crate::quad6::kick_location(m, Arc::Front, rng);
            crate::combat::apply_damage_from(b, m, loc, false, 5, HitClass::of(Source::Area), false, false, immediate, rng);
        }
        f.groups -= 1;
    }
    fields.retain(|f| f.groups != 0);
    drop(fields);
    if immediate && m.damage_taken_this_phase != before.damage_taken_this_phase {
        // Immediate actuator/leg checks. Twenty points is checked once at phase end.
        crate::combat::checks_after_hits(b, m, &before, rng);
    }
    let stop = !m.alive || m.prone && !before.prone || m.is_immobile() && !before.is_immobile();
    if !stop { m.pos = before.pos; }
    stop
}

/// Expected damage plus a fall allowance, in the planner's four-point hazard units.
/// Even a revealed hostile field is legal to traverse.
#[inline]
pub fn price(b: &Board, m: &Mech, at: Coord) -> u8 {
    let Some(lock) = b.mines.0.get() else { return 0 };
    if b.in_bounds(at) && crate::bldmove6::raised_surface(b.site(at)) { return 0; }
    let fields = lock.read().unwrap();
    let mut loss = 0.0;
    for f in fields.iter().filter(|f| f.at == at && f.known(m.team)) {
        if let Some(payload) = f.stock {
            if payload.attacks(m) {
                let chance = if payload.kind == VIBRA { 1. } else { crate::combat::prob_2d6(f.tn.into()) };
                loss += chance * f32::from(payload.damage);
            }
            continue;
        }
        let p = [21., 15., 10.][usize::from(f.tn - 7)] / 36.;
        let damage = f32::from(f.groups) * 5.;
        let legs = crate::quad6::legs(m);
        let exposed = legs.iter().filter(|&&l| f32::from(m.armor[l]) < damage).count() as f32 / legs.len() as f32;
        // Heavy damage calls for Piloting +1. For exposed legs, approximate
        // actuator damage by one additional check on a quarter of penetrations.
        let base = i32::from(m.piloting) + m.psr_damage_mod() + m.cockpit_psr_mod()
            + i32::from(m.weather.balance) + i32::from(b.get(at).ice.is_some()) + crate::ground::current(b.get(at));
        let stay = if damage >= 20. { crate::combat::prob_2d6(base + 1) } else { 1. };
        let fall = 1. - stay * (1. - 0.25 * exposed * (1. - crate::combat::prob_2d6(base)));
        loss += p * (damage + fall * (crate::armour6::fall(m, m.fall_damage() as f32) + 2.5));
    }
    (loss / 4.).ceil() as u8
}

#[inline]
pub fn path_price(b: &Board, m: &Mech, mv: &crate::movement::MoveCandidate) -> u8 {
    use crate::mech::MoveMode::*;
    if !b.mines.active() { return 0; }
    if let Some((start, edge)) = crate::map_entry::at_origin(b, m, mv) {
        return path_price(b, &start, mv).saturating_add(if mv.mode == Jump || above(b,edge,crate::bldmove6::edge_stand(b,edge,mv)) { 0 } else { price(b, m, edge) });
    }
    match mv.mode {
        Jump if mv.run_path.attack().is_none() => if above(b,mv.dest,mv.x6().stand) { 0 } else { price(b,m,mv.dest) },
        Walk | Run if b.has_bld() => crate::bldmove6::stages(b,m,mv).into_iter()
            .filter(|s| !above(b,s.hex,s.stand))
            .fold(0u8, |v,s| v.saturating_add(price(b,m,s.hex))).min(150),
        Walk | Run => mv.run_path.entries(m.pos, m.facing, mv.attempt_stand)
            .fold(0u8, |v, (at, _)| v.saturating_add(price(b, m, at))).min(150),
        _ => 0,
    }
}

/// Core p.156. Roll once per controller even after a success. Called on the
/// impact hex only, never on the neighbours in an artillery blast.
pub fn clear(b: &Board, at: Coord, rng: &mut Rng) -> bool {
    if !b.mines.active() { return false; }
    let mut fields = b.mines.write();
    let mut owners = Vec::new();
    let mut cleared = false;
    for f in fields.iter().filter(|f| f.at == at) {
        if !owners.contains(&f.controller) {
            owners.push(f.controller);
            cleared |= rng.roll_2d6() >= 5;
        }
    }
    if cleared { fields.retain(|f| f.at != at); }
    cleared
}

pub fn launcher(w: WeaponType) -> Option<u8> {
    use WeaponType::*;
    match w {
        LRM10 | LRM15 | ClanLRM10 | ClanLRM15 | EnhancedLRM10 | EnhancedLRM15 | Thunderbolt10 | Thunderbolt15 => Some(2),
        LRM20 | ClanLRM20 | EnhancedLRM20 | Thunderbolt20 => Some(4),
        _ => None,
    }
}

/// Core pp.193–194. Upgrade friendly density independently of remaining strength.
pub fn lay(b: &Board, at: Coord, owner: u8, groups: u8) {
    let _ = deliver(b, at, owner, i32::from(owner), groups);
}

// The controller may name any own selection. Compare the gain in
// expected damage on the next entry, in units of five points / 36.
fn upgraded(f: &Field, groups: u8, room: u8) -> (u8,u8) {
    if f.tn == 7 { (7, f.groups + u8::from(f.groups == 5 && room > 0)) }
    else { ((f.tn - groups / 2).max(7), f.groups + groups.min(room)) }
}

fn expectation(tn:u8, groups:u8) -> i32 {
    i32::from(groups) * [21,15,10][usize::from(tn-7)]
}

fn best_upgrade(fields:&[Field], at:Coord, controller:i32, groups:u8, room:u8) -> Option<(usize,i32)> {
    fields.iter().enumerate().filter(|(_,f)| f.stock.is_none() && f.at == at && f.controller == controller)
        .map(|(i,f)| {
            let (tn,n) = upgraded(f,groups,room);
            (i,expectation(tn,n)-expectation(f.tn,f.groups))
        }).max_by_key(|&(i,gain)| (gain,std::cmp::Reverse(i)))
}

pub(crate) fn placement_value(known:&[Field], units:&[Mech], m:&Mech, at:Coord, groups:u8) -> f32 {
    let player = controller(m);
    let used:u8 = known.iter().filter(|f| f.stock.is_none() && f.at == at && f.controller == player).map(|f| f.groups).sum();
    if used >= 6 { return 0.; }
    let gain = best_upgrade(known,at,player,groups,6-used)
        .map_or_else(|| expectation(10-groups/2,groups), |(_,g)| g);
    traffic(units,m.team,at) * gain as f32 * (5./36.)
}

fn traffic(units:&[Mech], team:u8, at:Coord) -> f32 {
    units.iter().filter(|u| u.alive && u.walk_on == 0 && !u.is_immobile()
        && u.pos.distance(at) == 1).map(|u| {
            let facing = if u.pos.direction_to(at) == u.facing { 0.5 } else { 0.18 };
            if u.team == team { -facing } else { facing }
        }).sum()
}

fn deliver(b: &Board, at: Coord, owner: u8, controller: i32, groups: u8) -> Option<u64> {
    if !b.switches.on(crate::equipment_switches::MINES) || !b.in_bounds(at) || !matches!(groups, 2 | 4 | 6) { return None; }
    let mut fields = b.mines.write();
    let own = |f: &&Field| f.stock.is_none() && f.at == at && f.controller == controller;
    let used: u8 = fields.iter().filter(own).map(|f| f.groups).sum();
    if used >= 6 { return None; }
    if let Some((index, _)) = best_upgrade(&fields, at, controller, groups, 6 - used) {
        let f = &mut fields[index];
        let after = upgraded(f, groups, 6 - used);
        if after == (f.tn, f.groups) { return None; }
        (f.tn, f.groups) = after;
        f.public = true;
        Some(f.id)
    } else {
        let id = delivery_id(&fields);
        fields.push(Field { stock: None, id, controller, at, owner, tn: 10 - groups / 2, groups, public: true, seen: Vec::new() });
        Some(id)
    }
}

pub fn can_clear(w: WeaponType, kind: Munition) -> bool {
    let s = crate::fire6::shot_profile(w, kind).spec;
    !kind.thunder() && matches!(s.class, WeaponClass::Missile)
        && u16::from(s.damage) * u16::from(s.cluster_rack.max(1)) >= 15
}

pub fn order(m: &Mech, a: &HexAttack) -> bool {
    a.x6.clear_mines || kind(m,a).thunder()
}

pub fn kind(m: &Mech, a: &HexAttack) -> Munition {
    crate::fire6::munition(m, a.w_idx, a.x6.bin.checked_sub(1).unwrap_or(crate::combat::BIN_AUTO))
}

pub(crate) fn heavy(b: &Board, team: u8, controller: i32, at: Coord) {
    let _ = deliver(b, at, team, controller, 6);
}

pub fn impact(b: &Board, m: &Mech, a: &HexAttack, tn: i32, rng: &mut Rng) {
    impact_rolled(b, &[], m, a, tn, None, rng);
}

pub(crate) fn impact_rolled(b: &Board, units: &[Mech], m: &Mech, a: &HexAttack, tn: i32, lock: Option<i32>, rng: &mut Rng) {
    let roll = lock.unwrap_or_else(|| i32::from(rng.roll_2d6()));
    if a.x6.clear_mines {
        if roll >= tn { clear(b, a.hex, rng); }
        return;
    }
    let w = m.weapons[a.w_idx];
    let Some(groups) = launcher(w.wtype) else { return };
    let load = kind(m,a);
    if load.thunder() && load != Munition::Thunder {
        stock_impact(b,units,m,a,load,tn-roll,rng);
        return;
    }
    let at = crate::area6::Launch::new(m, a.w_idx, a.twist).impact(a.hex, tn - roll, false, rng);
    let _ = deliver(b, at, m.team, controller(m), groups);
}

/// Replay events on a separate board. The authority applies them at impact.
pub fn artillery(b: &Board, events: &[crate::arrow6::FieldEvent], rng: &mut Rng) {
    use crate::arrow6::FieldEvent::*;
    for &event in events {
        match event {
            Clear(at) => { clear(b, at, rng); }
            Heavy { team, controller, hex } => { let _ = deliver(b, hex, team, controller, 6); }
        }
    }
}


pub fn controller(m: &Mech) -> i32 {
    if m.x6().mine_player == 0 { i32::from(m.team) } else { (m.x6().mine_player - 1) as i32 }
}

/// Price one additional missile order against holding fire. Only unused launchers
/// participate. Count neighbouring movement options, never an opponent's orders.
pub fn choose(b: &Board, units: &[Mech], d: &crate::combat::WeaponDeclaration, spotting: bool) -> Option<HexAttack> {
    if !b.switches.on(crate::equipment_switches::MINES) || spotting || d.secondary_target_idx.is_some() { return None; }
    let m = &units[d.attacker_idx];
    if !m.alive || m.shutdown || m.pilot_unconscious || m.prone || m.charge.is_some() || m.sensors_blind() { return None; }
    let used = d.weapon_mask | d.secondary_weapon_mask;
    let known = b.mines.visible(m.team);
    let mut best = None;
    let mut value = 0.0;
    let heat = crate::heat6::end_heat(b, m, d);
    for w in 0..m.num_weapons as usize {
        if (used | d.x6().charge_mask) >> w & 1 != 0 || !m.weapon_ready(w) { continue; }
        let gun = m.weapons[w].wtype;
        if !matches!(gun.spec().class, WeaponClass::Missile) { continue; }
        for load in crate::fire6::munitions(m, w) {
            let delivery = load.thunder();
            if !delivery && (known.is_empty() || !can_clear(gun, load)) { continue; }
            let Some(bin) = crate::fire6::bin_of(m, w, load) else { continue; };
            let mut consider = |at: Coord, gain: f32| {
                if gain <= 0. || !b.in_bounds(at) || at == m.pos || (delivery && b.get(at).water != 0) { return; }
                if used != 0 && crate::quad6::in_forward_arc(m, d.posture(), at)
                    && !crate::quad6::in_forward_arc(m, d.posture(), units[d.target_idx].pos) { return; }
                let mut order = HexAttack { attacker: d.attacker_idx, w_idx: w, hex: at, secondary: used != 0,
                    twist: d.posture(), x6: Default::default() };
                order.x6.bin = bin + 1;
                order.x6.clear_mines = !delivery;
                let Some(tn) = crate::fire_smoke::declared_to_hit(b, units, m, &order) else { return };
                let extra = i32::from(gun.spec().heat);
                let cost = 0.3 + 0.08 * extra as f32 + 0.6 * ((heat + extra - 4).max(0) - (heat - 4).max(0)) as f32;
                let score = crate::combat::prob_2d6(tn) * gain - cost;
                if score > value && crate::phase_history::check_volley(m, d, &[order]).is_ok() {
                    best = Some(order);
                    value = score;
                }
            };
            if delivery {
                let Some(groups) = launcher(gun) else { continue; };
                for enemy in units.iter().filter(|e| e.alive && e.walk_on == 0 && e.team != m.team) {
                    for dir in 0..6 {
                        let at = enemy.pos.neighbor(dir);
                        let gain = if load == Munition::Thunder {
                            placement_value(&known, units, m, at, groups)
                        } else { stock_value(b,units,m,gun,load,at) };
                        consider(at, gain);
                    }
                }
            } else {
                for field in &known {
                    let at = field.at;
                    let avoided = known.iter().filter(|f| f.at == at).map(|f|
                        f32::from(f.groups) * 5. * crate::combat::prob_2d6(i32::from(f.tn))).sum::<f32>();
                    consider(at, -traffic(units,m.team,at) * avoided * crate::combat::prob_2d6(5));
                }
            }
        }
    }
    best
}
