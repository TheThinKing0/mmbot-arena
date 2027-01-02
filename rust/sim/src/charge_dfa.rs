//! Charge (Core p.78) and death from above (DFA, pp.79-81): declared as the last action of a move, resolved in the
//! Physical Attack Phase, displaced after all attacks (p.76).
use crate::charge::ChargeOrder;
use crate::combat::{prob_2d6, PhysicalDeclaration, PhysicalKind};
use crate::hex::{Board, Coord};
use crate::mech::{Mech, MoveMode};
use crate::movement::{MoveCandidate, RunPath};

pub const CHARGE: u8 = 1;
pub const DFA: u8 = 2;

#[inline]
fn floor(board: &Board, c: Coord) -> i32 {
    i32::from(board.get(c).floor_elevation())
}

/// Core pp.76, 78-80. An automatic miss still occupies the declaration
/// and its target until resolution. A genuine cancellation frees both.
#[inline]
pub(crate) fn pending(m: &Mech) -> Option<ChargeOrder> {
    m.charge.filter(|o| m.alive && !o.resolved_or_cancelled_live())
}

pub(crate) fn targeted(mechs: &[Mech], target: usize) -> bool {
    mechs.iter().any(|m| pending(m).is_some_and(|o| o.target_idx == target))
}

/// Something moved the target of the order from its hex, by a domino effect say: the attack fails (Core pp.78, 80; Xotl on forum
/// thread 79023, ruling of 28 December 2026). The attacker makes no other physical attack.
#[inline]
pub(crate) fn target_left(o: &ChargeOrder, t: &Mech) -> bool {
    crate::attack_rules::on(crate::attack_rules::CANCEL_IF_MOVED) && t.alive && t.id == o.target_id && t.pos != o.target_pos
}

pub(crate) fn down(m: &Mech) -> bool {
    m.prone || m.shutdown || m.pilot_unconscious
}

/// The level `m` stands on.
#[inline]
fn stands(board: &Board, m: &Mech) -> i32 {
    i32::from(crate::bld6::floor(board, m))
}

/// Core pp.78-79: the target must be an enemy 'Mech that has finished its movement or is immobile, makes no charge or
/// DFA itself, and is not already the target of one.
pub fn target_ok(mechs: &[Mech], attacker: usize, target: usize) -> bool {
    let (a, t) = (&mechs[attacker], &mechs[target]);
    if target == attacker || !t.alive || t.team == a.team || pending(t).is_some() {
        return false;
    }
    if t.walk_on != 0 || !(t.is_immobile() || (t.moved_this_turn && t.mwin.is_none())) {
        return false;
    }
    !targeted(mechs, target)
}

/// The unit may declare a charge or DFA this move.
fn attacker_ok(m: &Mech) -> bool {
    m.alive && !m.moved_this_turn && m.charge.is_none() && m.mwin.is_none() && !m.is_immobile() && !m.stuck && !m.has_destroyed_gyro()
}

/// Charge target number (Core pp.77-78): Piloting, plus Piloting minus target Piloting (4 if immobile), attacker and
/// target movement, woods in the target hex, a building that hides the target (p.136). Partial cover is ignored. `None` above 12.
pub fn charge_tn(board: &Board, attacker: &Mech, mode: MoveMode, target: &Mech) -> Option<i32> {
    if target.prone && !target.is_superheavy() {
        return None;
    }
    let pilot = i32::from(attacker.piloting);
    let tgt_p = if target.is_immobile() { 4 } else { i32::from(target.piloting) };
    let amm = match mode {
        MoveMode::Run => 2,
        MoveMode::Walk => 1,
        _ => 0,
    };
    let wet = i32::from(crate::game_rules::on(crate::game_rules::DISPLACEMENT_ORDER) && !crate::game_rules::on(crate::game_rules::PLAYER_CHOICES) && crate::bldsight6::water(board, target) == 1);
    let tn = pilot + (pilot - tgt_p) + amm + attacker.sensor_physical_mod() + attacker.industrial_attack_mod() + attacker.physical_mod(target) + target.tmm() + crate::probe::target_cover(board, attacker, target) + wet
        + crate::bldhit6::target_mod(board, target, true)
        + crate::gear6::legs_mod(attacker);
    (tn <= 12).then_some(tn)
}

/// DFA target number (Core pp.77, 80): Piloting, the comparative modifier, +3 for jumping, target modifiers. Terrain
/// is ignored. `None` above 12.
pub fn dfa_tn(attacker: &Mech, target: &Mech) -> Option<i32> {
    let pilot = i32::from(attacker.piloting);
    let tgt_p = if target.is_immobile() { 4 } else { i32::from(target.piloting) };
    let tn = pilot + (pilot - tgt_p) + 3 + attacker.sensor_physical_mod() + attacker.industrial_attack_mod() + attacker.physical_mod(target) + crate::combat::target_state_mod(target, 1);
    (tn <= 12).then_some(tn)
}

/// Core p.78: attacker tons / 5 x (TMM + 1), rounded up at the end; `hexes` includes the target's hex.
pub fn charge_damage(attacker_tons: u8, hexes: u8) -> u32 {
    let tmm = MoveCandidate::tmm_for(MoveMode::Walk, hexes) as u32;
    (u32::from(attacker_tons) * (tmm + 1)).div_ceil(5)
}

/// Core p.78: the charger takes 1 point per 10 tons of the target, rounded up.
pub fn charge_self_damage(target_tons: u8) -> u32 {
    u32::from(target_tons).div_ceil(10)
}

/// Core p.80: attacker tons / 10 x 3, rounded up at the end.
pub fn dfa_damage(attacker_tons: u8) -> u32 {
    (u32::from(attacker_tons) * 3).div_ceil(10)
}

/// Core p.80: the DFA attacker takes its tons / 5, rounded up, on the Kick Location Table.
pub fn dfa_self_damage(attacker_tons: u8) -> u32 {
    u32::from(attacker_tons).div_ceil(5)
}

/// Core pp.77, 127: a fully submerged 'Mech (standing in Depth 2+, prone in Depth 1+) cannot be the target of a DFA.
pub fn dfa_target_submerged(board: &Board, t: &Mech) -> bool {
    let w = crate::bldsight6::water(board, t);
    crate::attack_rules::on(crate::attack_rules::NO_DFA_ON_SUBMERGED) && w >= t.height_levels()
}

/// Core p.77: a charge may target a standing 'Mech up to one level higher or lower, and a fully submerged one only
/// from underwater.
fn charge_levels_ok(board: &Board, attacker: &Mech, from: Coord, target: &Mech) -> bool {
    let d = stands(board, target) - floor(board, from);
    if target.is_superheavy() && d!=0 {
        if crate::big_meks::contact(target.prone,i32::from(d),crate::combat::PhysicalKind::Charge).is_none(){return false;}
    } else if d.abs() > 1 {
        return false;
    }
    // Core pp.77, 240. The charger stands on the approach surface, even if it began the move prone.
    let height = 2 + u8::from(attacker.is_superheavy());
    !(crate::bldsight6::water(board, target) >= target.height_levels() && board.get(from).water < height)
}

/// Append unit `idx`'s charge and DFA entries to its move menu `out`. `sources` are extra approach paths; their
/// charges are added only where no offered charge equals or beats them.
pub fn append_attacks(board: &Board, mechs: &[Mech], idx: usize, sources: &[MoveCandidate], out: &mut Vec<MoveCandidate>) {
    let m = &mechs[idx];
    if !attacker_ok(m) {
        return;
    }
    let targets: Vec<usize> = (0..mechs.len()).filter(|&t| target_ok(mechs, idx, t)).collect();
    if targets.is_empty() {
        return;
    }
    if crate::attack_rules::on(crate::attack_rules::CHARGES) {
        append_charges(board, mechs, idx, &targets, sources, out);
    }
    if crate::attack_rules::on(crate::attack_rules::DFA) {
        append_dfas(board, mechs, idx, &targets, out);
    }
}

fn append_charges(board: &Board, mechs: &[Mech], idx: usize, targets: &[usize], sources: &[MoveCandidate],
    out: &mut Vec<MoveCandidate>) {
    let m = &mechs[idx];
    let walk = m.effective_walk_mp();
    let run = if m.run_only { crate::boosters::run_limit(m) } else { m.effective_run_mp() };
    let max_elev: i8 = if m.has_hip_or_leg_level_restriction() { 1 } else { 2 };
    let n = out.len();
    let mut seen: Vec<(Coord, u8, MoveMode, usize, u8, u8)> = Vec::new();
    // approaches that differ in modifiers or piloting rolls are separate choices
    let paths = crate::game_rules::on(crate::game_rules::PATHS);
    // Each offered charge per (hex, facing, target): (mode rank, hexes, rolls). Damage counts hexes since the last
    // direction change (Core pp.63, 78).
    let mut offered: Vec<(Coord, u8, usize, u8, u8, u8)> = Vec::new();
    let mut order: Vec<usize> = (0..sources.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(sources[i].hexes_moved), sources[i].mp_spent, i));
    for k in 0..n + sources.len() {
        let from_source = k >= n;
        let c = if from_source { sources[order[k - n]] } else { out[k] };
        // Core p.78: no jump, and the unit must stand in the approach hex. A walking approach may step backward;
        // hexes count from the last reversal (p.63)
        let back = c.run_path.has_backward();
        if c.end_prone || (back && !crate::game_rules::on(crate::game_rules::PLAYER_CHOICES)) || c.run_path.attack().is_some() {
            continue;
        }
        if !matches!(c.mode, MoveMode::Walk | MoveMode::Run | MoveMode::Stationary) || m.prone && !c.attempt_stand {
            continue;
        }
        let ahead = c.dest.neighbor(c.facing);
        for &t in targets {
            let tm = &mechs[t];
            if tm.pos != ahead || tm.prone && !(tm.is_superheavy() && floor(board,tm.pos)==floor(board,c.dest)-1) || !charge_levels_ok(board, m, c.dest, tm) {
                continue;
            }
            // `has_records`: a search copy too, whose hexes are surfaces.
            let enter = if board.has_records() {
                crate::bldhit6::entry_mp(board.site(c.dest), board.site(tm.pos), max_elev, m)
            } else {
                crate::movement::plain_step(board.get(c.dest), board.get(tm.pos), max_elev, m)
            };
            let Some(enter) = enter else { continue };
            let total = u16::from(c.mp_spent) + u16::from(enter);
            let (mode, boost) = if c.mode != MoveMode::Run && total <= u16::from(walk) {
                (MoveMode::Walk, 0)
            } else if total <= u16::from(run) {
                (MoveMode::Run, 0)
            } else if let Some(t) = crate::boosters::tiers(m).find(|t| total <= u16::from(t.1)) {
                (MoveMode::Run, t.0)
            } else {
                continue;
            };
            if back && mode == MoveMode::Run {
                continue; // p.44: no backward step while running
            }
            let hexes = if back { c.run_path.segment(c.hexes_moved, false) } else { c.hexes_moved + 1 };
            let alt = if paths {
                // a walk that the entry step turns into a run rolls for its turns in mud
                let as_run = if mode == c.mode { 0 } else { crate::ground::mud_turns(board, m, &MoveCandidate { mode, ..c }) };
                (MoveCandidate::tmm_for(MoveMode::Walk, hexes) as u8, crate::move_paths::path_cost(board, m, &c) + as_run)
            } else {
                (0, 0)
            };
            let mr = if mode == MoveMode::Run { 1 + boost.count_ones() as u8 } else { 0 };
            if from_source && offered.iter().any(|&(d, f, tt, qm, qh, qr)| d == c.dest && f == c.facing && tt == t
                && qm <= mr && qh >= hexes && qr <= alt.1) {
                continue;
            }
            if seen.contains(&(c.dest, c.facing, mode, t, alt.0, alt.1)) && !from_source {
                continue;
            }
            seen.push((c.dest, c.facing, mode, t, alt.0, alt.1));
            if !sources.is_empty() {
                offered.push((c.dest, c.facing, t, mr, hexes, alt.1));
            }
            // A walk that the entry step turns into a run makes its water entries as a run (Core p.45).
            let water = if mode == MoveMode::Run {
                c.entered_water || c.run_path.entries(m.pos, m.facing, c.attempt_stand).any(|(p, _)| board.get(p).water > 0)
            } else {
                c.entered_water
            };
            out.push(MoveCandidate {
                mode,
                hexes_moved: hexes,
                mp_spent: total as u8,
                heat: if mode == MoveMode::Run { 2 } else { 1 },
                entered_water: water,
                run_path: c.run_path.with_attack(CHARGE, t),
                boost,
                ..c
            });
            crate::melee6::charge_entries(m, out);
        }
    }
}

/// Core p.50: Jumping MP from the unit's hex; no leg jets in Depth 1, none at all in Depth 2+.
fn dfa_jump_mp(board: &Board, m: &Mech) -> u8 {
    if m.has_mechanical_jump() { return 0; }
    if crate::attack_rules::on(crate::attack_rules::NO_LEG_JETS_IN_WATER) { crate::movement::launch_mp(m, if board.has_bld() { crate::bldbridge6::underfoot(board, m) } else { board.get(m.pos) }) } else { m.effective_jump_mp() }
}

/// Core pp.50, 79: empty hexes next to the target on a shortest jump path into its hex, with no hex on the path above
/// start level + Jumping MP.
pub fn dfa_origins(board: &Board, mechs: &[Mech], idx: usize, target: usize) -> Vec<Coord> {
    let m = &mechs[idx];
    let t = &mechs[target];
    let jump = i32::from(dfa_jump_mp(board, m));
    let d = m.pos.distance(t.pos);
    let mut out = Vec::new();
    if jump == 0 || d < 1 || d > jump || m.prone || crate::bldsight6::water(board, m) >= 2 || dfa_target_submerged(board, t)
        || !crate::bldhit6::dfa_target(board, t) {
        return out;
    }
    let ceiling = stands(board, m) + jump;
    let height = i32::from(t.height_levels());
    if stands(board, t) + height > ceiling {
        return out;
    }
    // shortest-path reachability within the ceiling
    // Buildings: the surfaces a jump crosses (Core p.132); the heights of the two units come from the real board.
    let crossed = crate::bldmove6::jump_board(board, m);
    let crossed = crossed.as_ref().unwrap_or(board);
    let ok = |c: Coord| board.in_bounds(c) && !board.get(c).impassable && floor(crossed, c) <= ceiling;
    if board.get(t.pos).impassable || d == 1 && !ok(t.pos) {
        return out;
    }
    let mut layer = vec![m.pos];
    let mut reach = vec![m.pos];
    for r in 1..d {
        let mut next = Vec::new();
        for &h in &layer {
            for dir in 0..6 {
                let c = h.neighbor(dir);
                if ok(c) && m.pos.distance(c) == r && t.pos.distance(c) == d - r && !next.contains(&c) {
                    next.push(c);
                }
            }
        }
        reach.extend_from_slice(&next);
        layer = next;
    }
    for &a in &reach {
        if a.distance(t.pos) == 1 && m.pos.distance(a) == d - 1 {
            // Core p.79: the approach is airborne. Only the eventual landing needs a ground hex.
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

fn append_dfas(board: &Board, mechs: &[Mech], idx: usize, targets: &[usize], out: &mut Vec<MoveCandidate>) {
    let m = &mechs[idx];
    if m.prone {
        return;
    }
    for &t in targets {
        let d = m.pos.distance(mechs[t].pos) as u8;
        for a in dfa_origins(board, mechs, idx, t) {
            out.push(MoveCandidate {
                dest: a,
                facing: a.direction_to(mechs[t].pos),
                mode: MoveMode::Jump,
                hexes_moved: d,
                mp_spent: d,
                heat: m.jump_heat(d),
                attempt_stand: false,
                end_prone: false,
                entered_water: false,
                run_path: RunPath::default().with_attack(DFA, t),
                boost: 0, x6: Default::default(),
            });
        }
    }
}

/// Execute a charge or DFA entry. The charge is declared if the approach ends standing in its hex; the running roll
/// waits for the charge's end (p.78). A DFA attacker is in the air beside the target (p.79).
pub fn declare(board: &mut Board, mechs: &mut [Mech], idx: usize, mv: MoveCandidate, rng: &mut crate::rng::Rng, paid: &mut u8) {
    let (kind, target) = mv.run_path.attack().expect("an attack entry");
    let t = mechs[target];
    let from = mv.dest;
    // Fire heat in the entry is not movement heat
    let fx = if crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) { crate::fire_smoke::extra(board, &mechs[idx], &mv) } else { 0 };
    if kind == CHARGE {
        let last = if board.has_bld() { crate::bldhit6::last_step(board, &mechs[idx], &mv, &t) } else { step_back(board, &mechs[idx], &mv) };
        let enter = mv.mp_spent - last;
        // A backward approach counts its hexes from the last reversal
        let hexes = if mv.run_path.has_backward() {
            let m = &mechs[idx];
            let mut seg: (u8, Option<bool>) = (0, None);
            for (_, _, back, _) in mv.run_path.steps(m.pos, m.facing, mv.attempt_stand) {
                seg = (if seg.1 == Some(back) { seg.0 + 1 } else { 1 }, Some(back));
            }
            seg.0
        } else {
            mv.hexes_moved - 1
        };
        let approach = MoveCandidate { hexes_moved: hexes, mp_spent: enter, ..mv };
        let allowance = crate::boosters::run_limit(&mechs[idx]);
        // A fall in the approach opens a move window (Core p.51)
        if board.mines.active() || crate::move_rules::on(crate::move_rules::CONTINUED_MOVE) {
            crate::move_window::apply(board, mechs, idx, approach, rng, paid);
        } else {
            crate::combat::apply_move_segment(board, mechs, idx, approach, rng, paid);
        }
        let m = &mut mechs[idx];
        let reduced = board.mines.active() && crate::boosters::run_limit(m) < allowance
            && mv.mp_spent > crate::move_window::mode_limit(m);
        if reduced || m.is_immobile() || m.prone || m.pos != from || m.mwin.is_some() {
            crate::attack_rules::count(crate::attack_rules::C_CD_CANCELLED);
            return;
        }
        m.mwin = None;
        m.hexes_moved = mv.hexes_moved;
        m.move_mode = mv.mode;
        m.movement_heat = mv.heat.saturating_sub(fx);
        *paid = mv.mp_spent;
        crate::attack_rules::count(crate::attack_rules::C_CHARGE);
    } else {
        if board.has_bld() {
            crate::bldcivil6::jump_through(board, mechs, idx, &mv, rng);
        }
        let stand = crate::bldhit6::jump_stand(board, from);
        let m = &mut mechs[idx];
        m.moved_this_turn = true;
        m.used_minimum_movement = false;
        crate::bldhit6::put(m, (from, stand));
        m.facing = mv.facing;
        m.move_mode = MoveMode::Jump;
        m.hexes_moved = mv.hexes_moved;
        m.movement_heat = mv.heat.saturating_sub(fx);
        *paid = mv.mp_spent;
        crate::attack_rules::count(crate::attack_rules::C_DFA);
    }
    mechs[idx].charge = Some(ChargeOrder {
        target_idx: target,
        target_id: t.id,
        target_pos: t.pos,
        target_prone: t.prone,
        mp_spent: mv.mp_spent,
        resolved: false,
        dfa: kind == DFA,
        from,
        forced_miss: false,
        cancelled: false,
        // Its place in the Movement Phase
        seq: if crate::game_rules::on(crate::game_rules::CHARGE_DFA_ORDER) {
            (1 + mechs.iter().enumerate().filter(|&(j, m)| j != idx && m.moved_this_turn).count()).min(255) as u8
        } else {
            0
        },
    });
    if mechs[idx].x6().charge_weapon != mv.x6().charge_weapon {
        mechs[idx].x6_mut().charge_weapon = mv.x6().charge_weapon;
    }
}

/// MP of the charge's entry into the target's hex.
fn step_back(board: &Board, m: &Mech, mv: &MoveCandidate) -> u8 {
    let max_elev: i8 = if m.has_hip_or_leg_level_restriction() { 1 } else { 2 };
    let (a, b) = (mv.dest, mv.dest.neighbor(mv.facing));
    crate::movement::ordinary_step(board, (a, board.get(a)), (b, board.get(b)), max_elev, m).unwrap_or(0)
}

/// The charge or DFA unit `i` makes in this phase, if any; `snapshot` is the state at the phase start. A charge
/// (p.78) is cancelled if the target fell or was destroyed, and misses if the attacker fell or is unconscious. Either attack misses
/// if its target was moved (`target_left`).
pub fn live_attack(board: &Board, snapshot: &[Mech], i: usize) -> Option<PhysicalDeclaration> {
    let a = &snapshot[i];
    let o = pending(a)?;
    let t = snapshot.get(o.target_idx)?;
    // cancelled if the attacker left its declared hex
    if crate::attack_rules::on(crate::attack_rules::CANCEL_IF_MOVED) && a.pos != o.from {
        return None;
    }
    let left = target_left(&o, t);
    if o.dfa {
        if !t.alive || t.id != o.target_id {
            return None;
        }
        return Some(PhysicalDeclaration { attacker_idx: i, target_idx: o.target_idx, kind: PhysicalKind::DFA, physical_twist: 0, table: crate::combat::PhysTable::Full, x6: Default::default() });
    }
    if !t.alive || t.prone && !(o.target_prone && t.is_superheavy() && floor(board,t.pos)==floor(board,a.pos)-1) || t.id != o.target_id || t.pos != o.target_pos && !left || (!o.forced_miss && (a.prone || a.is_immobile())) {
        return None;
    }
    // above 12 the charge is a certain miss
    if !o.forced_miss && !left && !crate::attack_rules::on(crate::attack_rules::IMPOSSIBLE_CHARGE_MISSES) {
        charge_tn(board, a, a.move_mode, t)?;
    }
    Some(PhysicalDeclaration { attacker_idx: i, target_idx: o.target_idx, kind: PhysicalKind::Charge, physical_twist: 0, table: crate::combat::PhysTable::Full, x6: Default::default() })
}

/// True if `m` is in the air for an unresolved DFA: it cannot be attacked physically, and a failed roll makes its DFA
/// miss (p.79).
#[inline]
pub fn airborne(m: &Mech) -> bool {
    m.charge.is_some_and(|o| o.dfa && !o.resolved) && crate::attack_rules::on(crate::attack_rules::DFA)
}

/// The level that a unit in the air for a DFA stands at: the higher of its own and its target's hex, plus the target's
/// height (Core p.79). A building raises the level of its hex (p.130), a bridge to its deck.
pub fn air_level(board: &Board, m: &Mech) -> Option<i8> {
    let o = m.charge.filter(|_| airborne(m))?;
    let level = |c: Coord| match crate::bldhit6::jump_stand(board, c) {
        stand if crate::bldhit6::upper(stand) => crate::bld6::floor_at(board, c, stand),
        _ => board.get(c).elevation,
    };
    Some(level(m.pos).max(level(o.target_pos)) + if o.target_prone { 1 } else { 2 })
}

/// End of the Ranged Attack Phase (Core p.80): a DFA whose target was destroyed is cancelled. The attacker lands in
/// the target's former hex as from a normal jump and may make another physical attack.
/// A target that was only moved does not cancel it: the attack stands and misses in the Physical Attack Phase (`target_left`).
/// Displacements after the phase starts do not withdraw a committed attack (pp.76, 136).
pub fn settle_before_physical(board: &mut Board, mechs: &mut [Mech], rng: &mut crate::rng::Rng) {
    for i in 0..mechs.len() {
        let Some(o) = mechs[i].charge else { continue };
        if o.resolved_or_cancelled_live() { continue; }
        if !o.dfa {
            if mechs[i].alive && crate::attack_rules::on(crate::attack_rules::ATTACK_AFTER_CANCEL) {
                // Mark an automatic miss before checking whether the charge
                // stands. A fallen target or a displacement still cancels it.
                if down(&mechs[i]) {
                    mechs[i].charge = Some(ChargeOrder { forced_miss: true, ..o });
                }
                if live_attack(board, mechs, i).is_none() {
                    mechs[i].charge = Some(ChargeOrder { cancelled: true, forced_miss: false, ..o });
                }
            }
            continue;
        }
        if !mechs[i].alive {
            mechs[i].charge = None;
            continue;
        }
        let t = &mechs[o.target_idx];
        let moved = crate::attack_rules::on(crate::attack_rules::CANCEL_IF_MOVED) && mechs[i].pos != o.from;
        if t.alive && t.id == o.target_id && !moved {
            continue;
        }
        crate::attack_rules::count(crate::attack_rules::C_CD_CANCELLED);
        let land = (o.target_pos, crate::bldhit6::jump_stand(board, o.target_pos));
        let occupied = mechs.iter().enumerate().any(|(j, m)| j != i && crate::displace::occupies_ground(m) && crate::bld6::same_place(board, crate::bld6::place(m), land));
        if crate::game_rules::on(crate::game_rules::CANCELLED_DFA_LANDS) {
            // a unit now in the landing hex is displaced by a domino effect
            mechs[i].charge = Some(ChargeOrder { resolved: true, ..o });
            let (hex, stand) = if occupied { crate::bld6::place(&mechs[i]) } else { land };
            if !occupied {
                mechs[i].hexes_moved = mechs[i].hexes_moved.max(1);
            }
            let rubble = !crate::bldhit6::upper(stand) && crate::ground::landing_rolls(board.get(hex), 1);
            crate::combat::cd_land(board, mechs, i, hex, stand, o.from.direction_to(o.target_pos), rng);
            if !occupied {
                crate::bldhit6::landed(board, mechs, i, rng);
            }
            crate::combat::jump_landing(board, &mut mechs[i], rubble, rng);
            crate::terrain6::settle(board, mechs, i, false, rng);
            // an attacker that failed a roll in the Ranged Attack Phase lands, then falls 0 levels there
            let m = &mut mechs[i];
            if o.forced_miss && crate::game_rules::on(crate::game_rules::DISPLACEMENT_ORDER) && m.alive && !m.prone {
                crate::combat::apply_fall(board, m, 0, false, rng);
                crate::terrain6::settle(board, mechs, i, false, rng);
            }
            continue;
        }
        let (hex, stand) = if occupied { crate::bld6::place(&mechs[i]) } else { land };
        let rubble = !crate::bldhit6::upper(stand) && crate::ground::landing_rolls(board.get(hex), 1);
        let m = &mut mechs[i];
        m.charge = Some(ChargeOrder { resolved: true, ..o });
        if !occupied {
            crate::bldhit6::put(m, land);
            m.hexes_moved = m.hexes_moved.max(1);
            crate::bldhit6::landed(board, mechs, i, rng);
        }
        let m = &mut mechs[i];
        crate::mines6::enter(board, m, m.pos, false, rng);
        crate::combat::jump_landing(board, m, rubble, rng);
        crate::terrain6::settle(board, mechs, i, false, rng);
    }
}

/// Expected loss of one fall in damage points: fall damage, and 2.5 for lying prone.
fn fall_points(m: &Mech, levels: u32) -> f32 {
    crate::armour6::fall(m, m.fall_damage() as f32) * (levels + 1) as f32 + 2.5
}

/// Forecast of a charge or DFA from the attacker's position after its move (`hyp`), in probabilities and damage
/// points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Forecast {
    pub kind: u8,
    /// Target number; above 12 the attack misses.
    pub tn: i32,
    pub p_hit: f32,
    /// Expected damage to the target on a hit (halved on submerged locations, p.77).
    pub dealt: f32,
    /// Damage to the attacker on a hit.
    pub taken_hit: f32,
    /// Fall levels of the attacker on a miss (a missed DFA: 2, in the rear).
    pub miss_fall_levels: u32,
    /// Where a hit displaces the target (`None`: off the map), and whether that hex is prohibited.
    pub dest: Option<Coord>,
    pub prohibited: bool,
    /// Chance the target leaves the map, given a hit.
    pub off_map: f32,
    /// Chance the target falls, given a hit (certain for a drop of 2+ levels).
    pub target_fall: f32,
    /// Chance the attacker falls, given a hit.
    pub self_fall: f32,
}

fn submerged_share(board: &Board, t: &Mech) -> f32 {
    let w = crate::bldsight6::water(board, t);
    if w >= t.height_levels() {
        1.0
    } else if w > 0 {
        crate::quad6::leg_hit_frac(t, crate::los::Arc::Front) // Hit Location Table, p.74
    } else {
        0.0
    }
}

fn displaced_to(board: &Board, mechs: &[Mech], target: usize, dir: u8) -> (Option<Coord>, bool, u32) {
    let t = &mechs[target];
    let to = t.pos.neighbor(dir);
    if crate::ground::lost(board, to) {
        return (None, false, 0);
    }
    let drop = stands(board, t) - i32::from(crate::bld6::floor_at(board, to, crate::bldhit6::arrival(board, t, to)));
    (Some(to), drop <= -3 || board.get(to).impassable, drop.max(0) as u32)
}

/// Forecast of the attack entry `cand` of unit `idx`.
pub fn forecast(board: &Board, mechs: &[Mech], idx: usize, cand: &MoveCandidate) -> Option<Forecast> {
    let (kind, target) = cand.run_path.attack()?;
    let a = &mechs[idx];
    let t = &mechs[target];
    let mut f = Forecast { kind, ..Default::default() };
    let dir = cand.dest.direction_to(t.pos);
    let (dest, prohibited, drop) = displaced_to(board, mechs, target, dir);
    f.dest = dest;
    f.prohibited = prohibited;
    f.off_map = if dest.is_none() { 1.0 } else { 0.0 };
    let sub = submerged_share(board, t);
    let roll = |m: &Mech, extra: i32| 1.0 - prob_2d6(i32::from(m.piloting) + m.psr_forecast_mod() + extra);
    if kind == CHARGE {
        let mut hyp = *a;
        hyp.pos = cand.dest;
        f.tn = charge_tn(board, &hyp, cand.mode, t).unwrap_or(13);
        let d = crate::armour6::physical_groups(t, crate::mek_c::charge_dealt(a, cand.hexes_moved) as f32);
        f.dealt = d * (1.0 - 0.5 * sub);
        f.taken_hit = crate::armour6::physical_groups(a, crate::mek_c::charge_taken(a, t) as f32);
    } else {
        f.tn = dfa_tn(a, t).unwrap_or(13);
        let d = crate::armour6::physical_groups(t, crate::melee6::dfa_damage(a) as f32);
        f.dealt = d * (1.0 - 0.5 * sub);
        f.taken_hit = crate::armour6::physical_groups(a, dfa_self_damage(a.tonnage) as f32);
        f.miss_fall_levels = 2;
    }
    crate::melee6::forecast(board, a, t, cand, &mut f);
    if board.mines.active() && !crate::mines6::above(board, t.pos, crate::bldhit6::stand_before(board, t)) {
        f.taken_hit += 4. * f32::from(crate::mines6::price(board, a, t.pos));
    }
    crate::bldhit6::forecast(board, a, t, cand, &mut f);
    f.p_hit = if f.tn > 12 { 0.0 } else { prob_2d6(f.tn) };
    let heavy = i32::from(f.dealt >= 20.0);
    f.target_fall = if t.prone || dest.is_none() {
        0.0
    } else if drop >= 2 || dest.is_some_and(|d| crate::displace::bare_leg_floods_at(board, t, d)) {
        1.0 // a bare leg displaced into water floods (p.127)
    } else {
        roll(t, 2 + heavy)
    };
    f.self_fall = if crate::displace::bare_leg_floods_at(board, a, t.pos) { 1.0 } else { roll(a, 2) };
    // Core pp.46, 50, 122: the attacker's own way into rubble or sand
    let to = board.get(t.pos);
    if kind == DFA && a.weather.gravity != 0 {
        let gravity_fall = roll(a, crate::ground::STRANGE_GRAVITY_ROLL + 2);
        f.self_fall += (1.0 - f.self_fall) * gravity_fall;
    }
    let own = if crate::bldhit6::aloft(board, t) { 0 } else if kind == CHARGE { crate::ground::step_rolls_on(board, cand.dest, t.pos) } else { u8::from(crate::ground::landing_rolls(to, 1)) };
    for _ in 0..own {
        f.self_fall = 1.0 - (1.0 - f.self_fall) * (1.0 - roll(a, 0));
    }
    Some(f)
}

/// (gain, loss) of an attack entry in damage points, falls and displacement off the map included.
pub fn attack_value(board: &Board, mechs: &[Mech], idx: usize, cand: &MoveCandidate) -> Option<(f32, f32)> {
    let f = forecast(board, mechs, idx, cand)?;
    let (_, target) = cand.run_path.attack()?;
    let t = &mechs[target];
    let a = &mechs[idx];
    // p.125: a fall in the snow beside a lower hex goes on down
    let slides = board.switches.on(crate::equipment_switches::AVALANCHE);
    let slope = |m: &Mech, to: Option<Coord>| to.filter(|_| slides).map_or(0.0, |c| crate::terrain6::slide_loss_in(board, m, c));
    let gain = f.p_hit * (f.dealt + f.off_map * crate::displace::remaining_points(t) + f.target_fall * (fall_points(t, 0) + slope(t, f.dest)));
    let mut loss = f.p_hit * (f.taken_hit + f.self_fall * (fall_points(a, u32::from(a.weather.core_wind && f.miss_fall_levels > 0)) + slope(a, Some(t.pos))));
    if f.miss_fall_levels > 0 {
        loss += (1.0 - f.p_hit) * fall_points(a, f.miss_fall_levels + u32::from(a.weather.core_wind));
    }
    Some((gain, loss))
}

/// Expected loss of unit `me`, standing as `hyp`, to the best charge or DFA that one enemy still to move could
/// declare (Core pp.78-79). An upper bound from distance and MP, not a forecast of intent.
pub fn charged_danger(board: &Board, mechs: &[Mech], me: usize, hyp: &Mech) -> f32 {
    let mut worst = 0.0f32;
    let edge = (0..6u8).any(|d| crate::ground::lost(board, hyp.pos.neighbor(d)));
    for (e, en) in mechs.iter().enumerate() {
        if e == me || !en.alive || en.team == hyp.team || en.moved_this_turn || en.is_immobile() || en.charge.is_some() {
            continue;
        }
        let dist = en.pos.distance(hyp.pos);
        let roll = |m: &Mech, extra: i32| 1.0 - prob_2d6(i32::from(m.piloting) + m.psr_forecast_mod() + extra);
        let sub = submerged_share(board, hyp);
        // displaced into adjacent water with a bare leg: a certain fall
        let wet = (0..6u8).any(|d| crate::displace::bare_leg_floods_at(board, hyp, hyp.pos.neighbor(d)));
        let roll = |m: &Mech, extra: i32| if wet { 1.0 } else { roll(m, extra) };
        // charge: reach an adjacent hex and enter within Running MP
        if !hyp.prone && !en.prone && dist >= 1 && dist <= i32::from(en.effective_run_mp()) {
            let mode = if dist <= i32::from(en.effective_walk_mp()) { MoveMode::Walk } else { MoveMode::Run };
            if let Some(tn) = charge_tn(board, en, mode, hyp) {
                let p = prob_2d6(tn);
                let points = crate::mek_c::charge_dealt(en, dist as u8);
                let d = crate::melee6::danger(board, en, hyp, points, true)
                    .unwrap_or_else(|| crate::armour6::physical_groups(hyp, points as f32) * (1.0 - 0.5 * sub));
                let off = if edge { crate::displace::remaining_points(hyp) } else { 0.0 };
                let v = p * (d + off + roll(hyp, 2 + i32::from(d >= 20.0)) * fall_points(hyp, 0));
                worst = worst.max(v);
            }
        }
        // DFA: the target's hex within Jumping MP and the level rule
        let jump = i32::from(dfa_jump_mp(board, en));
        if !en.prone && jump >= dist && dist >= 1 && crate::bldsight6::water(board, en) < 2 && !dfa_target_submerged(board, hyp)
            && crate::bldhit6::dfa_target(board, hyp) {
            let height = i32::from(hyp.height_levels());
            if stands(board, hyp) + height <= stands(board, en) + jump {
                if let Some(tn) = dfa_tn(en, hyp) {
                    let p = prob_2d6(tn);
                    let points = crate::melee6::dfa_damage(en);
                    let d = crate::melee6::danger(board, en, hyp, points, false)
                        .unwrap_or_else(|| crate::armour6::physical_groups(hyp, points as f32) * (1.0 - 0.5 * sub));
                    let off = if edge { crate::displace::remaining_points(hyp) } else { 0.0 };
                    let fall = if hyp.prone { 0.0 } else { roll(hyp, 2 + i32::from(d >= 20.0)) * fall_points(hyp, 0) };
                    worst = worst.max(p * (d + off + fall));
                }
            }
        }
    }
    worst
}

/// Set a charge or DFA MegaMek reports as declared this turn. No rolls, no movement.
pub fn live_charge_order(mechs: &mut [Mech], idx: usize, target: usize, dfa: bool, mp: u8) {
    let t = mechs[target];
    let from = mechs[idx].pos;
    mechs[idx].charge = Some(ChargeOrder { target_idx: target, target_id: t.id, target_pos: t.pos, target_prone: t.prone, mp_spent: mp,
        resolved: false, dfa, from, forced_miss: false, cancelled: false, seq: 0, });
}
impl ChargeOrder {
    /// True once resolved or cancelled.
    pub fn resolved_or_cancelled_live(&self) -> bool {
        self.resolved || self.cancelled
    }
}
