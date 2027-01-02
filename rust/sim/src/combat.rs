//! Combat under the 2026 BattleTech Core Rulebook: initiative, movement execution, ranged and physical attacks,
//! critical hits, heat.

use crate::armour6::{HitClass, Source};
use crate::ecm6::EcmFlags;
use crate::hex::{Board, Coord};
use crate::los::{compute_los, hit_arc, relative_arc, weapon_in_arc, Arc};
use crate::mech::{
    cluster_hits, escalating_failure_tn, inward_location, CritSlot, Mech, MeleeWeapon, MoveMode,
    WeaponType, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_HD, LOC_LA, LOC_LL, LOC_LT, LOC_RA,
    LOC_RL, LOC_RT,
};
use crate::movement::MoveCandidate;
use crate::rng::Rng;

/// Probability of rolling `>= tn` on 2d6.
#[inline]
pub const fn prob_2d6(tn: i32) -> f32 {
    match tn {
        i32::MIN..=2 => 1.0,
        3 => 35.0 / 36.0,
        4 => 33.0 / 36.0,
        5 => 30.0 / 36.0,
        6 => 26.0 / 36.0,
        7 => 21.0 / 36.0,
        8 => 15.0 / 36.0,
        9 => 10.0 / 36.0,
        10 => 6.0 / 36.0,
        11 => 3.0 / 36.0,
        12 => 1.0 / 36.0,
        _ => 0.0,
    }
}

/// Consciousness target number after `total_hits` pilot hits (Core p.117).
#[inline]
pub const fn consciousness_tn(total_hits: u8) -> u8 {
    escalating_failure_tn(total_hits)
}

/// Core pp.79, 196, 200. Ask about the occupant if present, otherwise the terrain.
pub fn is_under_enemy_ecm(board: &Board, mechs: &[Mech], friendly_team: u8, pos: Coord) -> bool {
    let receiver = mechs.iter().find(|r| r.alive && r.walk_on == 0 && r.pos == pos);
    mechs.iter().any(|m| match receiver {
        Some(r) => crate::ecm6::reaches_unit(board, m, friendly_team, r),
        None => crate::ecm6::reaches(board, m, friendly_team, pos),
    })
}

/// A virtual reality piloting pod under hostile ECM allows no weapon attacks (Interstellar Operations: Alternate Eras p.63).
pub fn pod_blinded(board: &Board, mechs: &[Mech], m: &Mech) -> bool {
    m.vr_pod && crate::move_rules::on(crate::move_rules::VR_POD)
        && (crate::mek_c::disrupted(m) || crate::ecm6::around(board, mechs, m).attacker())
}

/// Marks the units whose piloting pod is blinded or whose active probe is jammed where they stand. Call after a change of position or of a suite that a
/// piloting roll may follow.
pub fn refresh_pods(board: &Board, mechs: &mut [Mech]) {
    crate::probe::refresh(board, mechs);
    for i in 0..mechs.len() {
        if mechs[i].vr_pod {
            mechs[i].pod_blind = pod_blinded(board, mechs, &mechs[i]);
        }
    }
}

/// `psr_forecast_mod` of `m`, a copy of a unit of `mechs` at a hex it may move to.
pub fn psr_forecast_at(board: &Board, mechs: &[Mech], m: &Mech) -> i32 {
    if !m.vr_pod {
        return m.psr_forecast_mod();
    }
    let mut there = *m;
    there.pod_blind = pod_blinded(board, mechs, m);
    there.psr_forecast_mod()
}

/// Movement modifier of the best living friendly spotter with line of sight to `target` (indirect LRM fire).
pub fn find_indirect_spotter_mod(
    board: &Board,
    mechs: &[Mech],
    attacker_idx: usize,
    target_idx: usize,
) -> Option<i32> {
    let att = &mechs[attacker_idx];
    let tgt = &mechs[target_idx];
    let mut best_mod: Option<i32> = None;
    for (i, m) in mechs.iter().enumerate() {
        if i == attacker_idx || !m.alive || m.team != att.team || m.shutdown || m.pilot_unconscious || m.charge.is_some()
            || m.tagged.is_some_and(|t| t != target_idx) {
            continue;
        }
        if crate::narc6::carries(m, crate::narc6::HAYWIRE) {
            continue;
        }
        let los = crate::los::combat_los(board, m, tgt);
        if los.has_los {
            // Core p.70: spotter movement plus the intervening terrain on its line of sight; the target hex is added
            // by weapon_to_hit_precomputed.
            let mut smod = m.spotter_move_mod() + los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover)
                - crate::probe::spotter_relief(board, att, m, tgt) - crate::bldsight6::hidden_mod(board, tgt);
            // Core p.70: +1 for a spotter that is expected to attack.
            if crate::game_rules::on(crate::game_rules::SPOTTER_CHOICE) && m.tagged.is_none() && !crate::equipment_rules::console_active(m) // Core p.203
                && mechs.iter().any(|e| e.alive && e.team != m.team && crate::los::combat_los(board, m, e).has_los) {
                smod += 1;
            }
            best_mod = Some(best_mod.map_or(smod, |b| b.min(smod)));
        }
    }
    best_mod
}

/// 2d6 initiative for team 0 against team 1, ties rerolled. Returns `(loser_team, winner_team)`.
pub fn roll_initiative(rng: &mut Rng) -> (u8, u8) {
    loop {
        let r0 = rng.roll_2d6();
        let r1 = rng.roll_2d6();
        if r0 < r1 {
            return (0, 1);
        } else if r1 < r0 {
            return (1, 0);
        }
    }
}

/// Movement order (Core pp.41, 49): the side with more units left moves ceil(remaining / minimum) per sub-round.
/// Immobile units are omitted.
pub fn compute_movement_order(mechs: &[Mech], loser: u8, winner: u8) -> Vec<usize> {
    team_order(mechs, loser, winner, |m| !m.is_immobile())
}

/// Missing both legs prevents movement but not a firing turn. A turn without a target can be passed.
pub fn compute_fire_order(mechs: &[Mech], loser: u8, winner: u8) -> Vec<usize> {
    team_order(mechs, loser, winner, |m| !m.shutdown && !m.pilot_unconscious)
}

/// Core pp.41, 76. Turns come from the actors that survive to this phase. Charges and DFAs belong to the Movement
/// Phase.
pub fn compute_physical_order(board: &Board, mechs: &[Mech], loser: u8, winner: u8) -> Vec<usize> {
    if mechs.iter().any(|a| a.charge.is_some()) {
        return (0..mechs.len()).filter(|&k| mechs[k].alive).collect();
    }
    team_order(mechs, loser, winner, |a| {
        if a.shutdown || a.pilot_unconscious || a.prone { return false; }
        if crate::bldhit6::reaches_structure(board, a) { return true; }
        mechs.iter().any(|b| {
            if !b.alive || a.team == b.team || a.pos.distance(b.pos) != 1 { return false; }
            if kick_to_hit(board, a, b).is_some() { return true; }
            a.physical_twists().iter().copied().any(|twist| {
                (!a.twisted_in_weapon_phase || twist == a.torso_twist) &&
                    ((0..2).any(|arm| punch_to_hit_with_twist(board, a, b, arm, twist).is_some())
                        || (0..3).any(|k| melee_to_hit(board, a, b, k, twist).is_some()))
            })
        })
    })
}

pub fn team_order(mechs: &[Mech], loser: u8, winner: u8, eligible: impl Fn(&Mech) -> bool) -> Vec<usize> {
    let loser_units: Vec<usize> = mechs
        .iter()
        .enumerate()
        .filter(|(_, m)| m.alive && m.team == loser && eligible(m))
        .map(|(i, _)| i)
        .collect();
    let winner_units: Vec<usize> = mechs
        .iter()
        .enumerate()
        .filter(|(_, m)| m.alive && m.team == winner && eligible(m))
        .map(|(i, _)| i)
        .collect();

    let mut order = Vec::with_capacity(loser_units.len() + winner_units.len());
    let mut li = 0;
    let mut wi = 0;
    while li < loser_units.len() || wi < winner_units.len() {
        let rem_l = loser_units.len() - li;
        let rem_w = winner_units.len() - wi;
        if rem_l == 0 {
            order.extend_from_slice(&winner_units[wi..]);
            break;
        }
        if rem_w == 0 {
            order.extend_from_slice(&loser_units[li..]);
            break;
        }
        let minimum = rem_l.min(rem_w);
        let l_take = rem_l.div_ceil(minimum);
        let w_take = rem_w.div_ceil(minimum);
        for _ in 0..l_take {
            order.push(loser_units[li]);
            li += 1;
        }
        for _ in 0..w_take {
            order.push(winner_units[wi]);
            wi += 1;
        }
    }
    order
}

/// Pilot hits. Consciousness is rolled at once in the Movement Phase, at the end of the phase otherwise (Core p.117).
pub fn inflict_pilot_hits(mech: &mut Mech, hits: u8, immediate_con_roll: bool, rng: &mut Rng) {
    if !mech.alive || hits == 0 {
        return;
    }
    if mech.is_tripod() {return crate::big_meks::injury(mech,crate::big_meks::seats(mech),hits,immediate_con_roll,rng);}
    if crate::equipment_rules::crew_hits(mech, hits, immediate_con_roll, rng, true) {
        return;
    }
    mech.pilot_hits = mech.pilot_hits.saturating_add(hits).min(6);
    if mech.pilot_hits >= 6 {
        mech.alive = false;
        return;
    }
    if mech.pilot_unconscious {
        return;
    }
    if immediate_con_roll {
        let tn = consciousness_tn(mech.pilot_hits);
        if rng.roll_2d6() < tn {
            mech.pilot_unconscious = true;
            mech.pilot_ko_this_round = true;
        }
    } else {
        mech.pending_con_roll = true;
    }
}

pub fn resolve_deferred_consciousness(mech: &mut Mech, rng: &mut Rng) {
    if mech.is_tripod() {return crate::big_meks::consciousness(mech,false,rng);}
    if crate::equipment_rules::console_deferred(mech, rng) {
        return;
    }
    if !mech.alive || !mech.pending_con_roll {
        return;
    }
    mech.pending_con_roll = false;
    if mech.pilot_hits >= 6 {
        mech.alive = false;
        return;
    }
    let tn = consciousness_tn(mech.pilot_hits);
    if !mech.pilot_unconscious {
        let fail = rng.roll_2d6() < tn;
        crate::move_rules::log_roll(b'C', mech.id, i32::from(tn), !fail);
        if fail {
            mech.pilot_unconscious = true;
            mech.pilot_ko_this_round = true;
        }
    }
}

pub fn check_pilot_wakeup(mech: &mut Mech, switches: crate::equipment_switches::EquipmentSwitches, rng: &mut Rng) {
    if mech.is_tripod() {
        if !mech.alive {return;}
        let down=mech.pilot_unconscious;
        crate::big_meks::consciousness(mech,true,rng);
        if down && !mech.pilot_unconscious {crate::steps6::woke(mech,switches);}
        return;
    }
    if crate::equipment_rules::console_wakeup(mech, switches, rng) {
        return;
    }
    // Call once, just before the next initiative. A pilot knocked out this turn does not roll (Core pp.40, 117).
    if std::mem::take(&mut mech.pilot_ko_this_round) {
        return;
    }
    if !mech.alive || !mech.pilot_unconscious {
        return;
    }
    let tn = consciousness_tn(mech.pilot_hits);
    if rng.roll_2d6() >= tn {
        mech.pilot_unconscious = false;
        crate::steps6::woke(mech, switches);
    }
}

#[inline]
pub fn roll_psr(mech: &Mech, extra_mod: i32, rng: &mut Rng) -> bool {
    if mech.is_immobile() {
        if crate::fall_risk::watching() { return crate::fall_risk::note_roll(None); }
        crate::move_rules::log_roll(b'P', mech.id, 99, false);
        return false;
    }
    let tn = psr_target(mech, extra_mod);
    if crate::fall_risk::watching() { return crate::fall_risk::note_roll(Some(tn)); }
    let pass = (rng.roll_2d6() as i32) >= tn;
    crate::move_rules::log_roll(b'P', mech.id, tn, pass);
    pass
}

fn psr_target(mech: &Mech, extra_mod: i32) -> i32 {
    // Cockpit modifier: small and torso-mounted cockpits +1 (Core pp.111, 203), VR pod -2 (Interstellar Operations:
    // Alternate Eras p.63).
    let vr = mech.cockpit_psr_mod();
    (mech.piloting as i32) + mech.psr_damage_mod() + mech.weather_psr() + extra_mod + vr
}

/// Ordinary ice modifies only a check that already exists, in the hex where it is resolved. Seatbelt checks have
/// their own rule (p.117).
#[inline]
pub(crate) fn roll_psr_at(board: &Board, mech: &Mech, pos: Coord, event: i32, rng: &mut Rng) -> bool {
    let hex = board.get(pos);
    // On a roof or a deck neither the ice nor the current below counts.
    let below = (hex.ice.is_some() || hex.rapids != 0) && matches!(mech.x6().stand, crate::bld6::ROOF | crate::bld6::DECK);
    let ground = if below { 0 } else { i32::from(hex.ice.is_some()) + crate::ground::current(hex) };
    let pass = roll_psr(mech, event + ground, rng);
    if board.switches.on(crate::equipment_switches::AVALANCHE) {
        crate::terrain6::rolled(mech, if mech.is_immobile() { 0 } else { psr_target(mech, event + ground) }, pass, rng);
    }
    pass
}

/// A fall (Core pp.115, 117): facing unchanged, 1d6 of 1 hits the rear, water halves the damage, seatbelt check at
/// plain Piloting.
pub fn apply_fall(
    board: &Board,
    mech: &mut Mech,
    fall_height: u8,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    apply_fall_arc(board, mech, fall_height, immediate_con_roll, rng, None);
}

/// `apply_fall` with the damage arc fixed by the cause: a unit that falls onto another is hit in the rear (Core
/// p.116). `None` rolls 1d6 (p.115).
pub(crate) fn apply_fall_arc(
    board: &Board,
    mech: &mut Mech,
    fall_height: u8,
    immediate_con_roll: bool,
    rng: &mut Rng,
    forced: Option<Arc>,
) {
    if !mech.alive {
        return;
    }
    mech.prone = true;

    let slides = board.switches.on(crate::equipment_switches::AVALANCHE);
    let cause = if slides { crate::terrain6::failed_roll(mech, rng) } else { 0 };
    if crate::ground::magma(board, mech, mech.pos) == 2 && !crate::bldhit6::aloft(board, mech) {
        (mech.stuck, mech.held_prone) = (true, true);
    }
    let depth = crate::bldsight6::water(board, mech);
    let base_dmg = (mech.fall_damage_on_terra() as u32) * ((fall_height as u32) + 1);
    let total_dmg = mech.weather.fall(if depth > 0 { base_dmg / 2 } else { base_dmg });
    if crate::fall_risk::watching() { return crate::fall_risk::note_fall(total_dmg, fall_height); }
    crate::industrial::fell(mech, fall_height);

    let arc = forced.unwrap_or_else(|| if rng.d6() == 1 { Arc::Rear } else { Arc::Front });
    // Core p.125: in snow beside a lower hex the damage waits for the end of the avalanche (`terrain6::settle`).
    if slides && crate::terrain6::begins(board, mech, fall_height, cause, arc == Arc::Rear) {
        return;
    }

    let hit = HitClass::of(Source::Fall);
    // Core pp.115, 117. Every damage group and the fall check resolve even if an earlier group destroys the unit.
    let ordinary = fall_height == 0;
    let mut rem = total_dmg;
    while rem > 0 && (mech.alive || ordinary) {
        let grp = rem.min(5);
        rem -= grp;
        let (loc, is_rear, tac) = roll_on(board, mech, arc, rng);
        if mech.alive {
            apply_damage_from(board, mech, loc, is_rear, grp, hit, tac, false, immediate_con_roll, rng);
        } else {
            apply_committed_hit_from(board, mech, loc, is_rear, grp, hit, tac, false, immediate_con_roll, rng);
        }
    }

    // Core pp.51, 127. A fall submerges the upper locations in Depth 1; every bare facing floods.
    if depth > 0 {
        for loc in [LOC_HD, LOC_CT, LOC_LT, LOC_RT, LOC_LA, LOC_RA] {
            if is_location_submerged(board,mech,loc) && mech.internal[loc] > 0 && (mech.armor[loc] == 0
                || (matches!(loc, LOC_CT | LOC_LT | LOC_RT) && mech.armor[loc + 7] == 0)) {
                flood_hull(mech, loc);
            }
        }
        // p.127: a fallen 'Mech's bare legs are submerged too
        immerse(board, mech);
    }
    if mech.alive || ordinary {
        let seatbelt_tn = (mech.piloting as i32) + (fall_height as i32);
        let automatic = mech.shutdown || mech.pilot_unconscious
            || mech.all_legs_lost();
        let forced = mech.shutdown || mech.all_legs_lost();
        if mech.is_tripod() {crate::big_meks::fall(mech,seatbelt_tn,forced,immediate_con_roll,rng);}
        else if crate::equipment_rules::console_fall(mech, seatbelt_tn, forced, immediate_con_roll, rng) {
        } else if automatic || (rng.roll_2d6() as i32) < seatbelt_tn {
            inflict_pilot_hits(mech, 1, immediate_con_roll, rng);
        }
    }
}

/// Execute `MoveCandidate` for `mechs[mech_idx]`, with booster and piloting rolls.
pub fn apply_move(
    board: &mut Board,
    mechs: &mut [Mech],
    mech_idx: usize,
    mv: MoveCandidate,
    rng: &mut Rng,
) {
    let mut paid = 0;
    apply_move_recorded(board, mechs, mech_idx, mv, rng, &mut paid);
}

/// As `apply_move`, and records the path already paid. A fall or failed stand with MP left opens a move window (Core
/// p.51).
pub fn apply_move_recorded(
    board: &mut Board,
    mechs: &mut [Mech],
    mech_idx: usize,
    mv: MoveCandidate,
    rng: &mut Rng,
    paid: &mut u8,
) {
    refresh_pods(board, mechs);
    crate::ac6::declare_unjam(&mut mechs[mech_idx], &mv);
    // Before a unit is placed on the map, too: after a failure it chooses again, its entry hex included (Core pp.204, 224).
    let m = &mut mechs[mech_idx];
    if mv.boost != 0 && m.alive && m.charge.is_none() && !crate::map_entry::chooses_again(board, m)
        && !crate::boosters::activate(m, mv.boost, rng) {
        *paid = 0;
        return;
    }
    if mechs[mech_idx].walk_on != 0 {
        crate::map_entry::commit(board, mechs, mech_idx, mv, rng, paid); // Core p.37
    } else if mv.run_path.attack().is_some() && crate::attack_rules::on(crate::attack_rules::CHARGES | crate::attack_rules::DFA) {
        crate::charge_dfa::declare(board, mechs, mech_idx, mv, rng, paid); // Core pp.78-79
    } else if !board.mines.active() && !crate::move_rules::on(crate::move_rules::CONTINUED_MOVE) {
        apply_move_segment(board, mechs, mech_idx, mv, rng, paid);
    } else {
        crate::move_window::apply(board, mechs, mech_idx, mv, rng, paid);
    }
    if !mechs[mech_idx].mid_move() {
        crate::industrial::moved(board, &mut mechs[mech_idx]);
        crate::boosters::settle(board, &mut mechs[mech_idx], rng);
        if crate::terrain6::settle(board, mechs, mech_idx, true, rng) {
            crate::industrial::moved(board, &mut mechs[mech_idx]); // where it came to rest
        }
        end_movement_phase(board, mechs, rng);
    }
    crate::terrain6::none_waits(board, mechs, true, rng);
    refresh_pods(board, mechs);
    if board.mines.active() && !mechs[mech_idx].mid_move() {
        crate::mines6::reveal_in(board, mechs, &mechs[mech_idx]);
    }
}

/// After the last move of the Movement Phase: one roll at +1 for a 'Mech that took 20 or more points in it and stands (Core pp.110,
/// 111). That is one that stood up again after a hard fall, or that a collapse has left standing (p.137). MegaMek rolls then too
/// (`TWPhaseEndManager`).
fn end_movement_phase(board: &mut Board, mechs: &mut [Mech], rng: &mut Rng) {
    if !mechs.iter().any(|m| m.damage_taken_this_phase >= 20)
        || mechs.iter().any(|m| m.alive && !m.is_immobile() && (!m.moved_this_turn || m.mid_move())) {
        return;
    }
    rolls_for_twenty(board, mechs, rng);
}

/// The roll itself, for every unit that owes it.
pub(crate) fn rolls_for_twenty(board: &mut Board, mechs: &mut [Mech], rng: &mut Rng) {
    for i in 0..mechs.len() {
        let m = &mut mechs[i];
        if !m.alive || m.damage_taken_this_phase < 20 { continue; }
        m.damage_taken_this_phase = 0;
        if !m.prone && !crate::charge_dfa::airborne(m) && !crate::industrial::check(board, m, m.pos, 1, rng) {
            apply_fall(board, m, 0, true, rng);
            crate::terrain6::settle(board, mechs, i, true, rng);
        }
    }
}

/// One segment of a move. In an open window the MP, hexes and last step direction carry over (Core p.63).
pub(crate) fn apply_move_segment(
    board: &mut Board,
    mechs: &mut [Mech],
    mech_idx: usize,
    mv: MoveCandidate,
    rng: &mut Rng,
    paid: &mut u8,
) {
    // Core p.102: burning hexes entered are outside heat, not movement heat
    let before = mechs[mech_idx];
    let moves = before.alive && before.charge.is_none();
    let liquid = moves && crate::ground::start(board, &mut mechs[mech_idx], rng);
    let lit = crate::bldmove6::lit(board);
    if moves && mechs[mech_idx].is_immobile() {
        // Core p.117: a knockout from the starting terrain ends the move before its first step.
        *paid = 0;
        mechs[mech_idx].moved_this_turn = true;
    } else {
        run_move_segment(board, mechs, mech_idx, mv, rng, paid);
        crate::bldmove6::landed(board, mechs, &before, mech_idx, &mv, rng);
        crate::terrain6::settle(board, mechs, mech_idx, true, rng);
    }
    let mech = &mut mechs[mech_idx];
    if moves && mv.mode == MoveMode::Jump && mv.run_path.attack().is_none() && mech.move_mode == MoveMode::Jump {
        crate::ground::land(board, mech, rng);
    }
    if liquid {
        crate::ground::stay(board, mech, rng);
    }
    if moves && (liquid || board.in_bounds(before.pos) && board.get(before.pos).acid || crate::ground::harm(board, &before, &mv) > 0) {
        // The checks of this damage, made at the end of the phase
        let standing = !mech.prone;
        movement_checks(board, mech, &before, rng);
        mech.damage_taken_this_phase = before.damage_taken_this_phase;
        if standing && mech.prone {
            crate::move_window::mark_end_of_move_fall();
        }
        crate::terrain6::settle(board, mechs, mech_idx, true, rng);
    }
    crate::fire_smoke::settle_move(lit.as_ref().unwrap_or(board), &before, &mut mechs[mech_idx], &mv, *paid);
}

fn run_move_segment(
    board: &mut Board,
    mechs: &mut [Mech],
    mech_idx: usize,
    mv: MoveCandidate,
    rng: &mut Rng,
    paid: &mut u8,
) {
    *paid = mv.mp_spent;
    let pod = mechs[mech_idx].vr_pod.then(|| mechs.to_vec());
    let enter = |board: &Board, m: &mut Mech, at: Coord| {
        if let Some(all) = &pod {
            let mut there = *m;
            there.pos = at;
            m.pod_blind = pod_blinded(board, all, &there);
        }
    };
    let mech = &mut mechs[mech_idx];
    if !mech.alive || mech.charge.is_some() {
        return;
    }
    let (seed_hexes, seed_back) = mech.mwin.map_or((0, false), |w| (mech.hexes_moved, w.backward));
    mech.moved_this_turn = true;
    mech.run_only = false;
    mech.used_minimum_movement = mv.mode == MoveMode::Run && mv.mp_spent > crate::boosters::run_limit(mech);

    // Core pp.44, 51, 102. A failed stand still uses the declared movement mode.
    if mv.attempt_stand {
        if crate::quad6::stands_without_roll(mech) || crate::industrial::check(board, mech, mech.pos, -1, rng) {
            mech.prone = false;
            if mech.held_prone {
                // On its feet, but not yet out of the magma: its movement ends
                (mech.held_prone, mech.stuck) = (false, true);
                *paid = 2;
                (mech.move_mode, mech.hexes_moved, mech.movement_heat) = (mv.mode, seed_hexes, mv.heat);
                return;
            }
        } else {
            *paid = 2;
            mech.move_mode = mv.mode;
            mech.hexes_moved = seed_hexes;
            mech.movement_heat = mv.heat;
            apply_fall(board, mech, 0, true, rng);
            return;
        }
    }

    mech.move_mode = mv.mode;
    mech.movement_heat = mv.heat;
    // Core p.51: a unit whose move ends prone walks its path standing, then drops.
    let drop = crate::game_rules::on(crate::game_rules::DROP_PRONE) && !mech.prone && mv.end_prone && !mv.attempt_stand
        && matches!(mv.mode, MoveMode::Walk | MoveMode::Run) && (mech.mwin.is_none() || crate::bldmove6::walks_on(board, mech));
    mech.prone = mv.end_prone && !drop;
    let walked = crate::bldmove6::applies(board, mech, &mv);
    if walked && !crate::bldmove6::walk(board, mechs, mech_idx, &mv, seed_hexes, seed_back, rng, paid) {
        return;
    }
    let mech = &mut mechs[mech_idx];

    let allowance = crate::move_window::mode_limit(mech);
    let planned = mv.mp_spent.saturating_add(mech.mwin.map_or(0, |w| w.paid));
    // Core pp.46, 63, 115. Resolve each backward grade change at its
    // own step. A failed climb spends the MP but never enters the upper hex.
    if !walked && mv.mode == MoveMode::Walk && !mech.prone {
        let mut prior = mech.pos;
        let mut distance = seed_hexes;
        let mut reversed = seed_back;
        for (next, facing, back, before) in mv.run_path.steps(mech.pos, mech.facing, mv.attempt_stand) {
            let a = board.get(prior);
            let b = board.get(next);
            let start = a.floor_elevation();
            let finish = b.floor_elevation();
            let traversed = if back == reversed { distance + 1 } else { 1 };
            enter(board, mech, next);
            // MegaMek leaves rapids out of the roll for a backward level change
            if back && start != finish && !crate::industrial::check(board, mech, next, -crate::ground::current(b), rng) {
                *paid = before + crate::movement::step_mp_on(board, prior, next, 2).expect("validated ground step");
                mech.pos = if finish > start { prior } else { next };
                mech.facing = facing;
                mech.hexes_moved = if finish > start { distance } else { traversed };
                if finish <= start && crate::mines6::enter(board, mech, next, true, rng) { return; }
                apply_fall(board, mech, 0, true, rng);
                return;
            }
            if crate::mines6::step(board, mech, next, allowance, planned, rng) {
                *paid = before + crate::movement::step_mp_on(board, prior, next, 2).expect("validated step");
                mech.hexes_moved = traversed;
                mech.facing = facing;
                return;
            }
            // Core pp.46, 113, 122: rubble and sand roll at their own step.
            let rolls = if board.has_records() { crate::ground::step_rolls_on(board, prior, next) }
                else { crate::ground::step_rolls(a, b) };
            if (0..rolls).any(|_| !crate::industrial::check(board, mech, next, 0, rng)) {
                *paid = before + crate::movement::step_mp_on(board, prior, next, 2).expect("validated ground step");
                mech.pos = next;
                mech.facing = facing;
                mech.hexes_moved = traversed;
                apply_fall(board, mech, 0, true, rng);
                return;
            }
            if deep_entry(board, mech, next) {
                *paid = before + crate::movement::step_mp_on(board, prior, next, 2).expect("validated step");
                mech.facing = facing;
                mech.hexes_moved = traversed;
                apply_fall(board, mech, 0, true, rng);
                return;
            }
            // A previously stripped leg floods on immersion, without a roll.
            if b.water > 0 && crate::quad6::bare_leg(mech) {
                for &leg in crate::quad6::legs(mech) {
                    if mech.leg_armor(leg) == 0 { flood_leg(mech, leg); }
                }
                *paid = before + crate::movement::step_mp_on(board, prior, next, 2).expect("validated step");
                mech.pos = next;
                mech.facing = facing;
                mech.hexes_moved = traversed;
                apply_fall(board, mech, 0, true, rng);
                return;
            }
            crate::ground::enter(board, mech, next, 6, true, rng);
            if mech.is_immobile() {
                mech.pos = next;
                mech.facing = facing;
                *paid = before + crate::movement::step_mp_on(board, prior, next, 2).expect("validated ground step");
                mech.hexes_moved = traversed;
                return;
            }
            distance = traversed;
            prior = next;
            reversed = back;
        }
    }

    // Core pp.45, 51, 113, 122, 124. Each water, rubble or sand entry of a declared run rolls at its own step, each change of
    // facing in mud after it.
    if !walked && !mech.prone && mv.mode == MoveMode::Run && (board.mines.active() || mv.entered_water || crate::ground::count(board, mech, &mv) > 0 || crate::ground::harm(board, mech, &mv) > 0) {
        let entries = mv.run_path.steps(mech.pos, mech.facing, mv.attempt_stand);
        let mut distance = seed_hexes;
        let mut previous = mech.pos;
        let mut turns = mv.run_path.turns(mech.pos, mech.facing, mv.attempt_stand).peekable();
        let trips = !mech.is_quad() && !mech.is_tripod(); // Core p.239: no roll in mud
        for (pos, facing, _, before) in entries {
            while let Some((at, to, spent)) = turns.next_if(|t| t.2 <= before) {
                if trips && crate::ground::muddy(board.get(at)) && !crate::industrial::check(board, mech, at, crate::ground::MUD_ROLL, rng) {
                    (*paid, mech.pos, mech.facing, mech.hexes_moved) = (spent, at, to, distance);
                    apply_fall(board, mech, 0, true, rng);
                    return;
                }
            }
            distance += 1;
            let from = previous;
            previous = pos;
            enter(board, mech, pos);
            if crate::mines6::step(board, mech, pos, allowance, planned, rng) {
                *paid = before + crate::movement::step_mp_on(board, from, pos, 2).expect("validated step");
                mech.hexes_moved = distance;
                mech.facing = facing;
                return;
            }
            let rolls = crate::ground::step_rolls_on(board, from, pos);
            if (0..rolls).any(|_| !crate::industrial::check(board, mech, pos, 0, rng))
                || board.get(pos).water > 0 && !crate::industrial::water_check(board, mech, pos, rng) {
                *paid = before + crate::movement::step_mp_on(board, from, pos, 2)
                    .expect("validated entry");
                mech.pos = pos;
                mech.facing = facing;
                mech.hexes_moved = distance;
                apply_fall(board, mech, 0, true, rng);
                return;
            }
            crate::ground::enter(board, mech, pos, 6, true, rng);
            if mech.is_immobile() {
                mech.pos = pos;
                mech.facing = facing;
                *paid = before + crate::movement::step_mp_on(board, from, pos, 2).expect("validated step");
                mech.hexes_moved = distance;
                return;
            }
            if deep_entry(board, mech, pos) {
                *paid = before + crate::movement::step_mp_on(board, from, pos, 2).expect("validated step");
                mech.facing = facing;
                mech.hexes_moved = distance;
                apply_fall(board, mech, 0, true, rng);
                return;
            }
            // Core pp.51, 127: a bare leg floods when a run enters water, after the entry roll.
            if crate::game_rules::on(crate::game_rules::RUN_FLOODS_LEG) && board.get(pos).water > 0
                && crate::quad6::bare_leg(mech)
            {
                for &leg in crate::quad6::legs(mech) {
                    if mech.leg_armor(leg) == 0 { flood_leg(mech, leg); }
                }
                *paid = before + crate::movement::step_mp_on(board, from, pos, 2).expect("validated step");
                mech.pos = pos;
                mech.facing = facing;
                mech.hexes_moved = distance;
                apply_fall(board, mech, 0, true, rng);
                return;
            }
        }
        for (at, to, spent) in turns {
            if trips && crate::ground::muddy(board.get(at)) && !crate::industrial::check(board, mech, at, crate::ground::MUD_ROLL, rng) {
                (*paid, mech.pos, mech.facing, mech.hexes_moved) = (spent, at, to, distance);
                apply_fall(board, mech, 0, true, rng);
                return;
            }
        }
        debug_assert_eq!(distance, mv.hexes_moved, "incomplete run path");
    }
    mech.pos = mv.dest;
    enter(board, mech, mv.dest);
    mech.facing = mv.facing;
    mech.hexes_moved = mv.hexes_moved;
    crate::bldmove6::alight(board, mech, &mv);
    if drop {
        // Core pp.51, 113: a run that owes a gyro or leg roll makes it standing, in the hex of the drop.
        if crate::game_rules::on(crate::game_rules::PLAYER_CHOICES) && mv.mode == MoveMode::Run && mv.hexes_moved > 0 && mv.run_path.attack().is_none() {
            let checks = u8::from(mech.gyro_forces_running_psr()) + mech.legs_forcing_running_psr();
            for _ in 0..checks {
                if !crate::industrial::check(board, mech, mech.pos, 0, rng) {
                    apply_fall(board, mech, 0, true, rng);
                    crate::move_window::mark_end_of_move_fall();
                    return;
                }
            }
        }
        // No falling damage (p.51). Prone in Depth 1 is fully submerged (p.67), so bare locations flood (p.127).
        mech.prone = true;
        crate::game_rules::count(crate::game_rules::C_DROP_PRONE);
        crate::move_window::mark_drop();
        if crate::bldsight6::water(board, mech) > 0 {
            for loc in [LOC_HD, LOC_CT, LOC_LT, LOC_RT, LOC_LA, LOC_RA] {
                if is_location_submerged(board,mech,loc) && mech.internal[loc] > 0 && (mech.armor[loc] == 0
                    || (matches!(loc, LOC_CT | LOC_LT | LOC_RT) && mech.armor[loc + 7] == 0)) {
                    flood_hull(mech, loc);
                }
            }
            immerse(board, mech);
        }
        return;
    }

    // Running with a damaged gyro or hip or a destroyed leg: rolled after the move (Core p.113), or after the charge
    // (p.78).
    if !mech.prone && mv.mode == MoveMode::Run && mv.hexes_moved > 0 && mv.run_path.attack().is_none() {
        let checks = u8::from(mech.gyro_forces_running_psr()) + mech.legs_forcing_running_psr();
        for _ in 0..checks {
            if !crate::industrial::check(board, mech, mech.pos, 0, rng) {
                apply_fall(board, mech, 0, true, rng);
                // A fall here ends the move; no window opens (Core p.113).
                crate::move_window::mark_end_of_move_fall();
                return;
            }
        }
    }

    // Jump landing with gyro, leg or actuator damage
    if !mech.prone && mv.mode == MoveMode::Jump {
        let checks = (if mech.gyro_hits > 0 { 1 } else { 0 }) + mech.legs_forcing_landing_psr();
        for _ in 0..checks {
            if !crate::industrial::check(board, mech, mech.pos, mech.gyro_landing_mod(), rng) {
                apply_fall(board, mech, 0, true, rng);
                return;
            }
        }
        // Entity.checkLandingWithPrototypeJJ, after the damage rolls.
        if mech.x6().prototype_jets == 1 && !roll_psr_at(board, mech, mech.pos, 3, rng) {
            apply_fall(board, mech, 0, true, rng);
            return;
        }
        if crate::ground::falls_in_strange_gravity(board, mech, 0, rng) {
            apply_fall(board, mech, 0, true, rng);
            return;
        }
        // The ordinary wind modifier is already in the base PSR. Do not add it twice.
        if mech.in_wind() && !roll_psr_at(board, mech, mech.pos, 0, rng) {
            apply_fall(board, mech, 1, true, rng);
            return;
        }
        // Core p.50: only the landing hex matters. A failed entry falls the full depth to the bottom before the water
        // reduction.
        let here = crate::bldbridge6::underfoot(board, mech);
        let depth = here.water;
        if depth > 0 && !crate::industrial::water_check(board, mech, mech.pos, rng) {
            apply_fall(board, mech, depth, true, rng);
        } else if crate::ground::landing_rolls(here, mv.hexes_moved) && !crate::industrial::check(board, mech, mech.pos, 0, rng) {
            // Core pp.50, 122: on the ground, which may be the bottom of the water, a fall of no levels
            apply_fall(board, mech, 0, true, rng);
        } else if crate::game_rules::on(crate::game_rules::ENTRY_FLOODS) && crate::move_paths::floods_standing(mech, depth) {
            // Core p.127: a landing in water floods bare submerged locations (Depth 1: legs; Depth 2+: all). A
            // flooded leg makes the 'Mech fall.
            crate::game_rules::count(crate::game_rules::C_BREACH_WATER);
            if immerse(board, mech) {
                apply_fall(board, mech, 0, true, rng);
            }
        }
    }
}

/// sim_61603 (STREAK_USED, bit R19; owner's request 19 Dec): a Streak that does not lock spends no heat and no ammunition
/// but was still fired: its arm cannot punch, club or push and its leg cannot kick this turn (Core p.77: a limb whose
/// weapon fired). MegaMek marks it used either way (`StreakHandler.useAmmo` calls `setDone()`, after an official
/// ruling). move_rules and attack_rules, and game_rules without R19: the limb stays free, as before.
pub(crate) fn streak_unlocked(m: &mut Mech, loc: usize) {
    crate::cooling6::note_shot(m);
    if !crate::game_rules::on(crate::game_rules::DISPLACEMENT_ORDER) {
        return;
    }
    match loc {
        LOC_LA => m.arm_fired_this_turn[0] = true,
        LOC_RA => m.arm_fired_this_turn[1] = true,
        LOC_LL | LOC_RL => m.leg_fired_this_turn[usize::from(loc == LOC_RL)] = true,
        _ => {}
    }
}

/// Core pp.51, 127: the entry hex of a unit that walks on floods what is bare and submerged there. True if that costs a leg or the
/// unit.
pub(crate) fn walk_on_floods(board: &Board, mech: &mut Mech) -> bool {
    crate::move_paths::floods_standing(mech, crate::bldsight6::water(board, mech)) && (immerse(board, mech) || !mech.alive)
}

/// Core pp.51, 127: a standing step into Depth 2+ floods every bare location. True if the move ends there; the unit
/// is then at `at`.
pub(crate) fn deep_entry(board: &Board, mech: &mut Mech, at: Coord) -> bool {
    if !crate::game_rules::on(crate::game_rules::ENTRY_FLOODS) || board.get(at).water < 2 || !crate::move_paths::bare_upper(mech) {
        return false;
    }
    crate::game_rules::count(crate::game_rules::C_BREACH_WATER);
    let keep = mech.pos;
    mech.pos = at;
    if immerse(board, mech) || !mech.alive {
        return true;
    }
    mech.pos = keep;
    false
}

/// 2d6 Hit Location Table for the front, left, right and rear arcs.
pub fn roll_hit_location(arc: Arc, rng: &mut Rng) -> (usize, bool, bool) {
    let roll = crate::keyed_dice::even_2d6(crate::keyed_dice::LOCATION).unwrap_or_else(|| rng.roll_2d6());
    match arc {
        Arc::Front => match roll {
            2 => (LOC_CT, false, true),
            3 | 4 => (LOC_RA, false, false),
            5 => (LOC_RL, false, false),
            6 => (LOC_RT, false, false),
            7 => (LOC_CT, false, false),
            8 => (LOC_LT, false, false),
            9 => (LOC_LL, false, false),
            10 | 11 => (LOC_LA, false, false),
            _ => (LOC_HD, false, false),
        },
        Arc::Rear => match roll {
            2 => (LOC_CT, true, true),
            3 | 4 => (LOC_RA, true, false),
            5 => (LOC_RL, true, false),
            6 => (LOC_RT, true, false),
            7 => (LOC_CT, true, false),
            8 => (LOC_LT, true, false),
            9 => (LOC_LL, true, false),
            10 | 11 => (LOC_LA, true, false),
            _ => (LOC_HD, true, false),
        },
        Arc::Left => match roll {
            2 => (LOC_LT, false, true),
            3 | 6 => (LOC_LL, false, false),
            4 | 5 => (LOC_LA, false, false),
            7 => (LOC_LT, false, false),
            8 => (LOC_CT, false, false),
            9 => (LOC_RT, false, false),
            10 => (LOC_RA, false, false),
            11 => (LOC_RL, false, false),
            _ => (LOC_HD, false, false),
        },
        Arc::Right => match roll {
            2 => (LOC_RT, false, true),
            3 | 6 => (LOC_RL, false, false),
            4 | 5 => (LOC_RA, false, false),
            7 => (LOC_RT, false, false),
            8 => (LOC_CT, false, false),
            9 => (LOC_LT, false, false),
            10 => (LOC_LA, false, false),
            11 => (LOC_LL, false, false),
            _ => (LOC_HD, false, false),
        },
    }
}

/// Core pp.90, 203. Only a new strike rerolls. Excess from the hit
/// destroying the head is lost, and a destroyed unit stays destroyed.
#[inline]
pub(crate) fn reroll_head(m: &Mech, loc: usize) -> bool {
    loc == LOC_HD && m.internal[LOC_HD] == 0 && m.alive && m.torso_cockpit()
}

#[inline]
pub(crate) fn roll_on(board: &Board, target: &Mech, arc: Arc, rng: &mut Rng) -> (usize, bool, bool) {
    roll_on_with_cover(board, target, arc, false, rng)
}

pub(crate) fn roll_on_with_cover(board: &Board, target: &Mech, arc: Arc, cover: bool, rng: &mut Rng) -> (usize, bool, bool) {
    loop {
        let at = roll_hit_location(arc, rng);
        if at.2 && board.floating_crits {
            // Core p.95: a second 2 supplies the corresponding torso without another TAC.
            loop {
                let (loc, rear, _) = roll_hit_location(arc, rng);
                if !(reroll_head(target, loc) || cover && target.is_leg(loc)) {
                    return (crate::big_meks::reroll(target, arc, loc, rng), rear, true);
                }
            }
        }
        if !reroll_head(target, at.0) {
            return (crate::big_meks::reroll(target, arc, at.0, rng), at.1, at.2);
        }
    }
}

/// `roll_hit_location` for a hit of `points` on `target`. A bot's simulated round may count a kill through the head by its chance
/// (`keyed_dice::Mode::heads`); then the head is not rolled.
#[inline]
fn roll_volley_location(board: &Board, arc: Arc, target: &Mech, cover: bool, id: usize, points: u32, rng: &mut Rng) -> (usize, bool, bool) {
    let mut at = roll_on_with_cover(board, target, arc, cover, rng);
    if points >= u32::from(target.armor[LOC_HD]) + u32::from(target.internal[LOC_HD]) && target.alive && !target.torso_cockpit()
        && if board.floating_crits {
            let exposed = if cover { 1.0 - f64::from(crate::quad6::leg_hit_frac(target, arc)) } else { 1.0 };
            crate::keyed_dice::fatal_head_chance(id, (1.0 + 1.0 / (36.0 * exposed)) / 36.0)
        } else {
            crate::keyed_dice::fatal_head(id)
        }
    {
        while at.0 == LOC_HD {
            at = roll_on_with_cover(board, target, arc, cover, rng);
        }
    }
    at
}

/// Fraction of hits that strike the legs: 8/36 from front or rear, 9/36 from a side.
#[inline]
pub const fn leg_hit_frac(arc: Arc) -> f32 {
    match arc {
        Arc::Front | Arc::Rear => 8.0 / 36.0,
        Arc::Left | Arc::Right => 9.0 / 36.0,
    }
}

/// Fraction of hits on the centre torso and each side torso: `(ct, lt, rt)`.
#[inline]
pub const fn torso_hit_fracs(arc: Arc) -> (f32, f32, f32) {
    match arc {
        Arc::Front | Arc::Rear => (7.0 / 36.0, 5.0 / 36.0, 5.0 / 36.0),
        Arc::Left => (5.0 / 36.0, 7.0 / 36.0, 4.0 / 36.0),
        Arc::Right => (5.0 / 36.0, 4.0 / 36.0, 7.0 / 36.0),
    }
}

/// Punch Hit Location Table (Core p.81).
pub fn roll_punch_location(arc: Arc, rng: &mut Rng) -> (usize, bool) {
    let r = rng.d6();
    match arc {
        Arc::Front | Arc::Rear => {
            let rear = arc == Arc::Rear;
            match r {
                1 => (LOC_RA, rear),
                2 => (LOC_RT, rear),
                3 => (LOC_CT, rear),
                4 => (LOC_LT, rear),
                5 => (LOC_LA, rear),
                _ => (LOC_HD, rear),
            }
        }
        Arc::Left => match r {
            1 | 2 => (LOC_LT, false),
            3 => (LOC_CT, false),
            4 | 5 => (LOC_LA, false),
            _ => (LOC_HD, false),
        },
        Arc::Right => match r {
            1 | 2 => (LOC_RT, false),
            3 => (LOC_CT, false),
            4 | 5 => (LOC_RA, false),
            _ => (LOC_HD, false),
        },
    }
}

pub fn kick_with_facing(arc: Arc, rng: &mut Rng) -> (usize, bool) {
    (roll_kick_location(arc, rng), arc == Arc::Rear)
}

pub fn roll_kick_location(arc: Arc, rng: &mut Rng) -> usize {
    let face = rng.d6();
    match arc {
        Arc::Left => LOC_LL,
        Arc::Right => LOC_RL,
        Arc::Front | Arc::Rear => {
            if face <= 3 {
                LOC_RL
            } else {
                LOC_LL
            }
        }
    }
}

/// Water depth under a unit; none while it is in the air for a DFA (Core pp.79-80).
#[inline]
pub(crate) fn water_under(board: &Board, mech: &Mech) -> u8 {
    // Only a unit with a charge or DFA order can be in the air: that is asked first, before the rule switches.
    if mech.charge.is_some() && crate::attack_rules::on(crate::attack_rules::AIRBORNE_IS_DRY) && crate::charge_dfa::airborne(mech) { 0 } else { crate::bldsight6::water(board, mech) }
}

#[inline]
pub(crate) fn is_location_submerged(board: &Board, mech: &Mech, loc: usize) -> bool {
    let water = water_under(board, mech);
    if water == 0 {
        return false;
    }
    if water >= mech.height_levels() {
        true
    } else {
        mech.is_leg(loc)
    }
}

/// Destroy a location, its attached limb, and the engine slots of a side torso.
pub fn destroy_location(mech: &mut Mech, loc: usize) {
    if mech.internal[loc] == 0 {
        return;
    }
    mech.internal[loc] = 0;
    mech.armor[loc] = 0;
    match loc {
        LOC_CT => {
            mech.armor[ARMOR_CTR] = 0;
            mech.alive = false;
        }
        LOC_HD if mech.torso_cockpit() => {
            // Core pp.90, 203: with a torso-mounted cockpit, losing the head kills neither the unit nor its
            // MechWarrior.
            disable_location_equipment(mech, LOC_HD);
        }
        LOC_HD => {
            mech.alive = false;
            mech.pilot_hits = 6;
            mech.pending_con_roll = false;
        }
        LOC_LT => {
            mech.armor[ARMOR_LTR] = 0;
            disable_location_equipment(mech, LOC_LT);
            mech.record_engine_damage(LOC_LT, true);
            crate::equipment_rules::leave_limb(mech, LOC_LA); // p.79: the arm falls into the hex
            crate::cooling6::limb_off(mech, LOC_LA);
            if mech.internal[LOC_LA] > 0 {
                mech.internal[LOC_LA] = 0;
                mech.armor[LOC_LA] = 0;
                disable_location_equipment(mech, LOC_LA);
            }
        }
        LOC_RT => {
            mech.armor[ARMOR_RTR] = 0;
            disable_location_equipment(mech, LOC_RT);
            mech.record_engine_damage(LOC_RT, true);
            crate::equipment_rules::leave_limb(mech, LOC_RA); // p.79
            crate::cooling6::limb_off(mech, LOC_RA);
            if mech.internal[LOC_RA] > 0 {
                mech.internal[LOC_RA] = 0;
                mech.armor[LOC_RA] = 0;
                disable_location_equipment(mech, LOC_RA);
            }
        }
        _ => {
            disable_location_equipment(mech, loc);
        }
    }
}

fn disable_location_equipment(mech: &mut Mech, loc: usize) {
    let count = mech.crit_counts[loc] as usize;
    for s in 0..count {
        if mech.crit_hit[loc][s] {
            continue;
        }
        if mech.bins_flooded(loc) {
            // A location already disabled must not lose its sinks or jets a second time.
            match mech.crits[loc][s] {
                CritSlot::Weapon(idx) => mech.weapons[idx as usize].destroyed = true,
                CritSlot::Ammo(idx) => {
                    mech.ammo[idx as usize].shots = 0;
                    mech.ammo[idx as usize].destroyed = true;
                }
                _ => {}
            }
            mech.crit_hit[loc][s] = true;
            continue;
        }
        stop_component(mech, loc, s);
    }
}

/// The effect of losing one slot with its location, destroyed or breached (Core pp.90, 127). The slot counts as hit.
fn stop_component(mech: &mut Mech, loc: usize, s: usize) {
    if matches!(mech.crits[loc][s], CritSlot::HeatSink | CritSlot::CompactPair | CritSlot::DisabledSink | CritSlot::DisabledPair) {
        mech.hit_sink_slot(loc, s);
        return;
    }
    mech.crit_hit[loc][s] = true;
    match mech.crits[loc][s] {
        // Core p.203: a torso-mounted cockpit's head sensors count as hit once the head is gone, and its life support is in the
        // side torsos.
        CritSlot::Sensors if crate::game_rules::on(crate::game_rules::TORSO_COCKPIT) => mech.sensor_hits = mech.sensor_hits.saturating_add(1),
        CritSlot::LifeSupport if crate::game_rules::on(crate::game_rules::TORSO_COCKPIT) => mech.life_support_hit = true,
        CritSlot::JumpJet => mech.hit_jet_slot(loc, s),
        CritSlot::JumpBooster => mech.x6_mut().jump_booster = 0,
        CritSlot::PrototypeSink(index) => crate::mek_b_weapons::lose_sink(mech, loc, s, index),
        CritSlot::Weapon(w_idx) => {
            mech.weapons[w_idx as usize].destroyed = true;
        }
        CritSlot::Ammo(a_idx) => {
            let bin = mech.ammo[a_idx as usize];
            if !bin.destroyed && bin.wtype.is_ams_ammo() {
                mech.ams_ammo = mech.ams_ammo.saturating_sub(bin.shots);
            }
            mech.ammo[a_idx as usize].destroyed = true;
            mech.ammo[a_idx as usize].shots = 0;
        }
        CritSlot::ECM => {
            mech.has_ecm = false;
            mech.stealth_active = false;
            mech.has_bap &= !mech.probe_in_suite;
        }
        CritSlot::BAP => mech.has_bap = false,
        CritSlot::AMS => mech.lose_ams(loc),
        CritSlot::ArtemisIV(i) => mech.weapons[i as usize].has_artemis_iv = false,
        CritSlot::MASC => mech.boosters[0].works = false,
        CritSlot::Supercharger => mech.boosters[1].works = false,
        CritSlot::ArtemisV(i) => mech.weapons[i as usize].artemis_v = false,
        CritSlot::TargetingComputer => mech.has_targeting_computer = false,
        CritSlot::Melee(arm) => mech.melee_weapon[arm as usize] = MeleeWeapon::None,
        CritSlot::Claw(arm) => mech.claw[arm as usize] = false,
        slot @ CritSlot::StealthSystem(_) => crate::stealth6::slot_lost(mech, slot),
        CritSlot::Apollo(i) => mech.weapons[i as usize].has_apollo = false,
        CritSlot::Capacitor(i) => crate::special6::capacitor_lost(mech, i as usize),
        CritSlot::PointDefence(i) => mech.x6_mut().pd[i as usize].destroyed = 1,
        CritSlot::BlueShield => crate::pd6::shield_lost(mech),
        slot @ (CritSlot::CoolantPod | CritSlot::RadicalSink | CritSlot::PartialWing | CritSlot::SuperCooledMyomer) => crate::cooling6::lost_slot(mech, slot),
        CritSlot::Aes => crate::gear6::aes_lost(mech, loc),
        CritSlot::HarJel => mech.x6_mut().harjel[loc] = 0,
        CritSlot::Insulator(w) => mech.x6_mut().mounts[w as usize].flags &= !crate::mek_c::INSULATED,
        CritSlot::PulseModule(w) => crate::mek_group_d::module_lost(mech, w as usize),
        CritSlot::EmergencyCoolant => crate::mek_group_d::coolant_lost(mech),
        CritSlot::Modular(face) if mech.internal[loc] == 0 => crate::mek_c::set_panel(mech, usize::from(face / 11), 0),
        CritSlot::ChainDrape if mech.internal[loc] == 0 => mech.x6_mut().mek_c1 &= !crate::mek_c::DRAPE,
        // Their rules ask for the location. Spikes and a lowered shield work in a breached one (Core pp.195-196).
        CritSlot::Talon(_) | CritSlot::Spikes(_) | CritSlot::Shield(_) | CritSlot::Reactive | CritSlot::QuadTurret | CritSlot::Inert => {}
        _ => {}
    }
}

/// One critical hit in `loc` that never transfers: MASC's (Core p.204).
pub(crate) fn apply_random_crit_in_loc(
    board: &Board,
    mech: &mut Mech,
    loc: usize,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    // Core p.202: "any critical hit that would have been applied to such a slot forces a second 2D6 roll".
    match crate::armour6::reactive_award(board, mech, loc, immediate_con_roll, rng) {
        Some(crate::armour6::Award::Slot(k)) => return apply_single_crit(board, mech, loc, k, immediate_con_roll, rng),
        Some(crate::armour6::Award::Spent | crate::armour6::Award::Transfers) => return,
        None => {}
    }
    let mut avail = [0usize; 12];
    let mut n = 0usize;
    let cnt = mech.crit_counts[loc] as usize;
    for s in 0..cnt {
        if crate::armour6::open_slot(mech, loc, s) {
            avail[n] = s;
            n += 1;
        }
    }
    if n > 0 {
        let slot_idx = avail[rng.gen_range(n)];
        apply_single_crit(board, mech, loc, slot_idx, immediate_con_roll, rng);
    }
}

// Reroll empty slots as MegaMek does: a direct draw over eligible slots would change the mapping of the dice.
fn pick_record_slot(mech: &Mech, loc: usize, rng: &mut Rng) -> usize {
    let extent = if loc == LOC_HD || mech.is_leg(loc) { 6 } else { 12 };
    let extent = extent.max(mech.crit_counts[loc] as usize);
    loop {
        let k = rng.gen_range(extent);
        if k < mech.crit_counts[loc] as usize && crate::armour6::open_slot(mech, loc, k) {
            return k;
        }
    }
}

fn begin_attack_critical_scope(m: &mut Mech) {
    m.attack_crit_start = 0;
    for loc in 0..8 {
        if (0..m.crit_counts[loc] as usize).any(|k| crate::armour6::open_slot(m, loc, k)) {
            m.attack_crit_start |= 1 << loc;
        }
    }
}

/// 2d6 critical hit check on `loc`; `crit_mod` is -1 for CASE II. Reinforced structure adds its own -1.
pub(crate) fn roll_critical_check_mod(
    board: &Board,
    mech: &mut Mech,
    mut loc: usize,
    crit_mod: i32,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    if !mech.alive {
        return;
    }
    let roll = (rng.roll_2d6() as i32) + crit_mod + crate::struct6::check_mod(mech);
    let num_crits = match roll {
        i32::MIN..=7 => 0,
        8..=9 => 1,
        10..=11 => 2,
        _ => {
            if matches!(loc, LOC_HD | LOC_LA | LOC_RA | LOC_LL | LOC_RL) {
                if crate::gear6::joint_holds(mech, loc) {
                    return;
                }
                crate::equipment_rules::leave_limb(mech, loc); // p.79: a blown-off limb stays in the hex
                crate::cooling6::limb_off(mech, loc);
                destroy_location(mech, loc);
                return;
            }
            if roll >= 14 && mech.x6().industrial() { 4 } else { 3 }
        }
    };

    let mut armour_went_off = false;
    'awards: for assigned in 0..num_crits {
        let cockpit_lost = assigned > 0 && loc == LOC_HD
            && mech.crits[loc].iter().enumerate().any(|(i, &slot)|
                slot == CritSlot::Cockpit && mech.crit_hit[loc][i]);
        if !mech.alive && (mech.internal[loc] == 0 || (mech.engine_hits < mech.engine_limit() && !cockpit_lost)) {
            return;
        }
        let mut target_loc = loc;
        // Core p.202: in a location with reactive slots alone each critical hit makes its roll and transfers by itself.
        let mut alone = false;
        let chosen_slot = loop {
            match crate::armour6::reactive_award(board, mech, target_loc, immediate_con_roll, rng) {
                Some(crate::armour6::Award::Slot(k)) => break Some((target_loc, k)),
                Some(crate::armour6::Award::Spent) => {
                    loc = target_loc;
                    armour_went_off = true;
                    continue 'awards;
                }
                Some(crate::armour6::Award::Transfers) => {
                    if !alone {
                        loc = target_loc;
                    }
                    alone = true;
                }
                None => {}
            }
            if (0..mech.crit_counts[target_loc] as usize).any(|k| crate::armour6::open_slot(mech, target_loc, k)) {
                break Some((target_loc, pick_record_slot(mech, target_loc, rng)));
            }
            // Core pp.88, 95: no transfer from a location that was eligible when the phase began, even if an earlier
            // attack emptied it.
            if (assigned != 0 && !armour_went_off && !alone) || mech.attack_crit_start & (1 << target_loc) != 0 {
                if alone {
                    continue 'awards;
                }
                return;
            }
            match inward_location(target_loc) {
                Some(inward) => target_loc = inward,
                None => break None,
            }
        };

        let Some((cloc, slot_idx)) = chosen_slot else {
            if alone {
                continue 'awards;
            }
            return;
        };
        if !alone {
            loc = cloc;
        }
        if crate::gear6::absorbs(mech, cloc, slot_idx) {
            continue;
        }
        apply_single_crit(board, mech, cloc, slot_idx, immediate_con_roll, rng);
    }
}

pub(crate) fn roll_critical_check(
    board: &Board,
    mech: &mut Mech,
    loc: usize,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    roll_critical_check_mod(board, mech, loc, 0, immediate_con_roll, rng);
}

pub(crate) fn apply_single_crit(
    board: &Board,
    mech: &mut Mech,
    loc: usize,
    slot_idx: usize,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    let slot = mech.crits[loc][slot_idx];
    if (mech.leg_flooded(loc) || mech.hull_breached(loc)) && !matches!(slot, CritSlot::Ammo(_)) {
        mech.crit_hit[loc][slot_idx] = true;
        // Core pp.127, 195-196: spikes and a lowered shield work in a breached location, so their critical hits count too.
        if !mech.x6_empty() {
            crate::melee6::crit(mech, loc, slot);
        }
        return;
    }
    // Core p.183: the first critical hit on an autocannon does not destroy it.
    if let CritSlot::Weapon(w_idx) = slot {
        let w = &mut mech.weapons[w_idx as usize];
        if w.wtype.is_autocannon() && !w.ac_damaged {
            w.ac_damaged = true;
            if w.wtype.spec().crit_slots > 1 {
                mech.crit_hit[loc][slot_idx] = true;
            }
            return;
        }
    }

    if matches!(slot, CritSlot::HeatSink | CritSlot::CompactPair | CritSlot::DisabledSink | CritSlot::DisabledPair) {
        mech.hit_sink_slot(loc, slot_idx);
        return;
    }
    if let CritSlot::ExtendedFuelTank(first) = slot {
        let explode = !mech.crit_hit[loc][slot_idx] && crate::mek_coverage_a::fuel_available(mech, loc, first);
        mech.crit_hit[loc][slot_idx] = true;
        if explode {
            apply_internal_explosion(board, mech, loc, crate::mek_coverage_a::FUEL_BLAST, immediate_con_roll, rng);
        }
        return;
    }
    mech.crit_hit[loc][slot_idx] = true;
    // Talons, spikes, shields; an actuator hit wears the shield on its arm as well.
    if !mech.x6_empty() && crate::melee6::crit(mech, loc, slot) {
        return;
    }

    match slot {
        CritSlot::Empty | CritSlot::HeatSink | CritSlot::CompactPair | CritSlot::DisabledSink | CritSlot::DisabledPair | CritSlot::C3Slave | CritSlot::C3 | CritSlot::AntiPersonnelPod | CritSlot::ExtendedFuelTank(_) => {}
        // `melee6::crit` has seen to talons, spikes and shields. No critical hit falls on a reactive slot.
        CritSlot::Talon(_) | CritSlot::Spikes(_) | CritSlot::Shield(_) | CritSlot::Reactive | CritSlot::Inert => {}
        CritSlot::StealthSystem(_) => crate::stealth6::slot_lost(mech, slot),
        CritSlot::Aes => crate::gear6::aes_lost(mech, loc),
        CritSlot::HarJel => crate::gear6::harjel_hit(board, mech, loc, immediate_con_roll, rng),
        CritSlot::BlueShield => {
            let dmg = crate::pd6::shield_hit(mech);
            if dmg > 0 {
                apply_internal_explosion(board, mech, loc, dmg, immediate_con_roll, rng);
            }
        }
        CritSlot::Modular(face) => crate::mek_c::set_panel(mech, usize::from(face / 11), 0),
        CritSlot::ChainDrape => mech.x6_mut().mek_c1 &= !crate::mek_c::DRAPE,
        CritSlot::DroneOs | CritSlot::RamPlate => {}
        CritSlot::Insulator(w) => mech.x6_mut().mounts[w as usize].flags &= !crate::mek_c::INSULATED,
        CritSlot::PulseModule(w) => {
            crate::mek_group_d::module_blast(board, mech, w as usize, immediate_con_roll, rng);
            crate::mek_group_d::module_lost(mech, w as usize);
        }
        CritSlot::EmergencyCoolant => {
            let dmg = crate::mek_group_d::coolant_hit(mech);
            apply_internal_explosion(board, mech, loc, dmg, immediate_con_roll, rng);
        }
        CritSlot::HeadTurret | CritSlot::ShoulderTurret => crate::mek_turrets::lock(mech, loc),
        CritSlot::QuadTurret => mech.x6_mut().turret_locked = 1, // Core p.205
        CritSlot::LifeSupport => mech.life_support_hit = true,
        CritSlot::Sensors => mech.sensor_hits = mech.sensor_hits.saturating_add(1),
        CritSlot::Cockpit if crate::equipment_rules::console_cockpit_hit(mech, loc, slot_idx) => {}
        CritSlot::Cockpit => {
            mech.alive = false;
            mech.pilot_hits = 6;
            mech.pending_con_roll = false;
        }
        CritSlot::Engine => crate::industrial::engine_hit(mech, loc, rng),
        CritSlot::Gyro => {
            mech.gyro_hits = mech.gyro_hits.saturating_add(1);
            // During attacks all damage precedes any forced fall (Core pp.98, 113).
            if immediate_con_roll && mech.has_destroyed_gyro() && !mech.prone {
                apply_fall(board, mech, 0, true, rng);
            }
        }
        CritSlot::Shoulder => {
            let arm = if loc == LOC_LA { 0 } else { 1 };
            mech.arm_shoulder_hit[arm] = true;
        }
        CritSlot::UpperArm => {
            let arm = if loc == LOC_LA { 0 } else { 1 };
            mech.arm_upper_hit[arm] = true;
        }
        CritSlot::LowerArm => {
            let arm = if loc == LOC_LA { 0 } else { 1 };
            mech.arm_has_lower[arm] = false;
        }
        CritSlot::Hand => {
            let arm = if loc == LOC_LA { 0 } else { 1 };
            mech.arm_has_hand[arm] = false;
        }
        CritSlot::Hip | CritSlot::UpperLeg | CritSlot::LowerLeg | CritSlot::Foot if matches!(loc, LOC_LA | LOC_RA) => {
            crate::quad6::hit_front_leg(mech, loc, slot);
        }
        CritSlot::Hip => {
            let leg = if loc == LOC_LL { 0 } else { 1 };
            mech.leg_hip_hit[leg] = true;
        }
        CritSlot::UpperLeg | CritSlot::LowerLeg => {
            let leg = if loc == LOC_LL { 0 } else { 1 };
            mech.leg_upper_lower_hits[leg] = mech.leg_upper_lower_hits[leg].saturating_add(1);
        }
        CritSlot::Foot => {
            let leg = if loc == LOC_LL { 0 } else { 1 };
            mech.leg_foot_hit[leg] = true;
        }
        CritSlot::Track => {}
        CritSlot::JumpBooster => mech.x6_mut().jump_booster = 0,
        CritSlot::PrototypeSink(index) => crate::mek_b_weapons::lose_sink(mech, loc, slot_idx, index),
        CritSlot::JumpJet => {
            mech.hit_jet_slot(loc, slot_idx);
            if mech.x6().prototype_jets == 2 {
                apply_internal_explosion(board, mech, loc, 10, immediate_con_roll, rng);
            }
        }
        CritSlot::ECM => {
            mech.has_ecm = false;
            mech.stealth_active = false;
            mech.has_bap &= !mech.probe_in_suite;
        }
        CritSlot::BAP => mech.has_bap = false,
        CritSlot::AMS => mech.lose_ams(loc),
        CritSlot::ArtemisIV(i) => mech.weapons[i as usize].has_artemis_iv = false,
        CritSlot::MASC => mech.boosters[0].works = false,
            CritSlot::Supercharger => mech.boosters[1].works = false,
        CritSlot::ArtemisV(i) => mech.weapons[i as usize].artemis_v = false,
        CritSlot::Apollo(i) => mech.weapons[i as usize].has_apollo = false,
        CritSlot::PointDefence(i) => mech.x6_mut().pd[i as usize].destroyed = 1,
        CritSlot::Capacitor(i) => {
            let dmg = crate::special6::capacitor_hit(mech, i as usize);
            if dmg > 0 {
                apply_internal_explosion(board, mech, loc, dmg, immediate_con_roll, rng);
            }
        }
        CritSlot::RadicalSink | CritSlot::PartialWing | CritSlot::SuperCooledMyomer => crate::cooling6::lost_slot(mech, slot),
        CritSlot::CoolantPod => {
            crate::cooling6::lost_slot(mech, slot);
            apply_internal_explosion(board, mech, loc, 2, immediate_con_roll, rng); // Core p.208
        }
        CritSlot::TargetingComputer => mech.has_targeting_computer = false,
        CritSlot::Melee(arm) => mech.melee_weapon[arm as usize] = MeleeWeapon::None,
            CritSlot::Claw(arm) => mech.claw[arm as usize] = false,
        CritSlot::Weapon(w_idx) => {
            if mech.weapons[w_idx as usize].destroyed {
                return;
            }
            let wtype = mech.weapons[w_idx as usize].wtype;
            mech.weapons[w_idx as usize].destroyed = true;
            // Core p.96: Gauss rifles and improved heavy lasers explode for 2 points per critical slot. `special6` adds a charge
            // and leaves out a weapon that is switched off.
            let dmg = if wtype == WeaponType::Hvac10 && crate::mek_b_weapons::hvac_loaded(mech) {
                2 * u32::from(mech.slot_width(wtype.spec().crit_slots))
            } else if !mech.x6_empty() {
                crate::special6::weapon_hit(mech, w_idx as usize)
            } else if wtype.spec().explosive {
                (wtype.spec().crit_slots as u32) * 2
            } else {
                0
            };
            if dmg > 0 {
                apply_internal_explosion(board, mech, loc, dmg, immediate_con_roll, rng);
            }
        }
        CritSlot::Ammo(a_idx) => {
            trigger_ammo_explosion(board, mech, a_idx as usize, immediate_con_roll, rng);
        }
    }
}

/// Internal explosion (Core p.96). No CASE: at most 20 to structure, excess transfers inward. CASE: at most 10. CASE
/// II: at most 1, critical check at -1. One pilot hit (p.117).
pub fn apply_internal_explosion(
    board: &Board,
    mech: &mut Mech,
    loc: usize,
    uncapped: u32,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    internal_explosion(board, mech, loc, uncapped, immediate_con_roll, false, rng);
}

/// `quiet`: no critical check for the structure it damages in its own location (HitData.EFFECT_NO_CRITICAL_SLOTS).
pub(crate) fn internal_explosion(
    board: &Board, mech: &mut Mech, loc: usize, uncapped: u32, immediate_con_roll: bool, quiet: bool, rng: &mut Rng,
) {
    if uncapped == 0 || !mech.alive {
        return;
    }
    let fatal_feedback = !mech.is_tripod() && !immediate_con_roll && mech.pilot_hits >= 5 && !crate::equipment_rules::has_console(mech);
    if !fatal_feedback {
        // p.203: the console's warrior takes no damage from an ammunition explosion
        if mech.is_tripod() {
            let pilot=1 << mech.x6().crew_pilot;
            crate::big_meks::injury(mech,pilot,1,immediate_con_roll,rng);
        } else if !crate::equipment_rules::crew_hits(mech, 1, immediate_con_roll, rng, false) {
            inflict_pilot_hits(mech, 1, immediate_con_roll, rng);
        }
        if !mech.alive {
            return;
        }
    }
    apply_blast_damage(board, mech, loc, uncapped, immediate_con_roll, quiet, rng);
    if fatal_feedback {
        mech.pilot_hits = 6;
        mech.pending_con_roll = false;
        mech.alive = false;
    }
}

fn apply_blast_damage(
    board: &Board,
    mech: &mut Mech,
    loc: usize,
    uncapped: u32,
    immediate_con_roll: bool,
    quiet: bool,
    rng: &mut Rng,
) {
    let is_case_ii = mech.has_case_ii[loc];
    let is_case = mech.has_case[loc] && !is_case_ii;
    let cap: u32 = if is_case_ii { 1 } else if is_case { 10 } else { 20 };
    let was_capped = uncapped > cap;
    let capped_dmg = uncapped.min(cap);

    let vent_armor = |m: &mut Mech, cloc: usize, max_vent: Option<u8>| {
        let a_idx = match cloc {
            LOC_CT => ARMOR_CTR,
            LOC_LT => ARMOR_LTR,
            LOC_RT => ARMOR_RTR,
            other => other,
        };
        let cur = m.armor[a_idx];
        let v = max_vent.map_or(cur, |mv| cur.min(mv));
        // Core pp.96-97, 208. CASE applies excess to armour. A plain vent
        // removes the facing without dealing that damage (E11-R2).
        if max_vent.is_some() {
            crate::gear6::armor_hit(m, a_idx, u32::from(v));
        }
        m.armor[a_idx] = cur.saturating_sub(v);
        m.damage_taken_this_phase = m.damage_taken_this_phase.saturating_add(v as u16);
    };

    if is_case_ii || is_case {
        // Core p.97: checks caused by an explosion in a location with CASE II, its destruction included
        let crit_mod = if is_case_ii { -1 } else { 0 };
        let capped_dmg = crate::struct6::convert(mech, loc, capped_dmg, false, true, was_capped);
        let is_hp = mech.internal[loc] as u32;
        if capped_dmg < is_hp {
            mech.internal[loc] -= capped_dmg as u8;
            mech.damage_taken_this_phase = mech.damage_taken_this_phase.saturating_add(capped_dmg as u16);
            if was_capped {
                let armor_dmg = (uncapped - cap).min(10) as u8;
                vent_armor(mech, loc, Some(armor_dmg));
                if crate::attack_rules::on(crate::attack_rules::REAR_BLAST_BREACH) && !blast_deferred() {
                    immerse(board, mech); // p.127: a vented facing under water floods
                }
            }
            if !quiet { roll_critical_check_mod(board, mech, loc, crit_mod, immediate_con_roll, rng); }
        } else {
            mech.damage_taken_this_phase = mech.damage_taken_this_phase.saturating_add(is_hp as u16);
            if is_hp > 0 {
                check_lost_section(board, mech, loc, immediate_con_roll, rng, false, crit_mod);
            }
            destroy_location(mech, loc);
        }
        return;
    }

    let mut rem = capped_dmg;
    let mut cur_loc = loc;
    while rem > 0 && mech.alive {
        if mech.internal[cur_loc] == 0 {
            match inward_location(cur_loc) {
                Some(inw) => {
                    cur_loc = inw;
                    continue;
                }
                None => break,
            }
        }
        // Core p.96: explosion damage transferred into a location with CASE or CASE II follows that location's cap,
        // with at most 10 of the excess on its rear armour.
        if cur_loc != loc && (mech.has_case[cur_loc] || mech.has_case_ii[cur_loc]) && crate::attack_rules::on(crate::attack_rules::CASE_TRANSFER) {
            apply_blast_damage(board, mech, cur_loc, rem, immediate_con_roll, false, rng);
            return;
        }
        rem = crate::struct6::convert(mech, cur_loc, rem, false, true, false);
        let is_hp = mech.internal[cur_loc] as u32;
        if rem < is_hp {
            mech.internal[cur_loc] -= rem as u8;
            mech.damage_taken_this_phase = mech.damage_taken_this_phase.saturating_add(rem as u16);
            rem = 0;
            if !quiet || cur_loc != loc { roll_critical_check(board, mech, cur_loc, immediate_con_roll, rng); }
            if was_capped && mech.alive && mech.internal[cur_loc] > 0 {
                vent_armor(mech, cur_loc, None);
                if crate::attack_rules::on(crate::attack_rules::REAR_BLAST_BREACH) && !blast_deferred() {
                    immerse(board, mech); // p.127
                }
            }
        } else {
            rem -= is_hp;
            mech.damage_taken_this_phase = mech.damage_taken_this_phase.saturating_add(is_hp as u16);
            loss_check(board, mech, cur_loc, immediate_con_roll, rng);
            destroy_location(mech, cur_loc);
            match inward_location(cur_loc) {
                Some(inw) => cur_loc = inw,
                None => break,
            }
        }
    }
}

pub fn trigger_ammo_explosion(
    board: &Board,
    mech: &mut Mech,
    ammo_idx: usize,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    let flooded = mech.bins_flooded(mech.ammo[ammo_idx].loc as usize);
    let bin = &mut mech.ammo[ammo_idx];
    if bin.destroyed || bin.shots == 0 {
        bin.destroyed = true;
        return;
    }
    let loc = bin.loc as usize;
    // Core pp.94-96. A secondary check must exclude the slot that just exploded.
    for k in 0..mech.crit_counts[loc] as usize {
        if mech.crits[loc][k] == CritSlot::Ammo(ammo_idx as u8) {
            mech.crit_hit[loc][k] = true;
        }
    }
    // Rounds in a flooded location were taken off when it flooded.
    if bin.wtype.is_ams_ammo() && !flooded {
        mech.ams_ammo = mech.ams_ammo.saturating_sub(bin.shots);
    }
    let uncapped = (bin.shots as u32) * crate::fire6::explosion_per_shot(bin);
    let own_heat = crate::munition6::bin_heat(bin);
    bin.shots = 0;
    bin.destroyed = true;
    if own_heat != 0 {
        let mut x = mech.x6_mut();
        x.bin_heat = x.bin_heat.saturating_add(own_heat);
    }
    // Vented facings flood only at the end of the outermost explosion.
    let flood_later = crate::game_rules::on(crate::game_rules::FLOOD_AFTER_EXPLOSION);
    if flood_later {
        BLAST_DEPTH.with(|c| c.set(c.get() + 1));
    }
    apply_internal_explosion(board, mech, loc, uncapped, immediate_con_roll, rng);
    if flood_later {
        let depth = BLAST_DEPTH.with(|c| {
            c.set(c.get() - 1);
            c.get()
        });
        if depth == 0 && crate::attack_rules::on(crate::attack_rules::REAR_BLAST_BREACH) {
            immerse(board, mech);
        }
    }
}

thread_local! {
    static BLAST_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// BOT_COST_LOG, read once: every shot of a simulated volley asks.
pub(crate) fn cost_log() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BOT_COST_LOG").is_some())
}

fn blast_deferred() -> bool {
    crate::game_rules::on(crate::game_rules::FLOOD_AFTER_EXPLOSION) && BLAST_DEPTH.with(|c| c.get()) > 0
}

// Core pp.90, 127. A flooded leg can still be hit. Count each lost jet or sink once, and do not mark a critical hit. "All
// components in a breached location that can take critical hits become nonfunctional", as in a location that is gone
// (`stop_component`). Weapons and ammunition ask for the breach themselves: the bins can still explode.
pub(crate) fn flood_leg(mech: &mut Mech, loc: usize) {
    debug_assert!(mech.is_leg(loc));
    if mech.leg_unusable(loc) { return; }
    if loc!=crate::big_meks::CL {flood_equipment(mech, loc);}
    crate::quad6::set_flooded(mech, loc);
}

// Core pp.127, 197. Apply slot effects exactly once, before marking the location breached.
fn flood_equipment(mech: &mut Mech, loc: usize) {
    let (previous, bins, weapons) = (mech.crit_hit[loc], mech.ammo, mech.weapons);
    disable_location_equipment(mech, loc);
    // Flooding disables a mount through its location, without destroying it. Keep
    // the loss of its fire control, even when the gun is in another location.
    (mech.crit_hit[loc], mech.ammo) = (previous, bins);
    for (gun, before) in mech.weapons.iter_mut().zip(weapons) {
        gun.destroyed = before.destroyed;
    }
}

#[cfg(test)]
#[test]
fn flooding_keeps_the_gun_but_stops_its_fire_control() {
    let mut m = Mech::from_template(0, 0, 0);
    m.crit_counts[LOC_LL] = 4;
    m.crits[LOC_LL][..4].copy_from_slice(&[
        CritSlot::Weapon(0), CritSlot::Apollo(0), CritSlot::ArtemisIV(1), CritSlot::ArtemisV(2)
    ]);
    m.weapons[0].has_apollo = true;
    m.weapons[1].has_artemis_iv = true;
    m.weapons[2].artemis_v = true;
    flood_leg(&mut m, LOC_LL);
    assert!(!m.weapons[0].destroyed && !m.weapons[0].has_apollo);
    assert!(!m.weapons[1].has_artemis_iv && !m.weapons[2].artemis_v);
    assert!(!m.crit_hit[LOC_LL][0] && m.leg_flooded(LOC_LL));
}

fn leg_exposure(board: &Board, mech: &mut Mech, loc: usize, rng: &mut Rng) {
    if mech.is_leg(loc) && !mech.leg_unusable(loc)
        && is_location_submerged(board, mech, loc)
        && (mech.armor[loc] == 0 || crate::gear6::breaches(mech, loc, rng))
    {
        flood_leg(mech, loc);
    }
}

// Core pp.88, 91, 95. After a direct hit destroys the structure, choose among the original slots; only explosive ones
// have an effect. Excess criticals do not transfer.
pub(crate) fn loss_check(board: &Board, mech: &mut Mech, loc: usize, immediate: bool, rng: &mut Rng) {
    check_lost_section(board, mech, loc, immediate, rng, false, 0);
}

/// A critical check in a location that is destroyed already: rolled, whatever the location held (Core p.91: it does not
/// transfer, and a limb or head cannot be blown off again).
pub(crate) fn late_check(board: &Board, mech: &mut Mech, loc: usize, rng: &mut Rng) {
    check_lost_section(board, mech, loc, false, rng, true, 0);
}

fn check_lost_section(
    board: &Board, mech: &mut Mech, loc: usize, immediate: bool, rng: &mut Rng, tac: bool, crit_mod: i32,
) {
    let explosive = |m: &Mech, k: usize| {
        if m.crit_hit[loc][k] { return false; }
        match m.crits[loc][k] {
            CritSlot::Ammo(i) => {
                let b = m.ammo[i as usize];
                !b.destroyed && b.shots > 0 && crate::fire6::explosion_per_shot(&b) > 0
            }
            // Core pp.91, 208
            CritSlot::CoolantPod => !m.hull_breached(loc) && !m.leg_flooded(loc),
            CritSlot::Weapon(i) => {
                let w = m.weapons[i as usize];
                !w.destroyed && !m.hull_breached(loc)
                    && if m.x6_empty() { w.wtype.spec().explosive } else { crate::table6::blast(m, i as usize) > 0 }
            }
            CritSlot::ExtendedFuelTank(first) => crate::mek_coverage_a::fuel_available(m, loc, first),
            CritSlot::BlueShield => !m.hull_breached(loc) && crate::pd6::shield_blast(m) > 0,
            CritSlot::PulseModule(w) => crate::mek_group_d::module_explodes(m, w as usize),
            CritSlot::EmergencyCoolant => crate::mek_group_d::coolant_works(m) && !m.hull_breached(loc) && !m.leg_flooded(loc),
            CritSlot::Capacitor(i) => !m.weapons[i as usize].destroyed && !m.hull_breached(loc) && crate::special6::charged_blast(m, i as usize) > 0,
            _ => false,
        }
    };
    let count = mech.crit_counts[loc] as usize;
    if !tac && !(0..count).any(|k| explosive(mech, k)) { return; }
    let roll = i32::from(rng.roll_2d6()) + crit_mod + crate::struct6::check_mod(mech);
    let number = match roll {
        ..=7 => return,
        8..=9 => 1,
        10..=11 => 2,
        _ if matches!(loc, LOC_HD | LOC_LA | LOC_RA | LOC_LL | LOC_RL) => return,
        14.. if mech.x6().industrial() => 4,
        _ => 3,
    };
    // Discarded slots are not marked: location destruction accounts for those systems.
    let mut record = *mech;
    for _ in 0..number {
        if !mech.alive || !(0..count).any(|k| crate::armour6::open_slot(&record, loc, k)) { break; }
        let k = pick_record_slot(&record, loc, rng);
        if crate::gear6::absorbs(mech, loc, k) {
            continue;
        }
        record.crit_hit[loc][k] = true;
        if explosive(mech, k) {
            let hp = mech.internal[loc];
            mech.internal[loc] = 0;
            apply_single_crit(board, mech, loc, k, immediate, rng);
            mech.internal[loc] = hp;
            if matches!(loc, LOC_LA | LOC_RA) && matches!(mech.crits[loc][k], CritSlot::Ammo(_))
                && !(0..count).any(|i| explosive(mech, i)) {
                break;
            }
        }
    }
}

/// A breach without a roll (HarJel, Core p.208). In the Movement Phase the loss of a leg fells the unit at once.
pub(crate) fn breach(board: &Board, m: &mut Mech, loc: usize, immediate: bool, rng: &mut Rng) {
    if m.is_leg(loc) {
        flood_leg(m, loc);
        if immediate && m.alive && !m.prone {
            apply_fall(board, m, 0, true, rng);
        }
    } else {
        flood_hull(m, loc);
    }
}

// Core p.127. Flooding is neither a critical hit nor destruction. A breached side torso also disables its arm.
fn flood_hull(m: &mut Mech, loc: usize) {
    if m.is_leg(loc) { return if m.internal[loc] > 0 { flood_leg(m, loc) }; }
    if m.hull_breached(loc) || m.internal[loc] == 0 { return; }
    flood_equipment(m, loc);
    m.hull_breaches |= 1 << loc;
    match loc {
        LOC_HD if m.torso_cockpit() => {}
        LOC_HD => {
            m.pilot_hits = 6;
            m.pending_con_roll = false;
            m.alive = false;
        }
        LOC_CT => {
            for k in 0..m.crit_counts[loc] as usize {
                if m.crits[loc][k] == CritSlot::Engine && !m.crit_hit[loc][k] {
                    m.record_engine_damage(loc, false);
                }
            }
            m.alive = false;
        }
        LOC_LT | LOC_RT => {
            m.record_engine_damage(loc, true);
            flood_hull(m, if loc == LOC_LT { LOC_LA } else { LOC_RA });
        }
        _ => {}
    }
}

/// Core p.127: every submerged location (Depth 2+ or prone: all; standing in Depth 1: the legs) without armour
/// floods, no roll. True if a leg flooded, which the caller treats as a destroyed leg.
pub(crate) fn immerse(board: &Board, mech: &mut Mech) -> bool {
    if !crate::attack_rules::on(crate::attack_rules::SUBMERSION_FLOODS) || !mech.alive || crate::bldsight6::water(board, mech) == 0 {
        return false;
    }
    let lost = crate::quad6::legs_lost(mech);
    if mech.is_tripod() && mech.x6().center_leg[0]==0 {flood_leg(mech,crate::big_meks::CL);}
    for loc in [LOC_HD, LOC_CT, LOC_LT, LOC_RT, LOC_LA, LOC_RA, LOC_LL, LOC_RL] {
        if mech.internal[loc] == 0 || !is_location_submerged(board, mech, loc) {
            continue;
        }
        let bare = mech.armor[loc] == 0 || (matches!(loc, LOC_CT | LOC_LT | LOC_RT) && mech.armor[loc + 7] == 0);
        if !bare {
            continue;
        }
        if mech.is_leg(loc) {
            if !mech.leg_unusable(loc) {
                flood_leg(mech, loc);
            }
        } else {
            flood_hull(mech, loc);
        }
    }
    crate::quad6::legs_lost(mech) > lost
}

fn damaged_exposure(board: &Board, m: &mut Mech, loc: usize, rng: &mut Rng) {
    if m.is_leg(loc) {
        leg_exposure(board, m, loc, rng);
        return;
    }
    if m.hull_breached(loc) || !is_location_submerged(board, m, loc) { return; }
    let stripped = m.armor[loc] == 0 ||
        matches!(loc, LOC_CT | LOC_LT | LOC_RT) && m.armor[loc+7] == 0;
    if stripped || crate::gear6::breaches(m, loc, rng) {
        flood_hull(m, loc);
    }
}

/// Apply damage without a named source to `mech` at `loc`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn apply_damage(
    board: &Board,
    mech: &mut Mech,
    loc: usize,
    is_rear: bool,
    dmg: u32,
    through_armor_crit: bool,
    is_partial_cover: bool,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    apply_damage_from(board, mech, loc, is_rear, dmg, HitClass::default(), through_armor_crit, is_partial_cover, immediate_con_roll, rng);
}

/// `apply_damage` from `hit`, which special armour asks for.
#[allow(clippy::too_many_arguments)]
pub fn apply_damage_from(
    board: &Board,
    mech: &mut Mech,
    mut loc: usize,
    is_rear: bool,
    mut dmg: u32,
    hit: HitClass,
    through_armor_crit: bool,
    is_partial_cover: bool,
    immediate_con_roll: bool,
    rng: &mut Rng,
) {
    if !mech.alive || dmg == 0 {
        return;
    }
    if is_partial_cover && mech.is_leg(loc) {
        return;
    }
    let mut through_armor_crit = through_armor_crit;
    if mech.is_tripod() && loc==crate::big_meks::CL && mech.structure_at(loc)==0 {
        // A previously missing leg passes the entire hit to the CT.
        loc = LOC_CT;
    }
    if mech.is_tripod() && loc==crate::big_meks::CL {
        let armor=u32::from(mech.leg_armor(loc));
        let (lost,inside,_)=crate::armour6::absorb(crate::armour6::kind(mech),hit,armor,false,dmg);
        let overflow=crate::big_meks::center_hit(mech,lost+inside,board.floating_crits && through_armor_crit,rng);
        mech.damage_taken_this_phase=mech.damage_taken_this_phase.saturating_add((lost+inside-overflow) as u16);
        if !mech.leg_unusable(loc) && is_location_submerged(board,mech,loc)
            && (mech.leg_armor(loc)==0 || rng.roll_2d6()<=4) { flood_leg(mech,loc); }
        // Core p.95. A floating check follows excess damage into the center torso.
        if through_armor_crit && lost+inside>0 && !(board.floating_crits && overflow>0) {
            crate::big_meks::center_check(mech,0,rng);
            through_armor_crit=false;
        }
        if overflow==0 {return;}
        loc=LOC_CT;
        dmg=overflow;
    }
    // Asked once: a unit without new equipment takes none of the steps behind it.
    let fitted = !mech.x6_empty();
    if fitted && crate::mek_c::remaining(mech, crate::struct6::facing(loc, is_rear)) == 0
        && crate::armour6::nullified(mech, loc, is_rear, dmg, hit) {
        return;
    }
    // A sixth pilot hit does not cancel the attack that caused it: finish its armour, structure and critical checks
    // first.
    let fatal_head_injury = !mech.is_tripod() && loc == LOC_HD && mech.pilot_hits == 5
        && (!crate::equipment_rules::has_console(mech) || mech.crew2.hits >= 5);
    let felt = if fitted && loc == LOC_HD { crate::struct6::standard_points(mech, loc, is_rear, dmg, hit) } else { dmg };
    let head_penetration = immediate_con_roll && loc == LOC_HD && !fatal_head_injury
        && felt > u32::from(mech.armor[loc])
        && felt < u32::from(mech.armor[loc]) + u32::from(mech.internal[loc])
        && crate::bldsight6::water(board, mech) == 0;
    // Core p.117: head hits do not hurt a MechWarrior in a torso-mounted cockpit.
    if loc == LOC_HD && !fatal_head_injury && !head_penetration && !mech.torso_cockpit() {
        inflict_pilot_hits(mech, 1, immediate_con_roll, rng);
    }

    // A torso-mounted cockpit's head transfers nothing; only what it absorbs counts as damage taken
    let counted = if fitted && crate::struct6::counts_pips(mech) {
        0 // counted where the pips fall
    } else if crate::attack_rules::on(crate::attack_rules::TORSO_COCKPIT_DAMAGE) && loc == LOC_HD && mech.torso_cockpit() {
        dmg.min(u32::from(mech.armor[LOC_HD]) + u32::from(mech.internal[LOC_HD]))
    } else {
        dmg
    };
    mech.damage_taken_this_phase = mech.damage_taken_this_phase.saturating_add(counted as u16);

    let mut pending_tac = through_armor_crit;
    let mut tac_mod = 0;
    while dmg > 0 && mech.alive {
        if mech.internal[loc] == 0 {
            match inward_location(loc) {
                Some(inw) => {
                    loc = inw;
                    continue;
                }
                None => break,
            }
        }

        let armor_idx = if is_rear {
            match loc {
                LOC_CT => ARMOR_CTR,
                LOC_LT => ARMOR_LTR,
                LOC_RT => ARMOR_RTR,
                _ => loc,
            }
        } else {
            loc
        };

        if fitted {
            if crate::mek_c::modular(mech) {
                dmg = crate::mek_c::absorb(mech, armor_idx, dmg);
                if dmg == 0 { break; }
            }
            if crate::armour6::nullified(mech, loc, is_rear, dmg, hit) {
                break;
            }
            dmg = crate::armour6::strike(mech, armor_idx, dmg, hit, &mut pending_tac, &mut tac_mod);
        }

        let cur_armor = mech.armor[armor_idx] as u32;
        // TWDamageManager: commercial BAR 5 checks even if the facing holds.
        if mech.x6().commercial() && cur_armor > 0 && dmg > 5 {
            roll_critical_check(board, mech, loc, immediate_con_roll, rng);
            if !mech.alive || mech.internal[loc] == 0 { break; }
        }
        if fitted {
            let pips = cur_armor.min(dmg);
            crate::struct6::tally(mech, pips);
            crate::gear6::armor_hit(mech, armor_idx, pips);
        }
        if cur_armor >= dmg {
            mech.armor[armor_idx] -= dmg as u8;
            damaged_exposure(board, mech, loc, rng);
            if pending_tac {
                roll_critical_check_mod(board, mech, loc, tac_mod, immediate_con_roll, rng);
            }
            break;
        } else {
            dmg -= cur_armor;
            mech.armor[armor_idx] = 0;
            damaged_exposure(board, mech, loc, rng);
        }

        if fitted {
            dmg = crate::struct6::strike(mech, loc, dmg, is_rear);
        }

        let cur_is = mech.internal[loc] as u32;
        if dmg < cur_is {
            mech.internal[loc] -= dmg as u8;
            roll_critical_check(board, mech, loc, immediate_con_roll, rng);
            if pending_tac && mech.internal[loc] > 0 {
                if mech.alive {
                    roll_critical_check_mod(board, mech, loc, tac_mod, immediate_con_roll, rng);
                } else if mech.engine_hits >= mech.engine_limit() {
                    let mut record = *mech;
                    record.alive = true;
                    roll_critical_check_mod(board, &mut record, loc, tac_mod, immediate_con_roll, rng);
                    record.alive = false;
                    *mech = record;
                }
            }
            break;
        } else {
            dmg -= cur_is;
            // Core pp.91, 95. Check explosives here before carrying a floating critical inward with excess damage.
            if pending_tac && !(board.floating_crits && dmg > 0 && inward_location(loc).is_some()) {
                check_lost_section(board, mech, loc, immediate_con_roll, rng, true, tac_mod);
                pending_tac = false;
            }
            loss_check(board, mech, loc, immediate_con_roll, rng);
            destroy_location(mech, loc);
            match inward_location(loc) {
                Some(inw) => {
                    loc = inw;
                    // Core pp.89, 195-196. Only external hits meet the shield
                    // again. Standard damage was counted up front for PSRs.
                    if hit.shield_on_transfer && dmg > 0 && mech.alive {
                        let left = crate::melee6::past_shield(mech, loc, is_rear, dmg);
                        if counted != 0 {
                            mech.damage_taken_this_phase = mech.damage_taken_this_phase.saturating_sub((dmg - left) as u16);
                        }
                        dmg = left;
                    }
                }
                None => break,
            }
        }
    }
    if head_penetration && mech.alive {
        inflict_pilot_hits(mech, 1, true, rng);
    }
    if fatal_head_injury {
        mech.pilot_hits = 6;
        mech.pending_con_roll = false;
        mech.alive = false;
    }
}

/// To-hit with the line of sight already computed. Returns `(target_number, partial_cover, is_indirect)`.
#[inline]
pub fn weapon_to_hit_precomputed(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    w_idx: usize,
    torso_twist: i8,
    is_secondary_non_front: bool,
    los: crate::los::LosResult,
    indirect_spotter_mod: Option<i32>,
    ecm: impl Into<EcmFlags>,
) -> Option<(i32, bool, bool)> {
    if !fit_to_fire(attacker, target, w_idx) {
        return None;
    }
    weapon_to_hit_fit(board, attacker, target, w_idx, torso_twist, is_secondary_non_front, los, indirect_spotter_mod, ecm,
        &PairFacts::default())
}

/// What the to-hit numbers of all weapons and torso twists of one attacker at one target share, each worked out when a
/// weapon first asks for it: the water under both, the arcs of the six facings, the modifiers that name no weapon.
/// One of these serves one attacker, one target and one board, unchanged while it is in use.
#[derive(Default)]
pub struct PairFacts {
    attacker_water: std::cell::Cell<Option<u8>>,
    target_water: std::cell::Cell<Option<u8>>,
    arcs: std::cell::Cell<Option<[Arc; 6]>>,
    can_flip: std::cell::Cell<Option<bool>>,
    /// `fire6::may_alter`.
    unlike: std::cell::Cell<Option<bool>>,
    /// Gunnery, the pod, both movements, a stuck target, visibility, heat and sensors.
    fixed: std::cell::Cell<Option<i32>>,
}

#[inline(always)]
fn once<T: Copy>(kept: &std::cell::Cell<Option<T>>, make: impl FnOnce() -> T) -> T {
    match kept.get() {
        Some(v) => v,
        None => {
            let v = make();
            kept.set(Some(v));
            v
        }
    }
}

/// What `weapon_to_hit_precomputed` asks first: of the attacker, the target and the weapon alone, so the answer is the same
/// for every torso twist and line of sight.
#[inline]
pub fn fit_to_fire(attacker: &Mech, target: &Mech, w_idx: usize) -> bool {
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious || attacker.charge.is_some() {
        return false;
    }
    if attacker.sensors_blind() || !attacker.weapon_ready(w_idx) {
        return false;
    }
    true
}

/// An M-Pod against a unit in the same building.
#[inline(always)]
fn own_pod(board: &Board, attacker: &Mech, target: &Mech, wtype: WeaponType) -> bool {
    wtype == WeaponType::MPod && board.has_bld() && attacker.pos == target.pos && target.x6().stand == crate::bld6::STRUCTURE
}

/// The weapon points at the target with this torso twist. Nothing else in a target number hangs on the twist: `bot::search_salvo`
/// asks the rest once for all twists.
#[inline]
pub(crate) fn bears(board: &Board, attacker: &Mech, target: &Mech, w_idx: usize, torso_twist: i8, pair: &PairFacts) -> bool {
    let w = attacker.weapons[w_idx];
    let leg_mounted = attacker.is_leg(w.loc as usize);
    let flip = torso_twist == ARMS_REVERSED && once(&pair.can_flip, || attacker.can_reverse_arms());
    let arcs = once(&pair.arcs, || crate::los::relative_arcs(attacker.pos, [0, 1, 2, 3, 4, 5], target.pos));
    let quad = attacker.is_quad();
    let eff_twist = if attacker.prone || quad || flip || torso_twist == ARMS_REVERSED { 0 } else { attacker.twist_limit(torso_twist) };
    let (facing, arc_loc) = if attacker.is_tripod() && leg_mounted {
        let offset=match w.loc as usize {LOC_LL=>4,LOC_RL=>2,_=>0};
        ((attacker.facing+offset)%6,LOC_LL)
    } else if quad {
        (crate::quad6::weapon_facing(attacker, w_idx, torso_twist), crate::quad6::arc_location(attacker, &w))
    } else {
        (attacker.facing, w.loc as usize)
    };
    if crate::mek_turrets::mounted(attacker, w_idx) {
        if !crate::mek_turrets::can_bear(attacker, w_idx, eff_twist, target.pos) { return false; }
    } else if flip && matches!(w.loc as usize, LOC_LA | LOC_RA) {
        // Core pp.61-62: reversed arms fire into the rear arc
        if arcs[usize::from(attacker.facing % 6)] != Arc::Rear {
            return false;
        }
    } else if !own_pod(board, attacker, target, w.wtype) && !crate::los::weapon_in_arc_known(&arcs, facing, eff_twist, arc_loc, w.rear_mounted) {
        return false;
    }
    true
}

#[cfg(feature = "hit_trace")]
thread_local! {
    static HIT_TERMS: std::cell::RefCell<Option<Vec<(&'static str, i32)>>> = const { std::cell::RefCell::new(None) };
}

/// Trace a single weapon_to_hit_full call with fresh pair facts.
#[cfg(feature = "hit_trace")]
pub fn hit_trace<T>(f: impl FnOnce() -> T) -> (T, Vec<(&'static str, i32)>) {
    HIT_TERMS.with(|terms| {
        let outer = terms.replace(Some(Vec::new()));
        let result = f();
        (result, terms.replace(outer).unwrap())
    })
}

macro_rules! hit_term {
    ($name:literal, $value:expr) => {{
        let value: i32 = $value;
        #[cfg(feature = "hit_trace")]
        HIT_TERMS.with(|terms| {
            if let Some(v) = terms.borrow_mut().as_mut() { v.push(($name, value)); }
        });
        value
    }};
}

/// `weapon_to_hit_precomputed` for a weapon that is `fit_to_fire`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn weapon_to_hit_fit(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    w_idx: usize,
    torso_twist: i8,
    is_secondary_non_front: bool,
    los: crate::los::LosResult,
    indirect_spotter_mod: Option<i32>,
    ecm: impl Into<EcmFlags>,
    pair: &PairFacts,
) -> Option<(i32, bool, bool)> {
    let ecm: EcmFlags = ecm.into();
    let w = attacker.weapons[w_idx];
    let own_pod = own_pod(board, attacker, target, w.wtype);
    if !own_pod && crate::bldsight6::own_hex(board, attacker, target) {
        return None;
    }
    let is_secondary_non_front=is_secondary_non_front && !attacker.gunner();
    if is_secondary_non_front && crate::stealth6::no_secondary(target) || crate::tag6::barred(board.switches, w.wtype) {
        return None;
    }
    let shot = if once(&pair.unlike, || crate::fire6::may_alter(attacker)) { crate::fire6::altered(attacker, w_idx, BIN_AUTO) } else { None };
    if shot.is_some_and(|s| s.munition.thunder()) { return None; }
    let spec = shot.map_or_else(|| w.wtype.spec(), |s| s.spec);
    let dist = attacker.pos.distance(target.pos);
    // `is_location_submerged` of the attacker, with the water under it asked once
    let submerged = |loc: usize| {
        let water = once(&pair.attacker_water, || water_under(board, attacker));
        water != 0 && (water >= attacker.height_levels() || attacker.is_leg(loc))
    };

    // Core pp.62, 67, 127. A dry leg weapon cannot fire through the shooter's own cover. Submerged missiles cannot
    // fire.
    let leg_mounted=attacker.is_leg(w.loc as usize);
    if leg_mounted && crate::bldsight6::water(board, attacker)==0 &&
        crate::los::own_cover(board,attacker,target) {
        return None;
    }
    let torpedo = crate::table6::is_torpedo(attacker, w_idx);
    if torpedo {
        if !los.has_los || !crate::table6::torpedo_runs(board, attacker, target, w_idx) {
            return None;
        }
    } else if submerged(w.loc as usize)&&!w.wtype.is_energy(){
        return None;
    }
    // Core p.67: leg weapons of a unit standing in Depth 1 can only fire at submerged or partially submerged targets.
    if crate::move_rules::on(crate::move_rules::WATER_LEG_WEAPONS) && leg_mounted && !attacker.prone && crate::bldsight6::water(board, attacker) == 1
        && crate::bldsight6::water(board, target) == 0
    {
        return None;
    }
    if !prone_support(attacker, &w) { return None; }
    if !bears(board, attacker, target, w_idx, torso_twist, pair) {
        return None;
    }

    // Underwater ranges (Core p.127)
    let wet = submerged(w.loc as usize);
    let t_water = once(&pair.target_water, || water_under(board, target));
    let t_sub = t_water >= target.height_levels();
    if attacker.is_superheavy() && board.get(attacker.pos).water==1 && (t_sub || target.water_cover(t_water)) {return None;}
    // A shot stays on its side of the surface; from below it also reaches the legs of a 'Mech standing in Depth 1.
    // `torpedo_runs` has judged the water of a torpedo.
    if !torpedo && if wet { t_water == 0 } else { t_sub } {
        return None;
    }
    // Core pp.62, 127: nor does a leg weapon in Depth 1 fire across dry ground or Depth 0 (Core patch 0274). For a unit wholly under
    // water the line of sight sees to it.
    if wet && !torpedo && dist > 1 && crate::los::leaves_the_water(board, attacker.pos, target.pos) {
        return None;
    }
    let range_mod = crate::c3net6::range(w.wtype, if own_pod { 1 } else { dist }, wet, !los.has_los, ecm)?;

    let (terrain_mod, partial_cover, is_indirect) = if los.has_los && wet && (torpedo || target.water_cover(t_water)) {
        // `strikes_wet_legs`
        // Core pp.67, 127: partial cover does not apply under water.
        (los.modifier - i32::from(los.partial_cover), false, false)
    } else if los.has_los {
        (los.modifier, los.partial_cover, false)
    } else if crate::mek_mortars::mortar(w.wtype) && indirect_spotter_mod.is_none() {
        // ComputeTerrainMods omits target terrain without a spotter.
        (3, false, true)
    } else if spec.is_lrm || spec.indirect {
        // Core pp.62, 70: missiles that home on a Narc pod need no spotter.
        let spot_mod = if crate::narc6::needs_no_spotter(target, shot.as_ref(), ecm) { 0 } else { indirect_spotter_mod? };
        let tgt_woods = if crate::charge_dfa::airborne(target) {
            0
        } else if board.has_bld() {
            i32::from(crate::bldsight6::unit_cover(board, target)) + crate::bldsight6::hidden_mod(board, target)
        } else {
            target.shelter(board.get(target.pos)) as i32
        };
        // Core p.66: indirect fire ignores partial cover, except from water or a building.
        let water_cover = crate::move_rules::on(crate::move_rules::INDIRECT_WATER_COVER) && target.water_cover(t_water)
            || crate::bldsight6::half_hidden_unit(board, target);
        (1 + spot_mod + tgt_woods + i32::from(water_cover), water_cover, true)
    } else {
        return None;
    };

    // Core p.124: an active probe ignores smoke within its range.
    let mortar = crate::mek_mortars::mortar(w.wtype);
    let terrain_mod = terrain_mod + 3 * i32::from(mortar && !is_indirect)
        - if wet || mortar && is_indirect && indirect_spotter_mod.is_none() { 0 }
          else { crate::probe::relief(board, attacker, target, &los, is_indirect) };
    let (terrain_mod, partial_cover) = match &shot {
        Some(s) => {
            let cleared = if wet || is_indirect { 0 } else { crate::probe::target_relief(board, attacker, target, &los) };
            crate::munition6::guided_terrain(s, board, target, &los, terrain_mod, cleared, partial_cover, is_indirect, ecm)
        }
        None => (terrain_mod, partial_cover),
    };

    // Core pp.63, 66. Movement, immobility and prone modifiers are cumulative.
    let target_mod = hit_term!("target_movement", target.tmm()) + hit_term!("target_prone", if target.prone {
        if dist==1 {-2} else {1}
    } else {0});

    // Core pp.202, 209
    let stealth_mod = hit_term!("own_stealth", crate::stealth6::own_mod(attacker))
        + hit_term!("target_stealth", if target.x6_empty() { 0 } else { crate::stealth6::target_mod(target, crate::stealth6::band(w.wtype, dist, wet)) });

    // Targeting Computer: -1 for direct-fire weapons
    let tc_mod = if attacker.has_targeting_computer && shot.map_or_else(|| w.wtype.uses_targeting_computer(), |s| s.computer) {
        -1
    } else {
        0
    };

    let fixed = once(&pair.fixed, || hit_term!("gunnery", attacker.gunnery as i32)
        + hit_term!("superheavy", -i32::from(target.is_superheavy()))
        + hit_term!("tripod_crew", 2*i32::from(attacker.is_tripod() && !attacker.gunner()))
        + hit_term!("vr_pod", if attacker.vr_pod && crate::move_rules::on(crate::move_rules::VR_POD) { -1 } else { 0 })
        + hit_term!("attacker_movement", attacker.attacker_move_mod())
        + target_mod
        + hit_term!("stuck", -2 * i32::from(target.stuck && !crate::charge_dfa::airborne(target)))
        + hit_term!("visibility", crate::probe::low_visibility(attacker, dist))
        + hit_term!("heat", attacker.heat_fire_mod())
        + hit_term!("equipment_damage", crate::mek_c::fire_mod(attacker))
        + hit_term!("sensors", attacker.sensor_fire_mod())); // Core p.203
    let tn = fixed
        // The shared pair facts also serve ordinary weapons (Core p.181).
        + hit_term!("cannon_immobile", 4 * i32::from(crate::area6::cannon(w.wtype) && target.is_immobile()))
        + hit_term!("terrain", terrain_mod)
        + hit_term!("wind", i32::from(attacker.weather.shots[w.wtype.wind_class()]))
        + hit_term!("arm", attacker.arm_fire_mod(w.limb()))
        + hit_term!("secondary", (if is_secondary_non_front { 1 } else { 0 }))
        + hit_term!("weapon", i32::from(spec.to_hit_mod))
        + hit_term!("munition", shot.map_or(0, |s| s.to_hit_mod(target)))
        + hit_term!("computer", tc_mod)
        + stealth_mod
        + hit_term!("artemis_v", -i32::from(w.artemis_v && shot.is_none() && crate::guidance::guides(attacker, w_idx) && !is_indirect && !ecm.any())) // Core p.197
        + if attacker.x6_empty() && target.x6_empty() { 0 } else {
            hit_term!("narc", crate::narc6::to_hit_mod(attacker, target, shot.as_ref(), is_indirect, ecm))
                + hit_term!("gear", crate::gear6::fire_mod(attacker, &w))
        }
        + hit_term!("range", range_mod);

    if tn > 12 && !crate::attack_rules::no_cap() {
        None
    } else {
        Some((tn, partial_cover, is_indirect))
    }
}

/// Full to-hit computation, with a friendly spotter for indirect LRM fire. Returns `(target_number, partial_cover,
/// is_indirect)`.
pub fn weapon_to_hit_full(
    board: &Board,
    mechs: &[Mech],
    attacker_idx: usize,
    target_idx: usize,
    w_idx: usize,
    torso_twist: i8,
    is_secondary_non_front: bool,
) -> Option<(i32, bool, bool)> {
    weapon_to_hit_full_of(board, mechs, attacker_idx, target_idx, w_idx, torso_twist, is_secondary_non_front, &mut PairSight::default())
}

/// What every weapon and torso twist of one attacker shares against one target, worked out when the first weapon asks:
/// the line of sight, the spotter for indirect fire and whether hostile ECM covers the target.
#[derive(Default)]
pub struct PairSight {
    los: Option<crate::los::LosResult>,
    spotter: Option<Option<i32>>,
    ecm: Option<EcmFlags>,
}

/// The target number of weapon `w` of `a` at `t` depends on ECM or on the friends' TAG.
fn asks_roster(a: &Mech, w: usize, t: &Mech) -> bool {
    crate::c3net6::linked(a) || a.weapons[w].artemis_v || !t.x6_empty() || !crate::fire6::plain(a, w)
}

/// `weapon_to_hit_full` for several weapons of the same attacker at the same target on the same board and units: `pair`
/// starts empty and is handed to each call.
#[allow(clippy::too_many_arguments)]
pub fn weapon_to_hit_full_of(
    board: &Board,
    mechs: &[Mech],
    attacker_idx: usize,
    target_idx: usize,
    w_idx: usize,
    torso_twist: i8,
    is_secondary_non_front: bool,
    pair: &mut PairSight,
) -> Option<(i32, bool, bool)> {
    let attacker = &mechs[attacker_idx];
    let target = &mechs[target_idx];
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious {
        return None;
    }
    if attacker.sensors_blind() || !attacker.weapon_ready(w_idx) || pod_blinded(board, mechs, attacker) {
        return None;
    }
    let los = *pair.los.get_or_insert_with(|| crate::los::combat_los(board, attacker, target));
    let spot_mod = if !los.has_los && crate::fire6::may_fire_indirectly(attacker, w_idx) {
        *pair.spotter.get_or_insert_with(|| find_indirect_spotter_mod(board, mechs, attacker_idx, target_idx))
    } else {
        None
    };
    let ecm = if asks_roster(attacker, w_idx, target) {
        *pair.ecm.get_or_insert_with(|| crate::ecm6::pair(board, mechs, attacker, target))
    } else {
        EcmFlags::NONE
    };
    weapon_to_hit_precomputed(
        board,
        attacker,
        target,
        w_idx,
        torso_twist,
        is_secondary_non_front,
        los,
        spot_mod,
        ecm,
    )
}

/// Spotters of one Ranged Attack Phase (Core pp.62, 70). `spots[i]` is the target unit i spots; `pairs` holds
/// (attacker, target, spotter modifier) per indirect volley.
#[derive(Clone, Debug, Default)]
pub struct SpotPlan {
    pub spots: Vec<Option<crate::target6::Target>>,
    pub bindings: Vec<(crate::target6::Binding, i32)>,
    pub pairs: Vec<(usize, usize, i32)>,
}

impl SpotPlan {
    pub fn indirect_mod(&self, attacker_idx: usize, target_idx: usize) -> Option<i32> {
        self.pairs.iter().find(|p| p.0 == attacker_idx && p.1 == target_idx).map(|p| p.2)
    }
}

/// Assign spotters in declaration order, lowest modifier first. A unit spots one target per turn (Core p.62);
/// charging units cannot spot.
pub fn plan_spotters(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> SpotPlan {
    let attacking: Vec<bool> = (0..mechs.len())
        .map(|i| decls.iter().any(|d| d.attacker_idx == i && (d.weapon_mask | d.secondary_weapon_mask) != 0))
        .collect();
    let mut plan = SpotPlan { spots: vec![None; mechs.len()], pairs: Vec::new(), bindings: Vec::new() };
    for d in decls {
        let a = &mechs[d.attacker_idx];
        if !a.alive || a.shutdown || a.pilot_unconscious || a.charge.is_some() {
            continue;
        }
        let sec_mask = d.secondary_weapon_mask & !d.weapon_mask;
        let second = match d.secondary_target_idx {
            Some(s) if s != d.target_idx => (s, sec_mask),
            _ => (d.target_idx, 0),
        };
        for (t, mask) in [(d.target_idx, d.weapon_mask), second] {
            if mask == 0 || plan.pairs.iter().any(|p| p.0 == d.attacker_idx && p.1 == t) {
                continue;
            }
            let lrm = (0..a.num_weapons as usize).any(|w| mask & (1u32 << w) != 0 && crate::fire6::may_fire_indirectly(a, w));
            let tgt = &mechs[t];
            if !lrm || !tgt.alive || crate::los::combat_los(board, a, tgt).has_los {
                continue;
            }
            let mut best: Option<(i32, usize)> = None;
            for (i, m) in mechs.iter().enumerate() {
                if i == d.attacker_idx || !m.alive || m.team != a.team || m.shutdown || m.pilot_unconscious
                    || m.charge.is_some() || plan.spots[i].is_some_and(|x| x != crate::target6::Target::Unit(t))
                {
                    continue;
                }
                let los = crate::los::combat_los(board, m, tgt);
                if !los.has_los {
                    continue;
                }
                let cost = m.spotter_move_mod() + los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover)
                    - crate::probe::spotter_relief(board, a, m, tgt) - crate::bldsight6::hidden_mod(board, tgt) + i32::from(attacking[i]);
                if best.map_or(true, |b| cost < b.0) {
                    best = Some((cost, i));
                }
            }
            if let Some((cost, i)) = best {
                plan.spots[i] = Some(crate::target6::Target::Unit(t));
                plan.pairs.push((d.attacker_idx, t, cost));
            }
        }
    }
    plan
}

/// To-hit at resolution: indirect volleys use the planned spotter, and a spotter's own attacks take +1 (Core p.70).
pub fn weapon_to_hit_planned(
    board: &Board,
    mechs: &[Mech],
    attacker_idx: usize,
    target_idx: usize,
    w_idx: usize,
    torso_twist: i8,
    is_secondary_non_front: bool,
    plan: &SpotPlan,
) -> Option<(i32, bool, bool)> {
    let attacker = &mechs[attacker_idx];
    let target = &mechs[target_idx];
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious {
        return None;
    }
    if attacker.sensors_blind() || !attacker.weapon_ready(w_idx) || pod_blinded(board, mechs, attacker) {
        return None;
    }
    let los = crate::los::combat_los(board, attacker, target);
    let spot_mod = if !los.has_los && crate::fire6::may_fire_indirectly(attacker, w_idx) {
        if !crate::area6::cannon(attacker.weapons[w_idx].wtype) || plan.bindings.is_empty() { plan.indirect_mod(attacker_idx,target_idx) }
        else { plan.bindings.iter().find(|(b,_)| b.shooter==attacker_idx && b.mount==w_idx
            && b.target==crate::target6::Target::Unit(target_idx)).map(|p|p.1) }
    } else { None };
    let ecm = if asks_roster(attacker, w_idx, target) {
        crate::ecm6::pair(board, mechs, attacker, target)
    } else {
        EcmFlags::NONE
    };
    let (tn, cover, indirect) = weapon_to_hit_precomputed(
        board, attacker, target, w_idx, torso_twist, is_secondary_non_front, los, spot_mod, ecm,
    )?;
    // Core pp.70, 203: a spotter with an active command console takes no spotting modifier
    let spotter = plan.spots[attacker_idx].is_some() && attacker.tagged.is_none()
        && !(crate::game_rules::on(crate::game_rules::CONSOLE_SPOTTER) && crate::equipment_rules::console_active(attacker));
    Some((tn + i32::from(spotter), cover, indirect))
}

pub fn weapon_to_hit(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    w_idx: usize,
    torso_twist: i8,
    is_secondary_non_front: bool,
) -> Option<(i32, bool)> {
    direct_in(board, &[], attacker, target, w_idx, torso_twist, is_secondary_non_front)
}

pub(crate) fn direct_in(board: &Board, units: &[Mech], attacker: &Mech, target: &Mech, w_idx: usize,
    torso_twist: i8, is_secondary_non_front: bool) -> Option<(i32, bool)> {
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious {
        return None;
    }
    if attacker.sensors_blind() || !attacker.weapon_ready(w_idx) {
        return None;
    }
    let los = crate::los::combat_los(board, attacker, target);
    if !los.has_los {
        return None;
    }
    weapon_to_hit_precomputed(
        board,
        attacker,
        target,
        w_idx,
        torso_twist,
        is_secondary_non_front,
        los,
        None,
        crate::c3net6::forecast(board, units, attacker, target, crate::ecm6::lone(board, attacker, target)),
    )
    .map(|(tn, pc, _)| (tn, pc))
}

/// One 'Mech's weapon declaration. Bit w of a mask is weapon w.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WeaponDeclaration {
    pub attacker_idx: usize,
    pub target_idx: usize,
    pub torso_twist: i8,
    pub weapon_mask: u32,
    pub secondary_target_idx: Option<usize>,
    pub secondary_weapon_mask: u32,
    /// Core p.70. Location each weapon aims at, `AIM_NONE` for an ordinary shot. An illegal aim is ignored.
    pub aim: [u8; crate::mech::MAX_WEAPONS],
    /// Core p.182. Rapid-fire weapons in this mask fire one shot, not two.
    pub single_mask: u32,
    /// Core p.72. Index into `Mech::ammo` of the bin each weapon draws from, or `BIN_AUTO`. Shots the bin cannot
    /// supply fall back to the default chooser.
    pub bin: [u8; crate::mech::MAX_WEAPONS],
    /// Core p.72. Guns that fire a load that is not in them. Only in proposals: publishing one puts the load in the gun and
    /// clears this.
    pub other_load: crate::loads::Reload,
    /// New equipment, by `x6()` and `x6_mut()`: see x6.rs.
    pub x6: crate::x6::OrderStore,
}
crate::x6::debug_x6!(WeaponDeclaration {
    attacker_idx, target_idx, torso_twist, weapon_mask, secondary_target_idx, secondary_weapon_mask, aim, single_mask,
    bin, other_load,
});

pub const AIM_NONE: u8 = u8::MAX;
/// `WeaponDeclaration::bin` value of a weapon that names no bin.
pub const BIN_AUTO: u8 = u8::MAX;
pub const NO_BIN: [u8; crate::mech::MAX_WEAPONS] = [BIN_AUTO; crate::mech::MAX_WEAPONS];
/// `WeaponDeclaration::torso_twist` value for reversed arms (Core p.62), which exclude a torso twist.
pub const ARMS_REVERSED: i8 = 4;
pub const NO_AIM: [u8; crate::mech::MAX_WEAPONS] = [AIM_NONE; crate::mech::MAX_WEAPONS];

impl WeaponDeclaration {
    /// A declaration that fires nothing.
    pub const fn hold(attacker_idx: usize) -> Self {
        Self {
            attacker_idx,
            target_idx: attacker_idx,
            torso_twist: 0,
            weapon_mask: 0,
            secondary_target_idx: None,
            secondary_weapon_mask: 0,
            aim: NO_AIM,
            single_mask: 0,
            bin: NO_BIN,
            other_load: crate::loads::Reload::NONE,
            x6: crate::x6::OrderStore::NONE,
        }
    }
}

/// Ultra autocannons fire at most two shots (Core p.183). Rotary autocannons keep a fixed burst unless declared
/// single.
#[inline]
pub fn is_rapid_fire(spec: &crate::mech::WeaponSpec) -> bool {
    spec.max_shots == 2 && spec.cluster_rack == 0
}

/// Distance to `target` for the damage of weapon `w`: a snub-nose PPC under water counts the next bracket (Core p.127).
pub fn damage_distance(board: &Board, attacker: &Mech, w: usize, target: &Mech) -> i32 {
    let gun = attacker.weapons[w];
    gun.wtype.damage_distance(attacker.pos.distance(target.pos), is_location_submerged(board, attacker, gun.loc as usize))
}

/// Shots a rapid-fire weapon fires: the declared rate, or one if a single round is left. Heat and ammunition are
/// charged per shot (Core p.182).
#[inline]
pub fn rapid_fire_shots(attacker: &Mech, w_idx: usize, single: bool) -> u8 {
    let w = attacker.weapons[w_idx];
    let spec = w.wtype.spec();
    if spec.max_shots <= 1 || single {
        return if crate::table6::is_array(w.wtype) { crate::table6::array_shots(attacker, w_idx) } else { 1 };
    }
    attacker.ammo_for(w.wtype).min(u16::from(spec.max_shots)).max(1) as u8
}

/// Outcome of an aimed-shot declaration for one weapon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AimedShot {
    /// No legal aim: an ordinary shot.
    None,
    /// Legal aim at this location with this target number.
    At(usize, i32),
    /// Legal aim whose target number is above 12: the shot is not fired.
    Impossible,
}

/// Core pp.67, 127, 240: shots from under water at a partially submerged Mek strike its legs only.
pub fn strikes_wet_legs(board: &Board, attacker: &Mech, target: &Mech, w_idx: usize) -> bool {
    is_location_submerged(board, attacker, attacker.weapons[w_idx].loc as usize) && (target.water_cover(water_under(board,target)) || target.is_superheavy() && water_under(board,target)==1)
        && !crate::table6::is_torpedo(attacker, w_idx)
}

/// Whether a bot may aim weapon `w_idx` at `loc` (Core pp.67, 70, 200): an immobile target or a targeting computer, direct
/// fire, a single shot, no cluster weapon, a location that the shot can reach and that is still there.
#[allow(clippy::too_many_arguments)]
pub fn aim_legal(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    w_idx: usize,
    loc: usize,
    shots: u8,
    partial_cover: bool,
    is_indirect: bool,
) -> bool {
    loc <= LOC_RL
        && target.internal[loc] > 0
        && declared_aim(board, attacker, target, w_idx, loc as u8, shots, 0, partial_cover, is_indirect) != AimedShot::None
}

/// Target number of a bot's aimed shot (Core p.70); `None` where it may not aim.
#[allow(clippy::too_many_arguments)]
pub fn aimed_shot(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    w_idx: usize,
    aim: u8,
    shots: u8,
    tn: i32,
    partial_cover: bool,
    is_indirect: bool,
) -> AimedShot {
    if aim == AIM_NONE || !aim_legal(board, attacker, target, w_idx, aim as usize, shots, partial_cover, is_indirect) {
        return AimedShot::None;
    }
    declared_aim(board, attacker, target, w_idx, aim, shots, tn, partial_cover, is_indirect)
}

/// An aimed shot as MegaMek's server takes it, whoever declares it. It allows a destroyed location, from which the damage
/// goes inward. The rules are the same under water (Core pp.70, 200; Core patch 0273), from where only the legs of a 'Mech standing
/// in Depth 1 can be reached (pp.67, 127). `tn` already holds the -4 for an immobile target; the head replaces it by +3.
#[allow(clippy::too_many_arguments)]
pub fn declared_aim(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    w_idx: usize,
    aim: u8,
    shots: u8,
    tn: i32,
    partial_cover: bool,
    is_indirect: bool,
) -> AimedShot {
    let loc = aim as usize;
    let w = attacker.weapons[w_idx];
    let spec = crate::fire6::spec(attacker, w_idx, BIN_AUTO);
    // Core p.70 bars weapon types AE, C and F only: a Thunderbolt or a pod may be aimed at an immobile target (E8-R2). An
    // array rolls on the Cluster Hits Table (F3-R3).
    if loc > LOC_RL
        || !target.alive
        || is_indirect
        || shots != 1
        || crate::area6::cannon(w.wtype) || crate::arrow6::launcher(w.wtype)
        || spec.cluster_rack > 0
        || spec.is_streak
        || w.wtype.is_tag()
        || crate::table6::is_array(w.wtype)
    {
        return AimedShot::None;
    }
    let leg = target.is_leg(loc);
    if !crate::aiming::aimable(attacker, target, w_idx, loc)
        || partial_cover && leg
        || !leg && strikes_wet_legs(board, attacker, target, w_idx)
    {
        return AimedShot::None;
    }
    let tn = tn - i32::from(partial_cover) + crate::aiming::aim_mod(attacker, target, w_idx, loc);
    if tn > 12 {
        AimedShot::Impossible
    } else {
        AimedShot::At(loc, tn)
    }
}

/// Location of an aimed shot that hit: the named one on 4+ on 1d6, else the ordinary table, or that of a kick if the shot
/// reaches the legs only. Behind partial cover a leg result is rolled again (Core p.70), unless the aim was at a leg.
pub fn roll_aimed_location(arc: Arc, aim: usize, partial_cover: bool, legs_only: bool, rng: &mut Rng) -> (usize, bool, bool) {
    if rng.d6() >= 4 {
        return (aim, arc == Arc::Rear, false);
    }
    if legs_only {
        return (roll_kick_location(arc, rng), arc == Arc::Rear, false);
    }
    loop {
        let hit = roll_hit_location(arc, rng);
        if !(partial_cover && matches!(hit.0, LOC_LL | LOC_RL)) || matches!(aim, LOC_LL | LOC_RL) {
            return hit;
        }
    }
}

/// Piloting checks caused by physical attacks themselves, apart from their damage.
#[derive(Clone, Copy, Default)]
pub(crate) struct PhysicalChecks {
    count: usize,
    penalty: i32,
    /// Levels a fall by these rolls counts more: a wall held the unit out (Core p.131).
    levels: u8,
    /// A DFA attacker that landed in its target's hex owes its landing rolls
    landing: bool,
}

impl PhysicalChecks {
    pub(crate) fn add(&mut self, penalty: i32) {
        self.count += 1;
        self.penalty += penalty;
    }
}

/// Core pp.90, 110-113. New injuries trigger checks; all injuries already modify every roll through
/// Mech::psr_damage_mod.
fn resolve_attack_checks(
    board: &Board,
    mech: &mut Mech,
    before: &Mech,
    physical: PhysicalChecks,
    rng: &mut Rng,
) {
    checks_with(board, mech, before, physical, false, rng);
}

/// The same checks in the Movement Phase, where a consciousness roll comes as soon as it is triggered (Core p.117).
fn movement_checks(board: &Board, mech: &mut Mech, before: &Mech, rng: &mut Rng) {
    checks_with(board, mech, before, PhysicalChecks::default(), true, rng);
}

fn checks_with(board: &Board, mech: &mut Mech, before: &Mech, physical: PhysicalChecks, immediate_con_roll: bool, rng: &mut Rng) {
    if !mech.alive || mech.prone {
        return;
    }
    if mech.has_destroyed_gyro() {
        fall_or_dfa_miss(board, mech, immediate_con_roll, physical.landing, rng);
        return;
    }
    let heavy_damage = mech.damage_taken_this_phase >= 20;
    let mut checks = physical.count + heavy_damage as usize + crate::build6::new_gyro_roll(mech, before) as usize;
    // Core pp.80, 110: a landed DFA attacker rolls for a damaged gyro and once for each damaged leg. A failure is a
    // 0-level fall in the landing hex.
    let landing = physical.landing && crate::game_rules::on(crate::game_rules::CHARGE_DFA_ROLLS);
    if landing && mech.gyro_hits > 0 {
        checks += 1;
    }
    let quad = mech.is_quad();
    if mech.is_tripod() {
        let cl=crate::big_meks::CL;
        if mech.leg_unusable(cl) && !before.leg_unusable(cl) {return fall_or_dfa_miss(board,mech,immediate_con_roll,physical.landing,rng);}
        let (old,new)=(before.x6().center_leg[3],mech.x6().center_leg[3]);
        if new & !old & 7!=0 || landing && new & 15!=0 {checks+=1;}
    }
    if quad {
        let Some(n) = crate::quad6::attack_checks(mech, before, landing) else {
            return fall_or_dfa_miss(board, mech, immediate_con_roll, physical.landing, rng);
        };
        checks += n;
    }
    for (leg, loc) in [LOC_LL, LOC_RL].into_iter().enumerate().filter(|_| !quad) {
        if mech.leg_unusable(loc) {
            if !before.leg_unusable(loc) {
                fall_or_dfa_miss(board, mech, immediate_con_roll, physical.landing, rng);
                return;
            }
            if landing {
                checks += 1;
            }
            continue;
        }
        if (mech.leg_hip_hit[leg] && !before.leg_hip_hit[leg])
            || mech.leg_upper_lower_hits[leg] > before.leg_upper_lower_hits[leg]
        {
            checks += 1;
        } else if landing && (mech.leg_hip_hit[leg] || mech.leg_upper_lower_hits[leg] > 0 || mech.leg_foot_hit[leg]) {
            checks += 1;
        }
    }
    let penalty = physical.penalty + heavy_damage as i32 + if landing { mech.gyro_landing_mod() } else { 0 };
    for _ in 0..checks {
        if !crate::industrial::check(board, mech, mech.pos, penalty, rng) {
            if physical.levels > 0 {
                apply_fall(board, mech, physical.levels, immediate_con_roll, rng);
            } else {
                fall_or_dfa_miss(board, mech, immediate_con_roll, physical.landing, rng);
            }
            break;
        }
    }
}

/// The rolls for critical hits outside an attack phase, `before` being the unit without them.
pub(crate) fn checks_after_hits(board: &Board, mech: &mut Mech, before: &Mech, rng: &mut Rng) {
    let damage = std::mem::take(&mut mech.damage_taken_this_phase);
    movement_checks(board, mech, before, rng);
    mech.damage_taken_this_phase = damage.saturating_add(mech.damage_taken_this_phase);
}

#[cfg(test)]
#[path = "heavy_duty_gyro_checks.rs"]
mod heavy_duty_gyro_checks;

/// The checks a collapse at the end of an attack phase calls for; `before`: the unit before it, its other checks of the
/// phase made. The modifiers of those count, the roll for 20 points is not made twice (Core p.110).
pub(crate) fn checks_after_collapse(board: &Board, mech: &mut Mech, before: &Mech, earlier: i32, rng: &mut Rng) {
    let rolled = before.damage_taken_this_phase >= 20;
    let taken = if rolled { std::mem::take(&mut mech.damage_taken_this_phase) } else { 0 };
    let checks = PhysicalChecks { penalty: earlier + i32::from(rolled), ..Default::default() };
    resolve_attack_checks(board, mech, before, checks, rng);
    mech.damage_taken_this_phase = mech.damage_taken_this_phase.saturating_add(taken);
}

/// Core p.79: a DFA attacker that fails a roll in the Ranged Attack Phase does not fall then; its DFA misses.
fn fall_or_dfa_miss(board: &Board, mech: &mut Mech, immediate_con_roll: bool, landing: bool, rng: &mut Rng) {
    if crate::charge_dfa::airborne(mech) {
        if let Some(o) = mech.charge.as_mut() {
            o.forced_miss = true;
        }
    } else {
        apply_fall(board, mech, u8::from(landing && mech.weather.core_wind), immediate_con_roll, rng);
    }
}

/// Landing rolls of a jump (Core pp.50, 113): one per gyro hit and damaged leg, then the water entry, then `rubble`: that of the
/// landing hex, read before the landing, since rubble that the landing itself makes asks for no roll (p.136).
pub(crate) fn jump_landing(board: &Board, mech: &mut Mech, rubble: bool, rng: &mut Rng) {
    if !mech.alive || mech.prone {
        return;
    }
    let checks = u8::from(mech.gyro_hits > 0) + mech.legs_forcing_landing_psr();
    for _ in 0..checks {
        if !crate::industrial::check(board, mech, mech.pos, mech.gyro_landing_mod(), rng) {
            apply_fall(board, mech, 0, false, rng);
            return;
        }
    }
    // A cancelled DFA lands before the physical phase. The host checks
    // water before gravity and wind here, unlike a regular movement jump.
    let depth = crate::bldsight6::water(board, mech);
    if mech.weather.core_wind && depth > 0 && !crate::industrial::water_check(board, mech, mech.pos, rng) {
        apply_fall(board, mech, depth, false, rng);
        return;
    }
    if crate::ground::falls_in_strange_gravity(board, mech, 0, rng) {
        apply_fall(board, mech, 0, false, rng);
        return;
    }
    // The ordinary wind modifier is already in the base PSR. Do not add it twice.
    if mech.in_wind() && !roll_psr_at(board, mech, mech.pos, 0, rng) {
        apply_fall(board, mech, 1, false, rng);
        return;
    }
    if !mech.weather.core_wind && depth > 0 && !crate::industrial::water_check(board, mech, mech.pos, rng) {
        apply_fall(board, mech, depth, false, rng);
    }
    if !mech.prone && rubble && !crate::industrial::check(board, mech, mech.pos, 0, rng) {
        apply_fall(board, mech, 0, false, rng);
    }
}

/// `apply_committed_hit_from` without a named source.
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn apply_committed_hit(
    board: &Board, target: &mut Mech, loc: usize, rear: bool, points: u32,
    tac: bool, cover: bool, immediate: bool, rng: &mut Rng,
) {
    apply_committed_hit_from(board, target, loc, rear, points, HitClass::default(), tac, cover, immediate, rng);
}

// Core pp.86-90, 99. A lethal hit cancels neither another accepted attack nor the remaining missile groups.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_committed_hit_from(
    board: &Board, target: &mut Mech, loc: usize, rear: bool, points: u32, hit: HitClass,
    tac: bool, cover: bool, immediate: bool, rng: &mut Rng,
) {
    let damage = if (loc == LOC_HD || loc == LOC_CT) && !crate::struct6::counts_pips(target) {
        let panel = if rear && loc == LOC_CT { ARMOR_CTR } else { loc };
        points.min(u32::from(target.armor[panel]) + u32::from(target.internal[loc]))
    } else {
        points
    };
    if target.alive {
        apply_damage_from(board, target, loc, rear, damage, hit, tac, cover, immediate, rng);
        return;
    }
    // Damage to a casualty is resolved on a private record; the unit is never reactivated.
    let mut record = *target;
    record.alive = true;
    apply_damage_from(board, &mut record, loc, rear, damage, hit, tac, cover, immediate, rng);
    record.alive = false;
    *target = record;
}

/// Resolve all declared weapon attacks simultaneously.
pub fn resolve_weapon_phase(
    board: &mut Board,
    mechs: &mut [Mech],
    decls: &[WeaponDeclaration],
    rng: &mut Rng,
) {
    resolve_fire(board, mechs, decls, rng, false, None, None);
}

/// Only a host with alternating declarations calls this. Playouts on the same thread must not consume the host's
/// registry.
pub fn resolve_declared_weapon_phase(
    board: &mut Board, mechs: &mut [Mech], decls: &[WeaponDeclaration], rng: &mut Rng,
) -> crate::other_targets::round::Charges {
    resolve_committed(board, mechs, decls, rng, None)
}

pub(crate) fn resolve_committed(
    board: &mut Board, mechs: &mut [Mech], decls: &[WeaponDeclaration], rng: &mut Rng,
    arrows: Option<&mut crate::arrow6::Phase<'_>>,
) -> crate::other_targets::round::Charges {
    assert!(crate::alternating_turns::on());
    assert_eq!(decls, crate::alternating_turns::declared().as_slice(), "public declarations changed");
    for i in crate::alternating_turns::club_finders() {
        assert!(decls.contains(&WeaponDeclaration::hold(i)));
        if decls.iter().any(|d| crate::spotter_plan::named(d) == Some(i)) {
            eprintln!("a unit cannot both spot and pick up a club: unit {i}");
        }
    }
    let mut charges = crate::other_targets::round::Charges::default();
    resolve_fire(board, mechs, decls, rng, true, arrows, Some(&mut charges));
    crate::target6::check_committed();
    charges
}

pub(crate) fn resolve_fire(
    board: &mut Board, mechs: &mut [Mech], decls: &[WeaponDeclaration], rng: &mut Rng, committed: bool,
    mut arrows: Option<&mut crate::arrow6::Phase<'_>>,
    mixed: Option<&mut crate::other_targets::round::Charges>,
) {
    let as_loaded: Vec<WeaponDeclaration>;
    let decls: &[WeaponDeclaration] = if decls.iter().any(|d| !d.other_load.is_none()) {
        as_loaded = decls.iter().map(|d| crate::loads::commit(mechs, *d)).collect();
        &as_loaded
    } else {
        decls
    };
    refresh_pods(board, mechs);
    let mut snapshot: Vec<Mech> = mechs.to_vec();
    let settled = if committed { None } else { crate::fire6::settle_all(board, &snapshot, decls) };
    let decls: &[WeaponDeclaration] = settled.as_deref().unwrap_or(decls);
    let postured = if committed { None } else { crate::tag6::settle_all(board, &snapshot, decls) };
    let decls: &[WeaponDeclaration] = postured.as_deref().unwrap_or(decls);
    // Core pp.62, 70: a declaration that names no spotter is completed by `spotter_plan::assign`.
    let named: Vec<WeaponDeclaration>;
    let decls: &[WeaponDeclaration] = if !committed && crate::game_rules::on(crate::game_rules::SPOTTER_CHOICE) {
        named = crate::spotter_plan::assign_sides(board, &snapshot, decls);
        &named
    } else {
        decls
    };
    // Core p.123: flamers may be turned on an enemy's flammable hex
    let lit: Vec<WeaponDeclaration>;
    let mut hex_attacks: Vec<crate::fire_smoke::HexAttack> = Vec::new();
    let built = board.has_bld();
    crate::fire_smoke::begin_on(built);
    let decls: &[WeaponDeclaration] = if committed {
        hex_attacks = crate::alternating_turns::hex_attacks();
        decls
    } else if crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) {
        match crate::fire_smoke::plan_simultaneous(board, &snapshot, decls) {
            Some((d, h)) => {
                lit = d;
                hex_attacks = h;
                &lit
            }
            None => decls,
        }
    } else {
        decls
    };

    let razed: Vec<WeaponDeclaration>;
    let at_structures = if committed || !built { None } else { crate::bldcalc6::decide_all(board, &snapshot, decls, &hex_attacks) };
    let decls: &[WeaponDeclaration] = match at_structures {
        Some((d, h)) => {
            razed = d;
            hex_attacks.extend(h);
            &razed
        }
        None => decls,
    };

    // Core p.79: finding a club replaces every other action of the phase
    let clubbed: Vec<WeaponDeclaration>;
    let found = if committed { None } else { crate::equipment_rules::find_clubs(board, mechs, decls) };
    let decls: &[WeaponDeclaration] = match found {
        Some(d) => {
            clubbed = d;
            &clubbed
        }
        None => {
            if !committed { crate::heat6::add(board, &snapshot, decls, &mut hex_attacks); }
            decls
        }
    };
    for d in decls {
        if crate::mek_turrets::independent(&snapshot[d.attacker_idx]) {
            crate::mek_turrets::apply(&mut snapshot[d.attacker_idx], d, true);
            crate::mek_turrets::apply(&mut mechs[d.attacker_idx], d, false);
        }
    }
    // The sides chosen for lines to a hex hold for this phase only.
    let lines = board.hex_lines.clone();
    if let std::borrow::Cow::Owned(chosen) = crate::target6::firing_board(board,&snapshot,&hex_attacks,rng) { board.hex_lines = chosen.hex_lines; }
    // Core p.188: a capacitor declared as firing is no longer charged in this phase; `heat6::fire` reads the snapshot.
    for a in &hex_attacks {
        crate::special6::discharge(&mut mechs[a.attacker], a.w_idx);
    }
    for m in mechs.iter_mut() {
        m.damage_taken_this_phase = 0;
        begin_attack_critical_scope(m);
        m.arm_fired_this_turn = [false; 2];
        m.leg_fired_this_turn = [false; 2];
        m.weapon_heat_this_turn = 0;
        if m.x6().fired {
            m.x6_mut().fired = false;
        }
        m.ams_shots_this_turn = 0;
        m.twisted_in_weapon_phase = false;
    }
    crate::tag6::keep_postures(mechs);
    if let Some(p) = arrows.as_mut() { p.launch(mechs); }

    let mut spot_plan = if crate::game_rules::on(crate::game_rules::SPOTTER_CHOICE) {
        let p = if committed {
            crate::spotter_plan::plan_with_hex(board, &snapshot, decls, &hex_attacks, &crate::alternating_turns::spot_orders())
        } else { crate::spotter_plan::plan(board, &snapshot, decls) };
        for _ in &p.pairs {
            crate::game_rules::count(crate::game_rules::C_INDIRECT_NAMED);
        }
        p
    } else {
        plan_spotters(board, &snapshot, decls) // Core pp.62, 70
    };
    if built && !committed {
        crate::spotter_plan::spot_structures(&mut spot_plan, &hex_attacks);
    }
    if built {
        // p.70: who fires is known now, and with it what each spotter of a structure adds.
        let firing: Vec<usize> = decls.iter().filter(|d| d.weapon_mask | d.secondary_weapon_mask != 0).map(|d| d.attacker_idx)
            .chain(hex_attacks.iter().map(|a| a.attacker)).collect();
        crate::bldfire6::note_spotters(board, &snapshot, &mut hex_attacks, |s| firing.contains(&s));
    }
    if let Some(p) = arrows.as_ref() { p.bind(&mut spot_plan); }
    // Core pp.69-70: spotting costs +1 on the unit's own attacks this turn.
    if crate::move_rules::on(crate::move_rules::SPOTTING_COST) {
        for (i, m) in mechs.iter_mut().enumerate() {
            // Erratum E05: a unit that spots by a TAG hit of the TAG step takes no modifier for it.
            let by_tag = board.switches.on(crate::equipment_switches::TAG_STEP) && snapshot[i].tagged.is_some();
            m.spotting = !by_tag && spot_plan.spots.get(i).is_some_and(|s| s.is_some());
        }
    }
    // To-hit rolls and ammunition precede all location and damage effects.
    struct PendingHit {
        shooter:usize, target:usize, mount:usize,
        blast: Option<crate::area6::Shell>, saturation: bool, defender: usize,
        partial_cover:bool, is_indirect:bool, shots:u8, ecm:EcmFlags, distance:i32, arc:Arc,
        aim:Option<usize>, shot:Option<crate::fire6::Shot>, extra:u8,
    }
    // The same stream determines who spends a shared round and who gets
    // each location die. Only the extended path expands mixed volleys.
    use crate::target6::Step;
    let mut shells = Vec::new();
    let mut next_hex = 0usize;
    // The damage of the phase to structures; stays empty on a board without them.
    let mut ledger = crate::bldfire6::Ledger::default();
    let mut roll_hex = |actor: usize, rows:&[crate::fire_smoke::HexAttack], mechs: &mut [Mech],
                        rng: &mut Rng, pending: &mut Vec<PendingHit>| {
        if !rows.is_empty() {
            crate::keyed_dice::split(rng, crate::keyed_dice::For::HexAttack, actor, 0);
            crate::fire_smoke::roll_hexes(board, &snapshot, mechs, rows, rng, Some(&spot_plan), &mut shells, &mut ledger);
            // Core pp.72-74. Append before the next shooter, but pay for all
            // shots before the first damage roll. A hex shell has no unit target.
            for (shooter, mount, area) in shells.drain(..) {
                // Bind only after the hit. The hex, not any particular occupant, was targeted.
                let saturation = crate::area6::apollo(&snapshot[shooter], mount);
                let target = if saturation {
                    let Some(i) = snapshot.iter().position(|m| m.alive && m.pos == area.aim) else { continue };
                    i
                } else { shooter };
                pending.push(PendingHit { shooter, mount, target, blast:(!saturation).then_some(area),
                    saturation, defender:target,
                    partial_cover:false, is_indirect:false, shots:1, ecm:EcmFlags::NONE,
                    distance:0, arc:Arc::Front, aim:None, shot:None, extra:0 });
            }
        }
    };
    let mut pending=Vec::new();
    // Core p.194: shots that a friend with a Nemesis pod draws.
    let podded = snapshot.iter().any(|m| m.alive && crate::narc6::carries(m, crate::narc6::NEMESIS));
    crate::keyed_dice::begin_volley();
    for decl in decls {
        crate::special6::charge(&mut mechs[decl.attacker_idx], decl);
        let sec_mask = decl.secondary_weapon_mask & !decl.weapon_mask;
        let start=next_hex;
        if committed {
            while hex_attacks.get(next_hex).is_some_and(|h| h.attacker == decl.attacker_idx) { next_hex+=1; }
        }
        let own_hex=&hex_attacks[start..next_hex];
        let ordered = committed && crate::area6::armed(&snapshot[decl.attacker_idx])
            && (!own_hex.is_empty() || decl.x6().sequence.iter().any(|&r|r!=0));
        // A torso twist or arm reversal stands even if every weapon attack was refused.
        if !ordered && decl.weapon_mask == 0 && sec_mask == 0 && (!committed || decl.posture() == 0) {
            roll_hex(decl.attacker_idx, own_hex, mechs, rng, &mut pending);
            continue;
        }
        let att_snap = &snapshot[decl.attacker_idx];
        if !att_snap.alive || att_snap.shutdown || att_snap.pilot_unconscious || att_snap.charge.is_some() {
            continue;
        }

        // Core p.62: reversed arms replace a torso twist
        let flip = decl.torso_twist == ARMS_REVERSED && att_snap.can_reverse_arms();
        if flip {
            mechs[decl.attacker_idx].arms_reversed = true;
            crate::attack_rules::count(crate::attack_rules::C_ARMS_REVERSED);
        }
        let hit_twist = if flip { ARMS_REVERSED } else { decl.posture() };
        crate::quad6::turn_turret(&mut mechs[decl.attacker_idx], hit_twist);
        let twist = if att_snap.prone || att_snap.is_quad() || decl.torso_twist == ARMS_REVERSED { 0 } else { att_snap.twist_limit(decl.torso_twist) };
        mechs[decl.attacker_idx].torso_twist = twist;
        if twist != 0 {
            mechs[decl.attacker_idx].twisted_in_weapon_phase = true;
        }

        let mut prone_arm_used: Option<usize> = None;
        let roles = crate::phase_history::roles(board,att_snap,&snapshot,decl,&hex_attacks)
            .expect("invalid primary in a settled volley");
        let secondary = decl.secondary_target_idx.filter(|&t| t != decl.target_idx && sec_mask != 0);
        let targets = [
            Step::Unit(decl.target_idx, decl.weapon_mask, roles.unit_secondary(false)),
            Step::Unit(secondary.unwrap_or(decl.target_idx), if secondary.is_some() { sec_mask } else { 0 }, roles.unit_secondary(true)),
        ];

        let expanded;
        let stream = if ordered || decl.has_more() {
            let mut steps = if decl.has_more() {
                decl.groups(&snapshot).into_iter().map(|(t, m, second)| Step::Unit(t, m, second || roles.unit_secondary(false) && roles.unit_secondary(true))).collect()
            } else { targets.to_vec() };
            if ordered { steps = crate::target6::ordered(decl, &steps, own_hex); }
            expanded = steps;
            &expanded[..]
        } else { &targets[..] };
        let led = arrows.as_ref().is_some_and(|p| p.leads(decl.attacker_idx));
        for &step in stream {
            let (cur_target_idx,cur_mask,is_secondary) = match step {
                Step::Unit(t,m,s) => (t,m,s || led),
                Step::Hex(k) => {
                    roll_hex(decl.attacker_idx,&own_hex[k..=k],mechs,rng,&mut pending);
                    continue;
                }
            };
            if cur_mask == 0 {
                continue;
            }
            let tgt_snap = &snapshot[cur_target_idx];
            if !tgt_snap.alive {
                continue;
            }

            let arc = crate::los::combat_arc(board,att_snap,tgt_snap);
            let dist = att_snap.pos.distance(tgt_snap.pos);
            let ecm = crate::ecm6::pair(board, &snapshot, att_snap, tgt_snap);

            for w_idx in crate::shot_order::of(board, att_snap, tgt_snap, decl, cur_mask) {
                let w = att_snap.weapons[w_idx];
                if crate::quad6::props_on_arm(att_snap) && w.arm().is_some() {
                    match prone_arm_used {
                        None => {
                            prone_arm_used = w.arm();
                            if crate::game_rules::on(crate::game_rules::PROP_ARM_CHOICE) {
                                crate::game_rules::count(crate::game_rules::C_PROP_ARM);
                            }
                        }
                        Some(prev) if prev != w.limb() => continue,
                        _ => {}
                    }
                }

                let units = crate::fire6::firing(&snapshot, decl.attacker_idx, w_idx, decl.bin[w_idx]);
                let firer = &units[decl.attacker_idx];
                let shot = crate::fire6::altered(att_snap, w_idx, decl.bin[w_idx]);
                let planned = |b: &Board| weapon_to_hit_planned(b, &units, decl.attacker_idx, cur_target_idx, w_idx,
                    hit_twist, is_secondary, &spot_plan);
                // A declared attack whose target number later rises above 12 is an automatic miss: heat and
                // ammunition are spent.
                let misses_past_twelve = crate::attack_rules::on(crate::attack_rules::LATE_AUTOMATIC_MISS);
                let got = match planned(&*board) {
                    None if misses_past_twelve => crate::attack_rules::uncapped(|| planned(&*board)),
                    x => x,
                };
                let Some((tn, partial_cover, is_indirect)) = got else {
                    continue;
                };
                let saturation = decl.x6().saturation >> w_idx & 1 != 0;
                if saturation && !crate::area6::apollo(att_snap, w_idx) { continue; }
                let tn = tn + crate::special6::level_mod(att_snap, w_idx, decl.x6().level[w_idx])
                    + 4 * i32::from(saturation && tgt_snap.is_immobile());
                let auto_miss = misses_past_twelve && tn > 12;

                let mut spec = crate::special6::declared(att_snap, w_idx, decl.x6().level[w_idx]);
                if is_indirect && w.wtype.improved_atm() { spec.is_streak = false; }
                let shots_to_fire: u8 = crate::ac6::shots(&mechs[decl.attacker_idx], w_idx, decl);
                let aimed = if auto_miss { AimedShot::None } else { declared_aim(board, firer, tgt_snap, w_idx, decl.aim[w_idx],
                    shots_to_fire, tn, partial_cover, is_indirect) };
                let late = committed && misses_past_twelve && (auto_miss || aimed == AimedShot::Impossible) && {
                    let k = decls.iter().position(|d| std::ptr::eq(d, decl)).unwrap();
                    let prefix = &decls[..=k];
                    let prior_hex: Vec<_> = hex_attacks.iter().copied()
                        .filter(|a| prefix.iter().any(|d| d.attacker_idx == a.attacker)).collect();
                    let prior = crate::spotter_plan::plan_with_hex(board, &snapshot, prefix, &prior_hex,
                        &crate::alternating_turns::spot_orders());
                    // Adjusts only for the attacker's own spotting and for the named spotter attacking.
                    match weapon_to_hit_planned(board, &units, decl.attacker_idx,
                            cur_target_idx, w_idx, hit_twist, is_secondary, &prior)
                            .map(|(t, c, i)| (t + crate::special6::level_mod(att_snap, w_idx, decl.x6().level[w_idx]), c, i)) {
                        Some((old_tn, cover, indirect)) if old_tn + 1 == tn
                            && cover == partial_cover && indirect == is_indirect => {
                            if decl.aim[w_idx] == AIM_NONE {
                                old_tn == 12
                            } else {
                                matches!(declared_aim(board, firer, tgt_snap, w_idx,
                                    decl.aim[w_idx], shots_to_fire, old_tn, cover, indirect),
                                    AimedShot::At(_, 12))
                            }
                        }
                        _ => false,
                    }
                };
                let (tn, aim) = match aimed {
                    AimedShot::None => (tn, None),
                    AimedShot::At(loc, aimed_tn) => (aimed_tn, Some(loc)),
                    AimedShot::Impossible if late => (13, Some(decl.aim[w_idx] as usize)),
                    AimedShot::Impossible => continue,
                };

                // Streak: roll to hit before spending ammunition or heat
                if committed && cost_log() {
                    eprintln!("COST unit {} {} {tn}",decl.attacker_idx,w_idx);
                }
                crate::keyed_dice::split(rng, crate::keyed_dice::For::HitRoll, decl.attacker_idx, w_idx);
                use crate::narc6::Redirect;
                let diversion = if podded && !is_indirect {
                    crate::narc6::redirect(board, &units, decl.attacker_idx, cur_target_idx, w_idx, hit_twist, is_secondary,
                        &spot_plan, shot.as_ref(), rng)
                } else {
                    Redirect::No
                };
                let drawn = !matches!(diversion, Redirect::No);
                // A burst may jam and a caseless feed may break on the roll of an attack that cannot hit (Core p.242; F2-R1). Such a
                // roll is thrown: a bot's count of expected hits (`keyed_dice::expected_hit`) gives no number to jam on.
                let numbered = crate::area6::cannon(w.wtype) || matches!(w.wtype, WeaponType::TsempRepeating | WeaponType::RiscHyperLaser)
                    || crate::mek_c::insulated(att_snap, w_idx) || crate::mek_group_d::pulsed(att_snap, w_idx, decl.x6().level[w_idx])
                    || crate::ac6::rolls_for_jam(att_snap, w_idx, shots_to_fire) || crate::munition6::rolls_for_feed(shot.as_ref()) || crate::mek_b_weapons::rolls_for_failure(w.wtype);
                let counted = if numbered || drawn { None } else { crate::keyed_dice::expected_hit(decl.attacker_idx, cur_target_idx, tn) };
                let hit_roll = if drawn || auto_miss && !late && !numbered { 0 } else if let Some(r) = counted { r } else {
                    i32::from(crate::keyed_dice::even_2d6(crate::keyed_dice::TO_HIT).unwrap_or_else(|| rng.roll_2d6()))
                };
                if spec.is_streak {
                    if hit_roll < tn {
                        streak_unlocked(&mut mechs[decl.attacker_idx], w.limb()); // no lock: no heat, no ammunition
                        continue;
                    }
                    if crate::table6::draws_ammo(att_snap, w_idx) && !consume_declared(&mut mechs[decl.attacker_idx],att_snap,w_idx,decl.bin[w_idx],committed) {
                        continue;
                    }
                    mechs[decl.attacker_idx].weapon_heat_this_turn =
                        mechs[decl.attacker_idx].weapon_heat_this_turn.saturating_add(spec.heat);
                } else {
                    if crate::table6::draws_ammo(att_snap, w_idx) {
                        let mut fired = 0u8;
                        for _ in 0..shots_to_fire {
                            if consume_declared(&mut mechs[decl.attacker_idx],att_snap,w_idx,decl.bin[w_idx],committed) {
                                fired += 1;
                            }
                        }
                        if fired == 0 {
                            continue;
                        }
                        crate::ac6::jam(&mut mechs[decl.attacker_idx], w_idx, hit_roll, fired);
                        mechs[decl.attacker_idx].weapon_heat_this_turn = mechs[decl.attacker_idx]
                            .weapon_heat_this_turn
                            .saturating_add(spec.heat.saturating_mul(fired));
                    } else {
                        mechs[decl.attacker_idx].weapon_heat_this_turn =
                            mechs[decl.attacker_idx].weapon_heat_this_turn.saturating_add(spec.heat);
                    }
                }

                crate::table6::spend(&mut mechs[decl.attacker_idx], w_idx);
                crate::mek_b_weapons::extra_heat(&mut mechs[decl.attacker_idx], w_idx, rng);
                crate::special6::discharge(&mut mechs[decl.attacker_idx], w_idx);
                crate::cooling6::note_shot(&mut mechs[decl.attacker_idx]);
                if w.limb() == LOC_LA {
                    mechs[decl.attacker_idx].arm_fired_this_turn[0] = true;
                } else if w.limb() == LOC_RA {
                    mechs[decl.attacker_idx].arm_fired_this_turn[1] = true;
                } else if matches!(w.loc as usize,LOC_LL|LOC_RL) {
                    let side=usize::from(w.loc as usize==LOC_RL);
                    mechs[decl.attacker_idx].leg_fired_this_turn[side]=true;
                }

                if crate::mek_c::check_shot(board, &mut mechs[decl.attacker_idx], w_idx, hit_roll, rng) {
                    continue;
                }
                crate::mek_group_d::check_shot(board, &mut mechs[decl.attacker_idx], w_idx, decl.x6().level[w_idx], hit_roll, rng);
                // E10-R1/R5. Only the actual victim enters defence assignment.
                if drawn {
                    if let Redirect::Struck(f) = diversion {
                        pending.push(PendingHit { shooter: decl.attacker_idx, target: f.target, blast: None, saturation: false, defender: f.target, mount: w_idx,
                            partial_cover: f.partial_cover, is_indirect: false, shots: shots_to_fire,
                            ecm: f.ecm, distance: f.distance, arc: f.arc, aim: None, shot, extra: 0 });
                    }
                    continue;
                }
                let blast = if crate::area6::cannon(w.wtype) {
                    Some(crate::area6::Shell::unit(board,att_snap,w_idx,hit_twist,tgt_snap,tn-hit_roll))
                } else { None };
                if crate::mek_b_weapons::misfire(board, &mut mechs[decl.attacker_idx], w_idx, hit_roll, rng)
                    || crate::munition6::feed_breaks(&mut mechs[decl.attacker_idx], w_idx, shot.as_ref(), hit_roll, rng)
                    || blast.is_none() && hit_roll < tn {
                    continue;
                }

                pending.push(PendingHit {shooter:decl.attacker_idx, target:cur_target_idx, mount:w_idx,
                    blast, saturation, defender:cur_target_idx,
                    partial_cover,is_indirect,shots:shots_to_fire,ecm,distance:dist,arc,aim,shot,
                    extra:crate::special6::extra(att_snap,w_idx,decl.x6().level[w_idx])});
            }
        }
        if !ordered { roll_hex(decl.attacker_idx, own_hex, mechs, rng, &mut pending); }
    }
    if committed {
        assert_eq!(next_hex, hex_attacks.len(), "hex attacks out of declaration order");
    }
    // Of the flights an AMS can engage, take those with the greatest expected damage, stable on ties.
    let mut threats: Vec<Vec<(usize, f32, u8)>> = vec![vec![]; mechs.len()];
    for (index,hit) in pending.iter().enumerate(){
        if hit.blast.is_some() || hit.saturation { continue; }
        let b=&snapshot[hit.target];
        if b.shutdown || b.pilot_unconscious || !crate::special6::ams_ready(b) {continue}
        let a=&snapshot[hit.shooter];
        let w=a.weapons[hit.mount];
        let spec=w.wtype.spec();
        let pod=hit.shot.as_ref().and_then(|s|crate::narc6::threat(w.wtype,s));
        if pod.is_none() && (!matches!(spec.class,crate::mech::WeaponClass::Missile)||!crate::table6::interceptable(w.wtype)) {continue}
        let covers=crate::special6::ams_covering(board,b,a.pos);
        if covers==0 {continue}
        let guided = !hit.ecm.any() && !hit.is_indirect && w.guided() && crate::guidance::guides(a,hit.mount);
        let priority=match (pod,&hit.shot) {
            (Some(v),_) => v,
            (None,Some(s)) => s.threat(),
            _ => w.wtype.expected_damage_on_hit_with_mod(hit.distance,i32::from(spec.cluster_mod)+if guided {w.guidance_bonus()}else{0})
                *crate::ecm6::streak_share(&spec,hit.ecm),
        };
        threats[hit.target].push((index,priority*crate::armour6::weapon_worth(b,w.wtype,hit.distance),covers));
    }
    // Core pp.197, 206: all occupants may defend, but at most one AMS
    // engages the salvo. Offer it to the first covering system with capacity.
    for (index, hit) in pending.iter_mut().enumerate().filter(|(_, h)| h.saturation) {
        let from = snapshot[hit.shooter].pos;
        for (i, b) in snapshot.iter().enumerate() {
            if !b.alive || b.pos != snapshot[hit.target].pos || b.shutdown || b.pilot_unconscious
                || !crate::special6::ams_ready(b) { continue; }
            let covers = crate::special6::ams_covering(board, b, from);
            if covers == 0 { continue; }
            threats[i].push((index, 0.0, covers));
            if crate::equipment_rules::assigned(threats[i].clone()).iter().any(|e| e.index == index) {
                hit.defender = i;
                break;
            }
            threats[i].pop();
        }
    }
    let threats: Vec<Vec<_>> = threats.into_iter().map(crate::equipment_rules::assigned).collect();
    // Core p.95: an allotted AMS round counts as fired before any attack of the phase resolves.
    let allotted = crate::equipment_rules::allot_ams(mechs, &pending, |h| h.defender, &threats);
    let defence = if !pending.is_empty() && crate::pd6::has_apds(mechs) {
        let flights: Vec<_> = pending.iter().map(|h| crate::pd6::Flight { from: snapshot[h.shooter].pos, target: h.target,
            weapon: snapshot[h.shooter].weapons[h.mount].wtype, worth: if h.blast.is_some() {None} else {h.shot.map(|s| s.threat())} }).collect();
        crate::pd6::allot(board, mechs, &flights)
    } else { Vec::new() };
    // Retained handlers precede new volleys. Within an activation, resolve
    // its close launches immediately before its ordinary damage groups.
    let mut activations = decls.iter().map(|d| d.attacker_idx);
    let mut previous_actor = None;
    if let Some(p) = arrows.as_mut() { p.land(board,&snapshot,mechs,&mut ledger,rng,None); }
    for (index,PendingHit {shooter,target:cur_target_idx,mount:w_idx,partial_cover,is_indirect,
        shots:shots_to_fire,ecm,distance:dist,arc,aim,shot,extra,blast,saturation,defender}) in pending.into_iter().enumerate() {
        if let Some(p) = arrows.as_mut() {
            if previous_actor != Some(shooter) {
                for actor in activations.by_ref() {
                    p.land(board,&snapshot,mechs,&mut ledger,rng,Some(actor));
                    if actor==shooter {break;}
                }
                previous_actor=Some(shooter);
            }
        }
        // Before anything this attack still rolls: MegaMek checks as soon as a unit's last attack is made (p.135).
        if built && committed { ledger.finish_before(board, decls.iter().map(|d| d.attacker_idx), shooter, rng); }
        let apds = defence.get(index).copied().flatten();
        if let Some(area) = blast {
            crate::keyed_dice::split(rng, crate::keyed_dice::For::Damage, shooter, w_idx);
            let center = area.resolve(board, &snapshot, mechs, shooter, w_idx, partial_cover.then_some(cur_target_idx), &mut ledger, rng);
            if let Some(p) = arrows.as_mut() { p.cannon_impact(board, center); }
            continue;
        }
        if saturation {
            crate::keyed_dice::split(rng, crate::keyed_dice::For::Damage, shooter, w_idx);
            let from = snapshot[shooter].pos;
            let area = {
                let engaged = allotted.as_ref().map_or_else(|| {
                    let d = &mut mechs[defender];
                    if let Some(e) = threats[defender].iter().find(|e| e.index == index) {
                        if crate::special6::engage(d, e) {
                            d.ams_shots_this_turn += 1;
                            return true;
                        }
                    }
                    false
                }, |a| a[index]);
                let rack = snapshot[shooter].weapons[w_idx].wtype.spec().cluster_rack;
                let roll = i32::from(rng.roll_2d6()) - 4 * i32::from(engaged) + crate::pd6::cluster_mod(apds);
                crate::area6::saturation(snapshot[cur_target_idx].pos, rack, roll) // aimed at the hex, also below a unit on a roof
            };
            area.resolve(board, &snapshot, mechs, shooter, from, None, &mut ledger, rng);
            continue;
        }
        let att_snap=&snapshot[shooter];
        let struck = if built {
            crate::bldfire6::cover_of(board, att_snap, &snapshot[cur_target_idx], is_indirect).of_shot(partial_cover)
        } else { Default::default() };
        let w=att_snap.weapons[w_idx];
        let spec=crate::special6::at_range(shot.map_or_else(||w.wtype.spec(),|s|s.spec),dist);
        // A Narc or iNarc pod attaches itself, unless it is an explosive one; TAG illuminates.
        if let Some(s) = shot.as_ref().filter(|_| crate::narc6::is_launcher(w.wtype)) {
            if crate::table6::single_stopped(allotted.as_ref().is_some_and(|a| a[index]), apds, rng)
                || crate::narc6::attach(board, &mut mechs[cur_target_idx], s.munition, arc, aim, partial_cover, rng) {
                continue;
            }
        }
        if w.wtype.is_tag() {
            continue;
        }

        debug_assert!(snapshot[cur_target_idx].alive);
        crate::keyed_dice::split(rng, crate::keyed_dice::For::Damage, shooter, w_idx);
        let target = &mut mechs[cur_target_idx];
        let hit = if target.x6_empty() { HitClass::default() } else { crate::munition6::hit_class(w.wtype, shot.as_ref()) };
        let apply_damage = |target: &mut Mech, loc: usize, rear: bool, points: u32, tac: bool, cover: bool, rng: &mut Rng| {
            crate::melee6::external_hit(board, target, loc, rear, points, hit, tac, cover, false, rng)
        };
        let dmg_before = target.damage_taken_this_phase;
        let wet = is_location_submerged(board, att_snap, w.loc as usize);
        let per_hit_dmg = if w.wtype == WeaponType::NailRivet {
            u32::from(rng.d6())
        } else {
            shot.map_or_else(|| w.wtype.damage_from(dist, wet), |s| s.spec.damage) as u32 + u32::from(extra)
        };
        // What a building takes that covers the target: no shield, armour or rifle rule of the target's lessens it.
        let on_cover = per_hit_dmg;
        let per_hit_dmg = crate::pd6::damped(target, w.wtype, per_hit_dmg);

        if crate::table6::missile_stopped(w.wtype, allotted.as_ref().is_some_and(|a| a[index]), apds, rng) {
            // Core p.206: a single missile is destroyed.
        } else if crate::table6::is_array(w.wtype) {
            let hits = crate::table6::array_hits(shots_to_fire, rng);
            let (loc, is_rear, tac) = roll_on_with_cover(board, target, arc, partial_cover, rng);
            for _ in 0..hits {
                if built { ledger.strike(shooter, struck, target, loc, on_cover); }
                apply_damage(target, loc, is_rear, per_hit_dmg, tac, partial_cover, rng);
            }
        } else if spec.cluster_rack > 0 {
            // Cluster modifier: MRM -1, ATM +2, Apollo +1, Artemis IV +2 (the last not under enemy ECM)
            let mut cmod = spec.cluster_mod as i32 + w.wtype.range_cluster_mod(dist);
            if spec.is_mrm && w.has_apollo {
                cmod = 0; // Core p.197
            }
            if let Some(s) = &shot {
                // A friendly Nemesis victim carries the enemy's homing pods.
                if att_snap.team != target.team || s.munition != crate::mech::Munition::NarcEquipped {
                    cmod = s.cluster_mod(target, is_indirect, ecm);
                }
            } else if !ecm.any() {
                if !is_indirect && w.guided() && crate::guidance::guides(att_snap, w_idx) {
                    cmod += w.guidance_bonus();
                }
            } else if spec.is_atm {
                cmod = 0; // ECM negates the ATM's Artemis
            }

            // Core p.206: each AMS engages up to two salvos per turn at -4 on the cluster roll
            let mut ams_engaged = allotted.as_ref().is_some_and(|a| a[index]);
            if allotted.is_none() && matches!(spec.class, crate::mech::WeaponClass::Missile)
                && threats[cur_target_idx].iter().any(|e| e.index == index)
                && target.has_ams()
                && target.ams_ammo > 0
                && target.ams_shots_this_turn < 2 * target.num_ams()
                && !target.shutdown
                && !target.pilot_unconscious
            {
                target.consume_ams_round();
                target.weapon_heat_this_turn = target.weapon_heat_this_turn.saturating_add(1);
                target.ams_shots_this_turn += 1;
                ams_engaged = true;
            }

            let hits: u8 = if spec.is_streak && !(is_indirect && w.wtype.improved_atm()) && !ecm.breaks_streak() {
                if ams_engaged || apds.is_some() {
                    // Core p.206. An intercepted Streak uses a fixed row without a roll, the 7 row for an ordinary system.
                    cluster_hits(spec.cluster_rack, crate::pd6::streak_row(ams_engaged, apds))
                } else {
                    spec.cluster_rack
                }
            } else if let Some(n) = crate::keyed_dice::expected_cluster(spec.cluster_rack,
                cmod - if ams_engaged { 4 } else { 0 } + crate::pd6::cluster_mod(apds), ams_engaged || apds.is_some(), rng) {
                n
            } else {
                let raw_roll = i32::from(crate::keyed_dice::even_2d6(crate::keyed_dice::TO_HIT).unwrap_or_else(|| rng.roll_2d6()))
                    + cmod - if ams_engaged { 4 } else { 0 } + crate::pd6::cluster_mod(apds);
                if (ams_engaged || apds.is_some()) && raw_roll < 2 {
                    0 // Core p.206: can reach 0
                } else {
                    cluster_hits(spec.cluster_rack, raw_roll)
                }
            };

            if crate::munition6::burns(shot.as_ref()) {
                let leg = crate::munition6::burn(board, target, hits, partial_cover, arc, rng);
                if built && leg { ledger.strike(shooter, struck, target, LOC_LL, 0); }
            }

            let total_msl_dmg = (hits as u32) * per_hit_dmg;
            let grp_sz = spec.cluster_group.max(1) as u32;
            let mut rem = total_msl_dmg;
            while rem > 0 {
                let grp = rem.min(grp_sz);
                rem -= grp;
                let (loc, is_rear, tac) = if crate::table6::is_torpedo(att_snap, w_idx) {
                    crate::table6::cluster_location(board, target, true, arc, partial_cover, rng)
                } else {
                    roll_volley_location(board, arc, target, partial_cover, cur_target_idx, grp, rng)
                };
                if built { ledger.strike(shooter, struck, target, loc, grp); }
                // Only the 'Mech's armour is eaten by acid; cover takes the group as it is.
                let grp = crate::munition6::missile_damage(shot.as_ref(), target, loc, is_rear, grp);
                apply_damage(target, loc, is_rear, grp, tac, partial_cover, rng);
            }
        } else if spec.max_shots > 1 {
            // Ultra autocannon: 2 shots, no jam (Core p.183). Rotary: the declared rate.
            let shots_hit = if shots_to_fire == 1 {
                1
            } else {
                cluster_hits(shots_to_fire, rng.roll_2d6() as i32)
            };
            for _ in 0..shots_hit {
                // A single shot may be aimed, two may not (Core p.70).
                let ((loc, is_rear, tac), cover) = match aim {
                    Some(a) => { crate::los::count_rule(crate::los::RULE_AIMED_SHOT); (crate::wet6::aimed_location(board, target, arc, a, partial_cover, false, rng), partial_cover && target.is_leg(a)) }
                    None => (roll_volley_location(board, arc, target, partial_cover, cur_target_idx, per_hit_dmg, rng), partial_cover),
                };
                if built { ledger.strike(shooter, struck, target, loc, on_cover); }
                apply_damage(target, loc, is_rear, per_hit_dmg, tac, cover, rng);
            }
        } else {
            let wet_leg_target = wet && strikes_wet_legs(board, att_snap, target, w_idx);
            let ((loc,is_rear,tac),cover)=if let Some(a)=aim {
                crate::los::count_rule(crate::los::RULE_AIMED_SHOT);
                (crate::wet6::aimed_location(board, target,arc,a,partial_cover,wet_leg_target,rng),partial_cover&&target.is_leg(a))
            } else if wet_leg_target {
                ((crate::quad6::kick_location(target,arc,rng),arc==Arc::Rear,false),partial_cover)
            } else {
                (roll_volley_location(board, arc, target, partial_cover, cur_target_idx, per_hit_dmg, rng),partial_cover)
            };
            if built { ledger.strike(shooter, struck, target, loc, on_cover); }
            // Core p.66: "the attack strikes the cover instead", so its heat does not reach the target either. Heat-dissipating armour
            // lets none through (p.202).
            let struck_cover = cover && target.is_leg(loc);
            if crate::mek_c::tsemp(w.wtype) {
                // TSEMPHandler counts the hit after the normal zero-damage packet, even at partial cover.
                crate::mek_c::pulse(target, rng);
                continue;
            }
            // TaserEffects.resolve: neither damage nor effect above 100 tons.
            if w.wtype == WeaponType::MekTaser && target.tonnage > 100 {
                continue;
            }
            let taser = (w.wtype == WeaponType::MekTaser && !struck_cover).then(|| crate::mek_c::protection(target, loc, is_rear));
            let cool = crate::armour6::dissipates(target, loc, is_rear);
            if w.wtype.rolls_heat() {
                // Core p.189: outside heat, and with a plasma cannon nothing else.
                let heat = crate::heat_worth::roll(w.wtype, rng);
                if !struck_cover && !cool {
                    target.outside_heat = target.outside_heat.saturating_add(heat);
                }
            }
            if !struck_cover && shot.is_some_and(|s| s.munition == crate::mech::Munition::FluidCoolant) {
                let mut x = target.x6_mut();
                x.external_cooling = (x.external_cooling + 3).min(9);
            }
            if w.wtype == WeaponType::NailRivet && target.armor[crate::melee6::standing_loc(target, loc)] > 0 {
                continue;
            }
            if per_hit_dmg == 0 {
                continue;
            }
            let per_hit_dmg = crate::special6::rifle_damage(&spec, target, loc, is_rear, per_hit_dmg);
            let ap = shot.map_or(0, |s| s.ap);
            let before = (ap != 0).then_some(*target);
            apply_damage(target, loc, is_rear, per_hit_dmg, tac, cover, rng);
            if let Some(protection) = taser {
                crate::mek_c::taser(target, protection, rng);
            }
            if let Some(before) = before {
                crate::munition6::ap_check(board, target, &before, loc, is_rear, ap, rng);
            }
            // Core p.183: flamers deal damage and heat
            if spec.is_flamer && target.alive && !cool && !struck_cover {
                if crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) {
                    // Outside heat, added in the Heat Phase under the cap of 15 (Core pp.102-103)
                    target.outside_heat = target.outside_heat.saturating_add(spec.target_heat);
                } else {
                    target.heat += i16::from(spec.target_heat);
                }
            }
        }

        // Not what a friend's Nemesis pod drew to him (Core p.194).
        let drawn = podded && target.team == att_snap.team;
        let dealt = if drawn { 0 } else { target.damage_taken_this_phase.saturating_sub(dmg_before) as u32 };
        mechs[shooter].total_damage_dealt =
            mechs[shooter].total_damage_dealt.saturating_add(dealt);
    }

    // Freeze targets from the same pre-volley state as Mek declarations. All
    // damage must precede the common fall, consciousness and displacement checks.
    if board.encounter.is_some() {
        if let Some(charges) = mixed {
            let orders = crate::other_targets::round::declare(board, &snapshot);
            let fire = crate::other_targets::round::other_fire(board, &snapshot, &orders, decls);
            *charges = orders.fire(board, mechs, rng);
            charges.fire = fire;
        }
    }
    if !committed && !hex_attacks.is_empty() {
        crate::fire_smoke::resolve_in_phase(board, &snapshot, mechs, &hex_attacks, rng, None, &mut ledger);
    }
    if let Some(p) = arrows { p.land(board, &snapshot, mechs, &mut ledger, rng, Some(usize::MAX)); }
    board.hex_lines = lines;
    if built {
        ledger.finish_all(board, rng);
        crate::bldburn6::note(&ledger);
    }
    for m in mechs.iter_mut() {
        crate::ac6::resolve_unjam(m, rng);
    }
    let slides = board.switches.on(crate::equipment_switches::AVALANCHE);
    for (i, before) in snapshot.iter().enumerate() {
        crate::keyed_dice::split(rng, crate::keyed_dice::For::FireChecks, i, 0);
        resolve_attack_checks(board, &mut mechs[i], before, PhysicalChecks::default(), rng);
        if slides {
            crate::terrain6::settle(board, mechs, i, false, rng);
        }
    }
    if built {
        crate::bldfall6::end_attack_phase(board, mechs, |_| 0, rng);
    }
    // Core pp.80, 117: a landing whose target is gone belongs to this phase, and all falls and seatbelt hits precede its one roll.
    if crate::attack_rules::on(crate::attack_rules::DFA) {
        crate::charge_dfa::settle_before_physical(board, mechs, rng);
    }
    let mut rolled = [0u8; crate::mech::MOST_UNITS];
    for (i, m) in mechs.iter_mut().enumerate() {
        crate::keyed_dice::split(rng, crate::keyed_dice::For::FirePilot, i, 0);
        rolled[i] = owed_rolls(m);
        resolve_deferred_consciousness(m, rng);
        m.attack_crit_start = 0;
    }
    // A target removed here counts as destroyed before the Physical Attack Phase (p.80)
    let remove_first = crate::attack_rules::on(crate::attack_rules::DFA_LANDS_WITHOUT_TARGET);
    if remove_first {
        remove_disarmed_immobile(mechs); // Core p.99
    }
    // Once more: who was knocked out just now misses with a charge, and a target may have been removed. No second roll for anyone.
    if crate::attack_rules::on(crate::attack_rules::DFA) {
        crate::charge_dfa::settle_before_physical(board, mechs, rng);
        for (m, rolled) in mechs.iter_mut().zip(rolled) {
            forget_rolls(m, rolled);
            resolve_deferred_consciousness(m, rng);
        }
    }
    if !remove_first {
        remove_disarmed_immobile(mechs); // Core p.99
    }
    if slides {
        crate::terrain6::none_waits(board, mechs, false, rng);
    }
    // Main asks anew only before the physical attacks; a new ECM pod works at once.
    if crate::narc6::end_phase(mechs) {
        refresh_pods(board, mechs);
    }
}

/// The warriors of the crew that still owe the Consciousness Roll of this phase, a bit each.
fn owed_rolls(m: &Mech) -> u8 {
    if m.is_tripod() { m.x6().crew_pending } else { u8::from(m.pending_con_roll) | u8::from(m.crew2.pending_con) << 1 }
}

/// Core p.117: one Consciousness Roll a phase. Drops the ones that `rolled` have made already.
fn forget_rolls(m: &mut Mech, rolled: u8) {
    if owed_rolls(m) & rolled == 0 {
        return;
    }
    if m.is_tripod() {
        m.x6_mut().crew_pending &= !rolled;
        m.pending_con_roll = m.x6().crew_pending != 0;
    } else {
        m.pending_con_roll &= rolled & 1 == 0;
        m.crew2.pending_con &= rolled & 2 == 0;
    }
}

/// Core p.80: a cancelled DFA lands even when elimination skipped the ranged attacks.
pub fn settle_displacements(board: &mut Board, mechs: &mut [Mech], rng: &mut Rng) {
    if crate::attack_rules::on(crate::attack_rules::DFA) {
        crate::charge_dfa::settle_before_physical(board, mechs, rng); // Core p.80
        // A fall on that landing may have hurt a pilot.
        for m in mechs.iter_mut() {
            resolve_deferred_consciousness(m, rng);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicalKind {
    None,
    Kick,
    PunchLeft,
    PunchRight,
    PunchBoth,
    /// The weapon built into this arm.
    MeleeLeft,
    MeleeRight,
    /// A club found on the field.
    Club,
    Charge,
    DFA,
    /// Core p.83: displaces, no damage.
    Push,
    /// A quad's kick into its rear arc (Core p.238).
    MuleKick,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PhysicalDeclaration {
    pub attacker_idx: usize,
    pub target_idx: usize,
    pub kind: PhysicalKind,
    pub physical_twist: i8,
    /// Core p.81. The Punch or Kick table that a hatchet, sword, mace or retractable blade calls for +4, else `Full`.
    pub table: PhysTable,
    /// New equipment, by `x6()` and `x6_mut()`: see x6.rs.
    pub x6: crate::x6::PhysicalX6,
}
crate::x6::debug_x6!(PhysicalDeclaration {
    attacker_idx, target_idx, kind, physical_twist, table,
});

impl PhysicalKind {
    /// Place of the weapon in `Mech::melee_weapon`.
    pub const fn weapon(self) -> Option<usize> {
        match self {
            PhysicalKind::MeleeLeft => Some(0),
            PhysicalKind::MeleeRight => Some(1),
            PhysicalKind::Club => Some(crate::mech::HELD),
            _ => None,
        }
    }
}

/// Target hex floor minus attacker hex floor (Core p.77).
#[inline]
pub fn level_offset(board: &Board, attacker: &Mech, target: &Mech) -> i32 {
    i32::from(crate::bld6::floor(board, target)) - i32::from(crate::bld6::floor(board, attacker))
}

/// Target modifiers for physical attacks, cumulative (Core pp.63-66, 69): immobile -4, prone -2 adjacent or +1
/// farther, and the modifier earned by moving.
#[inline]
pub fn target_state_mod(target: &Mech, dist: i32) -> i32 {
    let mut m = target.earned_tmm();
    if target.is_immobile() {
        m -= 4;
    }
    if target.prone {
        m += if dist <= 1 { -2 } else { 1 };
    }
    m
}

/// Hit location table of a physical attack (Core pp.77, 80-82).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysTable {
    Kick,
    Punch,
    Full,
    FullRear,
}

/// Different Levels Table (Core p.77): a punch at a target one level higher uses the Kick table, a kick at one level
/// lower the Punch table. Prone targets use the full table (p.81), a DFA its rear column (p.80).
pub fn physical_table(board: &Board, attacker: &Mech, target: &Mech, kind: PhysicalKind) -> PhysTable {
    let rel = level_offset(board, attacker, target);
    if target.is_superheavy() {
        if let Some(table)=crate::big_meks::contact(target.prone,rel,kind) {return table;}
    }
    match kind {
        PhysicalKind::Kick | PhysicalKind::MuleKick => {
            if target.prone {
                PhysTable::Full
            } else if rel < 0 {
                PhysTable::Punch
            } else {
                PhysTable::Kick
            }
        }
        PhysicalKind::PunchLeft | PhysicalKind::PunchRight | PhysicalKind::PunchBoth => {
            if !target.prone && rel > 0 { PhysTable::Kick } else { PhysTable::Punch }
        }
        PhysicalKind::MeleeLeft | PhysicalKind::MeleeRight | PhysicalKind::Club => {
            if target.prone || rel == 0 {
                PhysTable::Full
            } else if rel > 0 {
                PhysTable::Kick
            } else {
                PhysTable::Punch
            }
        }
        PhysicalKind::DFA => {
            if target.prone { PhysTable::FullRear } else { PhysTable::Punch }
        }
        _ => PhysTable::Full,
    }
}

/// Roll a location on `table`: (location, rear, through-armor critical chance).
pub fn roll_physical_location(table: PhysTable, arc: Arc, rng: &mut Rng) -> (usize, bool, bool) {
    match table {
        PhysTable::Kick => (roll_kick_location(arc, rng), false, false),
        PhysTable::Punch => {
            let (loc, rear) = roll_punch_location(arc, rng);
            (loc, rear, false)
        }
        PhysTable::Full => roll_hit_location(arc, rng),
        PhysTable::FullRear => roll_hit_location(Arc::Rear, rng),
    }
}

/// Core p.81: kicks are -1 to hit. The hit table is chosen before the partial cover of Depth 1 is tested (pp.77,
/// 127).
#[derive(Clone,Copy,PartialEq)]
pub(crate) enum Contact {Kick,Punch,Weapon}

pub(crate) fn contact_modifier(board:&Board,a:&Mech,b:&Mech,kind:Contact)->Option<i32>{
    let table=match kind{Contact::Kick=>PhysTable::Kick,Contact::Punch=>PhysTable::Punch,Contact::Weapon=>PhysTable::Full};
    contact_modifier_on(board,a,b,kind,table)
}

/// `table` is the one an attack on the same level uses.
pub(crate) fn contact_modifier_on(board:&Board,a:&Mech,b:&Mech,kind:Contact,table:PhysTable)->Option<i32>{
    let from=crate::bldsight6::water(board,a);
    let to=crate::bldsight6::water(board,b);
    let underwater=from>=a.height_levels() || kind==Contact::Kick && from>=1;
    if a.is_superheavy() && from==1 && (to>=b.height_levels() || b.water_cover(to)) {return None;}
    if to>=b.height_levels() && !underwater {return None}
    if !b.water_cover(to) {return Some(0)}
    let delta=crate::bld6::floor(board,b)-crate::bld6::floor(board,a);
    let lower_table=delta>0 || delta==0 && table==PhysTable::Kick;
    let upper_table=(delta<0 || delta==0 && table==PhysTable::Punch) && !b.is_quad();
    Some(i32::from(!((underwater&&lower_table)||(!underwater&&upper_table))))
}

pub(crate) fn contact_damage(board:&Board,b:&Mech,loc:usize,damage:u32,cover:i32,kick_table:bool)->u32{
    if cover>0 && !kick_table && b.is_leg(loc){return 0}
    // Core pp.77, 89. Cover tests the roll. Only then follow a missing
    // location inward and halve once, before any ordinary overflow.
    if is_location_submerged(board,b,crate::melee6::standing_loc(b,loc)){damage/2}else{damage}
}

pub fn kick_to_hit(board: &Board, attacker: &Mech, target: &Mech) -> Option<i32> {
    kick_to_hit_with_leg(board,attacker,target,0).or_else(||kick_to_hit_with_leg(board,attacker,target,1))
}

pub fn kick_to_hit_with_leg(board:&Board,attacker:&Mech,target:&Mech,leg:usize)->Option<i32>{
    // Core pp.81, 238. The same posture and state checks precede either choice of leg pair.
    if leg >= 2 || !attacker.alive || !target.alive || attacker.prone || attacker.shutdown
        || attacker.pilot_unconscious || attacker.stuck || attacker.pos.distance(target.pos) != 1
    {
        return None;
    }
    if attacker.is_quad() {
        return crate::quad6::quad_kick_to_hit(board, attacker, target, leg);
    }
    if crate::melee6::barred(attacker, LOC_LL + leg) || attacker.leg_fired_this_turn[leg]
        || attacker.leg_hip_hit.iter().any(|&hit| hit) || attacker.leg_unusable(LOC_LL) || attacker.leg_unusable(LOC_RL)
    {
        return None;
    }
    let a_floor = crate::bld6::floor(board, attacker);
    let t_floor = crate::bld6::floor(board, target);
    // Core p.77. Same level, or a standing target one level below.
    if attacker.is_tripod() && (!attacker.tripod_stable() || attacker.center_damage().hip) {return None;}
    if t_floor != a_floor && (if target.is_superheavy() {crate::big_meks::contact(target.prone,level_offset(board,attacker,target),PhysicalKind::Kick).is_none()} else {target.prone || t_floor != a_floor - 1}) {
        return None;
    }
    if crate::los::firing_arc(attacker.pos,attacker.facing,if attacker.is_tripod() {attacker.torso_twist} else {0},target.pos)!=Arc::Front {
        return None;
    }

    let target_mod = target.tmm() - if target.prone { 2 } else { 0 };

    let tn = (attacker.piloting as i32) + attacker.sensor_physical_mod() + attacker.physical_mod(target) + attacker.industrial_attack_mod() + i32::from(crate::mek_c::modular(attacker))
        - 1
        + attacker.attacker_move_mod()
        + i32::from(attacker.spotting && !crate::attack_rules::on(crate::attack_rules::SPOTTING_FREE_PHYSICAL))
        + 2*i32::from(attacker.center_damage().actuators)+i32::from(attacker.center_damage().foot)
        + attacker.leg_upper_lower_hits.iter().map(|&x|2*i32::from(x)).sum::<i32>()
        + attacker.leg_foot_hit.iter().filter(|&&x|x).count() as i32
        + target_mod
        + contact_modifier(board,attacker,target,Contact::Kick)?
        + crate::probe::target_cover(board, attacker, target) + crate::bldhit6::contact_mod(board, attacker, target, PhysTable::Kick)
        + crate::gear6::legs_mod(attacker);

    if tn > 12 && !crate::game_rules::physical_no_cap() { None } else { Some(tn) }
}

/// Core p.82: punches are -1 to hit. A torso twist is allowed if none was made in the weapon phase.
pub fn punch_to_hit_with_twist(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    arm: usize,
    phys_twist: i8,
) -> Option<i32> {
    if !attacker.alive
        || !target.alive
        || attacker.prone
        || attacker.shutdown
        || attacker.pilot_unconscious
    {
        return None;
    }
    if attacker.is_quad() { return None; } // Core p.238: no arms
    let loc = if arm == 0 { LOC_LA } else { LOC_RA };
    if attacker.internal[loc] == 0 || attacker.hull_breached(loc) || attacker.arm_shoulder_hit[arm] || attacker.arm_fired_this_turn[arm] {
        return None;
    }
    if attacker.arms_reversed || crate::melee6::barred(attacker, loc) {
        return None; // Core p.62: no punch with reversed arms
    }
    // Core p.82: no punch with a destroyed shoulder.
    if attacker.arm_shoulder_hit[arm] {
        return None;
    }
    if attacker.pos.distance(target.pos) != 1 {
        return None;
    }
    let a_floor = crate::bld6::floor(board, attacker);
    let t_floor = crate::bld6::floor(board, target);
    // Standing targets on the same level, or any posture one level above.
    if !(target.is_superheavy() && t_floor==a_floor-1) && t_floor != a_floor + 1 && (target.prone || t_floor != a_floor) {
        return None;
    }
    let eff_twist = if attacker.twisted_in_weapon_phase {
        attacker.torso_twist
    } else {
        attacker.twist_limit(phys_twist)
    };
    if attacker.is_tripod() && crate::los::firing_arc(attacker.pos,attacker.facing,eff_twist,target.pos)!=Arc::Front {return None;}
    if !weapon_in_arc(attacker.pos, attacker.facing, eff_twist, loc, false, target.pos) {
        return None;
    }

    let target_mod = target.tmm() - if target.prone { 2 } else { 0 };
    // Core pp.82, 194: a claw is at +0, not the punch's -1, and needs no hand.
    let claw = attacker.claw[arm];
    let arm_pen = if !attacker.arm_has_lower[arm] { 2 } else { 0 }
        + if !attacker.arm_has_hand[arm] && !claw { 1 } else { 0 }
        + 2*i32::from(attacker.arm_upper_hit[arm]);

    let tn = (attacker.piloting as i32) + attacker.sensor_physical_mod() + attacker.physical_mod(target) + attacker.industrial_attack_mod() + i32::from(crate::mek_c::modular(attacker))
        - i32::from(!claw)
        + attacker.attacker_move_mod()
        + i32::from(attacker.spotting && !crate::attack_rules::on(crate::attack_rules::SPOTTING_FREE_PHYSICAL))
        + target_mod
        + contact_modifier(board,attacker,target,Contact::Punch)?
        + crate::probe::target_cover(board, attacker, target) + crate::bldhit6::contact_mod(board, attacker, target, PhysTable::Punch)
        + crate::gear6::arm_mod(attacker, loc)
        + arm_pen;

    if tn > 12 && !crate::game_rules::physical_no_cap() { None } else { Some(tn) }
}

pub fn punch_to_hit(board: &Board, attacker: &Mech, target: &Mech, arm: usize) -> Option<i32> {
    punch_to_hit_with_twist(board, attacker, target, arm, attacker.torso_twist)
}

/// Core pp.77, 79, 81, 194: hatchet -1, sword, blade and vibroblade -2, mace and lance +1.
pub fn melee_to_hit(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    arm: usize,
    phys_twist: i8,
) -> Option<i32> {
    melee_to_hit_on(board, attacker, target, arm, phys_twist, PhysTable::Full)
}

/// The same with the Punch or Kick table called for +4 (Core pp.77, 81): not with a club, lance or industrial tool
/// (ClubAttackAction.hasHitTableChoice), nor at a standing Mek on another
/// level, whose table is given.
pub fn melee_to_hit_on(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    arm: usize,
    phys_twist: i8,
    table: PhysTable,
) -> Option<i32> {
    let mw = attacker.melee_weapon[arm];
    let torso = attacker.x6().torso_tools & (1 << arm) != 0;
    if mw == MeleeWeapon::None || attacker.is_quad() && (!torso || phys_twist != attacker.torso_twist
        || !matches!(mw, MeleeWeapon::Backhoe | MeleeWeapon::WreckingBall | MeleeWeapon::DualSaw
            | MeleeWeapon::Combine | MeleeWeapon::Chainsaw)) {
        return None;
    }
    if !attacker.alive
        || !target.alive
        || attacker.prone
        || attacker.shutdown
        || attacker.pilot_unconscious
    {
        return None;
    }
    if matches!(mw, MeleeWeapon::Club | MeleeWeapon::TreeClub) {
        return (table == PhysTable::Full).then(|| crate::equipment_rules::club_to_hit(board, attacker, target, phys_twist)).flatten();
    }
    if table != PhysTable::Full && (mw == MeleeWeapon::Lance || mw.is_industrial() || !target.prone && level_offset(board, attacker, target) != 0) {
        return None;
    }
    let loc = attacker.swing_location(arm);
    if attacker.internal[loc] == 0 || attacker.hull_breached(loc)
        || !torso && (attacker.arm_fired_this_turn[arm] || attacker.arms_reversed || crate::melee6::barred(attacker, loc)) {
        return None; // Core p.62: not with reversed arms
    }
    // Core p.82: no physical weapon attack with a destroyed shoulder or hand. A hand missing by design has no effect, nor
    // has either on a retractable blade (p.195).
    let hand_lost = !attacker.arm_has_hand[arm] && attacker.crits[loc].contains(&CritSlot::Hand);
    if !torso && (attacker.arm_shoulder_hit[arm] || hand_lost && mw != MeleeWeapon::RetractableBlade) {
        return None;
    }
    if attacker.pos.distance(target.pos) != 1 {
        return None;
    }
    let a_floor = crate::bld6::floor(board, attacker);
    let t_floor = crate::bld6::floor(board, target);
    if target.is_superheavy() && a_floor!=t_floor {
        crate::big_meks::contact(target.prone,level_offset(board,attacker,target),PhysicalKind::MeleeLeft)?;
    } else if target.prone {
        // Core p.77: prone targets on the same level or one higher
        if a_floor != t_floor && a_floor != t_floor - 1 {
            return None;
        }
    } else if (a_floor - t_floor).abs() > 1 {
        return None;
    }

    let eff_twist = if attacker.twisted_in_weapon_phase {
        attacker.torso_twist
    } else {
        attacker.twist_limit(phys_twist)
    };
    if attacker.is_tripod() && crate::los::firing_arc(attacker.pos,attacker.facing,eff_twist,target.pos)!=Arc::Front {return None;}
    let rear = attacker.x6().rear_tools & (1 << arm) != 0;
    if !weapon_in_arc(attacker.pos, attacker.facing, eff_twist, loc, rear, target.pos) {
        return None;
    }

    let weapon_mod = match mw {
        MeleeWeapon::Hatchet => -1,
        MeleeWeapon::Sword | MeleeWeapon::RetractableBlade
            | MeleeWeapon::VibroSmall | MeleeWeapon::VibroMedium | MeleeWeapon::VibroLarge => -2,
        MeleeWeapon::Mace | MeleeWeapon::Lance => 1,
        MeleeWeapon::None | MeleeWeapon::Club | MeleeWeapon::TreeClub => 0,
        tool => tool.tool_modifier(),
    };
    let target_mod = target.tmm() - if target.prone { 2 } else { 0 };

    let tn = (attacker.piloting as i32) + attacker.sensor_physical_mod() + attacker.physical_mod(target) + attacker.industrial_attack_mod() + i32::from(crate::mek_c::modular(attacker))
        + weapon_mod
        + attacker.attacker_move_mod()
        + i32::from(attacker.spotting && !crate::attack_rules::on(crate::attack_rules::SPOTTING_FREE_PHYSICAL))
        + target_mod
        + contact_modifier_on(board,attacker,target,Contact::Weapon,table)?
        + crate::probe::target_cover(board, attacker, target) + crate::bldhit6::contact_mod(board, attacker, target, table)
        + crate::gear6::arm_mod(attacker, loc)
        + if table == PhysTable::Full { 0 } else { 4 }
        + if torso { 0 } else { attacker.melee_actuator_mod(arm) };

    if tn > 12 && !crate::game_rules::physical_no_cap() { None } else { Some(tn) }
}

/// Core pp.77-78. The destination was paid for during movement.
pub fn charge_to_hit(board: &Board, attacker: &Mech, target: &Mech) -> Option<i32> {
    let order = attacker.charge?;
    if order.resolved || order.target_id != target.id || order.target_pos != target.pos
        || !attacker.alive || !target.alive || attacker.prone || attacker.is_immobile() || target.prone && !(target.is_superheavy() && level_offset(board,attacker,target)==-1)
        || attacker.used_minimum_movement || attacker.pos.neighbor(attacker.facing) != target.pos
    {
        return None;
    }
    let tgt_p = if target.is_immobile() { 4 } else { target.piloting as i32 };
    let pilot = i32::from(attacker.piloting);
    let tn = pilot + (pilot - tgt_p) + attacker.attacker_move_mod() + target.tmm() + attacker.sensor_physical_mod() + attacker.industrial_attack_mod() + attacker.physical_mod(target)
        + crate::probe::target_cover(board, attacker, target) + crate::bldhit6::target_mod(board, target, true)
        + crate::gear6::legs_mod(attacker);
    if tn > 12 { None } else { Some(tn) }
}

/// Core p.78. A preview supplies the approach distance; a declared charge already includes the target's hex in its
/// hexes moved.
#[inline]
pub fn charge_damage_dealt(attacker: &Mech) -> u32 {
    let distance = attacker.hexes_moved.saturating_add(u8::from(attacker.charge.is_none()));
    crate::mek_c::charge_dealt(attacker, distance)
}

/// Core p.78: charge damage to the attacker is target tons / 10, rounded up.
#[inline]
pub fn charge_damage_taken(target: &Mech) -> u32 {
    ((target.tonnage as u32) + 9) / 10
}

/// DFA to-hit (Core pp.77, 79-80): Piloting, plus Piloting minus target Piloting (4 if immobile), +3 for jumping,
/// plus target modifiers. Terrain is ignored.
pub fn dfa_to_hit(_board: &Board, attacker: &Mech, target: &Mech) -> Option<i32> {
    if !attacker.alive || !target.alive || attacker.prone || attacker.move_mode != MoveMode::Jump {
        return None;
    }
    if attacker.pos.distance(target.pos) != 1 {
        return None;
    }
    let tgt_p = if target.is_immobile() { 4 } else { target.piloting as i32 };
    let pilot = i32::from(attacker.piloting);
    let tn = pilot + (pilot - tgt_p) + 3 + attacker.sensor_physical_mod() + attacker.industrial_attack_mod() + attacker.physical_mod(target) + target_state_mod(target, 1);
    if tn > 12 { None } else { Some(tn) }
}

/// Resolve all declared physical attacks simultaneously.
pub fn resolve_physical_phase(
    board: &mut Board,
    mechs: &mut [Mech],
    decls: &[PhysicalDeclaration],
    rng: &mut Rng,
) {
    physical_inner(board,mechs,decls,rng,false);
}

pub(crate) fn resolve_physical_committed(
    board: &mut Board,
    mechs: &mut [Mech],
    decls: &[PhysicalDeclaration],
    rng: &mut Rng,
) {
    physical_inner(board,mechs,decls,rng,true);
}

/// The source of every hit of the Physical Attack Phase, the attacker's own damage included.
const PHYSICAL: HitClass = HitClass::of(Source::Physical);

fn physical_inner(
    board: &mut Board,
    mechs: &mut [Mech],
    decls: &[PhysicalDeclaration],
    rng: &mut Rng,
    committed: bool,
) {
    refresh_pods(board, mechs);
    let mut snapshot: Vec<Mech> = if committed {crate::phase_history::cd_physical_roster(mechs)} else {mechs.to_vec()};
    for d in decls {
        if let Some(a)=snapshot.get_mut(d.attacker_idx).filter(|a| a.is_tripod() && !a.twisted_in_weapon_phase && !a.arms_reversed) {
            a.torso_twist=a.twist_limit(d.physical_twist);
        }
    }
    let mut checks = vec![PhysicalChecks::default(); mechs.len()];
    let mut displacements = Vec::new();
    let mut ledger = crate::bldfire6::Ledger::default();
    for m in mechs.iter_mut() {
        m.damage_taken_this_phase = 0;
        begin_attack_critical_scope(m);
    }

    // Dice are prepared in declaration order, with both arm rolls even for a one-arm punch, as MegaMek does. A
    // skipped actor consumes none.
    let supported = snapshot.iter().all(|m|m.charge.is_none()) && decls.iter().all(|d| {
        if d.kind==PhysicalKind::None {return true}
        let a=&snapshot[d.attacker_idx];
        let b=&snapshot[d.target_idx];
        if d.x6().toward!=0 {return crate::bldhit6::points(board,a,d).is_some()}
        match d.kind {
            PhysicalKind::Kick|PhysicalKind::MuleKick=>crate::quad6::declared_kick(board,a,b,d.kind).is_some(),
            PhysicalKind::PunchLeft|PhysicalKind::PunchRight|PhysicalKind::PunchBoth=>{
                let legal=|arm|punch_to_hit_with_twist(board,a,b,arm,d.physical_twist).is_some();
                (d.kind==PhysicalKind::PunchRight || legal(0)) && (d.kind==PhysicalKind::PunchLeft || legal(1))
            }
            PhysicalKind::MeleeLeft|PhysicalKind::MeleeRight|PhysicalKind::Club=>
                melee_to_hit_on(board,a,b,d.kind.weapon().unwrap(),d.physical_twist,d.table).is_some(),
            PhysicalKind::Push=>crate::displace::push_to_hit(board,a,b).is_some(),
            _=>false
        }
    });
    let mut prepared=Vec::new();
    if !committed && supported {
        for d in decls.iter().filter(|d|d.kind!=PhysicalKind::None){
            crate::keyed_dice::split(rng, crate::keyed_dice::For::Blow, d.attacker_idx, 0);
            let main=rng.roll_2d6() as i32;
            let right=if matches!(d.kind,PhysicalKind::PunchLeft|PhysicalKind::PunchRight|PhysicalKind::PunchBoth){
                rng.roll_2d6() as i32
            } else {0};
            prepared.push([main,right])
        }
    }
    // Core pp.78, 83: a push is void if its target is already the target of a push or is pushing, or if its attacker
    // is already a push target.
    let mut push_ok = vec![false; decls.len()];
    {
        let mut pushing = vec![false; mechs.len()];
        let mut pushed = vec![false; mechs.len()];
        for (k, d) in decls.iter().enumerate() {
            if d.kind != PhysicalKind::Push || d.target_idx >= mechs.len() {
                continue;
            }
            if pushed[d.target_idx] || pushing[d.target_idx] || pushed[d.attacker_idx] {
                continue;
            }
            push_ok[k] = true;
            pushing[d.attacker_idx] = true;
            pushed[d.target_idx] = true;
        }
    }
    // Units making a charge or DFA make no other physical attack. A unit in the air for a DFA cannot be attacked
    // (p.79). The target of a charge or DFA cannot be pushed (p.78).
    let charges_on = crate::attack_rules::on(crate::attack_rules::CHARGES | crate::attack_rules::DFA);
    let mut charges: Vec<PhysicalDeclaration> = (0..snapshot.len())
        .filter_map(|i| if charges_on { crate::charge_dfa::live_attack(board, &snapshot, i) } else { crate::charge::declared_attack(&snapshot, i) })
        .collect();
    // In the order they were declared in the Movement Phase
    if crate::game_rules::on(crate::game_rules::CHARGE_DFA_ORDER) {
        charges.sort_by_key(|d| (snapshot[d.attacker_idx].charge.map_or(0, |o| o.seq), d.attacker_idx));
    }
    let mut cd_disp: Vec<CdDisplacement> = Vec::new();
    let mut late_pushes: Vec<(usize, usize, usize, Coord, Coord)> = Vec::new();
    let declarations = decls.iter().copied().enumerate()
        .filter(|(_, d)| d.kind != PhysicalKind::Charge && !(charges_on && d.kind == PhysicalKind::DFA))
        .chain(charges.iter().map(|d| (usize::MAX, *d)));
    // Ordinary attacks prepare their dice first, then the displacements. Indices in push_ok refer to the original
    // declarations.
    let mut sequence:Vec<_>=declarations.collect();
    if committed {
      sequence.sort_by_key(|(_,d)|match d.kind{
        PhysicalKind::Charge|PhysicalKind::DFA=>(1,mechs[d.attacker_idx].charge.unwrap().seq),
        PhysicalKind::Push=>(2,0),
        _=>(0,0),
      });
      for (_,d) in &sequence {
        if d.kind==PhysicalKind::None {continue;}
        let a=&snapshot[d.attacker_idx];
        let b=&snapshot[d.target_idx];
        // An active fallen charger keeps its preparation roll in declaration
        // order. Inactive or impossible charges keep the slot without a die.
        let no_die = d.kind == PhysicalKind::Charge && (a.shutdown || a.pilot_unconscious
            || crate::charge_dfa::charge_tn(board, a, a.move_mode, b).is_none());
        crate::keyed_dice::split(rng, crate::keyed_dice::For::Blow, d.attacker_idx, 0);
        let left=if no_die {0} else {rng.roll_2d6() as i32};
        let right=if matches!(d.kind,PhysicalKind::PunchLeft|PhysicalKind::PunchRight|PhysicalKind::PunchBoth){
            rng.roll_2d6() as i32
        } else {0};
        prepared.push([left,right]);
      }
    }
    let mut prepared=prepared.into_iter();
    for (decl_no,decl) in sequence {
        if decl.kind == PhysicalKind::None {
            continue;
        }
        if charges_on && decl_no != usize::MAX {
            if charges.iter().any(|c| c.attacker_idx == decl.attacker_idx || c.attacker_idx == decl.target_idx && c.kind == PhysicalKind::DFA)
                || (decl.kind == PhysicalKind::Push && charges.iter().any(|c| c.target_idx == decl.target_idx)) {
                continue;
            }
        } else if !charges_on && decl.kind != PhysicalKind::Charge && crate::charge::declared_attack(&snapshot, decl.attacker_idx).is_some() {
            continue;
        }
        let att_snap = &snapshot[decl.attacker_idx];
        let tgt_snap = &snapshot[decl.target_idx];
        if !att_snap.alive || !tgt_snap.alive {
            continue;
        }
        // An attack on a structure names its attacker as the target.
        let arc = if decl.x6().toward != 0 { Arc::Front } else { crate::los::combat_arc(board, att_snap, tgt_snap) };

        crate::keyed_dice::split(rng, crate::keyed_dice::For::BlowDamage, decl.attacker_idx, 0);
        let rolls=prepared.next();
        let attack=|i:usize,rng:&mut Rng|rolls.map_or_else(||rng.roll_2d6() as i32,|v|v[i]);
        if crate::bldhit6::raze(board, mechs, att_snap, &decl, &mut ledger)
            || crate::melee6::resolve(board, mechs, att_snap, tgt_snap, &decl, arc, rolls, &mut checks, &mut ledger, rng) {
            if board.has_bld() {
                ledger.finish(board, decl.attacker_idx, rng);
            }
            continue;
        }
        match decl.kind {
            PhysicalKind::None => {}
            PhysicalKind::Kick | PhysicalKind::MuleKick => {
                if let Some(tn) = crate::quad6::declared_kick(board, att_snap, tgt_snap, decl.kind) {
                    if attack(0,rng) >= tn {
                        crate::industrial::physical_hit(&mut mechs[decl.target_idx]);
                        let dmg = crate::quad6::kick_damage(att_snap, tgt_snap) as u32;
                        let (loc,rear,tac) = if tgt_snap.prone {
                            roll_on(board, &mechs[decl.target_idx],arc,rng)
                        } else {
                            let (loc,rear) = if crate::bld6::floor(board, att_snap) > crate::bld6::floor(board, tgt_snap) {
                                crate::quad6::punch_location(&mechs[decl.target_idx],arc,rng)
                            } else {
                                crate::quad6::kick_with_facing(tgt_snap,arc,rng)
                            };
                            (loc,rear,false)
                        };
                        let delta=crate::bld6::floor(board, tgt_snap)-crate::bld6::floor(board, att_snap);
                        let water_cover=contact_modifier(board,att_snap,tgt_snap,Contact::Kick).unwrap();
                        let dmg=contact_damage(board,&mechs[decl.target_idx],loc,dmg,water_cover,!tgt_snap.prone && delta==0);
                        // An earlier hit cannot cancel a committed kick.
                        let packet = if mechs[decl.target_idx].alive { apply_damage_from } else { apply_committed_hit_from };
                        packet(board, &mut mechs[decl.target_idx], loc, rear, dmg, PHYSICAL, tac, false, false, rng);
                        mechs[decl.attacker_idx].total_damage_dealt += dmg;
                        checks[decl.target_idx].add(0);
                    } else {
                        checks[decl.attacker_idx].add(0);
                    }
                }
            }
            PhysicalKind::PunchLeft | PhysicalKind::PunchRight | PhysicalKind::PunchBoth => {
                let arms: &[usize] = match decl.kind {
                    PhysicalKind::PunchLeft => &[0],
                    PhysicalKind::PunchRight => &[1],
                    PhysicalKind::PunchBoth => &[0, 1],
                    _ => &[],
                };
                for &arm in arms {
                    if let Some(tn) = punch_to_hit_with_twist(board, att_snap, tgt_snap, arm, decl.physical_twist) {
                        if attack(arm,rng) >= tn {
                            crate::industrial::physical_hit(&mut mechs[decl.target_idx]);
                            let dmg = att_snap.punch_damage(arm) as u32;
                            let (loc, is_rear) = if !tgt_snap.prone &&
                                crate::bld6::floor(board, tgt_snap) > crate::bld6::floor(board, att_snap) {
                                crate::quad6::kick_with_facing(tgt_snap,arc,rng)
                            } else {
                                crate::quad6::punch_location(&mechs[decl.target_idx],arc,rng)
                            };
                            let delta=crate::bld6::floor(board, tgt_snap)-crate::bld6::floor(board, att_snap);
                            let water_cover=contact_modifier(board,att_snap,tgt_snap,Contact::Punch).unwrap();
                            let dmg=contact_damage(board,&mechs[decl.target_idx],loc,dmg,water_cover,!tgt_snap.prone && delta>0);
                            let target = &mut mechs[decl.target_idx];
                            let before = target.damage_taken_this_phase;
                            apply_committed_hit_from(board, target, loc, is_rear, dmg, PHYSICAL, false, false, false, rng);
                            let applied = target.damage_taken_this_phase.saturating_sub(before);
                            mechs[decl.attacker_idx].total_damage_dealt += u32::from(applied);
                        }
                    }
                }
            }
            PhysicalKind::MeleeLeft | PhysicalKind::MeleeRight | PhysicalKind::Club => {
                let arm = decl.kind.weapon().unwrap();
                if let Some(tn) = melee_to_hit_on(board, att_snap, tgt_snap, arm, decl.physical_twist, decl.table) {
                    if attack(0,rng) >= tn {
                        crate::industrial::physical_hit(&mut mechs[decl.target_idx]);
                        let dmg = att_snap.melee_damage(arm) as u32;
                        let delta=crate::bld6::floor(board, tgt_snap)-crate::bld6::floor(board, att_snap);
                        let (loc, is_rear, tac) = if delta==0 || tgt_snap.prone {
                            match decl.table {
                                PhysTable::Kick => { let (loc,rear)=crate::quad6::kick_with_facing(tgt_snap,arc,rng); (loc,rear,false) }
                                PhysTable::Punch => { let (loc,rear)=crate::quad6::punch_location(&mechs[decl.target_idx],arc,rng); (loc,rear,false) }
                                _ => roll_on(board, &mechs[decl.target_idx],arc,rng),
                            }
                        } else {
                            let (loc,rear)=if delta>0 { crate::quad6::kick_with_facing(tgt_snap,arc,rng) } else { crate::quad6::punch_location(&mechs[decl.target_idx],arc,rng) };
                            (loc,rear,false)
                        };
                        let water_cover=contact_modifier_on(board,att_snap,tgt_snap,Contact::Weapon,decl.table).unwrap();
                        let dmg=contact_damage(board,&mechs[decl.target_idx],loc,dmg,water_cover,!tgt_snap.prone && (delta>0 || delta==0 && decl.table==PhysTable::Kick));
                        apply_damage_from(board, &mut mechs[decl.target_idx], loc, is_rear, dmg, PHYSICAL, tac, false, false, rng);
                        mechs[decl.attacker_idx].total_damage_dealt += dmg;
                        if decl.kind == PhysicalKind::Club { // p.79: no built-in weapon forces a roll
                            checks[decl.target_idx].add(0);
                        }
                        if att_snap.melee_weapon[arm] == MeleeWeapon::TreeClub { // p.79: one hit
                            mechs[decl.attacker_idx].melee_weapon[arm] = MeleeWeapon::None;
                        }
                    }
                    // Core p.194: a missed mace causes no piloting roll
                }
            }
            PhysicalKind::Charge if charges_on => {
                resolve_declared_charge(board, mechs, att_snap, tgt_snap, decl, arc, &mut checks, &mut cd_disp, rng, rolls.map(|v|v[0]));
            }
            PhysicalKind::DFA if charges_on => {
                resolve_declared_dfa(board, mechs, att_snap, tgt_snap, decl, arc, &mut checks, &mut cd_disp, &mut ledger, rng, rolls.map(|v|v[0]));
                if board.has_bld() { ledger.finish(board, decl.attacker_idx, rng); }
            }
            PhysicalKind::Charge => {
                if let Some(tn) = charge_to_hit(board, att_snap, tgt_snap) {
                    if (rng.roll_2d6() as i32) >= tn {
                        crate::industrial::physical_hit(&mut mechs[decl.target_idx]);
                        let mut rem = charge_damage_dealt(att_snap);
                        let dealt = rem;
                        while rem > 0 && mechs[decl.target_idx].alive {
                            let grp = rem.min(5);
                            rem -= grp;
                            let (loc, is_rear, tac) = roll_on(board, &mechs[decl.target_idx], arc, rng);
                            apply_damage_from(board, &mut mechs[decl.target_idx], loc, is_rear, grp, PHYSICAL, tac, false, false, rng);
                        }
                        mechs[decl.attacker_idx].total_damage_dealt += dealt;
                        checks[decl.attacker_idx].add(2);
                        checks[decl.target_idx].add(2);
                        displacements.push((decl.attacker_idx, decl.target_idx));

                        // Self-damage of the charger, 5-point groups on the front
                        let mut self_rem = crate::mek_c::charge_taken(att_snap, tgt_snap);
                        while self_rem > 0 && mechs[decl.attacker_idx].alive {
                            let grp = self_rem.min(5);
                            self_rem -= grp;
                            let (loc, is_rear, tac) = roll_on(board, &mechs[decl.attacker_idx], Arc::Front, rng);
                            apply_damage_from(board, &mut mechs[decl.attacker_idx], loc, is_rear, grp, PHYSICAL, tac, false, false, rng);
                        }
                    }
                    // Core p.78: a missed charge leaves the attacker in place.
                }
            }
            PhysicalKind::DFA => {
                if let Some(tn) = dfa_to_hit(board, att_snap, tgt_snap) {
                    if (rng.roll_2d6() as i32) >= tn {
                        let dmg = (((att_snap.tonnage as u32) + 9) / 10) * 3;
                        let mut rem = dmg;
                        while rem > 0 && mechs[decl.target_idx].alive {
                            let grp = rem.min(5);
                            rem -= grp;
                            let table = physical_table(board, att_snap, tgt_snap, decl.kind);
                            let (loc, is_rear, tac) = crate::quad6::physical_location(board, &mechs[decl.target_idx], table, arc, rng);
                            apply_damage_from(board, &mut mechs[decl.target_idx], loc, is_rear, grp, PHYSICAL, tac, false, false, rng);
                        }
                        mechs[decl.attacker_idx].total_damage_dealt += dmg;
                        // Core p.80: a successful DFA forces the target's roll at +2
                        checks[decl.target_idx].add(2);

                        // Attacker leg damage: tons / 5, rounded up
                        let mut leg_rem = ((att_snap.tonnage as u32) + 4) / 5;
                        while leg_rem > 0 && mechs[decl.attacker_idx].alive {
                            let grp = leg_rem.min(5);
                            leg_rem -= grp;
                            let leg = crate::quad6::kick_location(att_snap, Arc::Front, rng);
                            apply_damage_from(board, &mut mechs[decl.attacker_idx], leg, false, grp, PHYSICAL, false, false, false, rng);
                        }
                    } else {
                        // A missed DFA falls 2 levels
                        apply_fall(board, &mut mechs[decl.attacker_idx], 2, false, rng);
                        crate::terrain6::settle(board, mechs, decl.attacker_idx, false, rng);
                    }
                }
            }
            PhysicalKind::Push => {
                // Core p.83. A push whose attacker or target was already displaced this phase displaces nothing.
                if let Some(tn) = crate::displace::push_to_hit(board, att_snap, tgt_snap) {
                    crate::move_rules::count(crate::move_rules::C_PUSH);
                    let hit = attack(0, rng) >= tn;
                    if hit { crate::industrial::physical_hit(&mut mechs[decl.target_idx]); }
                    let ok = decl_no < push_ok.len() && push_ok[decl_no];
                    if hit && ok { crate::melee6::push(board, mechs, tgt_snap, &decl, arc, rng); }
                    if hit && ok && crate::game_rules::on(crate::game_rules::DISPLACEMENT_ORDER) {
                        crate::move_rules::count(crate::move_rules::C_PUSH_HIT);
                        late_pushes.push((cd_disp.len(), decl.attacker_idx, decl.target_idx, att_snap.pos, tgt_snap.pos));
                    } else if hit && ok && mechs[decl.attacker_idx].pos == att_snap.pos && mechs[decl.target_idx].pos == tgt_snap.pos
                        && mechs[decl.target_idx].alive {
                        crate::move_rules::count(crate::move_rules::C_PUSH_HIT);
                        let refused = crate::displace::resolve_push(board, mechs, decl.attacker_idx, decl.target_idx, rng);
                        checks[decl.target_idx].levels |= u8::from(refused);
                        if crate::attack_rules::on(crate::attack_rules::PUSH_ROLL_AT_END) {
                            checks[decl.target_idx].add(0);
                        }
                    }
                }
            }
        }
    }

    crate::keyed_dice::split(rng, crate::keyed_dice::For::BlowChecks, 0, 0);
    for (a, t) in displacements {
        crate::charge::displace(board, mechs, a, t);
    }
    // Core p.76: displacements follow all attacks of the phase, in attack order. A push whose attacker or target
    // moved meanwhile displaces nothing.
    let mut lp = late_pushes.into_iter().peekable();
    let push_now = |board: &mut Board, mechs: &mut [Mech], checks: &mut [PhysicalChecks], (_, a, t, ap, tp): (usize, usize, usize, Coord, Coord), rng: &mut Rng| {
        if mechs[a].pos == ap && mechs[t].pos == tp && mechs[t].alive {
            checks[t].levels |= u8::from(crate::displace::resolve_push(board, mechs, a, t, rng));
            if crate::attack_rules::on(crate::attack_rules::PUSH_ROLL_AT_END) {
                checks[t].add(0);
            }
        }
    };
    for (k, d) in cd_disp.into_iter().enumerate() {
        while let Some(p) = lp.next_if(|p| p.0 <= k) {
            push_now(board, mechs, &mut checks, p, rng);
        }
        if let Some(t) = displace_cd(board, mechs, d, rng) { checks[t].levels |= 1; }
    }
    for p in lp {
        push_now(board, mechs, &mut checks, p, rng);
    }
    for i in 0..mechs.len() {
        let m = &mut mechs[i];
        if let Some(order) = &mut m.charge {
            if !order.resolved && m.move_mode == MoveMode::Run {
                checks[i].count += usize::from(snapshot[i].gyro_forces_running_psr())
                    + usize::from(snapshot[i].legs_forcing_running_psr());
            }
            order.resolved = true;
        }
        if m.x6().charge_weapon != 0 {
            m.x6_mut().charge_weapon = 0;
        }
        crate::keyed_dice::split(rng, crate::keyed_dice::For::BlowChecks, i, 1);
        resolve_attack_checks(board, m, &snapshot[i], checks[i], rng);
        crate::terrain6::settle(board, mechs, i, false, rng);
    }
    crate::bldfall6::end_attack_phase(board, mechs, |i| checks[i].penalty, rng);
    for m in mechs.iter_mut() {
        resolve_deferred_consciousness(m, rng);
        m.attack_crit_start = 0;
    }
    remove_disarmed_immobile(mechs); // Core p.99
    crate::terrain6::none_waits(board, mechs, false, rng);
    crate::narc6::end_phase(mechs);
}

/// A displacement caused by a charge or DFA, made after all attacks of the phase (Core p.76).
#[derive(Clone, Copy, Debug)]
enum CdDisplacement {
    /// A charge hit: the target moves in the charge's direction, the attacker advances (p.78).
    Charge { a: usize, t: usize, dir: u8, th: Coord, ah: Coord },
    /// A DFA hit: the target moves away from the attack, or into the nearest legal hex (p.80).
    DfaHit { a: usize, t: usize, dir: u8, th: Coord, stand: u8 },
    /// A missed DFA: the target moves to a hex as MegaMek chooses it, the attacker lands and falls 2 levels (p.80).
    DfaMiss { a: usize, t: usize, dir: u8, th: Coord, stand: u8 },
}

/// Damage groups of 5, halved on a submerged location (Core pp.77, 87).
fn cd_groups(board: &Board, mech: &mut Mech, points: u32, arc: Arc, table: Option<PhysTable>, rng: &mut Rng) {
    let mut rem = points;
    while rem > 0 && mech.alive {
        let grp = rem.min(5);
        rem -= grp;
        let (loc, rear, tac) = match table {
            Some(t) => crate::quad6::physical_location(board, mech, t, arc, rng),
            None => roll_on(board, mech, arc, rng),
        };
        let g = contact_damage(board, mech, loc, grp, 0, false);
        // A death from above on a wading quad ignores covered leg hits (Core pp.77, 238, 240).
        let cover = table == Some(PhysTable::Punch) && crate::quad6::water_cover(board, mech);
        apply_damage_from(board, mech, loc, rear, g, PHYSICAL, tac, cover, false, rng);
    }
}

/// A charge (Core p.78). The target takes attacker tons / 5 x (TMM + 1), the attacker target tons / 10 on its front.
/// Both roll at +2 after the displacement.
#[allow(clippy::too_many_arguments)]
fn resolve_declared_charge(board: &Board, mechs: &mut [Mech], a: &Mech, t: &Mech, d: PhysicalDeclaration, arc: Arc,
    checks: &mut [PhysicalChecks], disp: &mut Vec<CdDisplacement>, rng: &mut Rng, prepared: Option<i32>) {
    // Core p.78. The declaration reserved the target, but cannot hit.
    if a.charge.is_some_and(|o| o.forced_miss || crate::charge_dfa::target_left(&o, t)) { return; }
    let Some(tn) = crate::charge_dfa::charge_tn(board, a, a.move_mode, t) else { return };
    if prepared.unwrap_or_else(||rng.roll_2d6() as i32) < tn {
        return; // p.78: both stay where they are
    }
    crate::attack_rules::count(crate::attack_rules::C_CHARGE_HIT);
    crate::industrial::physical_hit(&mut mechs[d.target_idx]);
    let dealt = crate::mek_c::charge_dealt(a, a.hexes_moved);
    // TWGameManager 17183, 17260: self groups precede target groups.
    if !crate::melee6::charge(board, mechs, a, t, &d, arc, dealt, rng) {
        let own = crate::mek_c::charge_taken(a, t);
        if prepared.is_some() { cd_groups(board, &mut mechs[d.attacker_idx], own, Arc::Front, None, rng); }
        cd_groups(board, &mut mechs[d.target_idx], dealt, arc, Some(physical_table(board,a,t,PhysicalKind::Charge)), rng);
        mechs[d.attacker_idx].total_damage_dealt += dealt;
        if prepared.is_none() { cd_groups(board, &mut mechs[d.attacker_idx], own, Arc::Front, None, rng); }
    }
    checks[d.attacker_idx].add(2);
    checks[d.target_idx].add(2);
    disp.push(CdDisplacement::Charge { a: d.attacker_idx, t: d.target_idx, dir: a.pos.direction_to(t.pos), th: t.pos, ah: a.pos });
}

/// A DFA (Core pp.79-80). Hit: the target takes tons / 10 x 3 on the Punch Location Table (prone: rear column), the
/// attacker tons / 5 on the Kick Location Table. Both roll at +2, and the attacker makes its landing rolls.
#[allow(clippy::too_many_arguments)]
fn resolve_declared_dfa(board: &Board, mechs: &mut [Mech], a: &Mech, t: &Mech, d: PhysicalDeclaration, arc: Arc,
    checks: &mut [PhysicalChecks], disp: &mut Vec<CdDisplacement>, ledger: &mut crate::bldfire6::Ledger, rng: &mut Rng, prepared: Option<i32>) {
    let o = a.charge.expect("a declared DFA");
    if crate::charge_dfa::target_left(&o, t) {
        // It comes down in the hex it aimed at, whoever is there now (Core pp.80, 114).
        disp.push(CdDisplacement::DfaMiss { a: d.attacker_idx, t: d.target_idx, dir: o.from.direction_to(o.target_pos), th: o.target_pos,
            stand: crate::bldhit6::jump_stand(board, o.target_pos) });
        return;
    }
    let dir = o.from.direction_to(t.pos);
    // p.77: a fully submerged target cannot be hit
    let tn = if (prepared.is_some() && a.prone) || o.forced_miss || a.pilot_unconscious || a.shutdown || crate::charge_dfa::dfa_target_submerged(board, t) { None } else { crate::charge_dfa::dfa_tn(a, t) };
    let hit = tn.is_some_and(|tn| prepared.unwrap_or_else(||rng.roll_2d6() as i32) >= tn);
    if !hit {
        disp.push(CdDisplacement::DfaMiss { a: d.attacker_idx, t: d.target_idx, dir, th: t.pos, stand: crate::bldhit6::stand_before(board, t) });
        return;
    }
    crate::attack_rules::count(crate::attack_rules::C_DFA_HIT);
    crate::industrial::physical_hit(&mut mechs[d.target_idx]);
    let dealt = crate::melee6::dfa_damage(a);
    let table = if t.prone { PhysTable::FullRear } else { PhysTable::Punch };
    if !crate::melee6::death_from_above(board, mechs, t, &d, arc, table, dealt, ledger, rng) {
        cd_groups(board, &mut mechs[d.target_idx], dealt, arc, Some(table), rng);
    }
    mechs[d.attacker_idx].total_damage_dealt += dealt;
    dfa_attacker_damage(board, &mut mechs[d.attacker_idx], t.pos, crate::charge_dfa::dfa_self_damage(a.tonnage), rng);
    checks[d.attacker_idx].add(2);
    checks[d.target_idx].add(2);
    if crate::game_rules::on(crate::game_rules::CHARGE_DFA_ROLLS) {
        checks[d.attacker_idx].landing = true; // once per leg, in `resolve_attack_checks`
    } else {
        let att = &mechs[d.attacker_idx];
        checks[d.attacker_idx].count += usize::from(att.gyro_hits > 0) + usize::from(att.legs_forcing_landing_psr());
    }
    disp.push(CdDisplacement::DfaHit { a: d.attacker_idx, t: d.target_idx, dir, th: t.pos, stand: crate::bldhit6::stand_before(board, t) });
}

/// The DFA attacker's own damage (Core p.79): tons / 5 on the Kick Location Table, taken in the air before it lands.
pub fn dfa_attacker_damage(board: &Board, mech: &mut Mech, landing: Coord, points: u32, rng: &mut Rng) {
    if !crate::game_rules::on(crate::game_rules::DISPLACEMENT_ORDER) || crate::game_rules::on(crate::game_rules::DFA_DAMAGE_IN_AIR) {
        cd_groups(board, mech, points, Arc::Front, Some(PhysTable::Kick), rng);
        return;
    }
    let (pos, charge) = (mech.pos, mech.charge);
    mech.pos = landing;
    mech.charge = charge.map(|o| crate::charge::ChargeOrder { resolved: true, ..o });
    cd_groups(board, mech, points, Arc::Front, Some(PhysTable::Kick), rng);
    mech.pos = pos;
    mech.charge = charge;
}

/// A displacement cannot enter impassable terrain or go up three or more levels (Core pp.47, 113).
pub(crate) fn cd_prohibited(board: &Board, t: &Mech, dir: u8) -> bool {
    let to = t.pos.neighbor(dir);
    board.in_bounds(to) && (board.get(to).impassable
        || i32::from(crate::bld6::floor_at(board, to, crate::bldhit6::arrival(board, t, to))) - i32::from(crate::bld6::floor(board, t)) >= 3)
}

/// MegaMek's `Compute.isValidDisplacement` for one step, with its recursion through occupants. Where structures stand, by the levels
/// that the unit leaves and comes to (Core p.114).
pub(crate) fn mm_valid_displacement(board: &Board, mechs: &[Mech], unit: usize, from: Coord, dir: u8, depth: u8) -> bool {
    let to = from.neighbor(dir);
    if !board.in_bounds(to) {
        return true;
    }
    let mut place = (to, crate::bld6::GROUND);
    let up = if board.has_bld() && mechs[unit].pos == from {
        place.1 = crate::bldhit6::arrival(board, &mechs[unit], to);
        i32::from(crate::bld6::floor_at(board, to, place.1)) - i32::from(crate::bld6::floor(board, &mechs[unit]))
    } else {
        i32::from(board.get(to).floor_elevation()) - i32::from(board.get(from).floor_elevation())
    };
    if up > 2 || board.get(to).impassable {
        return false;
    }
    match (0..mechs.len()).find(|&j| j != unit && crate::displace::occupies_ground(&mechs[j]) && crate::bld6::same_place(board, crate::bld6::place(&mechs[j]), place)) {
        Some(v) if depth < 8 => mm_valid_displacement(board, mechs, v, to, dir, depth + 1),
        Some(_) => false,
        None => true,
    }
}

/// MegaMek's automatic choice for a missed DFA's target (Core p.80, `Compute.getPreferredDisplacement`): directions
/// in the order 0, 1, 5, 2, 4, 3 from the attack's, first without a friendly unit in the hex, at the target's level
/// or else the highest.
fn mm_occupied(board: &Board, c: Coord) -> i32 {
    let h = board.get(c);
    if crate::attack_rules::on(crate::attack_rules::AIRBORNE_HOLDS_NO_HEX) && h.ice.is_some() && h.water > 0 { i32::from(h.elevation) } else { i32::from(h.floor_elevation()) }
}

/// `held_by`: directions in which a wall has held.
fn preferred_displacement(board: &Board, mechs: &[Mech], unit: usize, dir: u8, held_by: &[u8]) -> Option<u8> {
    let t = &mechs[unit];
    let src = mm_occupied(board, t.pos);
    let own_elevation = -i32::from(crate::bldsight6::water(board, t));
    for pass in 0..2 {
        let mut best: Option<(i32, u8)> = None;
        for off in [0u8, 1, 5, 2, 4, 3] {
            let d = (dir + off) % 6;
            let c = t.pos.neighbor(d);
            if held_by.contains(&d) || !board.in_bounds(c) || !mm_valid_displacement(board, mechs, unit, t.pos, d, 0) {
                continue;
            }
            if pass == 0 && mechs.iter().enumerate().any(|(j, m)| j != unit && m.team == t.team && m.pos == c && crate::displace::occupies_ground(m)) {
                continue;
            }
            let e = mm_occupied(board, c);
            if best.is_none_or(|(h, _)| e > h) {
                best = Some((e, d));
            }
            if e == if pass == 0 { src } else { own_elevation } {
                return Some(d);
            }
        }
        if let Some((_, d)) = best {
            return Some(d);
        }
    }
    None
}

/// The attacker lands in `hex`; a unit there is displaced by a domino effect (p.114).
pub(crate) fn cd_land(board: &mut Board, mechs: &mut [Mech], a: usize, hex: Coord, stand: u8, dir: u8, rng: &mut Rng) {
    if !mechs[a].alive {
        return;
    }
    if let Some(v) = (0..mechs.len()).find(|&j| j != a && crate::displace::occupies_ground(&mechs[j]) && crate::bld6::same_place(board, crate::bld6::place(&mechs[j]), (hex, stand))) {
        crate::displace::domino(board, mechs, a, v, dir, false, rng);
    }
    crate::bldhit6::put(&mut mechs[a], (hex, stand));
    crate::mines6::enter(board, &mut mechs[a], hex, false, rng);
    if crate::attack_rules::on(crate::attack_rules::AIRBORNE_IS_DRY) {
        if let Some(o) = mechs[a].charge.as_mut() {
            o.resolved = true;
        }
    }
    immerse(board, &mut mechs[a]);
}

/// The target's hex when the phase began, and whether the target is still there.
fn held(mechs: &[Mech], t: usize, th: Coord) -> (Coord, bool) {
    if crate::attack_rules::on(crate::attack_rules::DISPLACE_FROM_START_HEX) { (th, mechs[t].pos == th) } else { (mechs[t].pos, true) }
}

/// The target of a charge that a wall or Castle Brian held where it stands: its fall counts one level more (Core p.131).
fn displace_cd(board: &mut Board, mechs: &mut [Mech], d: CdDisplacement, rng: &mut Rng) -> Option<usize> {
    use crate::displace::{displace, Displaced};
    match d {
        CdDisplacement::Charge { a, t, dir, th, ah } => {
            let (old, there) = held(mechs, t, th);
            let place = crate::bldhit6::charged_place(board, &mechs[a], &mechs[t], old);
            if mechs[t].alive && there {
                // The charger's advance hex is left out of a fallen-on 'Mech's draw
                let r = crate::equipment_rules::with_advance(old, || displace(board, mechs, t, dir, None, false, false, rng));
                crate::attack_rules::count(crate::attack_rules::C_CD_DISPLACED);
                if matches!(r, Displaced::Prohibited | Displaced::Held) {
                    return (r == Displaced::Held).then_some(t); // p.78: neither moves
                }
                let gone = mechs[t].pos;
                crate::bldhit6::conclude(board, mechs, gone, crate::bld6::READ.charge_rolls_before_collapse, rng);
                if !board.in_bounds(old.neighbor(dir)) {
                    crate::attack_rules::count(crate::attack_rules::C_CD_OFF_MAP);
                }
            }
            let place = crate::bldhit6::surviving_place(board, old, place);
            // p.78: a charger moved off its own hex earlier in the phase does not advance
            let from_start = !crate::game_rules::on(crate::game_rules::ADVANCE_FROM_START_HEX) || mechs[a].pos == ah;
            if mechs[a].alive && from_start && !mechs.iter().enumerate().any(|(j, m)| j != a && crate::displace::occupies_ground(m) && crate::bld6::same_place(board, crate::bld6::place(m), (old, place))) {
                let dry = crate::bldhit6::upper(place);
                // Read now: rubble that this entry makes asks for no roll (p.136).
                let rolls = if dry { 0 } else { crate::ground::step_rolls_on(board, ah, old) };
                crate::bldhit6::put(&mut mechs[a], (old, place));
                if !dry {
                    crate::ground::shoved(board, &mut mechs[a], false, false, rng);
                }
                immerse(board, &mut mechs[a]);
                crate::bldhit6::attacker_in(board, mechs, a, rng);
                // Core pp.45, 78: a charger that ran rolls when it advances into water; the displaced target does not
                // (p.113)
                let m = &mut mechs[a];
                if crate::game_rules::on(crate::game_rules::CHARGE_DFA_ROLLS) && m.alive && !m.prone && m.move_mode == MoveMode::Run && crate::bldsight6::water(board, m) > 0
                    && !crate::industrial::water_check(board, m, old, rng) {
                    apply_fall(board, m, 0, false, rng);
                }
                // Core pp.46, 122: so do rubble, and sand with a level change
                if m.alive && !m.prone && (0..rolls).any(|_| !crate::industrial::check(board, m, old, 0, rng)) {
                    apply_fall(board, m, 0, false, rng);
                }
            }
        }
        CdDisplacement::DfaHit { a, t, dir, th, stand } => {
            let (old, there) = held(mechs, t, th);
            let place = crate::bldhit6::taken_place(board, &mechs[t], old, stand);
            if mechs[t].alive && there {
                // BLD-C1: a wall that holds is a prohibited hex: the choice is made again among the others.
                let mut held_by = vec![];
                let way = loop {
                    let to = if board.switches.on(crate::equipment_switches::DFA_MISS_HEX) {
                        crate::dfahex6::after_hit(board, mechs, t, dir, &held_by)
                    } else {
                        [0u8, 1, 5, 2, 4, 3].into_iter().map(|o| (dir + o) % 6).find(|d| !held_by.contains(d) && !cd_prohibited(board, &mechs[t], *d))
                    };
                    match to {
                        Some(d) if displace(board, mechs, t, d, None, false, false, rng) == Displaced::Held => held_by.push(d),
                        way => break way,
                    }
                };
                match way {
                    Some(d) => {
                        let gone = mechs[t].pos;
                        crate::bldhit6::conclude(board, mechs, gone, crate::bld6::READ.charge_rolls_before_collapse, rng);
                        crate::attack_rules::count(crate::attack_rules::C_CD_DISPLACED);
                        if !board.in_bounds(old.neighbor(d)) {
                            crate::attack_rules::count(crate::attack_rules::C_CD_OFF_MAP);
                        }
                    }
                    None => mechs[t].alive = false, // p.81: no hex can take it: destroyed
                }
            }
            let place = crate::bldhit6::surviving_place(board, old, place);
            let dry = crate::bldhit6::upper(place);
            // Read now: rubble that this landing makes asks for no roll (p.136).
            let rubble = !dry && crate::ground::landing_rolls(board.get(old), 1);
            cd_land(board, mechs, a, old, place, dir, rng);
            if !dry {
                crate::ground::shoved(board, &mut mechs[a], true, false, rng);
            }
            crate::bldhit6::attacker_in(board, mechs, a, rng);
            if crate::game_rules::on(crate::game_rules::CHARGE_DFA_ROLLS) {
                // Core pp.50, 79: the attacker lands by its own jump, so water needs the p.50 roll at once; the +2
                // roll follows if it still stands
                let m = &mut mechs[a];
                // TWGameManager.doEntityDisplacement resolves water first.
                let depth = crate::bldsight6::water(board, m);
                if m.weather.core_wind && m.alive && !m.prone && depth > 0
                    && !crate::industrial::water_check(board, m, m.pos, rng) {
                    apply_fall(board, m, depth + 1, false, rng);
                }
                // The separate gravity roll also takes the DFA's +2 (Core pp.79, 121; forum 92102).
                if m.alive && !m.prone && crate::ground::falls_in_strange_gravity(board, m, 2, rng) {
                    apply_fall(board, m, u8::from(m.weather.core_wind), false, rng);
                }
                if !m.weather.core_wind && m.alive && !m.prone && depth > 0 && !crate::industrial::water_check(board, m, m.pos, rng) {
                    apply_fall(board, m, depth, false, rng);
                }
                if m.alive && !m.prone && rubble && !crate::industrial::check(board, m, m.pos, 0, rng) {
                    apply_fall(board, m, u8::from(m.weather.core_wind), false, rng);
                }
            }
        }
        CdDisplacement::DfaMiss { a, t, dir, th, stand } => {
            let (old, there) = held(mechs, t, th);
            let place = crate::bldhit6::taken_place(board, &mechs[t], old, stand);
            if mechs[t].alive && there {
                let mut held_by = vec![];
                let way = loop {
                    let automatic = preferred_displacement(board, mechs, t, dir, &held_by);
                    let to = if board.switches.on(crate::equipment_switches::DFA_MISS_HEX) {
                        crate::dfahex6::after_miss(board, mechs, t, dir, automatic, &held_by)
                    } else {
                        automatic
                    };
                    match to {
                        Some(d) if displace(board, mechs, t, d, None, false, false, rng) == Displaced::Held => held_by.push(d),
                        way => break way,
                    }
                };
                match way {
                    Some(_) => {
                        let gone = mechs[t].pos;
                        crate::bldhit6::conclude(board, mechs, gone, crate::bld6::READ.charge_rolls_before_collapse, rng);
                        crate::attack_rules::count(crate::attack_rules::C_CD_DISPLACED);
                    }
                    None => {
                        mechs[a].alive = false; // p.81: the attacker is destroyed
                        return None;
                    }
                }
            }
            let place = crate::bldhit6::surviving_place(board, old, place);
            cd_land(board, mechs, a, old, place, dir, rng);
            crate::attack_rules::count(crate::attack_rules::C_CD_ATTACKER_FELL);
            let height = 2 + u8::from(mechs[a].weather.core_wind);
            apply_fall_arc(board, &mut mechs[a], height, false, rng, Some(Arc::Rear));
            if !crate::terrain6::settle(board, mechs, a, false, rng) {
                crate::bldhit6::attacker_in(board, mechs, a, rng);
            }
        }
    }
    None
}

/// Heat Phase.
pub fn resolve_heat_phase(board: &Board, mechs: &mut [Mech], rng: &mut Rng) {
    heat_phase(crate::terrain6::Land::shown(board), mechs, rng);
}

/// `resolve_heat_phase` on the caller's own board: a structure that a 'Mech breaks as it slides down in the snow falls there too.
pub fn resolve_heat_phase_on(board: &mut Board, mechs: &mut [Mech], rng: &mut Rng) {
    heat_phase(crate::terrain6::Land::own(board), mechs, rng);
}

fn heat_phase(mut land: crate::terrain6::Land, mechs: &mut [Mech], rng: &mut Rng) {
    heat_before_suffocation(&mut land, mechs, rng, true);
    crate::industrial::end_phase(&mut land, mechs, rng);
    let board = land.board();
    crate::gear6::repair(mechs);
    crate::mek_group_d::end_phase(board, mechs, rng);
    // Injury from being submerged is an End Phase effect, separate from heat.
    for mech in mechs.iter_mut().filter(|m| m.alive && m.life_support_hit) {
        let depth = crate::bldsight6::water(board, mech);
        if depth >= 2 || depth == 1 && mech.prone {
            inflict_pilot_hits(mech, 1, false, rng);
            resolve_deferred_consciousness(mech, rng);
        }
    }
}

#[derive(Clone, Debug)]
pub struct GameState {
    pub board: Board,
    pub mechs: Vec<Mech>,
    pub turn: u32,
    pub rng: Rng,
    pub lance_focus: [Option<usize>; 2],
}

impl GameState {
    pub fn new(board: Board, mechs: Vec<Mech>, seed: u64) -> Self {
        Self {
            board,
            mechs,
            turn: 0,
            rng: Rng::new(seed),
            lance_focus: [None; 2],
        }
    }

    pub fn winner(&self) -> Option<u8> {
        let t0 = self.mechs.iter().any(|m| m.alive && m.team == 0);
        let t1 = self.mechs.iter().any(|m| m.alive && m.team == 1);
        match (t0, t1) {
            (true, false) => Some(0),
            (false, true) => Some(1),
            (false, false) => Some(2),
            (true, true) if crate::rows::enabled() && crate::rows::deadlock(&self.board, &self.mechs) => Some(2),
            (true, true) => None,
        }
    }

    pub fn new_duel(board: Board, team0_templates: &[u8], team1_templates: &[u8], seed: u64) -> Self {
        let mut mechs = Vec::with_capacity(team0_templates.len() + team1_templates.len());
        let w = board.width;
        let h = board.height;
        let mut id = 0u8;

        for (i, &tmpl) in team0_templates.iter().enumerate() {
            let mut m = Mech::from_template(id, 0, tmpl);
            let spacing = (w / ((team0_templates.len() as i16) + 1)).max(1);
            let x = (spacing * ((i as i16) + 1)).clamp(1, w - 2);
            m.pos = Coord::new(x, 1);
            m.facing = 3;
            mechs.push(m);
            id += 1;
        }
        for (i, &tmpl) in team1_templates.iter().enumerate() {
            let mut m = Mech::from_template(id, 1, tmpl);
            let spacing = (w / ((team1_templates.len() as i16) + 1)).max(1);
            let x = (spacing * ((i as i16) + 1)).clamp(1, w - 2);
            m.pos = Coord::new(x, h - 2);
            m.facing = 0;
            mechs.push(m);
            id += 1;
        }

        Self::new(board, mechs, seed)
    }
}

fn clear_completed_round(mech:&mut Mech) {
    crate::mek_c::next_round(mech);
    mech.damage_taken_this_phase = 0; // Core p.110: the Heat Phase's damage has already been checked.
    mech.moved_this_turn = false;
    mech.move_mode = MoveMode::Stationary;
    mech.hexes_moved = 0;
    mech.torso_twist = 0;
    mech.twisted_in_weapon_phase = false;
    mech.arm_fired_this_turn = [false; 2];
    mech.leg_fired_this_turn = [false; 2];
    mech.tagged = None;
    crate::quad6::rest_turret(mech);
    crate::tag6::clear(mech);
}
/// Recovery rolls come in the End Phase, before the victory check.
pub(crate) fn recover_end_pilots(mechs:&mut[Mech],switches:crate::equipment_switches::EquipmentSwitches,rng:&mut Rng) {
    for m in mechs.iter_mut() {
        if !m.pilot_ko_this_round || m.is_tripod() || crate::equipment_rules::has_console(m) {
            check_pilot_wakeup(m,switches,rng);
        }
    }
}
pub(crate) fn begin_ordinary_round(mechs:&mut[Mech]) {
    for m in mechs.iter_mut().filter(|m|m.alive) {
        clear_completed_round(m);
        crate::special6::begin_round(m);
        crate::c3net6::begin(m);
        m.pilot_ko_this_round=false;
        if m.x6().woke { m.x6_mut().woke=false; }
    }
}

/// Avoid Number against shutdown at this heat (Core p.104), 99 for none.
pub(crate) fn shutdown_tn(heat: i16) -> Option<u8> {
    match heat {
        30.. => Some(99),
        26.. => Some(10),
        22.. => Some(8),
        18.. => Some(6),
        14.. => Some(4),
        _ => None,
    }
}

pub(crate) fn ammo_tn(heat: i16) -> Option<u8> {
    match heat {
        28.. => Some(8),
        23.. => Some(6),
        19.. => Some(4),
        _ => None,
    }
}

/// The ordinary ammunition explosion roll of the Heat Phase (Core p.107). `before_heat`: the heat at which this roll was
/// already made in this phase, 0 for the first; it is made again only at a higher threshold. `both`: the inferno bins' own
/// roll has been made too.
pub(crate) fn heat_ammo_roll(land: &mut crate::terrain6::Land, mechs: &mut [Mech], i: usize, before_heat: i16, both: bool, rng: &mut Rng) {
    let mech = &mut mechs[i];
    if mech.has_live_ammo() {
        if let Some(tn) = ammo_tn(mech.heat).filter(|tn| Some(*tn) != ammo_tn(before_heat)) {
            // HeatResolver.rollForAmmo only. The separate inferno check gets no laser bonus.
            if rng.roll_2d6() + mech.tech_bonus() + u8::from(mech.x6().laser_sinks()) < mech.weather.avoid(tn) {
                if let Some(b_idx) = heat_explosion_bin(mech) {
                    heat_explosion(land, mechs, i, b_idx, both, rng);
                }
            }
        }
    }
}

/// Bin `b_idx` explodes in the Heat Phase, with the rolls this forces and the avalanche of a fall in snow; the heat of an inferno bin
/// then acts at once.
pub(crate) fn heat_explosion(land: &mut crate::terrain6::Land, mechs: &mut [Mech], i: usize, b_idx: usize, both: bool, rng: &mut Rng) {
    let (board, mech) = (land.board(), &mut mechs[i]);
    let explosion_alone = crate::attack_rules::on(crate::attack_rules::HEAT_EXPLOSION_ROLL);
    let before = *mech;
    let prior = mech.damage_taken_this_phase;
    if explosion_alone {
        mech.damage_taken_this_phase = 0;
    }
    trigger_ammo_explosion(board, mech, b_idx, false, rng);
    if explosion_alone {
        // Core pp.96, 105, 110-113: 20 or more points from a heat-caused explosion force a piloting roll at once,
        // with those its critical hits call for. A shut-down or unconscious unit fails.
        resolve_attack_checks(board, mech, &before, PhysicalChecks::default(), rng);
        mech.damage_taken_this_phase = prior.saturating_add(mech.damage_taken_this_phase);
    } else if mech.has_destroyed_gyro() && !mech.prone {
        apply_fall(board, mech, 0, false, rng);
    }
    land.settle(mechs, i, false, rng);
    crate::munition6::own_heat_acts(land, mechs, i, before.x6().bin_heat, both, rng);
}

pub(crate) fn heat_before_suffocation(land: &mut crate::terrain6::Land, mechs: &mut [Mech], rng: &mut Rng, clear_round_now: bool) {
    refresh_pods(land.board(), mechs);
    let independent_dry_crew = mechs.iter().filter(|m| m.alive).all(|m| {
        !m.pilot_unconscious && !m.pending_con_roll && crate::bldsight6::water(land.board(), m) == 0
    });
    let mut rolled = [0u8; crate::mech::MOST_UNITS];
    for i in 0..mechs.len() {
        let (board, mech) = (land.board(), &mut mechs[i]);
        if !mech.alive {
            mech.charge = None; // else its place in the order of declarations meets that of a later round's
            continue;
        }
        crate::keyed_dice::split(rng, crate::keyed_dice::For::Heat, i, 0);

        let outside = crate::fire_smoke::heat_phase_outside(board, mech);
        let heat = crate::cooling6::before_order(board, mech, outside) - i32::from(mech.x6().external_cooling);
        if mech.x6().external_cooling != 0 { mech.x6_mut().external_cooling = 0; }
        if mech.x6().bin_heat != 0 {
            mech.x6_mut().bin_heat = 0;
        }
        mech.heat = (heat - i32::from(crate::cooling6::spend(mech, rng))).max(0) as i16;

        let shut_tn = shutdown_tn(mech.heat).map(|tn| mech.weather.avoid(tn));
        if mech.x6().stalled() { mech.shutdown = mech.x6().thermal_shutdown(); }

        if crate::mek_c::locked(mech) {
            mech.shutdown = true;
        } else if mech.shutdown {
            match shut_tn {
                None => mech.shutdown = false,
                Some(99) => {}
                Some(tn) => {
                    if !mech.pilot_unconscious && rng.roll_2d6() >= tn {
                        mech.shutdown = false;
                    }
                }
            }
        } else if let Some(tn) = shut_tn {
            if tn >= 99 || mech.pilot_unconscious {
                mech.shutdown = true;
            } else {
                let roll = rng.roll_2d6();
                if mech.x6().mek_c1 & crate::mek_c::OVERRIDE != 0 {
                    crate::mek_c::override_check(board, mech, tn, roll, rng);
                } else if roll + mech.tech_bonus() < tn {
                    mech.shutdown = true;
                }
            }
        }

        crate::munition6::inferno_rolls(land, mechs, i, 0, false, rng);
        heat_ammo_roll(land, mechs, i, 0, true, rng);
        let mech = &mut mechs[i];
        crate::industrial::finish_heat(mech);

        // Heat effects resolve in order. Life support follows power and ammunition.
        if mech.alive && mech.life_support_heat_hits() > 0 { // Core p.203
            let hits = mech.life_support_heat_hits();
            inflict_pilot_hits(mech, hits, false, rng);
        }
        if !independent_dry_crew || mech.life_support_hit {
            rolled[i] = owed_rolls(mech);
            resolve_deferred_consciousness(mech, rng);
        }

        mech.movement_heat = 0;
        mech.weapon_heat_this_turn = 0;
        crate::boosters::next_turn(mech);
        mech.run_only = false;
        if mech.x6().fired { mech.x6_mut().fired = false; }
        if clear_round_now { clear_completed_round(mech); }
        mech.used_minimum_movement = false;
        mech.charge = None;
        mech.ams_shots_this_turn = 0;
    }
    if independent_dry_crew || land.slid {
        for (mech, rolled) in mechs.iter_mut().zip(rolled).filter(|(m, _)| m.pending_con_roll) {
            forget_rolls(mech, rolled);
            resolve_deferred_consciousness(mech, rng);
        }
    }

    if !clear_round_now { clear_dead_crew_markers(mechs); }
}
/// The bin that explodes if heat sets ammunition off (Core p.107): the most damage a shot, then the most in the bin.
pub fn heat_explosion_bin(mech: &Mech) -> Option<usize> {
    let mut best_bin: Option<usize> = None;
    let mut best_rack = 0u32;
    let mut best_total = 0u32;
    // Core p.107: ties go to the first candidate in MegaMek's order.
    let order = if crate::attack_rules::on(crate::attack_rules::HEAT_EXPLOSION_ORDER) { heat_ammo_order(mech) } else { (0..mech.num_ammo as usize).collect() };
    for b in order {
        let bin = mech.ammo[b];
        if bin.destroyed || bin.shots == 0 {
            continue;
        }
        let rack = crate::fire6::explosion_per_shot(&bin);
        if rack == 0 {
            continue; // Gauss ammunition cannot explode
        }
        let total = rack * (bin.shots as u32);
        if rack > best_rack || (rack == best_rack && total > best_total) {
            best_rack = rack;
            best_total = total;
            best_bin = Some(b);
        }
    }
    best_bin
}

/// Ammunition bins in the order MegaMek searches them for a heat-caused explosion: HD, CT, RT, LT, RA, LA, RL, LL,
/// slots ascending.
pub fn heat_ammo_order(mech: &Mech) -> Vec<usize> {
    const JAVA_RANK: [usize; 8] = [0, 1, 3, 2, 5, 4, 7, 6]; // simulator location -> MegaMek location index
    let mut v: Vec<(usize, usize, usize)> = (0..mech.num_ammo as usize)
        .map(|b| {
            let loc = mech.ammo[b].loc as usize;
            let slot = mech.crits[loc].iter().position(|c| *c == CritSlot::Ammo(b as u8)).unwrap_or(12);
            (JAVA_RANK[loc], slot, b)
        })
        .collect();
    v.sort();
    v.into_iter().map(|x| x.2).collect()
}
fn clear_dead_crew_markers(mechs:&mut[Mech]) {
    for m in mechs.iter_mut().filter(|m|!m.alive&&m.pilot_hits>=6) {
        m.pilot_unconscious=false;
    }
}
/// A pilot knocked out by this turn's heat gets no recovery roll.
pub(crate) fn queue_submerged_injury(land:&mut crate::terrain6::Land,mechs:&mut[Mech],rng:&mut Rng) {
    crate::industrial::end_phase(land, mechs, rng);
    let board = land.board();
    crate::narc6::end_phase(mechs);
    crate::gear6::repair(mechs);
    crate::mek_group_d::end_phase(board, mechs, rng);
    // Injury from being submerged is an End Phase effect, separate from heat.
    for mech in mechs.iter_mut().filter(|m| m.alive && m.life_support_hit) {
        let depth = crate::bldsight6::water(board, mech);
        if depth >= 2 || depth == 1 && mech.prone {
            inflict_pilot_hits(mech, 1, false, rng);

        }
    }

    clear_dead_crew_markers(mechs);
}
pub(crate) fn after_wake_checks(mechs:&mut[Mech],rng:&mut Rng) {
    for unit in mechs.iter_mut().filter(|m|m.alive&&m.pending_con_roll) {
        resolve_deferred_consciousness(unit,rng);
    }
}

pub(crate) fn clear_phase_damage(units: &mut [Mech]) {
    for unit in units.iter_mut() { unit.damage_taken_this_phase = 0; }
    crate::melee6::lower_shields(units);
}

// Core pp.49, 99: at the end of each phase a unit that is immobile and has no ranged weapon left is destroyed. A
// weapon out of ammunition still counts.
pub fn remove_disarmed_immobile(mechs: &mut [Mech]) {
    mechs.iter_mut().for_each(Mech::settle_loads); // the phase's declared shots are over
    if !crate::move_rules::on(crate::move_rules::REMOVE_DISARMED) {
        return;
    }
    for m in mechs.iter_mut().filter(|m| m.alive && m.is_immobile()) {
        let armed = (0..m.num_weapons as usize).any(|i| !m.weapons[i].destroyed && m.internal[m.weapons[i].loc as usize] > 0);
        if !armed {
            m.alive = false;
            crate::move_rules::count(crate::move_rules::C_DISARMED);
        }
    }
}

pub fn begin_round(mechs: &mut [Mech]) {
    begin_ordinary_round(mechs);
    remove_disarmed_immobile(mechs);
    for m in mechs.iter_mut() {
        m.mwin = None;
        m.spotting = false; // spotting lasts one turn
        m.arms_reversed = false; // Core p.62: the arms return forward in the End Phase
    }
}

/// Order fire declarations by the phase's selection order (initiative loser first).
pub fn sort_fire_order(mechs: &[Mech], loser: u8, winner: u8, decls: &mut [WeaponDeclaration]) {
    let slots = compute_fire_order(mechs, loser, winner);
    decls.sort_by_key(|d| slots.iter().position(|&i| i == d.attacker_idx).unwrap_or(usize::MAX));
}

/// Order physical declarations by the phase's selection order.
pub fn sort_physical_order(board: &Board, mechs: &[Mech], loser: u8, winner: u8, decls: &mut [PhysicalDeclaration]) {
    let slots = compute_physical_order(board, mechs, loser, winner);
    decls.sort_by_key(|d| slots.iter().position(|&i| i == d.attacker_idx).unwrap_or(usize::MAX));
}

pub fn end_attack_phase(mechs: &mut [Mech]) {
    clear_phase_damage(mechs);
}

/// Heat Phase and End Phase: heat, injury from being submerged, recovery rolls, remaining consciousness rolls.
pub fn resolve_end_phase(board: &Board, mechs: &mut [Mech], rng: &mut Rng) {
    end_phases(crate::terrain6::Land::shown(board), mechs, rng, None);
}

/// `resolve_end_phase` on the game's own board: a structure that a 'Mech breaks as it slides down in the snow falls there too.
pub fn resolve_end_phase_on(board: &mut Board, mechs: &mut [Mech], rng: &mut Rng) {
    end_phases(crate::terrain6::Land::own(board), mechs, rng, None);
}

/// `ask`: the loser of the Initiative and the policy for the choices of both phases (`steps6::end_round`).
pub(crate) fn end_phases(mut land: crate::terrain6::Land, mechs: &mut [Mech], rng: &mut Rng, mut ask: Option<(u8, &mut dyn crate::steps6::Policy)>) {
    clear_phase_damage(mechs);
    if let Some((loser, policy)) = &mut ask {
        crate::steps6::run(crate::steps6::Step::Heat, land.board(), mechs, *loser, &mut **policy);
    }
    crate::pd6::end_phase(mechs, rng);
    heat_before_suffocation(&mut land, mechs, rng, false);
    crate::keyed_dice::split(rng, crate::keyed_dice::For::EndPhase, 0, 0);
    queue_submerged_injury(&mut land, mechs, rng);
    let board = land.board();
    recover_end_pilots(mechs, board.switches, rng);
    after_wake_checks(mechs, rng);
    if let Some((loser, policy)) = &mut ask {
        if (0..2).all(|t| mechs.iter().any(|m| m.alive && m.team == t)) {
            crate::steps6::run(crate::steps6::Step::End, board, mechs, *loser, &mut **policy);
        }
    }
    crate::ground::next_round(board, mechs, rng);
    remove_disarmed_immobile(mechs); // Core p.99
}

// Teams still to select a unit this Movement Phase, in order (Core p.41).
pub fn compute_movement_slots(mechs: &[Mech], loser: u8, winner: u8) -> Vec<u8> {
    compute_movement_order(mechs, loser, winner).into_iter().map(|i| mechs[i].team).collect()
}

/// Units `team` may select for its next movement slot: alive, not yet moved, not immobile.
pub fn eligible_movers(mechs: &[Mech], team: u8) -> Vec<usize> {
    (0..mechs.len())
        .filter(|&i| mechs[i].alive && mechs[i].team == team && !mechs[i].moved_this_turn && !mechs[i].is_immobile())
        .collect()
}

/// A named bin that earlier shots of this volley emptied reloads in equipment order.
fn consume_declared(m:&mut Mech, start:&Mech, w:usize, requested:u8, committed:bool) -> bool {
    if let Some(fired)=crate::fire6::draw(m,start,w,requested,committed) {return fired;}
    let wt=crate::table6::ammo_type(start,w);
    let reload=committed && crate::game_rules::on(crate::game_rules::NAMED_BIN) && requested!=BIN_AUTO
        && crate::equipment_rules::bin_usable(start,wt,requested as usize)
        && m.ammo[requested as usize].shots==0;
    let payment=if reload {
        let Some(i)=m.megamek_ammo_bin(wt) else {return false};
        i as u8
    } else {requested};
    m.consume_ammo_from(wt,payment)
}

/// Mark a critical slot already spent in MegaMek. No rolls, no new damage.
pub fn live_spent_crit(board: &Board, mech: &mut Mech, loc: usize, slot: usize) {
    // The incoming sheet already includes any engine explosion.
    if mech.x6().drive() != 0 && mech.crits[loc][slot] == CritSlot::Engine {
        if !mech.crit_hit[loc][slot] { mech.record_engine_damage(loc, false); }
        mech.crit_hit[loc][slot] = true;
        return;
    }
    // UNIT already includes the leak, extra critical checks, explosion and crew injury (Core pp.208–209).
    if matches!(mech.crits[loc][slot], CritSlot::CoolantPod | CritSlot::Capacitor(_) | CritSlot::HarJel | CritSlot::ExtendedFuelTank(_)
        | CritSlot::PulseModule(_) | CritSlot::EmergencyCoolant)
        || mech.crits[loc][slot] == CritSlot::JumpJet && mech.x6().prototype_jets == 2 {
        if !mech.crit_hit[loc][slot] {
            stop_component(mech, loc, slot);
        }
        return;
    }
    apply_single_crit(board, mech, loc, slot, false, &mut Rng::new(0));
    mech.crit_hit[loc][slot] = true;
}
/// Mark a location MegaMek reports as breached (Core p.127).
pub fn live_flood_hull(mech: &mut Mech, loc: usize) {
    if matches!(loc, LOC_LL | LOC_RL) {
        flood_leg(mech, loc);
    } else {
        flood_hull(mech, loc);
    }
}

/// Core pp.127, 197. The same guidance loss on either side of the leg/hull dispatch.
#[cfg(test)]
#[test]
fn breach_keeps_artemis_lost_without_destroying_the_gun() {
    for loc in [LOC_LL, LOC_LT] {
        let mut m = Mech::from_template(0, 0, 0);
        m.crit_counts[loc] = 2;
        m.crits[loc][..2].copy_from_slice(&[CritSlot::Weapon(0), CritSlot::ArtemisIV(0)]);
        m.weapons[0].loc = loc as u8;
        m.weapons[0].has_artemis_iv = true;
        flood_hull(&mut m, loc);
        assert!(!m.weapons[0].has_artemis_iv && !m.weapons[0].destroyed);
        assert!(!m.weapon_ready(0) && !m.crit_hit[loc][0] && !m.crit_hit[loc][1]);
    }
}

#[cfg(test)]
#[path = "fix27_checks.rs"]
mod fix27;

pub(crate) fn prone_support(attacker:&Mech, w:&crate::mech::MountedWeapon) -> bool {
    // Core p.67. One arm must prop a prone attacker. A tripod with sound legs props on those.
    if attacker.prone && attacker.tripod_props() {
        if attacker.is_leg(w.loc as usize) { return false; }
    } else if attacker.prone && attacker.is_quad() {
        if !crate::quad6::prone_may_fire(attacker, w) { return false; }
    } else if attacker.prone {
        let loc = w.limb();
        if matches!(loc, LOC_LL | LOC_RL)
            || (attacker.internal[LOC_LA] == 0 || attacker.hull_breached(LOC_LA) || loc == LOC_LA)
            && (attacker.internal[LOC_RA] == 0 || attacker.hull_breached(LOC_RA) || loc == LOC_RA)
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
#[path = "patch015_combat_checks.rs"]
mod patch015_combat_checks;
