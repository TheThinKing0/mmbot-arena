//! Dice by purpose, and other ways to compare candidates on matched luck, for the simulated rounds inside a bot's own search.
//! Off by default: without a `Keyed` guard every function here does nothing.
use crate::rng::Rng;
use std::cell::{Cell, RefCell};

/// How the dice of one simulated round are made.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mode {
    /// Every purpose has a stream of its own from this number.
    pub key: u64,
    /// The opposite face on every die.
    pub mirror: bool,
    /// 1: hit locations drawn evenly over the simulated rounds of a decision; 2: to-hit and cluster rolls too.
    pub even: u8,
    /// This round's number within the decision, and the number that all rounds of the decision share, for `even`.
    pub sample: u32,
    pub base: u64,
    /// Close to the expected number of hits and the expected cluster size, instead of rolls for them.
    pub expect: bool,
    /// A kill through the head is not rolled for: its chance is noted (`fatal_head`, `take_fatal_heads`) and the location rolled again.
    pub heads: bool,
}

thread_local! {
    static MODE: Cell<Option<Mode>> = const { Cell::new(None) };
    /// The purpose set last, and the even draws made for it.
    static PURPOSE: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    static VOTE: Cell<Option<u64>> = const { Cell::new(None) };
    /// Expected hits so far, by shooter and target.
    static OWED: RefCell<Vec<(usize, usize, f32)>> = const { RefCell::new(Vec::new()) };
    /// Chance of each unit, by its place in the roster, that no hit of the volley killed it through the head.
    static HEADS: RefCell<Vec<(usize, f64)>> = const { RefCell::new(Vec::new()) };
}

/// What a die is for, with `split`.
#[derive(Clone, Copy)]
pub enum For { Move, Policy, HitRoll, Damage, FireChecks, FirePilot, HexAttack, Blow, BlowDamage, BlowChecks, Heat, EndPhase }

/// While it lives, `split` gives every purpose a stream of its own. Bots use it in their own simulated rounds, so that one
/// unit's roll does not depend on how many dice others threw.
pub struct Keyed(Option<Mode>);
impl Keyed {
    pub fn enter(mode: Option<Mode>) -> Self { Self(MODE.with(|k| k.replace(mode))) }
}
impl Drop for Keyed {
    fn drop(&mut self) { MODE.with(|k| k.set(self.0)); }
}
pub fn mode() -> Option<Mode> { MODE.with(|k| k.get()) }

/// While it lives, the sampled judge of the weighted vote (`position_eval::score_orders`) throws its dice by purpose.
pub struct Vote(Option<u64>);
impl Vote {
    pub fn enter(seed: Option<u64>) -> Self { Self(VOTE.with(|v| v.replace(seed))) }
}
impl Drop for Vote {
    fn drop(&mut self) { VOTE.with(|v| v.set(self.0)); }
}
/// The dice of the judge's repetition `rep`.
pub fn vote_rep(rep: usize) -> Option<Keyed> {
    VOTE.with(|v| v.get()).map(|seed| Keyed::enter(Some(Mode { key: mix(seed, rep as u64 + 1), ..Mode::default() })))
}

/// Another key from `key` for its `n`-th variation.
pub fn mix(key: u64, n: u64) -> u64 {
    let mut x = key ^ n.wrapping_mul(0xd6e8_feb8_6659_fd93);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[inline]
pub fn split(rng: &mut Rng, what: For, a: usize, b: usize) {
    if let Some(m) = mode() {
        let purpose = (what as u64 + 1) << 32 | (a as u64) << 16 | b as u64;
        *rng = Rng::new(m.key ^ purpose.wrapping_mul(0xd6e8_feb8_6659_fd93)).mirrored(m.mirror);
        if m.even > 0 { PURPOSE.with(|p| p.set((purpose, 0))); }
    }
}

/// What an even draw is for: 1 a hit location, 2 a to-hit or cluster roll.
pub const LOCATION: u8 = 1;
pub const TO_HIT: u8 = 2;
const BLOCK: usize = 8;
/// 2d6 for the present purpose, spread over the decision's rounds: of every 8 rounds one falls into each eighth of the
/// distribution, in an order of its own for every purpose. None: roll as usual.
#[inline]
pub fn even_2d6(kind: u8) -> Option<u8> {
    let m = mode().filter(|m| m.even >= kind)?;
    let (purpose, n) = PURPOSE.with(|p| { let (q, n) = p.get(); p.set((q, n + 1)); (q, n) });
    let place = mix(mix(m.base, purpose), n + 1);
    let (block, at) = (m.sample as usize / BLOCK, m.sample as usize % BLOCK);
    let mut order: [usize; BLOCK] = std::array::from_fn(|i| i);
    let mut r = Rng::new(mix(place, block as u64 + 1));
    for i in (1..BLOCK).rev() { order.swap(i, r.gen_range(i + 1)); }
    let within = f64::from(Rng::new(mix(place, u64::from(m.sample) + 0x1_0000)).next_f32());
    Some(two_dice(((order[at] as f64 + within) / BLOCK as f64 * 36.0) as u32, m.mirror))
}
/// The 36 results of two dice in rising order.
fn two_dice(mut n: u32, mirror: bool) -> u8 {
    let mut sum = 2u8;
    loop {
        let ways = 6 - u32::from(sum.abs_diff(7));
        if n < ways || sum == 12 { return if mirror { 14 - sum } else { sum }; }
        n -= ways;
        sum += 1;
    }
}

/// A hit that would kill `target` if it struck the head, one time in 36. True: the head must not be rolled.
#[inline]
pub fn fatal_head(target: usize) -> bool {
    fatal_head_chance(target, 1.0 / 36.0)
}

pub(crate) fn fatal_head_chance(target: usize, chance: f64) -> bool {
    if !mode().is_some_and(|m| m.heads) { return false; }
    HEADS.with(|h| {
        let mut h = h.borrow_mut();
        let k = h.iter().position(|x| x.0 == target).unwrap_or_else(|| { h.push((target, 1.0)); h.len() - 1 });
        h[k].1 *= 1.0 - chance;
    });
    true
}
/// The units that the last volley could have killed through the head, each with that chance.
pub fn take_fatal_heads() -> Vec<(usize, f64)> { HEADS.with(|h| h.take()).into_iter().map(|(i, lives)| (i, 1.0 - lives)).collect() }

pub fn begin_volley() {
    if let Some(m) = mode() {
        if m.expect { OWED.with(|o| o.borrow_mut().clear()); }
        // A discarded or aborted volley must not change the next sample.
        if m.heads { HEADS.with(|h| h.borrow_mut().clear()); }
    }
}
/// Of a unit's shots at one target as many hit as expected, give or take one, each with its own chance: a roll that hits or misses.
#[inline]
pub fn expected_hit(shooter: usize, target: usize, tn: i32) -> Option<i32> {
    let m = mode().filter(|m| m.expect)?;
    let p = crate::combat::prob_2d6(tn);
    OWED.with(|o| {
        let mut o = o.borrow_mut();
        let k = o.iter().position(|x| (x.0, x.1) == (shooter, target)).unwrap_or_else(|| {
            let u = Rng::new(mix(m.key, 0x7000 + (shooter * 256 + target) as u64)).next_f32();
            o.push((shooter, target, if m.mirror { 1.0 - u } else { u }));
            o.len() - 1
        });
        let was = o[k].2;
        o[k].2 += p;
        Some(if o[k].2.floor() > was.floor() || p >= 1.0 { 12.max(tn) } else { 0 })
    })
}
/// The expected cluster size, rounded up or down by chance. `lost`: a modified roll below 2 misses altogether.
#[inline]
pub fn expected_cluster(rack: u8, modifier: i32, lost: bool, rng: &mut Rng) -> Option<u8> {
    mode().filter(|m| m.expect)?;
    let mean = (2..=12).map(|r: i32| {
        let ways = (6 - (r - 7).abs()) as f32;
        if lost && r + modifier < 2 { 0.0 } else { ways * f32::from(crate::mech::cluster_hits(rack, r + modifier)) }
    }).sum::<f32>() / 36.0;
    Some((mean + rng.next_f32()).floor() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn keyed(key: u64) -> Mode { Mode { key, ..Mode::default() } }
    #[test]
    fn a_keyed_stream_ignores_earlier_dice() {
        let draw = |waste: usize, key: Option<u64>| {
            let _on = Keyed::enter(key.map(keyed));
            let mut r = Rng::new(7);
            for _ in 0..waste { r.d6(); }
            split(&mut r, For::HitRoll, 1, 2);
            r.next_u64()
        };
        assert_eq!(draw(0, Some(7)), draw(5, Some(7)));
        assert_ne!(draw(0, Some(7)), draw(0, Some(8)));
        assert_ne!(draw(0, None), draw(5, None));
        assert_eq!(draw(0, None), Rng::new(7).next_u64());
        assert_eq!((even_2d6(LOCATION), expected_hit(0, 1, 7), vote_rep(0).is_none()), (None, None, true));
    }
    #[test]
    fn mirrored_dice_are_opposite() {
        let roll = |mirror| {
            let _on = Keyed::enter(Some(Mode { mirror, ..keyed(3) }));
            let mut r = Rng::new(1);
            split(&mut r, For::Damage, 0, 0);
            (0..20).map(|_| r.roll_2d6()).collect::<Vec<_>>()
        };
        assert!(roll(false).iter().zip(roll(true)).all(|(a, b)| a + b == 14));
    }
    #[test]
    fn even_draws_follow_two_dice() {
        let mut seen = [0u32; 13];
        for base in 0..2000 {
            let mut low = 0;
            for sample in 0..8 {
                let _on = Keyed::enter(Some(Mode { even: 1, sample, base, ..keyed(u64::from(sample)) }));
                split(&mut Rng::new(1), For::Damage, 2, 3);
                let x = even_2d6(LOCATION).unwrap();
                seen[usize::from(x)] += 1;
                low += u32::from(x < 7);
            }
            assert!((3..=4).contains(&low), "15 of 36 are below 7: {low} of 8");
        }
        for (sum, n) in seen.iter().enumerate().skip(2) {
            let want = 16000.0 * (6.0 - (sum as f64 - 7.0).abs()) / 36.0;
            assert!((f64::from(*n) - want).abs() < 5.0 * want.sqrt(), "{sum}: {n} for {want}");
        }
    }
    #[test]
    fn discarded_luck_volleys_do_not_add_head_kills_to_the_next_ending() {
        let _on = Keyed::enter(Some(Mode { heads: true, ..keyed(5) }));
        for _ in 0..8 { begin_volley(); assert!(fatal_head(0)); }
        begin_volley();
        assert!(fatal_head(1));
        assert_eq!(take_fatal_heads(), vec![(1, 1.0 - 35.0 / 36.0)]);
    }
    #[test]
    fn expected_hits_keep_every_chance() {
        let mut hits = [0u32; 6];
        for key in 0..6000 {
            let _on = Keyed::enter(Some(Mode { expect: true, ..keyed(key) }));
            begin_volley();
            let n: u32 = (0..6).map(|w| { let h = u32::from(expected_hit(0, 1, 8).unwrap() >= 8); hits[w] += h; h }).sum();
            assert!((2..=3).contains(&n)); // 6 x 15/36 = 2.5
        }
        assert!(hits.iter().all(|&h| (2350..2650).contains(&h)), "{hits:?}");
        let _on = Keyed::enter(Some(Mode { expect: true, ..keyed(5) }));
        let mut r = Rng::new(9);
        let sum: u32 = (0..20000).map(|_| u32::from(expected_cluster(20, 0, false, &mut r).unwrap())).sum();
        assert!((f64::from(sum) / 20000.0 - f64::from(crate::mech::expected_cluster_hits(20, 0))).abs() < 0.02);
    }
}

// SplitMix64 derives common random streams per repetition and phase; the seed holds no actor, destination or turn.
pub fn evaluation_stream(seed: u64, rep: usize, phase: usize) -> Rng {
    // Preserve the existing streams for phases 0..15. Put extra blocks of 16 in the high
    // bits, leaving the repetition field independent of the approach unit (up to 48 Meks).
    let index = ((phase as u64 >> 4) << 60) | ((rep as u64) << 4) | (phase as u64 & 15);
    let mut x = seed.wrapping_add((index + 1).wrapping_mul(0x9e3779b97f4a7c15));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    Rng::new(x ^ (x >> 31))
}
