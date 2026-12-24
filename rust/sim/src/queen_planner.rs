//! Queen: two-ply movement and fire planning with switchable parts and tunable weights `w`. The default
//! configuration plays as `queen_bot.rs`.
//! share: an enemy's fire is split across our units. plan_allies: unmoved allies are placed at their one-ply best
//! move first.
//! routes: discount moves that take a hex an ally needs. threats: answer the 1 or 2 most dangerous unmoved enemies.
//! order: which unit moves next.
//! fire_coord, lance_fire: joint target assignment. knapsack: exact salvo under the heat budget. heat_plan: choose
//! end-of-turn heat per unit.

use crate::bot::{
    best_salvo_vs_target_precomputed, expected_unmoved_posture, has_ready_lrm, preferred_range,
    LosCache,
};
use crate::combat::{
    find_indirect_spotter_mod, is_under_enemy_ecm, kick_to_hit, leg_hit_frac, melee_to_hit,
    prob_2d6, torso_hit_fracs, weapon_to_hit_precomputed, WeaponDeclaration,
};
use crate::hex::{Board, Coord};
use crate::los::{compute_los, hit_arc, Arc, LosResult};
use crate::mech::{Mech, MoveMode, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_LA, LOC_LT, LOC_RA, LOC_RT, MAX_WEAPONS};
use crate::movement::{enumerate_moves, MoveCandidate, MoveScratch};
use crate::queen_bot::{
    arc_vulnerability_mult, choose_queen_weapon_declaration_with_focus, expected_kill_bonus,
    select_lance_focus_target_los, select_secondary_split_fire,
};

pub const W_OUT: usize = 0;
pub const W_IN: usize = 1;
pub const W_FOCUS: usize = 2;
pub const W_HEALTH: usize = 3;
pub const W_ARC: usize = 4;
pub const W_REAR_SHOT: usize = 5;
pub const W_COH: usize = 6;
pub const W_COH_FAR: usize = 7;
pub const W_RANGE_LOS: usize = 8;
pub const W_RANGE_NOLOS: usize = 9;
pub const W_WOODS1: usize = 10;
pub const W_WOODS2: usize = 11;
pub const W_ELEV: usize = 12;
pub const W_TMM: usize = 13;
pub const W_WATER: usize = 14;
pub const W_REAR_EXP: usize = 15;
pub const W_PRONE: usize = 16;
pub const W_RUN_WATER: usize = 17;
pub const W_MASC: usize = 18;
pub const W_RISKY: usize = 19;
pub const W_MHEAT: usize = 20;
pub const W_PSR20: usize = 21;
pub const W_KILL: usize = 22;
pub const W_F_FOCUS: usize = 23;
pub const W_F_HEALTH: usize = 24;
pub const W_F_ARC: usize = 25;
pub const W_CAP: usize = 26;
pub const W_CAP_LOW: usize = 27;
pub const W_CAP_LOW_NA: usize = 28;
pub const W_SHARE_BETA: usize = 29;
pub const W_HC_HIT: usize = 30;
pub const W_HC_MP: usize = 31;
pub const W_HC_SHUT: usize = 32;
pub const W_HC_AMMO: usize = 33;
pub const W_E_FOCUS_DIST: usize = 34;
pub const W_ROLL: usize = 35;
pub const W_ROLL_KILL: usize = 36;
pub const W_ROLL_TAKEN: usize = 37;
pub const NW: usize = 38;

pub const W_DEFAULT: [f32; NW] = [
    1.30, 1.08, 0.25, 0.40, 0.22, 5.5, 1.2, 1.2, 0.30, 1.35, 1.3, 2.3, 0.55, 0.65, 1.8, 5.0, 4.5, 2.5,
    1.5, 3.5, 0.14, 1.0, 1.0, 0.55, 0.65, 0.25, 13.0, 15.0, 17.0, 1.0, 1.2, 0.4, 12.0, 15.0, 4.0,
    1.0, 15.0, 1.0,
];

pub const W_NAMES: [&str; NW] = [
    "out", "in", "focus", "health", "arc", "rear_shot", "coh", "coh_far", "range_los", "range_nolos",
    "woods1", "woods2", "elev", "tmm", "water", "rear_exp", "prone", "run_water", "masc", "risky",
    "mheat", "psr20", "kill", "f_focus", "f_health", "f_arc", "cap", "cap_low", "cap_low_na",
    "share_beta", "hc_hit", "hc_mp", "hc_shut", "hc_ammo", "e_focus_dist", "roll", "roll_kill", "roll_taken",
];

#[derive(Clone, Copy, Debug)]
pub struct PlannerConfig {
    pub w: [f32; NW],
    pub top_k: usize,
    pub enemy_k: usize,
    pub threats: usize,
    pub share: bool,
    pub plan_allies: bool,
    pub routes: bool,
    /// 0 = index order, 1 = least mobile, 2/3 = most/least threatened, 4 = least value of waiting.
    pub order: u8,
    pub fire_coord: bool,
    pub lance_fire: bool,
    pub knapsack: bool,
    pub heat_plan: bool,
    /// One-turn rollout over the top `roll_k` two-ply candidates (0 = off).
    pub roll_k: usize,
    /// Most later movers re-planned inside a rollout.
    pub roll_n: usize,
}

impl Default for PlannerConfig {
    fn default() -> Self {
        Self {
            w: W_DEFAULT,
            top_k: 12,
            enemy_k: 10,
            threats: 1,
            share: false,
            plan_allies: false,
            routes: false,
            order: 0,
            fire_coord: false,
            lance_fire: false,
            knapsack: false,
            heat_plan: false,
            roll_k: 0,
            roll_n: 8,
        }
    }
}

impl PlannerConfig {
    /// Parse `key=value,key=value`, with `w.<name>=x` for weights.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut c = Self::default();
        for kv in spec.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap_or((kv, "1"));
            c.apply_kv(k.trim(), v.trim())?;
        }
        Ok(c)
    }

    pub fn apply_kv(&mut self, k: &str, v: &str) -> Result<(), String> {
        let b = |v: &str| matches!(v, "1" | "true" | "on" | "yes");
        let us = |v: &str| v.parse::<usize>().map_err(|e| format!("{k}: {e}"));
        match k {
            "top_k" => self.top_k = us(v)?.clamp(1, 64),
            "enemy_k" => self.enemy_k = us(v)?.clamp(1, 64),
            "threats" => self.threats = us(v)?.clamp(1, 2),
            "share" => self.share = b(v),
            "plan" | "plan_allies" => self.plan_allies = b(v),
            "routes" => self.routes = b(v),
            "order" => self.order = us(v)? as u8,
            "fire" | "fire_coord" => self.fire_coord = b(v),
            "lance_fire" => self.lance_fire = b(v),
            "knap" | "knapsack" => self.knapsack = b(v),
            "heat" | "heat_plan" => self.heat_plan = b(v),
            "roll" | "roll_k" => self.roll_k = us(v)?.min(64),
            "roll_n" => self.roll_n = us(v)?.min(16),
            "wfile" => {
                let txt = std::fs::read_to_string(v).map_err(|e| format!("wfile {v}: {e}"))?;
                for line in txt.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let (wk, wv) = line.split_once('=').ok_or(format!("bad wfile line {line}"))?;
                    self.set_w(wk.trim(), wv.trim())?;
                }
            }
            _ if k.starts_with("w.") => self.set_w(&k[2..], v)?,
            _ => return Err(format!("unknown Queen setting `{k}`")),
        }
        Ok(())
    }

    fn set_w(&mut self, name: &str, v: &str) -> Result<(), String> {
        let idx = W_NAMES.iter().position(|n| *n == name).ok_or(format!("unknown weight {name}"))?;
        self.w[idx] = v.parse::<f32>().map_err(|e| format!("w.{name}: {e}"))?;
        Ok(())
    }

    #[inline]
    fn caps_for(&self, target: &Mech, attacker: &Mech) -> i32 {
        let w = &self.w;
        if target.health_frac() < 0.35 && !attacker.has_live_ammo() {
            w[W_CAP_LOW_NA].round() as i32
        } else if target.health_frac() < 0.35 {
            w[W_CAP_LOW].round() as i32
        } else {
            w[W_CAP].round() as i32
        }
    }
}

pub struct PlannerScratch {
    pub self_move: MoveScratch,
    pub enemy_move: MoveScratch,
    pub aux_move: MoveScratch,
    pub self_cands: Vec<MoveCandidate>,
    pub enemy_cands: Vec<MoveCandidate>,
    pub aux_cands: Vec<MoveCandidate>,
    pub los_cache: LosCache,
    pub enemy_los_cache: LosCache,
    pub aux_los_cache: LosCache,
    pub vacated_mechs: Vec<Mech>,
    pub eval_mechs: Vec<Mech>,
    pub scored: Vec<(f32, usize)>,
    pub e_scored: Vec<(f32, usize)>,
    /// Units still to move after the current one, in expected order; rollouts only.
    pub remaining: Vec<usize>,
    pub roll_mechs: Vec<Mech>,
}

impl Default for PlannerScratch {
    fn default() -> Self {
        Self {
            self_move: MoveScratch::default(),
            enemy_move: MoveScratch::default(),
            aux_move: MoveScratch::default(),
            self_cands: Vec::with_capacity(512),
            enemy_cands: Vec::with_capacity(512),
            aux_cands: Vec::with_capacity(512),
            los_cache: LosCache::default(),
            enemy_los_cache: LosCache::default(),
            aux_los_cache: LosCache::default(),
            vacated_mechs: Vec::with_capacity(8),
            eval_mechs: Vec::with_capacity(8),
            scored: Vec::with_capacity(512),
            e_scored: Vec::with_capacity(512),
            remaining: Vec::with_capacity(16),
            roll_mechs: Vec::with_capacity(16),
        }
    }
}

const MAXU: usize = crate::mech::MOST_UNITS;

/// `other[e]` = enemy `e`'s best salvo summed over our other units.
#[derive(Clone, Copy)]
struct ShareCtx {
    other: [f32; MAXU],
}

#[inline]
fn set_hyp(h: &mut Mech, c: &MoveCandidate) {
    h.pos = c.dest;
    h.facing = c.facing;
    h.move_mode = c.mode;
    h.hexes_moved = c.hexes_moved;
    h.movement_heat = c.heat;
    h.prone = c.end_prone;
}

fn stationary(m: &Mech) -> MoveCandidate {
    MoveCandidate {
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
        boost: 0,
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_move(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    hyp: &Mech,
    cand: &MoveCandidate,
    focus_target: Option<usize>,
    ovr: &[(usize, Mech)],
    los_cache: &mut LosCache,
    out_spotters: &[Option<i32>; crate::mech::MOST_UNITS],
    share: Option<&ShareCtx>,
) -> f32 {
    let w = &cfg.w;
    let pref_r = preferred_range(hyp);
    let dest_hex = board.get(hyp.pos);
    let my_under_ecm = is_under_enemy_ecm(board, mechs, hyp.team, hyp.pos);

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

    for (e_idx, base_enemy) in mechs.iter().enumerate() {
        if e_idx == mech_idx || !base_enemy.alive || base_enemy.team == hyp.team {
            continue;
        }
        let ov = ovr.iter().find(|(oid, _)| *oid == e_idx);
        let is_overridden = ov.is_some();
        let unmoved_copy;
        let enemy: &Mech = match ov {
            Some((_, o)) => o,
            None => {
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
                compute_los(board, hyp.pos, hyp.prone, enemy.pos, enemy.prone),
                compute_los(board, enemy.pos, enemy.prone, hyp.pos, hyp.prone),
            )
        } else {
            (
                los_cache.get_out(board, hyp.pos, hyp.prone, e_idx, enemy.pos, enemy.prone),
                los_cache.get_in(board, hyp.pos, hyp.prone, e_idx, enemy.pos, enemy.prone),
            )
        };

        let cap = cfg.caps_for(enemy, hyp);
        let spot_out = if !los_out.has_los && has_ready_lrm(hyp) {
            if is_overridden {
                let mut bm: Option<i32> = None;
                for (i, m) in mechs.iter().enumerate() {
                    if i == mech_idx || !m.alive || m.team != hyp.team || m.shutdown || m.pilot_unconscious {
                        continue;
                    }
                    if compute_los(board, m.pos, m.prone, enemy.pos, enemy.prone).has_los {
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
        let e_under_ecm = my_under_ecm || is_under_enemy_ecm(board, mechs, hyp.team, enemy.pos);
        let (edmg, _, _, _) =
            best_salvo_vs_target_precomputed(board, hyp, enemy, cap, los_out, spot_out, e_under_ecm);
        if edmg > 0.0 {
            any_los = true;
            let focus_mult = (if is_focus && alive_enemies > 1 { 1.0 + w[W_FOCUS] } else { 1.0 })
                + (1.0 - enemy.health_frac()) * w[W_HEALTH];
            let tgt_arc = hit_arc(enemy.pos, enemy.facing, hyp.pos);
            let arc_off_mult = arc_vulnerability_mult(enemy, tgt_arc);
            let kill_bonus = expected_kill_bonus(enemy, tgt_arc, edmg) * w[W_KILL];
            let o_score = edmg * focus_mult * ((1.0 - w[W_ARC]) + w[W_ARC] * arc_off_mult) + kill_bonus;
            if o_score > best_out_score {
                best_out_score = o_score;
            }
            if tgt_arc == Arc::Rear {
                rear_shot_bonus = rear_shot_bonus.max(w[W_REAR_SHOT]);
            }
        }

        if dist == 1 && !hyp.prone {
            if let Some(ktn) = kick_to_hit(board, hyp, enemy) {
                let kv = prob_2d6(ktn) * (hyp.kick_damage() as f32 + if !enemy.prone { 3.0 } else { 0.0 });
                if kv > best_out_phys {
                    best_out_phys = kv;
                }
            }
            for arm in 0..2 {
                if let Some(mtn) = melee_to_hit(board, hyp, enemy, arm, 0) {
                    let mv = prob_2d6(mtn) * (hyp.melee_damage(arm) as f32 + if !enemy.prone { 3.0 } else { 0.0 });
                    if mv > best_out_phys {
                        best_out_phys = mv;
                    }
                }
            }
        }

        let spot_in = if !los_in.has_los && has_ready_lrm(enemy) {
            los_cache.spotter_mod_for_attackers(board, mechs, enemy.team, e_idx, hyp.pos, hyp.prone)
        } else {
            None
        };
        let att_under_ecm =
            is_under_enemy_ecm(board, mechs, enemy.team, hyp.pos) || is_under_enemy_ecm(board, mechs, enemy.team, enemy.pos);
        let (idmg, _, _, _) =
            best_salvo_vs_target_precomputed(board, enemy, hyp, 13, los_in, spot_in, att_under_ecm);
        let our_arc = hit_arc(hyp.pos, hyp.facing, enemy.pos);
        if our_arc == Arc::Rear && dist <= 12 && los_in.has_los {
            rear_exposed = true;
        }
        let vuln = arc_vulnerability_mult(hyp, our_arc);
        let share_mult = match share {
            Some(sc) if e_idx < MAXU && idmg > 0.0 => {
                let p = idmg / (idmg + sc.other[e_idx]);
                w[W_SHARE_BETA] + (1.0 - w[W_SHARE_BETA]) * p
            }
            _ => 1.0,
        };
        total_in_dmg_raw += idmg;
        total_in_dmg_weighted += idmg * vuln * share_mult;

        if dist == 1 && !enemy.prone {
            if let Some(ktn) = kick_to_hit(board, enemy, hyp) {
                let kd = prob_2d6(ktn) * (enemy.kick_damage() as f32 + 2.0);
                total_in_dmg_raw += kd;
                total_in_dmg_weighted += kd * 1.1;
            }
        }
    }

    let psr_20_penalty = if !hyp.prone && total_in_dmg_raw >= 15.0 {
        let p_20 = ((total_in_dmg_raw - 14.0) / 10.0).clamp(0.0, 1.0);
        let p_fail = 1.0 - prob_2d6((hyp.piloting as i32) + crate::combat::psr_forecast_at(board, mechs, hyp) + 1);
        p_20 * p_fail * ((hyp.fall_damage() as f32) + 6.0) * w[W_PSR20]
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
            w[W_COH]
        } else if min_ally_dist > 10 {
            -w[W_COH_FAR]
        } else {
            0.0
        }
    } else {
        0.0
    };

    // Core pp.78-80: a charge or DFA makes no ranged attack; its value is cd::attack_value. Every move also pays for
    // the best charge or DFA an unmoved enemy could make.
    let (best_out_score, best_out_phys, cd_loss) = match crate::charge_dfa::attack_value(board, mechs, mech_idx, cand) {
        Some((g, l)) if crate::attack_rules::on(crate::attack_rules::BOTS_WEIGH_CHARGES) => (0.0, g, l),
        _ => (best_out_score, best_out_phys, 0.0),
    };
    let cd_danger = if crate::attack_rules::on(crate::attack_rules::BOTS_WEIGH_CHARGES) { crate::charge_dfa::charged_danger(board, mechs, mech_idx, hyp) } else { 0.0 };
    let mut score = (best_out_score + best_out_phys) * w[W_OUT] - (total_in_dmg_weighted + cd_loss + cd_danger) * w[W_IN] - psr_20_penalty
        + rear_shot_bonus
        + cohesion_bonus;

    let ref_dist = if focus_dist < 999 && focus_dist <= min_dist + (w[W_E_FOCUS_DIST].round() as i32) {
        focus_dist
    } else {
        min_dist
    };
    if ref_dist < 999 {
        let range_err = ((ref_dist as f32) - pref_r).abs();
        score -= range_err * if any_los { w[W_RANGE_LOS] } else { w[W_RANGE_NOLOS] };
    }

    if dest_hex.shelter(hyp.prone) == 1 {
        score += w[W_WOODS1];
    } else if dest_hex.shelter(hyp.prone) >= 2 {
        score += w[W_WOODS2];
    }
    score += (dest_hex.elevation as f32) * w[W_ELEV];
    score += (cand.tmm() as f32) * w[W_TMM];

    if hyp.heat >= 6 && dest_hex.water >= 1 && hyp.leg_heat_sinks > 0 {
        score += w[W_WATER];
    }
    if rear_exposed {
        score -= w[W_REAR_EXP];
    }
    if cand.end_prone {
        score -= w[W_PRONE];
    }
    if crate::game_rules::on(crate::game_rules::PATHS) {
        // Every piloting roll the path requires, at the run-into-water weight
        score -= w[W_RUN_WATER] * f32::from(crate::move_paths::path_psrs(board, &mechs[mech_idx], cand) + crate::ground::price(board, &mechs[mech_idx], cand));
    } else if cand.mode == MoveMode::Run && cand.entered_water {
        score -= w[W_RUN_WATER];
    }
    if cand.mode == MoveMode::Run && (hyp.gyro_hits > 0 || hyp.legs_forcing_running_psr() > 0) {
        score -= w[W_RISKY];
    }
    if cand.mode == MoveMode::Jump && (hyp.gyro_hits > 0 || hyp.legs_forcing_landing_psr() > 0) {
        score -= w[W_RISKY];
    }
    score -= (cand.heat as f32) * w[W_MHEAT];
    // Core pp.83, 114: chance of being pushed off the map times the unit's worth.
    if crate::move_rules::on(crate::move_rules::PUSH_DANGER) {
        score -= w[W_IN] * crate::displace::remaining_points(hyp) * crate::displace::push_off_danger(board, mechs, mech_idx, hyp);
    }
    score
}

fn compute_out_spotters(board: &Board, mechs: &[Mech], mech_idx: usize) -> [Option<i32>; crate::mech::MOST_UNITS] {
    let me = &mechs[mech_idx];
    let mut out = [None; crate::mech::MOST_UNITS];
    for (e_idx, enemy) in mechs.iter().enumerate().take(crate::mech::MOST_UNITS) {
        if e_idx != mech_idx && enemy.alive && enemy.team != me.team {
            out[e_idx] = find_indirect_spotter_mod(board, mechs, mech_idx, e_idx);
        }
    }
    out
}

fn compute_share_ctx(board: &Board, mechs: &[Mech], mech_idx: usize) -> ShareCtx {
    let team = mechs[mech_idx].team;
    let mut sc = ShareCtx { other: [0.0; MAXU] };
    for (e_idx, base_e) in mechs.iter().enumerate().take(MAXU) {
        if !base_e.alive || base_e.team == team {
            continue;
        }
        let e = expected_unmoved_posture(base_e);
        let mut tot = 0.0f32;
        for (a_idx, a) in mechs.iter().enumerate() {
            if a_idx == mech_idx || !a.alive || a.team != team {
                continue;
            }
            let los = compute_los(board, e.pos, e.prone, a.pos, a.prone);
            if !los.has_los {
                continue;
            }
            let ecm = is_under_enemy_ecm(board, mechs, e.team, a.pos) || is_under_enemy_ecm(board, mechs, e.team, e.pos);
            let (d, _, _, _) = best_salvo_vs_target_precomputed(board, &e, a, 13, los, None, ecm);
            tot += d;
        }
        sc.other[e_idx] = tot;
    }
    sc
}

/// One-ply best move for `mechs[j]`.
fn one_ply_best(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    j: usize,
    focus: Option<usize>,
    mv: &mut MoveScratch,
    cands: &mut Vec<MoveCandidate>,
    lc: &mut LosCache,
) -> MoveCandidate {
    enumerate_moves(board, mechs, j, mv, cands);
    if cands.is_empty() {
        return stationary(&mechs[j]);
    }
    lc.reset(board, mechs.len());
    let spot = compute_out_spotters(board, mechs, j);
    let mut hyp = mechs[j];
    let mut best = (f32::NEG_INFINITY, 0usize);
    for (i, c) in cands.iter().enumerate() {
        set_hyp(&mut hyp, c);
        let s = evaluate_move(cfg, board, mechs, j, &hyp, c, focus, &[], lc, &spot, None);
        if s > best.0 {
            best = (s, i);
        }
    }
    cands[best.1]
}

/// Expected value of one turn after `mechs[mech_idx]` takes `cand`: up to `roll_n` later movers re-plan with the
/// one-ply policy, then every unit fires.
#[allow(clippy::too_many_arguments)]
fn rollout_value(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    cand: &MoveCandidate,
    remaining: &[usize],
    focus: [Option<usize>; 2],
    sim: &mut Vec<Mech>,
    mv: &mut MoveScratch,
    cands: &mut Vec<MoveCandidate>,
    lc: &mut LosCache,
) -> f32 {
    let w = &cfg.w;
    let team = mechs[mech_idx].team;
    sim.clear();
    sim.extend_from_slice(mechs);
    set_hyp(&mut sim[mech_idx], cand);
    sim[mech_idx].moved_this_turn = true;
    for &r in remaining.iter().take(cfg.roll_n) {
        if r >= sim.len() || !sim[r].alive || sim[r].is_immobile() || sim[r].moved_this_turn {
            continue;
        }
        let f = focus[(sim[r].team as usize).min(1)];
        let c = one_ply_best(cfg, board, sim, r, f, mv, cands, lc);
        set_hyp(&mut sim[r], &c);
        sim[r].moved_this_turn = true;
    }
    // Our own movers use the joint primary plan they will declare on this board.
    let joint = if use_lance_fire(cfg, sim, team) {
        let (_, opts) = team_fire_options(cfg, board, sim, team, focus[(team as usize).min(1)]);
        Some(lance_plan(sim, &opts, cfg))
    } else {
        None
    };
    let mut taken = [0.0f32; MAXU];
    for a_idx in 0..sim.len().min(MAXU) {
        let a = &sim[a_idx];
        if !a.alive || a.shutdown || a.pilot_unconscious || (joint.is_some() && a.team == team) {
            continue;
        }
        let f = focus[(a.team as usize).min(1)];
        let mut best = (0.0f32, usize::MAX, 0.0f32);
        for t_idx in 0..sim.len().min(MAXU) {
            let t = &sim[t_idx];
            if !t.alive || t.team == a.team {
                continue;
            }
            let cap = cfg.caps_for(t, a);
            let (edmg, mask, _, _) = salvo_full(cfg, board, sim, a_idx, t_idx, cap);
            if mask == 0 {
                continue;
            }
            let s = edmg * ((if f == Some(t_idx) { 1.55 } else { 1.0 }) + (1.0 - t.health_frac()) * 0.65);
            if s > best.0 {
                let arc = hit_arc(t.pos, t.facing, a.pos);
                best = (s, t_idx, edmg * arc_vulnerability_mult(t, arc));
            }
        }
        if best.1 != usize::MAX {
            taken[best.1] += best.2;
        }
    }
    let mut v = joint.map_or(0.0, |plan| plan.exchange);
    for (i, m) in sim.iter().enumerate().take(MAXU) {
        if !m.alive {
            continue;
        }
        let x = taken[i] + w[W_ROLL_KILL] * p_kill(m, Arc::Front, taken[i]);
        if m.team == team {
            v -= w[W_ROLL_TAKEN] * x;
        } else {
            v += x;
        }
    }
    v
}

fn diverse_shortlist(scored: &[(f32, usize)], cands: &[MoveCandidate], k: usize, out: &mut Vec<usize>) {
    out.clear();
    let mut hex_counts: Vec<(Coord, u8)> = Vec::with_capacity(k);
    for &(_s, idx) in scored {
        if out.len() >= k {
            break;
        }
        let dest = cands[idx].dest;
        if let Some(h) = hex_counts.iter_mut().find(|h| h.0 == dest) {
            if h.1 >= 2 {
                continue;
            }
            h.1 += 1;
        } else {
            hex_counts.push((dest, 1));
        }
        out.push(idx);
    }
}

/// Select the move for `mechs[mech_idx]`.
pub fn choose_planned_move(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    focus_target: Option<usize>,
    scratch: &mut PlannerScratch,
) -> MoveCandidate {
    enumerate_moves(board, mechs, mech_idx, &mut scratch.self_move, &mut scratch.self_cands);
    if scratch.self_cands.is_empty() {
        return stationary(&mechs[mech_idx]);
    }
    if scratch.self_cands.len() == 1 {
        return scratch.self_cands[0];
    }
    let me_team = mechs[mech_idx].team;

    // Place our other unmoved units at their one-ply best moves.
    scratch.eval_mechs.clear();
    scratch.eval_mechs.extend_from_slice(mechs);
    if cfg.plan_allies {
        for j in 0..mechs.len() {
            let a = &mechs[j];
            if j == mech_idx || !a.alive || a.team != me_team || a.moved_this_turn || a.is_immobile() {
                continue;
            }
            let c = one_ply_best(
                cfg,
                board,
                mechs,
                j,
                focus_target,
                &mut scratch.aux_move,
                &mut scratch.aux_cands,
                &mut scratch.aux_los_cache,
            );
            let pm = &mut scratch.eval_mechs[j];
            set_hyp(pm, &c);
            pm.moved_this_turn = true;
        }
    }
    let emechs: &[Mech] = &scratch.eval_mechs;
    let me = &mechs[mech_idx];

    scratch.los_cache.reset(board, mechs.len());
    let out_spotters = compute_out_spotters(board, emechs, mech_idx);
    let share_ctx = if cfg.share { Some(compute_share_ctx(board, emechs, mech_idx)) } else { None };
    let share = share_ctx.as_ref();

    let mut hyp = *me;
    scratch.scored.clear();
    for (i, c) in scratch.self_cands.iter().enumerate() {
        set_hyp(&mut hyp, c);
        let s = evaluate_move(
            cfg,
            board,
            emechs,
            mech_idx,
            &hyp,
            c,
            focus_target,
            &[],
            &mut scratch.los_cache,
            &out_spotters,
            share,
        );
        scratch.scored.push((s, i));
    }
    scratch
        .scored
        .sort_unstable_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut shortlist = Vec::with_capacity(cfg.top_k);
    diverse_shortlist(&scratch.scored, &scratch.self_cands, cfg.top_k, &mut shortlist);

    // Most dangerous unmoved enemies within 16 hexes.
    let mut threats: [(f32, usize); 2] = [(f32::NEG_INFINITY, usize::MAX); 2];
    for (e_idx, e) in mechs.iter().enumerate() {
        if !e.alive || e.team == me_team || e.moved_this_turn || e.is_immobile() {
            continue;
        }
        let d = me.pos.distance(e.pos);
        if d > 16 {
            continue;
        }
        let mob = (e.effective_run_mp().max(e.effective_jump_mp()) as f32) * 1.5;
        let thr = (e.tonnage as f32) * 0.5 + mob - (d as f32) * 2.5;
        if thr > threats[0].0 {
            threats[1] = threats[0];
            threats[0] = (thr, e_idx);
        } else if thr > threats[1].0 {
            threats[1] = (thr, e_idx);
        }
    }
    if threats[0].1 == usize::MAX {
        return finish_with_rollouts(cfg, board, mechs, mech_idx, focus_target, None, &shortlist, scratch);
    }
    let n_thr = if cfg.threats >= 2 && threats[1].1 != usize::MAX { 2 } else { 1 };

    // Enemy replies, one shortlist per threat.
    scratch.vacated_mechs.clear();
    scratch.vacated_mechs.extend_from_slice(mechs);
    scratch.vacated_mechs[mech_idx].alive = false;

    struct ThreatPlan {
        e_idx: usize,
        cands: Vec<MoveCandidate>,
        base: Vec<f32>,
        enemy_focus: Option<usize>,
    }
    let mut plans: Vec<ThreatPlan> = Vec::with_capacity(2);
    for t in 0..n_thr {
        let e_idx = threats[t].1;
        enumerate_moves(board, &scratch.vacated_mechs, e_idx, &mut scratch.enemy_move, &mut scratch.enemy_cands);
        if scratch.enemy_cands.is_empty() {
            continue;
        }
        let enemy_orig = &mechs[e_idx];
        let enemy_focus = select_lance_focus_target_los(board, mechs, enemy_orig.team);
        scratch.enemy_los_cache.reset(board, mechs.len());
        let mut e_spotters = [None; crate::mech::MOST_UNITS];
        for (a_idx, ally) in mechs.iter().enumerate().take(crate::mech::MOST_UNITS) {
            if a_idx != e_idx && ally.alive && ally.team == me_team {
                e_spotters[a_idx] = find_indirect_spotter_mod(board, mechs, e_idx, a_idx);
            }
        }
        let mut e_hyp = *enemy_orig;
        scratch.e_scored.clear();
        for (j, ec) in scratch.enemy_cands.iter().enumerate() {
            set_hyp(&mut e_hyp, ec);
            let d_to_me = ec.dest.distance(me.pos);
            let d_hex = board.get(ec.dest);
            let flank_hint = if hit_arc(me.pos, me.facing, ec.dest) == Arc::Rear { 5.0 } else { 0.0 };
            let los_e_to_me = scratch.enemy_los_cache.get_out(board, ec.dest, ec.end_prone, mech_idx, me.pos, me.prone);
            let los_me_to_e = scratch.enemy_los_cache.get_in(board, ec.dest, ec.end_prone, mech_idx, me.pos, me.prone);
            let spot_e = if !los_e_to_me.has_los && mech_idx < crate::mech::MOST_UNITS { e_spotters[mech_idx] } else { None };
            let ecm_e = is_under_enemy_ecm(board, mechs, enemy_orig.team, ec.dest)
                || is_under_enemy_ecm(board, mechs, enemy_orig.team, me.pos);
            let (ed, _, _, _) = best_salvo_vs_target_precomputed(board, &e_hyp, me, 13, los_e_to_me, spot_e, ecm_e);
            let (in_me, _, _, _) = best_salvo_vs_target_precomputed(
                board,
                me,
                &e_hyp,
                13,
                los_me_to_e,
                None,
                is_under_enemy_ecm(board, mechs, me.team, ec.dest) || is_under_enemy_ecm(board, mechs, me.team, me.pos),
            );
            let e_arc_to_me = hit_arc(e_hyp.pos, e_hyp.facing, me.pos);
            let mut es = ed * 1.30 - in_me * arc_vulnerability_mult(&e_hyp, e_arc_to_me) * 0.90
                + flank_hint
                + (d_hex.shelter(ec.end_prone) as f32) * 1.2
                + (ec.tmm() as f32) * 0.6
                - (d_to_me as f32) * 0.30
                - (ec.heat as f32) * 0.15;
            if ec.end_prone {
                es -= 4.5;
            }
            scratch.e_scored.push((es, j));
        }
        scratch
            .e_scored
            .sort_unstable_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut e_short = Vec::with_capacity(cfg.enemy_k);
        diverse_shortlist(&scratch.e_scored, &scratch.enemy_cands, cfg.enemy_k, &mut e_short);

        let mut cands = Vec::with_capacity(e_short.len());
        let mut base = Vec::with_capacity(e_short.len());
        for &ei in &e_short {
            let ec = scratch.enemy_cands[ei];
            set_hyp(&mut e_hyp, &ec);
            let e_hex = board.get(e_hyp.pos);
            let mut b = (e_hex.shelter(ec.end_prone) as f32) * 1.2 + (e_hex.elevation as f32) * 0.45 + (ec.tmm() as f32) * 0.55
                - (ec.heat as f32) * 0.15
                - if ec.end_prone { 4.5 } else { 0.0 };
            let mut other_in = 0.0f32;
            let mut other_out = 0.0f32;
            for (a_idx, ally) in mechs.iter().enumerate() {
                if a_idx == mech_idx || !ally.alive || ally.team != me_team {
                    continue;
                }
                let los_a_to_e = scratch.enemy_los_cache.get_in(board, ec.dest, ec.end_prone, a_idx, ally.pos, ally.prone);
                let los_e_to_a = scratch.enemy_los_cache.get_out(board, ec.dest, ec.end_prone, a_idx, ally.pos, ally.prone);
                let (a_to_e, _, _, _) = best_salvo_vs_target_precomputed(
                    board,
                    ally,
                    &e_hyp,
                    13,
                    los_a_to_e,
                    None,
                    is_under_enemy_ecm(board, mechs, ally.team, ec.dest) || is_under_enemy_ecm(board, mechs, ally.team, ally.pos),
                );
                let e_arc = hit_arc(e_hyp.pos, e_hyp.facing, ally.pos);
                other_in += a_to_e * arc_vulnerability_mult(&e_hyp, e_arc);
                let spot_ea = if !los_e_to_a.has_los && a_idx < crate::mech::MOST_UNITS { e_spotters[a_idx] } else { None };
                let (e_to_a, _, _, _) = best_salvo_vs_target_precomputed(
                    board,
                    &e_hyp,
                    ally,
                    13,
                    los_e_to_a,
                    spot_ea,
                    is_under_enemy_ecm(board, mechs, e_hyp.team, ec.dest) || is_under_enemy_ecm(board, mechs, e_hyp.team, ally.pos),
                );
                if e_to_a > other_out {
                    other_out = e_to_a;
                }
            }
            b += other_out * 0.5 - other_in * 1.05;
            cands.push(ec);
            base.push(b);
        }
        plans.push(ThreatPlan { e_idx, cands, base, enemy_focus });
    }
    if plans.is_empty() {
        return finish_with_rollouts(cfg, board, mechs, mech_idx, focus_target, None, &shortlist, scratch);
    }

    let mut ranked: Vec<(f32, usize)> = Vec::with_capacity(shortlist.len());
    let mut best_cand_idx = shortlist[0];
    let mut best_val = f32::NEG_INFINITY;
    let mut ovr: Vec<(usize, Mech)> = Vec::with_capacity(2);
    for &c_idx in &shortlist {
        let c = scratch.self_cands[c_idx];
        set_hyp(&mut hyp, &c);
        ovr.clear();
        for p in &plans {
            let mut e_hyp = mechs[p.e_idx];
            let mut best_resp = f32::NEG_INFINITY;
            let mut chosen = p.cands[0];
            for (ei, ec) in p.cands.iter().enumerate() {
                if ec.dest == c.dest || ovr.iter().any(|(_, m)| m.pos == ec.dest) {
                    continue;
                }
                set_hyp(&mut e_hyp, ec);
                let los_e_us = compute_los(board, e_hyp.pos, e_hyp.prone, hyp.pos, hyp.prone);
                let los_us_e = compute_los(board, hyp.pos, hyp.prone, e_hyp.pos, e_hyp.prone);
                let ecm_flag =
                    is_under_enemy_ecm(board, mechs, e_hyp.team, e_hyp.pos) || is_under_enemy_ecm(board, mechs, e_hyp.team, hyp.pos);
                let ecm_us =
                    is_under_enemy_ecm(board, mechs, hyp.team, hyp.pos) || is_under_enemy_ecm(board, mechs, hyp.team, e_hyp.pos);
                let (e_to_us, _, _, _) =
                    best_salvo_vs_target_precomputed(board, &e_hyp, &hyp, 13, los_e_us, None, ecm_flag);
                let (us_to_e, _, _, _) =
                    best_salvo_vs_target_precomputed(board, &hyp, &e_hyp, 13, los_us_e, None, ecm_us);
                let our_arc = hit_arc(hyp.pos, hyp.facing, e_hyp.pos);
                let e_arc = hit_arc(e_hyp.pos, e_hyp.facing, hyp.pos);
                let mut e_val = p.base[ei] + e_to_us * arc_vulnerability_mult(&hyp, our_arc) * 1.20
                    - us_to_e * arc_vulnerability_mult(&e_hyp, e_arc) * 1.05;
                if p.enemy_focus == Some(mech_idx) {
                    e_val += e_to_us * 0.25;
                }
                if e_hyp.pos.distance(hyp.pos) == 1 && !e_hyp.prone {
                    if let Some(ktn) = kick_to_hit(board, &e_hyp, &hyp) {
                        e_val += prob_2d6(ktn) * (e_hyp.kick_damage() as f32 + 2.0);
                    }
                }
                if e_val > best_resp {
                    best_resp = e_val;
                    chosen = *ec;
                }
            }
            set_hyp(&mut e_hyp, &chosen);
            ovr.push((p.e_idx, e_hyp));
        }
        let v = evaluate_move(
            cfg,
            board,
            emechs,
            mech_idx,
            &hyp,
            &c,
            focus_target,
            &ovr,
            &mut scratch.los_cache,
            &out_spotters,
            share,
        );
        ranked.push((v, c_idx));
        if v > best_val {
            best_val = v;
            best_cand_idx = c_idx;
        }
    }
    if cfg.roll_k > 0 {
        return finish_with_rollouts(cfg, board, mechs, mech_idx, focus_target, Some(ranked), &shortlist, scratch);
    }
    scratch.self_cands[best_cand_idx]
}

/// Friendly units may pass through occupied hexes but not end there, so all facings at one destination are one
/// option.
fn offer_hex(choices: &mut Vec<(Coord, f32)>, limit: usize, dest: Coord, score: f32) {
    if choices.len() == limit && score <= choices[limit - 1].1 {
        return;
    }
    if let Some(i) = choices.iter().position(|&(hex, _)| hex == dest) {
        if choices[i].1 >= score {
            return;
        }
        choices.remove(i);
    }
    let i = choices.partition_point(|&(_, s)| s >= score);
    choices.insert(i, (dest, score));
    choices.truncate(limit);
}

/// Best total one-ply value of the remaining friendly movers, each in a different hex; `occupied` starts with the
/// current mover's end hex.
fn assignment_value(allies: &[Vec<(Coord, f32)>], occupied: &mut Vec<Coord>) -> f32 {
    let Some((first, rest)) = allies.split_first() else { return 0.0 };
    let mut best = f32::NEG_INFINITY;
    for &(hex, score) in first {
        if !occupied.contains(&hex) {
            occupied.push(hex);
            best = best.max(score + assignment_value(rest, occupied));
            occupied.pop();
        }
    }
    best
}

/// For n allies only their n+1 best distinct destinations matter, so at most 4^3 plans.
fn route_options(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    mover: usize,
    focus: Option<usize>,
    scratch: &mut PlannerScratch,
) -> Vec<Vec<(Coord, f32)>> {
    let pending = |i: usize, m: &Mech| {
        i != mover && m.team == mechs[mover].team && !m.moved_this_turn && !m.is_immobile()
    };
    let n = mechs.iter().enumerate().filter(|&(i, m)| pending(i, m)).count();
    if n == 0 || n >= LANCE {
        return vec![];
    }
    scratch.vacated_mechs.clear();
    scratch.vacated_mechs.extend_from_slice(mechs);
    scratch.vacated_mechs[mover].alive = false;
    let free = &scratch.vacated_mechs;
    let mut allies = Vec::with_capacity(n);
    for (i, m) in mechs.iter().enumerate() {
        if !pending(i, m) {
            continue;
        }
        enumerate_moves(board, free, i, &mut scratch.aux_move, &mut scratch.aux_cands);
        scratch.aux_los_cache.reset(board, free.len());
        let spot = compute_out_spotters(board, free, i);
        let mut hyp = *m;
        let mut choices = Vec::with_capacity(n + 2);
        for c in &scratch.aux_cands {
            set_hyp(&mut hyp, c);
            let score = evaluate_move(cfg, board, free, i, &hyp, c, focus, &[],
                                &mut scratch.aux_los_cache, &spot, None);
            offer_hex(&mut choices, n + 1, c.dest, score);
        }
        allies.push(choices);
    }
    allies
}

/// The top-ranked move, or the best of one-turn rollouts over the top `roll_k`.
#[allow(clippy::too_many_arguments)]
fn finish_with_rollouts(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    focus_target: Option<usize>,
    ranked: Option<Vec<(f32, usize)>>,
    shortlist: &[usize],
    scratch: &mut PlannerScratch,
) -> MoveCandidate {
    let mut ranked = match ranked {
        Some(r) => r,
        None => {
            if cfg.roll_k == 0 {
                return scratch.self_cands[shortlist[0]];
            }
            scratch.scored.iter().filter(|(_, i)| shortlist.contains(i)).map(|&(s, i)| (s, i)).collect()
        }
    };
    if cfg.routes && cfg.roll_k > 0 && ranked.len() > 1 {
        let allies = route_options(cfg, board, mechs, mech_idx, focus_target, scratch);
        if !allies.is_empty() {
            let mut occupied = Vec::with_capacity(allies.len() + 1);
            let free = assignment_value(&allies, &mut occupied);
            for (score, idx) in &mut ranked {
                occupied.push(scratch.self_cands[*idx].dest);
                let blocked = assignment_value(&allies, &mut occupied);
                occupied.pop();
                // The rollout already captures part of the lost opportunity: apply half the estimated cost, at most
                // six points.
                *score -= 0.5 * (free - blocked).clamp(0.0, 12.0);
            }
        }
    }
    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    if cfg.roll_k == 0 || ranked.len() <= 1 {
        return scratch.self_cands[ranked[0].1];
    }
    let team = mechs[mech_idx].team;
    let mut focus = [None; 2];
    focus[(team as usize).min(1)] = focus_target;
    focus[1 - (team as usize).min(1)] = select_lance_focus_target_los(board, mechs, 1 - team.min(1));
    let remaining = std::mem::take(&mut scratch.remaining);
    let mut best = (f32::NEG_INFINITY, ranked[0].1);
    for &(v2, c_idx) in ranked.iter().take(cfg.roll_k) {
        let c = scratch.self_cands[c_idx];
        let r = rollout_value(
            cfg,
            board,
            mechs,
            mech_idx,
            &c,
            &remaining,
            focus,
            &mut scratch.roll_mechs,
            &mut scratch.aux_move,
            &mut scratch.aux_cands,
            &mut scratch.aux_los_cache,
        );
        let v = v2 + cfg.w[W_ROLL] * r;
        if v > best.0 {
            best = (v, c_idx);
        }
    }
    scratch.remaining = remaining;
    scratch.self_cands[best.1]
}

/// Whether waiting for a later slot could reveal an opposing move, from the public schedule.
fn can_wait(team: u8, later_teams: impl Iterator<Item = u8>) -> bool {
    let mut opponent_seen = false;
    for t in later_teams {
        if t != team {
            opponent_seen = true;
        } else if opponent_seen {
            return true;
        }
    }
    false
}

/// One unresolved opponent by proximity, and two different plausible destinations from the public board.
fn forecast_reply(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    pool: &[usize],
    scratch: &mut PlannerScratch,
) -> Option<(usize, [MoveCandidate; 2])> {
    let team = mechs[pool[0]].team;
    let (idx, m) = mechs.iter().enumerate()
        .filter(|(_, m)| m.team != team && !m.moved_this_turn && !m.is_immobile())
        .min_by_key(|(_, m)| pool.iter().map(|&a| mechs[a].pos.distance(m.pos)).min())?;
    enumerate_moves(board, mechs, idx, &mut scratch.aux_move, &mut scratch.aux_cands);
    let focus = select_lance_focus_target_los(board, mechs, m.team);
    let spot = compute_out_spotters(board, mechs, idx);
    let mut hyp = *m;
    scratch.aux_los_cache.reset(board, mechs.len());
    scratch.e_scored.clear();
    for (i, c) in scratch.aux_cands.iter().enumerate() {
        set_hyp(&mut hyp, c);
        let score = evaluate_move(cfg, board, mechs, idx, &hyp, c, focus, &[],
                            &mut scratch.aux_los_cache, &spot, None);
        scratch.e_scored.push((score, i));
    }
    let best = scratch.e_scored.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let first = scratch.aux_cands[best.1];
    let alt = scratch.e_scored.iter()
        .filter(|&&(_, i)| first.dest.distance(scratch.aux_cands[i].dest) >= 2)
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((idx, [first, scratch.aux_cands[alt.1]]))
}

/// Rows are moves legal in both positions. Compares adapting to the reply with committing now; the two forecasts
/// weigh equally.
fn value_of_waiting(rows: impl Iterator<Item = [f32; 2]>) -> f32 {
    let (mut left, mut right, mut fixed) = (f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for [a, b] in rows {
        left = left.max(a);
        right = right.max(b);
        fixed = fixed.max(a + b);
    }
    if fixed.is_finite() { ((left + right - fixed) * 0.5).max(0.0) } else { 0.0 }
}

/// Choose among the remaining friendly activations, evaluated again on each slot.
pub fn pick_activation(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    pool: &[usize],
    later_teams: impl Iterator<Item = u8>,
    focus: Option<usize>,
    scratch: &mut PlannerScratch,
) -> usize {
    if cfg.order != 4 {
        return pick_next_unit(cfg, mechs, pool);
    }
    if pool.len() <= 1 || !can_wait(mechs[pool[0]].team, later_teams) {
        return pool[0];
    }
    let Some((enemy, replies)) = forecast_reply(cfg, board, mechs, pool, scratch) else {
        return pool[0];
    };
    scratch.eval_mechs.clear();
    scratch.eval_mechs.extend_from_slice(mechs);
    let sim = &mut scratch.eval_mechs;
    let mut best = (f32::INFINITY, pool[0]);
    for &i in pool {
        enumerate_moves(board, mechs, i, &mut scratch.aux_move, &mut scratch.aux_cands);
        // A new enemy position can block a path as well as a destination: compare only moves possible before and
        // after either reply.
        let key = |m: &MoveCandidate| (m.dest.x, m.dest.y, m.facing, m.mode as u8, m.hexes_moved,
            m.mp_spent, m.heat, m.attempt_stand, m.end_prone, m.entered_water, m.boost);
        for reply in &replies {
            set_hyp(&mut sim[enemy], reply);
            sim[enemy].moved_this_turn = true;
            enumerate_moves(board, sim, i, &mut scratch.enemy_move, &mut scratch.enemy_cands);
            scratch.enemy_cands.sort_unstable_by_key(key);
            scratch.aux_cands.retain(|c| scratch.enemy_cands.binary_search_by_key(&key(c), key).is_ok());
        }
        let mut scores = vec![[0.0; 2]; scratch.aux_cands.len()];
        for (k, reply) in replies.iter().enumerate() {
            set_hyp(&mut sim[enemy], reply);
            let spot = compute_out_spotters(board, sim, i);
            scratch.aux_los_cache.reset(board, sim.len());
            let mut hyp = mechs[i];
            for (c, row) in scratch.aux_cands.iter().zip(&mut scores) {
                set_hyp(&mut hyp, c);
                row[k] = evaluate_move(cfg, board, sim, i, &hyp, c, focus, &[],
                                 &mut scratch.aux_los_cache, &spot, None);
            }
        }
        let gain = value_of_waiting(scores.into_iter());
        if gain < best.0 {
            best = (gain, i);
        }
        if gain == 0.0 {
            break;
        }
    }
    best.1
}

/// Activation orders 0 to 3, independent of the board.
pub fn pick_next_unit(cfg: &PlannerConfig, mechs: &[Mech], pool: &[usize]) -> usize {
    match cfg.order {
        1 => {
            *pool
                .iter()
                .min_by_key(|&&i| {
                    let m = &mechs[i];
                    (m.effective_run_mp().max(m.effective_jump_mp() + 1) as i32, i as i32)
                })
                .unwrap()
        }
        2 | 3 => {
            // Threat = enemy tonnage / distance.
            let sign = if cfg.order == 2 { 1.0 } else { -1.0 };
            let mut best = (f32::NEG_INFINITY, pool[0]);
            for &i in pool {
                let me = &mechs[i];
                let mut thr = 0.0f32;
                for e in mechs.iter() {
                    if e.alive && e.team != me.team {
                        let d = e.pos.distance(me.pos);
                        thr += (e.tonnage as f32) / (d as f32 + 3.0);
                    }
                }
                if sign * thr > best.0 {
                    best = (sign * thr, i);
                }
            }
            best.1
        }
        _ => pool[0],
    }
}

#[inline]
fn fire_mod_at(h: i32) -> f32 {
    if h >= 24 {
        4.0
    } else if h >= 17 {
        3.0
    } else if h >= 13 {
        2.0
    } else if h >= 8 {
        1.0
    } else {
        0.0
    }
}
#[inline]
fn mp_pen_at(h: i32) -> f32 {
    (h / 5).clamp(0, 5) as f32
}
#[inline]
fn p_lt(tn: i32) -> f32 {
    // P(2d6 < tn)
    1.0 - prob_2d6(tn)
}
#[inline]
fn p_shutdown_at(h: i32) -> f32 {
    if h >= 30 {
        1.0
    } else if h >= 26 {
        p_lt(10)
    } else if h >= 22 {
        p_lt(8)
    } else if h >= 18 {
        p_lt(6)
    } else if h >= 14 {
        p_lt(4)
    } else {
        0.0
    }
}
#[inline]
fn p_ammo_at(h: i32) -> f32 {
    if h >= 28 {
        p_lt(8)
    } else if h >= 23 {
        p_lt(6)
    } else if h >= 19 {
        p_lt(4)
    } else {
        0.0
    }
}

fn heat_cost(w: &[f32; NW], end_heat: i32, has_ammo: bool) -> f32 {
    let h = end_heat.max(0);
    w[W_HC_HIT] * fire_mod_at(h)
        + w[W_HC_MP] * mp_pen_at(h)
        + w[W_HC_SHUT] * p_shutdown_at(h)
        + if has_ammo { w[W_HC_AMMO] * p_ammo_at(h) } else { 0.0 }
}

/// (base heat this turn excluding weapons, cooling)
fn heat_base_and_cooling(board: &Board, a: &Mech) -> (i32, i32) {
    let hex = board.get(a.pos);
    let water_bonus = if hex.water >= 2 || (a.prone && hex.water >= 1) {
        a.active_heat_sinks.min(6)
    } else if hex.water == 1 {
        a.leg_heat_sinks.min(6)
    } else {
        0
    };
    let cooling = (a.base_cooling() as i32) + (water_bonus as i32);
    let stealth = if a.stealth_active { 10 } else { 0 };
    let base = (a.heat as i32) + (a.movement_heat as i32) + (a.engine_hits as i32) * 5 + stealth;
    (base, cooling)
}

/// Exact 0/1 knapsack salvo over weapon heat, with the items of `best_salvo_vs_target_precomputed`.
fn best_salvo_knapsack(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    heat_budget_cap: i32,
    los: LosResult,
    spot: Option<i32>,
    ecm: bool,
) -> (f32, u32, u8, i8) {
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious || attacker.sensors_blind() {
        return (0.0, 0, 0, 0);
    }
    if !los.has_los && (spot.is_none() || !has_ready_lrm(attacker)) {
        return (0.0, 0, 0, 0);
    }
    let (base, cooling) = heat_base_and_cooling(board, attacker);
    let cap = (heat_budget_cap + cooling - base).max(0) as usize;
    // Core p.62: reversed arms are one more choice in place of a torso twist
    let twists: &[i8] = if attacker.prone { &[0] } else if attacker.can_reverse_arms() { &[0, -1, 1, crate::combat::ARMS_REVERSED] } else { &[0, -1, 1] };
    let tgt_arc = hit_arc(target.pos, target.facing, attacker.pos);
    let pc_scale = if los.has_los && los.partial_cover { 1.0 - leg_hit_frac(tgt_arc) } else { 1.0 };

    let mut best = (-1.0f32, 0u32, 0u8, 0i8);
    let mut items = [(0usize, 0.0f32, 0u8, 0usize); MAX_WEAPONS];
    const HMAX: usize = 96;
    let cap = cap.min(HMAX - 1);
    for &twist in twists {
        let mut n = 0usize;
        for w_idx in 0..(attacker.num_weapons as usize) {
            if let Some((tn, pc, is_indirect)) =
                weapon_to_hit_precomputed(board, attacker, target, w_idx, twist, false, los, spot, ecm)
            {
                let p = prob_2d6(tn);
                if p <= 0.0 {
                    continue;
                }
                let w = attacker.weapons[w_idx];
                let spec = w.wtype.spec();
                let mut cmod = if spec.is_mrm && w.has_apollo { 0 } else { spec.cluster_mod as i32 };
                if !ecm {
                    if !is_indirect && w.has_artemis_iv && (spec.is_lrm || spec.is_srm) {
                        cmod += 2;
                    } else if target.narc_attached && (spec.is_lrm || spec.is_srm) {
                        cmod += 2;
                    }
                } else if spec.is_atm {
                    cmod = 0;
                }
                let hit_scale = if pc { pc_scale } else { 1.0 };
                let edmg = p * w.wtype.expected_damage_on_hit_with_mod(crate::combat::damage_distance(board, attacker, w_idx, target), cmod) * hit_scale;
                if spec.uses_ammo && edmg < 0.35 {
                    continue;
                }
                let h = spec.heat.saturating_mul(spec.max_shots.max(1));
                items[n] = (w_idx, edmg, h, attacker.weapons[w_idx].limb());
                n += 1;
            }
        }
        if n == 0 {
            continue;
        }
        // A prone unit fires weapons from at most one arm: try without LA, then without RA.
        let variants: &[Option<usize>] = if attacker.prone { &[Some(LOC_LA), Some(LOC_RA)] } else { &[None] };
        for &excl in variants {
            let mut dp = [(0.0f32, 0u32); HMAX];
            for i in 0..n {
                let (w_idx, edmg, wh, loc) = items[i];
                if Some(loc) == excl {
                    continue;
                }
                let wh = wh as usize;
                if wh == 0 {
                    for h in 0..=cap {
                        dp[h].0 += edmg;
                        dp[h].1 |= 1 << w_idx;
                    }
                    continue;
                }
                if wh > cap {
                    continue;
                }
                for h in (wh..=cap).rev() {
                    let cand = dp[h - wh].0 + edmg;
                    if cand > dp[h].0 {
                        dp[h] = (cand, dp[h - wh].1 | (1 << w_idx));
                    }
                }
            }
            let (d, m) = dp[cap];
            if d > best.0 {
                let mut heat = 0u32;
                for i in 0..n {
                    if m & (1 << items[i].0) != 0 {
                        heat += items[i].2 as u32;
                    }
                }
                best = (d, m, heat.min(255) as u8, twist);
            }
        }
    }
    if best.0 < 0.0 {
        (0.0, 0, 0, 0)
    } else {
        best
    }
}

fn salvo_full(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    a_idx: usize,
    t_idx: usize,
    cap: i32,
) -> (f32, u32, u8, i8) {
    let attacker = &mechs[a_idx];
    let target = &mechs[t_idx];
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious || attacker.sensors_blind()
        || crate::combat::pod_blinded(board, mechs, attacker)
    {
        return (0.0, 0, 0, 0);
    }
    let los = crate::los::fire_los(board, attacker, target);
    let spot = if !los.has_los && has_ready_lrm(attacker) {
        find_indirect_spotter_mod(board, mechs, a_idx, t_idx)
    } else {
        None
    };
    let ecm = is_under_enemy_ecm(board, mechs, attacker.team, target.pos) || is_under_enemy_ecm(board, mechs, attacker.team, attacker.pos);
    if cfg.knapsack {
        best_salvo_knapsack(board, attacker, target, cap, los, spot, ecm)
    } else {
        best_salvo_vs_target_precomputed(board, attacker, target, cap, los, spot, ecm)
    }
}

/// Kill probability from expected damage `d` through `arc`: centre torso, or an XL engine's side torso.
fn p_kill(enemy: &Mech, arc: Arc, d: f32) -> f32 {
    if d <= 0.0 || !enemy.alive {
        return 0.0;
    }
    let (ct_frac, lt_frac, rt_frac) = torso_hit_fracs(arc);
    let rem = |armor_front: usize, armor_rear: usize, loc: usize| -> f32 {
        let a = if arc == Arc::Rear { enemy.armor[armor_rear] } else { enemy.armor[armor_front] };
        (a as f32) + (enemy.internal[loc] as f32)
    };
    let mut r = d * ct_frac / rem(LOC_CT, ARMOR_CTR, LOC_CT).max(1.0);
    let st_hits = enemy.engine_type.side_torso_engine_hits();
    if st_hits > 0 && enemy.engine_hits.saturating_add(st_hits) >= 3 {
        if enemy.internal[LOC_LT] > 0 {
            r = r.max(d * lt_frac / rem(LOC_LT, ARMOR_LTR, LOC_LT).max(1.0));
        }
        if enemy.internal[LOC_RT] > 0 {
            r = r.max(d * rt_frac / rem(LOC_RT, ARMOR_RTR, LOC_RT).max(1.0));
        }
    }
    ((r - 0.6) / 0.8).clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
struct FireOpt {
    t_idx: usize,
    edmg: f32,
    mask: u32,
    heat: u8,
    twist: i8,
    cap: i32,
    /// expected damage x focus x arc mix, without the kill term
    dscore: f32,
    arc: Arc,
    hcost: f32,
}

const LANCE: usize = 4;

fn use_lance_fire(cfg: &PlannerConfig, mechs: &[Mech], team: u8) -> bool {
    cfg.lance_fire && (2..=LANCE).contains(&mechs.iter().filter(|m| m.alive && m.team == team).count())
}

#[derive(Clone, Copy, Default)]
struct LancePlan {
    utility: f32,
    exchange: f32,
    choice: [Option<usize>; LANCE],
}

/// Expected share of a lethal location's durability consumed. Front and rear armour are separate, the structure is
/// shared.
fn pressure(front: f32, rear: f32, front_armor: u8, rear_armor: u8, internal: u8) -> f32 {
    let (f, r, i) = (front_armor as f32, rear_armor as f32, internal.max(1) as f32);
    (front / (f + i)).max(rear / (r + i)).max((front + rear) / (f + r + i))
}

/// Score of one subset of attackers on a common primary target.
fn group_value(t: &Mech, group: impl Iterator<Item = FireOpt>, w: &[f32; NW]) -> (f32, f32) {
    let mut damage = [[0.0; 3]; 2];
    let (mut raw, mut priority, mut exchange, mut cost) = (0.0, 0.0, 0.0, 0.0);
    for o in group {
        let (ct, lt, rt) = torso_hit_fracs(o.arc);
        let face = &mut damage[usize::from(o.arc == Arc::Rear)];
        face[0] += ct * o.edmg;
        face[1] += lt * o.edmg;
        face[2] += rt * o.edmg;
        raw += o.edmg;
        priority += o.dscore;
        exchange += o.edmg * arc_vulnerability_mult(t, o.arc);
        cost += o.hcost;
    }
    let mut ratio = raw / (t.total_armor() + t.total_internal()).max(1) as f32;
    let side_hits = t.engine_type.side_torso_engine_hits();
    let side_lethal = side_hits > 0 && t.engine_hits.saturating_add(side_hits) >= 3;
    for (k, (loc, back)) in [(LOC_CT, ARMOR_CTR), (LOC_LT, ARMOR_LTR), (LOC_RT, ARMOR_RTR)].into_iter().enumerate() {
        if k == 0 || (side_lethal && t.internal[loc] > 0) {
            ratio = ratio.max(pressure(damage[0][k], damage[1][k], t.armor[loc], t.armor[back], t.internal[loc]));
        }
    }
    // Integrates the survival share over the volley. Beyond 1.4 times lethal damage, more has no value.
    let pk = ((ratio - 0.6) / 0.8).clamp(0.0, 1.0);
    let useful = if ratio <= 0.6 {
        1.0
    } else if ratio >= 1.4 {
        1.0 / ratio
    } else {
        1.0 - 0.5 * pk * (ratio - 0.6) / ratio
    };
    (priority * useful + 7.5 * w[W_KILL] * pk - cost, exchange * useful + w[W_ROLL_KILL] * pk)
}

/// Exact assignment under group_value: dp[mask] covers the named shooters with the targets seen so far. O(targets *
/// 3^shooters).
fn lance_plan(mechs: &[Mech], opts: &[Vec<FireOpt>], cfg: &PlannerConfig) -> LancePlan {
    debug_assert!(opts.len() <= LANCE);
    let mut dp = [None; 1 << LANCE];
    dp[0] = Some(LancePlan::default());
    let mut active = 0;
    for (t_idx, target) in mechs.iter().enumerate() {
        let mut indices = [0; LANCE];
        let mut eligible = 0usize;
        for (u, options) in opts.iter().enumerate() {
            if let Some(k) = options.iter().position(|o| o.t_idx == t_idx) {
                indices[u] = k;
                eligible |= 1 << u;
            }
        }
        if eligible == 0 {
            continue;
        }
        active |= eligible;
        let prior = dp;
        let mut group = eligible;
        while group > 0 {
            let shooters = (0..opts.len()).filter(|u| group & (1 << u) != 0);
            let shots = shooters.clone().map(|u| opts[u][indices[u]]);
            let (score, value) = group_value(target, shots, &cfg.w);
            let free = active ^ group;
            let mut used = free;
            loop {
                if let Some(mut plan) = prior[used] {
                    plan.utility += score;
                    let dest = &mut dp[group | used];
                    if dest.is_none_or(|p| plan.utility > p.utility) {
                        plan.exchange += value;
                        for u in shooters.clone() {
                            plan.choice[u] = Some(indices[u]);
                        }
                        *dest = Some(plan);
                    }
                }
                if used == 0 { break; }
                used = (used - 1) & free;
            }
            group = (group - 1) & eligible;
        }
    }
    // Only heat planning may hold back a valid shot.
    if cfg.heat_plan {
        dp.into_iter().flatten().max_by(|a, b| a.utility.total_cmp(&b.utility)).unwrap()
    } else {
        dp[active].expect("every shooter with a legal primary can be assigned")
    }
}

fn team_fire_options(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    team: u8,
    focus: Option<usize>,
) -> (Vec<usize>, Vec<Vec<FireOpt>>) {
    let w = &cfg.w;
    let mut units: Vec<usize> = Vec::new();
    let mut opts: Vec<Vec<FireOpt>> = Vec::new();
    for i in 0..mechs.len() {
        if !mechs[i].alive || mechs[i].team != team {
            continue;
        }
        let a = &mechs[i];
        let mut ov = Vec::new();
        if !a.shutdown && !a.pilot_unconscious {
            let (base, cooling) = heat_base_and_cooling(board, a);
            let has_ammo = a.has_live_ammo();
            for (t_idx, t) in mechs.iter().enumerate() {
                if !t.alive || t.team == team {
                    continue;
                }
                let is_focus = focus == Some(t_idx);
                let focus_mult = (if is_focus { 1.0 + w[W_F_FOCUS] } else { 1.0 }) + (1.0 - t.health_frac()) * w[W_F_HEALTH];
                let arc = hit_arc(t.pos, t.facing, a.pos);
                let arc_mix = (1.0 - w[W_F_ARC]) + w[W_F_ARC] * arc_vulnerability_mult(t, arc);
                let caps: &[i32] = if cfg.heat_plan { &[5, 7, 9, 11, 13, 15, 17, 19] } else { &[0] };
                let mut best: Option<FireOpt> = None;
                let mut best_u = f32::NEG_INFINITY;
                for &cv in caps {
                    let cap = if cfg.heat_plan { cv } else { cfg.caps_for(t, a) };
                    let (edmg, mask, heat, twist) = salvo_full(cfg, board, mechs, i, t_idx, cap);
                    if mask == 0 {
                        continue;
                    }
                    let dscore = edmg * focus_mult * arc_mix;
                    let hcost = if cfg.heat_plan {
                        heat_cost(w, base + heat as i32 - cooling, has_ammo) - heat_cost(w, base - cooling, has_ammo)
                    } else {
                        0.0
                    };
                    let u = dscore + expected_kill_bonus(t, arc, edmg) * w[W_KILL] - hcost;
                    if u > best_u {
                        best_u = u;
                        best = Some(FireOpt { t_idx, edmg, mask, heat, twist, cap, dscore, arc, hcost });
                    }
                }
                if let Some(b) = best {
                    ov.push(b);
                }
            }
        }
        units.push(i);
        opts.push(ov);
    }
    (units, opts)
}

/// Weapon declarations for every live unit of `team`.
pub fn choose_planned_weapons(
    cfg: &PlannerConfig,
    board: &Board,
    mechs: &[Mech],
    team: u8,
    focus: Option<usize>,
    out: &mut Vec<WeaponDeclaration>,
) {
    let joint = use_lance_fire(cfg, mechs, team);
    if !joint && !cfg.fire_coord && !cfg.knapsack && !cfg.heat_plan {
        for (i, m) in mechs.iter().enumerate() {
            if m.alive && m.team == team {
                out.push(choose_queen_weapon_declaration_with_focus(board, mechs, i, focus));
            }
        }
        return;
    }
    let (units, opts) = team_fire_options(cfg, board, mechs, team, focus);
    let choice = if joint {
        lance_plan(mechs, &opts, cfg).choice[..units.len()].to_vec()
    } else {
        independent_or_greedy_targets(cfg, mechs, &opts)
    };
    for u in 0..units.len() {
        let i = units[u];
        let mut d = WeaponDeclaration {
            attacker_idx: i,
            target_idx: i,
            torso_twist: 0,
            weapon_mask: 0,
            secondary_target_idx: None,
            secondary_weapon_mask: 0,
            aim: crate::combat::NO_AIM,
            single_mask: 0,
            bin: crate::combat::NO_BIN,
            other_load: 0,
        };
        if let Some(k) = choice[u] {
            let o = opts[u][k];
            d.target_idx = o.t_idx;
            d.torso_twist = o.twist;
            d.weapon_mask = o.mask;
            let (sec, smask) =
                select_secondary_split_fire(board, mechs, i, o.t_idx, o.twist, o.mask, o.heat, o.cap, focus);
            d.secondary_target_idx = sec;
            d.secondary_weapon_mask = smask;
            crate::queen_bot::finish_declaration(board, mechs, &mut d, o.cap, focus);
        }
        out.push(d);
    }
}

fn independent_or_greedy_targets(cfg: &PlannerConfig, mechs: &[Mech], opts: &[Vec<FireOpt>]) -> Vec<Option<usize>> {
    let w = &cfg.w;
    // Start: the best target of each unit on its own.
    let nu = opts.len();
    let mut choice: Vec<Option<usize>> = vec![None; nu];
    for u in 0..nu {
        let mut bs = 0.0f32;
        for (k, o) in opts[u].iter().enumerate() {
            let t = &mechs[o.t_idx];
            let s = o.dscore + expected_kill_bonus(t, o.arc, o.edmg) * w[W_KILL] - o.hcost;
            if s > bs {
                bs = s;
                choice[u] = Some(k);
            }
        }
    }
    // Joint assignment: best response with a common kill probability, 2 rounds.
    if cfg.fire_coord && nu > 1 {
        for _round in 0..2 {
            for u in 0..nu {
                let mut bs = 0.0f32;
                let mut bk = None;
                for (k, o) in opts[u].iter().enumerate() {
                    let t = &mechs[o.t_idx];
                    let mut d_oth = 0.0f32;
                    for v in 0..nu {
                        if v == u {
                            continue;
                        }
                        if let Some(kv) = choice[v] {
                            let ov = &opts[v][kv];
                            if ov.t_idx == o.t_idx {
                                d_oth += ov.edmg;
                            }
                        }
                    }
                    let pk0 = p_kill(t, o.arc, d_oth);
                    let pk1 = p_kill(t, o.arc, d_oth + o.edmg);
                    let s = o.dscore * (1.0 - pk0) + 7.5 * w[W_KILL] * (pk1 - pk0) - o.hcost;
                    if s > bs {
                        bs = s;
                        bk = Some(k);
                    }
                }
                choice[u] = bk;
            }
        }
    }
    choice
}

#[cfg(test)]
mod wait_tests {
    use super::*;
    use crate::combat::{compute_movement_order, GameState};

    #[test]
    fn waiting_rewards_the_ability_to_change_ones_mind() {
        let robust = [[9.0, 6.0], [5.0, 4.0]];
        let flexible = [[9.0, -1.0], [0.0, 6.0]];
        assert_eq!(value_of_waiting(robust.into_iter()), 0.0);
        assert_eq!(value_of_waiting(flexible.into_iter()), 3.5);
        assert!(can_wait(0, [0, 1, 0].into_iter()));
        assert!(!can_wait(0, [0, 0, 1].into_iter()));
        assert!(!can_wait(1, [0, 0].into_iter()));
    }

    #[test]
    fn either_initiative_winner_preserves_asymmetric_slot_schedule() {
        let cfg = PlannerConfig::parse("roll=3,order=4").unwrap();
        let old = PlannerConfig::parse("roll=3").unwrap();
        let mut scratch = PlannerScratch::default();
        let mut changes = 0;
        for loser in [0, 1] {
            for seed in 1..=3 {
                let board = Board::generate_procedural(16, 17, seed);
                let mut st = GameState::new_duel(board, &[0, 3, 5], &[1, 4], seed);
                for (m, (x, y)) in st.mechs.iter_mut().zip([(5, 6), (8, 4), (11, 6), (7, 11), (9, 10)]) {
                    m.pos = Coord::new(x, y);
                    *st.board.get_mut(m.pos) = Default::default();
                }
                let schedule = compute_movement_order(&st.mechs, loser, 1 - loser);
                for (k, &slot) in schedule.iter().enumerate() {
                    let team = st.mechs[slot].team;
                    let pool: Vec<_> = schedule.iter().copied()
                        .filter(|&i| st.mechs[i].team == team && !st.mechs[i].moved_this_turn).collect();
                    let later = || schedule[k + 1..].iter().map(|&i| st.mechs[i].team);
                    let mut pick = |c| pick_activation(c, &st.board, &st.mechs, &pool, later(), None, &mut scratch);
                    let idx = pick(&cfg);
                    assert_eq!(idx, pick(&cfg));
                    assert_eq!(pool[0], pick(&old));
                    assert!(pool.contains(&idx));
                    if !can_wait(team, later()) {
                        assert_eq!(idx, pool[0]);
                    }
                    changes += usize::from(idx != pool[0]);
                    st.mechs[idx].moved_this_turn = true;
                }
                assert!(st.mechs.iter().all(|m| m.moved_this_turn));
            }
        }
        println!("order=4 changed {changes} of 30 slots across six 3v2 schedules");
        assert!(changes > 0);
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;
    use crate::combat::GameState;

    #[test]
    fn scarce_hex_cost_includes_the_ally_displaced_from_its_second_choice() {
        let (a, b, c, d) = (Coord::new(1, 1), Coord::new(2, 1), Coord::new(3, 1), Coord::new(4, 1));
        let mut choices = Vec::new();
        for (hex, score) in [(a, 12.0), (a, 11.0), (b, 8.0), (c, 7.0), (a, 14.0), (d, 3.0)] {
            offer_hex(&mut choices, 3, hex, score);
        }
        assert_eq!(choices, [(a, 14.0), (b, 8.0), (c, 7.0)]);
        let allies = [choices, vec![(b, 10.0), (c, 2.0)]];
        assert_eq!(assignment_value(&allies, &mut vec![]), 24.0);
        assert_eq!(assignment_value(&allies, &mut vec![a]), 17.0);
        assert_eq!(assignment_value(&allies, &mut vec![d]), 24.0);
        assert_eq!(assignment_value(&[vec![(a, 5.0), (b, 5.0)]], &mut vec![a]), 5.0);
    }

    #[test]
    fn routes_ignore_duels_moved_and_immobile_allies() {
        let old = PlannerConfig::parse("roll=3").unwrap();
        assert!(!old.routes);
        let cfg = PlannerConfig::parse("roll=3,routes=1").unwrap();
        let st = GameState::new_duel(Board::new_flat(16, 17), &[0], &[1], 7);
        let mut scratch = PlannerScratch::default();
        scratch.remaining.push(1);
        let a = choose_planned_move(&old, &st.board, &st.mechs, 0, None, &mut scratch);
        let b = choose_planned_move(&cfg, &st.board, &st.mechs, 0, None, &mut scratch);
        assert_eq!(a, b);
        let mut units = st.mechs;
        let mut ally = Mech::from_template(2, 0, 1);
        ally.pos = Coord::new(6, 3);
        ally.moved_this_turn = true;
        units.push(ally);
        assert!(route_options(&cfg, &st.board, &units, 0, None, &mut scratch).is_empty());
        units[2].moved_this_turn = false;
        units[2].shutdown = true;
        assert!(route_options(&cfg, &st.board, &units, 0, None, &mut scratch).is_empty());
    }

    // Adjacent teammates compete for destinations on purpose, so these rates do not reflect normal play.
    #[test]
    #[ignore = "mechanism diagnostic; run in release with --ignored --nocapture"]
    fn route_blocking_probe() {
        let old = PlannerConfig::parse("roll=3").unwrap();
        let cfg = PlannerConfig::parse("roll=3,routes=1").unwrap();
        let mut scratch = PlannerScratch::default();
        scratch.remaining.extend([2, 1, 3]);
        let mut blocks = [0; 2];
        let mut scarce = [0; 2];
        let mut loss = [0.0; 2];
        let mut changed = 0;
        for seed in 1..=96 {
            let board = Board::generate_procedural(16, 17, seed);
            let kind = (seed % 12) as u8;
            let mut st = GameState::new_duel(board, &[kind, kind], &[1, 2], seed);
            for (m, (x, y)) in st.mechs.iter_mut().zip([(7, 5), (8, 5), (6, 10), (9, 11)]) {
                m.pos = Coord::new(x, y);
                *st.board.get_mut(m.pos) = Default::default();
            }
            let focus = select_lance_focus_target_los(&st.board, &st.mechs, 0);
            let allies = route_options(&cfg, &st.board, &st.mechs, 0, focus, &mut scratch);
            let free = assignment_value(&allies, &mut vec![]);
            let picks = [&old, &cfg].map(|policy| {
                choose_planned_move(policy, &st.board, &st.mechs, 0, focus, &mut scratch)
            });
            changed += usize::from(picks[0].dest != picks[1].dest);
            for (i, mv) in picks.iter().enumerate() {
                let gap = free - assignment_value(&allies, &mut vec![mv.dest]);
                assert!(gap.is_finite() && gap >= 0.0);
                blocks[i] += usize::from(gap > 0.001);
                scarce[i] += usize::from(gap >= 2.0);
                loss[i] += gap;
            }
        }
        println!("96 adjacent 2v2 decisions [baseline, routes]: changed={changed} blocks={blocks:?} gaps>=2={scarce:?} total_loss={loss:?}");
        assert!(changed > 0 && blocks[0] > 0);
    }
}

#[cfg(test)]
mod lance_tests {
    use super::*;
    use crate::mech::EngineType;

    fn shot(t_idx: usize, damage: f32) -> FireOpt {
        FireOpt { t_idx, edmg: damage, mask: 1, heat: 0, twist: 0, cap: 13,
                  dscore: damage, arc: Arc::Front, hcost: 0.0 }
    }

    fn target(id: u8) -> Mech {
        let mut m = Mech::from_template(id, 1, 0);
        m.engine_type = EngineType::Standard;
        m.armor[LOC_CT] = 20;
        m.internal[LOC_CT] = 10;
        m
    }

    #[test]
    fn lance_fire_requires_opt_in_and_teammates() {
        let cfg = PlannerConfig::parse("roll=3,lance_fire=1").unwrap();
        let old = PlannerConfig::parse("roll=3").unwrap();
        let mut units = [target(0), target(1)];
        assert!(!use_lance_fire(&old, &units, 1));
        assert!(use_lance_fire(&cfg, &units, 1));
        units[0].team = 0;
        assert!(!use_lance_fire(&cfg, &units, 1));
    }

    #[test]
    fn armor_faces_are_separate_but_share_structure() {
        assert_eq!(pressure(10.0, 10.0, 10, 10, 10), 2.0 / 3.0);
        assert_eq!(pressure(15.0, 15.0, 10, 10, 10), 1.0);
        assert_eq!(pressure(0.0, 10.0, 20, 0, 10), 1.0);
    }

    #[test]
    fn flexible_shooter_redirects_only_after_saturation() {
        let cfg = PlannerConfig::parse("roll=3,lance_fire=1").unwrap();
        let mut mechs = [target(0), target(1)];
        let fixed = vec![shot(0, 15.0)];
        let flexible = vec![shot(0, 18.0), shot(1, 9.0)];
        let opts = [flexible.clone(), fixed.clone(), vec![]];
        let plan = lance_plan(&mechs, &opts, &cfg);
        assert_eq!(plan.choice, [Some(0), Some(0), None, None]);
        mechs[0].armor[LOC_CT] = 0;
        mechs[0].internal[LOC_CT] = 1;
        let plan = lance_plan(&mechs, &opts, &cfg);
        assert_eq!(plan.choice, [Some(1), Some(0), None, None]);
        let reversed = lance_plan(&mechs, &[fixed, flexible], &cfg);
        assert_eq!(reversed.choice, [Some(0), Some(1), None, None]);
        assert_eq!(plan.exchange, reversed.exchange);
    }

    #[test]
    fn excess_damage_earns_no_second_elimination_bonus() {
        let mut t = target(0);
        t.armor[LOC_CT] = 0;
        t.internal[LOC_CT] = 1;
        let first = group_value(&t, [shot(0, 20.0)].into_iter(), &W_DEFAULT);
        let both = group_value(&t, [shot(0, 20.0); 2].into_iter(), &W_DEFAULT);
        assert_eq!(first, both);
    }
}
