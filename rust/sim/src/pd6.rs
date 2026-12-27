//! Advanced point defence (Core p.206) and the Blue Shield particle field damper (p.207).
use crate::los::weapon_in_arc;
use crate::mech::*;
use crate::rng::Rng;

const APDS: u8 = 1;
const APDS_HEAT: u8 = 2;
const REACH: i32 = 3;

fn whole(m: &Mech, loc: usize) -> bool {
    m.internal[loc] > 0 && !m.hull_breached(loc) && !m.leg_flooded(loc)
}

/// Core pp.180,206. Without per-mount exceptions the legacy common bit applies.
pub fn powered(m: &Mech, k: usize) -> bool {
    m.x6().sys_on & SYS_POINT_DEFENCE != 0 && m.x6().pd_off & (1 << k) == 0
}

pub(crate) fn set_power(m: &mut Mech, k: usize, on: bool) {
    let mut x = m.x6_mut();
    let fitted = x.pd.iter().enumerate().filter(|(_, p)| p.kind != 0 && p.destroyed == 0)
        .fold(0u8, |mask, (slot, _)| mask | 1 << slot);
    if x.sys_on & SYS_POINT_DEFENCE == 0 { x.pd_off = fitted; }
    if on { x.pd_off &= !(1 << k); } else { x.pd_off |= 1 << k; }
    if fitted & !x.pd_off == 0 { x.sys_on &= !SYS_POINT_DEFENCE; } else { x.sys_on |= SYS_POINT_DEFENCE; }
}

/// The first APDS of `m` that covers both shooter and friend (F3-R4, MegaMek).
fn free_apds(board: &crate::hex::Board, m: &Mech, from: crate::hex::Coord, defended: crate::hex::Coord) -> Option<usize> {
    if m.x6().sys_on & SYS_POINT_DEFENCE == 0 || !m.alive || m.shutdown || m.pilot_unconscious || m.ammo_for(WeaponType::APDSAmmo) == 0 {
        return None;
    }
    (0..m.x6().pd.len()).find(|&i| {
        let (p, rear) = (m.x6().pd[i], m.x6().pd_rear >> i & 1 == 1);
        let loc = if m.is_leg(p.loc as usize) { LOC_LL } else { p.loc as usize };
        let covers = |pos| weapon_in_arc(m.pos, m.facing, m.torso_twist, loc, rear, pos);
        p.kind == APDS && powered(m, i) && p.destroyed == 0 && p.used < 2 && whole(m, p.loc as usize) && (rear || !crate::melee6::barred(m, p.loc as usize))
            // Core pp.127, 206 (F3-R2). Only a laser AMS works under water.
            && !crate::combat::is_location_submerged(board, m, p.loc.into())
            && covers(from) && (defended == m.pos || covers(defended))
    })
}

/// One missile attack that hit.
#[derive(Clone, Copy)]
pub struct Flight {
    pub from: crate::hex::Coord,
    pub target: usize,
    pub weapon: WeaponType,
    /// Expected damage with the declared load; `None`: the weapon's row at short range.
    pub worth: Option<f32>,
}

pub(crate) fn has_apds(mechs: &[Mech]) -> bool {
    mechs.iter().any(|m| !m.x6_empty() && m.x6().pd.iter().any(|p| p.kind == APDS))
}

/// Which attacks an APDS engages, with its distance to the target: the largest first, each by the nearest free system of
/// the target's side (assignment: reading E11-R1). Pays rounds and heat at once.
pub fn allot(board: &crate::hex::Board, mechs: &mut [Mech], flights: &[Flight]) -> Vec<Option<u8>> {
    let mut out = vec![None; flights.len()];
    if !has_apds(mechs) {
        return out;
    }
    let size = |f: &Flight| f.worth.unwrap_or_else(|| f.weapon.expected_damage_on_hit());
    let mut order: Vec<usize> = (0..flights.len())
        .filter(|&k| {
            // Core p.206 names the Narc pod as a single missile; p.250 gives it type M.
            let w = flights[k].weapon;
            crate::narc6::is_launcher(w) || matches!(w.spec().class, WeaponClass::Missile) && crate::table6::interceptable(w)
        })
        .collect();
    order.sort_by(|&a, &b| size(&flights[b]).total_cmp(&size(&flights[a])));
    for k in order {
        let f = flights[k];
        let t = mechs[f.target];
        // Three hexes away a single missile cannot be stopped.
        let reach = if f.weapon.spec().cluster_rack == 0 { REACH - 1 } else { REACH };
        let pick = (0..mechs.len())
            .filter(|&i| mechs[i].team == t.team && mechs[i].pos.distance(t.pos) <= reach)
            .filter_map(|i| free_apds(board, &mechs[i], f.from, t.pos).map(|s| (mechs[i].pos.distance(t.pos), i, s)))
            .min();
        if let Some((d, i, s)) = pick {
            let m = &mut mechs[i];
            m.consume_ammo(WeaponType::APDSAmmo);
            m.x6_mut().pd[s].used += 1;
            m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(APDS_HEAT);
            crate::cooling6::note_shot(m);
            out[k] = Some(d as u8);
        }
    }
    out
}

/// Modifier of the Cluster Hits roll by an APDS at this distance.
pub fn cluster_mod(apds: Option<u8>) -> i32 {
    apds.map_or(0, |d| i32::from(d) - 4)
}

/// Row of the Cluster Hits Table for an engaged Streak flight.
pub fn streak_row(ams: bool, apds: Option<u8>) -> i32 {
    12 - if ams { 5 } else { 0 } + apds.map_or(0, |d| i32::from(d) - 5)
}

pub fn begin_round(m: &mut Mech) {
    if m.x6().pd.iter().any(|p| p.used != 0) {
        m.x6_mut().pd.iter_mut().for_each(|p| p.used = 0);
    }
}

pub fn fitted(m: &Mech) -> bool {
    m.x6().pd.iter().any(|p| p.kind == APDS && p.destroyed == 0 && m.internal[p.loc as usize] > 0)
}

// ---- Blue Shield ----

const SHIELD_BLAST: u32 = 5;

/// It protects, and negates the unit's stealth systems.
#[inline]
pub fn shield_active(m: &Mech) -> bool {
    m.x6().sys_on & m.x6().sys_fitted & SYS_BLUE_SHIELD != 0 && !m.shutdown
}

fn ppc(w: WeaponType) -> bool {
    use WeaponType::*;
    matches!(w, PPC | ERPPC | LightPPC | HeavyPPC | SnubNosePPC | ClanERPPC)
}

/// Damage of a hit after the target's Blue Shield: half of a PPC's, rounded down, at least 1.
#[inline]
pub fn damped(t: &Mech, w: WeaponType, damage: u32) -> u32 {
    if shield_active(t) && ppc(w) { (damage / 2).max(1) } else { damage }
}

/// Share of the damage of `w` that gets through, for the calculators.
pub fn passes(t: &Mech, w: WeaponType) -> f32 {
    if shield_active(t) && ppc(w) { 0.5 } else { 1.0 }
}

/// Any lost slot ends the shield for the mission.
pub fn shield_lost(m: &mut Mech) {
    let mut x = m.x6_mut();
    x.sys_fitted &= !SYS_BLUE_SHIELD;
    x.sys_on &= !SYS_BLUE_SHIELD;
}

pub fn shield_blast(m: &Mech) -> u32 {
    if shield_active(m) { SHIELD_BLAST } else { 0 }
}

/// A critical hit: the damage of the explosion.
pub fn shield_hit(m: &mut Mech) -> u32 {
    let blast = shield_blast(m);
    shield_lost(m);
    blast
}

/// Avoid number of this End Phase after `turns` turns of use, 0 for no roll. Idle turns do not lower it. Core pp.180, 207:
/// the last row of the table is "5+", so it stays 11 from the tenth turn on.
pub fn avoid_number(turns: u8) -> u8 {
    if turns < 6 { 0 } else { escalating_failure_tn((turns - 5).min(5)) }
}

/// End Phase, before the switches: a turn of use is counted, and from the sixth the shield may fail.
pub fn end_phase(mechs: &mut [Mech], rng: &mut Rng) {
    for m in mechs.iter_mut().filter(|m| m.alive && shield_active(m)) {
        let turns = m.x6().blue_turns.saturating_add(1);
        m.x6_mut().blue_turns = turns;
        let tn = avoid_number(m.x6().blue_turns);
        if tn > 0 && rng.roll_2d6() < tn {
            shield_lost(m);
        }
    }
}

pub fn shield_offered(m: &Mech) -> bool {
    m.x6().sys_fitted & SYS_BLUE_SHIELD != 0
}

/// Worth of a point of damage taken when the shield fails for good. Untuned.
const LOSS: f32 = 6.0;

/// End Phase and start: damage the shield is expected to stop next turn, less the chance that it fails for the mission.
pub fn shield_value(mechs: &[Mech], i: usize, on: bool) -> f32 {
    if !on {
        return 0.0;
    }
    let m = &mechs[i];
    let reach = 5;
    let stopped: f32 = mechs
        .iter()
        .filter(|e| e.alive && e.team != m.team && !e.shutdown)
        .flat_map(|e| (0..e.num_weapons as usize).map(move |w| (e, w)))
        .filter(|&(e, w)| {
            let wt = e.weapons[w].wtype;
            ppc(wt) && e.weapon_ready(w) && e.pos.distance(m.pos) - reach <= wt.spec().long_range
        })
        .map(|(e, w)| f32::from(e.weapons[w].wtype.spec().damage) * 0.5 * 0.5)
        .sum();
    let tn = i32::from(avoid_number(m.x6().blue_turns + 1));
    stopped - (1.0 - crate::combat::prob_2d6(tn)) * LOSS
}
