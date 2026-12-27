//! Displacement (Core p.113), domino effects (p.114), accidental falls from above (p.116) and pushes (p.83).
use crate::armour6::{HitClass, Source};
use crate::combat::{apply_fall, apply_fall_arc, prob_2d6, roll_psr_at, PhysTable};
use crate::hex::{opposite_facing, Board, Coord};
use crate::los::Arc;
use crate::mech::{Mech, MoveMode, LOC_LA, LOC_RA};
use crate::movement::{ordinary_step, reverse_allowed};
use crate::rng::Rng;
use crate::move_rules::{count, C_DODGE, C_DOMINO, C_FALL_ABOVE, C_OFF_MAP, C_TRAPPED};

/// Result of one displacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Displaced {
    /// The unit is in the new hex (it may have fallen there).
    Moved,
    /// The hex is prohibited (three or more levels up): nothing moved.
    Prohibited,
    /// The unit was destroyed (off the map, or at the trapped end of a chain).
    Destroyed,
}

#[inline]
fn level(board: &Board, c: Coord) -> i32 {
    i32::from(board.get(c).floor_elevation())
}

#[inline]
fn occupant(mechs: &[Mech], c: Coord, except: usize) -> Option<usize> {
    (0..mechs.len()).find(|&j| j != except && mechs[j].pos == c && occupies_ground(&mechs[j]))
}

/// Core p.79: a DFA attacker in the air occupies no hex until it lands.
#[inline]
pub fn occupies_ground(m: &Mech) -> bool {
    m.alive && m.walk_on == 0 && !(m.charge.is_some() && crate::attack_rules::on(crate::attack_rules::AIRBORNE_HOLDS_NO_HEX)
        && crate::charge_dfa::airborne(m))
}

/// Remaining armour and structure: a unit's worth in damage points.
#[inline]
pub fn remaining_points(m: &Mech) -> f32 {
    (m.armor.iter().map(|&x| u32::from(x)).sum::<u32>() + m.internal.iter().map(|&x| u32::from(x)).sum::<u32>()) as f32
}

fn destroy(m: &mut Mech, off_map: bool) {
    m.alive = false;
    count(if off_map { C_OFF_MAP } else { C_TRAPPED });
}

/// Force `mechs[unit]` one hex in direction `dir` (Core pp.113-116). `psr`: modifier of the piloting roll it makes in
/// the new hex, `None` for no roll. `chain`: part of a domino chain, so a prohibited hex destroys it (p.114).
/// `immediate`: roll consciousness now, not at the end of the phase.
#[allow(clippy::too_many_arguments)]
pub fn displace(board: &Board, mechs: &mut [Mech], unit: usize, dir: u8, psr: Option<i32>, chain: bool, immediate: bool, rng: &mut Rng) -> Displaced {
    let from = mechs[unit].pos;
    let to = from.neighbor(dir);
    if crate::ground::lost(board, to) {
        destroy(&mut mechs[unit], true);
        return Displaced::Destroyed;
    }
    let drop = level(board, from) - level(board, to);
    if drop <= -3 {
        if chain {
            destroy(&mut mechs[unit], false);
            return Displaced::Destroyed;
        }
        return Displaced::Prohibited;
    }
    if let Some(v) = occupant(mechs, to, unit) {
        if drop >= 2 {
            fall_from_above(board, mechs, unit, v, from, immediate, rng);
            return if mechs[unit].alive { Displaced::Moved } else { Displaced::Destroyed };
        }
        domino(board, mechs, unit, v, dir, immediate, rng);
    }
    mechs[unit].pos = to;
    (mechs[unit].stuck, mechs[unit].held_prone) = (false, false);
    if drop < 2 {
        crate::ground::shoved(board, &mut mechs[unit], false, immediate, rng);
    }
    if drop >= 2 {
        apply_fall(board, &mut mechs[unit], drop as u8, immediate, rng);
    } else if wet_leg(board, &mut mechs[unit], immediate, rng) {
        // a bare leg flooded in the Movement Phase: the unit fell at once
    } else if let Some(modifier) = psr {
        let m = mechs[unit];
        if m.alive && !m.prone && !roll_psr_at(board, &m, to, modifier, rng) {
            apply_fall(board, &mut mechs[unit], 0, immediate, rng);
        }
    }
    Displaced::Moved
}

/// Domino effect (Core p.114): `intruder` enters, or lies in, `target`'s hex, travelling in direction `dir`. Moves
/// the target out or destroys it; the caller then places the intruder.
pub fn domino(board: &Board, mechs: &mut [Mech], intruder: usize, target: usize, dir: u8, immediate: bool, rng: &mut Rng) {
    count(C_DOMINO);
    let _ = intruder;
    let t = mechs[target];
    let here = t.pos;
    let origin = here.neighbor(opposite_facing(dir));
    // A prone unit does not roll to avoid a fall (p.51) and cannot dodge (p.114).
    let standing = !t.prone;
    let passed = standing && roll_psr_at(board, &t, here, 0, rng);
    if passed {
        let options = dodge_options(board, mechs, target, origin);
        if let Some(x) = dodge_choice(board, mechs, target, dir, &options) {
            mechs[target].pos = x;
            crate::ground::shoved(board, &mut mechs[target], false, immediate, rng);
            wet_leg(board, &mut mechs[target], immediate, rng);
            count(C_DODGE);
            return;
        }
    }
    let r = displace(board, mechs, target, dir, None, true, immediate, rng);
    if r == Displaced::Moved && standing && !passed && mechs[target].alive && !mechs[target].prone {
        apply_fall(board, &mut mechs[target], 0, immediate, rng);
    }
}

/// Hexes a domino target may dodge into (Core p.114): directly forward or backward; standing and mobile; legal, empty
/// and not `origin`; not backward if it ran this turn. Costs no MP.
pub fn dodge_options(board: &Board, mechs: &[Mech], target: usize, origin: Coord) -> Vec<Coord> {
    let t = &mechs[target];
    let mut out = Vec::new();
    if t.prone || t.is_immobile() || t.stuck {
        return out;
    }
    let restricted = t.has_hip_or_leg_level_restriction();
    let max_elev = if restricted { 1 } else { 2 };
    for back in [false, true] {
        if back && t.move_mode == MoveMode::Run {
            continue;
        }
        let x = t.pos.neighbor(if back { opposite_facing(t.facing) } else { t.facing });
        if !board.in_bounds(x) || x == origin || occupant(mechs, x, target).is_some() {
            continue;
        }
        let (a, b) = (board.get(t.pos), board.get(x));
        if back && !reverse_allowed(a, b, restricted) {
            continue;
        }
        if ordinary_step(a, b, max_elev, t).is_none() {
            continue;
        }
        out.push(x);
    }
    out
}

/// The displaced unit's owner chooses whether and where to dodge: the smallest expected loss in points, a tie leaving
/// the unit where the push sends it.
pub fn dodge_choice(board: &Board, mechs: &[Mech], target: usize, dir: u8, options: &[Coord]) -> Option<Coord> {
    if options.is_empty() {
        return None;
    }
    let t = &mechs[target];
    let pts = remaining_points(t);
    let loss_at = |x: Coord| {
        let mut h = *t;
        h.pos = x;
        pts * push_off_danger(board, mechs, target, &h)
    };
    let y = t.pos.neighbor(dir);
    let forced = if crate::ground::lost(board, y) || level(board, y) - level(board, t.pos) >= 3 {
        pts
    } else {
        let drop = level(board, t.pos) - level(board, y);
        let fall = if drop >= 2 { crate::armour6::fall(t, f32::from(t.fall_damage())) * (drop + 1) as f32 } else { 0.0 };
        fall + if occupant(mechs, y, target).is_some() { 0.0 } else { loss_at(y) }
    };
    let mut best: Option<(f32, Coord)> = None;
    for &x in options {
        let l = loss_at(x);
        if l < forced && best.is_none_or(|b| l < b.0) {
            best = Some((l, x));
        }
    }
    best.map(|b| b.1)
}

/// Accidental fall from above (Core p.116): `faller` drops two or more levels from `from` onto `target`, at base 7
/// modified by the target's movement and its hex's terrain.
fn fall_from_above(board: &Board, mechs: &mut [Mech], faller: usize, target: usize, from: Coord, immediate: bool, rng: &mut Rng) {
    count(C_FALL_ABOVE);
    let here = mechs[target].pos;
    let levels = (level(board, from) - level(board, here)).max(0) as u8;
    let t = mechs[target];
    let tn = 7 + t.earned_tmm() + i32::from(board.get(here).shelter(t.prone));
    if i32::from(rng.roll_2d6()) >= tn {
        let hex = board.get(here);
        let height = if t.prone { 1 } else { 2 };
        let mut dmg = u32::from(mechs[faller].tonnage).div_ceil(10) * (i32::from(levels) - height).max(1) as u32;
        let submerged = hex.water >= 2 || (hex.water >= 1 && t.prone);
        if submerged {
            dmg /= 2;
        }
        let table = if t.prone { PhysTable::Full } else { PhysTable::Punch };
        let mut rem = dmg;
        while rem > 0 && mechs[target].alive {
            let grp = rem.min(5);
            rem -= grp;
            let (loc, rear, tac) = crate::quad6::physical_location(&mechs[target], table, Arc::Front, rng);
            crate::melee6::dropped_on(board, &mut mechs[target], loc, rear, grp, HitClass::of(Source::Fall), tac, immediate, rng);
        }
        mechs[faller].pos = here;
        apply_fall_arc(board, &mut mechs[faller], levels, immediate, rng, Some(Arc::Rear));
        // The target moves to a random neighbouring legal hex, even if prone, and rolls at +2.
        if crate::attack_rules::on(crate::attack_rules::DESTROYED_NOT_DISPLACED) && !mechs[target].alive {
            // Core p.114: a destroyed unit is not displaced
            return;
        }
        if crate::attack_rules::on(crate::attack_rules::FALL_ABOVE_RANDOM_HEX) {
            // Core p.116: one of the neighbours a displacement may enter, drawn uniformly; off the board destroys the
            // unit.
            let legal: Vec<u8> = (0..6u8).filter(|&d| crate::combat::mm_valid_displacement(board, mechs, target, here, d, 0)
                && !crate::equipment_rules::advance_excluded(here.neighbor(d))).collect();
            if legal.is_empty() {
                if mechs[target].alive {
                    destroy(&mut mechs[target], false);
                }
                return;
            }
            let d = legal[rng.gen_range(legal.len())];
            displace(board, mechs, target, d, Some(2), false, immediate, rng);
            return;
        }
        let legal: Vec<Coord> = (0..6u8)
            .map(|d| here.neighbor(d))
            .filter(|&n| board.in_bounds(n) && level(board, n) - level(board, here) < 3 && occupant(mechs, n, target).is_none()
                && !crate::equipment_rules::advance_excluded(n))
            .collect();
        if legal.is_empty() {
            if mechs[target].alive {
                destroy(&mut mechs[target], false);
            }
            return;
        }
        let n = legal[rng.gen_range(legal.len())];
        let drop = level(board, here) - level(board, n);
        mechs[target].pos = n;
        if drop >= 2 {
            apply_fall(board, &mut mechs[target], drop as u8, immediate, rng);
        } else {
            let tm = mechs[target];
            if tm.alive && !tm.prone && !roll_psr_at(board, &tm, n, 2, rng) {
                apply_fall(board, &mut mechs[target], 0, immediate, rng);
            }
        }
    } else {
        // Miss: an adjacent hex as close as possible to the hex it fell from, empty ones first.
        let mut near: Vec<Coord> = (0..6u8)
            .map(|d| here.neighbor(d))
            .filter(|&n| board.in_bounds(n) && n != from)
            .collect();
        if crate::game_rules::on(crate::game_rules::PLAYER_CHOICES) {
            // At most 2 levels up, an occupied hex only if its occupant can be displaced on, never the hex fallen
            // from; off the map only when nothing else is left
            let valid: Vec<Coord> = (0..6u8)
                .filter(|&d| here.neighbor(d) != from && crate::combat::mm_valid_displacement(board, mechs, faller, here, d, 0))
                .map(|d| here.neighbor(d))
                .collect();
            near = valid.iter().copied().filter(|&n| board.in_bounds(n)).collect();
            if near.is_empty() {
                if valid.is_empty() {
                    destroy(&mut mechs[faller], false);
                } else {
                    destroy(&mut mechs[faller], true);
                }
                return;
            }
        }
        let best = near.iter().map(|n| n.distance(from)).min();
        let Some(best) = best else {
            destroy(&mut mechs[faller], false);
            return;
        };
        let closest: Vec<Coord> = near.into_iter().filter(|n| n.distance(from) == best).collect();
        let empty: Vec<Coord> = closest.iter().copied().filter(|&n| occupant(mechs, n, faller).is_none()).collect();
        let pool = if empty.is_empty() { closest } else { empty };
        let n = pool[rng.gen_range(pool.len())];
        if board.get(n).pit {
            destroy(&mut mechs[faller], true);
            return;
        }
        let levels = (level(board, from) - level(board, n)).max(0) as u8;
        if let Some(v) = occupant(mechs, n, faller) {
            domino(board, mechs, faller, v, here.direction_to(n), immediate, rng);
        }
        mechs[faller].pos = n;
        apply_fall(board, &mut mechs[faller], levels, immediate, rng);
    }
}

/// Core p.127: bare submerged locations flood in the new hex. With `immediate`, a flooded leg makes a standing unit
/// fall at once; otherwise the phase's checks do. True if it fell here.
pub(crate) fn wet_leg(board: &Board, m: &mut Mech, immediate: bool, rng: &mut Rng) -> bool {
    if crate::combat::immerse(board, m) && immediate && m.alive && !m.prone {
        apply_fall(board, m, 0, immediate, rng);
        return true;
    }
    false
}

/// True if `m`, standing, would have a bare leg flooded in hex `at` (Core p.127).
pub fn bare_leg_floods_at(board: &Board, m: &Mech, at: Coord) -> bool {
    crate::attack_rules::on(crate::attack_rules::SUBMERSION_FLOODS) && !m.prone && board.in_bounds(at) && board.get(at).water > 0
        && crate::quad6::bare_leg(m)
}

/// Target number of a push, or `None` if it is not legal (Core pp.77, 83): both arms present and unfired, a standing
/// target directly in front of the feet, on the same level, not charging. Piloting - 1, movement modifiers, terrain,
/// +2 per destroyed shoulder.
pub fn push_to_hit(board: &Board, attacker: &Mech, target: &Mech) -> Option<i32> {
    if !attacker.alive || !target.alive || attacker.prone || attacker.shutdown || attacker.pilot_unconscious || target.prone || attacker.is_quad() {
        return None;
    }
    // Core pp.78, 80, 83. After cancellation either unit may participate again.
    let busy = |m: &Mech| m.charge.is_some_and(|o| !crate::attack_rules::on(crate::attack_rules::ATTACK_AFTER_CANCEL)
        || !o.resolved_or_cancelled_live());
    if busy(attacker) || busy(target) || attacker.arms_reversed {
        // MegaMek refuses a push with reversed arms; Core p.62 names only punches and arm weapons.
        return None;
    }
    // Core pp.83, 127: a breached arm is present, but its shoulder costs +2.
    let hb = crate::attack_rules::on(crate::attack_rules::BREACHED_ARM_PUSH);
    for (arm, loc) in [(0usize, LOC_LA), (1, LOC_RA)] {
        if attacker.internal[loc] == 0 || crate::melee6::barred(attacker, loc) || (!hb && attacker.hull_breached(loc)) || attacker.arm_fired_this_turn[arm] {
            return None;
        }
    }
    if attacker.pos.neighbor(attacker.facing) != target.pos {
        return None;
    }
    if board.get(attacker.pos).floor_elevation() != board.get(target.pos).floor_elevation() {
        return None;
    }
    let tn = i32::from(attacker.piloting) - 1 + attacker.sensor_physical_mod()
        + attacker.attacker_move_mod()
        + i32::from(attacker.spotting && !crate::attack_rules::on(crate::attack_rules::SPOTTING_FREE_PHYSICAL))
        + target.tmm()
        + crate::probe::target_cover(board, attacker, target)
        + i32::from(crate::game_rules::on(crate::game_rules::DISPLACEMENT_ORDER) && board.get(target.pos).water == 1)
        + 2 * shoulders_out(attacker)
        + crate::gear6::both_arms_mod(attacker);
    if tn > 12 && !crate::game_rules::physical_no_cap() { None } else { Some(tn) }
}

/// Arms whose shoulder is destroyed, or in a breached arm (Core pp.83, 127).
fn shoulders_out(m: &Mech) -> i32 {
    let hb = crate::attack_rules::on(crate::attack_rules::BREACHED_ARM_PUSH);
    [(0usize, LOC_LA), (1, LOC_RA)].iter().filter(|&&(arm, loc)| m.arm_shoulder_hit[arm] || (hb && m.hull_breached(loc))).count() as i32
}

/// Resolve a push that hit (Core p.83): the target moves away, the attacker enters the vacated hex without spending
/// MP. If the displacement is prohibited nobody moves, but the target still rolls.
pub fn resolve_push(board: &Board, mechs: &mut [Mech], attacker: usize, target: usize, rng: &mut Rng) {
    let from = mechs[target].pos;
    let dir = mechs[attacker].pos.direction_to(from);
    // Core pp.83, 113: the pushed 'Mech rolls at the end of the phase, with the modifiers of the phase's damage. A
    // domino roll is immediate.
    let at_end = crate::attack_rules::on(crate::attack_rules::PUSH_ROLL_AT_END);
    // the pusher's advance hex is left out of a fallen-on 'Mech's draw
    match crate::equipment_rules::with_advance(from, || displace(board, mechs, target, dir, if at_end { None } else { Some(0) }, false, false, rng)) {
        Displaced::Prohibited => {
            let t = mechs[target];
            if !at_end && t.alive && !t.prone && !roll_psr_at(board, &t, t.pos, 0, rng) {
                apply_fall(board, &mut mechs[target], 0, false, rng);
            }
        }
        Displaced::Moved | Displaced::Destroyed => {
            if mechs[attacker].alive && occupant(mechs, from, attacker).is_none() {
                mechs[attacker].pos = from;
                crate::ground::shoved(board, &mut mechs[attacker], false, false, rng);
                crate::combat::immerse(board, &mut mechs[attacker]);
            }
        }
    }
}

/// Chance that `me`, in posture `hyp`, is pushed off the map this turn: the best push among enemies that stand, or
/// can still move, where a push would send it over the edge. One push per target and turn (Core p.78), so chances do
/// not add.
pub fn push_off_danger(board: &Board, mechs: &[Mech], me: usize, hyp: &Mech) -> f32 {
    if hyp.prone || !hyp.alive {
        return 0.0;
    }
    let pos = hyp.pos;
    let mut best = 0.0f32;
    for dir in 0..6u8 {
        if !crate::ground::lost(board, pos.neighbor(dir)) {
            continue;
        }
        let h = pos.neighbor(opposite_facing(dir));
        if !board.in_bounds(h) || board.get(h).floor_elevation() != board.get(pos).floor_elevation() {
            continue;
        }
        for (e_idx, e) in mechs.iter().enumerate() {
            if e_idx == me || !e.alive || e.team == hyp.team || e.is_immobile() {
                continue;
            }
            if e.internal[LOC_LA] == 0 || e.internal[LOC_RA] == 0 || e.is_quad() {
                continue;
            }
            if (0..mechs.len()).any(|j| j != me && j != e_idx && mechs[j].pos == h && occupies_ground(&mechs[j])) {
                continue;
            }
            // Movement mode the enemy would need: none if it already stands there facing us.
            let amm = if e.pos == h && e.facing == dir && !e.prone {
                e.attacker_move_mod()
            } else if e.moved_this_turn {
                continue;
            } else {
                let need = e.pos.distance(h) as u8 + if e.prone { 2 } else { 0 } + u8::from(e.pos != h || e.facing != dir);
                if need <= e.effective_walk_mp() {
                    1
                } else if need <= e.effective_run_mp() {
                    2
                } else {
                    continue;
                }
            };
            let tn = i32::from(e.piloting) - 1 + amm + hyp.tmm() + crate::probe::target_cover(board, e, hyp)
                + 2 * shoulders_out(e)
                + crate::gear6::both_arms_mod(e);
            best = best.max(prob_2d6(tn));
        }
    }
    best
}

/// Expected value in damage points of a push that hits: the target's remaining points off the map, else its fall,
/// minus the change in the attacker's own edge danger.
pub fn push_value(board: &Board, mechs: &[Mech], attacker: usize, target: usize) -> f32 {
    let a = &mechs[attacker];
    let t = &mechs[target];
    let dest = t.pos.neighbor(a.facing);
    let fall_pts = |levels: i32| crate::armour6::fall(t, f32::from(t.fall_damage())) * (levels + 1) as f32 + 2.5;
    let p_fail = 1.0 - prob_2d6(i32::from(t.piloting) + t.psr_forecast_mod());
    let gain = if crate::ground::lost(board, dest) {
        remaining_points(t)
    } else {
        let drop = i32::from(board.get(t.pos).floor_elevation()) - i32::from(board.get(dest).floor_elevation());
        let p_fail = if bare_leg_floods_at(board, t, dest) { 1.0 } else { p_fail };
        crate::ground::entry_damage(board.get(dest), false) + if drop >= 2 { fall_pts(drop) } else { p_fail * fall_pts(0) }
    };
    // The target in its new hex, the attacker in the old one.
    let mut after = mechs.to_vec();
    if !crate::ground::lost(board, dest) {
        after[target].pos = dest;
    } else {
        after[target].alive = false;
    }
    after[attacker].pos = t.pos;
    let own = remaining_points(a) * (push_off_danger(board, &after, attacker, &after[attacker]) - push_off_danger(board, mechs, attacker, a)).max(0.0);
    // p.127: advancing into water with a bare leg is a certain fall
    let own_fall = if crate::game_rules::on(crate::game_rules::PUSH_OWN_FALL_COST) && bare_leg_floods_at(board, a, t.pos) {
        crate::armour6::fall(a, f32::from(a.fall_damage())) + 2.5
    } else {
        0.0
    };
    gain - own - own_fall - crate::ground::entry_damage(board.get(t.pos), false)
}
