//! Queen's evaluation, target focus and weapon declarations: two-ply lookahead over moves.

use crate::bot::{
    best_salvo_vs_target_full_ex, best_salvo_vs_target_precomputed, choose_physical_declaration,
    expected_unmoved_posture, has_ready_lrm, plan_aim, preferred_range, LosCache,
};
use crate::combat::{is_rapid_fire, AIM_NONE, NO_AIM};
use crate::combat::{
    apply_move, check_pilot_wakeup, compute_movement_order, find_indirect_spotter_mod,
    kick_to_hit, melee_to_hit, prob_2d6,
    resolve_physical_phase, resolve_weapon_phase, torso_hit_fracs,
    weapon_to_hit_precomputed, GameState, PhysicalDeclaration, WeaponDeclaration,
};
use crate::hex::{Board, Coord};
use crate::loads::{at_range, Reload};
use crate::los::{compute_los, hit_arc, Arc};
use crate::mech::{
    EngineType, Mech, MoveMode, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_LA, LOC_LT, LOC_RA,
    LOC_RT, MAX_WEAPONS,
};
use crate::movement::{enumerate_moves, MoveCandidate, MoveScratch};

/// Reusable buffers of the two-ply lookahead.
pub struct QueenScratch {
    pub self_move: MoveScratch,
    pub enemy_move: MoveScratch,
    pub self_cands: Vec<MoveCandidate>,
    pub enemy_cands: Vec<MoveCandidate>,
    pub los_cache: LosCache,
    pub enemy_los_cache: LosCache,
    pub vacated_mechs: Vec<Mech>,
    pub scored: Vec<(f32, usize)>,
    pub e_scored: Vec<(f32, usize)>,
}

impl Default for QueenScratch {
    fn default() -> Self {
        Self {
            self_move: MoveScratch::default(),
            enemy_move: MoveScratch::default(),
            self_cands: Vec::with_capacity(512),
            enemy_cands: Vec::with_capacity(512),
            los_cache: LosCache::default(),
            enemy_los_cache: LosCache::default(),
            vacated_mechs: Vec::with_capacity(8),
            scored: Vec::with_capacity(512),
            e_scored: Vec::with_capacity(512),
        }
    }
}

/// Vulnerability multiplier when `defender` is hit on `arc`: high for the rear and for open or XL side torsos.
#[inline]
pub fn arc_vulnerability_mult(defender: &Mech, arc: Arc) -> f32 {
    let xl_mult = match defender.engine_type {
        EngineType::ISXL | EngineType::XXL => 1.55,
        EngineType::ClanXL | EngineType::Light => 1.2,
        _ => 1.0,
    };

    match arc {
        Arc::Rear => {
            let rear_armor = (defender.armor[ARMOR_CTR] as f32)
                + 0.5 * ((defender.armor[ARMOR_LTR] + defender.armor[ARMOR_RTR]) as f32);
            if rear_armor <= 6.0 {
                2.8 * xl_mult
            } else if rear_armor <= 14.0 {
                2.25 * xl_mult
            } else {
                1.85 * xl_mult
            }
        }
        Arc::Left => {
            let lt_frac = (defender.armor[LOC_LT] as f32) / (defender.max_armor[LOC_LT].max(1) as f32);
            let rt_frac = (defender.armor[LOC_RT] as f32) / (defender.max_armor[LOC_RT].max(1) as f32);
            if defender.armor[LOC_LT] == 0 {
                2.0 * xl_mult
            } else if lt_frac < 0.35 {
                1.45 * xl_mult
            } else if lt_frac > rt_frac + 0.25 {
                0.82
            } else {
                1.05
            }
        }
        Arc::Right => {
            let rt_frac = (defender.armor[LOC_RT] as f32) / (defender.max_armor[LOC_RT].max(1) as f32);
            let lt_frac = (defender.armor[LOC_LT] as f32) / (defender.max_armor[LOC_LT].max(1) as f32);
            if defender.armor[LOC_RT] == 0 {
                2.0 * xl_mult
            } else if rt_frac < 0.35 {
                1.45 * xl_mult
            } else if rt_frac > lt_frac + 0.25 {
                0.82
            } else {
                1.05
            }
        }
        Arc::Front => {
            if defender.armor[LOC_CT] == 0 {
                1.55
            } else {
                1.0
            }
        }
    }
}

/// Bonus for a likely kill, by hit-table weight: centre torso, or a side torso with an XL or Light engine.
#[inline]
pub fn expected_kill_bonus(enemy: &Mech, tgt_arc: Arc, edmg: f32) -> f32 {
    if edmg <= 0.0 || !enemy.alive {
        return 0.0;
    }
    let (ct_frac, lt_frac, rt_frac) = torso_hit_fracs(tgt_arc);
    let ct_armor = if tgt_arc == Arc::Rear {
        enemy.armor[ARMOR_CTR]
    } else {
        enemy.armor[LOC_CT]
    };
    let rem_ct = (ct_armor as f32) + crate::struct6::structure_points(enemy, LOC_CT);
    let p_ct = (edmg * ct_frac / rem_ct.max(1.0)).clamp(0.0, 1.0);
    let mut lethal = edmg * ct_frac >= rem_ct;
    let mut best_p = p_ct;

    let st_hits = enemy.engine_type.side_torso_engine_hits();
    if st_hits > 0 && (enemy.engine_hits.saturating_add(st_hits) >= 3) {
        if enemy.internal[LOC_LT] > 0 {
            let lt_armor = if tgt_arc == Arc::Rear {
                enemy.armor[ARMOR_LTR]
            } else {
                enemy.armor[LOC_LT]
            };
            let rem_lt = (lt_armor as f32) + crate::struct6::structure_points(enemy, LOC_LT);
            let p_lt = (edmg * lt_frac / rem_lt.max(1.0)).clamp(0.0, 1.0);
            if edmg * lt_frac >= rem_lt {
                lethal = true;
            }
            if p_lt > best_p {
                best_p = p_lt;
            }
        }
        if enemy.internal[LOC_RT] > 0 {
            let rt_armor = if tgt_arc == Arc::Rear {
                enemy.armor[ARMOR_RTR]
            } else {
                enemy.armor[LOC_RT]
            };
            let rem_rt = (rt_armor as f32) + crate::struct6::structure_points(enemy, LOC_RT);
            let p_rt = (edmg * rt_frac / rem_rt.max(1.0)).clamp(0.0, 1.0);
            if edmg * rt_frac >= rem_rt {
                lethal = true;
            }
            if p_rt > best_p {
                best_p = p_rt;
            }
        }
    }

    if lethal {
        7.5
    } else {
        4.0 * best_p * best_p
    }
}

/// Shared focus target of `team`, weighted by current line of sight.
pub fn select_lance_focus_target_los(board: &Board, mechs: &[Mech], team: u8) -> Option<usize> {
    let mut fx = 0.0f32;
    let mut fy = 0.0f32;
    let mut fn_cnt = 0.0f32;
    for m in mechs {
        if m.alive && m.team == team {
            fx += m.pos.x as f32;
            fy += m.pos.y as f32;
            fn_cnt += 1.0;
        }
    }
    if fn_cnt <= 0.0 {
        return None;
    }
    let centroid = Coord::new((fx / fn_cnt).round() as i16, (fy / fn_cnt).round() as i16);

    let mut best_idx: Option<usize> = None;
    let mut best_priority = f32::NEG_INFINITY;

    for (i, e) in mechs.iter().enumerate() {
        if !e.alive || e.team == team {
            continue;
        }
        let mut min_ally_dist = 999i32;
        let mut n_los = 0u8;
        for m in mechs {
            if !m.alive || m.team != team || m.shutdown || m.pilot_unconscious {
                continue;
            }
            let d = m.pos.distance(e.pos);
            if d < min_ally_dist {
                min_ally_dist = d;
            }
            if crate::los::unit_los(board, m, e).has_los {
                n_los += 1;
            }
        }

        let eval_dist = min_ally_dist.clamp(1, 24);
        let mut alpha = 0.0f32;
        let pair = if crate::c3net6::linked(e) {
            mechs.iter().find(|m| m.alive && m.team == team && !m.shutdown && !m.pilot_unconscious
                && m.pos.distance(e.pos) == min_ally_dist).map_or(crate::ecm6::EcmFlags::NONE, |m|
                    crate::ecm6::pair(board, mechs, e, m))
        } else { crate::ecm6::EcmFlags::NONE };
        let loaded = at_range(e, eval_dist, pair);
        let new = crate::bot::new_shooter(e);
        for w in 0..(e.num_weapons as usize) {
            if e.weapon_ready(w) {
                let wt = loaded.weapons[w].wtype;
                let special = if new { crate::fire6::potential(&loaded, w, Some(eval_dist)) } else { None };
                if let Some(v) = special {
                    alpha += if v > 0.0 { v } else { 0.25 * crate::fire6::potential(&loaded, w, None).unwrap_or(0.0) };
                } else if wt.range_modifier(eval_dist).is_some() {
                    alpha += wt.expected_damage_on_hit_with_mod(eval_dist, e.weapons[w].clear_cluster_mod());
                } else {
                    alpha += wt.expected_damage_on_hit() * 0.25;
                }
            }
        }
        let eff_hp = ((e.total_armor() as f32) + crate::struct6::total_structure_points(e) * 1.4 + crate::gear6::regrowth(e)).max(15.0);
        let dist = centroid.distance(e.pos).max(1) as f32;
        let exposed_bonus = if e.armor[LOC_CT] == 0 || e.armor[LOC_LT] == 0 || e.armor[LOC_RT] == 0 {
            1.45
        } else {
            1.0
        };
        let xl_bonus = if matches!(e.engine_type, EngineType::ISXL | EngineType::XXL) {
            1.35
        } else {
            1.0
        };
        let status_bonus = if e.prone || e.shutdown { 1.3 } else { 1.0 };
        let los_bonus = if n_los > 0 {
            1.0 + 0.15 * (n_los as f32).min(4.0)
        } else {
            0.70
        };

        let priority = ((alpha + 8.0) / eff_hp)
            * exposed_bonus
            * xl_bonus
            * status_bonus
            * los_bonus
            * (16.0 / (dist + 6.0));
        if priority > best_priority {
            best_priority = priority;
            best_idx = Some(i);
        }
    }
    best_idx
}

/// As `select_lance_focus_target_los`, without a board.
pub fn select_lance_focus_target(mechs: &[Mech], team: u8) -> Option<usize> {
    let mut fx = 0.0f32;
    let mut fy = 0.0f32;
    let mut fn_cnt = 0.0f32;
    for m in mechs {
        if m.alive && m.team == team {
            fx += m.pos.x as f32;
            fy += m.pos.y as f32;
            fn_cnt += 1.0;
        }
    }
    if fn_cnt <= 0.0 {
        return None;
    }
    let centroid = Coord::new((fx / fn_cnt).round() as i16, (fy / fn_cnt).round() as i16);

    let mut best_idx: Option<usize> = None;
    let mut best_priority = f32::NEG_INFINITY;

    for (i, e) in mechs.iter().enumerate() {
        if !e.alive || e.team == team {
            continue;
        }
        let mut alpha = 0.0f32;
        let new = crate::bot::new_shooter(e);
        for w in 0..(e.num_weapons as usize) {
            if e.weapon_ready(w) {
                let special = if new { crate::fire6::potential(e, w, None) } else { None };
                alpha += special.unwrap_or_else(|| e.weapons[w].wtype.expected_damage_on_hit());
            }
        }
        let eff_hp = ((e.total_armor() as f32) + crate::struct6::total_structure_points(e) * 1.4 + crate::gear6::regrowth(e)).max(15.0);
        let dist = centroid.distance(e.pos).max(1) as f32;
        let exposed_bonus = if e.armor[LOC_CT] == 0 || e.armor[LOC_LT] == 0 || e.armor[LOC_RT] == 0 {
            1.45
        } else {
            1.0
        };
        let xl_bonus = if matches!(e.engine_type, EngineType::ISXL | EngineType::XXL) {
            1.35
        } else {
            1.0
        };
        let status_bonus = if e.prone || e.shutdown { 1.3 } else { 1.0 };

        let priority = ((alpha + 8.0) / eff_hp) * exposed_bonus * xl_bonus * status_bonus * (16.0 / (dist + 6.0));
        if priority > best_priority {
            best_priority = priority;
            best_idx = Some(i);
        }
    }
    best_idx
}

/// Update `GameState::lance_focus` once at the start of a turn.
#[inline]
pub fn update_lance_focus_targets(state: &mut GameState) {
    state.lance_focus = [
        select_lance_focus_target_los(&state.board, &state.mechs, 0),
        select_lance_focus_target_los(&state.board, &state.mechs, 1),
    ];
}

#[inline]
pub fn get_team_focus_target(state: &GameState, team: u8) -> Option<usize> {
    focus_or_next(&state.board, &state.mechs, team, state.lance_focus[(team as usize).min(1)])
}

/// The round's focus target while it lives, else a new one by the rule of the round's start.
pub fn focus_or_next(board: &Board, mechs: &[Mech], team: u8, held: Option<usize>) -> Option<usize> {
    held.filter(|&i| mechs.get(i).is_some_and(|m| m.alive && m.team != team))
        .or_else(|| select_lance_focus_target_los(board, mechs, team))
}

#[cfg(test)]
#[path = "focus_checks.rs"]
mod focus_checks;

/// Score the board after a move, with `hyp` in place of `mechs[mech_idx]` and optionally `override_enemy` in place of
/// one enemy.
pub fn eval_board_state_for_mech(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    hyp: &Mech,
    cand: &MoveCandidate,
    focus_target: Option<usize>,
    override_enemy: Option<(usize, &Mech)>,
    los_cache: &mut LosCache,
    out_spotters: &[Option<i32>; crate::mech::MOST_UNITS],
) -> f32 {
    let pref_r = preferred_range(hyp);
    let dest_hex = crate::bldbridge6::underfoot(board, hyp);

    let mut best_out_score = 0.0f32;
    let mut best_out_phys = 0.0f32;
    let mut total_in_dmg_raw = 0.0f32;
    let mut total_in_dmg_weighted = 0.0f32;
    let mut min_dist = 999i32;
    let mut focus_dist = 999i32;
    let mut rear_exposed = false;
    let mut any_los = false;
    let mut rear_shot_bonus = 0.0f32;

    let mut alive_enemies = 0u8;
    for (e_idx, base_enemy) in mechs.iter().enumerate() {
        if e_idx != mech_idx && base_enemy.alive && base_enemy.team != hyp.team {
            alive_enemies += 1;
        }
    }

    let fields = crate::ecm6::movement(board, mechs);
    for (e_idx, base_enemy) in mechs.iter().enumerate() {
        if e_idx == mech_idx || !base_enemy.alive || base_enemy.team == hyp.team {
            continue;
        }
        let is_overridden = matches!(override_enemy, Some((oid, _)) if oid == e_idx);
        let unmoved_copy;
        let enemy: &Mech = match override_enemy {
            Some((oid, o_mech)) if oid == e_idx => o_mech,
            _ => {
                unmoved_copy = expected_unmoved_posture(base_enemy);
                &unmoved_copy
            }
        };

        let dist = hyp.pos.distance(enemy.pos);
        if dist < min_dist {
            min_dist = dist;
        }
        let is_focus = focus_target == Some(e_idx);
        if is_focus {
            focus_dist = dist;
        }

        let (los_out, los_in) = if is_overridden {
            (
                crate::los::unit_los(board, hyp, enemy),
                crate::los::unit_los(board, enemy, hyp),
            )
        } else {
            (
                los_cache.unit_out(board, hyp, e_idx, enemy),
                los_cache.unit_in(board, hyp, e_idx, enemy),
            )
        };

        let cap = if enemy.health_frac() < 0.35 && !hyp.has_live_ammo() {
            17
        } else if enemy.health_frac() < 0.35 {
            15
        } else {
            13
        };
        let spot_out = if !los_out.has_los && has_ready_lrm(hyp) {
            if is_overridden {
                let mut bm: Option<i32> = None;
                for (i, m) in mechs.iter().enumerate() {
                    if i == mech_idx || !m.alive || m.team != hyp.team || m.shutdown || m.pilot_unconscious {
                        continue;
                    }
                    if crate::los::unit_los(board, m, enemy).has_los {
                        let sm = m.spotter_move_mod();
                        bm = Some(bm.map_or(sm, |b| b.min(sm)));
                    }
                }
                bm
            } else if e_idx < crate::mech::MOST_UNITS {
                out_spotters[e_idx]
            } else {
                None
            }
        } else {
            None
        };
        let e_under_ecm = fields(hyp, enemy);
        let (edmg, _mask, _heat, _twist) = best_salvo_vs_target_precomputed(
            board,
            hyp,
            enemy,
            cap,
            los_out,
            spot_out,
            e_under_ecm,
        );
        if edmg > 0.0 {
            any_los = true;
            let focus_mult = (if is_focus && alive_enemies > 1 { 1.25 } else { 1.0 })
                + (1.0 - enemy.health_frac()) * 0.40;
            let tgt_arc = hit_arc(enemy.pos, enemy.facing, hyp.pos);
            let arc_off_mult = arc_vulnerability_mult(enemy, tgt_arc);
            let kill_bonus = expected_kill_bonus(enemy, tgt_arc, edmg);
            let o_score = edmg * focus_mult * (0.78 + 0.22 * arc_off_mult) + kill_bonus;
            if o_score > best_out_score {
                best_out_score = o_score;
            }
            if tgt_arc == Arc::Rear {
                rear_shot_bonus = rear_shot_bonus.max(5.5);
            }
        }

        if dist == 1 && !hyp.prone && !crate::melee6::outgoing(board, hyp, enemy, &mut best_out_phys) {
            if let Some(ktn) = kick_to_hit(board, hyp, enemy) {
                let kv = prob_2d6(ktn) * (crate::armour6::physical(enemy, crate::quad6::kick_damage(hyp, enemy) as f32) + if !enemy.prone { 3.0 } else { 0.0 });
                if kv > best_out_phys {
                    best_out_phys = kv;
                }
            }
            for arm in 0..3 {
                if let Some(mtn) = melee_to_hit(board, hyp, enemy, arm, 0) {
                    let falls = arm == crate::mech::HELD && !enemy.prone;
                    let mv = prob_2d6(mtn) * (crate::armour6::physical(enemy, hyp.melee_damage(arm) as f32) + if falls { 3.0 } else { 0.0 });
                    if mv > best_out_phys {
                        best_out_phys = mv;
                    }
                }
            }
        }

        let spot_in = if !los_in.has_los && has_ready_lrm(enemy) {
            los_cache.spotter_mod_at(board, mechs, enemy.team, e_idx, crate::bld6::place(hyp), hyp.prone)
        } else {
            None
        };
        let att_under_ecm = fields(enemy, hyp);
        let (idmg, _, _, _) = best_salvo_vs_target_precomputed(
            board,
            enemy,
            hyp,
            13,
            los_in,
            spot_in,
            att_under_ecm,
        );
        let our_arc = hit_arc(hyp.pos, hyp.facing, enemy.pos);
        if our_arc == Arc::Rear && dist <= 12 && los_in.has_los {
            rear_exposed = true;
        }
        let vuln = arc_vulnerability_mult(hyp, our_arc);
        total_in_dmg_raw += idmg;
        total_in_dmg_weighted += idmg * vuln;

        if dist == 1 && !enemy.prone {
            let kick = kick_to_hit(board, enemy, hyp)
                .map(|ktn| prob_2d6(ktn) * (crate::armour6::physical(hyp, crate::quad6::kick_damage(enemy, hyp) as f32) + 2.0));
            if let Some(kd) = crate::melee6::threat(board, enemy, hyp, kick) {
                total_in_dmg_raw += kd;
                total_in_dmg_weighted += kd * 1.1;
            }
        }
    }

    // Fall risk from 20 or more damage
    let psr_20_penalty = if !hyp.prone && total_in_dmg_raw >= 15.0 {
        let p_20 = ((total_in_dmg_raw - 14.0) / 10.0).clamp(0.0, 1.0);
        let p_fail = 1.0 - prob_2d6((hyp.piloting as i32) + crate::combat::psr_forecast_at(board, mechs, hyp) + 1);
        p_20 * p_fail * (crate::armour6::fall(hyp, hyp.fall_damage() as f32) + crate::terrain6::slide_loss(board, hyp) + 6.0)
    } else {
        0.0
    };

    let mut min_ally_dist = 999i32;
    for (a_idx, ally) in mechs.iter().enumerate() {
        if a_idx != mech_idx && ally.alive && ally.team == hyp.team {
            let d = hyp.pos.distance(ally.pos);
            if d < min_ally_dist {
                min_ally_dist = d;
            }
        }
    }
    let cohesion_bonus = if min_ally_dist < 999 {
        if (2..=6).contains(&min_ally_dist) {
            1.2
        } else if min_ally_dist > 10 {
            -1.2
        } else {
            0.0
        }
    } else {
        0.0
    };

    let mut score = (best_out_score + best_out_phys) * 1.30
        - total_in_dmg_weighted * 1.08
        - psr_20_penalty
        + rear_shot_bonus
        + cohesion_bonus;

    let ref_dist = if focus_dist < 999 && focus_dist <= min_dist + 4 {
        focus_dist
    } else {
        min_dist
    };
    if ref_dist < 999 {
        let range_err = ((ref_dist as f32) - pref_r).abs();
        score -= range_err * if any_los { 0.30 } else { 1.35 };
    }

    if dest_hex.shelter(hyp.prone) == 1 {
        score += 1.3;
    } else if dest_hex.shelter(hyp.prone) >= 2 {
        score += 2.3;
    }
    score += (dest_hex.elevation as f32) * 0.55;
    score += (cand.tmm() as f32) * 0.65;

    if hyp.heat >= 6 && dest_hex.water >= 1 && hyp.leg_heat_sinks > 0 {
        score += 1.8;
    }

    if rear_exposed {
        score -= 5.0;
    }
    if cand.end_prone {
        score -= 4.5;
    }
    if let Some(risk) = crate::fall_risk::charge(board, mechs, mech_idx, cand, 1.05, 2.5) {
        score -= risk;
    } else {
        if cand.mode == MoveMode::Run && cand.entered_water {
            score -= 2.5;
        }
        score -= 2.5 * f32::from(crate::ground::count(board, &mechs[mech_idx], cand) + crate::ground::price(board, &mechs[mech_idx], cand)); // Core p.122
        if cand.mode == MoveMode::Run && (hyp.gyro_forces_running_psr() || hyp.legs_forcing_running_psr() > 0) {
            score -= 3.5;
        }
        if cand.mode == MoveMode::Jump && (hyp.gyro_hits > 0 || hyp.legs_forcing_landing_psr() > 0) {
            score -= 3.5;
        }
    }
    if crate::c3net6::linked(hyp) {
        score += crate::c3net6::eye_value(board, mechs, mech_idx, hyp);
    }
    score -= 1.08 * crate::bldmove6::price(board, mechs, &mechs[mech_idx], hyp, cand);
    score -= (cand.heat as f32) * 0.14;
    if cand.x6().unjam {
        score += crate::ac6::unjam_value(hyp, cand);
    }
    if hyp.has_ecm && !hyp.x6_empty() {
        score += crate::ecm6::cover_value(board, mechs, mech_idx, hyp);
    }

    score
}

/// Best move for `mechs[mech_idx]` by two-ply lookahead.
pub fn choose_queen_move(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    scratch: &mut QueenScratch,
) -> MoveCandidate {
    let focus_target = select_lance_focus_target_los(board, mechs, mechs[mech_idx].team);
    choose_queen_move_with_focus(board, mechs, mech_idx, focus_target, scratch)
}

/// As above, with a focus target computed once for the turn.
pub fn choose_queen_move_with_focus(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    focus_target: Option<usize>,
    scratch: &mut QueenScratch,
) -> MoveCandidate {
    enumerate_moves(board, mechs, mech_idx, &mut scratch.self_move, &mut scratch.self_cands);
    crate::bldmove6::settle_failures(board, mechs, mech_idx, &mut scratch.self_cands);
    if scratch.self_cands.is_empty() {
        let m = &mechs[mech_idx];
        return MoveCandidate {
            dest: m.pos,
            facing: m.facing,
            mode: MoveMode::Stationary,
            hexes_moved: 0,
            mp_spent: 0,
            heat: 0,
            attempt_stand: false,
            end_prone: m.prone,
            entered_water: false,
            run_path: Default::default(),
            boost: 0, x6: crate::x6::MoveX6 { stand: m.x6().stand, ..Default::default() },
        };
    }
    if scratch.self_cands.len() == 1 {
        return scratch.self_cands[0];
    }

    let me = &mechs[mech_idx];
    scratch.los_cache.reset(board, mechs.len());
    let mut out_spotters = [None; crate::mech::MOST_UNITS];
    for (e_idx, enemy) in mechs.iter().enumerate().take(crate::mech::MOST_UNITS) {
        if e_idx != mech_idx && enemy.alive && enemy.team != me.team {
            out_spotters[e_idx] = find_indirect_spotter_mod(board, mechs, mech_idx, e_idx);
        }
    }

    // One-ply score of all legal moves
    let mut hyp = *me;
    scratch.scored.clear();
    for (i, c) in scratch.self_cands.iter().enumerate() {
        crate::bldhit6::put(&mut hyp, (c.dest, c.x6().stand));
        hyp.facing = c.facing;
        hyp.move_mode = c.mode;
        hyp.hexes_moved = c.hexes_moved;
        hyp.movement_heat = c.heat;
        hyp.prone = c.end_prone;
        let s = eval_board_state_for_mech(
            board,
            mechs,
            mech_idx,
            &hyp,
            c,
            focus_target,
            None,
            &mut scratch.los_cache,
            &out_spotters,
        );
        scratch.scored.push((s, i));
    }

    // The top 12, at most 2 facings per hex
    scratch
        .scored
        .sort_unstable_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    const TOP_K: usize = 12;
    let mut shortlist = [(0usize, 0.0f32); TOP_K];
    let mut k_cnt = 0usize;
    let mut hex_counts: [(Coord, u8); TOP_K] = [(Coord::new(-1, -1), 0); TOP_K];
    let mut n_hexes_used = 0usize;

    for &(s1, idx) in &scratch.scored {
        if k_cnt >= TOP_K {
            break;
        }
        let dest = scratch.self_cands[idx].dest;
        let mut h_pos = None;
        for j in 0..n_hexes_used {
            if hex_counts[j].0 == dest {
                h_pos = Some(j);
                break;
            }
        }
        if let Some(j) = h_pos {
            if hex_counts[j].1 >= 2 {
                continue;
            }
            hex_counts[j].1 += 1;
        } else if n_hexes_used < TOP_K {
            hex_counts[n_hexes_used] = (dest, 1);
            n_hexes_used += 1;
        }
        shortlist[k_cnt] = (idx, s1);
        k_cnt += 1;
    }

    // The most dangerous unmoved enemy within 16 hexes
    let mut threat_enemy: Option<usize> = None;
    let mut best_threat = f32::NEG_INFINITY;
    for (e_idx, e) in mechs.iter().enumerate() {
        if !e.alive || e.team == me.team || e.moved_this_turn || e.is_immobile() {
            continue;
        }
        let d = me.pos.distance(e.pos);
        if d > 16 {
            continue;
        }
        let mob = (e.effective_run_mp().max(e.effective_jump_mp()) as f32) * 1.5;
        let thr = (e.tonnage as f32) * 0.5 + mob - (d as f32) * 2.5;
        if thr > best_threat {
            best_threat = thr;
            threat_enemy = Some(e_idx);
        }
    }

    // If all nearby enemies have moved, the one-ply score is final
    let Some(e_idx) = threat_enemy else {
        return scratch.self_cands[shortlist[0].0];
    };

    // That enemy's legal replies, with our old hex vacated
    scratch.vacated_mechs.clear();
    scratch.vacated_mechs.extend_from_slice(mechs);
    scratch.vacated_mechs[mech_idx].alive = false;
    enumerate_moves(
        board,
        &scratch.vacated_mechs,
        e_idx,
        &mut scratch.enemy_move,
        &mut scratch.enemy_cands,
    );
    if scratch.enemy_cands.is_empty() {
        return scratch.self_cands[shortlist[0].0];
    }

    let enemy_orig = &mechs[e_idx];
    let enemy_focus = select_lance_focus_target_los(board, mechs, enemy_orig.team);
    scratch.enemy_los_cache.reset(board, mechs.len());
    let mut e_spotters = [None; crate::mech::MOST_UNITS];
    for (a_idx, ally) in mechs.iter().enumerate().take(crate::mech::MOST_UNITS) {
        if a_idx != e_idx && ally.alive && ally.team == me.team {
            e_spotters[a_idx] = find_indirect_spotter_mod(board, mechs, e_idx, a_idx);
        }
    }

    let mut e_hyp = *enemy_orig;
    scratch.e_scored.clear();
    for (j, ec) in scratch.enemy_cands.iter().enumerate() {
        crate::bldhit6::put(&mut e_hyp, (ec.dest, ec.x6().stand));
        e_hyp.facing = ec.facing;
        e_hyp.move_mode = ec.mode;
        e_hyp.hexes_moved = ec.hexes_moved;
        e_hyp.movement_heat = ec.heat;
        e_hyp.prone = ec.end_prone;

        let d_to_me = ec.dest.distance(me.pos);
        let d_hex = crate::bldbridge6::underfoot(board, &e_hyp);
        let flank_hint = if hit_arc(me.pos, me.facing, ec.dest) == Arc::Rear { 5.0 } else { 0.0 };

        let los_e_to_me = scratch.enemy_los_cache.unit_out(board, &e_hyp, mech_idx, me);
        let los_me_to_e = scratch.enemy_los_cache.unit_in(board, &e_hyp, mech_idx, me);
        let spot_e = if !los_e_to_me.has_los && mech_idx < crate::mech::MOST_UNITS { e_spotters[mech_idx] } else { None };
        let ecm_e = crate::ecm6::pair(board, mechs, &e_hyp, me);
        let (ed, _, _, _) = best_salvo_vs_target_precomputed(
            board, &e_hyp, me, 13, los_e_to_me, spot_e, ecm_e,
        );
        let (in_me, _, _, _) = best_salvo_vs_target_precomputed(
            board, me, &e_hyp, 13, los_me_to_e, None,
            crate::ecm6::pair(board, mechs, me, &e_hyp),
        );
        let e_arc_to_me = hit_arc(e_hyp.pos, e_hyp.facing, me.pos);
        let mut es = ed * 1.30
            - in_me * arc_vulnerability_mult(&e_hyp, e_arc_to_me) * 0.90
            + flank_hint
            + (d_hex.shelter(ec.end_prone) as f32) * 1.2
            + (ec.tmm() as f32) * 0.6
            - (d_to_me as f32) * 0.30
            - (ec.heat as f32) * 0.15;
        if ec.end_prone {
            es -= 4.5;
        }
        es -= crate::bldmove6::quick(board, mechs, enemy_orig, ec);
        scratch.e_scored.push((es, j));
    }
    scratch
        .e_scored
        .sort_unstable_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    const ENEMY_K: usize = 10;
    let mut e_shortlist = [0usize; ENEMY_K];
    let mut e_take = 0usize;
    let mut e_hex_counts: [(Coord, u8); ENEMY_K] = [(Coord::new(-1, -1), 0); ENEMY_K];
    let mut e_n_hexes = 0usize;
    for &(_s, idx) in &scratch.e_scored {
        if e_take >= ENEMY_K {
            break;
        }
        let dest = scratch.enemy_cands[idx].dest;
        let mut h_pos = None;
        for j in 0..e_n_hexes {
            if e_hex_counts[j].0 == dest {
                h_pos = Some(j);
                break;
            }
        }
        if let Some(j) = h_pos {
            if e_hex_counts[j].1 >= 2 {
                continue;
            }
            e_hex_counts[j].1 += 1;
        } else if e_n_hexes < ENEMY_K {
            e_hex_counts[e_n_hexes] = (dest, 1);
            e_n_hexes += 1;
        }
        e_shortlist[e_take] = idx;
        e_take += 1;
    }

    let mut e_other_base = [0.0f32; ENEMY_K];
    for ei in 0..e_take {
        let ec = scratch.enemy_cands[e_shortlist[ei]];
        crate::bldhit6::put(&mut e_hyp, (ec.dest, ec.x6().stand));
        e_hyp.facing = ec.facing;
        e_hyp.move_mode = ec.mode;
        e_hyp.hexes_moved = ec.hexes_moved;
        e_hyp.movement_heat = ec.heat;
        e_hyp.prone = ec.end_prone;

        let e_hex = crate::bldbridge6::underfoot(board, &e_hyp);
        let mut base = (e_hex.shelter(ec.end_prone) as f32) * 1.2
            + (e_hex.elevation as f32) * 0.45
            + (ec.tmm() as f32) * 0.55
            - (ec.heat as f32) * 0.15
            - if ec.end_prone { 4.5 } else { 0.0 };

        let mut other_in = 0.0f32;
        let mut other_out = 0.0f32;
        for (a_idx, ally) in mechs.iter().enumerate() {
            if a_idx == mech_idx || !ally.alive || ally.team != me.team {
                continue;
            }
            let los_a_to_e = scratch.enemy_los_cache.unit_in(board, &e_hyp, a_idx, ally);
            let los_e_to_a = scratch.enemy_los_cache.unit_out(board, &e_hyp, a_idx, ally);
            let (a_to_e, _, _, _) = best_salvo_vs_target_precomputed(
                board, ally, &e_hyp, 13, los_a_to_e, None,
                crate::ecm6::pair(board, mechs, ally, &e_hyp),
            );
            let e_arc = hit_arc(e_hyp.pos, e_hyp.facing, ally.pos);
            other_in += a_to_e * arc_vulnerability_mult(&e_hyp, e_arc);
            let spot_ea = if !los_e_to_a.has_los && a_idx < crate::mech::MOST_UNITS { e_spotters[a_idx] } else { None };
            let (e_to_a, _, _, _) = best_salvo_vs_target_precomputed(
                board, &e_hyp, ally, 13, los_e_to_a, spot_ea,
                crate::ecm6::pair(board, mechs, &e_hyp, ally),
            );
            if e_to_a > other_out {
                other_out = e_to_a;
            }
        }
        base += other_out * 0.5 - other_in * 1.05;
        e_other_base[ei] = base;
    }

    let mut best_cand_idx = shortlist[0].0;
    let mut best_2ply_val = f32::NEG_INFINITY;

    for si in 0..k_cnt {
        let c_idx = shortlist[si].0;
        let c = scratch.self_cands[c_idx];
        crate::bldhit6::put(&mut hyp, (c.dest, c.x6().stand));
        hyp.facing = c.facing;
        hyp.move_mode = c.mode;
        hyp.hexes_moved = c.hexes_moved;
        hyp.movement_heat = c.heat;
        hyp.prone = c.end_prone;

        let mut best_enemy_resp_score = f32::NEG_INFINITY;
        let mut chosen_e_cand = scratch.enemy_cands[e_shortlist[0]];

        for ei in 0..e_take {
            let ec = scratch.enemy_cands[e_shortlist[ei]];
            if ec.dest == c.dest {
                continue; // the enemy cannot land in our new hex
            }
            crate::bldhit6::put(&mut e_hyp, (ec.dest, ec.x6().stand));
            e_hyp.facing = ec.facing;
            e_hyp.move_mode = ec.mode;
            e_hyp.hexes_moved = ec.hexes_moved;
            e_hyp.movement_heat = ec.heat;
            e_hyp.prone = ec.end_prone;

            let los_e_us = crate::los::unit_los(board, &e_hyp, &hyp);
            let los_us_e = crate::los::unit_los(board, &hyp, &e_hyp);
            let ecm_flag = crate::ecm6::pair(board, mechs, &e_hyp, &hyp);
            let ecm_us = crate::ecm6::pair(board, mechs, &hyp, &e_hyp);

            let (e_to_us, _, _, _) = best_salvo_vs_target_precomputed(
                board, &e_hyp, &hyp, 13, los_e_us, None, ecm_flag,
            );
            let (us_to_e, _, _, _) = best_salvo_vs_target_precomputed(
                board, &hyp, &e_hyp, 13, los_us_e, None, ecm_us,
            );
            let our_arc = hit_arc(hyp.pos, hyp.facing, e_hyp.pos);
            let e_arc = hit_arc(e_hyp.pos, e_hyp.facing, hyp.pos);
            let mut e_val = e_other_base[ei]
                + e_to_us * arc_vulnerability_mult(&hyp, our_arc) * 1.20
                - us_to_e * arc_vulnerability_mult(&e_hyp, e_arc) * 1.05;
            if enemy_focus == Some(mech_idx) {
                e_val += e_to_us * 0.25;
            }
            if e_hyp.pos.distance(hyp.pos) == 1 && !e_hyp.prone {
                let kick = kick_to_hit(board, &e_hyp, &hyp)
                    .map(|ktn| prob_2d6(ktn) * (crate::armour6::physical(&hyp, crate::quad6::kick_damage(&e_hyp, &hyp) as f32) + 2.0));
                if let Some(kd) = crate::melee6::threat(board, &e_hyp, &hyp, kick) {
                    e_val += kd;
                }
            }
            if e_val > best_enemy_resp_score {
                best_enemy_resp_score = e_val;
                chosen_e_cand = ec;
            }
        }

        crate::bldhit6::put(&mut e_hyp, (chosen_e_cand.dest, chosen_e_cand.x6().stand));
        e_hyp.facing = chosen_e_cand.facing;
        e_hyp.move_mode = chosen_e_cand.mode;
        e_hyp.hexes_moved = chosen_e_cand.hexes_moved;
        e_hyp.movement_heat = chosen_e_cand.heat;
        e_hyp.prone = chosen_e_cand.end_prone;

        let post_counter_val = eval_board_state_for_mech(
            board,
            mechs,
            mech_idx,
            &hyp,
            &c,
            focus_target,
            Some((e_idx, &e_hyp)),
            &mut scratch.los_cache,
            &out_spotters,
        );

        if post_counter_val > best_2ply_val {
            best_2ply_val = post_counter_val;
            best_cand_idx = c_idx;
        }
    }

    scratch.self_cands[best_cand_idx]
}

/// A secondary target (+1) for unused weapons within the remaining heat.
pub fn select_secondary_split_fire(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    primary_target: usize,
    twist: i8,
    primary_mask: u32,
    primary_heat: u8,
    heat_cap: i32,
    focus: Option<usize>,
) -> (Option<usize>, u32) {
    let (sec, mask, ..) = select_secondary_split_fire_ex(
        board, mechs, mech_idx, primary_target, twist, primary_mask, primary_heat, heat_cap, focus,
    );
    (sec, mask)
}

/// As `select_secondary_split_fire`, with the rate of each Ultra autocannon: (target, weapon mask, weapons that fire
/// one shot, LB-X autocannons that fire their other load).
#[allow(clippy::too_many_arguments)]
pub fn select_secondary_split_fire_ex(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    primary_target: usize,
    twist: i8,
    primary_mask: u32,
    primary_heat: u8,
    heat_cap: i32,
    focus: Option<usize>,
) -> (Option<usize>, u32, u32, Reload) {
    let attacker = &mechs[mech_idx];
    if !attacker.alive || attacker.shutdown || attacker.pilot_unconscious || attacker.sensors_blind() {
        return (None, 0, 0, Reload::NONE);
    }

    let hex = crate::bldbridge6::underfoot(board, attacker);
    let water_bonus = if hex.water >= 2 || (attacker.prone && hex.water >= 1) {
        attacker.deep_water_cooling()
    } else if hex.water == 1 {
        crate::direct::leg_sinks_in_water(attacker)
    } else {
        crate::ground::snow_cooling(hex, attacker)
    };
    let water_bonus = crate::bot::water_cooling(board, attacker, hex.water, water_bonus);
    let cooling = (attacker.base_cooling() as i32) + (water_bonus as i32);
    let stealth_heat = if attacker.stealth_active { 10 } else { 0 };
    let base_heat = (attacker.heat as i32)
        + (attacker.movement_heat as i32)
        + i32::from(attacker.engine_heat())
        + stealth_heat
        + crate::direct::outside_heat(board, attacker)
        + crate::bot::system_heat(attacker);
    let new = crate::bot::new_shooter(attacker);
    let heat_cap = if new { crate::munition6::heat_cap(attacker, heat_cap) } else { heat_cap };
    let rem_weapon_heat = (heat_cap + cooling - base_heat - (primary_heat as i32)).max(0);

    let mut primary_prone_arm: Option<usize> = None;
    if crate::quad6::props_on_arm(attacker) {
        for wi in 0..(attacker.num_weapons as usize) {
            if (primary_mask & (1u32 << wi)) != 0 {
                let loc = attacker.weapons[wi].limb();
                if loc == LOC_LA || loc == LOC_RA {
                    primary_prone_arm = Some(loc);
                    break;
                }
            }
        }
    }

    let mut best_sec: Option<usize> = None;
    let mut best_sec_mask = 0u32;
    let mut best_sec_single = 0u32;
    let mut best_sec_other = Reload::NONE;
    let mut best_sec_score = 0.0f32;
    // Item ids: weapon index, or weapon index + MAX_WEAPONS for the second shot.
    let mut items = [(0usize, 0.0f32, 0u8, 0.0f32); 2 * MAX_WEAPONS];

    for (sec_idx, sec) in mechs.iter().enumerate() {
        if !sec.alive || sec.team == attacker.team || sec_idx == primary_target {
            continue;
        }
        let los = crate::los::unit_los(board, attacker, sec);
        let spot_mod = if !los.has_los && has_ready_lrm(attacker) {
            find_indirect_spotter_mod(board, mechs, mech_idx, sec_idx)
        } else {
            None
        };
        if !los.has_los && spot_mod.is_none() && !crate::mek_mortars::ready(attacker)
            && (sec.x6_empty() || !crate::narc6::reaches_unseen(attacker, sec, crate::ecm6::pair(board, mechs, attacker, sec)))
        {
            continue;
        }
        let ecm = crate::ecm6::pair(board, mechs, attacker, sec);
        // Active stealth armour is no secondary target (Core p.202).
        let first = &mechs[primary_target];
        let role = if sec.x6_empty() && first.x6_empty() { Some(true) } else { crate::stealth6::split_role(mechs, mech_idx, twist, primary_target, primary_mask, sec_idx) };
        let Some(as_secondary) = role else { continue };
        let asks = new || !sec.x6_empty() || ecm.breaks_streak();
        let dist = attacker.pos.distance(sec.pos);
        let tgt_arc = hit_arc(sec.pos, sec.facing, attacker.pos);
        let pc_scale = if los.has_los && los.partial_cover {
            1.0 - crate::quad6::leg_hit_frac(sec, tgt_arc)
        } else {
            1.0
        };

        let other_loads = crate::loads::other_loads(attacker, sec, tgt_arc);
        let mut n = 0usize;
        let mut plasma = [None; MAX_WEAPONS];
        let mut heats = crate::heat_worth::Heats::on(board, sec);
        let mut other = Reload::NONE;
        for w_idx in 0..(attacker.num_weapons as usize) {
            if (primary_mask & (1u32 << w_idx)) != 0
                || !crate::area6::safe(board, mechs, mech_idx, attacker, sec.pos, attacker.weapons[w_idx].wtype) {
                continue;
            }
            let (attacker, shot, switched) = crate::loads::better_load(attacker, &other_loads, w_idx, |a| {
                weapon_to_hit_precomputed(board, a, sec, w_idx, twist, as_secondary, los, spot_mod, ecm)
            });
            other |= switched;
            if let Some((tn, pc, is_indirect)) = shot {
                let p = prob_2d6(tn);
                if p <= 0.0 || new && crate::table6::keep_in(attacker, w_idx, tn, dist, is_indirect, ecm) {
                    continue;
                }
                let w = attacker.weapons[w_idx];
                let spec = crate::mek_c::insulated_spec(attacker, w_idx, w.wtype.spec());
                let cmod = crate::direct::planned_cluster_mod(attacker, w_idx, sec, ecm, is_indirect);
                let hit_scale = if pc { pc_scale } else { 1.0 };
                if new && crate::ac6::rotary(attacker, w_idx) {
                    // One round here; `ac6::name_rates` raises the rate to what the heat allows.
                    let one = p * f32::from(spec.damage) * hit_scale * crate::armour6::weapon_worth(sec, w.wtype, dist);
                    if one >= 0.45 {
                        items[n] = (w_idx, one, spec.heat, one / (spec.heat as f32 + 0.25));
                        n += 1;
                    }
                    continue;
                }
                let on_hit = if asks { crate::fire6::on_hit(board, attacker, sec, w_idx, 0, is_indirect, ecm) } else { None };
                let points = p * on_hit.unwrap_or_else(|| w.wtype.expected_damage_on_hit_with_mod(crate::combat::damage_distance(board, attacker, w_idx, sec), cmod)) * hit_scale;
                let edmg = points + p * hit_scale * crate::heat_worth::of(board, w.wtype, sec)
                    - crate::mek_b_weapons::risk(attacker, w_idx);
                plasma[w_idx] = crate::heat_worth::values_heat(w.wtype).then_some((p * hit_scale, points));
                if is_rapid_fire(&spec) {
                    // First and second shot are separate items, each worth a round at an expected damage of 0.45 or
                    // more.
                    crate::los::count_rule(crate::los::RULE_SINGLE_SHOT);
                    let one = p * (w.wtype.damage_at_range(dist) as f32) * hit_scale;
                    let one = if asks { one * crate::armour6::weapon_worth(sec, w.wtype, dist) } else { one };
                    if one < 0.45 {
                        continue;
                    }
                    items[n] = (w_idx, one, spec.heat, one / (spec.heat as f32 + 0.25));
                    n += 1;
                    let more = edmg - one;
                    if more >= 0.45 && crate::bot::second_shot_allowed(attacker, w_idx, tn) {
                        items[n] = (w_idx + MAX_WEAPONS, more, spec.heat, more / (spec.heat as f32 + 0.25));
                        n += 1;
                    }
                    continue;
                }
                if spec.uses_ammo && edmg < 0.45 {
                    continue;
                }
                let h = spec.heat.saturating_mul(spec.max_shots.max(1))
                    + 4 * u8::from(crate::mek_b_weapons::heat_die(w.wtype));
                let eff = edmg / (h as f32 + 0.25);
                items[n] = (w_idx, edmg, h, eff);
                n += 1;
            }
        }
        if n == 0 {
            continue;
        }
        for i in 1..n {
            let key = items[i];
            let mut j = i;
            while j > 0 && items[j - 1].3 < key.3 {
                items[j] = items[j - 1];
                j -= 1;
            }
            items[j] = key;
        }

        let mut sec_mask = 0u32;
        let mut dmg_sum = 0.0f32;
        let mut heat_sum = 0i32;
        let mut prone_arm = primary_prone_arm;
        let mut rapid = 0u32;
        let mut second = 0u32;

        for i in 0..n {
            crate::heat_worth::reprice(&mut items[..n], i, &plasma, &mut heats, |w| attacker.weapons[w].wtype);
            let (id, edmg, wh, _) = items[i];
            let w_idx = id % MAX_WEAPONS;
            if id >= MAX_WEAPONS {
                if sec_mask & (1u32 << w_idx) != 0 && heat_sum + (wh as i32) <= rem_weapon_heat {
                    second |= 1u32 << w_idx;
                    dmg_sum += edmg;
                    heat_sum += wh as i32;
                }
                continue;
            }
            let loc = attacker.weapons[w_idx].limb();
            if crate::quad6::props_on_arm(attacker) && (loc == LOC_LA || loc == LOC_RA) {
                match prone_arm {
                    None => prone_arm = Some(loc),
                    Some(pa) if pa != loc => continue,
                    _ => {}
                }
            }
            if wh == 0 || heat_sum + (wh as i32) <= rem_weapon_heat {
                sec_mask |= 1u32 << w_idx;
                if let Some((hit, _)) = plasma[w_idx] {
                    heats.add(attacker.weapons[w_idx].wtype, hit);
                }
                dmg_sum += edmg;
                heat_sum += wh as i32;
                if is_rapid_fire(&attacker.weapons[w_idx].wtype.spec()) {
                    rapid |= 1u32 << w_idx;
                }
            }
        }
        if sec_mask == 0 || dmg_sum <= 0.0 {
            continue;
        }
        let is_focus = focus == Some(sec_idx);
        let focus_mult = (if is_focus { 1.45 } else { 1.0 }) + (1.0 - sec.health_frac()) * 0.55;
        let arc_mult = arc_vulnerability_mult(sec, tgt_arc);
        let kb = expected_kill_bonus(sec, tgt_arc, dmg_sum);
        let score = dmg_sum * focus_mult * (0.75 + 0.25 * arc_mult) + kb;
        if score > best_sec_score {
            best_sec_score = score;
            best_sec = Some(sec_idx);
            best_sec_mask = sec_mask;
            best_sec_single = rapid & !second;
            best_sec_other = other.only(sec_mask);
        }
    }

    (best_sec, best_sec_mask, best_sec_single, best_sec_other)
}

/// Weight of expected damage in Queen's fire score: focus and target health times the arc mix. Used as `k` of
/// `plan_aim`.
pub fn queen_fire_weight(target: &Mech, arc: Arc, is_focus: bool) -> f32 {
    let focus_mult = (if is_focus { 1.55 } else { 1.0 }) + (1.0 - target.health_frac()) * 0.65;
    focus_mult * (0.75 + 0.25 * arc_vulnerability_mult(target, arc))
}

/// Unit `i`'s salvo at `t` under heat cap `cap`, as a declaration with its values.
#[derive(Clone, Copy, Debug)]
pub struct Primary {
    /// Expected damage and kill bonus, aim included.
    pub edmg: f32,
    pub kill_bonus: f32,
    /// Weapon heat of the declaration, and before any Ultra autocannon was cut to one shot to aim.
    pub heat: u8,
    pub search_heat: u8,
    pub decl: WeaponDeclaration,
}

/// The heat-capped salvo with its rates of fire, then the aim if the target is immobile. None when nothing can fire.
pub fn primary_declaration(
    board: &Board,
    mechs: &[Mech],
    i: usize,
    t: usize,
    cap: i32,
    is_focus: bool,
) -> Option<Primary> {
    let (attacker, target) = (&mechs[i], &mechs[t]);
    let s = best_salvo_vs_target_full_ex(board, mechs, i, None, t, None, cap, None);
    if s.mask == 0 {
        return None;
    }
    let tgt_arc = hit_arc(target.pos, target.facing, attacker.pos);
    let mut out = Primary {
        edmg: s.edmg,
        kill_bonus: expected_kill_bonus(target, tgt_arc, s.edmg),
        heat: s.heat,
        search_heat: s.heat,
        decl: WeaponDeclaration {
            attacker_idx: i,
            target_idx: t,
            torso_twist: s.twist,
            weapon_mask: s.mask,
            secondary_target_idx: None,
            secondary_weapon_mask: 0,
            aim: NO_AIM,
            single_mask: s.single_mask,
            bin: crate::combat::NO_BIN,
            other_load: s.other_load, x6: Default::default(),
        },
    };
    s.name(&mut out.decl);
    let k = queen_fire_weight(target, tgt_arc, is_focus);
    let loaded = crate::loads::switched(mechs, i, s.other_load);
    if let Some(p) = plan_aim(board, &loaded, i, t, s.twist, false, s.mask, s.single_mask, k) {
        out.decl.aim = p.aim;
        out.decl.other_load = out.decl.other_load.then(p.switched, attacker);
        out.decl.single_mask = p.single_mask;
        out.edmg += p.edmg_delta;
        out.kill_bonus = p.kill_bonus;
        out.heat -= p.heat_saved;
    } else if crate::aim_plan::kills_weighed() {
        out.kill_bonus = crate::aim_plan::KILL * crate::aim_plan::kill_chance(board, &loaded, i, t, s.twist, s.mask, s.single_mask);
    }
    Some(out)
}

/// Secondary fire for the unused weapons of `d` within the remaining heat, with rates and aim.
pub fn add_split_fire(
    board: &Board,
    mechs: &[Mech],
    d: &mut WeaponDeclaration,
    primary_heat: u8,
    cap: i32,
    focus: Option<usize>,
) {
    let i = d.attacker_idx;
    let (sec, mask, single, other) = select_secondary_split_fire_ex(
        board, mechs, i, d.target_idx, d.posture(), d.weapon_mask, primary_heat, cap, focus,
    );
    d.secondary_target_idx = sec;
    d.secondary_weapon_mask = mask;
    d.single_mask |= single;
    d.other_load |= other;
    crate::ac6::name_rates(board, mechs, d, cap);
    let Some(s) = sec else { return };
    let target = &mechs[s];
    let arc = hit_arc(target.pos, target.facing, mechs[i].pos);
    let k = queen_fire_weight(target, arc, focus == Some(s));
    let loaded = crate::loads::switched(mechs, i, other);
    if let Some(p) = plan_aim(board, &loaded, i, s, d.posture(), true, mask, single, k) {
        for w in 0..MAX_WEAPONS {
            if p.aim[w] != AIM_NONE {
                d.aim[w] = p.aim[w];
            }
        }
        d.single_mask |= p.single_mask;
        d.other_load = d.other_load.then(p.switched, &mechs[i]);
    }
}

/// Unit `i`'s best salvo at `t` under heat cap `cap` as a complete declaration, and its expected damage on `t`.
pub fn salvo_declaration(
    board: &Board,
    mechs: &[Mech],
    i: usize,
    t: usize,
    cap: i32,
    focus: Option<usize>,
) -> Option<(f32, WeaponDeclaration)> {
    let p = primary_declaration(board, mechs, i, t, cap, focus == Some(t))?;
    let mut d = p.decl;
    add_split_fire(board, mechs, &mut d, p.heat, cap, focus);
    Some((p.edmg, d))
}

/// For planners that pick masks themselves: give `d` this module's rates and aim if its search yields the same
/// primary salvo, else two shots and no aim.
pub fn finish_declaration(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration, cap: i32, focus: Option<usize>) {
    *d = crate::area6::bot_proposal(board,mechs,*d);
    if d.weapon_mask == 0 {
        return;
    }
    let Some(p) = primary_declaration(board, mechs, d.attacker_idx, d.target_idx, cap, focus == Some(d.target_idx)) else {
        return;
    };
    if p.decl.weapon_mask != d.weapon_mask || p.decl.posture() != d.posture() {
        return;
    }
    d.single_mask = p.decl.single_mask;
    d.aim = p.decl.aim;
    d.other_load = p.decl.other_load;
    if d.x6().shots != p.decl.x6().shots {
        d.x6_mut().shots = p.decl.x6().shots;
    }
    let (sec, mask, single, other) = select_secondary_split_fire_ex(
        board, mechs, d.attacker_idx, d.target_idx, d.posture(), d.weapon_mask, p.search_heat, cap, focus,
    );
    if sec == d.secondary_target_idx && mask == d.secondary_weapon_mask {
        d.single_mask |= single;
        d.other_load |= other;
    }
    crate::ac6::name_rates(board, mechs, d, cap);
}

/// What a Mek's heat at the end of the round costs, in points of expected damage; a test setting. Without it heat is
/// free up to a cap of 13 (15 or 17 for a likely kill).
#[derive(Clone, Copy, Debug)]
pub struct HeatPrice {
    /// Each +1 to hit next round, each MP lost, the chance of a shutdown and of an ammunition explosion.
    pub to_hit: f32,
    pub mp: f32,
    pub shutdown: f32,
    pub explosion: f32,
    /// Each point of heat carried into the next round.
    pub carried: f32,
}
impl HeatPrice {
    fn of(&self, heat: i32, m: &Mech) -> f32 {
        crate::queen_planner::heat_price(heat, m, [self.to_hit, self.mp, self.shutdown, self.explosion]) + self.carried * heat.max(0) as f32
    }
}
thread_local! { static HEAT_PRICE: std::cell::Cell<Option<HeatPrice>> = const { std::cell::Cell::new(None) }; }
pub fn set_heat_price(p: Option<HeatPrice>) {
    HEAT_PRICE.with(|c| c.set(p));
}

pub fn heat_price_setting() -> Option<HeatPrice> { HEAT_PRICE.with(|c| c.get()) }

/// Queen's weapon declaration: focus fire on `focus_target`, more heat for likely kills, secondary fire with unused
/// weapons.
pub fn choose_queen_weapon_declaration(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
) -> WeaponDeclaration {
    let focus = select_lance_focus_target_los(board, mechs, mechs[mech_idx].team);
    choose_queen_weapon_declaration_with_focus(board, mechs, mech_idx, focus)
}

pub fn choose_queen_weapon_declaration_with_focus(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    focus: Option<usize>,
) -> WeaponDeclaration {
    let attacker = &mechs[mech_idx];
    let mut best = WeaponDeclaration::hold(mech_idx);
    if !attacker.alive || attacker.shutdown || attacker.pilot_unconscious {
        return best;
    }

    let mut best_score = 0.0f32;
    let mut best_heat = 0u8;
    let mut best_cap = 13i32;
    let price = HEAT_PRICE.with(|c| c.get());
    // `direct::HEAT_SCALE`: the heat scale's own price of the volley's heat, and no cap.
    let scale = crate::direct::on(crate::direct::HEAT_SCALE).then(|| crate::heat_worth::Own::of(board, attacker));

    for (t_idx, target) in mechs.iter().enumerate() {
        if !target.alive || target.team == attacker.team {
            continue;
        }
        let is_focus = focus == Some(t_idx);
        let cap = if target.health_frac() < 0.35 && !attacker.has_live_ammo() {
            17
        } else if target.health_frac() < 0.35 {
            15
        } else {
            13
        };
        let tgt_arc = hit_arc(target.pos, target.facing, attacker.pos);
        let focus_mult = (if is_focus { 1.55 } else { 1.0 }) + (1.0 - target.health_frac()) * 0.65;
        let arc_mult = arc_vulnerability_mult(target, tgt_arc);
        let knock = crate::direct::on(crate::direct::TWENTY);
        let worth = |p: &Primary| {
            let points = p.edmg * focus_mult * (0.75 + 0.25 * arc_mult) + p.kill_bonus;
            if knock { points + crate::direct::knock_down_declared(board, mechs, &p.decl) } else { points }
        };
        if let Some(own) = &scale {
            let (base, cooling) = crate::queen_planner::heat_base_and_cooling(board, attacker);
            let points = |p: &Primary| p.edmg * focus_mult * (0.75 + 0.25 * arc_mult);
            let options: Vec<(i32, Primary)> = [0, 2, 4, 5, 7, 9, 11, 12, 13, 15, 17, 18, 21, 25, 29].into_iter()
                .filter_map(|limit| primary_declaration(board, mechs, mech_idx, t_idx, limit, is_focus).map(|p| (limit, p))).collect();
            // Next turn's fire with heat `h` carried: the best of these volleys that fits the room the cap of 13 then leaves,
            // after a walk and what the engine and stealth armor add every turn.
            let every_turn = i32::from(attacker.engine_heat()) + i32::from(crate::stealth6::heat(attacker)) + if attacker.stealth_active { 10 } else { 0 };
            let next = |h: i32| {
                let limit = 12 - h.max(0) + base - every_turn;
                options.iter().filter(|o| o.0 <= limit).map(|o| points(&o.1)).fold(0.0, f32::max)
            };
            let fire = options.iter().map(|o| points(&o.1)).fold(0.0, f32::max);
            let cost = |h: i32| own.cost(h, next(crate::mek_group_d::carried(attacker, h)), fire);
            let free = cost(base - cooling);
            for (limit, p) in &options {
                let score = worth(p) - (cost(base + i32::from(p.heat) - cooling) - free);
                if score > best_score {
                    (best_score, best_heat, best_cap, best) = (score, p.heat, *limit, p.decl);
                }
            }
            continue;
        }
        if let Some(price) = price {
            let (base, cooling) = crate::queen_planner::heat_base_and_cooling(board, attacker);
            let free = price.of(base - cooling, attacker);
            for limit in [0, 2, 4, 5, 7, 9, 11, 12, 13, 15, 17].into_iter().filter(|&l| l <= cap) {
                let Some(p) = primary_declaration(board, mechs, mech_idx, t_idx, limit, is_focus) else { continue };
                let score = worth(&p) - (price.of(base + i32::from(p.heat) - cooling, attacker) - free);
                if score > best_score {
                    (best_score, best_heat, best_cap, best) = (score, p.heat, limit, p.decl);
                }
            }
            continue;
        }
        let Some(p) = primary_declaration(board, mechs, mech_idx, t_idx, cap, is_focus) else {
            continue;
        };
        let score = worth(&p);
        if score > best_score {
            best_score = score;
            best_heat = p.heat;
            best_cap = cap;
            best = p.decl;
        }
    }

    if best.weapon_mask != 0 {
        add_split_fire(board, mechs, &mut best, best_heat, best_cap, focus);
    }
    best
}

pub fn choose_queen_physical_declaration(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
) -> PhysicalDeclaration {
    choose_physical_declaration(board, mechs, mech_idx)
}

/// One turn with Queen on the sides given by `team0_is_queen` and `team1_is_queen`. Returns `(team0_move_ns,
/// team0_moves, team1_move_ns, team1_moves)`.
pub fn run_versus_turn(
    state: &mut GameState,
    team0_is_queen: bool,
    team1_is_queen: bool,
    q_scratch: &mut QueenScratch,
    p_scratch: &mut MoveScratch,
    p_buf: &mut Vec<MoveCandidate>,
) -> (u64, u32, u64, u32) {
    if state.turn>0 {
        crate::combat::begin_ordinary_round(&mut state.mechs);
    } else {
        crate::bldfall6::begin_game(&mut state.board, &mut state.mechs, &mut state.rng);
        for m in state.mechs.iter_mut() {
            check_pilot_wakeup(m,state.board.switches,&mut state.rng);
        }
    }
    state.turn += 1;
    update_lance_focus_targets(state);

    let mut t0_ns = 0u64;
    let mut t0_m = 0u32;
    let mut t1_ns = 0u64;
    let mut t1_m = 0u32;

    let (loser, winner) = state.board.initiative.roll(&mut state.rng);
    let order = compute_movement_order(&state.mechs, loser, winner);
    crate::steps6::before_movement(state.turn == 1, &state.board, &mut state.mechs, loser, &mut crate::steps6::Shared);
    for idx in order {
        if !state.mechs[idx].alive {
            continue;
        }
        let team = state.mechs[idx].team;
        let use_queen = if team == 0 { team0_is_queen } else { team1_is_queen };
        let t_start = std::time::Instant::now();
        let mv = if use_queen {
            let focus = get_team_focus_target(state, team);
            choose_queen_move_with_focus(&state.board, &state.mechs, idx, focus, q_scratch)
        } else {
            crate::bot::choose_move(&state.board, &state.mechs, idx, p_scratch, p_buf)
        };
        let dt = t_start.elapsed().as_nanos() as u64;
        if team == 0 {
            t0_ns += dt;
            t0_m += 1;
        } else {
            t1_ns += dt;
            t1_m += 1;
        }
        apply_move(&mut state.board, &mut state.mechs, idx, mv, &mut state.rng);
    }

    crate::steps6::before_fire(&mut state.board, &mut state.mechs, loser, &mut crate::steps6::Shared, &mut state.rng);
    let mut w_decls = Vec::with_capacity(state.mechs.len());
    for i in 0..state.mechs.len() {
        if !state.mechs[i].alive {
            continue;
        }
        let team = state.mechs[i].team;
        let use_queen = if team == 0 { team0_is_queen } else { team1_is_queen };
        if use_queen {
            let focus = get_team_focus_target(state, team);
            w_decls.push(choose_queen_weapon_declaration_with_focus(
                &state.board,
                &state.mechs,
                i,
                focus,
            ));
        } else {
            w_decls.push(crate::bot::choose_weapon_declaration(&state.board, &state.mechs, i));
        }
    }
    let slots=crate::combat::compute_fire_order(&state.mechs,loser,winner);
    // Stable: keeps the policy's order per actor. Omitted actors may have empty declarations.
    w_decls.sort_by_key(|d|slots.iter().position(|&i| i==d.attacker_idx).unwrap_or(usize::MAX));
    resolve_weapon_phase(&mut state.board, &mut state.mechs, &w_decls, &mut state.rng);
    crate::fire_smoke::end_ranged_phase(&mut state.board);
    crate::combat::clear_phase_damage(&mut state.mechs);

    crate::steps6::before_physical(&state.board, &mut state.mechs, loser, &mut crate::steps6::Shared);
    let mut p_decls = Vec::with_capacity(state.mechs.len());
    for i in 0..state.mechs.len() {
        if state.mechs[i].alive {
            p_decls.push(choose_queen_physical_declaration(&state.board, &state.mechs, i));
        }
    }
    let slots=crate::combat::compute_physical_order(&state.board,&state.mechs,loser,winner);
    // Stable: keeps the policy's order per actor. Omitted actors may have empty declarations.
    p_decls.sort_by_key(|d|slots.iter().position(|&i| i==d.attacker_idx).unwrap_or(usize::MAX));
    resolve_physical_phase(&mut state.board, &mut state.mechs, &p_decls, &mut state.rng);

    crate::combat::clear_phase_damage(&mut state.mechs);
    crate::steps6::run(crate::steps6::Step::Heat, &state.board, &mut state.mechs, loser, &mut crate::steps6::Shared);
    crate::pd6::end_phase(&mut state.mechs, &mut state.rng);
    crate::combat::heat_before_suffocation(&mut crate::terrain6::Land::own(&mut state.board), &mut state.mechs, &mut state.rng, false);
    crate::fire_smoke::end_turn(&mut state.board);
    crate::combat::queue_submerged_injury(&mut crate::terrain6::Land::own(&mut state.board),&mut state.mechs,&mut state.rng);
    crate::combat::recover_end_pilots(&mut state.mechs,state.board.switches,&mut state.rng);
    crate::combat::after_wake_checks(&mut state.mechs,&mut state.rng);
    if state.winner().is_none() {
        crate::steps6::run(crate::steps6::Step::End, &state.board, &mut state.mechs, loser, &mut crate::steps6::Shared);
    }
    crate::ground::next_round(&state.board, &mut state.mechs, &mut state.rng);

    (t0_ns, t0_m, t1_ns, t1_m)
}
