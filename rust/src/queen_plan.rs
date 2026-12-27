// Queen's search, hers since 0.1.3 (`BUNDLE`): her moves and shots by Council's simulated rounds, with few candidates and one
// forecast of the movement for many throws of the dice. Reason and results: arena/livebot/tools/queen_search. BOT_QUEEN_PLAN,
// or roles 20 to 23 of the simulator league, set another plan; an empty one gives the Queen of 0.1.2. Every part can be set alone.
use super::{contact, position_score, queen::{self, FirstMover}, search_plan};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QueenPlan {
    /// Unit and move by search; else as released.
    pub moves: bool,
    /// Volleys by search; else as released.
    pub shots: bool,
    /// The score of the end positions (`position_score::kind`).
    pub score: u8,
    /// `contact.rs`: near-ties go towards the enemy after quiet rounds.
    pub contact: bool,
    /// The planner weighs a volley's chance to kill, calculated with head, ammunition and engine hits (`aim_plan::kill_chance`).
    pub kills: bool,
    /// Without `moves`: how the unit that moves next is chosen.
    pub first: FirstMover,
    pub search: search_plan::Plan,
}
pub const OFF: QueenPlan = QueenPlan { moves: false, shots: false, score: 0, contact: false, kills: false, first: FirstMover::LeastMobile, search: search_plan::SHIPPED };

/// The plan that was tested, and Queen's own unless BOT_QUEEN_PLAN says otherwise.
pub const BUNDLE: &str = "moves=1;shots=1;score=1;contact=1;dice=1;quick=12;move=16,1,3,3;ends=6;heads=1;fire=8,4,2,3;margin=0;falls=1;extra=1;small=2";

/// "moves=1;shots=1;score=1;contact=1;kills=1;first=share" and the parts of `search_plan::parse`.
pub fn parse(text: &str) -> QueenPlan {
    let (mut p, mut rest) = (OFF, vec![]);
    for part in text.split(';').filter(|x| !x.is_empty()) {
        let (name, value) = part.split_once('=').expect("name=value");
        match name {
            "moves" => p.moves = value == "1",
            "shots" => p.shots = value == "1",
            "score" => p.score = value.parse().expect("a score"),
            "contact" => p.contact = value == "1",
            "kills" => p.kills = value == "1",
            "first" => p.first = match value {
                "share" => FirstMover::SafestShare,
                "loss" => FirstMover::LeastLoss,
                "forecast" => FirstMover::BestForecast,
                _ => panic!("unknown first mover {value}"),
            },
            _ => rest.push(part),
        }
    }
    p.search = search_plan::parse(&rest.join(";"));
    p
}

thread_local! { static ON: std::cell::Cell<Option<QueenPlan>> = const { std::cell::Cell::new(None) }; }
pub fn set(p: QueenPlan) { ON.with(|x| x.set(Some(p))); }
pub fn plan() -> QueenPlan {
    static E: std::sync::OnceLock<QueenPlan> = std::sync::OnceLock::new();
    ON.with(|x| x.get()).unwrap_or_else(|| *E.get_or_init(|| parse(&std::env::var("BOT_QUEEN_PLAN").unwrap_or(BUNDLE.into()))))
}

// Closed unless the dispatcher supplied the original, unaliased role.
thread_local! { static TIMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
pub fn allow_clock(role: u16) { TIMED.with(|x| x.set(role == 12)); }
pub fn eligible() -> bool { TIMED.with(|x| x.get()) && ON.with(|x| x.get().is_none()) }

// Only the lab league may explicitly opt a stacked Queen plan into the clock.
// Widening needs both search shapes. Ordinary aliases remain fixed.
thread_local! { static LAB_CLOCK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
fn plan_bundle() -> QueenPlan {
    static DEFAULT: std::sync::OnceLock<QueenPlan> = std::sync::OnceLock::new();
    *DEFAULT.get_or_init(|| parse(BUNDLE))
}
pub fn time_lab_plan() {
    let q = ON.with(|x| x.get()).expect("explicit Queen plan");
    assert!(q.moves && q.shots && q.search.moves.is_some() && q.search.shots.is_some(), "clock needs Queen search shapes");
    LAB_CLOCK.with(|x| x.set(true));
}

pub fn budget() -> Option<std::time::Duration> {
    static TIME: std::sync::OnceLock<Option<std::time::Duration>> = std::sync::OnceLock::new();
    if !LAB_CLOCK.with(|x| x.get()) && (!eligible() || plan() != plan_bundle()) { return None; }
    *TIME.get_or_init(|| {
        let seconds = std::env::var("BOT_THINK_SECONDS").ok()?;
        let d = std::time::Duration::try_from_secs_f64(seconds.trim().parse().ok()?).ok()?;
        if d.is_zero() { return None; }
        std::time::Instant::now().checked_add(d).map(|_| d)
    })
}

/// Council's settings as they were before Queen's decision.
pub struct Before(Option<search_plan::Plan>, Option<u8>, Option<bool>, bool);
impl QueenPlan {
    /// Puts the plan's settings in the place of Council's until the guard is dropped.
    pub fn enter(&self) -> Before {
        Before(search_plan::swap(Some(self.search)), position_score::swap(Some(self.score)), contact::swap(Some(self.contact)),
               bot_sim::aim_plan::weigh_kills(self.kills))
    }
}
impl Drop for Before {
    fn drop(&mut self) {
        search_plan::swap(self.0);
        position_score::swap(self.1);
        contact::swap(self.2);
        bot_sim::aim_plan::weigh_kills(self.3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_requires_the_exact_role_in_each_thread() {
        let jobs: Vec<_> = [12, 20, 44, 140, 17, 2060].map(|role| std::thread::spawn(move || {
            assert!(!eligible());
            allow_clock(role);
            assert_eq!(eligible(), role == 12);
            if std::env::var("BOT_THINK_SECONDS").as_deref() == Ok("1") {
                assert_eq!(budget().is_some(), role == 12);
            }
            set(parse(BUNDLE));
            assert!(!eligible());
        })).into();
        for j in jobs { j.join().unwrap(); }
    }
    #[test]
    fn a_plan_is_read_and_taken_back() {
        assert_eq!(parse(""), OFF);
        let p = parse("moves=1;score=1;dice=1;ends=4;quick=8");
        assert!(p.moves && !p.shots && p.search.keyed && p.search.ends == 4 && p.search.quick == 8);
        let was = (search_plan::plan(), position_score::kind());
        {
            let _on = p.enter();
            assert_eq!((search_plan::plan(), position_score::kind()), (p.search, 1));
        }
        assert_eq!((search_plan::plan(), position_score::kind()), was);
    }
}
