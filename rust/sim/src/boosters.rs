//! MASC and the supercharger (Core pp.45, 180, 204). A unit activates them as it declares a run and rolls for each
//! before it moves. If a roll fails, the unit has not moved yet and chooses its run again with the MP it has left; the
//! critical hit check of the failure is made at the end of its movement.
use crate::combat::prob_2d6;
use crate::hex::Board;
use crate::mech::{escalating_failure_tn, CritSlot, Mech, LOC_CT, LOC_LA, LOC_LL, LOC_RA, LOC_RL};
use crate::movement::MoveCandidate;
use crate::rng::Rng;

/// Bits of `MoveCandidate::boost`, and places in `Mech::boosters`.
pub const MASC: u8 = 1;
pub const SUPERCHARGER: u8 = 2;
pub const BOTH: u8 = MASC | SUPERCHARGER;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Booster {
    /// Aboard, armed and not hit.
    pub works: bool,
    /// Turns in a row, less one for each turn without use since (Core p.180).
    pub level: u8,
    pub used: bool,
    pub failed: bool,
    /// It failed this turn, and its critical hit check is still to come.
    pub owed: bool,
}

impl Booster {
    /// The Avoid Number of its next roll (Core p.180: turn 5 and later are one row).
    pub fn target(&self) -> u8 {
        escalating_failure_tn(self.level.saturating_add(1).min(5))
    }

    pub fn failure_chance(&self) -> f32 {
        1.0 - prob_2d6(i32::from(self.target()))
    }

    /// Between two turns: each turn without use "reduce[s] the turn interval by one" (Core p.180, Core fix 0262).
    fn next_turn(&mut self) {
        self.level = if self.used { self.level.saturating_add(1) } else { self.level.saturating_sub(1) };
        *self = Self { works: self.works, level: self.level, ..Self::default() };
    }
}

pub(crate) fn next_turn(m: &mut Mech) {
    m.boosters.iter_mut().for_each(Booster::next_turn);
}

fn on() -> bool {
    crate::game_rules::on(crate::game_rules::COCKPITS_AND_BOOSTERS)
}

/// The devices the unit can activate now, as bits. `on_entry`: also as it walks onto the map (`BOOSTED_WALK_ON`; Core pp.204, 224).
pub fn ready(m: &Mech, on_entry: bool) -> u8 {
    if !on() || m.moved_this_turn || m.mid_move() || m.walk_on != 0 && !on_entry || m.boosters.iter().any(|b| b.used) {
        return 0;
    }
    (0..2).filter(|&k| m.boosters[k].works).map(|k| 1 << k).sum()
}

/// Running MP with `n` working devices (Core p.45), all rounded up.
pub fn run_mp(m: &Mech, n: u32) -> u8 {
    let walk = m.effective_walk_mp();
    match n {
        0 => m.effective_run_mp(),
        1 => walk.saturating_mul(2).saturating_sub(crate::armour6::run_penalty(m)),
        _ => walk.saturating_mul(2).saturating_add(walk.div_ceil(2)).saturating_sub(crate::armour6::run_penalty(m)),
    }
}

/// Running MP this turn: with the devices whose roll succeeded and that still work.
pub fn run_limit(m: &Mech) -> u8 {
    run_mp(m, if on() { m.boosters.iter().filter(|b| b.used && !b.failed && b.works).count() as u32 } else { 0 })
}

/// How many devices a move needs beyond the plain run, with their Running MP: one, then both.
pub(crate) fn tiers(m: &Mech) -> impl Iterator<Item = (u8, u8)> + use<> {
    tiers_with(m, ready(m, false))
}

/// The same for the devices `have`, as `ready` gives them.
pub(crate) fn tiers_with(m: &Mech, have: u8) -> impl Iterator<Item = (u8, u8)> + use<> {
    let have = have.count_ones();
    let plain = m.effective_run_mp();
    let limits = [(MASC, run_mp(m, 1)), (BOTH, run_mp(m, 2))];
    let mut below = plain;
    limits.into_iter().take(have as usize).filter(move |&(_, mp)| {
        let more = mp > below;
        below = below.max(mp);
        more
    })
}

/// The menu so far marks a move that needs one device with `MASC`. Name the device: if the unit has both, either one or,
/// against a failure, both.
pub(crate) fn name_devices(m: &Mech, out: &mut Vec<MoveCandidate>) {
    name_devices_of(ready(m, false), out);
}

pub(crate) fn name_devices_of(have: u8, out: &mut Vec<MoveCandidate>) {
    if have == SUPERCHARGER {
        out.iter_mut().filter(|c| c.boost != 0).for_each(|c| c.boost = SUPERCHARGER);
    } else if have == BOTH {
        for k in 0..out.len() {
            if out[k].boost == MASC {
                out.push(MoveCandidate { boost: SUPERCHARGER, ..out[k] });
                out.push(MoveCandidate { boost: BOTH, ..out[k] });
            }
        }
    }
}

thread_local! {
    static FAILING: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

/// The next activation in this thread does not roll: the devices of `failing` fail and the others work. For a search that
/// plays each outcome and weighs it by its chance.
pub fn decide_next(failing: Option<u8>) {
    FAILING.with(|f| f.set(failing));
}

/// The outcomes of activating `boost`: which devices fail, and the chance of it.
pub fn outcomes(m: &Mech, boost: u8) -> Vec<(u8, f64)> {
    let mut out = vec![(0, 1.0)];
    for k in (0..2).filter(|k| boost & (1 << k) != 0) {
        let p = f64::from(m.boosters[k].failure_chance());
        out = out.into_iter().flat_map(|(f, q)| [(f, q * (1.0 - p)), (f | 1 << k, q * p)]).collect();
    }
    out
}

/// Roll for the devices of a declared run, MASC first. False if one failed: the unit chooses a run again.
pub(crate) fn activate(m: &mut Mech, boost: u8, rng: &mut Rng) -> bool {
    let mut good = true;
    let decided = FAILING.with(|f| f.take());
    for k in 0..2 {
        if boost & (1 << k) == 0 || !m.boosters[k].works || m.boosters[k].used {
            continue;
        }
        let failed = decided.map_or_else(|| rng.roll_2d6() < m.boosters[k].target(), |f| f & (1 << k) != 0);
        let b = &mut m.boosters[k];
        (b.used, b.failed, b.owed) = (true, failed, failed);
        if failed && 1 << k == SUPERCHARGER {
            b.works = false;
            for loc in 0..8 {
                if let Some(s) = (0..m.crit_counts[loc] as usize).find(|&s| m.crits[loc][s] == CritSlot::Supercharger && !m.crit_hit[loc][s]) {
                    m.crit_hit[loc][s] = true;
                    break;
                }
            }
        }
        good &= !failed;
    }
    m.run_only = !good;
    good
}

/// The critical hit checks of failed devices, at the end of the unit's movement: MASC on one leg, the supercharger on the
/// topmost engine slots of the center torso.
pub(crate) fn settle(board: &Board, m: &mut Mech, rng: &mut Rng) {
    if !m.boosters.iter().any(|b| b.owed) || crate::fall_risk::watching() {
        return;
    }
    let before = *m;
    for k in 0..2 {
        if !std::mem::take(&mut m.boosters[k].owed) || !m.alive {
            continue;
        }
        let hits = match rng.roll_2d6() {
            2..=7 => 0,
            8..=9 => 1,
            10..=11 => 2,
            _ => 3,
        };
        if hits == 0 {
            continue;
        }
        // Core pp.81, 204: the leg by the front column of the Kick Location Table, 1-3 right, 4-6 left (Core patch 0263)
        let mut leg = if 1 << k == MASC { crate::combat::roll_kick_location(crate::los::Arc::Front, rng) } else { LOC_CT };
        // One of a quad's four legs (Core p.204, "one random leg"; reading Q-R3): the side, then front or rear.
        if m.is_quad() && 1 << k == MASC && rng.d6() <= 3 {
            leg = if leg == LOC_LL { LOC_LA } else { LOC_RA };
        }
        for _ in 0..hits {
            if 1 << k == MASC {
                crate::combat::apply_random_crit_in_loc(board, m, leg, true, rng);
            } else if let Some(s) = (0..m.crit_counts[LOC_CT] as usize).find(|&s| m.crits[LOC_CT][s] == CritSlot::Engine && !m.crit_hit[LOC_CT][s]) {
                crate::combat::apply_single_crit(board, m, LOC_CT, s, true, rng);
            }
        }
    }
    crate::combat::checks_after_hits(board, m, &before, rng);
}

/// Worth of a unit's speed, as the speed factor of its battle value: MP are Running MP and half the Jumping MP.
fn speed_worth(m: &Mech, walk_to_run: f32) -> f32 {
    let mp = walk_to_run * f32::from(m.effective_walk_mp()) + f32::from(m.active_jump_jets) / 2.0;
    (1.0 + (mp - 5.0) / 10.0).max(0.1).powf(1.2)
}

/// Queen's price of ending a move prone, in points of damage.
const PRONE: f32 = 4.5;

/// Expected loss from one fall at the end of the move: its damage, lying prone, and a knocked-out MechWarrior (Core pp.115-117),
/// whose 'Mech is worth half, as the bots value an immobile one.
fn fall_loss(m: &Mech, worth: f32) -> f32 {
    f32::from(m.fall_damage() as u8) + fall_loss_beside_damage(m, worth)
}

/// The same without the damage of the fall.
pub(crate) fn fall_loss_beside_damage(m: &Mech, worth: f32) -> f32 {
    fall_loss_from(m, worth, 0)
}

/// The same for a fall from `levels` above: each makes the roll against a MechWarrior hit harder by 1 (Core p.117). The sixth hit
/// kills, and the unit is lost. Not counted: the second MechWarrior of a command console, and a head hit by the fall's own damage groups,
/// 1 in 36 each.
pub(crate) fn fall_loss_from(m: &Mech, worth: f32, levels: u8) -> f32 {
    if m.is_tripod() {
        // Core p.237. Each active crewmember makes a separate roll. A failed
        // consciousness check matters most when no other pilot can take over.
        let hurt=if m.is_immobile() {1.0} else {1.0-prob_2d6(i32::from(m.piloting)+i32::from(levels))};
        let mut all_down=1.0;
        let mut all_dead=1.0;
        for seat in 0..3 {
            if crate::big_meks::seats(m)&!m.x6().crew_down&(1<<seat)!=0 {
                let hits=m.x6().crew_hits[seat]+1;
                all_dead*=if hits>=6 {hurt} else {0.0};
                all_down*=hurt*if hits>=6 {1.0} else {1.0-prob_2d6(i32::from(escalating_failure_tn(hits)))};
            } else if crate::big_meks::seats(m)&(1<<seat)!=0 && m.x6().crew_hits[seat]<5 {
                all_dead=0.0;
            }
        }
        // Price unconsciousness at half the unit, death at the whole unit.
        return PRONE+0.5*(all_down+all_dead)*worth;
    }
    let hurt = 1.0 - prob_2d6(i32::from(m.piloting) + i32::from(levels));
    let hits = m.pilot_hits.saturating_add(1);
    let lost = if hits >= 6 { 1.0 } else { 0.5 * (1.0 - prob_2d6(i32::from(escalating_failure_tn(hits)))) };
    PRONE + hurt * lost * worth
}

/// What `m` loses if these slots of a leg are hit (Core pp.90, 110-113, 204).
fn leg_loss(m: &Mech, leg: usize, slots: &[usize], worth: f32) -> f32 {
    let mut hit = *m;
    let (side, mut roll, mut blast) = (usize::from(leg == LOC_RL), false, 0.0);
    for &s in slots {
        let slot = m.crits[leg][s];
        if matches!(leg, LOC_LA | LOC_RA) && matches!(slot, CritSlot::Hip | CritSlot::UpperLeg | CritSlot::LowerLeg | CritSlot::Foot) {
            crate::quad6::hit_front_leg(&mut hit, leg, slot);
            roll |= slot != CritSlot::Foot;
            continue;
        }
        match slot {
            CritSlot::Hip => (hit.leg_hip_hit[side], roll) = (true, true),
            CritSlot::UpperLeg | CritSlot::LowerLeg => {
                hit.leg_upper_lower_hits[side] += 1;
                roll = true;
            }
            CritSlot::Foot => hit.leg_foot_hit[side] = true,
            CritSlot::JumpJet => hit.active_jump_jets = hit.active_jump_jets.saturating_sub(1),
            CritSlot::Ammo(b) if !m.ammo[b as usize].destroyed => {
                let bin = &m.ammo[b as usize];
                let cap = if m.has_case_ii[leg] { 1 } else if m.has_case[leg] { 10 } else { 20 };
                blast += (bin.wtype.ammo_explosion_dmg_per_shot() * u32::from(bin.shots)).min(cap) as f32;
            }
            _ => {}
        }
    }
    let slower = worth * (1.0 - speed_worth(&hit, 1.5) / speed_worth(m, 1.5));
    let falls = if roll && !m.prone { 1.0 - prob_2d6(i32::from(m.piloting) + hit.psr_damage_mod() + hit.cockpit_psr_mod()) } else { 0.0 };
    slower.max(0.0) + falls * fall_loss(m, worth) + blast
}

/// Expected loss from a failure of device `k`, in points of damage, over every result of its critical hit check. The unit's
/// armor and structure are its whole worth.
pub fn failure_cost(m: &Mech, k: usize) -> f32 {
    const HITS: [f32; 4] = [21.0 / 36.0, 9.0 / 36.0, 5.0 / 36.0, 1.0 / 36.0];
    let worth = crate::displace::remaining_points(m);
    if 1 << k == SUPERCHARGER {
        // The device is lost. An engine hit makes 5 heat a turn, taken from the half of the worth that is firepower.
        let device = 1.0 - speed_worth(m, 1.5) / speed_worth(m, 2.0);
        return worth * (1..4).map(|n| HITS[n] * if usize::from(m.engine_hits) + n >= 3 { 1.0 } else {
            (device + 0.5 * (5.0 * n as f32 / f32::from(m.base_cooling().max(1))).min(1.0)).min(1.0)
        }).sum::<f32>() + worth * HITS[0] * device;
    }
    let mut loss = 0.0;
    let legs = crate::quad6::legs(m);
    for &leg in legs {
        if leg==crate::big_meks::CL {continue;}
        let open: Vec<usize> = (0..m.crit_counts[leg] as usize).filter(|&s| !m.crit_hit[leg][s] && m.crits[leg][s] != CritSlot::Empty).collect();
        if m.leg_unusable(leg) || open.is_empty() {
            continue;
        }
        // Every choice of slots is equally likely.
        let mut sums = [(0.0f32, 0.0f32); 4];
        for set in 1u32..1 << open.len() {
            let n = set.count_ones() as usize;
            if n <= 3 {
                let slots: Vec<usize> = (0..open.len()).filter(|i| set >> i & 1 == 1).map(|i| open[i]).collect();
                sums[n].0 += leg_loss(m, leg, &slots, worth);
                sums[n].1 += 1.0;
            }
        }
        loss += 1.0 / legs.len() as f32 * (1..4).map(|n| { let (sum, sets) = sums[n.min(open.len())]; HITS[n] * sum / sets }).sum::<f32>();
    }
    loss.min(worth)
}

/// Whether a unit whose device failed could still make this move, as a run (Core p.44).
pub fn after_failure(m: &Mech, c: &MoveCandidate) -> bool {
    c.boost == 0 && c.mode != crate::mech::MoveMode::Jump && !c.run_path.has_backward() && c.mp_spent <= m.effective_run_mp()
}

/// The planners score a boosted move as if every roll succeeded. This replaces those scores by their expectation: a failure
/// leaves the unit the best run it has, and costs `point` for each point of `failure_cost`. `scored` holds (score, index in
/// `cands`); without a run in it, `plain` is the score of the best one.
pub fn weigh<S: Copy + Into<f64>>(m: &Mech, cands: &[MoveCandidate], scored: &mut [(S, usize)], plain: Option<f64>, point: f64,
    back: impl Fn(f64) -> S) {
    if !scored.iter().any(|&(_, i)| cands[i].boost != 0) {
        return;
    }
    let best = |keep: &dyn Fn(&MoveCandidate) -> bool| scored.iter().filter(|&&(_, i)| keep(&cands[i])).map(|&(s, _)| s.into()).fold(f64::NEG_INFINITY, f64::max);
    let mut run = best(&|c| after_failure(m, c)).max(plain.unwrap_or(f64::NEG_INFINITY));
    if run == f64::NEG_INFINITY {
        // Nothing to compare with: the worst of the list.
        run = scored.iter().map(|&(s, _)| s.into()).fold(f64::INFINITY, f64::min);
    }
    let single = run_mp(m, 1);
    let one = best(&|c| c.boost != 0 && c.mp_spent <= single).max(run);
    let p = [0, 1].map(|k| f64::from(m.boosters[k].failure_chance()));
    let cost = [0, 1].map(|k| p[k] * point * f64::from(failure_cost(m, k)));
    for (s, i) in scored.iter_mut() {
        let c = &cands[*i];
        let v: f64 = (*s).into();
        *s = back(match c.boost {
            0 => continue,
            BOTH => {
                let half = if c.mp_spent <= single { v } else { one };
                (1.0 - p[0]) * (1.0 - p[1]) * v + (p[0] + p[1] - 2.0 * p[0] * p[1]) * half + p[0] * p[1] * run - cost[0] - cost[1]
            }
            b => {
                let k = usize::from(b == SUPERCHARGER);
                (1.0 - p[k]) * v + p[k] * run - cost[k]
            }
        });
    }
}
