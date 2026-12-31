// As `queen_cached.rs`, with weights for enemies that still move this turn.
// Two-ply movement and fire planning with switchable parts and tunable weights `w`. The default configuration plays
// as `queen_bot.rs`.
// share: an enemy's fire is split across our units. plan_allies: unmoved allies are placed at their one-ply best move
// first.
// routes: discount moves that take a hex an ally needs. threats: answer the 1 or 2 most dangerous unmoved enemies.
// order: which unit moves next.
// fire_coord, lance_fire: joint target assignment. heat_plan: choose
// end-of-turn heat per unit.

use bot_sim::bot::{
    best_salvo_vs_target_precomputed, expected_unmoved_posture, has_ready_lrm, preferred_range,
    LosCache,
};
use bot_sim::combat::{
    find_indirect_spotter_mod, kick_to_hit, leg_hit_frac, melee_to_hit,
    prob_2d6, torso_hit_fracs, weapon_to_hit_precomputed, WeaponDeclaration,
};
use bot_sim::hex::{Board, Coord};
use bot_sim::los::{hit_arc, Arc, LosResult};
use bot_sim::mech::{Mech, MoveMode, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_LA, LOC_LL, LOC_LT, LOC_RA, LOC_RL, LOC_RT, MAX_WEAPONS};
use bot_sim::movement::{enumerate_moves, MoveCandidate, MoveScratch};
use bot_sim::queen_bot::{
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
/// Multiplies the expected loss from a failed MASC or supercharger.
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
// Weights for enemies that still move this turn (1.0 = as any other enemy).
pub const W_OUT_UNMOVED: usize = 38;
pub const W_RSHOT_UNMOVED: usize = 39;
pub const W_IN_UNMOVED: usize = 40;
pub const NW: usize = 41;

pub const W_DEFAULT: [f32; NW] = [
    1.30, 1.08, 0.25, 0.40, 0.22, 5.5, 1.2, 1.2, 0.30, 1.35, 1.3, 2.3, 0.55, 0.65, 1.8, 5.0, 4.5, 2.5,
    1.0, 3.5, 0.14, 1.0, 1.0, 0.55, 0.65, 0.25, 13.0, 15.0, 17.0, 1.0, 1.2, 0.4, 12.0, 15.0, 4.0,
    1.0, 15.0, 1.0, 1.0, 1.0, 1.0,
];

pub const W_NAMES: [&str; NW] = [
    "out", "in", "focus", "health", "arc", "rear_shot", "coh", "coh_far", "range_los", "range_nolos",
    "woods1", "woods2", "elev", "tmm", "water", "rear_exp", "prone", "run_water", "masc", "risky",
    "mheat", "psr20", "kill", "f_focus", "f_health", "f_arc", "cap", "cap_low", "cap_low_na",
    "share_beta", "hc_hit", "hc_mp", "hc_shut", "hc_ammo", "e_focus_dist", "roll", "roll_kill", "roll_taken",
    "out_unmoved", "rshot_unmoved", "in_unmoved",
];

pub struct PlannerConfig {
    pub(super) memo:std::cell::RefCell<Memo>,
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
    pub heat_plan: bool,
    /// One-turn rollout over the top `roll_k` two-ply candidates (0 = off).
    pub roll_k: usize,
    /// Most later movers re-planned inside a rollout.
    pub roll_n: usize,
}

impl Default for PlannerConfig {
    fn default() -> Self {
        Self {
            memo:Default::default(),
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

// Armed only around the root ranking of an explicitly traced quick menu.
pub type RankLog = (Vec<(f32, usize)>, Vec<(f32, usize)>, Option<usize>);
thread_local! {
    pub static RANK_LOG: std::cell::RefCell<Option<RankLog>> = const { std::cell::RefCell::new(None) };
}

pub struct PlannerScratch {
    pub(super) pairs: PairTable,
    #[cfg(test)] pub reply_proof: Vec<(usize,f32)>,
    pub requested:Vec<usize>,
    pub rank_only:bool,
    pub ids:Vec<usize>,
    pub values:Vec<(usize,f32)>,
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
    /// The best move that a failed booster would leave, if a boosted move is in the menu.
    pub plain: Option<usize>,
    /// Units still to move after the current one, in expected order; rollouts only.
    pub remaining: Vec<usize>,
    pub roll_mechs: Vec<Mech>,
}

/// The large buffers of a search that has ended, for the next one on this thread. What they hold has no effect: a menu is made
/// anew in them, and the caches of lines are reset before every use.
type Buffers = ([MoveScratch; 3], [LosCache; 3]);
thread_local! { static FREE: std::cell::RefCell<Vec<Buffers>> = const { std::cell::RefCell::new(vec![]) }; }

impl Drop for PlannerScratch {
    fn drop(&mut self) {
        use std::mem::take;
        let kept = ([take(&mut self.self_move), take(&mut self.enemy_move), take(&mut self.aux_move)],
            [take(&mut self.los_cache), take(&mut self.enemy_los_cache), take(&mut self.aux_los_cache)]);
        let _ = FREE.try_with(|f| f.borrow_mut().push(kept));
    }
}

impl Default for PlannerScratch {
    fn default() -> Self {
        let ([self_move, enemy_move, aux_move], [los_cache, enemy_los_cache, aux_los_cache]) =
            FREE.with(|f| f.borrow_mut().pop()).unwrap_or_default();
        Self {
            #[cfg(test)] reply_proof:vec![],
            pairs: PairTable::default(),
            plain: None, requested: vec![], rank_only:false, ids:vec![], values:vec![],
            self_move, enemy_move, aux_move,
            self_cands: Vec::with_capacity(512),
            enemy_cands: Vec::with_capacity(512),
            aux_cands: Vec::with_capacity(512),
            los_cache, enemy_los_cache, aux_los_cache,
            vacated_mechs: Vec::with_capacity(8),
            eval_mechs: Vec::with_capacity(8),
            scored: Vec::with_capacity(512),
            e_scored: Vec::with_capacity(512),
            remaining: Vec::with_capacity(16),
            roll_mechs: Vec::with_capacity(16),
        }
    }
}

const MAXU: usize = bot_sim::mech::MOST_UNITS;

/// `other[e]` = enemy `e`'s best salvo summed over our other units.
#[derive(Clone, Copy)]
struct ShareCtx {
    other: [f32; MAXU],
}

#[inline]
fn set_hyp(h: &mut Mech, c: &MoveCandidate) {
    bot_sim::bldhit6::put(h, (c.dest, c.x6().stand));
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
        boost: 0, x6: bot_sim::x6::MoveX6 { stand: m.x6().stand, ..Default::default() },
    }
}

// One table per active worker, borrowed from this decision's FastStore. Only the
// initial, unmodified ranking uses it. The board, rules and model board are fixed
// during movement. Intern the complete two original units (including equipment)
// by equality, not by a hash. The enemy posture is derived from its original,
// and set_hyp changes the pose fields below, including the floor. Other units affect this
// exchange only via focus, spotting and ECM. Keep share, direct, ally projections
// and reply overrides on the full path. Movement risks and team sums stay outside.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PairKey {
    actor: u16, enemy: u16, dest: Coord, stand: u8, facing: u8, mode: u8, hexes: u8, heat: u8, prone: bool,
    focus: bool, spot_out: Option<i32>, spot_in: Option<i32>, ecm_out: u32, ecm_in: u32,
}

#[derive(Clone, Copy, Default)]
struct Exchange {
    shot: f32, physical: f32, rear: f32, raw: f32, weighted: f32, kick: Option<f32>,
    exposed: bool, can_hit: bool,
}

#[cfg(feature = "check_hits")]
impl Exchange {
    fn bits(self) -> ([u32; 5], Option<u32>, bool, bool) {
        ([self.shot, self.physical, self.rear, self.raw, self.weighted].map(f32::to_bits),
         self.kick.map(f32::to_bits), self.exposed, self.can_hit)
    }
}

#[derive(Default)]
pub(super) struct PairTable {
    slots: Vec<Option<(PairKey, Exchange)>>,
    states: Vec<Mech>,
    ids: Vec<u16>,
    weights: Vec<u32>,
    board: Option<Board>,
    /// By both hexes, both postures, and where in its hex each stands.
    lines: Vec<Option<((Coord, Coord, bool, bool, u8, u8), [LosResult; 2])>>,
}

impl PairTable {
    const LINE_BITS: u32 = 14;
    const BITS: u32 = 15;
    const MAX_STATES: usize = 256;
    const MAX_HEXES: usize = 4096;

    pub(super) fn prepare(&mut self, board: &Board, units: &[Mech], cfg: &PlannerConfig) {
        self.ids.clear();
        if board.hexes.len() > Self::MAX_HEXES || units.len() > MAXU || cfg.plan_allies || cfg.share
            || bot_sim::direct::mask() != 0 { return; }
        // Normally equal across all playouts. Do not assume that a future
        // movement effect leaves the terrain (including smoke) unchanged.
        if !self.board.as_ref().is_some_and(|b| b.width == board.width && b.height == board.height
            && b.switches == board.switches && b.hexes == board.hexes && b.structures_of() == board.structures_of()) {
            self.board = Some(board.clone());
            self.lines.resize(1 << Self::LINE_BITS, None);
            self.lines.fill(None);
            self.slots.fill(None);
        }
        // Bound both stores even in long or unusually large searches.
        if self.states.len() + units.len() > Self::MAX_STATES || self.weights != cfg.w.map(f32::to_bits) {
            self.states.clear();
            self.slots.fill(None);
            self.weights = cfg.w.map(f32::to_bits).to_vec();
        }
        self.slots.resize(1 << Self::BITS, None);
        for m in units {
            let k = self.states.iter().rposition(|u| u == m).unwrap_or_else(|| {
                self.states.push(*m);
                self.states.len() - 1
            });
            self.ids.push(k as u16);
        }
    }

    // compute_los reads just the two coordinates, postures and terrain.
    // Direction matters for partial cover and for a divided line.
    #[inline]
    fn sight(&mut self, board: &Board, a: &Mech, b: &Mech) -> (LosResult, LosResult) {
        let (up, over) = if board.has_bld() { (bot_sim::bld6::place(a).1, bot_sim::bld6::place(b).1) } else { (0, 0) };
        let key = (a.pos, b.pos, a.prone, b.prone, up, over);
        let h = a.pos.x as u16 as u64 | (a.pos.y as u16 as u64) << 16
            | (b.pos.x as u16 as u64) << 32 | (b.pos.y as u16 as u64) << 48;
        let h = h ^ (u64::from(up) | u64::from(over) << 3) << 10;
        let i = (h.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (64 - Self::LINE_BITS)) as usize;
        let calc = || [bot_sim::los::unit_los(board, a, b), bot_sim::los::unit_los(board, b, a)];
        if let Some((old, answer)) = self.lines[i] {
            if old == key {
                #[cfg(feature = "check_hits")]
                assert_eq!(answer, calc());
                return (answer[0], answer[1]);
            }
        }
        let answer = calc();
        self.lines[i] = Some((key, answer));
        (answer[0], answer[1])
    }

    #[inline]
    fn place(actor: u16, enemy: u16, dest: Coord, facing: u8, mode: u8, hexes: u8, heat: u8, prone: bool) -> usize {
        let h = u64::from(actor) | u64::from(enemy) << 16
            | (dest.x as u16 as u64) << 32 | (dest.y as u16 as u64) << 48;
        let pose = u64::from(facing) | u64::from(mode) << 8 | u64::from(hexes) << 16
            | u64::from(heat) << 24 | u64::from(prone) << 32;
        ((h ^ pose.wrapping_mul(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0xd6e8_feb8_6659_fd93) >> (64 - Self::BITS)) as usize
    }

    /// Has the memory bring the slots of the candidate that comes next: the table is larger than the near caches, and waiting for a
    /// slot was a twentieth of a move. No effect on what is read.
    #[inline]
    fn expect(&self, mech_idx: usize, c: &MoveCandidate, enemies: &[Enemy]) {
        #[cfg(target_arch = "x86_64")]
        for e in enemies {
            let i = Self::place(self.ids[mech_idx], self.ids[e.index], c.dest, c.facing, c.mode as u8, c.hexes_moved, c.heat, c.end_prone);
            if let Some(slot) = self.slots.get(i) {
                use std::arch::x86_64::{_mm_prefetch, _MM_HINT_T0};
                unsafe { _mm_prefetch::<_MM_HINT_T0>(std::ptr::from_ref(slot).cast()) };
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        let _ = (mech_idx, c, enemies);
    }

    #[inline]
    fn score(&mut self, key: PairKey, calc: impl FnOnce() -> Exchange) -> Exchange {
        let i = Self::place(key.actor, key.enemy, key.dest, key.facing, key.mode, key.hexes, key.heat, key.prone);
        let slot = &mut self.slots[i];
        if let Some((old, answer)) = *slot {
            if old == key {
                #[cfg(feature = "check_hits")]
                assert_eq!(answer.bits(), calc().bits(), "movement exchange");
                return answer;
            }
        }
        let answer = calc();
        *slot = Some((key, answer));
        answer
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
    forecast: &Forecast<impl Fn(&Mech, &Mech) -> bot_sim::ecm6::EcmFlags>,
    share: Option<&ShareCtx>,
    mut pairs: Option<&mut PairTable>,
) -> f32 {
    let fields = |a: &Mech, b: &Mech| {
        let flags = (forecast.fields)(a, b);
        #[cfg(feature = "check_hits")]
        assert_eq!(flags, bot_sim::ecm6::pair(board, mechs, a, b));
        flags
    };
    let w = &cfg.w;
    let pref_r = forecast.range.unwrap_or_else(|| preferred_range(hyp));
    #[cfg(feature = "check_hits")]
    assert_eq!(pref_r.to_bits(), preferred_range(hyp).to_bits());
    #[cfg(feature = "check_hits")]
    assert_eq!(forecast.indirect, has_ready_lrm(hyp));
    let dest_hex = bot_sim::bldbridge6::underfoot(board, hyp);

    let mut best_out_score = 0.0f32;
    let mut best_out_phys = 0.0f32;
    let mut total_in_dmg_raw = 0.0f32;
    let mut total_in_dmg_weighted = 0.0f32;
    let mut min_dist = 999i32;
    let mut focus_dist = 999i32;
    let mut rear_exposed = false;
    let mut any_los = false;
    let mut rear_shot_bonus = 0.0f32;
    // `bot_sim::direct`: the damage that may add up to 20 points on this unit, and the chance that an enemy volley kills it.
    let mut twenty = bot_sim::direct::Twenty::taken();
    let mut kill_taken = 0.0f32;

    let alive_enemies = forecast.enemies.len();
    for projected in &forecast.enemies {
        let e_idx = projected.index;
        let ov = ovr.iter().find(|(oid, _)| *oid == e_idx);
        let is_overridden = ov.is_some();
        let unmoved = !is_overridden && projected.unmoved;
        let enemy = ov.map_or(&projected.unit, |(_, unit)| unit);

        let dist = hyp.pos.distance(enemy.pos);
        if dist < min_dist {
            min_dist = dist;
        }
        let is_focus = focus_target == Some(e_idx);
        if is_focus {
            focus_dist = dist;
        }

        let (los_out, los_in) = if let Some(table) = pairs.as_deref_mut() {
            table.sight(board, hyp, enemy)
        } else if is_overridden {
            (
                bot_sim::los::unit_los(board, hyp, enemy),
                bot_sim::los::unit_los(board, enemy, hyp),
            )
        } else {
            (
                los_cache.unit_out(board, hyp, e_idx, enemy),
                los_cache.unit_in(board, hyp, e_idx, enemy),
            )
        };

        let spot_out = if !los_out.has_los && forecast.indirect {
            if is_overridden {
                let mut bm: Option<i32> = None;
                for (i, m) in mechs.iter().enumerate() {
                    if i == mech_idx || !m.alive || m.team != hyp.team || m.shutdown || m.pilot_unconscious {
                        continue;
                    }
                    if bot_sim::los::unit_los(board, m, enemy).has_los {
                        let sm = m.spotter_move_mod();
                        bm = Some(bm.map_or(sm, |b| b.min(sm)));
                    }
                }
                bm
            } else {
                projected.spot
            }
        } else {
            None
        };
        let e_under_ecm = fields(hyp, enemy);
        let spot_in = if !los_in.has_los && ov.map_or(projected.indirect, |(_, unit)| has_ready_lrm(unit)) {
            los_cache.spotter_mod_with(board, mechs, enemy.team, e_idx, bot_sim::bld6::place(hyp), hyp.prone, |i| {
                forecast.enemies.iter().find(|e| e.index == i).unwrap().unit.spotter_move_mod()
            })
        } else {
            None
        };
        let att_under_ecm = fields(enemy, hyp);
        // A kick follows the incoming volley in both sums. Keep it separate
        // so a hit and a miss round at exactly the same points.
        let mut calculate = || {
            let mut value = Exchange::default();
            let cap = cfg.caps_for(enemy, hyp);
            let (edmg, out_mask, _, out_twist) =
                memoized(cfg,board, hyp, enemy, cap, los_out, spot_out, e_under_ecm);
            if edmg > 0.0 {
                value.can_hit = true;
                let focus_mult = (if is_focus && alive_enemies > 1 { 1.0 + w[W_FOCUS] } else { 1.0 })
                    + (1.0 - enemy.health_frac()) * w[W_HEALTH];
                let tgt_arc = hit_arc(enemy.pos, enemy.facing, hyp.pos);
                let arc_off_mult = arc_vulnerability_mult(enemy, tgt_arc);
                let mut kill_bonus = bot_sim::direct::kill_given(board, mechs, mech_idx, hyp, e_idx, enemy, out_mask, out_twist)
                    .unwrap_or_else(|| expected_kill_bonus(enemy, tgt_arc, edmg)) * w[W_KILL];
                if twenty.is_some() {
                    kill_bonus += bot_sim::direct::knock_down(board, mechs, hyp, enemy, out_mask, out_twist, los_out, spot_out, e_under_ecm);
                }
                value.shot = (edmg * focus_mult * ((1.0 - w[W_ARC]) + w[W_ARC] * arc_off_mult) + kill_bonus)
                    * if unmoved { w[W_OUT_UNMOVED] } else { 1.0 };
                if tgt_arc == Arc::Rear {
                    value.rear = w[W_REAR_SHOT] * if unmoved { w[W_RSHOT_UNMOVED] } else { 1.0 };
                }
            }

            if dist == 1 && !hyp.prone {
                if let Some(ktn) = kick_to_hit(board, hyp, enemy) {
                    let kv = prob_2d6(ktn) * (hyp.kick_damage() as f32 + if !enemy.prone { 3.0 } else { 0.0 });
                    if kv > value.physical {
                        value.physical = kv;
                    }
                }
                for arm in 0..3 {
                    if let Some(mtn) = melee_to_hit(board, hyp, enemy, arm, 0) {
                        let falls = arm == bot_sim::mech::HELD && !enemy.prone;
                        let mv = prob_2d6(mtn) * (hyp.melee_damage(arm) as f32 + if falls { 3.0 } else { 0.0 });
                        if mv > value.physical {
                            value.physical = mv;
                        }
                    }
                }
            }

            let (idmg, in_mask, _, in_twist) =
                memoized(cfg,board, enemy, hyp, 13, los_in, spot_in, att_under_ecm);
            if let Some(sum) = twenty.as_mut() {
                sum.volley(board, enemy, hyp, in_mask, 0, in_twist, los_in, spot_in, att_under_ecm);
            }
            kill_taken = bot_sim::direct::kill_taken(kill_taken, board, mechs, e_idx, enemy, mech_idx, hyp, in_mask, in_twist);
            let our_arc = hit_arc(hyp.pos, hyp.facing, enemy.pos);
            if our_arc == Arc::Rear && dist <= 12 && los_in.has_los {
                value.exposed = true;
            }
            let vuln = arc_vulnerability_mult(hyp, our_arc);
            let share_mult = match share {
                Some(sc) if e_idx < MAXU && idmg > 0.0 => {
                    let p = idmg / (idmg + sc.other[e_idx]);
                    w[W_SHARE_BETA] + (1.0 - w[W_SHARE_BETA]) * p
                }
                _ => 1.0,
            };
            value.raw = idmg;
            value.weighted = idmg * vuln * share_mult * if unmoved { w[W_IN_UNMOVED] } else { 1.0 };
            if dist == 1 && !enemy.prone {
                if let Some(ktn) = kick_to_hit(board, enemy, hyp) {
                    value.kick = Some(prob_2d6(ktn) * (enemy.kick_damage() as f32 + 2.0));
                }
            }
            value
        };
        let value = if let Some(table) = pairs.as_deref_mut() {
            table.score(PairKey {
                actor: table.ids[mech_idx], enemy: table.ids[e_idx], dest: hyp.pos, stand: hyp.x6().stand,
                facing: hyp.facing, mode: hyp.move_mode as u8, hexes: hyp.hexes_moved,
                heat: hyp.movement_heat, prone: hyp.prone, focus: is_focus && alive_enemies > 1,
                spot_out, spot_in, ecm_out: e_under_ecm.0, ecm_in: att_under_ecm.0,
            }, calculate)
        } else {
            calculate()
        };
        any_los |= value.can_hit;
        rear_exposed |= value.exposed;
        if value.shot > best_out_score { best_out_score = value.shot; }
        if value.physical > best_out_phys { best_out_phys = value.physical; }
        rear_shot_bonus = rear_shot_bonus.max(value.rear);
        total_in_dmg_raw += value.raw;
        total_in_dmg_weighted += value.weighted;
        if let Some(kd) = value.kick {
            total_in_dmg_raw += kd;
            total_in_dmg_weighted += kd * 1.1;
        }
    }

    best_out_score += bot_sim::artillery_plan::pose(board, mechs, mech_idx, hyp, ovr);
    let psr_20_penalty = if let Some(sum) = &twenty {
        bot_sim::direct::fall_from_twenty(board, mechs, hyp, sum) * w[W_PSR20]
    } else if !hyp.prone && total_in_dmg_raw >= 15.0 {
        let p_20 = ((total_in_dmg_raw - 14.0) / 10.0).clamp(0.0, 1.0);
        let p_fail = 1.0 - prob_2d6((hyp.piloting as i32) + bot_sim::combat::psr_forecast_at(board, mechs, hyp) + 1);
        p_20 * p_fail * ((hyp.fall_damage() as f32) + bot_sim::terrain6::slide_loss(board, hyp) + 6.0) * w[W_PSR20]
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
    let (best_out_score, best_out_phys, cd_loss) = match bot_sim::charge_dfa::attack_value(board, mechs, mech_idx, cand) {
        Some((g, l)) if bot_sim::attack_rules::on(bot_sim::attack_rules::BOTS_WEIGH_CHARGES) => (0.0, g, l),
        _ => (best_out_score, best_out_phys, 0.0),
    };
    let cd_danger = if bot_sim::attack_rules::on(bot_sim::attack_rules::BOTS_WEIGH_CHARGES) { bot_sim::charge_dfa::charged_danger(board, mechs, mech_idx, hyp) } else { 0.0 };
    let mut score = (best_out_score + best_out_phys) * w[W_OUT] - (total_in_dmg_weighted + cd_loss + cd_danger) * w[W_IN] - psr_20_penalty
        + rear_shot_bonus
        + cohesion_bonus;
    let s_a = score;

    let ref_dist = if focus_dist < 999 && focus_dist <= min_dist + (w[W_E_FOCUS_DIST].round() as i32) {
        focus_dist
    } else {
        min_dist
    };
    if ref_dist < 999 {
        let range_err = ((ref_dist as f32) - pref_r).abs();
        score -= range_err * if any_los { w[W_RANGE_LOS] } else { w[W_RANGE_NOLOS] };
    }

    let s_b = score;
    if dest_hex.shelter(hyp.prone) == 1 {
        score += w[W_WOODS1];
    } else if dest_hex.shelter(hyp.prone) >= 2 {
        score += w[W_WOODS2];
    }
    let s_c = score;
    score += (dest_hex.elevation as f32) * w[W_ELEV];
    let s_d = score;
    score += (cand.tmm() as f32) * w[W_TMM];
    let s_e = score;

    if hyp.heat >= 6 && dest_hex.water >= 1 && hyp.leg_heat_sinks > 0 {
        score += w[W_WATER];
    }
    if rear_exposed {
        score -= w[W_REAR_EXP];
    }
    if cand.end_prone {
        score -= w[W_PRONE];
    }
    let fall_risk = bot_sim::fall_risk::charge(board, mechs, mech_idx, cand, w[W_IN], w[W_RUN_WATER]);
    if let Some(risk) = fall_risk {
        score -= risk;
    } else if bot_sim::game_rules::on(bot_sim::game_rules::PATHS) {
        // Every piloting roll the path requires, at the run-into-water weight
        score -= w[W_RUN_WATER] * f32::from(bot_sim::move_paths::path_psrs(board, &mechs[mech_idx], cand) + bot_sim::ground::price(board, &mechs[mech_idx], cand));
    } else if cand.mode == MoveMode::Run && cand.entered_water {
        score -= w[W_RUN_WATER];
    }
    score -= w[W_IN] * bot_sim::bldmove6::price(board, mechs, &mechs[mech_idx], hyp, cand);
    if fall_risk.is_none() && cand.mode == MoveMode::Run && (hyp.gyro_hits > 0 || hyp.legs_forcing_running_psr() > 0) {
        score -= w[W_RISKY];
    }
    if fall_risk.is_none() && cand.mode == MoveMode::Jump && (hyp.gyro_hits > 0 || hyp.legs_forcing_landing_psr() > 0) {
        score -= w[W_RISKY];
    }
    if bot_sim::c3net6::linked(hyp) {
        score += bot_sim::c3net6::eye_value(board, mechs, mech_idx, hyp);
    }
    let s_f = score;
    score -= (cand.heat as f32) * w[W_MHEAT];
    // Core pp.83, 114: chance of being pushed off the map times the unit's worth.
    if bot_sim::move_rules::on(bot_sim::move_rules::PUSH_DANGER) {
        score -= w[W_IN] * bot_sim::displace::remaining_points(hyp) * bot_sim::displace::push_off_danger(board, mechs, mech_idx, hyp);
    }
    if kill_taken > 0.0 {
        score -= w[W_IN] * bot_sim::displace::remaining_points(hyp) * kill_taken;
    }
    // Records the terms of the first RECORD_CALLS calls (see vote_weighted::terms).
    if RECORD_CALLS.with(|r| r.get()) > 0 {
        let re = if rear_exposed { -w[W_REAR_EXP] } else { 0.0 };
        RECORDED_TERMS.with(|v| v.borrow_mut().push([(best_out_score + best_out_phys) * w[W_OUT], -total_in_dmg_weighted * w[W_IN],
            -psr_20_penalty, rear_shot_bonus, cohesion_bonus, s_b - s_a, s_c - s_b, s_d - s_c, s_e - s_d, re, s_f - s_e - re,
            score - s_f, score]));
        RECORD_CALLS.with(|r| r.set(r.get() - 1));
    }
    score
}
bot_sim::thread_number! {
    pub static RECORD_CALLS: u8 = 0;
}
thread_local! {
    pub static RECORDED_TERMS: std::cell::RefCell<Vec<[f32; 13]>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// Names of the recorded evaluate_move terms (they sum to the score).
pub const TERM_NAMES: [&str; 13] = ["out", "in", "psr", "rear_shot", "coh", "range", "woods", "elev", "tmm", "rear_exp", "misc", "mheat", "total"];

/// All candidate destinations see the same roster. Keep the enemy copies and
/// equipment checks here. A simulated reply overrides just that enemy's pose.
struct Forecast<F> {
    fields: F,
    enemies: Vec<Enemy>,
    range: Option<f32>,
    indirect: bool,
}

struct Enemy {
    index: usize,
    unit: Mech,
    unmoved: bool,
    spot: Option<i32>,
    indirect: bool,
}

fn movement_forecast<'a>(board: &'a Board, mechs: &'a [Mech], mech_idx: usize)
    -> Forecast<impl Fn(&Mech, &Mech) -> bot_sim::ecm6::EcmFlags + 'a>
{
    let me = &mechs[mech_idx];
    let indirect = has_ready_lrm(me);
    let mut enemies = Vec::with_capacity(mechs.len());
    for (index, m) in mechs.iter().enumerate() {
        if m.alive && m.team != me.team {
            let unit = expected_unmoved_posture(m);
            enemies.push(Enemy {
                index,
                unit,
                unmoved: !m.moved_this_turn && !m.is_immobile(),
                spot: if indirect && index < MAXU {
                    find_indirect_spotter_mod(board, mechs, mech_idx, index)
                } else { None },
                indirect: has_ready_lrm(&unit),
            });
        }
    }
    Forecast {
        fields: bot_sim::ecm6::movement(board, mechs),
        enemies,
        range: bot_sim::bot::fixed_preferred_range(me),
        indirect,
    }
}

fn compute_share_ctx(board: &Board, mechs: &[Mech], mech_idx: usize, enemies: &[Enemy]) -> ShareCtx {
    let team = mechs[mech_idx].team;
    let mut sc = ShareCtx { other: [0.0; MAXU] };
    for projected in enemies.iter().filter(|e| e.index < MAXU) {
        let e_idx = projected.index;
        let e = &projected.unit;
        let mut tot = 0.0f32;
        for (a_idx, a) in mechs.iter().enumerate() {
            if a_idx == mech_idx || !a.alive || a.team != team {
                continue;
            }
            let los = bot_sim::los::unit_los(board, &e, a);
            if !los.has_los {
                continue;
            }
            let ecm = bot_sim::ecm6::pair(board, mechs, e, a);
            let (d, _, _, _) = best_salvo_vs_target_precomputed(board, e, a, 13, los, None, ecm);
            tot += d;
        }
        sc.other[e_idx] = tot;
    }
    sc
}

/// `boosters::weigh` in the planner's points.
fn weigh(cfg: &PlannerConfig, m: &Mech, cands: &[MoveCandidate], scored: &mut [(f32, usize)]) {
    bot_sim::boosters::weigh(m, cands, scored, None, f64::from(cfg.w[W_IN] * cfg.w[W_MASC]), |v| v as f32);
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
    fresh_moves(board, mechs, j, mv, cands);
    if cands.is_empty() {
        return stationary(&mechs[j]);
    }
    lc.reset(board, mechs.len());
    let forecast = movement_forecast(board, mechs, j);
    let mut hyp = mechs[j];
    let boosted = cands.iter().any(|c| c.boost != 0);
    let mut scored = vec![];
    let mut best = (f32::NEG_INFINITY, 0usize);
    for (i, c) in cands.iter().enumerate() {
        set_hyp(&mut hyp, c);
        let s = evaluate_move(cfg, board, mechs, j, &hyp, c, focus, &[], lc, &forecast, None, None);
        if boosted {
            scored.push((s, i));
        } else if s > best.0 {
            best = (s, i);
        }
    }
    weigh(cfg, &mechs[j], cands, &mut scored);
    for x in scored {
        if x.0 > best.0 {
            best = x;
        }
    }
    cands[best.1]
}

/// Expected value of one turn after `mechs[mech_idx]` takes `cand`: up to `roll_n` later movers re-plan with the
/// one-ply policy, then every unit fires.
#[allow(clippy::too_many_arguments)]
fn rollout_value(
    project_only:bool,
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
    if project_only{return 0.}
    // Secondary fire is chosen at declaration.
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
        // The same run with another device
        if cands[idx].boost != 0 && out.iter().any(|&j| cands[j].same_end(&cands[idx])) {
            continue;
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
    if scratch.self_cands.is_empty(){
    fresh_moves(board, mechs, mech_idx, &mut scratch.self_move, &mut scratch.self_cands);
    }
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
    let forecast = movement_forecast(board, emechs, mech_idx);
    let share_ctx = if cfg.share { Some(compute_share_ctx(board, emechs, mech_idx, &forecast.enemies)) } else { None };
    let share = share_ctx.as_ref();

    let mut hyp = *me;

    scratch.scored.clear();
    for (i,c) in scratch.self_cands.iter().enumerate(){
        if scratch.rank_only && crate::ponder::cancelled() { return scratch.self_cands[0]; }
        if !scratch.requested.is_empty() && !scratch.requested.contains(&i) {continue}

        if !scratch.pairs.ids.is_empty() && scratch.requested.is_empty() {
            if let Some(next) = scratch.self_cands.get(i + 1) { scratch.pairs.expect(mech_idx, next, &forecast.enemies); }
        }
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
            &forecast,
            share,
            (!scratch.pairs.ids.is_empty()).then_some(&mut scratch.pairs),
        );
        scratch.scored.push((s, i));
    }
    scratch.plain = None;
    if scratch.requested.is_empty() && scratch.self_cands.iter().any(|c| c.boost != 0) {
        weigh(cfg, me, &scratch.self_cands, &mut scratch.scored);
        scratch.plain = scratch.scored.iter().filter(|x| bot_sim::boosters::after_failure(me, &scratch.self_cands[x.1]))
            .max_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1);
    }
    if bot_sim::direct::on(bot_sim::direct::KILL24) {
        // The best 24 once more, with the calculated chance of a kill each way in place of the bonus for a likely one.
        let mut best: Vec<usize> = (0..scratch.scored.len()).collect();
        best.sort_by(|&a, &b| scratch.scored[b].0.total_cmp(&scratch.scored[a].0));
        for &k in best.iter().take(24) {
            let c = scratch.self_cands[scratch.scored[k].1];
            set_hyp(&mut hyp, &c);
            let plain = evaluate_move(cfg, board, emechs, mech_idx, &hyp, &c, focus_target, &[], &mut scratch.los_cache, &forecast, share, None);
            let exact = {
                let _now = bot_sim::direct::kills_now();
                evaluate_move(cfg, board, emechs, mech_idx, &hyp, &c, focus_target, &[], &mut scratch.los_cache, &forecast, share, None)
            };
            scratch.scored[k].0 += exact - plain;
        }
    }
    scratch
        .scored
        .sort_unstable_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut shortlist = Vec::with_capacity(cfg.top_k);

    if scratch.requested.is_empty(){
        diverse_shortlist(&scratch.scored, &scratch.self_cands, cfg.top_k, &mut shortlist);
        shortlist.extend(scratch.plain.filter(|p| !shortlist.contains(p)));
    }else{
        shortlist.extend_from_slice(&scratch.requested)
    }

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
        drop(forecast);
        return finish_with_rollouts(cfg, board, mechs, mech_idx, focus_target, None, &shortlist, scratch);
    }
    let n_thr = if cfg.threats >= 2 && threats[1].1 != usize::MAX { 2 } else { 1 };

    // Enemy replies, one shortlist per threat.
    scratch.vacated_mechs.clear();
    scratch.vacated_mechs.extend_from_slice(mechs);

    if scratch.requested.is_empty() {
        scratch.vacated_mechs[mech_idx].alive=false;
    } else {
        assert_eq!(scratch.requested.len(),1);
        let actor=&mut scratch.vacated_mechs[mech_idx];
        set_hyp(actor,&scratch.self_cands[scratch.requested[0]]);
        actor.moved_this_turn=true;
    }

    struct ThreatPlan {
        e_idx: usize,
        cands: Vec<MoveCandidate>,
        base: Vec<f32>,
        enemy_focus: Option<usize>,
    }
    let mut plans: Vec<ThreatPlan> = Vec::with_capacity(2);
    for t in 0..n_thr {
        if scratch.rank_only && crate::ponder::cancelled() { return scratch.self_cands[0]; }
        let e_idx = threats[t].1;
        fresh_moves(board, &scratch.vacated_mechs, e_idx, &mut scratch.enemy_move, &mut scratch.enemy_cands);
        if scratch.enemy_cands.is_empty() {
            continue;
        }
        let enemy_orig = &mechs[e_idx];
        let enemy_focus = select_lance_focus_target_los(board, mechs, enemy_orig.team);
        scratch.enemy_los_cache.reset(board, mechs.len());
        let mut e_spotters = [None; bot_sim::mech::MOST_UNITS];
        for (a_idx, ally) in mechs.iter().enumerate().take(bot_sim::mech::MOST_UNITS) {
            if a_idx != e_idx && ally.alive && ally.team == me_team {
                e_spotters[a_idx] = find_indirect_spotter_mod(board, mechs, e_idx, a_idx);
            }
        }
        let mut e_hyp = *enemy_orig;
        scratch.e_scored.clear();
        if scratch.requested.is_empty() {
        for (j, ec) in scratch.enemy_cands.iter().enumerate() {
            if scratch.rank_only && crate::ponder::cancelled() { return scratch.self_cands[0]; }
            set_hyp(&mut e_hyp, ec);
            let d_to_me = ec.dest.distance(me.pos);
            let d_hex = bot_sim::bldbridge6::underfoot(board, &e_hyp);
            let flank_hint = if hit_arc(me.pos, me.facing, ec.dest) == Arc::Rear { 5.0 } else { 0.0 };
            let (los_e_to_me, los_me_to_e) = if board.has_bld() { (bot_sim::los::unit_los(board, &e_hyp, me),bot_sim::los::unit_los(board, me, &e_hyp)) } else if !scratch.pairs.ids.is_empty() {
                scratch.pairs.sight(board, &e_hyp, me)
            } else {
                (scratch.enemy_los_cache.unit_out(board, &e_hyp, mech_idx, me),
                 scratch.enemy_los_cache.unit_in(board, &e_hyp, mech_idx, me))
            };
            let spot_e = if !los_e_to_me.has_los && mech_idx < bot_sim::mech::MOST_UNITS { e_spotters[mech_idx] } else { None };
            let ecm_e = bot_sim::ecm6::pair(board, mechs, &e_hyp, me);
            let (ed, _, _, _) = memoized(cfg,board, &e_hyp, me, 13, los_e_to_me, spot_e, ecm_e);
            let (in_me, _, _, _) = memoized(cfg,
                board,
                me,
                &e_hyp,
                13,
                los_me_to_e,
                None,
                bot_sim::ecm6::pair(board, mechs, me, &e_hyp),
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
            es -= bot_sim::bldmove6::quick(board, mechs, enemy_orig, ec);
            scratch.e_scored.push((es, j));
        }
        weigh(cfg, enemy_orig, &scratch.enemy_cands, &mut scratch.e_scored);
        scratch
            .e_scored
            .sort_unstable_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        }
        let mut e_short = Vec::with_capacity(cfg.enemy_k);

        if scratch.requested.is_empty(){
                    diverse_shortlist(&scratch.e_scored, &scratch.enemy_cands, cfg.enemy_k, &mut e_short);
        }else{
            e_short.extend(0..scratch.enemy_cands.len());
        }

        let mut cands = Vec::with_capacity(e_short.len());
        let mut base = Vec::with_capacity(e_short.len());
        for &ei in &e_short {
            let ec = scratch.enemy_cands[ei];
            set_hyp(&mut e_hyp, &ec);
            let e_hex = bot_sim::bldbridge6::underfoot(board, &e_hyp);
            let mut b = (e_hex.shelter(ec.end_prone) as f32) * 1.2 + (e_hex.elevation as f32) * 0.45 + (ec.tmm() as f32) * 0.55
                - (ec.heat as f32) * 0.15
                - if ec.end_prone { 4.5 } else { 0.0 };
            let mut other_in = 0.0f32;
            let mut other_out = 0.0f32;
            for (a_idx, ally) in mechs.iter().enumerate() {
                if a_idx == mech_idx || !ally.alive || ally.team != me_team {
                    continue;
                }
                let los_a_to_e = scratch.enemy_los_cache.unit_in(board, &e_hyp, a_idx, ally);
                let los_e_to_a = scratch.enemy_los_cache.unit_out(board, &e_hyp, a_idx, ally);
                let (a_to_e, _, _, _) = memoized(cfg,
                    board,
                    ally,
                    &e_hyp,
                    13,
                    los_a_to_e,
                    None,
                    bot_sim::ecm6::pair(board, mechs, ally, &e_hyp),
                );
                let e_arc = hit_arc(e_hyp.pos, e_hyp.facing, ally.pos);
                other_in += a_to_e * arc_vulnerability_mult(&e_hyp, e_arc);
                let spot_ea = if !los_e_to_a.has_los && a_idx < bot_sim::mech::MOST_UNITS { e_spotters[a_idx] } else { None };
                let (e_to_a, _, _, _) = memoized(cfg,
                    board,
                    &e_hyp,
                    ally,
                    13,
                    los_e_to_a,
                    spot_ea,
                    bot_sim::ecm6::pair(board, mechs, &e_hyp, ally),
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
        drop(forecast);
        return finish_with_rollouts(cfg, board, mechs, mech_idx, focus_target, None, &shortlist, scratch);
    }

    let mut ranked: Vec<(f32, usize)> = Vec::with_capacity(shortlist.len());
    let mut best_cand_idx = shortlist[0];
    let mut best_val = f32::NEG_INFINITY;
    let mut ovr: Vec<(usize, Mech)> = Vec::with_capacity(2);
    for &c_idx in &shortlist {
        if scratch.rank_only && crate::ponder::cancelled() { return scratch.self_cands[0]; }
        let c = scratch.self_cands[c_idx];
        set_hyp(&mut hyp, &c);
        ovr.clear();
        for p in &plans {
            let mut e_hyp = mechs[p.e_idx];
            let boosted = p.cands.iter().any(|c| c.boost != 0);
            let mut replies = vec![];
            let mut best_resp = f32::NEG_INFINITY;
            let mut chosen = p.cands[0];
            for (ei, ec) in p.cands.iter().enumerate() {
                if ec.dest == c.dest || ovr.iter().any(|(_, m)| m.pos == ec.dest) {
                    continue;
                }
                set_hyp(&mut e_hyp, ec);
                let (los_e_us, los_us_e) = if board.has_bld() { (bot_sim::los::unit_los(board, &e_hyp, &hyp),bot_sim::los::unit_los(board, &hyp, &e_hyp)) } else if !scratch.pairs.ids.is_empty() {
                    scratch.pairs.sight(board, &e_hyp, &hyp)
                } else {
                    (bot_sim::los::compute_los(board, e_hyp.pos, e_hyp.prone, hyp.pos, hyp.prone),
                     bot_sim::los::compute_los(board, hyp.pos, hyp.prone, e_hyp.pos, e_hyp.prone))
                };
                let ecm_flag =
                    bot_sim::ecm6::pair(board, mechs, &e_hyp, &hyp);
                let ecm_us =
                    bot_sim::ecm6::pair(board, mechs, &hyp, &e_hyp);
                let (e_to_us, _, _, _) =
                    memoized(cfg,board, &e_hyp, &hyp, 13, los_e_us, None, ecm_flag);
                let (us_to_e, _, _, _) =
                    memoized(cfg,board, &hyp, &e_hyp, 13, los_us_e, None, ecm_us);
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
                #[cfg(test)] scratch.reply_proof.push((ei,e_val));
                if boosted {
                    replies.push((e_val, ei));
                } else if e_val > best_resp {
                    best_resp = e_val;
                    chosen = *ec;
                }
            }
            weigh(cfg, &mechs[p.e_idx], &p.cands, &mut replies);
            for (e_val, ei) in replies {
                if e_val > best_resp {
                    best_resp = e_val;
                    chosen = p.cands[ei];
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
            &forecast,
            share,
            None,
        );
        ranked.push((v, c_idx));
    }
    if scratch.requested.is_empty() {
        weigh(cfg, me, &scratch.self_cands, &mut ranked);
    }
    for &(v, c_idx) in &ranked {
        if v > best_val {
            best_val = v;
            best_cand_idx = c_idx;
        }
    }
    if cfg.roll_k > 0 {
        drop(forecast);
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
        fresh_moves(board, free, i, &mut scratch.aux_move, &mut scratch.aux_cands);
        scratch.aux_los_cache.reset(board, free.len());
        let forecast = movement_forecast(board, free, i);
        let mut hyp = *m;
        let mut choices = Vec::with_capacity(n + 2);
        let mut scored = Vec::with_capacity(scratch.aux_cands.len());
        for (k, c) in scratch.aux_cands.iter().enumerate() {
            set_hyp(&mut hyp, c);
            let score = evaluate_move(cfg, board, free, i, &hyp, c, focus, &[],
                                &mut scratch.aux_los_cache, &forecast, None, None);
            scored.push((score, k));
        }
        weigh(cfg, m, &scratch.aux_cands, &mut scored);
        for (score, k) in scored {
            offer_hex(&mut choices, n + 1, scratch.aux_cands[k].dest, score);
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
    if scratch.rank_only {
        RANK_LOG.with(|slot| {
            if let Some(log) = slot.borrow_mut().as_mut() {
                *log = (scratch.scored.clone(), ranked.clone(), scratch.plain);
            }
        });
    }

    scratch.ids = ranked.iter().take(cfg.roll_k).map(|&(_,i)|i).collect();
    // A boosted move is weighed against the best run without a booster.
    if scratch.ids.iter().any(|&i| scratch.self_cands[i].boost != 0) {
        let plain = scratch.plain.filter(|p| !scratch.ids.contains(p));
        scratch.ids.extend(plain);
    }
    if scratch.rank_only || cfg.roll_k==0 {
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
        let r=rollout_value(false,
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
        let v=v2+cfg.w[W_ROLL]*r; scratch.values.push((c_idx,v));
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
    fresh_moves(board, mechs, idx, &mut scratch.aux_move, &mut scratch.aux_cands);
    let focus = select_lance_focus_target_los(board, mechs, m.team);
    let forecast = movement_forecast(board, mechs, idx);
    let mut hyp = *m;
    scratch.aux_los_cache.reset(board, mechs.len());
    scratch.e_scored.clear();
    for (i, c) in scratch.aux_cands.iter().enumerate() {
        set_hyp(&mut hyp, c);
        let score = evaluate_move(cfg, board, mechs, idx, &hyp, c, focus, &[],
                            &mut scratch.aux_los_cache, &forecast, None, None);
        scratch.e_scored.push((score, i));
    }
    weigh(cfg, m, &scratch.aux_cands, &mut scratch.e_scored);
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
        fresh_moves(board, mechs, i, &mut scratch.aux_move, &mut scratch.aux_cands);
        // A new enemy position can block a path as well as a destination: compare only moves possible before and
        // after either reply.
        let key = |m: &MoveCandidate| (m.dest.x, m.dest.y, m.facing, m.mode as u8, m.hexes_moved,
            m.mp_spent, m.heat, m.attempt_stand, m.end_prone, m.entered_water, m.boost, m.x6().stand);
        for reply in &replies {
            set_hyp(&mut sim[enemy], reply);
            sim[enemy].moved_this_turn = true;
            fresh_moves(board, sim, i, &mut scratch.enemy_move, &mut scratch.enemy_cands);
            scratch.enemy_cands.sort_unstable_by_key(key);
            scratch.aux_cands.retain(|c| scratch.enemy_cands.binary_search_by_key(&key(c), key).is_ok());
        }
        let mut scores = vec![[0.0; 2]; scratch.aux_cands.len()];
        for (k, reply) in replies.iter().enumerate() {
            set_hyp(&mut sim[enemy], reply);
            let forecast = movement_forecast(board, sim, i);
            scratch.aux_los_cache.reset(board, sim.len());
            let mut hyp = mechs[i];
            for (c, row) in scratch.aux_cands.iter().zip(&mut scores) {
                set_hyp(&mut hyp, c);
                row[k] = evaluate_move(cfg, board, sim, i, &hyp, c, focus, &[],
                                 &mut scratch.aux_los_cache, &forecast, None, None);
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
fn p_shutdown_at(m:&Mech, h: i32) -> f32 {
    bot_sim::heat_worth::shutdown_for(m,h)
}
#[inline]
fn p_ammo_at(m:&Mech, h: i32) -> f32 {
    bot_sim::heat_worth::explosion_for(m,h)
}

fn heat_cost(m:&Mech, w: &[f32; NW], end_heat: i32, has_ammo: bool) -> f32 {
    let h = end_heat.max(0);
    let next = bot_sim::mek_group_d::carried(m, h);
    w[W_HC_HIT] * fire_mod_at(next)
        + w[W_HC_MP] * mp_pen_at(next)
        + w[W_HC_SHUT] * p_shutdown_at(m,h)
        + if has_ammo { w[W_HC_AMMO] * p_ammo_at(m,h) } else { 0.0 }
}

/// (base heat this turn excluding weapons, cooling)
fn heat_base_and_cooling(board: &Board, a: &Mech) -> (i32, i32) {
    bot_sim::queen_planner::heat_base_and_cooling(board, a)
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
        || bot_sim::combat::pod_blinded(board, mechs, attacker)
    {
        return (0.0, 0, 0, 0);
    }
    // Pair cache keys do not include friends inside a blast.
    if attacker.weapons[..attacker.num_weapons as usize].iter().any(|w| bot_sim::area6::cannon(w.wtype)) {
        return bot_sim::bot::best_salvo_vs_target_full(board,mechs,a_idx,None,t_idx,None,cap,None);
    }
    let los = bot_sim::los::fire_los(board, attacker, target);
    let spot = if !los.has_los && has_ready_lrm(attacker) {
        find_indirect_spotter_mod(board, mechs, a_idx, t_idx)
    } else {
        None
    };
    let ecm = bot_sim::ecm6::pair(board, mechs, attacker, target);
    memoized(cfg,board, attacker, target, cap, los, spot, ecm)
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
                        heat_cost(a, w, base + heat as i32 - cooling, has_ammo) - heat_cost(a, w, base - cooling, has_ammo)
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
    if !joint && !cfg.fire_coord && !cfg.heat_plan {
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
            aim: bot_sim::combat::NO_AIM,
            single_mask: 0,
            bin: bot_sim::combat::NO_BIN,
            other_load: bot_sim::loads::Reload::NONE, x6: Default::default(),
        };
        if let Some(k) = choice[u] {
            let o = opts[u][k];
            d.target_idx = o.t_idx;
            d.set_posture(o.twist);
            d.weapon_mask = o.mask;
            let (sec, smask) =
                select_secondary_split_fire(board, mechs, i, o.t_idx, o.twist, o.mask, o.heat, o.cap, focus);
            d.secondary_target_idx = sec;
            d.secondary_weapon_mask = smask;
            bot_sim::queen_bot::finish_declaration(board, mechs, &mut d, o.cap, focus);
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

fn fresh_moves(board:&Board,units:&[Mech],actor:usize,storage:&mut MoveScratch,out:&mut Vec<MoveCandidate>){
   enumerate_moves(board,units,actor,storage,out);
   bot_sim::bldmove6::settle_failures(board,units,actor,out); // the score does not tell these variants apart
}
pub fn project(s:&move_planner::PublicState,m:&MoveCandidate,buf:&mut PlannerScratch,cfg:&PlannerConfig){
    let team=s.team(); let mut focus=[None;2];
    focus[team as usize]=s.target(team);
    focus[1-team as usize]=select_lance_focus_target_los(&s.board,&s.mechs,1-team);
    rollout_value(true,cfg,&s.board,&s.mechs,s.actor(),m,&s.order[1..],focus,
        &mut buf.roll_mechs,&mut buf.aux_move,&mut buf.aux_cands,&mut buf.aux_los_cache);
}
// This cache lives as long as its thread, which serves one request: the simulated games ask the same volleys again and again. Only
// pose, movement fields and moved_this_turn change during one choose call; everything else of a unit is its `state`, numbered.
#[derive(PartialEq,Eq,Clone,Copy)]
struct Pose {
    state:u16, p:Coord, facing:u8, mode:u8, heat:u8, prone:bool, alive:bool, jammed:bool,
}
impl Pose {
    #[inline]
    fn of(m:&Mech,state:u16,shooting:bool,cover:bool)->Self{Self{state,p:m.pos,
        facing:if shooting||cover{m.facing}else{0},
        // The two fields are below 32; the place in the hex stands over them, 0 on a board without structures.
        mode:(if shooting{m.move_mode as u8}else{(m.tmm()+4) as u8})|m.x6().stand<<5,
        heat:if shooting{m.movement_heat}else{0},
        prone:m.prone,alive:m.alive,jammed:shooting&&m.probe_jammed}}
    #[inline]
    fn hash(self)->u64 {
        (self.p.x as u16 as u64) ^ ((self.p.y as u16 as u64)<<16)
          ^ (self.state as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ ((self.facing as u64)<<40)
          ^ ((self.mode as u64)<<44) ^ ((self.prone as u64)<<48) ^ ((self.heat as u64)<<56)
    }
}
#[derive(PartialEq,Eq,Clone,Copy)]
struct Query{
    attack:Pose, target:Pose, cap:i32, direct:bool, cover:bool, modifier:i32,
    light:u8,heavy:u8,woods:u8, spot:Option<i32>, ecm:bot_sim::ecm6::EcmFlags,
    // Core p.209. A turn in place has the same TMM as standing still.
    void_mod: u8,
    snow:u8,
    /// Target heat changes the value of plasma and Inferno hits (Core pp.189, 192).
    heat:Option<(u8,u8)>,
}
type Salvo=(f32,u32,u8,i8);

/// Fixed for every pose of a numbered state. Read these once when enabling the cache,
/// including for a unit whose bins have changed since the last decision.
#[derive(Clone, Copy, Default)]
struct UnitFacts {
    state: u16,
    compress: bool,
    loads: bool,
    target_heat: bool,
}
impl UnitFacts {
    fn of(m: &Mech, state: u16) -> Self {
        let guns = &m.weapons[..m.num_weapons as usize];
        Self {
            state,
            // A turret needs all six directions to recover the chosen offset (Core p.205).
            compress: m.probe_range == 0 && !bot_sim::quad6::has_turret(m)
                && guns.iter().all(|w| !m.is_leg(w.loc as usize)),
            loads: guns.iter().any(|w| !w.wtype.loads().is_empty()),
            target_heat: bot_sim::heat_worth::uses_target_heat(m),
        }
    }
}

#[derive(Default)]
pub(crate) struct Memo {
    slots:Vec<Option<(Query,Salvo)>>,
    /// Every state a unit has had on this thread, and the present number of each unit by its id.
    states:Vec<Mech>,
    now:Vec<UnitFacts>,
    pub(super) hit:usize,
    pub(super) miss:usize,
}
thread_local!{static KEPT:std::cell::RefCell<Memo>=std::cell::RefCell::new(Memo::default());}
impl Memo {
    pub(super) fn enable(&mut self,units:&[Mech]){
        if units.iter().enumerate().all(|(i,m)|units[..i].iter().all(|prev|prev.id!=m.id)){
            if self.slots.is_empty(){*self=KEPT.with(|k|k.take());}
            (self.hit,self.miss)=(0,0);
            self.slots.resize(if units.len()>8{1<<17}else{1<<14},None);
            self.now.clear();self.now.resize(256,UnitFacts::default());
            for m in units {
                let mut state=*m;
                bot_sim::bldhit6::put(&mut state,(Coord::new(0,0),0));
                (state.facing,state.move_mode,state.hexes_moved,state.movement_heat)=(0,MoveMode::Stationary,0,0);
                (state.prone,state.alive,state.probe_jammed,state.moved_this_turn)=(false,true,false,true);
                let k=self.states.iter().rposition(|old|*old==state).unwrap_or_else(||{
                    self.states.push(state);self.states.len()-1});
                self.now[m.id as usize]=UnitFacts::of(m, u16::try_from(k).expect("too many unit states"));
            }
        }
    }
}
thread_local!{static WORKERS:std::cell::RefCell<Vec<Memo>>=const{std::cell::RefCell::new(vec![])};}
/// The caches of the search threads between two rounds of one request. They stay with the thread that serves it.
pub(crate) fn worker_memos(back:Option<Vec<Memo>>)->Vec<Memo>{
    WORKERS.with(|w|match back{Some(v)=>{w.replace(v);vec![]},None=>w.take()})
}
/// Gives this thread a cache and takes the one it had.
pub(crate) fn swap_memo(m:Memo)->Memo{KEPT.with(|k|k.replace(m))}
impl Drop for Memo {
    fn drop(&mut self){
        if self.slots.is_empty(){return}
        // A second one that was in use at the same time is let go.
        let (slots,states)=(std::mem::take(&mut self.slots),std::mem::take(&mut self.states));
        let _=KEPT.try_with(|k|{let mut k=k.borrow_mut();if k.slots.is_empty(){(k.slots,k.states)=(slots,states);}});
    }
}

#[inline]
pub(super) fn memoized(cfg:&PlannerConfig,board:&Board,a:&Mech,t:&Mech,cap:i32,los:LosResult,
        spot:Option<i32>,ecm:impl Into<bot_sim::ecm6::EcmFlags>)->Salvo{
    let ecm=ecm.into();
    let mut c=cfg.memo.borrow_mut();
    let calc=||best_salvo_vs_target_precomputed(board,a,t,cap,los,spot,ecm);
    if c.slots.is_empty()||bot_sim::direct::outside_counts(board,a){return calc()}
    if !los.has_los && spot.is_none(){return calc()}
    // A weapon with a choice of loads chooses by the side it hits; other shots need the side only with partial cover.
    let shooter = c.now[a.id as usize];
    // With heatsum a target that has finished moving can now count fire or
    // magma underfoot. Its movement heat and TMM need not have changed.
    if shooter.target_heat && bot_sim::direct::outside_counts(board, t) { return calc(); }
    let ams = bot_sim::direct::ams_faces(t);
    let side=los.partial_cover||shooter.loads||ams;
    let (here,there)=(board.get(a.pos),board.get(t.pos));
    let mut q=Query{attack:Pose::of(a,shooter.state,true,false),target:Pose::of(t,c.now[t.id as usize].state,false,side),cap,direct:los.has_los,
         cover:los.partial_cover,modifier:los.modifier,light:los.intervening_light,
         heavy:los.intervening_heavy,woods:los.target_woods,spot,ecm,
         snow:u8::from(here.snow) | (u8::from(there.snow)<<1),
         // At band zero only Void contributes, in the range 0..=3.
         void_mod:if t.x6_empty() { 0 } else { bot_sim::stealth6::target_mod(t, 0) as u8 },
         heat:shooter.target_heat.then_some((t.movement_heat, t.outside_heat))};
    // The same hit zone can span both sides of an AMS firing arc (Core p.206).
    if shooter.compress && !board.has_bld() && !ams && a.charge.is_none() && t.charge.is_none() && here.water==0 && there.water==0 {
        // With snow recorded separately, distance, arcs and cover suffice on dry ground. No board has a negative row.
        let arcs = bot_sim::los::relative_arcs(a.pos, [a.facing, a.facing + 1, a.facing + 5], t.pos).map(|arc| arc as u8);
        q.attack.p=Coord::new(a.pos.distance(t.pos) as i16,-1);
        q.attack.facing=arcs[0]+4*arcs[1]+16*arcs[2];
        q.target.p=Coord::new(if los.has_los{0}else{there.shelter(t.prone) as i16},-1);
        q.target.facing=if side{hit_arc(t.pos,t.facing,a.pos) as u8}else{0};
        (q.light,q.heavy)=(0,0);
        // A semi-guided shot at a tagged target discounts only its own hex.
        if !ecm.tagged() { q.woods = 0; }
    }
    let rest=(q.cap as u64&0xff)|(q.modifier as u64&0xff)<<8|(q.spot.map_or(255,|s|s as u64&0x7f))<<16
        |(q.light as u64)<<24|(q.heavy as u64)<<28|(q.woods as u64)<<32|(q.direct as u64)<<36|(q.cover as u64)<<37|(q.ecm.0 as u64)<<38;
    let rest = rest ^ (q.snow as u64) << 46;
    let bits=q.attack.hash()^q.target.hash().rotate_left(23)^rest.wrapping_mul(0xd6e8feb86659fd93);
    let key=(bits^(bits>>30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let key=(key^(key>>27)).wrapping_mul(0x94d049bb133111eb);
    let i=((key^(key>>31))as usize)&(c.slots.len()-1);
    if let Some((entry,answer))=c.slots[i]{
        if q==entry{
            c.hit+=1;
            #[cfg(any(feature="check_hits", all(test, feature="play")))]
            {let v=calc();assert_eq!((v.0.to_bits(),v.1,v.2,v.3),(answer.0.to_bits(),answer.1,answer.2,answer.3));}
            return answer;
        }
    }
    c.miss+=1;
    let answer=calc();c.slots[i]=Some((q,answer));answer
}

#[test]
fn playout_facts_follow_the_board_and_equipment() {
    use bot_sim::mech::{EngineType, WeaponType};
    let mut a = Mech::new_empty(0, 0, 0, "Test", 55, 1000, false, EngineType::Standard,
        false, 5, 0, 10, [12; 11], [true; 2], [true; 2]);
    let mut b = a;
    (b.id, b.team) = (1, 1);
    (a.pos, b.pos) = (Coord::new(2, 1), Coord::new(2, 5));
    let mut board = Board::new_flat(8, 8);
    let cfg = PlannerConfig::default();
    let mut table = PairTable::default();
    table.prepare(&board, &[a, b], &cfg);
    let units = [a, b];
    let forecast = movement_forecast(&board, &units, 0);
    assert_eq!(forecast.range, Some(1.0));
    assert_eq!((forecast.fields)(&a, &b), bot_sim::ecm6::EcmFlags::NONE);
    drop(forecast);
    assert!(table.sight(&board, &a, &b).0.has_los);
    // All eight worker tables combined must stay below the decision budget.
    // Vec growth rounds the bounded states and unit maps up to powers of two.
    let bytes = std::mem::size_of_val(&table.slots[..])
        + std::mem::size_of_val(&table.lines[..])
        + PairTable::MAX_STATES * std::mem::size_of::<Mech>()
        + PairTable::MAX_HEXES * std::mem::size_of::<bot_sim::hex::Hex>()
        + 4096; // table header, unit maps and weights
    assert!(bytes * crate::MAX_THREADS < 50 << 20, "{bytes} bytes per worker");
    let before = table.ids.clone();
    let key = PairKey {
        actor: before[0], enemy: before[1], dest: a.pos, stand: a.x6().stand, facing: 0, mode: 0, hexes: 0,
        heat: 0, prone: false, focus: false, spot_out: None, spot_in: None, ecm_out: 0, ecm_in: 0,
    };
    table.score(key, Exchange::default);
    // A hash collision with different spotting must miss.
    let changed = PairKey { spot_in: Some(2), ..key };
    let hit = table.score(changed, || Exchange { raw: 5.0, ..Exchange::default() });
    assert_eq!(hit.raw, 5.0);
    let mut n = 0;
    let again = table.score(changed, || { n += 1; hit });
    assert_eq!(again.raw.to_bits(), hit.raw.to_bits());
    assert_eq!(n, i32::from(cfg!(feature = "check_hits")));
    board.get_mut(Coord::new(2, 3)).elevation = 4;
    a.add_weapon(WeaponType::PPC, LOC_RT, false).unwrap();
    b.has_ecm = true;
    table.prepare(&board, &[a, b], &cfg);
    assert_ne!(before[0], table.ids[0]);
    assert_ne!(before[1], table.ids[1]);
    assert!(table.slots.iter().all(Option::is_none));
    let units = [a, b];
    let forecast = movement_forecast(&board, &units, 0);
    assert!((forecast.fields)(&a, &b).any());
    assert_eq!(forecast.range, Some(preferred_range(&a)));
    assert_ne!(forecast.range, Some(1.0));
    assert!(!table.sight(&board, &a, &b).0.has_los);
    assert!(!table.sight(&board, &a, &b).1.has_los);
    b.has_ecm = false;
    b.tagged = Some(0);
    table.prepare(&board, &[a, b], &cfg);
    let tag = table.ids[1];
    assert!((movement_forecast(&board, &[a, b], 0).fields)(&b, &a).tagged());
    let old = table.ids[0];
    a.x6_mut().sys_fitted = 1;
    table.prepare(&board, &[a, b], &cfg);
    assert_ne!(old, table.ids[0]);
    assert_eq!(tag, table.ids[1]);
    let old = table.ids.clone();
    a.x6_mut().turret_locked = 1;
    b.outside_heat = 1;
    table.prepare(&board, &[a, b], &cfg);
    assert_ne!(old[0], table.ids[0]);
    assert_ne!(old[1], table.ids[1]);
}

#[test]
fn ams_coverage_is_narrower_than_the_front_hit_zone() {
    use bot_sim::mech::{EngineType, WeaponType};
    let old = bot_sim::direct::swap(Some(bot_sim::direct::AMS));
    let board = Board::new_flat(12, 12);
    let mut a = Mech::new_empty(0, 0, 0, "check", 50, 1000, false, EngineType::Standard,
        false, 3, 0, 10, [25; 11], [true; 2], [true; 2]);
    let mut t = a;
    (t.id, t.team) = (1, 1);
    (a.pos, t.pos) = (Coord::new(5, 3), Coord::new(4, 6));
    a.facing = a.pos.direction_to(t.pos);
    a.add_weapon(WeaponType::SRM6, LOC_LT, false).unwrap();
    a.add_ammo(WeaponType::SRM6, LOC_RT, 1);
    assert!(t.add_ams(LOC_CT, false));
    t.ams_ammo = 12;
    let face = |covered| (0..6).find(|&facing| {
        let mut target = t;
        target.facing = facing;
        hit_arc(t.pos, facing, a.pos) == Arc::Front
            && (bot_sim::direct::ams_reach(&target, a.pos).0 > 0) == covered
    }).unwrap();
    let shot = |cfg: &PlannerConfig, facing| {
        let mut target = t;
        target.facing = facing;
        salvo_full(cfg, &board, &[a, target], 0, 1, 13)
    };
    let off = PlannerConfig::default();
    let mut cache = PlannerConfig::default();
    cache.memo.get_mut().enable(&[a, t]);
    let (open, covered) = (face(false), face(true));
    assert!(shot(&off, open).0 > shot(&off, covered).0);
    for facing in [open, covered, open] {
        assert_eq!(shot(&cache, facing), shot(&off, facing));
    }
    bot_sim::direct::swap(old);
}

#[test]
fn snow_salvo_is_independent_of_cache_history() {
    use bot_sim::mech::{EngineType, WeaponType};
    let mut board = Board::new_flat(8, 8);
    board.get_mut(Coord::new(4, 6)).snow = true;
    board.get_mut(Coord::new(6, 1)).snow = true;
    let mut a = Mech::new_empty(0, 0, 0, "Test", 55, 1000, false, EngineType::Standard,
        false, 5, 0, 10, [12; 11], [true; 2], [true; 2]);
    let mut t = a;
    (t.id, t.team) = (1, 1);
    a.add_weapon(WeaponType::PPC, LOC_RT, false).unwrap();
    (a.heat, a.move_mode, a.movement_heat) = (13, MoveMode::Walk, 1);
    let shot = |cfg: &PlannerConfig, x| {
        let (mut a, mut t) = (a, t);
        (a.pos, t.pos) = (Coord::new(x, 6), Coord::new(x, 1));
        let los = bot_sim::los::compute_los(&board, a.pos, a.prone, t.pos, t.prone);
        memoized(cfg, &board, &a, &t, 13, los, None, false)
    };
    let mut cold = PlannerConfig::default();
    let mut warm = PlannerConfig::default();
    cold.memo.get_mut().enable(&[a, t]);
    warm.memo.get_mut().enable(&[a, t]);
    let snow = shot(&cold, 4);
    assert_eq!((snow.1, snow.2), (1, 10));
    let clear = shot(&warm, 0);
    assert_eq!(clear.1, 0);
    assert_eq!(shot(&warm, 2), clear);
    assert_eq!(warm.memo.borrow().hit, 1, "clear lanes still share a key");
    assert_eq!(shot(&warm, 4), snow);
    assert_eq!(shot(&cold, 0), clear);
    assert_eq!(shot(&warm, 6), clear);
    assert_eq!(warm.memo.borrow().miss, 3, "target snow also keeps a separate key");
}

// Core pp.192-193. The same total woods modifier can be on the target
// or on the intervening line. TAG clears only the former for semi-guided fire.
#[test]
fn tagged_target_woods_cache() {
    use bot_sim::mech::{EngineType, Munition, WeaponType};
    let mut board = Board::new_flat(10, 10);
    board.get_mut(Coord::new(2, 1)).woods = 1;
    board.get_mut(Coord::new(4, 4)).woods = 1;
    let mut a = Mech::new_empty(0, 0, 0, "check", 50, 1000, false, EngineType::Standard,
        false, 3, 0, 10, [25; 11], [true; 2], [true; 2]);
    let mut t = a;
    (t.id, t.team, t.facing) = (1, 1, 3);
    a.add_weapon(WeaponType::LRM10, LOC_LT, false).unwrap();
    a.add_ammo(WeaponType::LRM10, LOC_RT, 1);
    a.ammo[0].munition = Munition::SemiGuided;
    a.tagged = Some(1);
    let shot = |cfg: &PlannerConfig, x| {
        let (mut a, mut t) = (a, t);
        (a.pos, t.pos) = (Coord::new(x, 8), Coord::new(x, 1));
        salvo_full(cfg, &board, &[a, t], 0, 1, 13)
    };
    let uncached = PlannerConfig::default();
    let (on_target, between) = (shot(&uncached, 2), shot(&uncached, 4));
    assert!(on_target.0 > between.0);
    let mut cfg = PlannerConfig::default();
    cfg.memo.get_mut().enable(&[a, t]);
    assert_eq!(shot(&cfg, 2), on_target);
    assert_eq!(shot(&cfg, 4), between);
}

#[cfg(test)]
mod admit5_inferno_cache {
    include!("queen_cache_heat_checks.rs");
}

#[cfg(test)]
#[test]
fn cannon_friendly_ring_and_turret_in_fast_copy() {
    use bot_sim::mech::{EngineType,LOC_LT,LOC_RT,WeaponType::LongTomCannon,QUAD,MOUNT_QUAD_TURRET};
    let board=Board::new_flat(24,24);
    let mut a=Mech::new_empty(0,0,0,"LT",100,1000,false,EngineType::Standard,false,4,0,30,[50;11],[true;2],[true;2]);
    a.pos=Coord::new(10,14);
    a.add_weapon(LongTomCannon,LOC_RT,false);
    a.add_ammo(LongTomCannon,LOC_LT,1);
    let mut t=a;
    t.team=1;
    t.id=1;
    t.pos.y=9;
    let mut friend=a;
    friend.id=2;
    friend.pos.y=8;
    let mut cfg=PlannerConfig::default();
    cfg.fire_coord=true;
    cfg.memo.borrow_mut().enable(&[a,t,friend]);
    let salvo=|ms:&[Mech]| salvo_full(&cfg,&board,ms,0,1,20).1;
    assert_eq!(salvo(&[a,t,friend]),0);
    friend.pos.y=6;
    assert_eq!(salvo(&[a,t,friend]),1);
    friend.pos.y=8;
    assert_eq!(salvo(&[a,t,friend]),0);
    a.x6_mut().entity_kind=QUAD;
    a.x6_mut().mounts[0].flags |= MOUNT_QUAD_TURRET;
    a.x6_mut().turret_facing=1;
    a.x6_mut().turret_locked=1;
    t.pos=Coord::new(16,14);
    let mut shots=vec![];
    choose_planned_weapons(&cfg,&board,&[a,t],0,None,&mut shots);
    assert_eq!((shots[0].weapon_mask, shots[0].torso_twist,shots[0].posture()),(1,0,9));
}

#[test]
fn r4_cannon_free_turret_posture_is_switched() {
    use bot_sim::mech::{EngineType,LOC_RT,WeaponType::MediumLaser,QUAD,MOUNT_QUAD_TURRET};
    let mut a=Mech::new_empty(0,0,0,"quad",70,1000,false,EngineType::Standard,false,4,0,20,[50;11],[true;2],[true;2]);
    a.pos=Coord::new(4,10);
    a.add_weapon(MediumLaser,LOC_RT,false);
    a.x6_mut().entity_kind=QUAD;
    a.x6_mut().mounts[0].flags |= MOUNT_QUAD_TURRET;
    a.x6_mut().turret_facing=1;
    a.x6_mut().turret_locked=1;
    let mut t=a;
    t.id=1; t.team=1; t.pos.x=8;
    let mut cfg=PlannerConfig::default();
    cfg.fire_coord=true;
    for (mask,expected) in [(0,(0,1)),(64,(0,1))] {
        let mut b=Board::new_flat(18,18);
        b.switches=bot_sim::equipment_switches::EquipmentSwitches::of(mask);
        let mut shots=vec![];
        choose_planned_weapons(&cfg,&b,&[a,t],0,None,&mut shots);
        assert_eq!(shots[0].weapon_mask,1);
        assert_eq!((shots[0].torso_twist,shots[0].x6().turret),expected);
    }
}

#[test]
fn deck_and_underpass_use_distinct_movement_scores() {
    use bot_sim::{bld6::*, mech::{EngineType, WeaponType}, x6::{Bld, Span}};
    let mut b = Board::new_flat(9, 9);
    let at = Coord::new(4, 4);
    *b.bld_mut(at) = Bld { class: HEAVY, kind: BRIDGE, deck: 2, exits: 9, ..Default::default() };
    b.spans_mut().push(Span { original: vec![at], destroyed: vec![] });
    let mut a = Mech::new_empty(0, 0, 0, "test", 50, 1000, false, EngineType::Standard,
        false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
    a.pos = at.neighbor(3);
    a.add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap();
    let mut t = a;
    (t.id, t.team, t.facing, t.pos, t.moved_this_turn) = (1, 1, 3, at.neighbor(0), true);
    let units = [a, t];
    let mut menu = vec![];
    enumerate_moves(&b, &units, 0, &mut MoveScratch::new(b.hexes.len()), &mut menu);
    let cfg = PlannerConfig::default();
    let forecast = movement_forecast(&b, &units, 0);
    let mut table = PairTable::default();
    table.prepare(&b, &units, &cfg);
    let score = |stand, pairs: Option<&mut PairTable>| {
        let mv = menu.iter().find(|m| m.dest == at && m.x6().stand == stand && m.facing == 0
            && m.mode == MoveMode::Walk && m.hexes_moved == 1 && !m.end_prone).unwrap();
        let mut hyp = a;
        set_hyp(&mut hyp, mv);
        evaluate_move(&cfg, &b, &units, 0, &hyp, mv, None, &[],
            &mut LosCache::new(b.hexes.len(), 2), &forecast, None, pairs)
    };
    score(UNDER, Some(&mut table));
    assert_eq!(score(DECK, Some(&mut table)), score(DECK, None));
}
