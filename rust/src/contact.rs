// Looking for the enemy again. Council sees one round ahead: with nobody in sight every move scores about the same, and both
// sides can wait behind their hills for good. After QUIET_ROUNDS rounds without a hit or a shot of its own, while no Mek of the side
// sees an enemy, the search is offered one more move per Mek, the one that shortens its way to a hex with a shot, and near-ties go
// to the move that shortens such a way most. It never overrides a clear difference in score. Council's own since 0.1.3: BOT_CONTACT=0
// gives the Council of 0.1.2; Queen's plan has its own switch.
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
/// How much worse a move may score (a win is 1, a loss -1) and still count as a tie: a little more for each further quiet round.
fn margin(quiet: u32) -> f64 { (0.02 + 0.005 * f64::from(quiet.saturating_sub(QUIET_ROUNDS))).min(0.10) }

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

/// The rule applies: enough quiet rounds, and no Mek of `team` sees an enemy.
pub fn wanted(s: &PublicState, team: u8) -> bool {
    on() && QUIET.with(|q| q.get()) >= QUIET_ROUNDS && {
        let foes = foes(s, team);
        !foes.is_empty() && !s.mechs.iter().filter(|m| m.alive && m.team == team && m.walk_on == 0)
            .any(|m| foes.iter().any(|&j| bot_sim::los::combat_los(&s.board, m, &s.mechs[j]).has_los))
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
            me.pos = Coord::new(x, y);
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
            if d > cost[i] { continue; }
            // The step is made from `from` into `into`, against the direction of the search.
            let into = Coord::new((i % b.width as usize) as i16, (i / b.width as usize) as i16);
            let h = b.get(into);
            if h.pit { continue; }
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
pub struct Way { cost: Vec<u32>, width: usize, here: u32 }
impl Way {
    pub fn new(sights: &Sights, s: &PublicState, i: usize) -> Self {
        let (cost, width) = (sights.ways(&s.board, &s.mechs[i]), s.board.width as usize);
        let p = s.mechs[i].pos;
        // The ways are those of a Mek on its feet: one that lies down, in water perhaps out of sight, has standing up before it.
        Self { here: cost[p.y as usize * width + p.x as usize].saturating_add(u32::from(s.mechs[i].prone)), cost, width }
    }
    /// How much shorter the way is after the move; None without a way.
    pub fn gain(&self, m: &MoveCandidate) -> Option<i64> {
        let there = self.cost[m.dest.y as usize * self.width + m.dest.x as usize];
        (there != u32::MAX).then(|| i64::from(self.here.min(999)) - i64::from(there) - i64::from(m.end_prone))
    }
    pub fn best<'a>(&self, legal: &'a [MoveCandidate]) -> Option<&'a MoveCandidate> {
        legal.iter().filter(|m| !m.end_prone && m.boost == 0 && m.run_path.attack().is_none() && self.gain(m).is_some_and(|g| g > 0))
            .max_by_key(|m| (self.gain(m), -i32::from(m.heat), -i32::from(m.mp_spent)))
    }
}

/// The near-tie with the largest gain, else the search's pick. Two moves are compared on the playouts with the same dice.
pub fn settle(pick: usize, trace: &[(usize, u64, u64)], gains: &[Option<i64>]) -> usize {
    let own: std::collections::HashMap<u64, f64> = trace.iter().filter(|t| t.0 == pick).map(|t| (t.1, f64::from_bits(t.2))).collect();
    let most = margin(QUIET.with(|q| q.get()));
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
