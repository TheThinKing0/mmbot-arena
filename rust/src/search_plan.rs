// How Council spreads its simulated rounds over its candidates. `OWN` is the default since 0.1.3, `SHIPPED` is 0.1.2. Reason and
// results: arena/livebot/tools/search_budget.

use bot_sim::keyed_dice::Mode;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Network {
    Off,
    Alone,
    MeanOdds,
    MeanChance,
}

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
    /// Omit the rollout term of the weighted ballot, like BOT_VOTE_WEIGHTS roll=0.
    pub noroll: bool,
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
    /// Generic replies. 1 compares an order in place on alternate samples, 2 samples the fitted distribution.
    pub exposure: u8,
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
    /// Quick moves: replace up to two first-cut survivors by neighbours of a strong move.
    pub refine: bool,
    /// Quick menu substitutions before the first cut. Scan is the draw size.
    pub kinds: bool,
    pub scan: u32,
    /// Destination pilot (cap, places, parents, variations each). Zero cap visits all.
    pub hex: Option<[usize; 4]>,
    /// Fixed movement race. Zero cap means the entire generated legal set.
    pub sweep: Option<[usize; 3]>,
    pub sweepmax: u32,
    /// Quick move menu only. Offer one more end per actor for each requested habit.
    pub flank: bool,
    pub arcguard: bool,
    pub brawl: bool,
    /// Fixed movement searches only. Reuse the opening forecast, narrow a
    /// cut on score gaps, or end the search when the leader has a clear gap.
    pub draft: bool,
    pub trim: bool,
    pub settle: bool,
    /// Fixed movement study only. Allocation number and percent of the ordinary work.
    pub cut: Option<[u32; 2]>,
    /// Add one separated destination per Mek. Keep another actor in the final cut.
    pub spread: bool,
    pub relay: bool,
    /// Use Council's menu with at most this many of our Meks still to move.
    pub duel: u32,
    /// Use Council's menu in a game of at most this many Meks a side, the destroyed ones counted.
    pub small: u32,
    /// Require the cumulative leader to beat entry zero on the last batch too.
    pub final_check: bool,
    /// Swap redundant facings for new hexes. 1 keeps the ordinary sample
    /// schedule, 2 spends the sample count of the wider extra=1 menu.
    pub swap_hex: u32,
    /// Refresh the matched planning stream from the projected position.
    pub redice: bool,
    /// Kills through the head count by their chance instead of being rolled (`Mode::heads`).
    pub heads: bool,
    /// Moves: the Mek and move that Queen's own search picks (`queen_plan::BUNDLE`) join Council's candidates.
    pub voice: bool,
    /// Moves: more candidates for every Mek that may move, a sum of the `ADD_` kinds. Reason and results: arena/livebot/tools/best_of.
    pub add: u32,
    /// Moves, with `quick`: 1 the winner of Council's vote for the first Mek is the first candidate, which is never dropped; 2 the vote's other
    /// finalists (Pretender's, Queen's and the spatial proposer's picks) follow it.
    pub guard: u32,
    /// Moves: this many more candidates from a quick look at many legal moves, in which the later movers repeat what they did after the
    /// first candidate (`council_move::scout`). 0 = none.
    pub scout: u32,
    /// Extra distinct legal ends across the side, ranked by layout 9 or by the classical move score.
    pub muse: u32,
    pub reserve: u32,
    /// Offer a hidden end with a supported shot one move away.
    pub stage: bool,
    /// Cross the first Mek's K moves with K intentions of one friend. The pairs spend the
    /// same simulation budget as the single moves they replace, never a second search.
    pub pair: usize,
    /// Moves: at least this many candidates for each Mek that may move, however many Meks share the menu. 0 = as it was: 12 over all of
    /// them, at least 3 each (2 with `quick`).
    pub each: u32,
    /// Volleys: candidates left out. 1: the hotter ones (heat limits 18 and none). 2: all on one enemy.
    pub volleys: u32,
    /// Moves, with `quick`: the six extras (cover, range, rear) only where one Mek is left to move, as Council's own menu has them (`extra=2`).
    pub extra_last: bool,
    /// Moves, without `quick`: Council's own menu without those six extras (`bare=1`).
    pub bare: bool,
    /// Moves: no candidate in which a standing Mek lies down at the end of its move (`nodrop=1`). The later movers of a simulated round
    /// may still do it.
    pub nodrop: bool,
    /// The rankings charge a move's piloting rolls by their odds and the fall they bring: the level of `bot_sim::fall_risk::swap`.
    pub falls: u8,
    /// Calculations in place of stand-ins, by key (`bot_sim::direct::KEYS`): `heatsum=1`, `ams=1`, `heatscale=1`, `twenty=1`, `kill24=1`,
    /// `killrolls=1`, or `killrolls=2` for the decision's own ranking only.
    pub direct: u8,
    /// With `heatscale=1`: what next turn's fire counts for, in percent (`heatnext=60`); 100 unless set.
    pub heat_next: u8,
    /// Leaf judge: 1 network, 2 mean log odds, 3 mean chances. 0 keeps the existing score.
    pub network: Network,
    /// Parts of seeking contact (contact.rs, which BOT_CONTACT turns on); reasons and results in search_budget/STANDOFF.md.
    /// The rule applies when no Mek of the side has a shot, not only when none sees an enemy.
    pub shot: bool,
    /// A Mek that cannot shorten its way to a shot this round turns towards it.
    pub turn: bool,
    /// No move to a hex without a way to a shot while the Mek has such a way now.
    pub hole: bool,
    /// The side that leads gives up more score for an approach, more with every quiet round: 0.005 times one more than this number.
    pub press: u32,
    /// With `press`: both sides pay that price, not only the one that leads. A side that hides (prone under water, behind a hill) comes out.
    pub out: bool,
    /// Quiet rounds before the rule applies; 0 = the shipped 6.
    pub quiet: u32,
    /// For a prone Mek, staying down and standing up where it lies are always candidates.
    pub prone: bool,
    /// An approach is played out with the side's Meks that move later approaching too.
    pub group: bool,
    /// Read an explicitly declared game limit at the end of a simulated round.
    /// 0 blind, 1 original horizons, 2 declared-game recalibration.
    pub limit: u8,
}
/// No move at all.
pub const ADD_STAY: u32 = 1;
/// The Mek's first candidate turned one hexside either way.
pub const ADD_TURN: u32 = 2;
/// The standing end nearest the Mek's friends.
pub const ADD_HERD: u32 = 4;
/// The largest target movement modifier.
pub const ADD_EVADE: u32 = 8;
/// The released Queen's own move.
pub const ADD_QUEEN: u32 = 16;
/// `wide_extras`: most cover, fewest enemies behind, the best move in each of four bands of range.
pub const ADD_COVER: u32 = 32;
pub const ADD_REAR: u32 = 64;
pub const ADD_BANDS: u32 = 128;
/// The move that most shortens the way to a hex with a shot (`contact.rs`), without waiting for quiet rounds.
pub const ADD_WAY: u32 = 256;
/// Pretender's own move.
pub const ADD_PRETENDER: u32 = 512;
/// The finalists of the spatial proposer.
pub const ADD_SPATIAL: u32 = 1024;
/// The best exchange by Princess's count of enemies still to move: from the nearest hex each can reach, at a quarter (`reach_move`).
pub const ADD_REACH: u32 = 2048;
pub const SHIPPED: Plan =
    Plan { vote: false, noroll: false, mirror: false, even: 0, expect: false, luck: 0, ends: 1, keyed: false, moves: None, shots: None, margin: None, deep: 0, quick: 0, extra: false, flank: false, arcguard: false, brawl: false, draft: false, trim: false, settle: false, spread: false, relay: false, heads: false, voice: false, guard: 0, add: 0, scout: 0, muse: 0, reserve: 0, each: 0, volleys: 0, extra_last: false, bare: false, nodrop: false, falls: 0, direct: 0, heat_next: 100,
           exposure: 0, duel: 0, small: 0, final_check: false, swap_hex: 0, redice: false, refine: false, kinds: false, scan: 0, hex: None, sweep: None, sweepmax: 0, cut: None,
           network: Network::Off, stage: false, pair: 0, shot: false, turn: false, hole: false, press: 0, out: false, quiet: 0, prone: false, group: false, limit: 0 };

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
            "exposure" => p.exposure = u8::try_from(v[0]).expect("reply model"),
            "vote" => p.vote = v[0] == 1,
            "noroll" => p.noroll = v[0] == 1,
            "mirror" => p.mirror = v[0] == 1,
            "even" => p.even = v[0] as u8,
            "expect" => p.expect = v[0] == 1,
            "luck" => p.luck = v[0],
            "ends" => p.ends = v[0].max(1),
            "deep" => p.deep = v[0],
            "quick" => p.quick = v[0],
            "extra" => (p.extra, p.extra_last) = (v[0] == 1, v[0] == 2),
            "refine" => p.refine = v[0] == 1,
            "kinds" => p.kinds = v[0] == 1,
            "scan" => p.scan = v[0],
            "hex" => p.hex = match v.as_slice() {
                [0] => None,
                [1] => Some([0, 12, 3, 3]),
                &[1, cap, take, parents, each] if take > 0 && parents > 0 && each > 0 =>
                    Some([cap as usize, take as usize, parents as usize, each as usize]),
                _ => panic!("hex=0, hex=1 or hex=1,cap,places,parents,variations"),
            },
            "sweep" => {
                assert!(v.len() == 3 && v[0] >= v[1] && v[1] >= v[2] && v[2] > 0,
                        "sweep needs three positive non-increasing widths");
                p.sweep = Some([v[0] as usize, v[1] as usize, v[2] as usize]);
            }
            "sweepmax" => p.sweepmax = v[0],
            "flank" => p.flank = v[0] == 1,
            "arcguard" => p.arcguard = v[0] == 1,
            "brawl" => p.brawl = v[0] == 1,
            "draft" => p.draft = v[0] == 1,
            "trim" => p.trim = v[0] == 1,
            "settle" => p.settle = v[0] == 1,
            "cut" => p.cut = match v.as_slice() {
                [0] => None,
                &[mode @ 1..=3, percent @ 60..=300] => Some([mode, percent]),
                _ => panic!("cut=0 or cut=mode,percent"),
            },
            "spread" => p.spread = v[0] == 1,
            "relay" => p.relay = v[0] == 1,
            "duel" => p.duel = v[0],
            "small" => p.small = v[0],
            "final" => p.final_check = v[0] == 1,
            "swaphex" => { assert!(v[0] <= 2); p.swap_hex = v[0]; }
            "redice" => p.redice = v[0] == 1,
            "bare" => p.bare = v[0] == 1,
            "nodrop" => p.nodrop = v[0] == 1,
            "guard" => p.guard = v[0],
            "voice" => p.voice = v[0] == 1,
            "falls" => p.falls = v[0] as u8,
            "heatnext" => p.heat_next = v[0].min(100) as u8,
            "net" => p.network = match v.as_slice() {
                [0] => Network::Off,
                [1] => Network::Alone,
                [2] => Network::MeanOdds,
                [3] => Network::MeanChance,
                _ => panic!("net needs one value from 0 to 3"),
            },
            "killrolls" => {
                use bot_sim::direct::{KILL_ROLLS, KILL_ROLLS_TOP};
                p.direct &= !(KILL_ROLLS | KILL_ROLLS_TOP);
                p.direct |= match v.as_slice() {
                    [0] => 0, [1] => KILL_ROLLS, [2] => KILL_ROLLS | KILL_ROLLS_TOP,
                    _ => panic!("killrolls needs one value from 0 to 2"),
                };
            }
            _ if bot_sim::direct::key(name) != 0 => if v[0] == 1 { p.direct |= bot_sim::direct::key(name) } else { p.direct &= !bot_sim::direct::key(name) },
            "heads" => p.heads = v[0] == 1,
            "add" => p.add = v[0],
            "scout" => p.scout = v[0],
            "muse" => p.muse = v[0],
            "reserve" => p.reserve = v[0],
            "stage" => p.stage = v[0] == 1,
            "pair" => p.pair = v[0] as usize,
            "each" => p.each = v[0],
            "volleys" => p.volleys = v[0],
            "shot" => p.shot = v[0] == 1,
            "turn" => p.turn = v[0] == 1,
            "hole" => p.hole = v[0] == 1,
            "press" => p.press = v[0],
            "out" => p.out = v[0] == 1,
            "quiet" => p.quiet = v[0],
            "prone" => p.prone = v[0] == 1,
            "group" => p.group = v[0] == 1,
            "limit" => { assert!(v[0] <= 2); p.limit = v[0] as u8; }
            "move" => p.moves = shape(),
            "fire" => p.shots = shape(),
            _ => panic!("unknown part {name} of a search plan"),
        }
    }
    assert!(p.muse == 0 || p.reserve == 0, "choose one extra proposer");
    assert!(p.sweep.is_none() || (p.scan == 0 && !p.kinds && !p.refine && p.scout == 0
        && p.pair == 0 && p.deep == 0 && !p.mirror && !p.draft),
        "sweep needs its own pilot, cuts and independent dice");
    // The pair grid replaces the candidate list that the proposals' notes index.
    assert!(p.pair == 0 || p.muse == 0 && p.reserve == 0, "pair replaces the list that extra proposers fill");
    assert!(p.keyed || (!p.mirror && p.even == 0 && !p.expect && p.luck == 0 && p.ends == 1 && !p.heads), "matched luck needs dice=1");
    p
}

#[test]
fn first_cut_and_limit_weight_are_independent() {
    let default = parse("");
    assert_eq!((default.cut, default.limit), (None, 0));
    for text in ["cut=2,100;limit=2", "limit=2;cut=2,100"] {
        let both = parse(text);
        assert_eq!((both.cut, both.limit), (Some([2, 100]), 2));
    }
}
impl Plan {
    /// The ordinary cut pins candidate zero. A relay keeps the strongest
    /// other actor if the survivors all belong to one actor. A trim keeps
    /// at least the two leaders and the pin, at the original sample counts.
    /// Returns true to stop on a clear lead (scores run from -1 to 1).
    pub fn cut_moves(&self, alive: &mut Vec<usize>, sum: &[f64], keep: usize,
                     samples: usize, actor: impl Fn(usize) -> usize) -> bool {
        alive.sort_by(|&x, &y| sum[y].total_cmp(&sum[x]).then(x.cmp(&y)));
        let best = alive[0];
        let gap = |i: usize| (sum[best] - sum[i]) / samples as f64;
        let clear = self.settle && gap(alive[1]) > 0.012;
        let other = if self.relay {
            alive.iter().copied().find(|&i| actor(i) != actor(best))
        } else { None };
        if self.trim {
            let second = alive[1];
            alive.retain(|&i| i == 0 || i == second || gap(i) <= 0.012);
        }
        alive.truncate(keep);
        if !alive.contains(&0) {
            alive.pop();
            alive.push(0);
        }
        if let Some(i) = other {
            if alive.iter().all(|&j| actor(j) == actor(best)) {
                if let Some(j) = alive.iter_mut().rev().find(|&&mut j| j != 0 && j != best) {
                    *j = i;
                }
            }
        }
        clear
    }

    /// Seed and dice of simulation `n` of a decision; a mirrored pair shares its even draws; `seeds` holds one number for each simulation up to it.
    pub fn dice(&self, seeds: &[u64], n: usize) -> (u64, Option<Mode>) {
        let key = if self.mirror { seeds[n & !1] } else { seeds[n] };
        (key, self.keyed.then_some(Mode { key, mirror: self.mirror && n % 2 == 1, even: self.even, sample: (if self.mirror { n / 2 } else { n }) as u32, base: seeds[0], expect: self.expect, heads: self.heads }))
    }
}

thread_local! { static ON: std::cell::Cell<Option<Plan>> = const { std::cell::Cell::new(None) }; }
bot_sim::thread_number! { static NETWORK: u8 = 0; }
/// Read the installed decision plan without copying it in the leaf loop.
pub fn network() -> Network {
    match NETWORK.get() {
        0 => plan().network,
        1 => Network::Off,
        2 => Network::Alone,
        3 => Network::MeanOdds,
        _ => Network::MeanChance,
    }
}
pub fn set(p: Plan) { swap(Some(p)); }
/// Sets this thread's plan and returns the one it had.
pub fn swap(p: Option<Plan>) -> Option<Plan> {
    NETWORK.set(p.map_or(0, |p| p.network as u8 + 1));
    bot_sim::fall_risk::swap(p.map_or(0, |p| p.falls));
    bot_sim::direct::swap(p.map(|p| p.direct));
    bot_sim::direct::swap_heat_next(p.map(|p| p.heat_next));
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
    fn deep_is_a_plan_key_for_both_roles() {
        assert_eq!(parse("deep=32").deep, 32);
        assert_eq!(parse("deep=32;deep=0"), SHIPPED);
        let q = crate::queen_plan::parse(&format!("{};deep=2", crate::queen_plan::BUNDLE));
        assert_eq!(q.search.deep, 2);
        assert!(q.search.moves.is_some() && q.search.shots.is_some());
    }
    #[test]
    fn last_kill_setting_replaces_both_bits() {
        for level in 0..=2 {
            assert_eq!(parse(&format!("ams=1;killrolls=2;killrolls={level}")),
                       parse(&format!("ams=1;killrolls={level}")));
        }
    }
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
    fn duel_experiments_are_independent() {
        assert_eq!(parse("duel=0;small=0;final=0;swaphex=0;redice=0"), SHIPPED);
        assert_eq!(parse("small=2"), Plan { small: 2, ..SHIPPED });
        let p = parse("duel=2;final=1;swaphex=2;redice=1");
        assert_eq!(p, Plan { duel: 2, final_check: true, swap_hex: 2, redice: true, ..SHIPPED });
    }
    #[test]
    fn fixed_search_experiments() {
        assert_eq!(parse("flank=0;arcguard=0;brawl=0"), SHIPPED);
        assert_eq!(parse("flank=1"), Plan { flank: true, ..SHIPPED });
        assert_eq!(parse("arcguard=1"), Plan { arcguard: true, ..SHIPPED });
        assert_eq!(parse("brawl=1"), Plan { brawl: true, ..SHIPPED });
        assert_eq!(parse("draft=0;trim=0;settle=0;spread=0;relay=0"), SHIPPED);
        let mut alive = vec![0, 1, 2, 3, 4];
        let sum = [-0.2, 0.10, 0.06, 0.03, 0.02];
        assert!(parse("settle=1;relay=1").cut_moves(&mut alive, &sum, 3, 2, |i| i / 3));
        assert_eq!(alive, [1, 3, 0]);
        let mut alive = vec![0, 1, 2, 3, 4];
        assert!(!parse("trim=1;settle=1").cut_moves(&mut alive, &sum, 4, 4, |_| 0));
        assert_eq!(alive, [1, 2, 0]);
    }
    #[test]
    fn the_first_candidate_is_never_dropped() {
        let mut alive = vec![0, 1, 2, 3];
        drop_worst(&mut alive, &[0.0, 1.0, 3.0, 2.0], 2);
        assert_eq!(alive, vec![2, 0]);
    }
}
