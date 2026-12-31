// A position score fitted to game results (arena/livebot/tools/position_score), in place of `wide_leaf`. Council's own since
// 0.1.3. BOT_POSITION_SCORE or `position_score::set`: 0 `wide_leaf` as in 0.1.2, 1 the fitted score, 2 `wide_leaf` on the scale of a win chance,
// 3 the mean of the two in log odds, 4 the fitted score's log odds, on a straight scale to +-6: the mean without the pull of the tails. Same answer whichever Mek asks, opposite for the other side.
use super::*;
use bot_sim::{los, mech::Mech};
use search_plan::Network;

include!("position_score_weights.rs");
include!("round_limit_weights.rs");
include!("bv5_adjust.rs");

/// The ordinary search has just simulated the current round. Longer horizons
/// take the original path exactly, including the selected score variant.
pub fn at_limit(s: &PublicState, team: u8, clock: round_limit::Clock) -> Option<f64> {
    let k = clock.after as usize;
    if k > LIMIT.len() { return None; }
    let bv = clock.tally(&s.mechs)?;
    let result = f64::from(bv.result());
    let v = if k == 0 || bv.left.contains(&0) {
        result
    } else {
        let features = terms(s).into_iter().chain([result, bv.gap()]);
        let z = features.zip(LIMIT[k-1]).map(|(x, w)| x*w).sum::<f64>();
        let z = if search_plan::plan().limit == 2 {
            let [scale, lead, gap, late_lead, late_gap] = BV5_ADJUST;
            z * (1.0 + scale) + result * (lead + late_lead / k as f64)
                + bv.gap() * (gap + late_gap / k as f64)
        } else { z };
        (0.5*z).tanh()
    };
    Some(if team == 0 { v } else { -v })
}
mod network {
    include!("position_network.rs");
}

thread_local! { static ON: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) }; }
/// `wide_leaf` fitted to results by one scale: a lead of 0.1 wins 68% of games, not 55%.
pub const LEAF_SCALE: f64 = 3.7;
pub fn set(v: u8) { ON.with(|x| x.set(Some(v))); }
/// Sets this thread's score and returns the setting it had.
pub fn swap(v: Option<u8>) -> Option<u8> { ON.with(|x| x.replace(v)) }
pub fn kind() -> u8 {
    static E: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    ON.with(|x| x.get()).unwrap_or_else(|| *E.get_or_init(|| env_u32("BOT_POSITION_SCORE", 1) as u8))
}

const RANGES: [i32; 10] = [1, 3, 5, 7, 9, 12, 15, 18, 21, 24];

/// Expected damage against a target at +3 (own walk, target +2), averaged over 1-5, 7-12 and 15-24 hexes: all working weapons,
/// then as many as the unit can cool.
fn guns(m: &Mech) -> [[f64; 3]; 2] {
    let mut out = [[0f64; 3]; 2];
    let n = m.num_weapons as usize;
    let mut row = [(0f32, 0f32); bot_sim::mech::MAX_WEAPONS];
    let ready: Vec<_> = (0..n).filter(|&w| m.weapon_ready(w)).map(|w| { let t = m.weapons[w].wtype; (t, t.spec()) }).collect();
    let cooling = (f32::from(m.base_cooling()) - f32::from(m.engine_heat())).max(0.0);
    for (k, &d) in RANGES.iter().enumerate() {
        let (band, share) = match k { 0..=2 => (0, 3.0), 3..=5 => (1, 3.0), _ => (2, 4.0) };
        let mut c = 0;
        for (t, spec) in &ready {
            let Some(r) = t.range_modifier(d) else { continue };
            let hit = p2d6(i32::from(m.gunnery) + 3 + r + i32::from(spec.to_hit_mod)
                - i32::from(m.has_targeting_computer && t.uses_targeting_computer()));
            row[c] = (hit * t.expected_damage_on_hit_with_mod(d, spec.cluster_mod.into()), f32::from(spec.heat) * f32::from(spec.max_shots.max(1)));
            c += 1;
        }
        let list = &mut row[..c];
        out[0][band] += f64::from(list.iter().map(|g| g.0).sum::<f32>()) / share;
        list.sort_by(|a, b| (b.0 / b.1.max(0.1)).total_cmp(&(a.0 / a.1.max(0.1))));
        let mut cool = cooling;
        for &(damage, heat) in list.iter() {
            let part = if heat > 0.0 { (cool / heat).min(1.0) } else { 1.0 };
            out[1][band] += f64::from(damage * part) / share;
            cool -= heat * part;
        }
    }
    out
}

/// The terms of terms.py for both sides: sums (compared as the logarithm of their ratio), then averages weighted by value.
fn sides(s: &PublicState, mut observe: impl FnMut(usize, usize, (f32, f32, f32))) -> ([[f64; LOGS]; 2], [[f64; MEANS]; 2]) {
    let (mut logs, mut means, mut worth) = ([[0f64; LOGS]; 2], [[0f64; MEANS]; 2], [0f64; 2]);
    let n = s.mechs.len();
    let alive = |i: usize| s.mechs[i].alive;
    let mut shot = vec![0f32; n * n];
    let mut hits = vec![false; n * n];
    for i in 0..n { for j in 0..n {
        if alive(i) && alive(j) && s.mechs[i].team != s.mechs[j].team {
            let v = volley(&s.board, &s.mechs, i, j);
            observe(i, j, v);
            (shot[i * n + j], hits[i * n + j]) = (v.0, v.1 > 0.02);
        }
    } }
    let mut worst = [0usize; 2];
    for (i, m) in s.mechs.iter().enumerate().filter(|(_, m)| m.alive) {
        let t = m.team as usize;
        let sum = |a: &[u8]| f64::from(a.iter().map(|&x| u32::from(x)).sum::<u32>());
        let f = |x: bool| f64::from(u8::from(x));
        let cl=m.x6().center_leg;
        let (armor, structure) = (sum(&m.armor)+f64::from(cl[0]), sum(&m.internal)+f64::from(cl[1]));
        let w = f64::from(m.bv) * (0.4 * armor / (sum(&m.max_armor)+f64::from(cl[2])).max(1.0) + 0.6 * structure / (sum(&m.max_internal)+f(m.is_tripod())*f64::from(m.max_internal[6])).max(1.0));
        let left = |l: usize| f64::from(m.armor[l]) + f64::from(m.internal[l]);
        let top = |l: usize| (f64::from(m.max_armor[l]) + f64::from(m.max_internal[l])).max(1.0);
        let act = !m.shutdown && !m.pilot_unconscious;
        let g = if act { guns(m) } else { [[0.0; 3]; 2] };
        let row = |j: usize| i * n + j;
        let best = (0..n).map(|j| shot[row(j)]).fold(0.0, f32::max);
        let speed = if act { f64::from(m.effective_run_mp().max(m.active_jump_jets)) } else { 0.0 };
        worth[t] += w;
        let add = [w, armor + structure, structure, 1.0, left(1), left(2) + left(3), left(2).min(left(3)), left(6).min(left(7)).min(if m.is_tripod() {f64::from(cl[0])+f64::from(cl[1])} else {f64::INFINITY}),
            sum(&m.armor[8..11]), left(0), g[0][0], g[1][0], g[0][1], g[1][1], g[0][2], g[1][2], f64::from(best), speed * w];
        for (x, y) in logs[t].iter_mut().zip(add) { *x += y; }
        let (mut risk, mut bare) = (0f64, false);
        let mut boom = [0f64; 8];
        for a in &m.ammo[..m.num_ammo as usize] {
            let l = a.loc as usize;
            if !a.destroyed && !m.has_case[l] && !m.has_case_ii[l] { boom[l] += f64::from(a.shots) * f64::from(a.wtype.ammo_explosion_dmg_per_shot()); }
        }
        for l in 0..8 {
            risk = risk.max(boom[l].min(60.0) / 60.0 * (1.0 - f64::from(m.armor[l]) / 12.0).clamp(0.0, 1.0));
            bare |= boom[l] > 0.0;
        }
        let (mut all, mut dry) = (0f32, 0f32);
        for k in (0..m.num_weapons as usize).filter(|&k| m.weapon_ready(k)) {
            let gun = m.weapons[k].wtype;
            if gun.range_modifier(7).is_none() { continue; }
            let e = gun.expected_damage_on_hit();
            all += e;
            if gun.spec().uses_ammo && m.ammo_for(gun) <= 3 * u16::from(gun.spec().max_shots.max(1)) { dry += e; }
        }
        let (mut rear, mut flank, mut on_me, mut near) = (false, false, 0, 99);
        for (j, e) in s.mechs.iter().enumerate().filter(|(_, e)| e.alive && e.team != m.team) {
            near = near.min(m.pos.distance(e.pos));
            if hits[j * n + i] {
                on_me += 1;
                match los::hit_arc(m.pos, m.facing, e.pos) { los::Arc::Rear => rear = true, los::Arc::Front => {} _ => flank = true }
            }
        }
        worst[t] = worst[t].max(on_me);
        let hex = s.board.get(m.pos);
        let open = |a: std::ops::Range<usize>| f64::from(a.filter(|&l| m.armor[l] == 0).count() as u32);
        let avg = [f(m.prone), f(!act), f(m.is_immobile()), (f64::from(m.heat) - 4.0).clamp(0.0, 10.0) / 10.0, (f64::from(m.heat) - 13.0).clamp(0.0, 16.0) / 10.0,
            f64::from(m.pilot_hits), f64::from(m.gunnery), f64::from(m.piloting), f64::from(m.engine_hits), f64::from(m.gyro_hits.min(2)),
            f64::from(m.sensor_hits.min(2)), f64::from(m.psr_damage_mod()), f(m.internal[6].min(m.internal[7]) == 0 || m.is_tripod() && cl[1]==0),
            f64::from((2..4).filter(|&l| m.internal[l] == 0).count() as u32), open(1..2), open(2..4), open(6..8)+f(m.is_tripod() && cl[0]==0), open(0..1), left(1) / top(1),
            f64::from(m.internal[1]) / f64::from(m.max_internal[1].max(1)), (1..4).map(|l| left(l) / top(l)).fold(f64::MAX, f64::min),
            risk, f(bare), f64::from(dry / all.max(0.1)), f(hex.woods > 0), f(hex.water > 0), f64::from(hex.elevation),
            f((0..n).any(|j| hits[row(j)])), f(rear), f(flank), 0.0, f64::from(near.clamp(0, 20)) / 10.0];
        for (x, y) in means[t].iter_mut().zip(avg) { *x += y * w; }
    }
    for t in 0..2 {
        logs[t][LOGS - 1] /= worth[t].max(1.0);
        for x in &mut means[t] { *x /= worth[t].max(1.0); }
        means[t][WORST] = -(worst[t] as f64) / 4.0;
    }
    (logs, means)
}

/// Log odds that side 0 wins.
pub fn log_odds(s: &PublicState) -> f64 {
    let (logs, means) = sides(s, |_, _, _| {});
    fitted(&terms_from(&logs, &means))
}

pub(super) fn with_volleys(s: &PublicState, shots: &mut [(f32, f32, f32)]) -> f64 {
    let (logs, means) = sides(s, |i, j, v| shots[i * s.mechs.len() + j] = v);
    fitted(&terms_from(&logs, &means))
}

fn fitted(x: &[f64; LOGS + MEANS]) -> f64 {
    (0..LOGS).map(|k| LOG_WEIGHTS[k].0 * x[k]).sum::<f64>()
        + (0..MEANS).map(|k| MEAN_WEIGHTS[k] * x[k + LOGS]).sum::<f64>()
}

/// What the weights multiply, for side 0: the logarithms of the ratios, then the differences of the averages. `log_odds` is their sum
/// by `LOG_WEIGHTS` and `MEAN_WEIGHTS`.
pub fn terms(s: &PublicState) -> [f64; LOGS + MEANS] {
    let (logs, means) = sides(s, |_, _, _| {});
    terms_from(&logs, &means)
}

fn terms_from(logs: &[[f64; LOGS]; 2], means: &[[f64; MEANS]; 2]) -> [f64; LOGS + MEANS] {
    std::array::from_fn(|k| if k < LOGS { ((logs[0][k] + LOG_WEIGHTS[k].1) / (logs[1][k] + LOG_WEIGHTS[k].1)).ln() } else { means[0][k - LOGS] - means[1][k - LOGS] })
}
pub fn weights() -> [f64; LOGS + MEANS] { std::array::from_fn(|k| if k < LOGS { LOG_WEIGHTS[k].0 } else { MEAN_WEIGHTS[k - LOGS] }) }

thread_local! { static KEPT: std::cell::RefCell<Option<(u32, [f64; LOGS + MEANS])>> = const { std::cell::RefCell::new(None) }; }
/// From now on this thread adds up the terms of every position it scores, as the scoring side sees them: for the audit, which fits
/// other weights to them. Nothing is kept unless this was called.
pub fn keep_terms() { KEPT.with(|k| *k.borrow_mut() = Some((0, [0.0; LOGS + MEANS]))); }
/// Positions scored since `keep_terms` and the sums of their terms; keeping ends.
pub fn kept_terms() -> (u32, [f64; LOGS + MEANS]) { KEPT.with(|k| k.borrow_mut().take()).unwrap_or((0, [0.0; LOGS + MEANS])) }

/// Chance of winning minus chance of losing for `team`, on the scale of a finished playout (1 and -1).
pub fn score(s: &PublicState, team: u8) -> f64 {
    score_with(s, team, search_plan::network())
}

pub(super) fn score_with(s: &PublicState, team: u8, mode: Network) -> f64 {
    let x = terms(s);
    KEPT.with(|k| if let Some((n, sum)) = &mut *k.borrow_mut() {
        let sign = if team == 0 { 1.0 } else { -1.0 };
        *n += 1;
        for (total, term) in sum.iter_mut().zip(x) { *total += sign * term; }
    });
    let v = score_terms(&x, mode);
    if team == 0 { v } else { -v }
}

fn score_terms(x: &[f64; LOGS + MEANS], mode: Network) -> f64 {
    match mode {
        Network::Off => (fitted(x) * 0.5).tanh(),
        Network::Alone => (network::log_odds(x) * 0.5).tanh(),
        Network::MeanOdds => ((fitted(x) + network::log_odds(x)) * 0.25).tanh(),
        Network::MeanChance => ((fitted(x) * 0.5).tanh() + (network::log_odds(x) * 0.5).tanh()) * 0.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, hint::black_box, io::{BufWriter, Write}, time::Instant};
    #[test]
    fn clock_uses_starting_bv_and_only_the_remaining_rounds() {
        let mut a = Mech::from_template(1, 0, 0);
        let mut b = Mech::from_template(2, 1, 0);
        let mut gone = Mech::from_template(3, 1, 0);
        a.pos = Coord::new(3, 3);
        b.pos = Coord::new(3, 8);
        a.bv = 1;
        b.bv = 5000;
        gone.alive = false;
        let s = PublicState { board: Board::new_flat(16, 17), mechs: vec![a,b,gone], order: vec![], focus: [None; 2] };
        let clock = |k| round_limit::Clock::new(k, [1000, 950, 50].into_iter(), 3).unwrap();
        assert_eq!(at_limit(&s, 0, clock(0)), Some(1.0));
        assert_eq!(at_limit(&s, 1, clock(0)), Some(-1.0));
        let draw = round_limit::Clock::new(0, [1000, 951, 49].into_iter(), 3).unwrap();
        assert_eq!(at_limit(&s, 1, draw), Some(0.0));
        for k in 1..=15 {
            let v = at_limit(&s, 0, clock(k)).unwrap();
            assert!(v.abs() < 1.0);
            assert_eq!(at_limit(&s, 1, clock(k)), Some(-v));
        }
        assert_eq!(at_limit(&s, 0, clock(16)), None);
        assert_eq!(at_limit(&s, 0, clock(u32::MAX)), None);

        // The league control uses the release plan in the very same game.
        // The reader and all its parallel continuations get the same clock.
        let normal = wide_leaf(&s, 0, wide_cfg());
        round_limit::set(Some(clock(0)));
        let before = search_plan::swap(Some(search_plan::parse(search_plan::OWN)));
        assert_eq!(wide_leaf(&s, 0, wide_cfg()), normal);
        round_limit::set(Some(clock(1)));
        let original = at_limit(&s, 0, clock(1)).unwrap();
        search_plan::set(search_plan::parse("limit=2"));
        let adjusted = wide_leaf(&s, 0, wide_cfg());
        assert_ne!(original, adjusted);
        assert_eq!(adjusted, -wide_leaf(&s, 1, wide_cfg()));
        for q in [false, true] {
            let plan = if q {
                queen_plan::parse(&format!("{};limit=1", queen_plan::BUNDLE)).search
            } else {
                search_plan::parse(&format!("{};limit=1", search_plan::OWN))
            };
            search_plan::set(plan);
            round_limit::set(None);
            assert_eq!(wide_leaf(&s, 0, wide_cfg()), normal);
            round_limit::set(Some(clock(10_000)));
            assert_eq!(wide_leaf(&s, 0, wide_cfg()), normal);
            round_limit::set(Some(clock(0)));
            assert_eq!(parallel_map(3, &s.board, |_| wide_leaf(&s, 0, wide_cfg())), [1.0; 3]);
            round_limit::set(Some(clock(1)));
            assert_eq!(wide_leaf(&s, 0, wide_cfg()), at_limit(&s, 0, clock(1)).unwrap());
        }
        round_limit::set(None);
        search_plan::swap(before);
    }
    #[test]
    fn the_terms_by_their_weights_are_the_log_odds() {
        let (mut a, mut b) = (Mech::from_template(1, 0, 0), Mech::from_template(2, 1, 0));
        (a.pos, b.pos, a.heat) = (Coord::new(3, 3), Coord::new(3, 8), 9);
        b.armor[1] /= 2;
        let s = PublicState { board: Board::new_flat(16, 17), mechs: vec![a, b], order: vec![], focus: [None; 2] };
        let by = |x: [f64; LOGS + MEANS]| x.iter().zip(weights()).map(|(x, w)| x * w).sum::<f64>();
        let sum = by(terms(&s));
        assert!((sum - log_odds(&s)).abs() < 1e-9 && sum != 0.0, "{sum} {}", log_odds(&s));
        // Kept terms are those of the scoring side: side 1 sees the opposite of side 0.
        keep_terms();
        let v = score(&s, 1);
        let (n, kept) = kept_terms();
        assert_eq!(n, 1);
        assert!((by(kept) + sum).abs() < 1e-9 && (v + (0.5 * sum).tanh()).abs() < 1e-12);
        score(&s, 0);
        assert_eq!(kept_terms().0, 0);
    }

    #[test]
    fn both_seats_and_all_three_network_scores() {
        let before = search_plan::swap(Some(search_plan::parse("net=3")));
        let mut units = fixture(4);
        units.mechs[0].gyro_hits = 1;
        let x = terms(&units);
        let a = fitted(&x) * 0.5;
        let b = network::log_odds(&x) * 0.5;
        assert!(b.abs() > 0.01 && (a - b).abs() > 0.0001);
        assert_eq!(network::log_odds(&x.map(|v| -v)), -2.0 * b);
        for (key, expected) in [("net=1", b.tanh()), ("net=2", ((a + b) * 0.5).tanh()),
                                ("net=3", (a.tanh() + b.tanh()) * 0.5)] {
            let q = crate::queen_plan::parse(&format!("{};{key}", crate::queen_plan::BUNDLE));
            let _seat = q.enter();
            assert_eq!(wide_leaf(&units, 0, wide_cfg()), expected);
            assert_eq!(wide_leaf(&units, 1, wide_cfg()), -expected);
        }
        assert_eq!(search_plan::network(), Network::MeanChance);
        assert_eq!(search_plan::parse("net=0"), search_plan::SHIPPED);
        assert!(std::panic::catch_unwind(|| search_plan::parse("net=4")).is_err());
        search_plan::swap(before);
    }

    #[test]
    #[ignore = "reads held terms and writes Rust logits for the offline Python comparison"]
    fn network_held_logits() {
        const WIDTH: usize = (LOGS + MEANS) * 8;
        let bytes = fs::read(std::env::var_os("NET_HELD_TERMS").unwrap()).unwrap();
        let mut out = BufWriter::new(fs::File::create(std::env::var_os("NET_HELD_LOGITS").unwrap()).unwrap());
        let rows = bytes.chunks_exact(WIDTH);
        assert!(rows.remainder().is_empty() && rows.len() > 0);
        for row in rows {
            let x = std::array::from_fn(|i| f64::from_le_bytes(row[8 * i..8 * (i + 1)].try_into().unwrap()));
            for value in [fitted(&x), network::log_odds(&x)] {
                out.write_all(&value.to_le_bytes()).unwrap();
            }
        }
        out.flush().unwrap();
    }

    fn fixture(size: usize) -> PublicState {
        let mechs = (0..2).flat_map(|team| (0..size).map(move |i| {
            let mut m = Mech::from_template((team * size + i + 1) as u8, team as u8, 0);
            m.pos = Coord::new(1 + i as i16 * 2, 3 + team as i16 * 5);
            m
        })).collect();
        PublicState { board: Board::new_flat(16, 17), mechs, order: vec![], focus: [None; 2] }
    }

    #[test]
    #[ignore = "run in the isolated timing slot"]
    fn network_call_time() {
        for size in [1, 2, 4, 8] {
            let mut state = fixture(size);
            state.mechs[0].heat = 9;
            let x = terms(&state);
            for repeat in 0..6 {
                let mut modes = [Network::Off, Network::Alone, Network::MeanOdds, Network::MeanChance];
                modes.rotate_left(repeat % 4);
                for mode in modes {
                    let start = Instant::now();
                    for _ in 0..2048 {
                        black_box(score_with(black_box(&state), 0, mode));
                    }
                    println!("{size}v{size} {repeat} {mode:?} {:.3} us", start.elapsed().as_secs_f64() * 1e6 / 2048.0);
                }
                let start = Instant::now();
                for _ in 0..32768 {
                    black_box(network::log_odds(black_box(&x)));
                }
                println!("{size}v{size} {repeat} inference {:.3} us", start.elapsed().as_secs_f64() * 1e6 / 32768.0);
            }
        }
    }
}
