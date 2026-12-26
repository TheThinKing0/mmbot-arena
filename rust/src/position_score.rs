// A position score fitted to game results (arena/livebot/tools/position_score), in place of `wide_leaf`. Council's own since
// 0.1.3. BOT_POSITION_SCORE or `position_score::set`: 0 `wide_leaf` as in 0.1.2, 1 the fitted score, 2 `wide_leaf` on the scale of a win chance,
// 3 the mean of the two in log odds, 4 the fitted score's log odds, on a straight scale to +-6: the mean without the pull of the tails. Same answer whichever Mek asks, opposite for the other side.
use super::*;
use bot_sim::{los, mech::Mech};

include!("position_score_weights.rs");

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
    let cooling = (f32::from(m.base_cooling()) - 5.0 * f32::from(m.engine_hits)).max(0.0);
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
fn sides(s: &PublicState) -> ([[f64; LOGS]; 2], [[f64; MEANS]; 2]) {
    let (mut logs, mut means, mut worth) = ([[0f64; LOGS]; 2], [[0f64; MEANS]; 2], [0f64; 2]);
    let n = s.mechs.len();
    let alive = |i: usize| s.mechs[i].alive;
    let mut shot = vec![0f32; n * n];
    let mut hits = vec![false; n * n];
    for i in 0..n { for j in 0..n {
        if alive(i) && alive(j) && s.mechs[i].team != s.mechs[j].team {
            let v = volley(&s.board, &s.mechs, i, j);
            (shot[i * n + j], hits[i * n + j]) = (v.0, v.1 > 0.02);
        }
    } }
    let mut worst = [0usize; 2];
    for (i, m) in s.mechs.iter().enumerate().filter(|(_, m)| m.alive) {
        let t = m.team as usize;
        let sum = |a: &[u8]| f64::from(a.iter().map(|&x| u32::from(x)).sum::<u32>());
        let f = |x: bool| f64::from(u8::from(x));
        let (armor, structure) = (sum(&m.armor), sum(&m.internal));
        let w = f64::from(m.bv) * (0.4 * armor / sum(&m.max_armor).max(1.0) + 0.6 * structure / sum(&m.max_internal).max(1.0));
        let left = |l: usize| f64::from(m.armor[l]) + f64::from(m.internal[l]);
        let top = |l: usize| (f64::from(m.max_armor[l]) + f64::from(m.max_internal[l])).max(1.0);
        let act = !m.shutdown && !m.pilot_unconscious;
        let g = if act { guns(m) } else { [[0.0; 3]; 2] };
        let row = |j: usize| i * n + j;
        let best = (0..n).map(|j| shot[row(j)]).fold(0.0, f32::max);
        let speed = if act { f64::from(m.effective_run_mp().max(m.active_jump_jets)) } else { 0.0 };
        worth[t] += w;
        let add = [w, armor + structure, structure, 1.0, left(1), left(2) + left(3), left(2).min(left(3)), left(6).min(left(7)),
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
            f64::from(m.sensor_hits.min(2)), f64::from(m.psr_damage_mod()), f(m.internal[6].min(m.internal[7]) == 0),
            f64::from((2..4).filter(|&l| m.internal[l] == 0).count() as u32), open(1..2), open(2..4), open(6..8), open(0..1), left(1) / top(1),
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
    let (logs, means) = sides(s);
    (0..LOGS).map(|k| LOG_WEIGHTS[k].0 * ((logs[0][k] + LOG_WEIGHTS[k].1) / (logs[1][k] + LOG_WEIGHTS[k].1)).ln()).sum::<f64>()
        + (0..MEANS).map(|k| MEAN_WEIGHTS[k] * (means[0][k] - means[1][k])).sum::<f64>()
}

/// Chance of winning minus chance of losing for `team`, on the scale of a finished playout (1 and -1).
pub fn score(s: &PublicState, team: u8) -> f64 {
    let z = log_odds(s);
    let v = (0.5 * z).tanh();
    if team == 0 { v } else { -v }
}
