//! Fire and smoke (Core pp.102-103, 121, 123-124). Fires do not spread or burn out. Flamers may attack a flammable
//! hex.
use crate::combat::{weapon_to_hit_precomputed, WeaponDeclaration};
use crate::hex::{Board, Coord, Hex, FIRE_NEW, FIRE_OLD};
use crate::los::{compute_los, firing_arc, Arc};
use crate::mech::{Mech, MoveMode};
use crate::movement::MoveCandidate;
use crate::rng::Rng;
use std::cell::RefCell;

/// Heat dealt to a hex in one phase that sets it on fire (p.123).
pub const IGNITE_HEAT: u8 = 4;
/// Heat Phase heat in a burning hex (p.102).
pub const BURN_HEAT: u8 = 5;
/// Heat per burning hex entered (p.102).
pub const ENTRY_HEAT: u8 = 2;
/// Outside heat cap per turn (p.103).
pub const OUTSIDE_CAP: u8 = 15;
/// Heat a flamer deals (p.183).
pub const FLAMER_HEAT: u8 = 2;

/// One weapon declared against a hex. `secondary`: +1 as a secondary target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexAttack {
    pub attacker: usize,
    pub w_idx: usize,
    pub hex: Coord,
    pub secondary: bool,
    /// The unit's declared torso twist.
    pub twist: i8,
}

thread_local! {
    /// Heat dealt to each hex in this Ranged Attack Phase.
    static PENDING: RefCell<Vec<(Coord, u8)>> = const { RefCell::new(Vec::new()) };
    /// The hex attacks of the last Ranged Attack Phase on this thread.
    static LAST: RefCell<Vec<HexAttack>> = const { RefCell::new(Vec::new()) };
}

/// Recompute what a unit sees in `h`: the mission's smoke, one level more if burning, at most heavy; none under Wind
/// (p.121).
pub fn set_haze(h: &mut Hex) {
    h.haze = if crate::game_rules::options().wind { 0 } else { (h.smoke + u8::from(h.fire != 0)).min(2) };
}

/// p.123: woods or jungle without a building, ice or water.
#[inline]
pub fn flammable(h: Hex) -> bool {
    h.woods > 0 && h.building_class == 0 && h.ice.is_none() && h.water == 0 && !h.swamp && !h.mud && !h.snow
}

/// Flammable, not burning, not under Rain.
#[inline]
pub fn ignitable(h: Hex) -> bool {
    flammable(h) && h.fire == 0 && !h.rain && !crate::game_rules::options().rain
}

/// True when some hex burns.
pub fn any_fire(board: &Board) -> bool {
    board.hexes.iter().any(|h| h.fire != 0)
}

/// True when some hex burns or holds magma.
fn any_heat(board: &Board) -> bool {
    board.hexes.iter().any(|h| h.fire != 0 || h.magma != 0)
}

/// Heat Phase heat of a fire in `h` (p.102). With the option `fire_now` a fire lit this turn heats too (p.136).
#[inline]
pub fn burn_heat(h: Hex) -> u8 {
    match h.fire {
        FIRE_OLD => BURN_HEAT,
        FIRE_NEW if crate::game_rules::options().fire_now => BURN_HEAT,
        _ => 0,
    }
}

/// Burning hexes `mv` enters: every ground step, or a jump's landing hex. The start hex does not count.
pub fn entered(board: &Board, mech: &Mech, mv: &MoveCandidate) -> u8 {
    // a walk-on move enters its entry hex too
    if let Some((u, e)) = crate::map_entry::at_origin(board, mech, mv) {
        if mv.mode == MoveMode::Jump {
            return u8::from(board.get(mv.dest).fire != 0); // a jump-on enters its landing hex only
        }
        return u8::from(board.get(e).fire != 0) + entered(board, &u, mv);
    }
    match mv.mode {
        // a jump in place lands in its own burning hex
        MoveMode::Jump => u8::from((mv.dest != mech.pos || crate::game_rules::on(crate::game_rules::PLAYER_CHOICES)) && board.get(mv.dest).fire != 0),
        MoveMode::Walk | MoveMode::Run => mv
            .run_path
            .steps(mech.pos, mech.facing, mv.attempt_stand)
            .filter(|&(next, ..)| board.in_bounds(next) && board.get(next).fire != 0)
            .count() as u8,
        MoveMode::Stationary => 0,
    }
}

/// Fire heat of a menu entry, added to `MoveCandidate::heat`: 2 per burning hex entered, 5 for ending in one that
/// heats this turn.
pub fn extra(board: &Board, mech: &Mech, mv: &MoveCandidate) -> u8 {
    ENTRY_HEAT * entered(board, mech, mv) + burn_heat(board.get(mv.dest))
        + crate::ground::heat_left(board, mech, None, mv, u8::MAX) + crate::ground::magma_heat(board, mech, mv.dest)
}

/// Add each entry's fire heat to its heat.
pub fn price_menu(board: &Board, mech: &Mech, out: &mut [MoveCandidate]) {
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) || !any_heat(board) {
        return;
    }
    for c in out.iter_mut() {
        c.heat = c.heat.saturating_add(extra(board, mech, c));
    }
}

/// After a move, take the menu's fire heat off the movement heat and book the burning hexes entered as outside heat.
pub fn settle_move(board: &Board, before: &Mech, after: &mut Mech, mv: &MoveCandidate, paid: u8) {
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) || !any_heat(board) {
        return;
    }
    after.movement_heat = after.movement_heat.saturating_sub(extra(board, before, mv));
    let n = match mv.mode {
        MoveMode::Jump => u8::from(after.pos == mv.dest && entered(board, before, mv) > 0),
        MoveMode::Walk | MoveMode::Run => {
            let mut n = 0u8;
            let mut last = None;
            for (next, _, _, spent) in mv.run_path.steps(before.pos, before.facing, mv.attempt_stand) {
                if spent >= paid {
                    break;
                }
                last = Some(next);
                if board.in_bounds(next) && board.get(next).fire != 0 {
                    n += 1;
                }
            }
            // a failed climb pays the step but stays below (Core p.46)
            if let Some(l) = last {
                if l != after.pos && board.get(l).fire != 0 && n > 0 {
                    n -= 1;
                }
            }
            n
        }
        MoveMode::Stationary => 0,
    };
    if n > 0 {
        crate::game_rules::count(crate::game_rules::C_FIRE_HEAT);
    }
    after.outside_heat = after.outside_heat.saturating_add(ENTRY_HEAT * n);
    after.magma_heat = after.magma_heat.saturating_add(crate::ground::heat_left(board, before, after.sunk, mv, paid));
}

/// Outside heat of the turn, capped at 15, and the heat of magma, which is not; clears the counts.
pub fn heat_phase_outside(board: &Board, mech: &mut Mech) -> i16 {
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) {
        return 0;
    }
    let burn = burn_heat(board.get(mech.pos));
    let magma = mech.magma_heat.saturating_add(crate::ground::magma_heat(board, mech, mech.pos));
    mech.magma_heat = 0;
    if burn > 0 {
        crate::game_rules::count(crate::game_rules::C_FIRE_HEAT);
    }
    let total = mech.outside_heat.saturating_add(burn);
    mech.outside_heat = 0;
    i16::from(total.min(OUTSIDE_CAP)) + i16::from(magma)
}

/// Target number of `att`'s weapon `w_idx` against `hex` (Core pp.63-65, 123): immobile target -4, no terrain of the
/// target hex, `secondary` +1. None if it cannot fire at it.
pub fn hex_to_hit(board: &Board, att: &Mech, w_idx: usize, hex: Coord, twist: i8, secondary: bool) -> Option<i32> {
    if !board.in_bounds(hex) || hex == att.pos {
        return None;
    }
    // A water hex is attacked at its surface, as MegaMek's hex targets are; nothing can burn there (p.123).
    if board.get(hex).water > 0 {
        let mut dry = board.clone();
        dry.get_mut(hex).water = 0;
        return hex_to_hit(&dry, att, w_idx, hex, twist, secondary);
    }
    let los = compute_los(board, att.pos, att.prone, hex, true);
    if !los.has_los {
        return None;
    }
    // The hex stands in as a unit of its own, so that nothing of the shooter counts for the target (pp.63-65).
    let mut t = Mech::new_empty(0, 1 - att.team.min(1), 0, "hex", 20, 0, false, crate::mech::EngineType::Standard, false, 0, 0, 0, [0; 11], [true; 2], [true; 2]);
    t.pos = hex;
    t.shutdown = true; // immobile: -4
    let flat = crate::los::LosResult {
        modifier: los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover),
        target_woods: 0,
        partial_cover: false,
        ..los
    };
    weapon_to_hit_precomputed(board, att, &t, w_idx, twist, secondary, flat, None, false).map(|(tn, ..)| tn)
}

#[inline]
fn p2d6(tn: i32) -> f32 {
    const AT_LEAST: [f32; 13] = [36.0, 36.0, 36.0, 35.0, 33.0, 30.0, 26.0, 21.0, 15.0, 10.0, 6.0, 3.0, 1.0];
    if tn <= 2 { 1.0 } else if tn > 12 { 0.0 } else { AT_LEAST[tn as usize] / 36.0 }
}

/// Chance that hits of `ps` (2 heat each) reach 4 heat.
fn p_two(ps: &[f32]) -> f32 {
    let (mut p0, mut p1) = (1.0f32, 0.0f32);
    for &p in ps {
        p1 = p1 * (1.0 - p) + p0 * p;
        p0 *= 1.0 - p;
    }
    (1.0 - p0 - p1).max(0.0)
}

fn stay_turns(e: &Mech) -> f32 {
    if e.is_immobile() { 3.0 } else if e.prone { 1.0 } else { 0.25 }
}

/// For each side, at most one enemy-occupied flammable hex its flamers attack, when that is worth more than what they
/// give up. Returns the declarations without the chosen flamers, and the hex attacks. Not offered to prone attackers
/// or units with a secondary target.
pub fn plan(board:&Board, mechs:&[Mech], decls:&[WeaponDeclaration])
    -> Option<(Vec<WeaponDeclaration>, Vec<HexAttack>)> {
    if crate::phase_history::active(crate::phase_history::history_off().expect("invalid BOT_HISTORY_OFF")) {
        plan_fixed(board,mechs,decls,&[],&[])
    } else {plan_simultaneous(board,mechs,decls)}
}

pub(crate) fn plan_simultaneous(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> Option<(Vec<WeaponDeclaration>, Vec<HexAttack>)> {
    let mut n = [0u8; 2];
    for m in mechs.iter().filter(|m| m.alive && !m.prone && m.team < 2) {
        for w in 0..m.num_weapons as usize {
            if m.weapons[w].wtype.spec().is_flamer && m.weapon_ready(w) {
                n[m.team as usize] = n[m.team as usize].saturating_add(1);
            }
        }
    }
    if !(0..2).any(|s| n[s] >= 2 && mechs.iter().any(|e| e.alive && e.team as usize != s && board.in_bounds(e.pos)
        && ignitable(board.get(e.pos)))) {
        return None;
    }
    let mut out = decls.to_vec();
    let mut attacks = Vec::new();
    for side in 0..2u8 {
        let flamers: Vec<(usize, usize)> = out
            .iter()
            .enumerate()
            .filter(|(_, d)| mechs.get(d.attacker_idx).is_some_and(|m| m.alive && m.team == side && !m.prone))
            .flat_map(|(di, d)| {
                let m = &mechs[d.attacker_idx];
                (0..m.num_weapons as usize)
                    .filter(move |&w| m.weapons[w].wtype.spec().is_flamer && m.weapon_ready(w))
                    .map(move |w| (di, w))
            })
            .collect();
        if flamers.len() < 2 {
            continue;
        }
        let mut best: Option<(f32, Coord, Vec<(usize, usize, bool)>)> = None;
        for e in mechs.iter().filter(|e| e.alive && e.team != side) {
            let h = e.pos;
            if !ignitable(board.get(h)) || mechs.iter().any(|f| f.alive && f.team == side && f.pos == h) {
                continue;
            }
            let gain: f32 = mechs
                .iter()
                .filter(|o| o.alive && o.team != side && o.pos == h)
                .map(|o| f32::from(BURN_HEAT) * stay_turns(o))
                .sum();
            // (p, cost, decl index, weapon, secondary) per eligible flamer
            let mut cand: Vec<(f32, f32, usize, usize, bool)> = Vec::new();
            for &(di, w) in &flamers {
                let d = out[di];
                let a = &mechs[d.attacker_idx];
                if a.pos.distance(h) > 3 {
                    continue;
                }
                let bit = 1u32 << w;
                let sec_mask = d.secondary_weapon_mask & !d.weapon_mask;
                if d.secondary_target_idx.is_some_and(|s| s != d.target_idx) && sec_mask != 0 {
                    continue;
                }
                let others = (d.weapon_mask | sec_mask) & !bit;
                let twist = d.torso_twist;
                let eff = if twist == crate::combat::ARMS_REVERSED { 0 } else { twist.clamp(-1, 1) };
                let secondary = if others != 0 {
                    let hex_front = firing_arc(a.pos, a.facing, eff, h) == Arc::Front;
                    let tgt_front = mechs.get(d.target_idx).is_some_and(|t| firing_arc(a.pos, a.facing, eff, t.pos) == Arc::Front);
                    if hex_front && !tgt_front {
                        continue;
                    }
                    !hex_front
                } else {
                    false
                };
                let Some(tn) = hex_to_hit(board, a, w, h, twist, secondary) else { continue };
                let p = p2d6(tn);
                let cost = if d.weapon_mask & bit != 0 {
                    let t = &mechs[d.target_idx];
                    let pt = crate::combat::weapon_to_hit(board, a, t, w, twist, false)
                        .map_or(0.0, |(tn, ..)| p2d6(tn));
                    if t.alive { pt * 4.0 } else { 0.0 }
                } else {
                    f32::from(a.weapons[w].wtype.spec().heat) * 0.5
                };
                cand.push((p, cost, di, w, secondary));
            }
            if cand.len() < 2 {
                continue;
            }
            cand.sort_by(|x, y| (y.0 - y.1 * 0.1).total_cmp(&(x.0 - x.1 * 0.1)));
            for k in 2..=cand.len() {
                let ps: Vec<f32> = cand[..k].iter().map(|c| c.0).collect();
                let v = p_two(&ps) * gain - cand[..k].iter().map(|c| c.1).sum::<f32>();
                if v > 0.0 && best.as_ref().map_or(true, |b| v > b.0) {
                    best = Some((v, h, cand[..k].iter().map(|c| (c.2, c.3, c.4)).collect()));
                }
            }
        }
        if let Some((_, h, used)) = best {
            for (di, w, secondary) in used {
                let d = &mut out[di];
                let bit = 1u32 << w;
                d.weapon_mask &= !bit;
                d.secondary_weapon_mask &= !bit;
                attacks.push(HexAttack { attacker: d.attacker_idx, w_idx: w, hex: h, secondary, twist: d.torso_twist });
            }
        }
    }
    if attacks.is_empty() { None } else { Some((out, attacks)) }
}

/// In alternating play, decls holds only the open part of one side's plan. Score only the extra chance of ignition
/// from new attacks.
pub(crate) fn plan_fixed(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration], fixed: &[HexAttack], previous:&[WeaponDeclaration])
    -> Option<(Vec<WeaponDeclaration>, Vec<HexAttack>)> {
    let mut n = [0u8; 2];
    for m in mechs.iter().filter(|m| m.alive && !m.prone && m.team < 2) {
        for w in 0..m.num_weapons as usize {
            if m.weapons[w].wtype.spec().is_flamer && m.weapon_ready(w) {
                n[m.team as usize] = n[m.team as usize].saturating_add(1);
            }
        }
    }
    if !(0..2).any(|s| n[s] >= 2 && mechs.iter().any(|e| e.alive && e.team as usize != s && board.in_bounds(e.pos)
        && ignitable(board.get(e.pos)))) {
        return None;
    }
    // Only an earlier commitment can bind the actor as a spotter.
    let orders=if previous.is_empty() {vec![]} else {crate::alternating_turns::spot_orders()};
    let spots=crate::spotter_plan::plan_with_hex(board,mechs,previous,fixed,&orders);
    let mut out = decls.to_vec();
    let mut attacks = Vec::new();
    for side in 0..2u8 {
        let flamers: Vec<(usize, usize)> = out
            .iter()
            .enumerate()
            .filter(|(_, d)| mechs.get(d.attacker_idx).is_some_and(|m| m.alive && m.team == side && !m.prone))
            .flat_map(|(di, d)| {
                let m = &mechs[d.attacker_idx];
                (0..m.num_weapons as usize)
                    .filter(move |&w| m.weapons[w].wtype.spec().is_flamer && m.weapon_ready(w))
                    .map(move |w| (di, w))
            })
            .collect();
        let prior: Vec<_> = fixed.iter()
            .filter(|a| mechs[a.attacker].team == side).collect();
        let needed = 2usize.saturating_sub(prior.len()).max(1);
        if flamers.len() < needed {
            continue;
        }
        let mut best: Option<(f32, Coord, Vec<(usize, usize, bool)>)> = None;
        for e in mechs.iter().filter(|e| e.alive && e.team != side) {
            let h = e.pos;
            if prior.iter().any(|a| a.hex != h) {
                continue; // at most one hex per side
            }
            if !ignitable(board.get(h)) || mechs.iter().any(|f| f.alive && f.team == side && f.pos == h) {
                continue;
            }
            let gain: f32 = mechs
                .iter()
                .filter(|o| o.alive && o.team != side && o.pos == h)
                .map(|o| f32::from(BURN_HEAT) * stay_turns(o))
                .sum();
            // (ranking probability, cost, declaration index, weapon) per eligible flamer
            let mut cand: Vec<(f32, f32, usize, usize)> = Vec::new();
            for &(di, w) in &flamers {
                let d = out[di];
                let a = &mechs[d.attacker_idx];
                if a.pos.distance(h) > 3 {
                    continue;
                }
                let bit = 1u32 << w;
                let sec_mask = d.secondary_weapon_mask & !d.weapon_mask;
                if d.secondary_target_idx.is_some_and(|s| s != d.target_idx) && sec_mask != 0 {
                    continue;
                }
                let twist = d.torso_twist;
                let Some(tn) = hex_to_hit(board, a, w, h, twist, false) else { continue };
                // A second flamer can remove the last unit shot, so keep candidates whose secondary target number
                // exceeds 12.
                let split = (d.weapon_mask | sec_mask) & !bit != 0;
                let p = p2d6(tn + i32::from(split) + hex_spot_penalty(a, d.attacker_idx, &spots));
                let cost = if d.weapon_mask & bit != 0 {
                    let t = &mechs[d.target_idx];
                    let pt = crate::combat::weapon_to_hit(board, a, t, w, twist, false)
                        .map_or(0.0, |(tn, ..)| p2d6(tn + hex_spot_penalty(a,d.attacker_idx,&spots)));
                    if t.alive { pt * 4.0 } else { 0.0 }
                } else {
                    f32::from(a.weapons[w].wtype.spec().heat) * 0.5
                };
                cand.push((p, cost, di, w));
            }
            if cand.len() < needed {
                continue;
            }
            cand.sort_by(|x, y| (y.0 - y.1 * 0.1).total_cmp(&(x.0 - x.1 * 0.1)));
            let paid: Vec<_> = prior.iter().map(|a|
                hex_to_hit(board, &mechs[a.attacker], a.w_idx, h, a.twist, a.secondary)
                    .map_or(0.0, |tn| p2d6(tn+hex_spot_penalty(&mechs[a.attacker],a.attacker,&spots)))).collect();
            let base = p_two(&paid);
            let mut remaining: Vec<u32> = out.iter()
                .map(|d| d.weapon_mask | d.secondary_weapon_mask).collect();
            'subset: for k in 1..=cand.len() {
                let (_, _, di, w) = cand[k-1];
                remaining[di] &= !(1u32 << w);
                if k < needed { continue; }
                let mut used = Vec::with_capacity(k);
                let mut ps = paid.clone();
                for &(_, _, di, w) in &cand[..k] {
                    let d = &out[di];
                    let a = &mechs[d.attacker_idx];
                    // Ordered by actor, unit before hex. The first target in the front arc is primary, otherwise the
                    // first target.
                    let secondary = remaining[di] != 0;
                    if secondary {
                        let eff = if d.torso_twist == crate::combat::ARMS_REVERSED { 0 }
                                  else { d.torso_twist.clamp(-1, 1) };
                        let front = |pos| firing_arc(a.pos, a.facing, eff, pos) == Arc::Front;
                        if front(h) && !front(mechs[d.target_idx].pos) { continue 'subset; }
                    }
                    let Some(tn) = hex_to_hit(board, a, w, h, d.torso_twist, secondary)
                        else { continue 'subset };
                    let effective=tn + hex_spot_penalty(a,d.attacker_idx,&spots);
                    if effective>12 {continue 'subset;}
                    ps.push(p2d6(effective));
                    used.push((di, w, secondary));
                }
                // Price the spotter penalty only when diverting a unit that would not otherwise fire at a unit.
                let mut penalty=0.0;
                if !previous.is_empty() {
                    let mut new=Vec::new();
                    for &(di,w,secondary) in &used {
                        let d=&out[di];
                        if (d.weapon_mask|d.secondary_weapon_mask)==0 && spots.spots[d.attacker_idx].is_some() {
                            new.push(HexAttack{attacker:d.attacker_idx,w_idx:w,hex:h,secondary,twist:d.torso_twist});
                        }
                    }
                    if !new.is_empty() {
                        let mut all=fixed.to_vec(); all.extend(new);
                        penalty=crate::spotter_plan::value_with_hex(board,mechs,previous,fixed,&orders)
                                -crate::spotter_plan::value_with_hex(board,mechs,previous,&all,&orders);
                    }
                }
                let v = (p_two(&ps) - base) * gain - penalty - cand[..k].iter().map(|c| c.1).sum::<f32>();
                if v > 0.0 && best.as_ref().map_or(true, |b| v > b.0) {
                    best = Some((v, h, used));
                }
            }
        }
        if let Some((_, h, used)) = best {
            for (di, w, secondary) in used {
                let d = &mut out[di];
                let bit = 1u32 << w;
                d.weapon_mask &= !bit;
                d.secondary_weapon_mask &= !bit;
                attacks.push(HexAttack { attacker: d.attacker_idx, w_idx: w, hex: h, secondary, twist: d.torso_twist });
            }
        }
    }
    if attacks.is_empty() { None } else { Some((out, attacks)) }
}

/// Clear the phase's hex totals.
pub fn begin_phase() {
    PENDING.with(|p| p.borrow_mut().clear());
    LAST.with(|p| p.borrow_mut().clear());
}

/// Resolve the hex attacks against `snapshot`: each weapon spends its heat, marks its arm or leg as fired and rolls once.
pub fn resolve(board: &Board, snapshot: &[Mech], mechs: &mut [Mech], attacks: &[HexAttack], rng: &mut Rng) {
    resolve_with_spots(board,snapshot,mechs,attacks,rng,None)
}

pub fn hex_spot_penalty(m:&Mech, i:usize, p:&crate::combat::SpotPlan) -> i32 {
    i32::from(p.spots[i].is_some() && m.tagged.is_none() && !crate::equipment_rules::console_active(m))
}

pub fn resolve_with_spots(board:&Board,snapshot:&[Mech],mechs:&mut [Mech],
                          attacks:&[HexAttack],rng:&mut Rng,spots:Option<&crate::combat::SpotPlan>) {
    for a in attacks {
        let att = &snapshot[a.attacker];
        if !att.alive || att.shutdown || att.pilot_unconscious || att.charge.is_some() {
            continue;
        }
        // p.123: an attack on a hex that cannot burn is legal but never lights it.
        if !board.in_bounds(a.hex) {
            continue;
        }
        let Some(tn) = hex_to_hit(board, att, a.w_idx, a.hex, a.twist, a.secondary) else { continue };
        let tn = tn + spots.map_or(0, |p| hex_spot_penalty(att,a.attacker,p));
        if std::env::var_os("BOT_COST_LOG").is_some() {
            eprintln!("COST hex {} {} {tn}",a.attacker,a.w_idx);
        }
        let w = att.weapons[a.w_idx];
        let spec = w.wtype.spec();
        let m = &mut mechs[a.attacker];
        if a.twist != crate::combat::ARMS_REVERSED && !att.prone && a.twist != 0 {
            m.torso_twist = a.twist.clamp(-1, 1);
            m.twisted_in_weapon_phase = true;
        }
        m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(spec.heat);
        if w.limb() == crate::mech::LOC_LA {
            m.arm_fired_this_turn[0] = true;
        } else if w.limb() == crate::mech::LOC_RA {
            m.arm_fired_this_turn[1] = true;
        } else if let crate::mech::LOC_LL | crate::mech::LOC_RL = w.loc as usize {
            m.leg_fired_this_turn[usize::from(w.loc as usize == crate::mech::LOC_RL)] = true; // Core p.81: that leg may not kick
        }
        crate::game_rules::count(crate::game_rules::C_HEX_ATTACK);
        LAST.with(|p| p.borrow_mut().push(*a));
        if i32::from(rng.roll_2d6()) >= tn {
            PENDING.with(|p| {
                let mut p = p.borrow_mut();
                match p.iter_mut().find(|(c, _)| *c == a.hex) {
                    Some((_, t)) => *t = t.saturating_add(FLAMER_HEAT),
                    None => p.push((a.hex, FLAMER_HEAT)),
                }
            });
        }
    }
}

/// The hex attacks made in the last Ranged Attack Phase on this thread.
pub fn last_attacks() -> Vec<HexAttack> {
    LAST.with(|p| p.borrow().clone())
}

/// End of the Ranged Attack Phase: every hex dealt 4 heat catches fire (p.123). Returns the hexes lit; the host then
/// refreshes `los::set_model_board`.
pub fn end_ranged_phase(board: &mut Board) -> Vec<Coord> {
    let pending: Vec<(Coord, u8)> = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    let mut lit = Vec::new();
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) {
        return lit;
    }
    for (c, heat) in pending {
        if heat >= IGNITE_HEAT && board.in_bounds(c) && ignitable(board.get(c)) {
            let h = board.get_mut(c);
            h.fire = FIRE_NEW;
            set_haze(h);
            crate::game_rules::count(crate::game_rules::C_HEX_IGNITED);
            lit.push(c);
        }
    }
    lit
}

/// End Phase: a fire lit this turn counts as burning since an earlier turn.
pub fn end_turn(board: &mut Board) {
    for h in board.hexes.iter_mut() {
        if h.fire == FIRE_NEW {
            h.fire = FIRE_OLD;
        }
    }
}

pub(crate) struct ScopeGuard {
    pending: Vec<(Coord,u8)>,
    last: Vec<HexAttack>,
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        PENDING.with(|v| v.replace(std::mem::take(&mut self.pending)));
        LAST.with(|v| v.replace(std::mem::take(&mut self.last)));
    }
}
pub(crate) fn scoped() -> ScopeGuard {
    ScopeGuard {
        pending: PENDING.with(|v| v.replace(vec![])),
        last: LAST.with(|v| v.replace(vec![])),
    }
}
