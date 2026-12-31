// A finished game's private movement review. The search chooses before it sees either the offer or the review dice.
struct ReviewOrder {
    family: u64,
    cap: usize,
    id: i32,
    actor: usize,
    wire_ids: Vec<i32>,
    dest: Coord,
    facing: u8,
    mode: u8,
    mp: u8,
    hexes: u8,
    path: Vec<(Coord, u8)>,
    meks_only: bool,
}

type ReviewResult<T> = Result<T, String>;

thread_local! {
    static REVIEW_ORDER: std::cell::RefCell<Option<ReviewOrder>> = const { std::cell::RefCell::new(None) };
    static REVIEW_ANSWER: std::cell::RefCell<Option<Checked<String>>> = const { std::cell::RefCell::new(None) };
    static REVIEW_LOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn with_review(raw: &str, ask: impl FnOnce() -> ReviewResult<String>) -> ReviewResult<String> {
    if raw.len() > 4096 { return Err("review order too long".into()); }
    let parts: Vec<_> = raw.split(';').collect();
    let [family, cap, id, x, y, face, mode, mp, hexes, path, rest @ ..] = parts.as_slice() else {
        return Err("review order fields".into());
    };
    let meks_only = match rest {
        [] => false,
        ["meks"] => true,
        _ => return Err("unknown review projection".into()),
    };
    let cap: usize = cap.parse().map_err(|_| "review roll cap")?;
    if !(8..=128).contains(&cap) || !cap.is_power_of_two() { return Err("review roll cap".into()); }
    let path = if path.is_empty() { vec![] } else {
        path.split(',').map(|p| {
            let parts: Vec<_> = p.split(':').collect();
            let [x, y, f] = parts.as_slice() else { return Err("review step fields".into()); };
            Ok((Coord::new(x.parse().map_err(|_| "review step x")?, y.parse().map_err(|_| "review step y")?),
                f.parse().map_err(|_| "review step facing")?))
        }).collect::<ReviewResult<Vec<_>>>()?
    };
    let order = ReviewOrder { family: family.parse().map_err(|_| "review family")?, cap,
        id: id.parse().map_err(|_| "review actor")?, actor: usize::MAX, wire_ids: vec![],
        dest: Coord::new(x.parse().map_err(|_| "review x")?, y.parse().map_err(|_| "review y")?),
        facing: face.parse().map_err(|_| "review facing")?, mode: mode.parse().map_err(|_| "review mode")?,
        mp: mp.parse().map_err(|_| "review movement points")?, hexes: hexes.parse().map_err(|_| "review distance")?, path, meks_only };
    REVIEW_ORDER.with(|x| x.replace(Some(order)));
    REVIEW_LOW.with(|x| x.set(false));
    REVIEW_ANSWER.with(|x| x.take());
    let answer = ask();
    REVIEW_ORDER.with(|x| x.take());
    answer
}

pub(crate) fn reviewing() -> bool { REVIEW_ORDER.with(|x| x.borrow().is_some()) }

pub(crate) fn reviewing_meks_only() -> bool {
    REVIEW_ORDER.with(|x| x.borrow().as_ref().is_some_and(|r| r.meks_only))
}

pub(super) fn reviewing_actor(view: &PublicState) -> bool {
    REVIEW_ORDER.with(|x| x.borrow().as_ref().is_some_and(|r| r.actor == view.actor()))
}

pub(crate) fn bind_review(ids: &[i32]) -> ReviewResult<()> {
    REVIEW_ORDER.with(|x| {
        let mut row = x.borrow_mut();
        let order = row.as_mut().ok_or("missing review order")?;
        order.actor = ids.iter().position(|&id| id == order.id).ok_or("unrecorded mover")?;
        order.wire_ids = ids.to_vec();
        Ok(())
    })
}

pub(crate) fn review_answer() -> ReviewResult<String> {
    REVIEW_ANSWER.with(|x| x.take()).unwrap_or(Err("movement review unavailable")).map_err(str::to_owned)
}

pub(crate) fn background_priority() -> ReviewResult<()> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn SetPriorityClass(process: *mut std::ffi::c_void, class: u32) -> i32;
        }
        // Change the priority of this dedicated review process only.
        if unsafe { SetPriorityClass(GetCurrentProcess(), 0x4000) } == 0 {
            return Err("could not lower review priority".into());
        }
    }
    Ok(())
}

fn matches_review(r: &ReviewOrder, unit: &Mech, m: &MoveCandidate) -> bool {
    if unit.walk_on != 0 || unit.prone || unit.mid_move() || m.attempt_stand || m.end_prone || m.boost != 0 || m.run_path.attack().is_some()
        || (m.dest, m.facing, m.mode as u8, m.mp_spent, m.hexes_moved) != (r.dest, r.facing, r.mode, r.mp, r.hexes) {
        return false;
    }
    if m.mode == MoveMode::Jump {
        // An ordinary jump is scored by its landing. MegaMek may include several
        // animation steps and a turn on landing. Special trajectories need more evidence.
        return m.jump_route() == 0 && r.path.last().map_or(unit.pos, |step| step.0) == m.dest;
    }
    m.run_path.entries(unit.pos, unit.facing, false).eq(r.path.iter().copied())
}

pub(super) fn review_rank(view: &PublicState, legal: &[MoveCandidate], quota: usize) {
    let low = REVIEW_ORDER.with(|order| {
        let order = order.borrow();
        let Some(order) = order.as_ref() else { return false };
        let unit = &view.mechs[view.actor()];
        vote_weighted::RANK_LOG.with(|log| log.borrow().as_ref().is_some_and(|log|
            log.0.iter().skip(quota).any(|&(_, k)| matches_review(order, unit, &legal[k]))))
    });
    REVIEW_LOW.with(|x| x.set(low));
}

// Marks use the interval for the paired difference in Queen's estimated chance.
// Looking at a new batch only when this interval crosses a boundary avoids repeated work on clear moves.
const SMALL: f64 = 0.035;
const CLEAR: f64 = 0.08;
const LARGE: f64 = 0.15;
const ABOVE: f64 = 0.025;
const FAR_ABOVE: f64 = 0.075;

fn review_mark(lo: f64, hi: f64, novel: bool) -> Option<&'static str> {
    if hi < -LARGE { return Some("??"); }
    if lo >= -LARGE && hi < -CLEAR { return Some("?"); }
    if lo >= -CLEAR && hi < -SMALL { return Some("?!"); }
    if novel && lo > FAR_ABOVE { return Some("!!"); }
    if novel && lo > ABOVE && hi <= FAR_ABOVE { return Some("!"); }
    if lo >= -SMALL && (!novel || hi <= ABOVE) { return Some("-"); }
    None
}

#[derive(Clone, Copy, Default)]
struct ReviewGap { n: usize, mean: f64, squared: f64 }

impl ReviewGap {
    fn add(&mut self, gap: f64) {
        self.n += 1;
        let before = gap - self.mean;
        self.mean += before / self.n as f64;
        self.squared += before * (gap - self.mean);
    }

    fn bounds(self) -> (f64, f64) {
        if self.n < 2 { return (f64::NEG_INFINITY, f64::INFINITY); }
        let n = self.n as f64;
        // A floor keeps repeated equal outcomes from standing in for an exact sum.
        let error = 1.8 * (self.squared / ((n - 1.) * n)).max(0.).sqrt() + 0.012 / n.sqrt();
        (self.mean - error, self.mean + error)
    }
}

fn corroborated(mark: &str, first: ReviewGap, last: ReviewGap) -> bool {
    let ((lo, hi), (last_lo, last_hi)) = (first.bounds(), last.bounds());
    match mark {
        "!" | "!!" => lo.min(last_lo) > 0.,
        "?!" | "?" | "??" => hi.max(last_hi) < 0.,
        _ => true,
    }
}

pub(super) fn review(f: &Field, candidates: &[(usize, MoveCandidate)], pick: usize) {
    // Taking the order also disables the hook during any nested simulation.
    let Some(r) = REVIEW_ORDER.with(|x| x.take()) else { return };
    let result = grade(f, candidates, pick, &r);
    REVIEW_ORDER.with(|x| x.replace(Some(r)));
    REVIEW_ANSWER.with(|x| x.replace(Some(result)));
}

#[cfg(test)]
#[test]
fn private_review_interval_grades_only_when_settled() {
    assert_eq!(review_mark(-0.01, 0.01, true), Some("-"));
    assert_eq!(review_mark(-0.01, 0.01, false), Some("-"));
    assert_eq!(review_mark(ABOVE - 0.005, ABOVE + 0.005, true), None);
    let gain = (ABOVE + FAR_ABOVE) / 2.;
    assert_eq!(review_mark(gain, gain, true), Some("!"));
    assert_eq!(review_mark(FAR_ABOVE + 0.01, FAR_ABOVE + 0.02, true), Some("!!"));
    assert_eq!(review_mark(gain, gain, false), Some("-"));
    let slight = -(SMALL + CLEAR) / 2.;
    let clear = -(CLEAR + LARGE) / 2.;
    assert_eq!(review_mark(slight, slight, false), Some("?!"));
    assert_eq!(review_mark(clear, clear, false), Some("?"));
    assert_eq!(review_mark(-LARGE - 0.02, -LARGE - 0.01, false), Some("??"));
    assert_eq!(review_mark(-LARGE - 0.01, -LARGE + 0.01, false), None);
    assert_eq!(review_mark(-SMALL - 0.005, 0.01, true), None);
}

fn grade(f: &Field, candidates: &[(usize, MoveCandidate)], pick: usize, r: &ReviewOrder) -> Checked<String> {
    let best = candidates[pick];
    let actor = r.actor;
    let eligible = if f.joint { f.v.own().contains(&actor) } else { actor == f.v.actor() };
    if !eligible { return Err("recorded mover was not eligible"); }
    let mut view = f.v.clone();
    if f.joint { view.set_actor(actor); }
    let mut legal = view.legal();
    legal.retain(|m| matches_review(r, &view.mechs[actor], m));
    let played = (actor, *legal.first().ok_or("recorded route missing")?);
    if legal.iter().any(|m| *m != played.1) { return Err("recorded route ambiguous"); }
    if played == best { return Ok("REVIEW\t-\t0".into()); }
    let distinct = actor != best.0 || played.1.dest != best.1.dest || played.1.facing != best.1.facing;
    let novel = distinct && (!candidates.contains(&played) || REVIEW_LOW.with(|x| x.get()));
    let fresh = std::sync::Mutex::new(Menus::default());
    let field = Field { menus: &fresh, ..*f };
    let mut rng = Rng::new(r.family ^ f.seed ^ 0x97eb_19bc_b524_7a53);
    let seeds: Vec<_> = (0..r.cap).map(|_| rng.next_u64()).collect();
    let mut gap = ReviewGap::default();
    let (mut played_total, mut best_total, mut until) = (0., 0., 8);
    let mark = loop {
        let mut first = gap;
        let mut last = ReviewGap::default();
        let values = rolled(&field, &[played, best], &seeds, gap.n, until, None)?;
        for (&a, &b) in values[0].iter().zip(&values[1]) {
            played_total += (1. + a) / 2.;
            best_total += (1. + b) / 2.;
            let difference = (a - b) / 2.;
            gap.add(difference);
            if until == 8 && gap.n <= 4 { first.add(difference); }
            else { last.add(difference); }
        }
        let (lo, hi) = gap.bounds();
        if let Some(mark) = review_mark(lo, hi, novel).filter(|mark| corroborated(mark, first, last)) { break mark; }
        if gap.n == r.cap { break "-"; }
        until = (until * 2).min(r.cap);
    };
    let n = gap.n;
    let (played_chance, best_chance) = (played_total / n as f64, best_total / n as f64);
    Ok(format!("REVIEW\t{mark}\t{n}\t{:.5}\t{:.5}\t{}\t{}\t{}\t{}\t{}\t{}",
        played_chance, best_chance, r.wire_ids[best.0], best.1.dest.x, best.1.dest.y,
        best.1.facing, best.1.mode as u8, u8::from(novel)))
}
