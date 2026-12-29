//! Coolant pods, radical heat sinks, partial wing, super-cooled myomer (Core pp.103, 180, 204-205, 208-209).
use crate::hex::Board;
use crate::mech::*;
use crate::rng::Rng;
use crate::sinks6::{heat_points, myomer_points};

/// Avoid Number after `prior` uses in a row (Core p.180: turn 5 and later are one row).
fn avoid_number(prior: u8) -> u8 {
    escalating_failure_tn(prior.saturating_add(1).min(5))
}

pub const RHS_WORKS: u8 = 1;
pub const RHS_DESTROYED: u8 = 2;
const POD: u8 = 1;
const RADICAL: u8 = 2;
/// Bits above the two kinds: location of the pod + 1, or 0 for the first one that works.
const POD_AT: u8 = 4;

// ---- partial wing (p.204) ----

/// Jumping MP the wing adds, if the unit has any of its own.
#[inline]
pub fn wing_mp(m: &Mech) -> u8 {
    if m.x6().wing == 0 {
        return 0;
    }
    let whole: u8 = if m.tonnage <= 55 { 2 } else { 1 };
    whole.saturating_sub(m.x6().wing_hits)
}

#[inline]
pub(crate) fn jump_mp(m: &Mech) -> u8 {
    if m.active_jump_jets == 0 { 0 } else { m.active_jump_jets + wing_mp(m) }
}

/// `jump` Jumping MP less the `under` jets that are under water: the wing alone lifts nothing.
#[inline]
pub(crate) fn launch(m: &Mech, jump: u8, under: u8) -> u8 {
    if under >= m.active_jump_jets { 0 } else { jump.saturating_sub(under) }
}

// ---- movement heat ----

/// Super-cooled myomer works until its last slot is gone (p.205).
pub fn cooled_myomer(m: &Mech) -> bool {
    m.x6().scm != 0
        && usize::from(m.x6().scm_hits) < m.crits.iter().flatten().filter(|s| **s == CritSlot::SuperCooledMyomer).count()
}

#[inline]
pub(crate) fn own_heat(m: &Mech) -> bool {
    m.x6().wing != 0 || m.x6().scm != 0 || m.x6().rhs == RHS_DESTROYED || crate::mek_group_d::coolant_damaged(m)
}

/// A destroyed radical heat sink system adds a point to every movement (p.209).
#[inline]
pub(crate) fn moving_heat(m: &Mech, mode: MoveMode) -> u8 {
    if mode == MoveMode::Stationary { return 0; }
    u8::from(m.x6().rhs == RHS_DESTROYED) + u8::from(crate::mek_group_d::coolant_damaged(m))
}

/// The unit fired a weapon. Kept only for a unit with a radical heat sink system or a leaking coolant system.
#[inline]
pub(crate) fn note_shot(m: &mut Mech) {
    if (m.x6().rhs != 0 || crate::mek_group_d::coolant_damaged(m)) && !m.x6().fired {
        m.x6_mut().fired = true;
    }
}

/// The same for firing. A unit whose only shots were heatless ones from the torso or head is not seen here.
pub(crate) fn firing_heat(m: &Mech) -> i16 {
    if !(m.x6().fired || m.ams_shots_this_turn > 0) { return 0; }
    i16::from(m.x6().rhs == RHS_DESTROYED) + i16::from(crate::mek_group_d::coolant_damaged(m))
}

// ---- the Heat Phase ----

fn sinks_on(m: &Mech) -> u8 {
    crate::sinks6::physical_on(m, m.x6().sinks_off)
}

/// Locations with a pod that works, in slot order.
fn pod_locations(m: &Mech) -> Vec<usize> {
    let works = |l: usize| m.internal[l] > 0 && !m.hull_breached(l) && !m.leg_flooded(l);
    (0..8).filter(|&l| works(l) && (0..m.crit_counts[l] as usize).any(|k| m.crits[l][k] == CritSlot::CoolantPod && !m.crit_hit[l][k])).collect()
}

/// Answers of `Question::HeatOrder`: none, each pod's location, the radical system, and both at once, which only uses up the
/// pod (Core p.208).
pub fn orders(m: &Mech) -> Vec<u8> {
    let pods: Vec<u8> = if m.x6().cool_pods == 0 {
        vec![]
    } else {
        let rest = pod_locations(m).into_iter().skip(1).map(|l| POD | (l as u8 + 1) << POD_AT);
        std::iter::once(POD).chain(rest).collect()
    };
    let mut out = vec![0];
    out.extend(&pods);
    if m.x6().rhs == RHS_WORKS {
        out.push(RADICAL);
        out.extend(pods.iter().map(|p| p | RADICAL));
    }
    out
}

/// The slot of the pod that order `v` names.
fn pod_slot(m: &Mech, v: u8) -> Option<(usize, usize)> {
    let loc = match v >> POD_AT {
        0 => *pod_locations(m).first()?,
        n => usize::from(n) - 1,
    };
    (0..m.crit_counts[loc] as usize).find(|&k| m.crits[loc][k] == CritSlot::CoolantPod && !m.crit_hit[loc][k]).map(|k| (loc, k))
}

/// Carries out the unit's heat order and returns the cooling it adds: one point a working sink that is on (pp.103, 208).
pub(crate) fn spend(m: &mut Mech, rng: &mut Rng) -> i16 {
    if m.x6().cool_pods == 0 && m.x6().rhs == 0 {
        return 0;
    }
    let order = std::mem::take(&mut m.x6_mut().heat_order);
    let mut worked = false;
    let radical = order & RADICAL != 0 && m.x6().rhs == RHS_WORKS;
    if order & POD != 0 && m.x6().cool_pods > 0 {
        m.x6_mut().cool_pods -= 1;
        // A used pod is a slot like any other: a hit there does nothing more.
        if let Some(s) = pod_slot(m, order) {
            m.crits[s.0][s.1] = CritSlot::Inert;
        }
        worked = true;
    }
    if radical {
        worked = rng.roll_2d6() >= avoid_number(m.x6().rhs_uses);
        if !worked {
            m.x6_mut().rhs = RHS_DESTROYED;
            if let Some(s) = first_slot(m, CritSlot::RadicalSink) {
                m.crit_hit[s.0][s.1] = true;
            }
        }
    }
    m.x6_mut().rhs_uses = if radical { m.x6().rhs_uses.saturating_add(1) } else { m.x6().rhs_uses.saturating_sub(1) };
    if worked { i16::from(sinks_on(m)) } else { 0 }
}

/// The uppermost intact slot of this kind.
fn first_slot(m: &Mech, kind: CritSlot) -> Option<(usize, usize)> {
    (0..8).flat_map(|l| (0..m.crit_counts[l] as usize).map(move |k| (l, k))).find(|&(l, k)| m.crits[l][k] == kind && !m.crit_hit[l][k])
}

// ---- losses ----

/// A limb comes off whole, blown off or with its side torso. A radical system that worked goes with it and heats nothing: p.209 speaks
/// of a system that is destroyed (MegaMek: missing, not destroyed). Called before the limb's slots are lost.
pub(crate) fn limb_off(m: &mut Mech, loc: usize) {
    if m.x6().rhs == RHS_WORKS && m.crits[loc][..m.crit_counts[loc] as usize].contains(&CritSlot::RadicalSink) {
        m.x6_mut().rhs = 0;
    }
}

/// A slot of this module's items is destroyed, by a critical hit or with its location.
pub(crate) fn lost_slot(m: &mut Mech, slot: CritSlot) {
    match slot {
        CritSlot::CoolantPod => m.x6_mut().cool_pods = m.x6().cool_pods.saturating_sub(1),
        CritSlot::RadicalSink if m.x6().rhs != 0 => m.x6_mut().rhs = RHS_DESTROYED,
        CritSlot::PartialWing => m.x6_mut().wing_hits = m.x6().wing_hits.saturating_add(1),
        CritSlot::SuperCooledMyomer => {
            m.x6_mut().scm_hits = m.x6().scm_hits.saturating_add(1);
            // Core p.205: one heat sink is marked off, which is no critical hit.
            m.active_heat_sinks = m.active_heat_sinks.saturating_sub(1);
            m.leg_heat_sinks = m.leg_heat_sinks.min(m.active_heat_sinks);
            m.x6_mut().sinks_off = m.x6().sinks_off.min(m.active_heat_sinks);
        }
        _ => {}
    }
}

// ---- calculator: no dice; the points are untuned ----

/// Core pp.102-104, 188. Heat after ordinary cooling, before any pod or
/// radical system. Cold can cancel this turn's buildup, never carried heat.
/// Forecasts supply the heat of the proposed shots and capacitor orders.
pub(crate) fn balance(board: &Board, m: &Mech, outside: i16, firing: i32) -> i32 {
    let powered = if m.shutdown { 0 } else {
        i32::from(m.engine_heat()) + if m.stealth_active { 10 } else { 0 } + i32::from(crate::stealth6::heat(m))
    };
    let added = i32::from(crate::build6::heat_phase_movement(m)) + i32::from(m.x6().bin_heat)
        + i32::from(outside) + firing + powered + 5 * i32::from(m.x6().status().taser_heat) + crate::mek_c::nova_heat(m);
    // Under Core cold is dissipation, so it can also remove heat carried over.
    let net = added - i32::from(m.weather.cooling);
    i32::from(m.heat) + if m.weather.extreme < 0 { net } else { net.max(0) }
        - i32::from(m.sink_cooling()) - i32::from(crate::sinks6::cooling_around(board, m))
}

pub(crate) fn before_order(board: &Board, m: &Mech, outside: i16) -> i32 {
    let firing = i32::from(m.weapon_heat_this_turn) + i32::from(firing_heat(m)) + i32::from(crate::special6::charge_heat(m));
    balance(board, m, outside, firing)
}

/// Gain of the heat order `v` (one of `orders`), in points of damage.
pub fn order_value(board: &Board, mechs: &[Mech], i: usize, v: u8) -> f32 {
    // A pod is worth keeping for a hotter turn; a radical system is worth its cooling over the rest of the game.
    const POD_KEPT: f32 = 3.0;
    const SYSTEM: f32 = 10.0;
    // An unused pod behind no armour will probably explode.
    const EXPOSED: f32 = 5.0;
    if v == 0 {
        return 0.0;
    }
    let m = &mechs[i];
    let distance = mechs.iter().filter(|e| e.alive && e.team != m.team).map(|e| e.pos.distance(m.pos)).min().unwrap_or(99);
    let end = before_order(board, m, crate::fire_smoke::outside(board, m).0);
    let points = |heat: i32| myomer_points(m, heat.max(0), distance) - heat_points(m, heat.max(0));
    let gain = points(end - i32::from(sinks_on(m))) - points(end);
    let pod = match pod_slot(m, v) {
        Some((loc, _)) if v & POD != 0 => EXPOSED / (1.0 + f32::from(m.armor[loc])) - POD_KEPT,
        _ => 0.0,
    };
    if v & RADICAL == 0 {
        return gain + pod;
    }
    let p = |uses: u8| crate::combat::prob_2d6(i32::from(avoid_number(uses)));
    let n = m.x6().rhs_uses;
    let later = 0.5 * (p(n.saturating_sub(1)) - p(n.saturating_add(1)));
    p(n) * gain - (1.0 - p(n) + later) * SYSTEM + pod
}
