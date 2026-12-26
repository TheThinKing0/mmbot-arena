// How Council spreads its simulated rounds over its candidates. `OWN` is the default since 0.1.3, `SHIPPED` is 0.1.2. Reason and
// results: arena/livebot/tools/search_budget.

use bot_sim::keyed_dice::Mode;

/// Successive halving: every candidate gets a few simulations, the worse part is dropped, the rest get more. All simulations of
/// a candidate count in the end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Simulations in all: for moves in one decision, for shots times the number of candidates.
    pub budget: u32,
    /// At least this many each in the first round.
    pub first: u32,
    /// 2 keeps half of the candidates after a round, 4 a quarter.
    pub cut: u32,
    /// Candidates in the last round.
    pub last: u32,
}
impl Shape {
    /// Candidates in each round.
    pub fn sizes(&self, n: usize) -> Vec<usize> {
        let mut out = vec![n];
        while out[out.len() - 1] > self.last as usize {
            out.push(out[out.len() - 1].div_ceil(self.cut as usize).max(self.last as usize));
        }
        out
    }
    /// Simulations for each candidate in round `r`, of `total` with `used` spent.
    pub fn batch(&self, sizes: &[usize], r: usize, total: usize, used: usize) -> usize {
        (total.saturating_sub(used) / (sizes.len() - r) / sizes[r]).max(if r == 0 { self.first as usize } else { 1 })
    }
}
/// The best `keep` of `alive` by `sum`; candidate 0, the vote's own choice, always stays.
pub fn drop_worst(alive: &mut Vec<usize>, sum: &[f64], keep: usize) {
    alive.sort_by(|&x, &y| sum[y].total_cmp(&sum[x]).then(x.cmp(&y)));
    alive.truncate(keep);
    if !alive.contains(&0) {
        alive.pop();
        alive.push(0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// Dice by purpose also in the sampled judge of the weighted vote, which proposes Council's candidates.
    pub vote: bool,
    /// Every second simulation repeats the one before with the opposite face on every die.
    pub mirror: bool,
    /// `Mode::even` and `Mode::expect` of `bot_sim::keyed_dice`.
    pub even: u8,
    pub expect: bool,
    /// Moves: the volley's luck, measured on this many repeated throws by the value of the position, is taken off a simulation's result.
    pub luck: u32,
    /// Moves: attacks and End Phase of a simulated round are played this often from the same moves and shots, and averaged.
    pub ends: u32,
    /// Dice by purpose (`bot_sim::keyed_dice`), so that candidates meet the same luck even after one of them threw more dice.
    pub keyed: bool,
    pub moves: Option<Shape>,
    pub shots: Option<Shape>,
    /// By how much another volley must beat the planner's own in place of BOT_FIRE_MARGIN, which allows for the noise of 8 simulations.
    pub margin: Option<f64>,
    /// Every candidate gets this many simulations and nothing is dropped: for measuring, not for play. 0 = off.
    pub deep: u32,
    /// Moves: this many candidates in all, for every unit the best of the two-ply ranking alone, without the vote. 0 = Council's menus.
    pub quick: u32,
    /// Moves, with `quick`: also the best move into cover, at each range and away from the enemies' backs, for each unit.
    pub extra: bool,
    /// Kills through the head count by their chance instead of being rolled (`Mode::heads`).
    pub heads: bool,
    /// Moves: the Mek and move that Queen's own search picks (`queen_plan::BUNDLE`) join Council's candidates.
    pub voice: bool,
    /// The rankings charge a move's piloting rolls by their odds and the fall they bring: the level of `bot_sim::fall_risk::swap`.
    pub falls: u8,
}
pub const SHIPPED: Plan =
    Plan { vote: false, mirror: false, even: 0, expect: false, luck: 0, ends: 1, keyed: false, moves: None, shots: None, margin: None, deep: 0, quick: 0, extra: false, heads: false, voice: false, falls: 0 };

/// Council's own plan, unless BOT_COUNCIL_PLAN says otherwise. Set to nothing it gives `SHIPPED`, the search of 0.1.2.
pub const OWN: &str = "dice=1;ends=4;falls=1";

/// "dice=1;move=48,2,4,3;fire=8,2,2,3;margin=0.01", each part optional; the numbers in the order of `Shape`.
pub fn parse(text: &str) -> Plan {
    let mut p = SHIPPED;
    for part in text.split(';').filter(|x| !x.is_empty()) {
        let (name, value) = part.split_once('=').expect("name=value");
        if name == "margin" {
            p.margin = Some(value.parse().expect("a margin"));
            continue;
        }
        let v: Vec<u32> = value.split(',').map(|x| x.parse().expect("a number")).collect();
        let shape = || {
            assert!(v.len() == 4 && v[0] > 0 && v[1] > 0 && v[2] > 1 && v[3] > 1, "a search shape has budget, first, cut, last");
            Some(Shape { budget: v[0], first: v[1], cut: v[2], last: v[3] })
        };
        match name {
            "dice" => p.keyed = v[0] == 1,
            "vote" => p.vote = v[0] == 1,
            "mirror" => p.mirror = v[0] == 1,
            "even" => p.even = v[0] as u8,
            "expect" => p.expect = v[0] == 1,
            "luck" => p.luck = v[0],
            "ends" => p.ends = v[0].max(1),
            "quick" => p.quick = v[0],
            "extra" => p.extra = v[0] == 1,
            "voice" => p.voice = v[0] == 1,
            "falls" => p.falls = v[0] as u8,
            "heads" => p.heads = v[0] == 1,
            "move" => p.moves = shape(),
            "fire" => p.shots = shape(),
            _ => panic!("unknown part {name} of a search plan"),
        }
    }
    assert!(p.keyed || (!p.mirror && p.even == 0 && !p.expect && p.luck == 0 && p.ends == 1 && !p.heads), "matched luck needs dice=1");
    p
}
impl Plan {
    /// Seed and dice of simulation `n` of a decision; a mirrored pair shares its even draws; `seeds` holds one number for each simulation up to it.
    pub fn dice(&self, seeds: &[u64], n: usize) -> (u64, Option<Mode>) {
        let key = if self.mirror { seeds[n & !1] } else { seeds[n] };
        (key, self.keyed.then_some(Mode { key, mirror: self.mirror && n % 2 == 1, even: self.even, sample: (if self.mirror { n / 2 } else { n }) as u32, base: seeds[0], expect: self.expect, heads: self.heads }))
    }
}

thread_local! { static ON: std::cell::Cell<Option<Plan>> = const { std::cell::Cell::new(None) }; }
pub fn set(p: Plan) { swap(Some(p)); }
/// Sets this thread's plan and returns the one it had.
pub fn swap(p: Option<Plan>) -> Option<Plan> {
    bot_sim::fall_risk::swap(p.map_or(0, |p| p.falls));
    ON.with(|x| x.replace(p))
}
pub fn plan() -> Plan {
    static E: std::sync::OnceLock<Plan> = std::sync::OnceLock::new();
    ON.with(|x| x.get()).unwrap_or_else(|| *E.get_or_init(|| parse(&std::env::var("BOT_COUNCIL_PLAN").unwrap_or(OWN.into()))))
}
/// Holds this thread's plan, with what the simulator reads of it, for one decision of Council.
pub struct Held(Option<Plan>);
pub fn hold() -> Held { Held(swap(Some(plan()))) }
impl Drop for Held {
    fn drop(&mut self) { swap(self.0); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_shape_keeps_to_its_budget() {
        let s = parse("move=48,1,2,2").moves.unwrap();
        for n in 2..=24 {
            let sizes = s.sizes(n);
            let mut used = 0;
            for r in 0..sizes.len() { used += s.batch(&sizes, r, 48, used) * sizes[r]; }
            assert!(used <= 48 + 3 && *sizes.last().unwrap() == 2, "{n} {sizes:?} {used}");
        }
        assert_eq!(parse(""), SHIPPED);
    }
    #[test]
    fn rolls_are_priced_in_both_bots_own_plans_and_nowhere_else() {
        assert_eq!((parse(OWN).falls, crate::queen_plan::parse(crate::queen_plan::BUNDLE).search.falls), (1, 1));
        assert_eq!((parse("").falls, crate::queen_plan::parse("").search.falls, SHIPPED.falls), (0, 0, 0));
        assert_eq!(Plan { falls: 0, keyed: false, ends: 1, ..parse(OWN) }, SHIPPED);
        let was = swap(None);
        assert_eq!(bot_sim::fall_risk::on(), 0);
        swap(Some(parse(OWN)));
        let seen = { let _plan = hold(); bot_sim::fall_risk::on() };
        assert_eq!((seen, bot_sim::fall_risk::on()), (1, 1));
        swap(was);
    }
    /// What Council plays in the kit, where nothing sets these: matched dice, four endings, rolls priced, the fitted score, the contact rule.
    #[test]
    fn councils_own_settings_are_those_of_the_release() {
        let was = (swap(None), crate::position_score::swap(None), crate::contact::swap(None));
        for name in ["BOT_COUNCIL_PLAN", "BOT_POSITION_SCORE", "BOT_CONTACT"] { assert!(std::env::var_os(name).is_none(), "{name} is set"); }
        assert_eq!((plan(), crate::position_score::kind(), crate::contact::on()), (Plan { keyed: true, ends: 4, falls: 1, ..SHIPPED }, 1, true));
        swap(was.0); crate::position_score::swap(was.1); crate::contact::swap(was.2);
    }
    #[test]
    fn several_endings_are_off_unless_asked_for() {
        assert_eq!((SHIPPED.ends, parse("dice=1").ends, parse("dice=1;ends=4").ends), (1, 1, 4));
        assert_eq!(Plan { ends: 1, ..parse("dice=1;ends=4") }, parse("dice=1"));
        assert!(std::panic::catch_unwind(|| parse("ends=4")).is_err());
    }
    #[test]
    fn the_first_candidate_is_never_dropped() {
        let mut alive = vec![0, 1, 2, 3];
        drop_worst(&mut alive, &[0.0, 1.0, 3.0, 2.0], 2);
        assert_eq!(alive, vec![2, 0]);
    }
}
