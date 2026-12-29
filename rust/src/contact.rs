// Looking for the enemy again. Council sees one round ahead: with nobody in sight every move scores about the same, and both
// sides can wait behind their hills for good. After QUIET_ROUNDS rounds without a hit or a shot of its own, while no Mek of the side
// sees an enemy, the search is offered one more move per Mek, the one that shortens its way to a hex with a shot, and near-ties go
// to the move that shortens such a way most. It never overrides a clear difference in score. Council's own since 0.1.3: BOT_CONTACT=0
// gives the Council of 0.1.2; Queen's plan has its own switch.
// Parts of a search plan change it, each off by default (`search_plan::Plan`: shot, turn, hole, press, out, quiet, prone, group).
use super::*;

thread_local! {
    static ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static QUIET: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
pub fn set_on(v: bool) { ON.with(|x| x.set(Some(v))); }
/// Sets this thread's switch and returns what it was.
pub fn swap(v: Option<bool>) -> Option<bool> { ON.with(|x| x.replace(v)) }
pub fn on() -> bool {
    static E: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ON.with(|x| x.get()).unwrap_or_else(|| *E.get_or_init(|| env_u32("BOT_CONTACT", 1) == 1))
}
pub fn set_quiet(v: u32) { QUIET.with(|x| x.set(v)); }
pub fn quiet() -> u32 { QUIET.with(|x| x.get()) }

const QUIET_ROUNDS: u32 = 6;
/// How often the rule and each part acted, for the simulator league's count (SIM_FIRED): decisions with the rule applied; picks it changed;
/// applied only because of `shot`; applied before the sixth quiet round (`quiet`); approaches that only `turn` counts as one; decisions with a
/// candidate dropped by `hole`; picks that only the larger margin of `press` allowed; candidates added by `prone`; decisions with an approach
/// played out as a group.
pub static FIRED: [std::sync::atomic::AtomicU32; 9] = [const { std::sync::atomic::AtomicU32::new(0) }; 9];
pub fn fired(what: usize) { FIRED[what].fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
fn part() -> search_plan::Plan { search_plan::plan() }
fn quiet_rounds() -> u32 { match part().quiet { 0 => QUIET_ROUNDS, n => n } }
/// A side leads from this mean score of its chosen move (a win is 1, a loss -1): about 60 chances in 100.
const LEAD: f64 = 0.2;
/// How much worse a move may score (a win is 1, a loss -1) and still count as a tie: a little more for each further quiet round.
/// With `press` the side that leads pays more, and up to half a game; with `out` too, both sides do.
fn margin(quiet: u32, leads: bool) -> f64 {
    let over = f64::from(quiet.saturating_sub(quiet_rounds()));
    if (leads || part().out) && part().press > 0 { (0.02 + 0.005 * f64::from(1 + part().press) * over).min(0.5) } else { (0.02 + 0.005 * over).min(0.10) }
}

/// Rounds in a row in which no unit lost armor or structure and the side fired no ammunition, from what a request holds: the
/// round and the units.
#[derive(Clone, Default)]
pub struct Counter { round: i32, loud: i32, mark: Vec<u32> }
impl Counter {
    pub fn note(&mut self, round: i32, mechs: &[Mech], team: u8) -> u32 {
        let mark: Vec<u32> = mechs.iter().map(|m| {
            let body = if m.alive { m.total_armor() + m.total_internal() } else { 0 };
            let shots = if m.team == team { m.ammo[..m.num_ammo as usize].iter().map(|a| u32::from(a.shots)).sum() } else { 0 };
            body * 65536 + shots
        }).collect();
        if self.mark.len() != mark.len() || round < self.round {
            *self = Self { round, loud: round - 1, mark };
            return 0;
        }
        if mark != self.mark { self.loud = if round == self.round { round } else { round - 1 }; }
        (self.round, self.mark) = (round, mark);
        (round - 1 - self.loud).max(0) as u32
    }
}

fn foes(s: &PublicState, team: u8) -> Vec<usize> { (0..s.mechs.len()).filter(|&j| s.mechs[j].alive && s.mechs[j].team != team && s.mechs[j].walk_on == 0).collect() }

/// A shot worth staying for: some weapon hits on 10 or less.
const SHOT: f32 = 0.16;
/// The rule applies: enough quiet rounds, and no Mek of `team` sees an enemy; with `shot`, none has a shot at one.
pub fn wanted(s: &PublicState, team: u8) -> bool {
    on() && QUIET.with(|q| q.get()) >= quiet_rounds() && {
        let foes = foes(s, team);
        !foes.is_empty() && !s.mechs.iter().enumerate().filter(|(_, m)| m.alive && m.team == team && m.walk_on == 0)
            .any(|(i, m)| foes.iter().any(|&j| if part().shot { volley(&s.board, &s.mechs, i, j).1 > SHOT } else { bot_sim::los::combat_los(&s.board, m, &s.mechs[j]).has_los }))
    }
}
/// For the count of FIRED, after `wanted` said yes: which parts it took.
pub fn note_wanted(s: &PublicState, team: u8) {
    fired(0);
    if QUIET.with(|q| q.get()) < QUIET_ROUNDS { fired(3); }
    if part().shot && s.mechs.iter().filter(|m| m.alive && m.team == team && m.walk_on == 0)
        .any(|m| foes(s, team).iter().any(|&j| bot_sim::los::combat_los(&s.board, m, &s.mechs[j]).has_los)) { fired(2); }
}

/// `prone`: for each prone Mek that may move, staying down as it lies and standing up where it lies are candidates. The menu takes one
/// move for each hex and facing, so it holds only one of the two.
pub fn prone_choices(v: &PublicState, joint: bool, candidates: &mut Vec<(usize, MoveCandidate)>) {
    for i in council_move::offer_actors(v, joint) {
        let m = &v.mechs[i];
        if !m.prone { continue; }
        let mut u = v.clone();
        if joint { u.set_actor(i); }
        let legal = u.legal();
        let here = |c: &&MoveCandidate| c.dest == m.pos && c.facing == m.facing && c.boost == 0 && c.run_path.attack().is_none();
        let down = legal.iter().filter(here).filter(|c| c.end_prone && !c.attempt_stand).min_by_key(|c| c.mp_spent);
        let up = legal.iter().filter(here).filter(|c| !c.end_prone).min_by_key(|c| (c.mp_spent, c.heat));
        for c in [down, up].into_iter().flatten() {
            if !candidates.iter().any(|x| x.0 == i && x.1 == *c) { candidates.push((i, *c)); fired(7); }
        }
    }
}

/// `hole`: drops the moves that end where the mover has no way to a shot while it has one now (a pit, a basin, water below a cliff).
/// Nothing is dropped if nothing else would be left.
pub fn no_holes(s: &PublicState, team: u8, candidates: &mut Vec<(usize, MoveCandidate)>) {
    if !on() || foes(s, team).is_empty() { return; }
    let sights = Sights::new(s, team);
    let mut ways: Vec<(usize, Way)> = vec![];
    let keep: Vec<bool> = candidates.iter().map(|&(i, m)| {
        if !ways.iter().any(|w| w.0 == i) { ways.push((i, Way::new(&sights, s, i))); }
        let way = &ways.iter().find(|w| w.0 == i).unwrap().1;
        way.here == u32::MAX || way.gain(&m).is_some()
    }).collect();
    if keep.contains(&true) && keep.contains(&false) {
        fired(5);
        let mut k = keep.iter();
        candidates.retain(|_| *k.next().unwrap());
    }
}

/// For each hex, the enemies that a standing Mek there would see, by distance (99: none).
pub struct Sights(Vec<i32>);
impl Sights {
    pub fn new(s: &PublicState, team: u8) -> Self {
        let b = &s.board;
        let foes = foes(s, team);
        let mut me = *s.mechs.iter().find(|m| m.alive && m.team == team).expect("a living Mek");
        me.prone = false;
        let mut near = vec![99; b.width as usize * b.height as usize];
        for y in 0..b.height { for x in 0..b.width {
            if x % 16 == 0 && ponder::cancelled() { return Self(near); }
            let c = Coord::new(x, y);
            // The place it would have in that hex, not the one it has now: `me` is a copy of a unit that may stand on a roof.
            if b.has_bld() { bot_sim::bldhit6::put(&mut me, (c, bot_sim::bldfall6::start_stand(b, c, false))); } else { me.pos = c; }
            let deep = |c: Coord| b.get(c).water >= 2;
            near[y as usize * b.width as usize + x as usize] = foes.iter().map(|&j| &s.mechs[j])
                .filter(|e| e.pos != me.pos && deep(e.pos) == deep(me.pos) && bot_sim::los::combat_los(b, &me, e).has_los)
                .map(|e| me.pos.distance(e.pos) as i32).min().unwrap_or(99);
        } }
        Self(near)
    }

    /// Cost of the way from every hex to the nearest one with a shot for `m`; u32::MAX without a way.
    pub fn ways(&self, b: &Board, m: &Mech) -> Vec<u32> {
        let reach = (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)).map(|w| m.weapons[w].wtype.spec().med_range).max().unwrap_or(1).max(1);
        let at = |c: Coord| c.y as usize * b.width as usize + c.x as usize;
        let mut cost: Vec<u32> = self.0.iter().map(|&d| if d <= reach { 0 } else { u32::MAX }).collect();
        let mut heap: std::collections::BinaryHeap<_> = (0..cost.len()).filter(|&i| cost[i] == 0).map(|i| std::cmp::Reverse((0u32, i))).collect();
        let floor = |c: Coord| { let h = b.get(c); i32::from(h.elevation) - i32::from(h.water) };
        let jump = i32::from(m.active_jump_jets);
        while let Some(std::cmp::Reverse((d, i))) = heap.pop() {
            if ponder::cancelled() { break; }
            if d > cost[i] { continue; }
            // The step is made from `from` into `into`, against the direction of the search.
            let into = Coord::new((i % b.width as usize) as i16, (i / b.width as usize) as i16);
            let h = b.get(into);
            if h.pit || h.impassable { continue; }
            for side in 0..6u8 {
                let from = into.neighbor(side);
                if !b.in_bounds(from) { continue; }
                let climb = floor(into) - floor(from);
                let step = if climb.abs() <= 2 {
                    1 + climb.unsigned_abs() + u32::from(h.woods) + h.rough_mp(false) as u32 + match h.water { 0 => 0, 1 => 1, _ => 3 } + 6 * u32::from(h.magma)
                } else if climb <= jump && jump > 0 && b.get(from).water < 2 { 3 } else { continue };
                let k = at(from);
                if d + step < cost[k] { cost[k] = d + step; heap.push(std::cmp::Reverse((d + step, k))); }
            }
        }
        cost
    }
}

/// What the ways make of the moves of one Mek.
pub struct Way { cost: Vec<u32>, width: usize, height: usize, here: u32, pos: Coord, facing: u8, prone: bool }
impl Way {
    pub fn new(sights: &Sights, s: &PublicState, i: usize) -> Self {
        let (cost, width) = (sights.ways(&s.board, &s.mechs[i]), s.board.width as usize);
        let p = s.mechs[i].pos;
        Self { here: cost[p.y as usize * width + p.x as usize], cost, width, height: s.board.height as usize, pos: p, facing: s.mechs[i].facing, prone: s.mechs[i].prone }
    }
    fn at(&self, c: Coord) -> u32 {
        if c.x < 0 || c.y < 0 || c.x as usize >= self.width || c.y as usize >= self.height { u32::MAX } else { self.cost[c.y as usize * self.width + c.x as usize] }
    }
    /// The move does not shorten the way in steps: an approach only as `turn` counts.
    pub fn only_turns(&self, m: &MoveCandidate) -> bool { self.at(m.dest) >= self.here }
    /// The hex ahead is nearer to a shot.
    fn faces(&self, c: Coord, facing: u8) -> bool { self.at(c.neighbor(facing)) < self.at(c) }
    /// How much shorter the way is after the move; None without a way. With `turn` in half steps, and facing down the way is one of them,
    /// as is being on its feet: a Mek too slow to stand or turn and step in one round stands or turns first.
    pub fn gain(&self, m: &MoveCandidate) -> Option<i64> {
        let there = self.at(m.dest);
        if there == u32::MAX { return None; }
        let steps = i64::from(self.here.min(999)) - i64::from(there);
        if !part().turn {
            // The released distance charges one step for having to stand.
            let here = self.here.saturating_add(u32::from(self.prone));
            return Some(i64::from(here.min(999)) - i64::from(there) - i64::from(m.end_prone));
        }
        Some(2 * steps + i64::from(self.faces(m.dest, m.facing)) - i64::from(self.faces(self.pos, self.facing)) + i64::from(self.prone && !m.end_prone))
    }
    pub fn best<'a>(&self, legal: &'a [MoveCandidate]) -> Option<&'a MoveCandidate> {
        legal.iter().filter(|m| !m.end_prone && m.boost == 0 && m.run_path.attack().is_none() && self.gain(m).is_some_and(|g| g > 0))
            .max_by_key(|m| (self.gain(m), -i32::from(m.heat), -i32::from(m.mp_spent)))
    }
}

/// For reading a stalled game (the simulator league's SIM_PROBE): what the rule sees for `team`, one line for each of its Meks that may still move.
#[allow(dead_code)]
pub fn explain(s: &PublicState, team: u8) -> String {
    let quiet = QUIET.with(|q| q.get());
    let foes = foes(s, team);
    let mut out = format!("quiet {quiet} wanted {} foes {foes:?}\n", wanted(s, team));
    if foes.is_empty() { return out; }
    let sights = Sights::new(s, team);
    for i in s.eligible() {
        let m = &s.mechs[i];
        let mut u = s.clone();
        if !u.mechs[u.actor()].mid_move() { u.set_actor(i); }
        let (way, legal) = (Way::new(&sights, s, i), u.legal());
        let seen: Vec<String> = foes.iter().map(|&j| format!("{j}:{}{}", m.pos.distance(s.mechs[j].pos),
            if bot_sim::los::combat_los(&s.board, m, &s.mechs[j]).has_los { "sees" } else { "hidden" })).collect();
        let stands = legal.iter().filter(|c| !c.end_prone).count();
        out += &format!("  unit {i} ({},{}) prone {} moves {} not ending prone {stands} | {seen:?} | hexes with a shot {} | way {} | best {}\n", m.pos.x, m.pos.y, m.prone, legal.len(),
            way.cost.iter().filter(|&&c| c == 0).count(), if way.here == u32::MAX { "none".to_string() } else { way.here.to_string() },
            way.best(&legal).map_or("none".to_string(), |c| format!("{} gain {}", c.key(), way.gain(c).unwrap_or(0))));
        let mut zero: Vec<(i32, i16, i16)> = (0..way.cost.len()).filter(|&k| way.cost[k] == 0)
            .map(|k| { let c = Coord::new((k % way.width) as i16, (k / way.width) as i16); (m.pos.distance(c) as i32, c.x, c.y) }).collect();
        zero.sort();
        zero.truncate(6);
        let around: Vec<String> = (0..6u8).map(|d| m.pos.neighbor(d)).filter(|&c| s.board.in_bounds(c))
            .map(|c| { let h = s.board.get(c); format!("({},{}) level {} water {} cost {}", c.x, c.y, h.elevation, h.water, way.cost[c.y as usize * way.width + c.x as usize] as i32) }).collect();
        out += &format!("      nearest hexes with a shot (distance, x, y) {zero:?} | neighbours {around:?}\n");
    }
    out
}

/// The near-tie with the largest gain, else the search's pick. Two moves are compared on the playouts with the same dice.
pub fn settle(pick: usize, trace: &[(usize, u64, u64)], gains: &[Option<i64>]) -> usize {
    let own: std::collections::HashMap<u64, f64> = trace.iter().filter(|t| t.0 == pick).map(|t| (t.1, f64::from_bits(t.2))).collect();
    let (sum, n) = trace.iter().filter(|t| t.0 == pick).fold((0.0, 0u32), |x, t| (x.0 + f64::from_bits(t.2), x.1 + 1));
    let most = margin(QUIET.with(|q| q.get()), n > 0 && sum / f64::from(n) > LEAD);
    let before = margin(QUIET.with(|q| q.get()), false);
    let mut best = (gains[pick].unwrap_or(0), 0.0, pick);
    for (i, gain) in gains.iter().enumerate() {
        let Some(gain) = *gain else { continue };
        let (mut n, mut worse) = (0, 0.0);
        for t in trace.iter().filter(|t| t.0 == i) {
            if let Some(v) = own.get(&t.1) { n += 1; worse += v - f64::from_bits(t.2); }
        }
        if n == 0 { continue; }
        worse /= f64::from(n);
        if i != pick && worse <= most && (gain > best.0 || gain == best.0 && best.2 != pick && worse < best.1) { best = (gain, worse, i); }
    }
    if best.2 != pick { fired(1); }
    if best.2 != pick && best.1 > before { fired(6); }
    best.2
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_clear_difference_is_never_overridden() {
        let t = |i, seed, v: f64| (i, seed, v.to_bits());
        set_quiet(6);
        let trace = [t(0, 1, 0.5), t(0, 2, 0.3), t(1, 1, 0.5), t(2, 1, 0.1), t(2, 2, 0.1)];
        assert_eq!(settle(0, &trace, &[Some(0), Some(4), Some(9)]), 1);
        assert_eq!(settle(0, &trace, &[Some(0), None, Some(9)]), 0);
        assert_eq!(settle(0, &trace, &[Some(5), Some(4), Some(9)]), 0);
    }
    /// A unit that begins inside a building sees from every other hex what it sees on a plain board.
    #[test]
    fn the_sights_of_a_hex_do_not_depend_on_where_the_unit_stands_now() {
        use bot_sim::{bld6::{HEAVY, INSIDE}, x6::Bld};
        let sights = |built: bool| {
            let mut board = Board::new_flat(8, 8);
            let (mut me, mut foe) = (Mech::from_template(1, 0, 0), Mech::from_template(2, 1, 0));
            (me.pos, foe.pos) = (Coord::new(0, 0), Coord::new(6, 6));
            if built {
                *board.bld_mut(me.pos) = Bld { class: HEAVY, levels: 3, ..Default::default() };
                me.x6_mut().stand = INSIDE;
            }
            Sights::new(&PublicState { board, mechs: vec![me, foe], order: vec![], focus: [None; 2] }, 0).0
        };
        // The corner hex itself lies on no line between the others.
        assert_eq!(sights(true)[1..], sights(false)[1..]);
    }
    /// MegaMek game of 25 December 2026: a Hoplite lay in water beside two enemies for 139 rounds, out of sight, and no move counted as shorter.
    #[test]
    fn a_mek_that_lies_in_water_beside_an_enemy_is_led_to_its_feet() {
        let mut board = Board::new_flat(8, 8);
        board.get_mut(Coord::new(3, 3)).water = 1;
        let mut mechs = vec![Mech::from_template(1, 0, 0), Mech::from_template(2, 1, 0)];
        (mechs[0].pos, mechs[1].pos) = (Coord::new(3, 3), Coord::new(3, 5));
        mechs[0].prone = true;
        let mut s = PublicState { board, mechs, order: vec![0, 1], focus: [None; 2] };
        set_on(true);
        set_quiet(QUIET_ROUNDS);
        assert!(wanted(&s, 0));
        let way = |s: &PublicState| Way::new(&Sights::new(s, 0), s, 0);
        let legal = s.legal();
        let best = way(&s).best(&legal).expect("a way to a shot");
        assert!(best.attempt_stand && !best.end_prone && way(&s).gain(best) == Some(1), "{best:?}");
        assert!(legal.iter().filter(|m| m.end_prone && m.dest == s.mechs[0].pos).all(|m| way(&s).gain(m) == Some(0)));
        s.mechs[0].prone = false; // on its feet it has its shot, and no move is shorter
        assert!(!wanted(&s, 0) && way(&s).best(&s.legal()).is_none());
    }
    #[test]
    fn the_side_that_leads_pays_more_only_with_press() {
        assert_eq!((margin(6, true), margin(26, true), margin(200, false)), (0.02, 0.10, 0.10));
        search_plan::set(search_plan::parse("press=1"));
        assert_eq!((margin(6, true), margin(200, false)), (0.02, 0.10));
        assert!((margin(26, true) - 0.22).abs() < 1e-9 && margin(200, true) == 0.5);
        search_plan::set(search_plan::parse("press=1;out=1"));
        assert!((margin(26, false) - 0.22).abs() < 1e-9);
        search_plan::set(search_plan::parse("quiet=3"));
        assert_eq!((quiet_rounds(), margin(3, true)), (3, 0.02));
        search_plan::set(search_plan::SHIPPED);
        assert_eq!(quiet_rounds(), 6);
    }
    #[test]
    fn quiet_rounds_are_counted_from_the_last_hit_or_shot() {
        let mut m = Mech::from_template(1, 0, 0);
        let mut c = Counter::default();
        assert_eq!(c.note(1, &[m], 0), 0);
        assert_eq!(c.note(3, &[m], 0), 2);
        m.armor[1] -= 1;
        assert_eq!(c.note(4, &[m], 0), 0);
        assert_eq!(c.note(4, &[m], 0), 0);
        assert_eq!(c.note(6, &[m], 0), 2);
        assert_eq!(c.note(1, &[m], 0), 0);
    }
}
