//! The chance that a volley destroys its target in the Weapon Attack Phase, counted the way the phase is resolved
//! (`direct::KILL_ROLLS`). `aim_plan::kill_chance` without the key counts critical hits one by one and leaves the fall from 20
//! points out; `direct_checks.rs` has both against rolled volleys.
//!
//! For each location: the chances of every amount of damage on it, together with the engine hits that its critical rolls gave
//! (for the head: the hits on the MechWarrior), each group of each weapon landing or not. A roll for critical hits gives 0 to 3
//! hits at once, drawn from the slots the location has left; a roll of 2 on the location table is one more roll. A hit on a bin
//! puts its 20 points (10 with CASE) into the structure, with the roll that follows or, if the location goes, the chance that
//! a second bin goes with it. What a destroyed limb or side torso passes on lands on the next location inward like a hit, past
//! the armor if it comes from an explosion. Then, by the chance that the volley does 20 points and the roll after them fails,
//! the same once more with the groups of the fall and its seatbelt roll. One answer serves every question with the same
//! volley at the same target (`KEPT`).
//!
//! A hit on a location that an explosion has destroyed is counted on the next one inward, by the chance that the weapons
//! before it set the explosion off; an arm goes with such a side torso. A gyro hit brings its own roll to stay up.
//!
//! Left out, and so the limits of it: the locations are taken as independent of each other and of the fall; within one
//! weapon's groups a location destroyed by an earlier group still takes the later ones; critical hits that find no slot do
//! not move inward; the hit on the MechWarrior that an explosion gives, short of the sixth; a second MechWarrior; falls from
//! leg hits; the removal of an immobile unit whose last weapon is hit (Core p.99).
use crate::aim_plan::{lands_on, lethal};
use crate::combat::{prob_2d6, weapon_to_hit_full};
use crate::direct::{outcomes, planned_cluster_mod, Twenty};
use crate::hex::Board;
use crate::los::Arc;
use crate::mech::{CritSlot, Mech, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_HD, LOC_LA, LOC_LL, LOC_LT, LOC_RA, LOC_RL, LOC_RT};

/// Points of damage followed on one location. With them: for the head the hits on the MechWarrior (0 to 5); elsewhere engine
/// hits (0 to 3) and `INNER`: what the location passes on comes from an explosion and meets no armor.
const K: usize = 128;
const X: usize = 8;
const INNER: usize = 4;

#[derive(Clone)]
struct Place {
    armor: usize,
    left: usize,
    lethal: bool,
    /// A hit here hurts the MechWarrior; so many hits kill.
    head: bool,
    fatal_hits: usize,
    /// Engine hits that destroy the unit.
    need: usize,
    /// Share of the groups landing here that come with a roll of 2 on the location table: set for each weapon.
    tac: f32,
    /// Chance of the roll of 2 itself, if it lands here.
    through: f32,
    /// Of one roll for critical hits here: the chance of j engine hits, with a bin hit (1) or the gyro hit (2), and nothing fatal.
    roll: [[f32; 4]; 4],
    /// The points of a bin here that reach the structure, whether CASE keeps them here, and the chance that a second bin goes
    /// when the first destroys the location.
    blast: usize,
    case: bool,
    second: f32,
    /// The chance that a bin goes when hits destroy the location with its bins whole.
    lost: f32,
    /// Chance of (damage, engine or MechWarrior hits), the unit alive, up to damage `top`: as long as that needs.
    p: Vec<f32>,
    top: usize,
}

/// Engine hits, and whether a bin (1) or the gyro (2) is hit, among `c` critical hits drawn from `slots` slots, and nothing
/// fatal.
fn draw(c: u8, slots: f32, engine: f32, fatal: f32, bins: f32, gyro: f32) -> [[f32; 4]; 4] {
    let mut out = [[0.0; 4]; 4];
    if c == 0 || slots < 1.0 {
        out[0][0] = 1.0;
        return out;
    }
    let other = (slots - engine - fatal - bins - gyro).max(0.0);
    for (share, rest, hit, what) in [
        (other, [engine, bins, gyro], 0, 0), (engine, [engine - 1.0, bins, gyro], 1, 0), (bins, [engine, bins - 1.0, gyro], 0, 1),
        (gyro, [engine, bins, gyro - 1.0], 0, 2),
    ] {
        if share <= 0.0 {
            continue;
        }
        let then = draw(c - 1, slots - 1.0, rest[0], fatal, rest[1], rest[2]);
        for j in 0..4 {
            for a in 0..4 {
                out[(j + hit).min(3)][a | what] += share / slots * then[j][a];
            }
        }
    }
    out
}

impl Place {
    fn new(t: &Mech, l: usize, arc: Arc, table: &[f32; 8]) -> Place {
        // A location that is gone already passes everything inward.
        let armor = if t.internal[l] == 0 { 0 } else { usize::from(t.armor[match l {
            LOC_CT if arc == Arc::Rear => ARMOR_CTR,
            LOC_LT if arc == Arc::Rear => ARMOR_LTR,
            LOC_RT if arc == Arc::Rear => ARMOR_RTR,
            _ => l,
        }]) };
        let console = crate::equipment_rules::has_console(t);
        let (mut slots, mut engine, mut fatal, mut bins, mut gyro, mut blast) = (0.0f32, 0.0, 0.0, 0.0, 0.0, 0u32);
        let cap = if t.has_case_ii[l] { 1 } else if t.has_case[l] { 10 } else { 20 };
        for k in (0..t.crit_counts[l] as usize).filter(|&k| !t.crit_hit[l][k] && t.crits[l][k] != CritSlot::Empty) {
            slots += 1.0;
            match t.crits[l][k] {
                CritSlot::Engine => engine += 1.0,
                CritSlot::Gyro => gyro += 1.0,
                CritSlot::Cockpit if !console => fatal += 1.0,
                CritSlot::ExtendedFuelTank(first) if crate::mek_coverage_a::fuel_available(t, l, first) => {
                    if t.pilot_hits >= 5 && !console {
                        fatal += 1.0;
                    } else {
                        bins += 1.0;
                        blast = blast.max(crate::mek_coverage_a::FUEL_BLAST.min(cap));
                    }
                }
                CritSlot::Ammo(b) => {
                    let b = t.ammo[b as usize];
                    let points = u32::from(b.shots) * crate::fire6::explosion_per_shot(&b);
                    if b.destroyed || points == 0 {
                    } else if t.feedback_kills() && !console {
                        fatal += 1.0; // the feedback of any explosion is the sixth hit
                    } else {
                        bins += 1.0;
                        blast = blast.max(points.min(cap));
                    }
                }
                _ => {}
            }
        }
        let limb = matches!(l, LOC_HD | LOC_LA | LOC_RA | LOC_LL | LOC_RL);
        let lethal = lethal(t, l);
        let mut roll = [[0.0; 4]; 4];
        let (miss, counts) = match crate::struct6::check_mod(t) {
            2 => (10.0, [(1, 11.0), (2, 9.0), (3, 5.0), (4, 1.0)]),
            -1 => (26.0, [(1, 7.0), (2, 3.0), (3, 0.0), (4, 0.0)]),
            _ => (21.0, [(1, 9.0), (2, 5.0), (3, 1.0), (4, 0.0)]),
        };
        roll[0][0] = miss / 36.0;
        for (c, ways) in counts {
            if ways == 0.0 { continue; }
            // A 12 blows a head or limb off (Core p.91): the end with the head, nothing more than its loss with a limb.
            let hits = if c >= 3 && limb { draw(0, 0.0, 0.0, 0.0, 0.0, 0.0) } else { draw(c, slots, engine, fatal, bins, gyro) };
            if c >= 3 && l == LOC_HD && lethal {
                continue;
            }
            for j in 0..4 {
                for a in 0..4 {
                    roll[j][a] += ways / 36.0 * hits[j][a];
                }
            }
        }
        // When the location goes, a roll picks among the slots that are left (`combat::check_lost_section`).
        let mut counts = counts;
        if limb { counts[2].1 = 0.0; counts[3].1 = 0.0; }
        let second = if bins < 2.0 { 0.0 } else {
            counts.iter()
                .map(|&(c, ways)| ways / 36.0 * draw(c, slots - 1.0, 0.0, 0.0, bins - 1.0, 0.0).iter().map(|x| x[1]).sum::<f32>()).sum()
        };
        let lost = if bins < 1.0 { 0.0 } else {
            counts.iter()
                .map(|&(c, ways)| ways / 36.0 * draw(c, slots, 0.0, 0.0, bins, 0.0).iter().map(|x| x[1]).sum::<f32>()).sum()
        };
        let through = match arc { Arc::Left => LOC_LT, Arc::Right => LOC_RT, _ => LOC_CT };
        let mut p = vec![0.0; X];
        p[0] = 1.0;
        Place {
            armor,
            left: armor + crate::struct6::structure_points(t, l) as usize,
            lethal,
            head: l == LOC_HD && !t.torso_cockpit(),
            fatal_hits: if console { usize::MAX } else { usize::from(t.shared_hits_to_death()) },
            need: usize::from(t.engine_limit()).saturating_sub(usize::from(t.engine_hits)),
            tac: 0.0,
            through: if l == through && table[l] > 0.0 { 1.0 / 36.0 } else { 0.0 },
            roll,
            blast: blast as usize,
            case: cap < 20,
            second,
            lost,
            p,
            top: 0,
        }
    }

    /// Mass `m` at damage `k` and count `x` after `n` rolls for critical hits.
    fn rolls(&self, out: &mut [f32], k: usize, x: usize, m: f32, n: u8, depth: u8) {
        let room = out.len() / X - 1;
        if n == 0 || m == 0.0 {
            out[k.min(room) * X + x] += m;
            return;
        }
        if self.head {
            return self.rolls(out, k, x, m * self.roll[0][0], n - 1, depth);
        }
        let (e, flag) = (x & 3, x & INNER);
        for j in 0..4 {
            for a in 0..4 {
                let m = m * self.roll[j][a];
                if m == 0.0 || e + j >= self.need {
                    continue; // the engine is gone
                }
                // Only the center torso holds a gyro and it passes nothing on: there the mark says that the gyro was hit.
                let x = (e + j) | flag | if a & 2 != 0 { INNER } else { 0 };
                if a & 1 == 0 {
                    self.rolls(out, k, x, m, n - 1, depth);
                    continue;
                }
                // A bin goes: its points into the structure.
                let k = k.max(self.armor) + self.blast;
                if k < self.left {
                    self.rolls(out, k, x, m, n - 1 + u8::from(depth < 2), depth + 1);
                } else if !self.lethal {
                    let (stays, on) = if self.case { (self.left.min(room), self.left.min(room)) } else { (k.min(room), (k + self.blast).min(room)) };
                    out[stays * X + (x | INNER)] += m * (1.0 - self.second);
                    out[on * X + (x | INNER)] += m * self.second;
                }
            }
        }
    }

    /// `d` points arrive at a location in state (`k`, `x`) with chance `m`: `direct` from a weapon or a fall, which may come
    /// with a roll of 2 on the location table; `inner` from an explosion further out, past the armor.
    fn land(&self, out: &mut [f32], k: usize, x: usize, m: f32, d: usize, direct: bool, inner: bool) {
        if m == 0.0 {
            return;
        }
        let flag = if inner && !self.head { INNER } else { 0 };
        let room = out.len() / X - 1;
        if d == 0 {
            out[k * X + x] += m;
        } else if k >= self.left && direct && x & INNER != 0 && !self.head {
            // Gone by an explosion: what it passes on is the explosion's, past the armor. A later hit meets the armor of the
            // next location and is counted there (`passing`).
            out[k * X + x] += m;
        } else if k >= self.left {
            out[(k + d).min(room) * X + (x | flag)] += m; // the location is gone: all of it goes inward
        } else {
            let x = if self.head { x + 1 } else { x };
            if self.head && x >= self.fatal_hits {
                return; // the sixth hit
            }
            let x = x.min(X - 1);
            let k = if inner { k.max(self.armor) + d } else { k + d };
            if k >= self.left {
                if !self.lethal {
                    // The location goes; a roll may set off a bin that was whole (`combat::check_lost_section`), and all of
                    // that goes inward. With CASE it stays here.
                    let boom = if self.case { 0.0 } else { self.lost };
                    out[k.min(room) * X + (x | flag)] += m * (1.0 - boom);
                    out[(k + self.blast).min(room) * X + (x | INNER)] += m * boom;
                }
                return;
            }
            let rolls = u8::from(k > self.armor);
            let tac = if direct { self.tac } else { 0.0 };
            self.rolls(out, k, x, m * (1.0 - tac), rolls, 0);
            self.rolls(out, k, x, m * tac, rolls + 1, 0);
        }
    }

    /// One group of `d` points lands here with chance `q`.
    fn group(&mut self, d: usize, q: f32) {
        if q <= 0.0 || d == 0 {
            return;
        }
        let top = self.reach(d, false);
        let mut out = vec![0.0; (top + 1) * X];
        for (i, &m) in self.p.iter().enumerate().filter(|x| *x.1 != 0.0) {
            out[i] += m * (1.0 - q);
            self.land(&mut out, i / X, i % X, m * q, d, true, false);
        }
        (self.p, self.top) = (out, top);
    }

    /// The most damage that can stand here after `d` more points arrive: `passed` from another location, which may be an
    /// explosion's and then begins past the armor.
    fn reach(&self, d: usize, passed: bool) -> usize {
        let hits = if passed { self.top.max(self.armor) + d } else { self.top + d };
        (if self.blast > 0 { hits.max(self.armor).max(self.left) + 2 * self.blast } else { hits }).min(K - 1)
    }

    /// Chance that an explosion has destroyed the location.
    fn blown(&self) -> f32 {
        let end = self.p.len();
        let all: f32 = self.p.iter().sum();
        let gone = self.p[(self.left * X).min(end)..end].iter().enumerate().filter(|x| x.0 % X & INNER != 0).map(|x| x.1).sum::<f32>();
        if all <= 0.0 { 0.0 } else { gone / all }
    }

    /// `points` in groups of `size`, each landing here with chance `q`.
    fn groups(&mut self, points: usize, size: usize, q: f32) {
        self.tac = if q > 0.0 { (self.through / q).min(1.0) } else { 0.0 };
        for _ in 0..points / size {
            self.group(size, q);
        }
        self.group(points % size, q);
    }

    /// The MechWarrior takes a hit with chance `q` (the seatbelt roll): for the head.
    fn injury(&mut self, q: f32) {
        let mut out = vec![0.0; self.p.len()];
        for (i, &m) in self.p.iter().enumerate().filter(|x| *x.1 != 0.0) {
            out[i] += m * (1.0 - q);
            if i % X + 1 < self.fatal_hits {
                out[i / X * X + (i % X + 1).min(X - 1)] += m * q;
            }
        }
        self.p = out;
    }

    /// What the location passes inward: (points, count, chance). `gain`: engine hits that its own loss adds.
    fn beyond(&self, gain: usize) -> Vec<(usize, usize, f32)> {
        let mut sum = vec![0.0; self.p.len()];
        for (i, &m) in self.p.iter().enumerate().filter(|x| *x.1 != 0.0) {
            let (k, x) = (i / X, i % X);
            if k < self.left {
                sum[x & 3] += m;
            } else {
                sum[(k - self.left) * X + (((x & 3) + gain).min(3) | (x & INNER))] += m;
            }
        }
        sum.iter().enumerate().filter(|x| *x.1 != 0.0).map(|(i, &m)| (i / X, i % X, m)).collect()
    }

    /// The location with what `from` passes to it. `engine`: the engine hits out there count with those here.
    fn with(&mut self, from: &[(usize, usize, f32)], engine: bool) {
        let top = self.reach(from.iter().map(|x| x.0).max().unwrap_or(0), true);
        let mut out = vec![0.0; (top + 1) * X];
        for (i, &m) in self.p.iter().enumerate().filter(|x| *x.1 != 0.0) {
            let (k, x) = (i / X, i % X);
            for &(points, theirs, q) in from {
                let x = if engine {
                    if (x & 3) + (theirs & 3) >= self.need {
                        continue;
                    }
                    x + (theirs & 3)
                } else {
                    x
                };
                self.land(&mut out, k, x, m * q, points, false, theirs & INNER != 0);
            }
        }
        (self.p, self.top) = (out, top);
    }
}

/// A side torso that the volley is likely to destroy, counted together with the center torso: a group lands on one of them,
/// and what the side torso passes on depends on what it took before. Taken apart they lose that, and with it kills where
/// much comes through (3.7 points in the set-up "through a side torso"). Only for a side torso without bins or engine slots,
/// whose critical hits do not matter here.
#[derive(Clone)]
struct Chain {
    side: usize,
    arm: usize,
    leg: usize,
    /// What the side torso has left; a row for each amount of damage on it, the last for "gone".
    left: usize,
    /// The center torso's numbers (its own table is not used), and its table for each row.
    ct: Place,
    rows: Vec<Vec<f32>>,
}

impl Chain {
    /// The side torso to follow so, if there is one: the weaker of those that qualify.
    fn new(t: &Mech, places: &[Place]) -> Option<Chain> {
        if t.engine_type.side_torso_engine_hits() > 0 {
            return None;
        }
        [(LOC_LT, LOC_LA, LOC_LL), (LOC_RT, LOC_RA, LOC_RL)].into_iter()
            .filter(|x| t.internal[x.0] > 0 && places[x.0].blast == 0 && !places[x.0].lethal && places[x.0].left <= 16)
            .min_by_key(|x| places[x.0].left)
            .map(|(side, arm, leg)| {
                let mut rows = vec![vec![0.0; X]; places[side].left + 1];
                rows[0][0] = 1.0;
                Chain { side, arm, leg, left: places[side].left, ct: places[LOC_CT].clone(), rows }
            })
    }

    /// `d` points land on the side torso in row `ks`, from a state of the center torso.
    fn on_side(&self, out: &mut [Vec<f32>], ks: usize, k: usize, x: usize, m: f32, d: usize, inner: bool) {
        if m == 0.0 {
        } else if ks == self.left {
            self.ct.land(&mut out[ks], k, x, m, d, false, inner);
        } else if ks + d < self.left {
            out[ks + d][k * X + x] += m;
        } else {
            self.ct.land(&mut out[self.left], k, x, m, ks + d - self.left, false, inner);
        }
    }

    /// One group of `d` points: on the center torso, on the side torso, or on the arm, which passes it on once the side
    /// torso is gone (`combat::destroy_location`).
    fn group(&mut self, d: usize, center: f32, side: f32, arm: f32) {
        if d == 0 || center + side + arm <= 0.0 {
            return;
        }
        self.ct.tac = if center > 0.0 { (self.ct.through / center).min(1.0) } else { 0.0 };
        let top = self.ct.reach(d, true);
        let mut out = vec![vec![0.0; (top + 1) * X]; self.left + 1];
        for ks in 0..=self.left {
            let passed = side + if ks == self.left { arm } else { 0.0 };
            for (i, &m) in self.rows[ks].iter().enumerate().filter(|x| *x.1 != 0.0) {
                out[ks][i] += m * (1.0 - center - passed);
                self.ct.land(&mut out[ks], i / X, i % X, m * center, d, true, false);
                self.on_side(&mut out, ks, i / X, i % X, m * passed, d, false);
            }
        }
        self.rows = out;
        self.ct.top = top;
    }

    fn groups(&mut self, points: usize, size: usize, center: f32, side: f32, arm: f32) {
        for _ in 0..points / size {
            self.group(size, center, side, arm);
        }
        self.group(points % size, center, side, arm);
    }

    /// The center torso after what the arm and the leg pass to the side torso.
    fn center(&self, places: &[Place]) -> Place {
        let mut c = self.clone();
        for limb in [self.arm, self.leg] {
            let from = places[limb].beyond(0);
            let top = c.ct.reach(from.iter().map(|x| x.0).max().unwrap_or(0), true);
            let mut out = vec![vec![0.0; (top + 1) * X]; c.left + 1];
            for ks in 0..=c.left {
                for (i, &m) in c.rows[ks].iter().enumerate().filter(|x| *x.1 != 0.0) {
                    for &(points, theirs, q) in &from {
                        if points == 0 {
                            out[ks][i] += m * q;
                        } else {
                            c.on_side(&mut out, ks, i / X, i % X, m * q, points, theirs & INNER != 0);
                        }
                    }
                }
            }
            c.rows = out;
            c.ct.top = top;
        }
        let mut ct = c.ct.clone();
        ct.p = vec![0.0; (c.ct.top + 1) * X];
        for row in &c.rows {
            for (x, y) in ct.p.iter_mut().zip(row) {
                *x += y;
            }
        }
        ct
    }
}

/// Chance that the target lives, from the locations as the volley left them: with its gyro not hit by the volley, and hit.
fn lives(t: &Mech, places: &[Place], chain: Option<&Chain>) -> [f32; 2] {
    if t.engine_hits >= t.engine_limit() {
        return [0.0; 2];
    }
    let side = |torso: usize, arm: usize, leg: usize| {
        let mut s = places[torso].clone();
        s.with(&places[arm].beyond(0), false);
        s.with(&places[leg].beyond(0), false);
        s.beyond(if t.internal[torso] == 0 { 0 } else { usize::from(t.slot_width(t.engine_type.side_torso_engine_hits())) })
    };
    let mut ct = chain.map_or_else(|| places[LOC_CT].clone(), |c| c.center(places));
    if chain.is_none_or(|c| c.side != LOC_LT) {
        ct.with(&side(LOC_LT, LOC_LA, LOC_LL), true);
    }
    if chain.is_none_or(|c| c.side != LOC_RT) {
        ct.with(&side(LOC_RT, LOC_RA, LOC_RL), true);
    }
    let head = places[LOC_HD].p.iter().sum::<f32>();
    [0, INNER].map(|gyro| ct.p.iter().enumerate().filter(|x| x.0 % X & INNER == gyro).map(|x| x.1).sum::<f32>() * head)
}

thread_local! {
    /// Answers by what they depend on: the volley as it lands and the target's state.
    static KEPT: std::cell::RefCell<Vec<(u64, u64, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
}
const SLOTS: usize = 4096;

/// Two numbers from all that an answer depends on.
struct Key(u64, u64);
impl Key {
    fn add(&mut self, v: u64) {
        self.0 = (self.0 ^ v).wrapping_mul(0x0100_0000_01b3);
        self.1 = (self.1.rotate_left(29) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// A hit on a location that was gone before the volley, or that an explosion has destroyed in it, is a hit on the next one
/// inward: its share goes there, by the chance `gone` of that. An arm goes with its side torso (`combat::destroy_location`).
/// (A location that the volley's hits destroy keeps its later hits and passes them on itself.)
fn passing(mut on: [f32; 8], gone: &[f32; 8]) -> [f32; 8] {
    for (from, to) in [(LOC_LA, LOC_LT), (LOC_LL, LOC_LT), (LOC_RA, LOC_RT), (LOC_RL, LOC_RT), (LOC_LT, LOC_CT), (LOC_RT, LOC_CT)] {
        let arm = matches!(from, LOC_LA | LOC_RA);
        let lost = if arm { 1.0 - (1.0 - gone[from]) * (1.0 - gone[to]) } else { gone[from] };
        let moved = on[from] * lost;
        on[to] += moved;
        on[from] -= moved;
    }
    on
}

/// The chance that the weapons of `mask` of unit `a_idx`, twisted by `twist`, destroy unit `t_idx` in this Weapon Attack Phase.
/// Rapid-fire weapons of `single_mask` fire one shot.
pub fn kill_chance(board: &Board, mechs: &[Mech], a_idx: usize, t_idx: usize, twist: i8, mask: u32, single_mask: u32) -> f32 {
    let (a, t) = (&mechs[a_idx], &mechs[t_idx]);
    let arc = crate::los::combat_arc(board, a, t);
    let table = crate::aiming::shares(arc);
    let ecm = crate::ecm6::pair(board, mechs, a, t);
    // The chance to fall: after 20 points, after a gyro hit (a second one is a fall without a roll), and after both, which
    // is two rolls with both modifiers (Core pp.110-111).
    let down = t.prone || crate::charge_dfa::airborne(t);
    let falls = if down { 0.0 } else { crate::direct::fails_after_twenty(board, mechs, t) };
    let hex = board.get(t.pos);
    let base = i32::from(t.piloting) + crate::combat::psr_forecast_at(board, mechs, t) + i32::from(hex.ice.is_some()) + crate::ground::current(hex);
    let (gyro, both) = if down {
        (0.0, 0.0)
    } else if t.gyro_hits > 0 || t.is_immobile() {
        (1.0, 1.0)
    } else {
        (1.0 - prob_2d6(base + 2), 1.0 - prob_2d6(base + 3) * prob_2d6(base + 3))
    };
    let water = board.get(t.pos).water > 0;
    // The shots: weapon, chance to hit, where a hit lands, range of its damage, cluster modifier, shots.
    let mut shots = vec![];
    let mut key = Key(0xcbf2_9ce4_8422_2325, 0x1234_5678_9abc_def1);
    for w in (0..a.num_weapons as usize).filter(|w| mask >> w & 1 == 1) {
        let Some((tn, cover, indirect)) = weapon_to_hit_full(board, mechs, a_idx, t_idx, w, twist, false) else { continue };
        let (on, floating) = lands_on(board, a, t, w, cover, &table, arc);
        let range = crate::combat::damage_distance(board, a, w, t);
        let cmod = planned_cluster_mod(a, w, t, ecm, indirect);
        let n = crate::combat::rapid_fire_shots(a, w, single_mask >> w & 1 == 1);
        if prob_2d6(tn) > 0.0 {
            key.add(a.weapons[w].wtype as u64 | (tn as u64 & 0xff) << 8 | (range as u64 & 0xff) << 16 | (cmod as u64 & 0xff) << 24 | u64::from(n) << 32
                | on.iter().fold(0u64, |h, x| h.wrapping_mul(31) ^ u64::from(x.to_bits())) << 36);
            if board.floating_crits {
                for p in floating { key.add(u64::from(p.to_bits())); }
            }
            shots.push((w, prob_2d6(tn), on, floating, range, cmod, n));
        }
    }
    if shots.is_empty() {
        return 0.0;
    }
    key.add(u64::from(gyro.to_bits()) | u64::from(t.gyro_hits) << 32);
    key.add(arc as u64 | u64::from(falls.to_bits()) << 8 | u64::from(water) << 40 | u64::from(t.engine_hits) << 41 | u64::from(t.pilot_hits) << 44
        | u64::from(t.tonnage) << 48 | u64::from(t.engine_type as u8) << 56 | u64::from(t.cockpit) << 60);
    for l in 0..8 {
        key.add(u64::from(t.armor[l]) | u64::from(t.internal[l]) << 8 | u64::from(t.has_case[l]) << 16 | u64::from(t.has_case_ii[l]) << 17
            | (0..t.crit_counts[l] as usize).fold(0u64, |h, k| h | u64::from(t.crit_hit[l][k]) << k) << 18
            | (0..t.crit_counts[l] as usize).fold(0u64, |h, k| h.wrapping_mul(7) ^ match t.crits[l][k] {
                CritSlot::Empty => 0,
                CritSlot::Engine => 1,
                CritSlot::Cockpit => 2,
                CritSlot::Ammo(b) => 3 + u64::from(b),
                _ => 99,
            }) << 32);
    }
    key.add(u64::from(t.armor[ARMOR_CTR]) | u64::from(t.armor[ARMOR_LTR]) << 8 | u64::from(t.armor[ARMOR_RTR]) << 16 | u64::from(t.weather.gravity as u8) << 24
        | u64::from(t.piloting) << 32 | u64::from(crate::equipment_rules::has_console(t)) << 40);
    for b in &t.ammo[..t.num_ammo as usize] {
        key.add(b.wtype as u64 | u64::from(b.shots) << 8 | u64::from(b.destroyed) << 24 | u64::from(b.loc) << 25);
    }
    // The compact release key does not describe special ammunition, structures or Angel ECM.
    let cache = a.x6_empty() && t.x6_empty() && !crate::fire6::special(a) && !ecm.breaks_streak();
    let slot = (key.0 as usize) % SLOTS;
    if let Some(kept) = KEPT.with(|c| c.borrow().get(slot).copied()).filter(|x| cache && x.0 == key.0 && x.1 == key.1) {
        return kept.2;
    }
    let mut places: Vec<Place> = (0..8).map(|l| Place::new(t, l, arc, &table)).collect();
    let mut sum = Twenty::default();
    let mut gone: [f32; 8] = std::array::from_fn(|l| f32::from(u8::from(t.internal[l] == 0)));
    let mut chain = Chain::new(t, &places);
    let chain_side = chain.as_ref().map(|c| c.side);
    let chained = |l: usize| chain_side.is_some_and(|s| l == s || l == LOC_CT);
    for &(w, hit, on, floating, range, cmod, n) in &shots {
        let (ways, count) = outcomes(a, w, t, range, cmod, n, ecm, 0);
        if count == 0 {
            continue;
        }
        sum.weapon(&ways[..count], hit, on.iter().sum());
        // Where the weapon's hits land, with the locations that the weapons before it may have destroyed.
        let on = passing(on, &gone);
        if board.floating_crits {
            let tac = passing(floating, &gone);
            for (place, p) in places.iter_mut().zip(tac) { place.through = p; }
            if let Some(c) = chain.as_mut() { c.ct.through = tac[LOC_CT]; }
        }
        if let Some(c) = chain.as_mut() {
            let before = c.clone();
            let mut after: Vec<Vec<f32>> = before.rows.iter().map(|r| r.iter().map(|x| x * (1.0 - hit)).collect()).collect();
            let mut top = before.ct.top;
            for &(chance, points, size) in &ways[..count] {
                let mut then = before.clone();
                then.groups(points, size, on[LOC_CT], on[c.side], on[c.arm]);
                for (row, new) in after.iter_mut().zip(&then.rows) {
                    if new.len() > row.len() {
                        row.resize(new.len(), 0.0);
                    }
                    for (x, y) in row.iter_mut().zip(new) {
                        *x += hit * chance * y;
                    }
                }
                top = top.max(then.ct.top);
            }
            c.rows = after;
            c.ct.top = top;
        }
        for (l, place) in places.iter_mut().enumerate().filter(|x| on[x.0] > 0.0 && !chained(x.0)) {
            let before = place.clone();
            let mut after: Vec<f32> = before.p.iter().map(|x| x * (1.0 - hit)).collect();
            let mut top = before.top;
            for &(chance, points, size) in &ways[..count] {
                let mut then = before.clone();
                then.groups(points, size, on[l]);
                if then.p.len() > after.len() {
                    after.resize(then.p.len(), 0.0);
                }
                for (x, y) in after.iter_mut().zip(&then.p) {
                    *x += hit * chance * y;
                }
                top = top.max(then.top);
            }
            (place.p, place.top) = (after, top);
        }
        for l in 0..8 {
            gone[l] = if t.internal[l] == 0 { 1.0 } else if matches!(l, LOC_HD | LOC_CT) { 0.0 } else { places[l].blown() };
        }
    }
    let stands = lives(t, &places, chain.as_ref());
    // The fall: its groups of 5 on the front table, and the seatbelt roll.
    let twenty = sum.chance();
    let falls = [twenty * falls, twenty * both + (1.0 - twenty) * gyro];
    let answer = if down {
        1.0 - stands[0] - stands[1]
    } else {
        let base = u32::from(t.fall_damage_on_terra());
        let points = crate::armour6::fall(t, t.weather.fall(if water { base / 2 } else { base }) as f32).round() as usize;
        let mut front = crate::aiming::shares(Arc::Front);
        let fall_tac = board.floating_crits.then(|| passing(crate::floating_crits::redistribute(&mut front, t, Arc::Front), &gone));
        let front = passing(front, &gone);
        let unbelted = if t.is_immobile() { 1.0 } else { 1.0 - prob_2d6(i32::from(t.piloting)) };
        // Once for the volleys that left the gyro alone and once for those that hit it: they fall by different chances.
        let mut alive = 0.0;
        for (g, mark) in [0, INNER].into_iter().enumerate() {
            let mut fallen = places.clone();
            for (i, m) in fallen[LOC_CT].p.iter_mut().enumerate() {
                if i % X & INNER != mark {
                    *m = 0.0;
                }
            }
            for (l, place) in fallen.iter_mut().enumerate().filter(|x| !chained(x.0)) {
                place.through = fall_tac.map_or(if l == LOC_CT { 1.0 / 36.0 } else { 0.0 }, |tac| tac[l]);
                place.groups(points, 5, front[l]);
            }
            let fallen_chain = chain.clone().map(|mut c| {
                for row in &mut c.rows {
                    for (i, m) in row.iter_mut().enumerate() {
                        if i % X & INNER != mark {
                            *m = 0.0;
                        }
                    }
                }
                c.ct.through = fall_tac.map_or(1.0 / 36.0, |tac| tac[LOC_CT]);
                c.groups(points, 5, front[LOC_CT], front[c.side], front[c.arm]);
                c
            });
            if fallen[LOC_HD].head {
                fallen[LOC_HD].injury(unbelted);
            }
            alive += (1.0 - falls[g]) * stands[g] + falls[g] * lives(t, &fallen, fallen_chain.as_ref()).iter().sum::<f32>();
        }
        1.0 - alive
    };
    if !cache { return answer; }
    KEPT.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_empty() {
            c.resize(SLOTS, (0, 0, 0.0));
        }
        c[slot] = (key.0, key.1, answer);
    });
    answer
}
