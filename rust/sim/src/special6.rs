//! Weapons with rules of their own (Core pp.127, 182-192, 206): Bombast laser, PPC capacitor, M-pod, rifles, laser anti-missile
//! system. HAG, plasma, variable speed pulse lasers and Artemis V are main's.
use crate::combat::{prob_2d6, AimedShot, WeaponDeclaration, AIM_NONE};
use crate::hex::Board;
use crate::mech::*;
use crate::rng::Rng;
use crate::equipment_switches::{EquipmentSwitches, ELECTRONICS_OFF, HEX_SHOTS};

// ---- Values by range ----

/// The row at this distance: an M-pod's cluster size (p.189).
#[inline]
pub fn at_range(mut s: WeaponSpec, dist: i32) -> WeaponSpec {
    if s.cluster_by_bracket[0] != s.cluster_by_bracket[2] {
        s.cluster_rack = s.cluster_by_bracket[usize::from(dist > s.short_range) + usize::from(dist > s.med_range)];
    }
    s
}

// ---- Bombast laser and capacitor (Core pp.185, 188) ----

const EXTRA: u8 = 5;

pub fn capacitor(m: &Mech, w: usize) -> bool {
    m.mount(w).flags & MOUNT_CAPACITOR != 0
}

pub fn bombast(m: &Mech, w: usize) -> bool {
    m.weapons[w].wtype == WeaponType::BombastLaser
}

/// Steps of 4 points above 8 for a declared level (0 not chosen, 1 = 8 points).
fn step(level: u8) -> u8 {
    level.saturating_sub(1)
}

/// Levels that a shot of weapon `w` can be declared with: the Bombast laser's points, or beam and pulses of a RISC module.
pub fn most_levels(m: &Mech, w: usize) -> u8 {
    if bombast(m, w) { 3 } else if crate::mek_group_d::pulses(m, w) { crate::mek_group_d::PULSES } else { 0 }
}

/// To-hit modifier of the declared level; a charged laser has none.
pub fn level_mod(m: &Mech, w: usize, level: u8) -> i32 {
    if bombast(m, w) && m.mount(w).charge != 2 { i32::from(step(level)) } else { crate::mek_group_d::level_mod(m, w, level) }
}

/// Damage above the row's: the level, or the capacitor's charge.
pub fn extra(m: &Mech, w: usize, level: u8) -> u8 {
    if bombast(m, w) {
        4 * step(level)
    } else if capacitor(m, w) && m.mount(w).charge == 2 {
        EXTRA
    } else {
        0
    }
}

/// The row with the heat of the shot as declared.
pub fn declared(m: &Mech, w: usize, level: u8) -> WeaponSpec {
    let mut s = m.weapons[w].wtype.spec();
    if bombast(m, w) {
        s.heat += 3 * step(level);
    } else if capacitor(m, w) && m.mount(w).charge == 2 {
        s.heat += EXTRA;
    }
    s.heat += crate::mek_group_d::more_heat(m, w, level);
    crate::mek_c::insulated_spec(m, w, s)
}

/// May weapon `w` begin to charge this turn?
pub fn chargeable(m: &Mech, w: usize) -> bool {
    (bombast(m, w) || capacitor(m, w)) && m.mount(w).charge == 0 && m.weapon_ready(w)
}

/// The weapons of `d` that charge instead of firing start to do so.
pub fn charge(m: &mut Mech, d: &WeaponDeclaration) {
    if d.x6().charge_mask == 0 || !m.alive || m.shutdown || m.pilot_unconscious || m.charge.is_some() {
        return;
    }
    let fired = d.weapon_mask | d.secondary_weapon_mask;
    for w in (0..m.num_weapons as usize).filter(|w| (d.x6().charge_mask & !fired) >> w & 1 != 0) {
        if chargeable(m, w) {
            m.x6_mut().mounts[w].charge = 1;
        }
    }
}

pub fn discharge(m: &mut Mech, w: usize) {
    if m.mount(w).charge == 2 {
        m.x6_mut().mounts[w].charge = 0;
    }
}

/// The turn a charge needs is over (reading E9-R5).
pub fn begin_round(m: &mut Mech) {
    crate::pd6::begin_round(m);
    if m.x6().mounts.iter().any(|w| w.charge == 1) {
        m.x6_mut().mounts.iter_mut().filter(|w| w.charge == 1).for_each(|w| w.charge = 2);
    }
}

/// Heat of capacitors that charge or hold a charge; none while shut down (reading E9-R6) or in a breached location (p.127).
pub fn charge_heat(m: &Mech) -> i16 {
    if m.x6_empty() || m.shutdown {
        return 0;
    }
    let held = |&w: &usize| {
        let loc = m.weapons[w].loc as usize;
        m.mount(w).charge != 0 && capacitor(m, w) && !m.weapons[w].destroyed && m.internal[loc] > 0 && !m.hull_breached(loc) && !m.leg_flooded(loc)
    };
    (0..m.num_weapons as usize).filter(held).count() as i16 * i16::from(EXTRA)
}

/// Explosion of a charged weapon: twice the slots of the laser, or of the PPC and its capacitor (Core p.96).
pub fn charged_blast(m: &Mech, w: usize) -> u32 {
    if m.mount(w).charge != 2 {
        return 0;
    }
    2 * (u32::from(m.slot_width(m.weapons[w].wtype.spec().crit_slots)) + u32::from(capacitor(m, w)))
}

/// The explosion destroys every slot of the weapon and its capacitor.
fn burst(m: &mut Mech, w: usize) {
    capacitor_lost(m, w);
    m.weapons[w].destroyed = true;
    for loc in 0..8 {
        for k in 0..m.crit_counts[loc] as usize {
            if matches!(m.crits[loc][k], CritSlot::Weapon(i) | CritSlot::Capacitor(i) if i as usize == w) {
                m.crit_hit[loc][k] = true;
            }
        }
    }
}

/// A critical hit on weapon `w` that is no longer switched off: the damage of its explosion.
pub fn weapon_hit(m: &mut Mech, w: usize) -> u32 {
    let blast = crate::table6::blast(m, w);
    if m.mount(w).charge != 0 {
        if m.mount(w).charge == 2 { burst(m, w) } else { m.x6_mut().mounts[w].charge = 0 }
    }
    blast
}

/// A critical hit on the capacitor of weapon `w`: the damage of the explosion.
pub fn capacitor_hit(m: &mut Mech, w: usize) -> u32 {
    let blast = if m.weapons[w].destroyed { 0 } else { charged_blast(m, w) };
    if blast > 0 {
        burst(m, w);
    } else {
        capacitor_lost(m, w);
    }
    blast
}

pub fn capacitor_lost(m: &mut Mech, w: usize) {
    let mut x = m.x6_mut();
    x.mounts[w].flags &= !MOUNT_CAPACITOR;
    x.mounts[w].charge = 0;
}

// ---- Plasma and rifles (Core pp.189-190) ----

fn roll(dice: HeatDice, rng: &mut Rng) -> u8 {
    match dice {
        HeatDice::None => 0,
        HeatDice::D3 => rng.d6().div_ceil(2),
        HeatDice::D6 => rng.d6(),
        HeatDice::TwoD6 => rng.roll_2d6(),
    }
}

/// Outside heat of a hit on a 'Mech or a hex.
pub fn heat_points(s: &WeaponSpec, rng: &mut Rng) -> u8 {
    s.target_heat + roll(s.heat_dice, rng)
}

/// A rifle does 3 points less to a facing with armour (p.190, erratum E25; reading E9-R3: on the whole hit). Commercial armour
/// takes it all: RifleWeaponHandler exempts a barrier rating below 8.
#[inline]
pub fn rifle_damage(s: &WeaponSpec, t: &Mech, mut loc: usize, rear: bool, damage: u32) -> u32 {
    if !s.is_rifle || t.x6().commercial() {
        return damage;
    }
    // A hit on a lost location strikes the next one inward.
    while t.structure_at(loc) == 0 {
        let Some(inward) = inward_location(loc) else { break };
        loc = inward;
    }
    let panel = match loc {
        LOC_CT if rear => ARMOR_CTR,
        LOC_LT if rear => ARMOR_LTR,
        LOC_RT if rear => ARMOR_RTR,
        l => l,
    };
    if (if loc==crate::big_meks::CL {t.leg_armor(loc)} else {t.armor[panel]}) > 0 { damage.saturating_sub(3) } else { damage }
}

/// May this weapon set a hex on fire? For the plasma weapons of release 0.1.3 that is a new choice.
#[inline]
pub fn igniter(sw: EquipmentSwitches, w: WeaponType) -> bool {
    let s = w.spec();
    s.is_flamer || s.heat_dice != HeatDice::None && (!w.is_plasma() || sw.on(HEX_SHOTS))
}

/// For the planner of fires: (heat of a hit, chance that the dice give it).
pub fn ignition(s: &WeaponSpec) -> (u8, f32) {
    match s.heat_dice {
        HeatDice::None => (s.target_heat, 1.0),
        HeatDice::D3 => (2, 2.0 / 3.0),
        HeatDice::D6 => (4, 0.5),
        HeatDice::TwoD6 => (4, 33.0 / 36.0),
    }
}

pub fn mean_heat(s: &WeaponSpec) -> f32 {
    f32::from(s.target_heat) + match s.heat_dice {
        HeatDice::None => 0.0,
        HeatDice::D3 => 2.0,
        HeatDice::D6 => 3.5,
        HeatDice::TwoD6 => 7.0,
    }
}

/// Worth of a hit on a 'Mech that the planner of fires gives up.
pub fn hit_worth(s: &WeaponSpec) -> f32 {
    f32::from(s.damage) + mean_heat(s)
}

// ---- Laser anti-missile systems (Core p.206; assignment and switch: reading E9-R4) ----

fn laser_works(m: &Mech, k: usize) -> bool {
    let p = m.x6().pd[k];
    let loc = p.loc as usize;
    crate::pd6::powered(m, k) && matches!(p.kind, 2 | 3) && p.destroyed == 0 && m.internal[loc] > 0 && !m.hull_breached(loc) && !m.leg_flooded(loc)
}

pub(crate) fn laser(m: &Mech) -> Option<PointDefence> {
    if m.x6().sys_on & SYS_POINT_DEFENCE == 0 {
        return None;
    }
    (0..m.x6().pd.len()).find(|&k| laser_works(m, k)).map(|k| m.x6().pd[k])
}

fn ordinary(m: &Mech) -> bool {
    m.has_ams() && m.ams_ammo > 0
}

/// An anti-missile system that can engage.
#[inline]
pub fn ams_ready(m: &Mech) -> bool {
    ordinary(m) || laser(m).is_some()
}

/// The systems of `m` whose arc covers an attack from `from`, as a mask (`equipment_rules::assigned`): the ordinary ones by their place
/// in `Mech::ams`, the laser ones by `LASER` and theirs in `pd`. Each engages two attacks a turn, whatever the others do, and one
/// attack meets one system (p.206); the ordinary ones, which make less heat, come first. Under water only the laser system works
/// (pp.127, 206; F3-R2); a raised shield bars what it covers unless it is mounted to the rear (p.195).
pub fn ams_covering(board: &Board, m: &Mech, from: crate::hex::Coord) -> u8 {
    let mut own = if ordinary(m) { crate::equipment_rules::ams_covering(m, from) } else { 0 };
    if own != 0 && crate::combat::water_under(board, m) != 0 {
        for (k, mount) in m.ams.iter().enumerate() {
            if crate::combat::is_location_submerged(board, m, mount.loc.into()) {
                own &= !(1 << k);
            }
        }
    }
    if laser(m).is_none() {
        return own;
    }
    let rear = |k: usize| m.x6().pd_rear >> k & 1 == 1;
    m.x6().pd.iter().enumerate().filter(|&(k, p)| laser_works(m, k) && (rear(k) || !crate::melee6::barred(m, usize::from(p.loc)))
        && crate::los::weapon_in_arc(m.pos, m.facing, m.torso_twist, if m.is_leg(p.loc.into()) { LOC_LL } else { p.loc.into() }, rear(k), from))
        .fold(own, |s, (k, _)| s | 1 << (LASER + k))
}
/// Place of the first laser system in that mask.
const LASER: usize = MAX_AMS;
const _: () = assert!(LASER + 4 <= 8);

/// Pays for one engagement: a round and 1 heat, or 7 heat (a Clan laser system 5). False if the system can engage no more. Where the last
/// round is gone, a laser system that covers the attack takes it.
pub fn engage(m: &mut Mech, e: &crate::equipment_rules::Engagement) -> bool {
    let by_laser: u8 = m.x6().pd.iter().filter(|p| matches!(p.kind, 2 | 3)).map(|p| p.used).sum();
    let heat = if usize::from(e.system) < LASER && ordinary(m) && m.ams_shots_this_turn.saturating_sub(by_laser) < 2 * m.num_ams() {
        m.consume_ams_round();
        1
    } else {
        let free = |k: usize| e.covers >> (LASER + k) & 1 == 1 && laser_works(m, k) && m.x6().pd[k].used < 2;
        let own = usize::from(e.system).checked_sub(LASER);
        let Some(k) = own.into_iter().chain(0..m.x6().pd.len()).find(|&k| free(k)) else { return false };
        m.x6_mut().pd[k].used += 1;
        if m.x6().pd[k].kind == 3 { 5 } else { 7 }
    };
    m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(heat);
    true
}

// ---- The bots' calculator ----

/// Discomfort of ending a turn at this heat, in points of damage. Untuned.
pub(crate) fn heat_cost(heat: f32) -> f32 {
    0.04 * heat.max(0.0).powi(2)
}

/// Expected damage of a hit with a weapon whose cluster size goes by range; `None` for every other one.
pub fn expected(m: &Mech, w: usize, dist: i32) -> Option<f32> {
    let s = m.weapons[w].wtype.spec();
    if s.cluster_by_bracket[0] == s.cluster_by_bracket[2] {
        return None;
    }
    let s = at_range(s, dist);
    Some(expected_cluster_hits(s.cluster_rack, i32::from(s.cluster_mod)) * f32::from(s.damage))
}

/// Chance to hit the nearest enemy next turn from a guessed place: within reach, +3 for movement and cover. Untuned.
fn next_shot(board: Option<&Board>, mechs: &[Mech], m: &Mech, w: usize) -> f32 {
    let wt = m.weapons[w].wtype;
    let reach = i32::from(m.effective_walk_mp()) * 3 / 2;
    mechs
        .iter()
        .filter(|e| e.alive && e.team != m.team)
        .filter_map(|e| {
            let now = e.pos.distance(m.pos).max(1);
            let dist = (now - reach).max(wt.spec().min_range + 1).min(now);
            let pair = board.map_or(crate::ecm6::EcmFlags::NONE, |b| crate::c3net6::forecast(b, mechs, m, e, false));
            crate::c3net6::range(wt, dist, false, false, pair).map(|r| prob_2d6(i32::from(m.gunnery) + r + 3))
        })
        .fold(0.0, f32::max)
}

/// Chance a turn that a critical hit sets a charge off. Untuned.
const CHARGE_HIT: f32 = 0.01;

/// Is a shot at `tn` worth less than charging the weapon in its place, with an even chance to hit next turn?
pub fn better_charged(m: &Mech, w: usize, tn: i32, dist: i32) -> bool {
    if !chargeable(m, w) {
        return false;
    }
    let x = &m.weapons[w];
    let gain = if capacitor(m, w) { f32::from(EXTRA) } else { 4.0 };
    let slots = f32::from(m.slot_width(x.wtype.spec().crit_slots)) + if capacitor(m, w) { 1.0 } else { 0.0 };
    prob_2d6(tn) * f32::from(x.wtype.damage_at_range(dist)) < gain * 0.5 - CHARGE_HIT * 2.0 * slots
}

/// Worth of having weapon `w` charged next turn, before the heat of getting there.
fn charged_worth(board: Option<&Board>, mechs: &[Mech], m: &Mech, w: usize) -> f32 {
    let x = &m.weapons[w];
    let slots = f32::from(m.slot_width(x.wtype.spec().crit_slots)) + if capacitor(m, w) { 1.0 } else { 0.0 };
    // A charge saves the Bombast laser's +2 at 16 points: about a quarter of the hits.
    let gain = if capacitor(m, w) { f32::from(EXTRA) } else { 4.0 };
    gain * next_shot(board, mechs, m, w) - CHARGE_HIT * 2.0 * slots
}

/// Heat `m` can expect to end next turn with: a run, its engine, and as much fire as its sinks carry.
/// `snow`: what the ground cools where it stands.
fn next_heat(m: &Mech, snow: i32) -> f32 {
    let guns: i32 = (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)).map(|w| i32::from(m.weapons[w].wtype.spec().heat)).sum();
    let cooling = i32::from(m.base_cooling()) + snow;
    (i32::from(m.heat) + 2 + i32::from(m.engine_heat()) + guns.min(cooling) - cooling) as f32
}

/// End Phase and start: worth of holding a charge (`v` = 2) against none.
pub fn charge_value(mechs: &[Mech], i: usize, w: usize, v: u8) -> f32 {
    charge_value_in(mechs, i, w, v, 0)
}

/// The same where the ground cools `snow` points a turn.
pub fn charge_value_in(mechs: &[Mech], i: usize, w: usize, v: u8, snow: i32) -> f32 {
    charge_on_board(None, mechs, i, w, v, snow)
}

pub(crate) fn charge_on_board(board: Option<&Board>, mechs: &[Mech], i: usize, w: usize, v: u8, snow: i32) -> f32 {
    if v == 0 {
        return 0.0;
    }
    let m = &mechs[i];
    let heat = next_heat(m, snow);
    let price = if capacitor(m, w) { heat_cost(heat + f32::from(EXTRA)) - heat_cost(heat) } else { 0.0 };
    charged_worth(board, mechs, m, w) - price
}

/// End Phase and start: worth of the laser anti-missile system switched on, against the missiles that can reach the unit.
pub fn laser_ams_value(mechs: &[Mech], i: usize, on: bool) -> f32 {
    laser_ams_value_in(mechs, i, on, 0)
}

/// The same where the ground cools `snow` points a turn.
pub fn laser_ams_value_in(mechs: &[Mech], i: usize, on: bool, snow: i32) -> f32 {
    let kind = mechs[i].x6().pd.iter().find(|p| p.kind != 0 && p.destroyed == 0).map_or(2, |p| p.kind);
    defence_value(mechs, i, kind, on, snow)
}

pub(crate) fn defence_value(mechs: &[Mech], i: usize, kind: u8, on: bool, snow: i32) -> f32 {
    if !on {
        return 0.0;
    }
    let m = &mechs[i];
    let mut flights: Vec<f32> = mechs
        .iter()
        .filter(|e| e.alive && e.team != m.team && !e.shutdown)
        .flat_map(|e| (0..e.num_weapons as usize).filter(move |&w| e.weapon_ready(w)).map(move |w| (e, e.weapons[w].wtype)))
        .filter(|(e, wt)| crate::table6::interceptable(*wt) && matches!(wt.spec().class, WeaponClass::Missile)
            && e.pos.distance(m.pos) <= wt.spec().long_range)
        .map(|(_, wt)| wt.expected_damage_on_hit() * 0.5)
        .collect();
    flights.sort_by(|a, b| b.total_cmp(a));
    let heat = next_heat(m, snow);
    let price = heat_cost(heat + match kind { 1 => 2.0, 3 => 5.0, _ => 7.0 }) - heat_cost(heat);
    // Half of an average flight is stopped; it is paid for only when a flight hits.
    flights.iter().take(2).map(|f| f * 0.5 - price * 0.5).sum()
}

/// The launcher has a working Artemis system, which its pilot can switch (Core pp.180, 197).
pub fn fitted(m: &Mech, w: usize) -> bool {
    let x = &m.weapons[w];
    x.guided() && !x.destroyed && m.internal[x.loc as usize] > 0
}

/// Chance that a friend with a Nemesis pod stands on the line of a guided volley. Untuned.
const NEMESIS_ON_LINE: f32 = 0.1;

/// Worth of the Artemis system of `w`: on, the share of missiles it adds; off, what a friend with a Nemesis pod is spared,
/// which draws the missiles of Artemis IV only (p.194).
pub fn guidance_value(mechs: &[Mech], i: usize, w: usize, on: bool) -> f32 {
    const NEMESIS: u8 = 8; // `narc6::NEMESIS`
    let m = &mechs[i];
    let hit = m.weapons[w].wtype.expected_damage_on_hit();
    if on {
        return 0.15 * hit;
    }
    let podded = m.weapons[w].has_artemis_iv && mechs.iter().any(|f| f.alive && f.team == m.team && f.id != m.id && f.x6().pods.iter().any(|p| p & NEMESIS != 0));
    if podded { NEMESIS_ON_LINE * 2.0 * hit } else { 0.0 }
}

/// What is asked between the phases. The switch of Artemis is a new choice for designs of release 0.1.3: `ELECTRONICS_OFF`.
pub fn questions(step: crate::steps6::Step, sw: EquipmentSwitches, m: &Mech, out: &mut Vec<crate::steps6::Question>) {
    use crate::steps6::{Question, Step};
    if !m.alive || m.pilot_unconscious || !matches!(step, Step::Start | Step::End) {
        return;
    }
    if crate::pd6::shield_offered(m) {
        out.push(Question::System(SYS_BLUE_SHIELD));
    }
    let pd = &m.x6().pd;
    let separate = pd.iter().filter(|p| p.kind != 0).count() > 1;
    for (k, p) in pd.iter().enumerate() {
        if p.kind != 0 && p.destroyed == 0 && m.internal[p.loc as usize] > 0 {
            out.push(if separate { Question::Defence(k as u8) } else { Question::System(SYS_POINT_DEFENCE) });
        }
    }
    for w in 0..m.num_weapons {
        if sw.on(ELECTRONICS_OFF) && fitted(m, w as usize) {
            out.push(Question::Guidance(w));
        }
        let x = &m.weapons[w as usize];
        // Reading E9-R1: a held capacitor charge may be let go in the End Phase.
        let k = w as usize;
        let asked = if step == Step::Start { bombast(m, k) || capacitor(m, k) } else { capacitor(m, k) && m.mount(k).charge == 2 };
        if asked && !x.destroyed && m.internal[x.loc as usize] > 0 {
            out.push(Question::Charge(w));
        }
    }
}

/// Completes a declaration: the level of each Bombast laser that fires without one named, and the idle weapons that charge.
pub fn settle(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration) {
    let m = &mechs[d.attacker_idx];
    let fired = d.weapon_mask | d.secondary_weapon_mask;
    let mut open = false;
    for w in 0..m.num_weapons as usize {
        let bit = 1u32 << w;
        if fired & bit != 0 && crate::mek_group_d::pulses(m, w) && d.x6().level[w] == 0 {
            d.x6_mut().level[w] = crate::mek_group_d::beam_or_pulses(board, mechs, d, w);
        }
        if fired & bit != 0 && bombast(m, w) && d.x6().level[w] == 0 {
            let (t, second) = crate::fire6::aimed_at(mechs, d, w);
            let Some((tn, cover, indirect)) = crate::combat::weapon_to_hit_full(board, mechs, d.attacker_idx, t, w, d.posture(), second) else { continue };
            let tn = match crate::combat::aimed_shot(board, m, &mechs[t], w, d.aim[w], 1, tn, cover, indirect) {
                AimedShot::At(_, tn) => tn,
                AimedShot::None if d.aim[w] == AIM_NONE => tn,
                _ => continue,
            };
            let base = crate::heat6::end_heat(board, m, d) as f32;
            let value = |l: u8| {
                prob_2d6(tn + level_mod(m, w, l + 1)) * f32::from(8 + 4 * l) - heat_cost(base + 3.0 * f32::from(l))
            };
            let best = (1..=2u8).filter(|&l| tn + level_mod(m, w, l + 1) <= 12).fold(0, |b, l| if value(l) > value(b) { l } else { b });
            d.x6_mut().level[w] = best + 1;
        }
        if fired & bit == 0 && !d.x6().charge_named && d.x6().charge_mask & bit == 0 && chargeable(m, w) {
            open = true;
            let price = if capacitor(m, w) {
                let end = crate::heat6::end_heat(board, m, d) as f32;
                heat_cost(end + f32::from(EXTRA)) - heat_cost(end)
            } else {
                0.0
            };
            if charged_worth(Some(board), mechs, m, w) > price {
                d.x6_mut().charge_mask |= bit;
            }
        }
    }
    // Decided once: a declared volley is not charged again when it is settled a second time.
    if open {
        d.x6_mut().charge_named = true;
    }
}

/// Levels only on Bombast lasers that fire; a weapon charges instead of firing, not beside it.
pub fn check(m: &Mech, d: &WeaponDeclaration, mounts: u32) -> Result<(), &'static str> {
    if d.x6_empty() {
        return Ok(());
    }
    if d.x6().saturation >> MAX_WEAPONS != 0 {
        return Err("unknown saturation mount");
    }
    for w in 0..MAX_WEAPONS {
        let known = w < m.num_weapons as usize;
        if d.x6().saturation >> w & 1 != 0 && (!known || (d.weapon_mask | d.secondary_weapon_mask) >> w & 1 == 0
            || !crate::area6::apollo(m, w)) {
            return Err("saturation requires a firing MRM with working Apollo");
        }
        let level = d.x6().level[w];
        if level != 0 && (!known || mounts >> w & 1 == 0 || level > most_levels(m, w)) {
            return Err("level on a weapon that has none");
        }
        if d.x6().charge_mask >> w & 1 != 0 && (!known || mounts >> w & 1 != 0 || !chargeable(m, w)) {
            return Err("weapon cannot charge");
        }
    }
    Ok(())
}
