//! One-ply bot (Pretender) and the salvo, aiming and physical attack planners shared by all bots.

use crate::combat::{
    check_pilot_wakeup, compute_movement_order, find_indirect_spotter_mod,
    kick_to_hit, melee_to_hit_on, prob_2d6,
    punch_to_hit_with_twist, resolve_physical_phase, resolve_weapon_phase,
    GameState, PhysicalDeclaration, PhysicalKind,
    WeaponDeclaration,
};
use crate::combat::{aimed_shot, is_rapid_fire, torso_hit_fracs, weapon_to_hit_full, AimedShot, PhysTable, NO_AIM};
use crate::ecm6::EcmFlags;
use crate::hex::{Board, Coord};
use crate::loads::Reload;
use crate::los::{hit_arc, Arc, LosResult};
use crate::mech::{Mech, MoveMode, WeaponType, LOC_LA, LOC_RA, MAX_WEAPONS};
use crate::movement::{enumerate_moves, MoveCandidate, MoveScratch};

/// Cache of lines of sight between a candidate `(dest, end_prone)` and fixed units, for one Movement Phase.
pub struct LosCache {
    // Large boards use a direct-mapped table with full tags. Collisions cost a trace only.
    tags: Vec<[usize; 2]>,
    out_stamps: Vec<u32>,
    out_vals: Vec<LosResult>,
    in_stamps: Vec<u32>,
    in_vals: Vec<LosResult>,
    cur_stamp: u32,
    n_units: usize,
}

/// Empty: `reset`, which comes before every use, gives it the size of the board.
impl Default for LosCache {
    fn default() -> Self {
        Self { tags: vec![], out_stamps: vec![], out_vals: vec![], in_stamps: vec![], in_vals: vec![], cur_stamp: 1, n_units: 0 }
    }
}

impl LosCache {
    pub fn new(num_hexes: usize, max_units: usize) -> Self {
        let count = num_hexes.saturating_mul(2).saturating_mul(max_units.max(1));
        let cap = Self::capacity(count, max_units);
        Self {
            tags: if count > cap { vec![[0; 2]; cap] } else { vec![] },
            out_stamps: vec![0; cap],
            out_vals: vec![LosResult::default(); cap],
            in_stamps: vec![0; cap],
            in_vals: vec![LosResult::default(); cap],
            cur_stamp: 1,
            n_units: max_units.max(1),
        }
    }

    // At most 3 MiB per cache on 64-bit builds, including keys, both directions and stamps.
    const SLOTS: usize = 1 << 16;

    fn capacity(count: usize, units: usize) -> usize {
        static BOUNDED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        // Outside the compact roster there is no historical dense layout to
        // preserve. Inside it the default profile keeps the old allocation.
        if count > Self::SLOTS && (units > crate::mech::MOST_UNITS ||
            *BOUNDED.get_or_init(|| std::env::var_os("BOT_NO_LIMITS").is_some_and(|v| v == "1"))) {
            Self::SLOTS
        } else { count }
    }

    pub fn reset(&mut self, board: &Board, n_units: usize) {
        let n_hexes = (board.width as usize) * (board.height as usize);
        let nu = n_units.max(1);
        let count = n_hexes.saturating_mul(if board.has_bld() { 4 } else { 2 }).saturating_mul(nu);
        let needed = Self::capacity(count, nu);
        if count > needed && self.tags.is_empty() { self.tags.resize(needed, [0; 2]); }
        if needed > Self::SLOTS && !self.tags.is_empty() { self.tags = vec![]; }
        self.n_units = nu;
        if self.out_stamps.len() < needed {
            // The old entries are void after the next line but one: none is copied.
            (self.out_stamps, self.in_stamps) = (vec![0; needed], vec![0; needed]);
            (self.out_vals, self.in_vals) = (vec![LosResult::default(); needed], vec![LosResult::default(); needed]);
        }
        self.cur_stamp = self.cur_stamp.wrapping_add(1);
        if self.cur_stamp == 0 {
            self.out_stamps.fill(0);
            self.in_stamps.fill(0);
            self.cur_stamp = 1;
        }
    }

    /// The line from `cand` to the unit `u` with index `u_idx`, each where it stands.
    #[inline]
    pub fn unit_out(&mut self, board: &Board, cand: &Mech, u_idx: usize, u: &Mech) -> LosResult {
        self.line(board, true, crate::bld6::place(cand), cand.prone, u_idx, crate::bld6::place(u), u.prone)
    }

    #[inline]
    pub fn unit_in(&mut self, board: &Board, cand: &Mech, u_idx: usize, u: &Mech) -> LosResult {
        self.line(board, false, crate::bld6::place(cand), cand.prone, u_idx, crate::bld6::place(u), u.prone)
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        board: &Board,
        out: bool,
        cand: crate::bld6::Place,
        cand_prone: bool,
        u_idx: usize,
        u: crate::bld6::Place,
        u_prone: bool,
    ) -> LosResult {
        let trace = || {
            if out {
                crate::los::place_los(board, cand, cand_prone, u, u_prone)
            } else {
                crate::los::place_los(board, u, u_prone, cand, cand_prone)
            }
        };
        // A hex has at most two places: one below, and a roof or a deck.
        let upper = matches!(cand.1, crate::bld6::ROOF | crate::bld6::DECK);
        let layer = if upper { board.hexes.len() } else { 0 };
        let key = ((board.index(cand.0) + layer) * 2 + (cand_prone as usize)) * self.n_units + u_idx;
        let (stamps, vals) = if out { (&mut self.out_stamps, &mut self.out_vals) } else { (&mut self.in_stamps, &mut self.in_vals) };
        if u_idx >= self.n_units { return trace(); }
        let (slot, hit) = if self.tags.is_empty() {
            if key >= stamps.len() { return trace(); }
            (key, true)
        } else {
            let slot = key & (Self::SLOTS - 1);
            let tag = &mut self.tags[slot][out as usize];
            let same = *tag == key;
            *tag = key;
            (slot, same)
        };
        if hit && stamps[slot] == self.cur_stamp {
            return vals[slot];
        }
        let res = trace();
        stamps[slot] = self.cur_stamp;
        vals[slot] = res;
        res
    }

    /// Cached friendly spotter for enemies firing indirectly at the place `cand`.
    pub fn spotter_mod_at(
        &mut self,
        board: &Board,
        mechs: &[Mech],
        attacker_team: u8,
        shooter_idx: usize,
        cand: crate::bld6::Place,
        cand_prone: bool,
    ) -> Option<i32> {
        self.spotter_mod_with(board, mechs, attacker_team, shooter_idx, cand, cand_prone,
            |i| expected_unmoved_posture(&mechs[i]).spotter_move_mod())
    }

    /// Use an existing movement forecast when one is available. Eligibility and
    /// sight still use the fixed roster, including for a reply override.
    #[allow(clippy::too_many_arguments)]
    pub fn spotter_mod_with(
        &mut self, board: &Board, mechs: &[Mech], attacker_team: u8, shooter_idx: usize,
        cand: crate::bld6::Place, cand_prone: bool, projected_mod: impl Fn(usize) -> i32,
    ) -> Option<i32> {
        let mut best_mod: Option<i32> = None;
        for (i, m) in mechs.iter().enumerate() {
            if i == shooter_idx || !m.alive || m.team != attacker_team || m.shutdown || m.pilot_unconscious {
                continue;
            }
            let los = self.line(board, false, cand, cand_prone, i, crate::bld6::place(m), m.prone);
            if los.has_los {
                let smod = projected_mod(i);
                best_mod = Some(best_mod.map_or(smod, |b| b.min(smod)));
            }
        }
        best_mod
    }
}

/// A unit that has not moved yet is modelled with its expected movement, not as stationary.
#[inline]
pub fn expected_unmoved_posture(m: &Mech) -> Mech {
    if m.moved_this_turn || m.is_immobile() || m.prone {
        return *m;
    }
    let mut copy = *m;
    let eff_walk = m.effective_walk_mp();
    let eff_run = m.effective_run_mp();
    let eff_jump = m.effective_jump_mp();
    let run_hexes = (((eff_run as u16) * 2 + 1) / 3).min(eff_run as u16) as u8;
    let run_tmm = MoveCandidate::tmm_for(MoveMode::Run, run_hexes);
    let jump_tmm = if eff_jump >= 4 {
        MoveCandidate::tmm_for(MoveMode::Jump, eff_jump)
    } else {
        -1
    };

    if m.heat >= 8 {
        copy.move_mode = MoveMode::Walk;
        copy.hexes_moved = (((eff_walk as u16) * 2 + 1) / 3).min(eff_walk as u16) as u8;
        copy.movement_heat = crate::build6::movement_heat(m, MoveMode::Walk, 0);
    } else if eff_jump >= 4 && jump_tmm > run_tmm {
        copy.move_mode = MoveMode::Jump;
        copy.hexes_moved = eff_jump;
        copy.movement_heat = crate::build6::movement_heat(m, MoveMode::Jump, eff_jump);
    } else {
        copy.move_mode = MoveMode::Run;
        copy.hexes_moved = run_hexes;
        copy.movement_heat = crate::build6::movement_heat(m, MoveMode::Run, 0);
    }
    copy
}

/// The unit has a weapon, a bin or a state that release 0.1.3 does not have. The searches ask it once and leave the shots of
/// every other unit to the lines of that release (`fire6::plain` for each weapon).
#[inline]
pub(crate) fn new_shooter(m: &Mech) -> bool {
    !m.x6_empty()
        || m.weapons[..m.num_weapons as usize].iter().any(|w| (w.wtype as u8) >= WeaponType::ProtoAC2 as u8
            || crate::ac6::is_rotary(w.wtype) || crate::narc6::is_launcher(w.wtype))
        || crate::fire6::special(m)
}

/// Heat this turn of capacitors, of stealth systems and of exploded inferno bins.
#[inline]
pub(crate) fn system_heat(m: &Mech) -> i32 {
    if m.x6_empty() { 0 } else { i32::from(crate::special6::charge_heat(m)) + i32::from(crate::stealth6::heat(m)) + i32::from(m.x6().bin_heat)
        + crate::mek_c::nova_heat(m) + 5 * i32::from(m.x6().status().taser_heat) }
}

/// Cooling by the water around `m`, `bonus` as counted without the switch `SINKS_OFF`.
#[inline]
pub(crate) fn water_cooling(board: &Board, m: &Mech, depth: u8, bonus: u8) -> u8 {
    if depth > 0 && board.switches.on(crate::equipment_switches::SINKS_OFF) { crate::sinks6::water_bonus(m, depth, true) } else { bonus }
}

/// True if `mech` has a ready weapon that can fire indirectly.
#[inline]
pub fn has_ready_lrm(mech: &Mech) -> bool {
    for i in 0..(mech.num_weapons as usize) {
        if mech.weapon_ready(i) && crate::fire6::may_fire_indirectly(mech, i) {
            return true;
        }
    }
    false
}

/// Best salvo from `attacker` at `target` under a heat cap, with the line of sight already computed. Returns
/// `(expected_damage, weapon_mask, weapon_heat, best_torso_twist)`.
pub fn best_salvo_vs_target_precomputed(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    heat_budget_cap: i32,
    los: LosResult,
    indirect_spotter_mod: Option<i32>,
    enemy_ecm_affects: impl Into<EcmFlags>,
) -> (f32, u32, u8, i8) {
    let s = best_salvo_vs_target_precomputed_ex(
        board, attacker, target, heat_budget_cap, los, indirect_spotter_mod, enemy_ecm_affects,
    );
    (s.edmg, s.mask, s.heat, s.twist)
}

/// Result of the salvo search. `single_mask` = rapid-fire weapons of `mask` that fire one shot.
#[derive(Clone, Copy, Debug, Default)]
pub struct Salvo {
    pub edmg: f32,
    pub mask: u32,
    pub heat: u8,
    pub twist: i8,
    pub single_mask: u32,
    /// LB-X autocannons of `mask` that fire their other load.
    pub other_load: Reload,
    /// Rates of the rotary autocannons of `mask` (`DeclarationX6::shots`).
    pub shots: [u8; MAX_WEAPONS],
}

impl Salvo {
    /// Writes the twist or turret facing and the rates into `d`.
    pub(crate) fn name(&self, d: &mut WeaponDeclaration) {
        d.set_posture(self.twist);
        if self.shots != [0; MAX_WEAPONS] {
            d.x6_mut().shots = self.shots;
        }
    }
}

/// Ammunition is scarce below this many two-shot volleys of every ready gun of the type.
pub const UAC_SCARCE_VOLLEYS: u32 = 3;
/// With scarce ammunition the second shot needs this target number or better.
pub const UAC_SCARCE_TN: i32 = 7;

/// May Ultra autocannon `w_idx` fire a second shot at target number `tn`? Two rounds must be left, and with scarce
/// ammunition the target number must be `UAC_SCARCE_TN` or less.
pub fn second_shot_allowed(attacker: &Mech, w_idx: usize, tn: i32) -> bool {
    let wt = attacker.weapons[w_idx].wtype;
    let rounds = u32::from(attacker.ammo_for(wt));
    let guns = (0..attacker.num_weapons as usize)
        .filter(|&i| attacker.weapons[i].wtype == wt && attacker.weapon_ready(i))
        .count() as u32;
    rounds >= 2 && (rounds >= 2 * UAC_SCARCE_VOLLEYS * guns.max(1) || tn <= UAC_SCARCE_TN)
}

/// As `best_salvo_vs_target_precomputed`, with each Ultra autocannon's two shots as separate items (Core p.182). The
/// second shot is dropped if the heat cap has no room, its expected damage is below 0.35, or `second_shot_allowed`
/// refuses it. There is no jam (Core p.183).
pub fn best_salvo_vs_target_precomputed_ex(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    heat_budget_cap: i32,
    los: LosResult,
    indirect_spotter_mod: Option<i32>,
    enemy_ecm_affects: impl Into<EcmFlags>,
) -> Salvo {
    search_salvo(board, attacker, target, heat_budget_cap, los, indirect_spotter_mod, enemy_ecm_affects.into())
}

fn search_salvo(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    heat_budget_cap: i32,
    los: LosResult,
    indirect_spotter_mod: Option<i32>,
    ecm: EcmFlags,
) -> Salvo {
    let enemy_ecm_affects = ecm.any();
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious {
        return Salvo::default();
    }
    if attacker.sensors_blind() {
        return Salvo::default();
    }
    if !los.has_los && (indirect_spotter_mod.is_none() || !has_ready_lrm(attacker))
        && !crate::mek_mortars::ready(attacker)
        && (target.x6_empty() || !crate::narc6::reaches_unseen(attacker, target, ecm))
    {
        return Salvo::default();
    }
    // `new`: rates, one-shots and munitions of the shooter. `asks`: the worth of a hit is `fire6`'s question.
    let new = new_shooter(attacker);
    let asks = new || !target.x6_empty() || ecm.breaks_streak();

    let hex = crate::bldbridge6::underfoot(board, attacker);
    let water_bonus = if hex.water >= 2 || (attacker.prone && hex.water >= 1) {
        attacker.deep_water_cooling()
    } else if hex.water == 1 {
        crate::direct::leg_sinks_in_water(attacker)
    } else {
        crate::ground::snow_cooling(hex, attacker)
    };
    let water_bonus = water_cooling(board, attacker, hex.water, water_bonus);
    let cooling = (attacker.base_cooling() as i32) + (water_bonus as i32);
    let stealth_heat = if attacker.stealth_active { 10 } else { 0 };
    let base_heat = (attacker.heat as i32)
        + (attacker.movement_heat as i32)
        + i32::from(attacker.engine_heat())
        + stealth_heat
        + crate::direct::outside_heat(board, attacker)
        + system_heat(attacker);
    let heat_budget_cap = if new { crate::munition6::heat_cap(attacker, heat_budget_cap) } else { heat_budget_cap };
    let max_weapon_heat = (heat_budget_cap + cooling - base_heat).max(0);

    // Core p.62: reversed arms are one more choice in place of a torso twist, the facing of a turret a quad's
    let twists = crate::tag6::twists(attacker, crate::quad6::twists(attacker));
    let dist = attacker.pos.distance(target.pos);
    let tgt_hit_arc = hit_arc(target.pos, target.facing, attacker.pos);
    let pc_scale = if los.has_los && los.partial_cover {
        1.0 - crate::quad6::leg_hit_frac(target, tgt_hit_arc)
    } else {
        1.0
    };

    let mut best_dmg = -1.0f32;
    let mut best_mask = 0u32;
    let mut best_heat = 0u8;
    let mut best_twist = 0i8;
    let mut best_single = 0u32;
    let mut best_other = Reload::NONE;
    let mut best_shots = [0u8; MAX_WEAPONS];
    let other_loads = crate::loads::other_loads(attacker, target, tgt_hit_arc);

    // Item ids: weapon index, or weapon index + MAX_WEAPONS for the second shot.
    let mut items = [(0usize, 0.0f32, 0u8, 0.0f32); 2 * MAX_WEAPONS];

    // Core p.67: a prone unit chooses the arm that props it, so the search runs once per arm.
    let prop: &[Option<usize>] = if crate::quad6::props_on_arm(attacker) && crate::game_rules::on(crate::game_rules::PROP_ARM_CHOICE) {
        &[Some(crate::mech::LOC_LA), Some(crate::mech::LOC_RA)]
    } else {
        &[None]
    };
    // Whether a weapon can fire at all does not hang on the twist: asked once for each weapon, of the attacker and of its copies
    // with the other loads (`Loads::place`). The shared facts name no weapon and no load, so one set serves them all.
    let fit = |unit: &Mech| (0..unit.num_weapons as usize).fold(0u32, |m, w| m | u32::from(crate::combat::fit_to_fire(unit, target, w)) << w);
    let mut fits = [fit(attacker), 0, 0];
    if let Some(o) = &other_loads {
        for (k, unit) in o.mechs().enumerate() { fits[k + 1] = fit(unit); }
    }
    let facts = crate::combat::PairFacts::default();
    // Of each weapon, by the place of the unit: its shot once some twist lets it bear. The other twists change nothing else.
    let shots = [const { [const { std::cell::Cell::new(None::<Option<(i32, bool, bool)>>) }; MAX_WEAPONS] }; 3];
    // `direct::AMS`: the flights that the target's anti-missile systems may engage, with their place in `items`.
    let reach = crate::direct::ams_reach(target, attacker.pos);
    let mut flights = [crate::direct::Flight::default(); MAX_WEAPONS];
    let mut flight_item = [(0usize, 0usize); MAX_WEAPONS];
    let mut engaged = [0.0f32; MAX_WEAPONS];
    for &twist in twists { for &propped in prop {
        let mut n = 0usize;
        let mut n_flights = 0usize;
        let mut plasma = [None; MAX_WEAPONS];
        let mut heats = crate::heat_worth::Heats::on(board, target);
        let mut other = Reload::NONE;
        // Rotary autocannons are no items: for each amount of heat their best rates are known.
        let mut rotary: Option<crate::ac6::Salvo> = None;
        let mut volley = crate::fire6::Volley::default();
        for w_idx in 0..(attacker.num_weapons as usize) {
            if propped.is_some_and(|a| attacker.weapons[w_idx].limb() == a) {
                continue;
            }
            let (attacker, shot, switched) = crate::loads::better_load(attacker, &other_loads, w_idx, |a| {
                let place = other_loads.as_ref().map_or(0, |o| o.place(a));
                let shot = if fits[place] >> w_idx & 1 == 0 || !crate::combat::bears(board, a, target, w_idx, twist, &facts) { None } else {
                    shots[place][w_idx].get().unwrap_or_else(|| {
                        let shot = crate::combat::weapon_to_hit_fit(board, a, target, w_idx, twist, false, los, indirect_spotter_mod, ecm, &facts);
                        shots[place][w_idx].set(Some(shot));
                        shot
                    })
                };
                #[cfg(feature = "check_hits")]
                assert_eq!(shot, crate::combat::weapon_to_hit_precomputed(board, a, target, w_idx, twist, false, los, indirect_spotter_mod, ecm));
                shot
            });
            other |= switched;
            if let Some((tn, pc, is_indirect)) = shot {
                let p = prob_2d6(tn);
                if p <= 0.0 || new && crate::table6::keep_in(attacker, w_idx, tn, dist, is_indirect, ecm) {
                    continue;
                }
                let w = attacker.weapons[w_idx];
                let spec = crate::mek_c::insulated_spec(attacker, w_idx, w.wtype.spec());
                let altered = if new { crate::fire6::altered(attacker, w_idx, crate::combat::BIN_AUTO) } else { None };
                let cmod = crate::direct::cluster_mod_for(attacker, w_idx, target, ecm, is_indirect, altered);
                let hit_scale = if pc { pc_scale } else { 1.0 };
                if new && crate::ac6::rotary(attacker, w_idx) {
                    let round = p * f32::from(spec.damage) * hit_scale * crate::armour6::weapon_worth(target, w.wtype, dist);
                    let free = volley.free(attacker, w_idx, crate::combat::BIN_AUTO);
                    rotary.get_or_insert_with(Default::default).offer(attacker, w_idx, round, tn, free);
                    volley.take(attacker, w_idx, crate::combat::BIN_AUTO, free.min(u16::from(crate::ac6::MAX_RATE)));
                    continue;
                }
                let on_hit = if asks { crate::fire6::on_hit(board, attacker, target, w_idx, 0, is_indirect, ecm) } else { None };
                let points = p * on_hit.unwrap_or_else(|| w.wtype.expected_damage_on_hit_with_mod(crate::combat::damage_distance(board, attacker, w_idx, target), cmod)) * hit_scale;
                let edmg = points + p * hit_scale * crate::heat_worth::of(board, w.wtype, target)
                    - crate::mek_b_weapons::risk(attacker, w_idx);
                plasma[w_idx] = crate::heat_worth::values_heat(w.wtype).then_some((p * hit_scale, points));
                if is_rapid_fire(&spec) {
                    crate::los::count_rule(crate::los::RULE_SINGLE_SHOT);
                    let one = p * (w.wtype.damage_at_range(dist) as f32) * hit_scale;
                    let one = if asks { one * crate::armour6::weapon_worth(target, w.wtype, dist) } else { one };
                    items[n] = (w_idx, one, spec.heat, one / (spec.heat as f32 + 0.25));
                    n += 1;
                    if second_shot_allowed(attacker, w_idx, tn) {
                        let more = edmg - one;
                        items[n] = (w_idx + MAX_WEAPONS, more, spec.heat, more / (spec.heat as f32 + 0.25));
                        n += 1;
                    }
                    continue;
                }
                let h = spec.heat.saturating_mul(spec.max_shots.max(1))
                    + 4 * u8::from(crate::mek_b_weapons::heat_die(w.wtype));
                let eff = edmg / (h as f32 + 0.25);
                if reach.0 > 0 && crate::direct::ams_engages(&spec) {
                    let range = crate::combat::damage_distance(board, attacker, w_idx, target);
                    let guided = !enemy_ecm_affects && !is_indirect && w.guided() && crate::guidance::guides(attacker, w_idx);
                    let rack = altered.as_ref().map_or(spec.cluster_rack, |s| s.spec.cluster_rack);
                    let per = altered.as_ref().map_or_else(|| w.wtype.damage_at_range(range), |s| s.spec.damage);
                    let met = crate::direct::engaged_cluster_hits(rack, cmod + w.wtype.range_cluster_mod(range), spec.is_streak && !ecm.breaks_streak())
                        * f32::from(per) * crate::armour6::weapon_worth(target, w.wtype, dist);
                    flights[n_flights] = crate::direct::Flight {
                        hit: p,
                        priority: altered.as_ref().map_or_else(|| w.wtype.expected_damage_on_hit_with_mod(dist, i32::from(spec.cluster_mod) + if guided { w.guidance_bonus() } else { 0 }), |s| s.threat()),
                        loss: (on_hit.unwrap_or_else(|| w.wtype.expected_damage_on_hit_with_mod(range, cmod)) - met).max(0.0) * hit_scale,
                    };
                    flight_item[n_flights] = (n, w_idx);
                    n_flights += 1;
                }
                items[n] = (w_idx, edmg, h, eff);
                n += 1;
            }
        }
        if n == 0 && rotary.is_none() {
            continue;
        }
        // Each flight loses what a system takes from it, by the chance that one engages it: as if every launcher fired.
        if n_flights > 0 {
            crate::direct::engaged_chances(&flights[..n_flights], reach, &mut engaged);
            for k in 0..n_flights {
                let item = &mut items[flight_item[k].0];
                item.1 -= flights[k].hit * engaged[k] * flights[k].loss;
                item.3 = item.1 / (item.2 as f32 + 0.25);
            }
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

        // Once, or once for each amount of heat that rotary autocannons may take.
        let bursts = rotary.as_ref().map_or(0, |r| r.heats(max_weapon_heat));
        let sorted = if bursts > 0 { Some(items) } else { None };
        for burst in 0..=bursts {
        if let Some(all) = sorted {
            items = all;
            heats = crate::heat_worth::Heats::on(board, target);
        }
        let (mut mask, mut dmg_sum, mut heat_sum) = rotary.as_ref().map_or((0u32, 0.0f32, 0i32), |r| (r.mask(burst), r.value(burst), r.spent(burst)));
        let mut prone_arm: Option<usize> = None;
        let mut rapid = 0u32;
        let mut second = 0u32;

        for i in 0..n {
            crate::heat_worth::reprice(&mut items[..n], i, &plasma, &mut heats, |w| attacker.weapons[w].wtype);
            let (id, edmg, wh, _) = items[i];
            let w_idx = id % MAX_WEAPONS;
            if id >= MAX_WEAPONS {
                // The first shot is the more efficient item, so it has been decided already.
                if mask & (1u32 << w_idx) != 0 && edmg >= 0.35 && heat_sum + (wh as i32) <= max_weapon_heat {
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
            let spec = attacker.weapons[w_idx].wtype.spec();
            let uses_ammo = spec.uses_ammo;
            if uses_ammo && edmg < 0.35 {
                continue;
            }
            if wh == 0 || heat_sum + (wh as i32) <= max_weapon_heat {
                mask |= 1u32 << w_idx;
                if let Some((hit, _)) = plasma[w_idx] {
                    heats.add(attacker.weapons[w_idx].wtype, hit);
                }
                dmg_sum += edmg;
                heat_sum += wh as i32;
                if is_rapid_fire(&spec) {
                    rapid |= 1u32 << w_idx;
                }
            }
        }

        // The systems have fewer flights to take if some launchers stay silent: the chosen ones alone.
        if n_flights > 0 && (0..n_flights).any(|k| mask >> flight_item[k].1 & 1 == 0) {
            let mut fired = [crate::direct::Flight::default(); MAX_WEAPONS];
            let mut place = [0usize; MAX_WEAPONS];
            let mut m = 0usize;
            for k in (0..n_flights).filter(|&k| mask >> flight_item[k].1 & 1 == 1) {
                (fired[m], place[m]) = (flights[k], k);
                m += 1;
            }
            let mut alone = [0.0f32; MAX_WEAPONS];
            crate::direct::engaged_chances(&fired[..m], reach, &mut alone);
            for j in 0..m {
                dmg_sum += fired[j].hit * (engaged[place[j]] - alone[j]) * fired[j].loss;
            }
        }
        if dmg_sum > best_dmg {
            best_dmg = dmg_sum;
            best_mask = mask;
            best_heat = heat_sum as u8;
            best_twist = twist;
            best_single = rapid & !second;
            best_other = other.only(mask);
            best_shots = rotary.as_ref().map_or([0; MAX_WEAPONS], |r| r.rates(burst));
        }
        }
    } }

    if best_dmg < 0.0 {
        Salvo::default()
    } else {
        Salvo { edmg: best_dmg, mask: best_mask, heat: best_heat, twist: best_twist, single_mask: best_single, other_load: best_other, shots: best_shots }
    }
}

/// Aimed shots for `mask`, the weapons unit `a_idx` fires at `t_idx`.
#[derive(Clone, Copy, Debug)]
pub struct AimPlan {
    /// Per weapon: aimed location or `AIM_NONE`.
    pub aim: [u8; MAX_WEAPONS],
    /// The salvo's `single_mask` plus Ultra autocannons that fire one shot in order to aim.
    pub single_mask: u32,
    /// Expected damage of the planned shots minus that of the same shots unaimed.
    pub edmg_delta: f32,
    /// Kill bonus of the planned shots, as `queen_bot::expected_kill_bonus` with the head as one more lethal
    /// location.
    pub kill_bonus: f32,
    /// Heat saved by Ultra autocannons switched to one shot.
    pub heat_saved: u8,
    /// LB-X autocannons that change the load they were planned with.
    pub switched: Reload,
}

/// The aim against an immobile target (Core p.70), or None; `aiming::plan_aim` is the choice that also aims at targets that
/// can move, `aim_plan::plan` the one by the chance of a kill. What follows here is the choice of release 0.1
/// (BOT_AIM_CHOICE=0). Options: every aimable weapon at the centre torso, at a
/// side torso whose loss kills the engine, or at the head, each also with Ultra autocannons cut to one shot. Value:
/// `k` x expected damage + kill bonus. An aim is declared only if it beats the unaimed shots.
#[allow(clippy::too_many_arguments)]
pub fn plan_aim(
    board: &Board,
    mechs: &[Mech],
    a_idx: usize,
    t_idx: usize,
    twist: i8,
    secondary: bool,
    mask: u32,
    single_mask: u32,
    k: f32,
) -> Option<AimPlan> {
    use crate::mech::{ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_HD, LOC_LT, LOC_RT};
    let (a, t) = (&mechs[a_idx], &mechs[t_idx]);
    if !t.is_immobile() && a.has_targeting_computer && crate::aiming::at_mobile_targets() {
        return crate::aiming::plan_aim(board, mechs, a_idx, t_idx, twist, secondary, mask, single_mask, k);
    }
    if crate::aim_plan::on() {
        return crate::aim_plan::plan(board, mechs, a_idx, t_idx, twist, secondary, mask, single_mask, k);
    }
    if mask == 0 || !t.alive || !t.is_immobile() {
        return None;
    }
    #[derive(Clone, Copy, Default)]
    struct Shot {
        w: usize,
        tn: i32,
        cover: bool,
        indirect: bool,
        /// Expected damage of a hit: one shot, and as the salvo search counts the weapon.
        one: f32,
        full: f32,
        double: bool,
        heat: u8,
    }
    let dist = a.pos.distance(t.pos);
    let mut shots = [Shot::default(); MAX_WEAPONS];
    let mut n = 0usize;
    let mut any_double = false;
    let mut heats = crate::heat_worth::Heats::on(board, t);
    for w in 0..(a.num_weapons as usize) {
        if mask & (1u32 << w) == 0 {
            continue;
        }
        let Some((tn, cover, indirect)) = weapon_to_hit_full(board, mechs, a_idx, t_idx, w, twist, secondary) else {
            continue;
        };
        let wt = a.weapons[w].wtype;
        let spec = crate::mek_c::insulated_spec(a, w, wt.spec());
        let double = is_rapid_fire(&spec) && single_mask & (1u32 << w) == 0 && a.ammo_for(wt) >= 2;
        any_double |= double;
        let full = crate::fire6::expected(board, mechs, a, t, w, 0, indirect)
            + heats.add(wt, prob_2d6(tn)) / prob_2d6(tn).max(1e-6);
        let one = if is_rapid_fire(&spec) { wt.damage_at_range(dist) as f32 * crate::armour6::weapon_worth(t, wt, dist) } else { full };
        shots[n] = Shot { w, tn, cover, indirect, one, full, double, heat: spec.heat };
        n += 1;
    }
    if n == 0 {
        return None;
    }
    let arc = crate::los::combat_arc(board, a, t);
    let legs = crate::quad6::leg_hit_frac(t, arc);
    let (ct, lt, rt) = torso_hit_fracs(arc);
    let rem = |front: usize, rear: usize, loc: usize| -> f32 {
        f32::from(if arc == Arc::Rear { t.armor[rear] } else { t.armor[front] }) + crate::struct6::structure_points(t, loc)
    };
    let st = t.engine_type.side_torso_engine_hits();
    let side = st > 0 && t.engine_hits.saturating_add(st) >= 3;
    // (location, share of the hit table, armour + structure left, counts as lethal)
    let lethal = [
        (LOC_CT, ct, rem(LOC_CT, ARMOR_CTR, LOC_CT), true),
        (LOC_LT, lt, rem(LOC_LT, ARMOR_LTR, LOC_LT), side && t.internal[LOC_LT] > 0),
        (LOC_RT, rt, rem(LOC_RT, ARMOR_RTR, LOC_RT), side && t.internal[LOC_RT] > 0),
        (LOC_HD, 1.0 / 36.0, f32::from(t.armor[LOC_HD]) + crate::struct6::structure_points(t, LOC_HD), true),
    ];
    // -> (value, expected damage, kill bonus, aim, single mask, heat saved, any shot aimed)
    let eval = |aim_at: Option<usize>, to_single: bool| {
        let mut on = [0f32; 4];
        let mut total = 0f32;
        let mut aim = NO_AIM;
        let mut single = single_mask;
        let mut saved = 0u8;
        let mut any = false;
        for s in &shots[..n] {
            let try_single = s.double && to_single;
            // A burst of a rotary autocannon is never aimed: its rate is chosen already.
            let aimed_tn = aim_at.filter(|_| !crate::ac6::rotary(a, s.w)).and_then(|l| {
                let count = if s.double && !try_single { 2 } else { 1 };
                match aimed_shot(board, a, t, s.w, l as u8, count, s.tn, s.cover, s.indirect) {
                    AimedShot::At(_, tn) => Some(tn),
                    _ => None,
                }
            });
            let two = s.double && !(try_single && aimed_tn.is_some());
            let aimed_tn = if two { None } else { aimed_tn };
            let per_hit = if two { s.full } else { s.one };
            match aimed_tn {
                Some(tn) => {
                    let e = prob_2d6(tn) * per_hit;
                    total += e;
                    for (i, &(loc, share, _, _)) in lethal.iter().enumerate() {
                        // Half on the named location; the table half re-rolls legs behind cover.
                        let table = if s.cover { share / (1.0 - legs) } else { share };
                        on[i] += e * (0.5 * f32::from(aim_at == Some(loc)) + 0.5 * table);
                    }
                    aim[s.w] = aim_at.unwrap() as u8;
                    any = true;
                    if try_single {
                        single |= 1u32 << s.w;
                        saved += s.heat;
                    }
                }
                None => {
                    let e = prob_2d6(s.tn) * per_hit;
                    total += e * if s.cover { 1.0 - legs } else { 1.0 };
                    for (i, &(_, share, _, _)) in lethal.iter().enumerate() {
                        on[i] += e * share;
                    }
                }
            }
        }
        let mut best_p = 0f32;
        let mut kills = false;
        for (i, &(_, _, left, live)) in lethal.iter().enumerate() {
            if live {
                kills |= on[i] >= left;
                best_p = best_p.max((on[i] / left.max(1.0)).clamp(0.0, 1.0));
            }
        }
        let bonus = if kills { 7.5 } else { 4.0 * best_p * best_p };
        (k * total + bonus, total, bonus, aim, single, saved, any)
    };
    let base = eval(None, false);
    let mut best = base;
    for to_single in [false, true] {
        if to_single && !any_double {
            break;
        }
        for &(loc, _, _, live) in lethal.iter() {
            if !live {
                continue;
            }
            let option = eval(Some(loc), to_single);
            if option.6 && option.0 > best.0 {
                best = option;
            }
        }
    }
    if !best.6 {
        return None;
    }
    crate::los::count_rule(crate::los::RULE_AIMED_SHOT);
    Some(AimPlan { aim: best.3, single_mask: best.4, edmg_delta: best.1 - base.1, kill_bonus: best.2, heat_saved: best.5, switched: Reload::NONE })
}

/// Best direct-fire salvo under a heat cap. Returns `(expected_damage, weapon_mask, weapon_heat, best_torso_twist)`.
pub fn best_salvo_vs_target(
    board: &Board,
    attacker: &Mech,
    target: &Mech,
    heat_budget_cap: i32,
) -> (f32, u32, u8, i8) {
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious {
        return (0.0, 0, 0, 0);
    }
    if attacker.sensors_blind() {
        return (0.0, 0, 0, 0);
    }
    let los = crate::los::fire_los(board, attacker, target);
    best_salvo_vs_target_precomputed(
        board,
        attacker,
        target,
        heat_budget_cap,
        los,
        None,
        crate::ecm6::lone(board, attacker, target),
    )
}

/// As above, with indirect LRM fire and ECM.
pub fn best_salvo_vs_target_full(
    board: &Board,
    mechs: &[Mech],
    attacker_idx: usize,
    attacker_override: Option<&Mech>,
    target_idx: usize,
    target_override: Option<&Mech>,
    heat_budget_cap: i32,
    los_opt: Option<LosResult>,
) -> (f32, u32, u8, i8) {
    let s = best_salvo_vs_target_full_ex(
        board, mechs, attacker_idx, attacker_override, target_idx, target_override, heat_budget_cap, los_opt,
    );
    (s.edmg, s.mask, s.heat, s.twist)
}

/// `best_salvo_vs_target_full` with the rate of each Ultra autocannon.
#[allow(clippy::too_many_arguments)]
pub fn best_salvo_vs_target_full_ex(
    board: &Board,
    mechs: &[Mech],
    attacker_idx: usize,
    attacker_override: Option<&Mech>,
    target_idx: usize,
    target_override: Option<&Mech>,
    heat_budget_cap: i32,
    los_opt: Option<LosResult>,
) -> Salvo {
    let attacker = attacker_override.unwrap_or(&mechs[attacker_idx]);
    let target = target_override.unwrap_or(&mechs[target_idx]);
    if !attacker.alive || !target.alive || attacker.shutdown || attacker.pilot_unconscious || crate::combat::pod_blinded(board, mechs, attacker) {
        return Salvo::default();
    }
    if attacker.sensors_blind() {
        return Salvo::default();
    }
    let los = los_opt.unwrap_or_else(|| {
        crate::los::fire_los(board, attacker, target)
    });
    let spotter_mod = if !los.has_los && has_ready_lrm(attacker) {
        if target_override.is_some() {
            let mut best_mod: Option<i32> = None;
            for (i, m) in mechs.iter().enumerate() {
                if i == attacker_idx || !m.alive || m.team != attacker.team || m.shutdown || m.pilot_unconscious {
                    continue;
                }
                let slos = crate::los::unit_los(board, m, target);
                if slos.has_los {
                    let smod = m.spotter_move_mod();
                    best_mod = Some(best_mod.map_or(smod, |b| b.min(smod)));
                }
            }
            best_mod
        } else {
            find_indirect_spotter_mod(board, mechs, attacker_idx, target_idx)
        }
    } else {
        None
    };
    let ecm = crate::ecm6::pair(board, mechs, attacker, target);
    // Withhold only the unsafe mounts. The search can still spend their heat on other guns.
    let mut filtered = None;
    for w in 0..attacker.num_weapons as usize {
        if !crate::area6::safe(board, mechs, attacker_idx, attacker, target.pos, attacker.weapons[w].wtype) {
            filtered.get_or_insert_with(|| *attacker).weapons[w].destroyed = true;
        }
    }
    let attacker = filtered.as_ref().unwrap_or(attacker);
    best_salvo_vs_target_precomputed_ex(
        board,
        attacker,
        target,
        heat_budget_cap,
        los,
        spotter_mod,
        ecm,
    )
}

/// Weapon declaration for `mechs[mech_idx]`: best target and salvo.
pub fn choose_weapon_declaration(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
) -> WeaponDeclaration {
    let attacker = &mechs[mech_idx];
    let mut best = WeaponDeclaration::hold(mech_idx);
    if !attacker.alive || attacker.shutdown || attacker.pilot_unconscious {
        return best;
    }

    let mut best_score = 0.0f32;
    for (t_idx, target) in mechs.iter().enumerate() {
        if !target.alive || target.team == attacker.team {
            continue;
        }
        // Heat cap: up to 13, or 16 if the target is nearly dead or no ammunition can explode
        let cap = if target.health_frac() < 0.35 && !attacker.has_live_ammo() {
            17
        } else if target.health_frac() < 0.35 {
            15
        } else {
            13
        };
        let salvo = best_salvo_vs_target_full_ex(board, mechs, mech_idx, None, t_idx, None, cap, None);
        let (mut edmg, mask, twist) = (salvo.edmg, salvo.mask, salvo.twist);
        if mask == 0 {
            continue;
        }
        let focus_mult = 1.0 + (1.0 - target.health_frac()) * 0.5;
        let loaded = crate::loads::switched(mechs, mech_idx, salvo.other_load);
        let plan = plan_aim(board, &loaded, mech_idx, t_idx, twist, false, mask, salvo.single_mask, focus_mult);
        if let Some(p) = &plan {
            edmg += if target.is_immobile() { p.edmg_delta } else { crate::aiming::score_delta(attacker, p) };
        }
        let score = edmg * focus_mult;
        if score > best_score {
            best_score = score;
            best = WeaponDeclaration {
                attacker_idx: mech_idx,
                target_idx: t_idx,
                torso_twist: twist,
                weapon_mask: mask,
                secondary_target_idx: None,
                secondary_weapon_mask: 0,
                aim: plan.map_or(NO_AIM, |p| p.aim),
                single_mask: plan.map_or(salvo.single_mask, |p| p.single_mask),
                bin: crate::combat::NO_BIN,
                other_load: plan.map_or(salvo.other_load, |p| salvo.other_load.then(p.switched, attacker)), x6: Default::default(),
            };
            salvo.name(&mut best);
        }
    }
    best
}

/// Physical attack declaration for `mechs[mech_idx]`, torso twist included.
pub fn choose_physical_declaration(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
) -> PhysicalDeclaration {
    best_physical(board, mechs, mech_idx).0
}

/// The physical attack and its value in damage points.
pub fn best_physical(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
) -> (PhysicalDeclaration, f32) {
    best_physical_prior(board,mechs,mech_idx,None)
}

/// The swings of built-in weapons, with each hit table (Core p.81), and of a club.
const PHYSICAL_WEAPONS: [(PhysicalKind, PhysTable); 7] = [
    (PhysicalKind::MeleeLeft, PhysTable::Full), (PhysicalKind::MeleeLeft, PhysTable::Punch), (PhysicalKind::MeleeLeft, PhysTable::Kick),
    (PhysicalKind::MeleeRight, PhysTable::Full), (PhysicalKind::MeleeRight, PhysTable::Punch), (PhysicalKind::MeleeRight, PhysTable::Kick),
    (PhysicalKind::Club, PhysTable::Full),
];

pub(crate) fn best_physical_prior(board:&Board,mechs:&[Mech],mech_idx:usize,
                                 prefix:Option<&crate::phase_history::PhysicalPrefix>) -> (PhysicalDeclaration,f32) {
    let attacker = &mechs[mech_idx];
    let mut best = PhysicalDeclaration {
        attacker_idx: mech_idx,
        target_idx: mech_idx,
        kind: PhysicalKind::None,
        physical_twist: attacker.torso_twist, table: crate::combat::PhysTable::Full, x6: Default::default(),
    };
    if !attacker.alive || attacker.prone || attacker.shutdown || attacker.pilot_unconscious {
        return (best, 0.0);
    }

    let twists: &[i8] = if attacker.twisted_in_weapon_phase {
        &[attacker.torso_twist]
    } else {
        attacker.physical_twists()
    };

    let mut best_val = 0.0f32;
    // Core pp.78-79: a unit that holds a charge or DFA makes that attack. A unit in the air is no target, and the
    // target of a charge or DFA cannot be pushed.
    if crate::attack_rules::on(crate::attack_rules::CHARGES | crate::attack_rules::DFA) && crate::charge_dfa::live_attack(board, mechs, mech_idx).is_some() {
        return (best, 0.0);
    }
    if (crate::melee6::armed(attacker, 0) || crate::melee6::armed(attacker, 1)
        || board.switches.on(crate::equipment_switches::BLADE_IN_PUNCH) || mechs.iter().any(|m| !m.x6_empty()))
        && crate::melee6::concerns(board, mechs, mech_idx) {
        return crate::bldhit6::better(board, mechs, mech_idx, crate::melee6::choose(board, mechs, mech_idx, prefix));
    }
    for (t_idx, target) in mechs.iter().enumerate() {
        if !target.alive || target.team == attacker.team || crate::charge_dfa::airborne(target) {
            continue;
        }
        if attacker.pos.distance(target.pos) != 1 {
            continue;
        }

        if let Some(tn) = kick_to_hit(board, attacker, target) {
            let p = prob_2d6(tn);
            let miss_risk = (1.0 - p) * crate::armour6::fall(attacker, attacker.fall_damage() as f32) * 0.35;
            let psr_bonus = if !target.prone { 2.5 } else { 0.0 };
            let val = p * (crate::armour6::physical(target, crate::quad6::kick_damage(attacker, target) as f32) + psr_bonus) - miss_risk
                + crate::terrain6::kick_gain(board, attacker, target, p);
            if val > best_val {
                best_val = val;
                best = PhysicalDeclaration {
                    attacker_idx: mech_idx,
                    target_idx: t_idx,
                    kind: crate::quad6::kick_kind(attacker, target),
                    physical_twist: attacker.torso_twist, table: crate::combat::PhysTable::Full, x6: Default::default(),
                };
            }
        }

        // Core p.83: a push is worth hit chance times the displacement's expected value, minus the change in the
        // attacker's own edge danger.
        let charged = crate::attack_rules::on(crate::attack_rules::CHARGES | crate::attack_rules::DFA)
            && crate::charge_dfa::targeted(mechs, t_idx);
        if crate::move_rules::on(crate::move_rules::PUSHES) && !charged {
            let push=match prefix {
                None=>crate::displace::push_to_hit(board,attacker,target),
                Some(p)=>crate::phase_history::push_to_hit_after(board,mechs,p,mech_idx,t_idx),
            };
            if let Some(tn) = push {
                let val = prob_2d6(tn) * crate::displace::push_value(board, mechs, mech_idx, t_idx);
                if val > best_val {
                    best_val = val;
                    best = PhysicalDeclaration {
                        attacker_idx: mech_idx,
                        target_idx: t_idx,
                        kind: PhysicalKind::Push,
                        physical_twist: attacker.torso_twist, table: crate::combat::PhysTable::Full, x6: Default::default(),
                    };
                }
            }
        }

        for &tw in twists {
            for (kind, table) in PHYSICAL_WEAPONS {
                let arm = kind.weapon().unwrap();
                if attacker.melee_weapon[arm] == crate::mech::MeleeWeapon::None {
                    continue;
                }
                let club = arm == crate::mech::HELD;
                let hit = if prefix.is_some() && club {
                    crate::phase_history::found_club_tn(board, attacker, target, tw)
                } else {
                    melee_to_hit_on(board, attacker, target, arm, tw, table)
                };
                if let Some(tn) = hit {
                    let p = prob_2d6(tn);
                    // Of these only a club forces a Piloting Skill Roll (Core p.79).
                    let psr_bonus = if club && !target.prone { 2.5 } else { 0.0 };
                    let damage = attacker.melee_damage(arm);
                    let val = p * (crate::armour6::physical(target, damage as f32) + psr_bonus + crate::load_worth::called_table(board, attacker, target, table, damage));
                    if val > best_val {
                        best_val = val;
                        best = PhysicalDeclaration {
                            attacker_idx: mech_idx,
                            target_idx: t_idx,
                            kind,
                            physical_twist: tw,
                            table, x6: Default::default(),
                        };
                    }
                }
            }

            let p_l = punch_to_hit_with_twist(board, attacker, target, 0, tw);
            let p_r = punch_to_hit_with_twist(board, attacker, target, 1, tw);
            let val_l = p_l.map_or(0.0, |tn| prob_2d6(tn) * crate::armour6::physical(target, attacker.punch_damage(0) as f32) * 1.15);
            let val_r = p_r.map_or(0.0, |tn| prob_2d6(tn) * crate::armour6::physical(target, attacker.punch_damage(1) as f32) * 1.15);
            let (kind, val) = match (p_l.is_some(), p_r.is_some()) {
                (true, true) => (PhysicalKind::PunchBoth, val_l + val_r),
                (true, false) => (PhysicalKind::PunchLeft, val_l),
                (false, true) => (PhysicalKind::PunchRight, val_r),
                (false, false) => (PhysicalKind::None, 0.0),
            };
            if val > best_val {
                best_val = val;
                best = PhysicalDeclaration {
                    attacker_idx: mech_idx,
                    target_idx: t_idx,
                    kind,
                    physical_twist: tw, table: crate::combat::PhysTable::Full, x6: Default::default(),
                };
            }
        }
    }
    crate::bldhit6::better(board, mechs, mech_idx, (best, best_val))
}

/// Core pp.82-83: a fired arm weapon rules out a push, or a punch or swing with that arm. Takes the weapons of one arm or
/// of both out of the declaration if the best physical attack gains more by it than they are expected to do.
pub fn free_arms_for_physical(board: &Board, mechs: &[Mech], decl: &mut WeaponDeclaration) {
    // Narc pods, and friends that a Nemesis pod puts on the line: every bot's fire passes here.
    crate::munition6::plan_loads(board, mechs, decl);
    crate::narc6::plan(board, mechs, decl);
    if !crate::move_rules::on(crate::move_rules::PUSHES) || !crate::move_rules::on(crate::move_rules::FREE_ARMS) {
        return;
    }
    let i = decl.attacker_idx;
    let loaded = crate::loads::switched(mechs, i, decl.other_load);
    let mechs = &loaded[..];
    let a = &mechs[i];
    if !a.alive || a.prone || a.shutdown || a.pilot_unconscious {
        return;
    }
    let all = decl.weapon_mask | decl.secondary_weapon_mask;
    let arms = [LOC_LA, LOC_RA].map(|l| (0..a.num_weapons as usize)
        .filter(|&w| all & (1 << w) != 0 && a.weapons[w].arm() == Some(l))
        .fold(0u32, |m, w| m | (1 << w)));
    if arms == [0; 2] || !mechs.iter().any(|e| e.alive && e.team != a.team && e.pos.distance(a.pos) == 1) {
        return;
    }
    // The best physical attack if the weapons of `mask` do not fire.
    let physical = |mask: u32| {
        let mut fired = mechs.to_vec();
        for (k, arm) in arms.iter().enumerate() {
            fired[i].arm_fired_this_turn[k] |= arm & !mask != 0;
        }
        best_physical(board, &fired, i).1
    };
    let value = |fired: u32| {
        let targets = [Some(decl.target_idx), decl.secondary_target_idx];
        let mut heats = targets.map(|t| crate::heat_worth::Heats::on(board, &mechs[t.unwrap_or(decl.target_idx)]));
        let mut sum = 0.0f32;
        for w in (0..a.num_weapons as usize).filter(|w| fired >> w & 1 == 1) {
            let primary = decl.weapon_mask & (1 << w) != 0;
            let t = if primary { decl.target_idx } else { decl.secondary_target_idx.unwrap_or(decl.target_idx) };
            if let Some((tn, _, indirect)) = weapon_to_hit_full(board, mechs, i, t, w, decl.posture(), !primary) {
                let wt = a.weapons[w].wtype;
                sum += prob_2d6(tn) * crate::fire6::expected(board, mechs, a, &mechs[t], w, decl.x6().shots[w], indirect);
                if crate::narc6::is_launcher(wt) {
                    sum += crate::narc6::declared_value(board, mechs, decl, w, t, !primary);
                }
                sum += heats[usize::from(!primary)].add(wt, prob_2d6(tn));
            }
        }
        sum
    };
    let (now, whole) = (physical(0), value(arms[0] | arms[1]));
    // Reversed arms bar every attack with an arm and turn back together (Core p.62).
    let reversed = decl.torso_twist == crate::combat::ARMS_REVERSED;
    if reversed && a.x6().tag_posture {
        return; // reversed for the shot with TAG, and so for the turn
    }
    let mut best = (0.0f32, 0u32);
    for mask in [arms[0] | arms[1], arms[0], arms[1]] {
        if mask == 0 || reversed && mask != arms[0] | arms[1] {
            continue;
        }
        let gain = physical(mask) - now;
        let net = gain - (whole - value((arms[0] | arms[1]) & !mask));
        if gain > 0.0 && net > best.0 {
            best = (net, mask);
        }
    }
    let arm_mask = best.1;
    if arm_mask != 0 {
        if reversed {
            decl.torso_twist = 0; // arms kept free are not reversed either (Core p.62)
        }
        decl.weapon_mask &= !arm_mask;
        decl.secondary_weapon_mask &= !arm_mask;
        decl.single_mask &= !arm_mask;
        decl.other_load = decl.other_load.only(!arm_mask);
        for w in 0..MAX_WEAPONS {
            if arm_mask & (1 << w) != 0 {
                decl.aim[w] = crate::combat::AIM_NONE;
                if new_shooter(a) {
                    decl.bin[w] = crate::combat::BIN_AUTO;
                    decl.x6_mut().clear(w);
                }
            }
        }
        if decl.weapon_mask == 0 && decl.secondary_weapon_mask != 0 {
            // the secondary target becomes the primary
            decl.target_idx = decl.secondary_target_idx.unwrap_or(decl.target_idx);
            decl.weapon_mask = decl.secondary_weapon_mask;
            decl.secondary_weapon_mask = 0;
            decl.secondary_target_idx = None;
        }
        if decl.secondary_weapon_mask == 0 {
            decl.secondary_target_idx = None;
        }
        crate::move_rules::count(crate::move_rules::C_ARMS_FREE);
    }
}

/// `free_arms_for_physical` for every declaration of a volley.
pub fn free_arms_for_physical_all(board: &Board, mechs: &[Mech], decls: &mut [WeaponDeclaration]) {
    for d in decls.iter_mut() {
        free_arms_for_physical(board, mechs, d);
    }
}

/// A plain weapon's potential is independent of the move. Special rounds
/// (notably Inferno) may depend on movement heat, so evaluate those at the pose.
pub fn fixed_preferred_range(mech: &Mech) -> Option<f32> {
    (!new_shooter(mech)).then(|| preferred_range(mech))
}

/// Preferred distance in hexes, from the remaining weapons.
pub fn preferred_range(mech: &Mech) -> f32 {
    let mut weight_sum = 0.0f32;
    let mut range_sum = 0.0f32;
    let new = new_shooter(mech);
    for i in 0..(mech.num_weapons as usize) {
        if !mech.weapon_ready(i) {
            continue;
        }
        let s = mech.weapons[i].wtype.spec();
        let special = if new { crate::fire6::potential(mech, i, None) } else { None };
        let dmg = special.unwrap_or_else(|| mech.weapons[i].wtype.expected_damage_on_hit());
        let ideal = if s.min_range >= 6 {
            (s.min_range + 2) as f32
        } else if s.min_range >= 3 {
            (s.short_range) as f32
        } else {
            (s.short_range).min(3) as f32
        };
        weight_sum += dmg;
        range_sum += dmg * ideal;
    }
    if weight_sum > 0.0 {
        range_sum / weight_sum
    } else {
        1.0
    }
}

/// One-ply score of a candidate move.
pub fn score_move_candidate(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    cand: &MoveCandidate,
) -> f32 {
    let mut hyp = mechs[mech_idx];
    let mut los_cache = LosCache::default();
    los_cache.reset(board, mechs.len());
    let mut out_spotters = [None; crate::mech::MOST_UNITS];
    let my_team = hyp.team;
    for (e_idx, enemy) in mechs.iter().enumerate().take(crate::mech::MOST_UNITS) {
        if e_idx != mech_idx && enemy.alive && enemy.team != my_team {
            out_spotters[e_idx] = find_indirect_spotter_mod(board, mechs, mech_idx, e_idx);
        }
    }
    score_move_candidate_with_ctx(
        board,
        mechs,
        mech_idx,
        cand,
        &mut hyp,
        &mut los_cache,
        &out_spotters,
    )
}

pub fn score_move_candidate_with_ctx(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    cand: &MoveCandidate,
    hyp: &mut Mech,
    los_cache: &mut LosCache,
    out_spotters: &[Option<i32>; crate::mech::MOST_UNITS],
) -> f32 {
    score_with_salvos(board, mechs, mech_idx, cand, hyp, los_cache, out_spotters,
        &|a, t, los, spot, ecm| best_salvo_vs_target_precomputed(board, a, t, 13, los, spot, ecm).0)
}

/// Same score with a caller's exact salvo calculator. Both directions use
/// the same board and heat cap of 13 for the whole menu.
pub fn score_with_salvos(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    cand: &MoveCandidate,
    hyp: &mut Mech,
    los_cache: &mut LosCache,
    out_spotters: &[Option<i32>; crate::mech::MOST_UNITS],
    salvo: &impl Fn(&Mech, &Mech, LosResult, Option<i32>, EcmFlags) -> f32,
) -> f32 {
    let orig = &mechs[mech_idx];
    crate::bldhit6::put(hyp, (cand.dest, cand.x6().stand));
    hyp.facing = cand.facing;
    hyp.move_mode = cand.mode;
    hyp.hexes_moved = cand.hexes_moved;
    hyp.movement_heat = cand.heat;
    hyp.prone = cand.end_prone;

    let pref_r = preferred_range(&hyp);
    let dest_hex = crate::bldbridge6::underfoot(board, hyp);

    let mut out_dmg = 0.0f32;
    let mut out_phys = 0.0f32;
    let mut in_dmg = 0.0f32;
    let mut min_dist = 999i32;
    let mut rear_exposed = false;
    let mut any_los = false;
    let mut best_target_arc_bonus = 0.0f32;

    let fields = crate::ecm6::movement(board, mechs);
    for (e_idx, base_enemy) in mechs.iter().enumerate() {
        if e_idx == mech_idx || !base_enemy.alive || base_enemy.team == orig.team {
            continue;
        }
        let enemy = expected_unmoved_posture(base_enemy);
        let dist = cand.dest.distance(enemy.pos);
        if dist < min_dist {
            min_dist = dist;
        }

        let los_out = los_cache.unit_out(board, hyp, e_idx, &enemy);
        let spot_out = if !los_out.has_los && e_idx < crate::mech::MOST_UNITS {
            out_spotters[e_idx]
        } else {
            None
        };
        let e_under_ecm = fields(hyp, &enemy);

        let edmg = salvo(hyp, &enemy, los_out, spot_out, e_under_ecm);
        let focus = 1.0 + (1.0 - enemy.health_frac()) * 0.35;
        if edmg * focus > out_dmg {
            out_dmg = edmg * focus;
        }
        if edmg > 0.0 {
            any_los = true;
            if hit_arc(enemy.pos, enemy.facing, cand.dest) == Arc::Rear {
                best_target_arc_bonus = best_target_arc_bonus.max(4.0);
            }
        }

        if dist == 1 && !hyp.prone && !crate::melee6::outgoing(board, hyp, &enemy, &mut out_phys) {
            if let Some(ktn) = kick_to_hit(board, &hyp, &enemy) {
                let kv = prob_2d6(ktn) * (crate::armour6::physical(&enemy, crate::quad6::kick_damage(hyp, &enemy) as f32) + 2.0);
                if kv > out_phys {
                    out_phys = kv;
                }
            }
        }

        let los_in = los_cache.unit_in(board, hyp, e_idx, &enemy);
        let spot_in = if !los_in.has_los && has_ready_lrm(&enemy) {
            los_cache.spotter_mod_at(board, mechs, enemy.team, e_idx, crate::bld6::place(hyp), hyp.prone)
        } else {
            None
        };
        let att_under_ecm = fields(&enemy, hyp);
        let idmg = salvo(&enemy, hyp, los_in, spot_in, att_under_ecm);
        let our_arc = hit_arc(cand.dest, cand.facing, enemy.pos);
        let arc_mult = match our_arc {
            Arc::Rear => {
                if los_in.has_los {
                    rear_exposed = true;
                }
                1.85
            }
            Arc::Left | Arc::Right => 1.10,
            Arc::Front => 1.0,
        };
        in_dmg += idmg * arc_mult;

        if dist == 1 && !enemy.prone {
            let kick = kick_to_hit(board, &enemy, &hyp)
                .map(|ktn| prob_2d6(ktn) * (crate::armour6::physical(hyp, crate::quad6::kick_damage(&enemy, hyp) as f32) + 1.5));
            if let Some(kd) = crate::melee6::threat(board, &enemy, hyp, kick) {
                in_dmg += kd;
            }
        }
    }

    if !board.incoming.is_empty() {
        in_dmg += crate::artillery_plan::exposure(board, mechs, mech_idx, hyp);
    }
    out_dmg += crate::artillery_plan::pose(board, mechs, mech_idx, hyp, &[]);
    let mut score = (out_dmg + out_phys) * 1.25 - in_dmg * 1.05 + best_target_arc_bonus;

    if min_dist < 999 {
        let range_err = ((min_dist as f32) - pref_r).abs();
        score -= range_err * if any_los { 0.35 } else { 1.2 };
    }

    if dest_hex.shelter(hyp.prone) == 1 {
        score += 1.0;
    } else if dest_hex.shelter(hyp.prone) >= 2 {
        score += 1.8;
    }
    score += (dest_hex.elevation as f32) * 0.45;
    score += (cand.tmm() as f32) * 0.55;

    if hyp.heat >= 6 && dest_hex.water >= 1 && hyp.leg_heat_sinks > 0 {
        score += 1.5;
    }

    if rear_exposed {
        score -= 3.5;
    }
    if cand.end_prone {
        score -= 4.0;
    }
    if let Some(risk) = crate::fall_risk::charge(board, mechs, mech_idx, cand, 1.05, 2.0) {
        score -= risk;
    } else {
        if cand.mode == crate::mech::MoveMode::Run && cand.entered_water {
            score -= 2.0; // Core pp.45, 51: running into water forces a roll
        }
        score -= 2.0 * f32::from(crate::ground::count(board, &mechs[mech_idx], cand) + crate::ground::price(board, &mechs[mech_idx], cand)); // Core p.122
        if cand.mode == crate::mech::MoveMode::Run && (hyp.gyro_forces_running_psr() || hyp.legs_forcing_running_psr() > 0) {
            score -= 3.0;
        }
        if cand.mode == crate::mech::MoveMode::Jump && (hyp.gyro_hits > 0 || hyp.legs_forcing_landing_psr() > 0) {
            score -= 3.0;
        }
    }
    if crate::c3net6::linked(hyp) {
        score += crate::c3net6::eye_value(board, mechs, mech_idx, hyp);
    }
    score -= (cand.heat as f32) * 0.15;
    if cand.x6().unjam {
        score += crate::ac6::unjam_value(orig, cand);
    }
    if hyp.has_ecm && !hyp.x6_empty() {
        score += crate::ecm6::cover_value(board, mechs, mech_idx, hyp);
    }
    score -= 1.05 * crate::bldmove6::price(board, mechs, orig, hyp, cand);
    // Core pp.83, 114: chance of being pushed off the map times the unit's worth.
    if crate::move_rules::on(crate::move_rules::PUSH_DANGER) {
        score -= 1.05 * crate::displace::remaining_points(hyp) * crate::displace::push_off_danger(board, mechs, mech_idx, hyp);
    }

    score
}

/// Select the best move for `mechs[mech_idx]`.
pub fn choose_move(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    scratch: &mut MoveScratch,
    cand_buf: &mut Vec<MoveCandidate>,
) -> MoveCandidate {
    enumerate_moves(board, mechs, mech_idx, scratch, cand_buf);
    crate::bldmove6::settle_failures(board, mechs, mech_idx, cand_buf);
    choose_listed(board, mechs, mech_idx, cand_buf,
        &|a, t, los, spot, ecm| best_salvo_vs_target_precomputed(board, a, t, 13, los, spot, ecm).0)
}

/// Select from an already enumerated menu, after settling building failure variants.
pub fn choose_listed(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    cand_buf: &[MoveCandidate],
    salvo: &impl Fn(&Mech, &Mech, LosResult, Option<i32>, EcmFlags) -> f32,
) -> MoveCandidate {
    if cand_buf.is_empty() {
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
    if cand_buf.len() == 1 {
        return cand_buf[0];
    }

    let mut los_cache = LosCache::default();
    los_cache.reset(board, mechs.len());
    let mut out_spotters = [None; crate::mech::MOST_UNITS];
    let my_team = mechs[mech_idx].team;
    for (e_idx, enemy) in mechs.iter().enumerate().take(crate::mech::MOST_UNITS) {
        if e_idx != mech_idx && enemy.alive && enemy.team != my_team {
            out_spotters[e_idx] = find_indirect_spotter_mod(board, mechs, mech_idx, e_idx);
        }
    }

    let mut best_idx = 0usize;
    let mut best_score = f32::NEG_INFINITY;
    let mut scored = Vec::with_capacity(cand_buf.len());
    let mut hyp = mechs[mech_idx];
    for (i, cand) in cand_buf.iter().enumerate() {
        // The Pretender never chooses a charge or DFA.
        if cand.run_path.attack().is_some() {
            continue;
        }
        let s = score_with_salvos(
            board,
            mechs,
            mech_idx,
            cand,
            &mut hyp,
            &mut los_cache,
            &out_spotters,
            salvo,
        );
        scored.push((s, i));
    }
    crate::boosters::weigh(&mechs[mech_idx], cand_buf, &mut scored, None, 1.05, |v| v as f32);
    for (s, i) in scored {
        if s > best_score {
            best_score = s;
            best_idx = i;
        }
    }
    cand_buf[best_idx]
}

/// One complete turn with both sides controlled by the bot.
pub fn run_bot_turn(state: &mut GameState, scratch: &mut MoveScratch, cand_buf: &mut Vec<MoveCandidate>) {
    run_bot_turn_report(state, scratch, cand_buf, |_,_,_,_| {});
}

/// One movement command. A stop costs nothing more and keeps the path already paid.
#[derive(Clone,Copy,Debug)]
pub struct NativeMovement {
    pub actor: usize,
    pub action: MoveCandidate,
    pub menu_index: Option<usize>,
    pub menu_len: usize,
    pub stop: bool,
    pub complete: bool,
    pub paid: u8,
}

/// Keeps the chosen endpoint. A controller can record the commands but not change the move or see future dice.
pub fn run_bot_turn_report(
    state: &mut GameState, scratch: &mut MoveScratch, cand_buf: &mut Vec<MoveCandidate>,
    mut report:impl FnMut(u32, &Mech, &Mech, NativeMovement),
) {
    if state.turn>0 {
        crate::combat::begin_ordinary_round(&mut state.mechs);
    } else {
        crate::bldfall6::begin_game(&mut state.board, &mut state.mechs, &mut state.rng);
        for m in state.mechs.iter_mut() {
            check_pilot_wakeup(m,state.board.switches,&mut state.rng);
        }
    }
    state.turn += 1;

    let (loser, winner) = state.board.initiative.roll(&mut state.rng);
    let order = compute_movement_order(&state.mechs, loser, winner);
    crate::steps6::before_movement(state.turn == 1, &state.board, &mut state.mechs, loser, &mut crate::steps6::Shared);
    for idx in order {
        if !state.mechs[idx].alive {
            continue;
        }
        let mv = choose_move(&state.board, &state.mechs, idx, scratch, cand_buf);
let before=state.mechs[idx];
        let mut pending=None;
        let mut paid=0;
        let complete=crate::movement::commit_windowed(state,idx,mv,&mut pending,&mut paid);
        report(state.turn,&before,&state.mechs[idx],NativeMovement{
            actor:idx,action:mv,menu_index:cand_buf.iter().position(|x|*x==mv),menu_len:cand_buf.len(),
            stop:false,complete,paid,
        });
        if let Some(window)=pending{
            let interrupted=state.mechs[idx];
            let mut responses=Vec::new();
            window.menu(state,&mut responses);
            let stop=responses[0];
            assert!(stop.end_prone && !stop.attempt_stand && stop.mp_spent==paid
                && stop.dest==interrupted.pos && stop.facing==interrupted.facing);
            let finished=crate::movement::commit_windowed(state,idx,stop,&mut pending,&mut paid);
            assert!(finished && pending.is_none());
            report(state.turn,&interrupted,&state.mechs[idx],NativeMovement{
                actor:idx,action:stop,menu_index:Some(0),menu_len:responses.len(),
                stop:true,complete:finished,paid,
            });
        }
    }

    crate::steps6::before_fire(&mut state.board, &mut state.mechs, loser, &mut crate::steps6::Shared, &mut state.rng);
    let mut w_decls = Vec::with_capacity(state.mechs.len());
    for i in 0..state.mechs.len() {
        if state.mechs[i].alive {
            w_decls.push(choose_weapon_declaration(&state.board, &state.mechs, i));
        }
    }
    let slots=crate::combat::compute_fire_order(&state.mechs,loser,winner);
    // Stable: keeps the policy's order per actor. Omitted actors may have empty declarations.
    w_decls.sort_by_key(|d|slots.iter().position(|&i| i==d.attacker_idx).unwrap_or(usize::MAX));
    resolve_weapon_phase(&mut state.board, &mut state.mechs, &w_decls, &mut state.rng);
    crate::fire_smoke::end_ranged_phase(&mut state.board); // p.123

    crate::combat::clear_phase_damage(&mut state.mechs);
    crate::steps6::before_physical(&state.board, &mut state.mechs, loser, &mut crate::steps6::Shared);
    let mut p_decls = Vec::with_capacity(state.mechs.len());
    for i in 0..state.mechs.len() {
        if state.mechs[i].alive {
            p_decls.push(choose_physical_declaration(&state.board, &state.mechs, i));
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
    crate::fire_smoke::end_turn(&mut state.board); // p.102
    crate::combat::queue_submerged_injury(&mut crate::terrain6::Land::own(&mut state.board),&mut state.mechs,&mut state.rng);
    crate::combat::recover_end_pilots(&mut state.mechs,state.board.switches,&mut state.rng);
    crate::combat::after_wake_checks(&mut state.mechs,&mut state.rng);
    if state.winner().is_none() {
        crate::steps6::run(crate::steps6::Step::End, &state.board, &mut state.mechs, loser, &mut crate::steps6::Shared);
    }
    crate::ground::next_round(&state.board, &mut state.mechs, &mut state.rng);
}

/// A game of up to `max_turns` turns. Returns `(winner, turns_played)`.
pub fn run_bot_game(
    state: &mut GameState,
    max_turns: u32,
    scratch: &mut MoveScratch,
    cand_buf: &mut Vec<MoveCandidate>,
) -> (u8, u32) {
    for _ in 0..max_turns {
        if let Some(w) = state.winner() {
            return (w, state.turn);
        }
        run_bot_turn(state, scratch, cand_buf);
    }
    // At max_turns the side with the larger remaining health fraction wins
    let h0: f32 = state.mechs.iter().filter(|m| m.team == 0).map(|m| m.health_frac()).sum();
    let h1: f32 = state.mechs.iter().filter(|m| m.team == 1).map(|m| m.health_frac()).sum();
    let w = if h0 > h1 { 0 } else if h1 > h0 { 1 } else { 2 };
    (w, state.turn)
}

#[test]
fn large_sight_tables_bound_storage_and_do_not_alias() {
    use crate::bld6::GROUND;
    let mut cache = LosCache::new(100_000, 200);
    for (w,h) in [(128,128),(200,200),(400,250),(5,20000),(20000,5)] {
        let mut b = Board::new_flat(w,h);
        b.get_mut(Coord::new(0,0)).woods = 2;
        cache.reset(&b, 256);
        assert_eq!(cache.out_vals.len(), LosCache::SLOTS);
        let point = |n: i32| (Coord::new((n % i32::from(w)) as i16, (n / i32::from(w)) as i16), GROUND);
        let at = point(1);
        // A displacement of 128 hexes is one complete table with 256 units.
        for n in [0,128,0] {
            let p = point(n);
            for out in [true,false] {
                let expected = if out { crate::los::place_los(&b,p,false,at,false) }
                    else { crate::los::place_los(&b,at,false,p,false) };
                assert_eq!(cache.line(&b,out,p,false,255,at,false),expected);
            }
        }
    }
}
