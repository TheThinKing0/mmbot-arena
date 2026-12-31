// Only completed rounds can replace a checked reply. Each candidate accumulates
// a prefix of the same stream. A wider menu has to catch up before it can win.
use super::{council_fire::Decision, council_move::Choice, queen_plan, search_plan, MoveCandidate};
use bot_sim::combat::WeaponDeclaration as Shot;
use std::{cell::Cell, time::{Duration, Instant}};

thread_local! {
    pub static START: Cell<Option<Instant>> = const { Cell::new(None) };
    static END: Cell<Option<Instant>> = const { Cell::new(None) };
}
// Asked for every candidate: see thread_number.rs.
bot_sim::thread_number! {
    /// `END` holds a time.
    static TIMED: bool = false;
}
fn set_end(until: Option<Instant>) -> Option<Instant> {
    TIMED.set(until.is_some());
    END.with(|x| x.replace(until))
}

pub struct Deadline(Option<Instant>);
impl Deadline {
    pub fn set(until: Option<Instant>) -> Self { Self(set_end(until)) }
}
impl Drop for Deadline {
    fn drop(&mut self) { set_end(self.0); }
}
/// All survivors have met the same dice at the end of this rung.
pub fn leader(alive: &[usize], scores: &[f64]) -> usize {
    alive.iter().copied().reduce(|a, b| if scores[b] > scores[a] { b } else { a }).unwrap()
}

pub fn stopped(kept: &str) {
    eprintln!("TURN-CLOCK {kept}");
}

pub fn deadline() -> Option<Instant> { END.with(Cell::get) }

/// The safety clock bounds even a fixed search. Preserve a caller's shorter
/// deadline and the normal plan, including its exact sample counts.
pub fn safety_deadline() -> Option<Instant> {
    deadline().or_else(|| bot_sim::stability().then(|| {
        START.with(Cell::get).unwrap_or_else(Instant::now) + Duration::from_secs(40)
    }))
}

pub fn expired(until: Option<Instant>) -> bool {
    until.is_some_and(|t| Instant::now() >= t)
}
pub fn cancelled() -> bool { TIMED.get() && END.with(|x| expired(x.get())) }
pub fn check() -> Result<(), &'static str> {
    if cancelled() { Err("out of time") } else { Ok(()) }
}
pub fn reserve(d: Duration) -> Duration {
    (d / 5).min(Duration::from_millis(200))
}

#[derive(Default)]
pub struct Evidence {
    moves: Vec<(usize, MoveCandidate, Option<u8>)>,
    shots: Vec<Vec<Shot>>,
    rows: Vec<Vec<f64>>,
    pub menus: std::sync::Mutex<super::council_move::Menus>,
    pub stop: bool,
    pub clear: bool,
    pub variety_from: Option<usize>,
}

impl Evidence {
    pub fn move_id(&mut self, c: (usize, MoveCandidate), failed: Option<u8>) -> usize {
        let key = (c.0, c.1, failed);
        // A failed booster leaves the same position for any path taken with
        // those devices, even when a different path represents it in this pass.
        self.moves.iter().position(|k| *k == key || (failed.is_some_and(|f| f != 0)
            && k.0 == c.0 && k.1.boost == c.1.boost && k.2 == failed)).unwrap_or_else(|| {
            self.moves.push(key);
            self.rows.push(Vec::new());
            self.moves.len() - 1
        })
    }
    pub fn shot_id(&mut self, pending: &[Shot]) -> usize {
        self.shots.iter().position(|k| k == pending).unwrap_or_else(|| {
            self.shots.push(pending.to_vec());
            self.rows.push(Vec::new());
            self.shots.len() - 1
        })
    }
    pub fn clear_fire(&mut self, pending: &[Vec<Shot>], alive: &[usize], pick: usize, n: usize) {
        if !self.stop || n < 16 { return; }
        let best = self.shot_id(&pending[pick]);
        self.clear = alive.iter().filter(|&&i| i != pick).all(|&i| {
            let alt = self.shot_id(&pending[i]);
            ahead(&self.rows[best][..n], &self.rows[alt][..n])
        });
    }

    // Only real observations enter the cache. A failed simulation aborts this
    // comparison instead of filling in an unmatched mean. Work is bounded even
    // when several thousand more samples were requested.
    pub fn batch(&mut self, ids: &[usize], from: usize, n: usize, board: &bot_sim::hex::Board,
                 f: impl Fn(usize, usize, &std::sync::Mutex<super::council_move::Menus>) -> Result<f64, &'static str> + Sync)
                 -> Result<Vec<f64>, &'static str> {
        let mut todo = Vec::new();
        let end = from + n;
        for (i, &id) in ids.iter().enumerate() {
            check()?;
            let mut j = self.rows[id].len();
            if j < from { return Err("missing matched prefix"); }
            while j < end {
                todo.push((i, j));
                j += 1;
                if todo.len() == 128 || j == end && i + 1 == ids.len() {
                    self.fill(&todo, ids, board, &f)?;
                    todo.clear();
                }
            }
        }
        if !todo.is_empty() { self.fill(&todo, ids, board, &f)?; }
        let mut out = Vec::with_capacity(ids.len() * n);
        for &id in ids {
            check()?;
            out.extend_from_slice(&self.rows[id][from..end]);
        }
        Ok(out)
    }
    fn fill(&mut self, todo: &[(usize, usize)], ids: &[usize], board: &bot_sim::hex::Board,
            f: impl Fn(usize, usize, &std::sync::Mutex<super::council_move::Menus>) -> Result<f64, &'static str> + Sync)
            -> Result<(), &'static str> {
        check()?;
        let until = END.with(Cell::get);
        let values = super::parallel_until(todo.len(), board, until, |k| f(todo[k].0, todo[k].1, &self.menus));
        check()?;
        for (&(i, j), v) in todo.iter().zip(values) {
            let row = &mut self.rows[ids[i]];
            let v = v?;
            if !v.is_finite() { return Err("nonfinite forecast"); }
            if row.len() == j { row.push(v); }
        }
        Ok(())
    }
}

// A spending heuristic, not a confidence interval after repeated selection.
// Require a quarter point of fitted chance beyond 2.5 paired standard errors.
fn ahead(best: &[f64], other: &[f64]) -> bool {
    if best.len() < 6 || best.len() != other.len() { return false; }
    let n = best.len() as f64;
    let diffs = || best.iter().zip(other).map(|(a, b)| a - b);
    let mean = diffs().sum::<f64>() / n;
    let se = (diffs().map(|x| (x - mean).powi(2)).sum::<f64>() / (n * (n - 1.))).sqrt();
    mean > 0.005 + 2.5 * se
}

pub fn clear_move(trace: &[(usize, u64, u64)], alive: &[usize], pick: usize) -> bool {
    let scores = |i| trace.iter().filter(|t| t.0 == i).map(|t| f64::from_bits(t.2)).collect::<Vec<_>>();
    let best = scores(pick);
    alive.iter().filter(|&&i| i != pick).all(|&i| ahead(&best, &scores(i)))
}

#[derive(Default)]
pub struct Pass<'a> {
    pub until: Option<Instant>,
    pub moves: Option<[(usize, MoveCandidate); 2]>,
    pub shots: Option<[usize; 2]>,
    pub evidence: Option<&'a mut Evidence>,
    pub floor: usize,
    pub fallback: bool,
}

impl Pass<'_> {
    fn next(&mut self) -> Pass<'_> {
        Pass { evidence: self.evidence.as_deref_mut(), ..*self }
    }
    pub fn size(&self, planned: usize, from: usize, last: bool) -> usize {
        if last { planned.max(self.floor.saturating_sub(from)) } else { planned }
    }
}

impl Pass<'_> {
    pub fn retain(alive: &mut Vec<usize>, sum: &[f64], keep: usize, pins: Option<[usize; 2]>) {
        search_plan::drop_worst(alive, sum, keep);
        if let Some(pins) = pins {
            for i in pins {
                if !alive.contains(&i) {
                    alive.push(i);
                }
            }
        }
    }
}

fn wider(mut q: queen_plan::QueenPlan, round: u32) -> queen_plan::QueenPlan {
    let p = &mut q.search;
    let m = p.moves.as_mut().unwrap();
    let f = p.shots.as_mut().unwrap();
    // Grow the matched prefix, then alternate widening the menu and adding forecasts.
    if round == 1 {
        m.budget = 32;
    } else if round % 2 == 0 {
        p.quick = (p.quick + 12).min(96);
        m.last = (m.last + 2).min(12);
        m.budget = (m.budget + 16).min(1 << 19);
    } else {
        m.first = (m.first * 2).min(1024);
        m.budget = (m.budget * 2).min(1 << 19);
    }
    f.last = (f.last + 3).min(24);
    f.budget = (f.budget * 2).min(1 << 19);
    f.first = f.budget / 2;
    q
}

pub trait Answer {
    fn count(&self) -> usize;
    fn publish(&self);
    fn support(&self) -> usize;
    fn pin(&self, first: &Self, pass: &mut Pass);
    fn log(&self, first: &Self, round: u32, elapsed: Duration);
}

impl Answer for Choice {
    fn count(&self) -> usize { self.candidates.len() }
    fn publish(&self) { super::bridge::offer_move(self.actor, self.movement); }
    fn support(&self) -> usize { self.trace.iter().filter(|t| t.0 == self.pick).count() }
    fn pin(&self, first: &Self, pass: &mut Pass) {
        pass.moves = Some([(first.actor, first.movement), (self.actor, self.movement)]);
    }
    fn log(&self, first: &Self, round: u32, elapsed: Duration) {
        let old = self.candidates.iter().position(|c| c == &(first.actor, first.movement)).unwrap();
        let scores = |i| self.trace.iter().filter(move |t| t.0 == i).map(|t| (t.1, f64::from_bits(t.2)));
        let (mut n, mut delta) = (0, 0.);
        for ((a, x), (b, y)) in scores(self.pick).zip(scores(old)) {
            debug_assert_eq!(a, b);
            n += 1;
            delta += x - y;
        }
        eprintln!("THINK\tMOVE\t{round}\t{}\t{}:{}\t{}\t{n}\t{}", elapsed.as_micros(),
                  self.actor, format!("{},{}", self.movement.key(), u8::from(self.movement.entered_water)), delta / f64::from(n.max(1)), self.count());
    }
}

impl Answer for Decision {
    fn publish(&self) { super::bridge::offer_fire(&self.plan, self.proposal); }
    fn support(&self) -> usize { self.scores.as_ref().unwrap().seeds.len() }
    fn count(&self) -> usize { self.scores.as_ref().unwrap().candidates.len() }
    fn pin(&self, first: &Self, pass: &mut Pass) {
        // The firing menu is fixed for the whole decision.
        pass.shots = Some([first.scores.as_ref().unwrap().pick, self.scores.as_ref().unwrap().pick]);
    }
    fn log(&self, first: &Self, round: u32, elapsed: Duration) {
        let s = self.scores.as_ref().unwrap();
        let old = first.scores.as_ref().unwrap().pick;
        let delta = if old == s.pick { 0. } else { s.means[s.pick] - s.means[old] };
        eprintln!("THINK\tFIRE\t{round}\t{}\t{:?}\t{delta}\t{}\t{}\t{}", elapsed.as_micros(),
                  self.proposal, s.seeds.len(), self.count(), s.pick);
    }
}

pub fn run<T: Answer>(budget: Option<Duration>, mut decide: impl FnMut(Pass) -> Result<T, &'static str>) -> Result<T, &'static str> {
    let Some(budget) = budget else {
        if !bot_sim::stability() { return decide(Pass::default()); }
        let answer = {
            let _clock = Deadline::set(safety_deadline());
            decide(Pass::default())
        };
        // Only a clock cancellation can use the checked one-ply answer.
        // A refusal or malformed position must still reach the caller.
        return match answer {
            Err("out of time") => {
                stopped("one ply");
                decide(Pass { fallback: true, ..Pass::default() })
            }
            other => other,
        };
    };
    let start = START.with(|v| v.get()).unwrap_or_else(Instant::now);
    let until = Some(start + budget - reserve(budget));
    let logging = std::env::var("BOT_MOVE_LOG").is_ok_and(|v| v == "1");
    let fallback = decide(Pass { fallback: true, ..Pass::default() })?;
    fallback.publish();
    if logging { fallback.log(&fallback, u32::MAX, start.elapsed()); }
    let _clock = Deadline::set(until);
    let mut evidence = Evidence { stop: std::env::var("BOT_THINK_STOP").as_deref() == Ok("1"), ..Default::default() };
    let mut pass = Pass { until, evidence: Some(&mut evidence), ..Pass::default() };
    if cancelled() { return Ok(fallback); }
    let Ok(first) = decide(pass.next()) else { return Ok(fallback) };
    if cancelled() { return Ok(fallback); }
    first.publish();
    if logging { first.log(&first, 0, start.elapsed()); }
    if std::env::var("BOT_THINK_VARIETY").as_deref() == Ok("1") {
        pass.evidence.as_deref_mut().unwrap().variety_from = Some(first.support());
    }
    let mut best = None;
    let mut q = queen_plan::plan();
    let mut round = 0;
    while first.count() > 1 && !cancelled() {
        if pass.evidence.as_ref().unwrap().clear {
            if logging { eprintln!("THINK-STOP"); }
            break;
        }
        round += 1;
        let next = wider(q, round);
        if next == q { break; }
        q = next;
        let incumbent = best.as_ref().unwrap_or(&first);
        incumbent.pin(&first, &mut pass);
        pass.floor = incumbent.support() + 1;
        let _guard = q.enter();
        let Ok(answer) = decide(pass.next()) else { break };
        if cancelled() || answer.support() < pass.floor { break; }
        answer.publish();
        if logging { answer.log(&first, round, start.elapsed()); }
        best = Some(answer);
    }
    Ok(best.unwrap_or(first))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn last_complete_comparison_ignores_eliminated_candidates() {
        assert_eq!(leader(&[0, 2, 3], &[1., 9., 3., 2.]), 2);
        assert_eq!(leader(&[0, 2], &[1., 9., 1.]), 0);
    }

    #[test]
    fn safety_clock_leaves_time_for_a_slow_machine() {
        if !bot_sim::stability() {
            assert!(std::process::Command::new(std::env::current_exe().unwrap())
                .env("BOT_STABILITY", "1").arg("safety_clock_leaves_time").status().unwrap().success());
            return;
        }
        let start = Instant::now();
        START.set(Some(start));
        assert_eq!(safety_deadline(), Some(start + Duration::from_secs(40)));
        let _prior = Deadline::set(Some(start));
        assert_eq!(safety_deadline(), Some(start));
        START.set(None);
    }

    #[test]
    fn spend_on_close_or_noisy_comparisons() {
        assert!(ahead(&[0.1; 6], &[0.; 6]));
        assert!(!ahead(&[0.001; 100], &[0.; 100]));
        assert!(!ahead(&[0.4, -0.3, 0.4, -0.3, 0.4, -0.3], &[0.; 6]));
        assert!(!ahead(&[0.1; 6], &[0.; 5]));
    }

    #[test]
    fn evidence_is_reused_and_failures_are_never_imputed() {
        let board = bot_sim::hex::Board::new_flat(2, 2);
        let mut book = Evidence::default();
        let a = book.shot_id(&[Shot::hold(0)]);
        let b = book.shot_id(&[Shot::hold(1)]);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let f = |_: usize, j: usize, _: &std::sync::Mutex<super::super::council_move::Menus>| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(j as f64)
        };
        assert_eq!(book.batch(&[a], 0, 15, &board, f).unwrap().len(), 15);
        let pass = Pass { floor: 16, ..Pass::default() };
        let n = pass.size(10, 0, true);
        let scores = book.batch(&[b, a], 0, n, &board, f).unwrap();
        assert_eq!(n, 16);
        assert_eq!(scores[..n], scores[n..]);
        assert_eq!(calls.into_inner(), 32);
        assert_eq!(book.batch(&[a], 16, 1, &board, |_, _, _| Err("failed")), Err("failed"));
        assert_eq!(book.rows[a].len(), 16);
        let _stop = Deadline::set(Some(Instant::now()));
        assert_eq!(book.batch(&[a], 16, 1, &board, |_, _, _| panic!()), Err("out of time"));
    }

    #[test]
    fn incumbents_survive_even_if_they_rank_last() {
        let mut a = vec![0, 1, 2, 3, 4, 5];
        Pass::retain(&mut a, &[0., 1., 2., 3., 4., 5.], 3, Some([1, 2]));
        for i in [0, 1, 2, 5] { assert!(a.contains(&i)); }
    }

    #[test]
    fn widening_keeps_matched_dice_and_increases_work() {
        let mut q = queen_plan::parse(queen_plan::BUNDLE);
        for i in 1..12 {
            let next = wider(q, i);
            assert!(next.search.keyed && next.search.heads);
            assert!(next.search.ends >= q.search.ends && next.search.quick >= q.search.quick);
            assert!(next.search.moves.unwrap().budget >= q.search.moves.unwrap().budget);
            assert!(next.search.shots.unwrap().budget > q.search.shots.unwrap().budget);
            q = next;
        }
    }
}
