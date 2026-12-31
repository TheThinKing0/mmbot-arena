//! Legal moves: walk, run, jump, prone, stand, stay.

use crate::hex::{opposite_facing, rotate_facing, Board, Coord, Hex};
use crate::mech::{Mech, MoveMode};

/// Two bits per MP, up to 40 MP. Each action is stored at its starting MP; extra terrain MP stay zero. A stand takes
/// two MP, so its four bits hold the chosen facing.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
// Bit k of the second field: the step at MP k is backward. Third field: a declared charge or DFA as kind << 6 |
// (target index + 1), or 0. The last two are 0 on a board without structures. Fifth: bit 7 a careful entry (Core p.133), bit k
// below it: the path goes under the k-th bridge it meets, not over its deck. Sixth: bit k: the k-th forced entry of the path fails
// on purpose (p.133).
// The three bytes in the original path's padding store two extra turn bits per MP: all seven admitted tripods run at most 11 MP.
pub struct RunPath(u128, u64, u8, [u8; 3], u8, u16);

/// Prints the last fields only where one is set.
impl std::fmt::Debug for RunPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self(a, b, c, _, marks, fails) = self;
        let mut d = f.debug_tuple("RunPath");
        d.field(a).field(b).field(c);
        if self.wide() != 0 {
            d.field(&self.wide());
        }
        if (*marks, *fails) != (0, 0) {
            d.field(marks).field(fails);
        }
        d.finish()
    }
}

const CAREFUL: u8 = 1 << 7;

impl RunPath {
    pub const MAX_MP: u8 = 40;
    /// Bridges and forced entries of one path that the marks can name. An entry costs 2 MP, so no path has more.
    pub(crate) const MAX_BRIDGES: usize = 7;
    pub(crate) const MAX_ENTRIES: usize = u16::BITS as usize;

    /// A careful entry into a building (Core p.133).
    #[inline]
    pub fn careful(self) -> bool {
        self.4 & CAREFUL != 0
    }

    pub fn with_care(self) -> Self {
        Self(self.0, self.1, self.2, self.3, self.4 | CAREFUL, self.5)
    }

    /// Bit k: under the k-th bridge the path meets.
    #[inline]
    pub fn under(self) -> u8 {
        self.4 & !CAREFUL
    }

    pub fn with_under(self, bridges: u8) -> Self {
        Self(self.0, self.1, self.2, self.3, self.4 & CAREFUL | bridges & !CAREFUL, self.5)
    }

    /// Bit k: the k-th forced entry of the path fails on purpose.
    #[inline]
    pub fn fails(self) -> u16 {
        self.5
    }

    pub fn with_fails(self, entries: u16) -> Self {
        Self(self.0, self.1, self.2, self.3, self.4, entries)
    }

    /// The marks for `MoveCandidate::key`: `,c` careful, `,n<bridges>`, `,f<entries>`.
    fn marks_key(self) -> String {
        let mut k = String::new();
        if self.careful() {
            k.push_str(",c");
        }
        if self.under() != 0 {
            k.push_str(&format!(",n{:x}", self.under()));
        }
        if self.5 != 0 {
            k.push_str(&format!(",f{:x}", self.5));
        }
        k
    }

    /// The same action and direction fields used by the live route encoder.
    pub fn fields(self) -> (u128, u64) {
        (self.0, self.1)
    }

    pub(crate) fn start(standing_up: bool, facing: u8) -> Self {
        Self(if standing_up { u128::from(facing) } else { 0 }, 0, 0, [0; 3], 0, 0)
    }

    fn append(self, mp: usize, action: u128) -> Self {
        assert!(mp < Self::MAX_MP as usize, "run path exceeds search budget");
        Self(self.0 | (action << (2 * mp)), self.1, self.2, self.3, self.4, self.5)
    }

    pub(crate) fn turn(self, mp: usize, delta: i8) -> Self {
        let mut p=self.append(mp, if delta < 0 { 2 } else { 3 });
        if delta.unsigned_abs()>1 {
            p.3[mp/4] |= (delta.unsigned_abs()-1) << (mp%4*2);
        }
        p
    }

    fn wide(self) -> u32 {
        u32::from_le_bytes([self.3[0],self.3[1],self.3[2],0])
    }

    pub fn turn_size(self,mp:u32)->i8 {
        if mp>=12 {1} else {1+((self.wide()>>(mp*2))&3) as i8}
    }

    pub(crate) fn forward(self, mp: usize) -> Self {
        self.append(mp, 1)
    }

    pub(crate) fn backward(self, mp: usize) -> Self {
        let mut path = self.forward(mp);
        path.1 |= 1u64 << mp;
        path
    }

    /// A lateral shift (Core p.238), to the left or right, forward or backward.
    /// It takes the bits of a turn; the second field marks it at `mp`, and a backward one at `mp + 1` too, where no action can stand.
    pub(crate) fn shift(self, mp: usize, left: bool, backward: bool) -> Self {
        let mut path = self.turn(mp, if left { -1 } else { 1 });
        path.1 |= if backward { 3 << mp } else { 1 << mp };
        path
    }

    fn is_shift(self, mp: u32) -> bool {
        self.1 >> mp & 1 != 0 && self.0 >> (2 * mp + 1) & 1 != 0
    }

    /// The hex that the shift at MP `mp` enters from `pos`.
    #[inline(never)]
    fn shifted(self, pos: Coord, facing: u8, mp: u32) -> Coord {
        let side = if self.1 >> (mp + 1) & 1 != 0 { 2 } else { 1 };
        pos.neighbor(rotate_facing(facing, if self.0 >> (2 * mp) & 1 == 0 { -side } else { side }))
    }

    /// The places of the extra bits set.
    fn marks(self) -> impl Iterator<Item = u32> {
        let mut left = self.1;
        std::iter::from_fn(move || {
            let mp = left.trailing_zeros();
            left &= left.wrapping_sub(1);
            (mp < u64::BITS).then_some(mp)
        })
    }

    fn shifts(self) -> impl Iterator<Item = u32> {
        self.marks().filter(move |&mp| self.is_shift(mp))
    }

    pub(crate) fn segment(self, count: u8, backward: bool) -> u8 {
        if count == 0 { return 1; }
        // Most recent step (01), skipping turns and unused terrain MP.
        let moved = self.0 & !(self.0 >> 1) & u128::MAX / 3;
        let shift = self.shifts().last();
        debug_assert!(moved != 0 || shift.is_some());
        let straight = 127u32.checked_sub(moved.leading_zeros()).map(|bit| bit / 2);
        // The bit that tells the direction: the step's own, or the one after a shift's.
        let last = if shift > straight { shift.map_or(0, |mp| mp + 1) } else { straight.unwrap_or(0) };
        if (self.1 & (1u64 << last) != 0) == backward { count + 1 } else { 1 }
    }

    /// The charge (1) or DFA (2) this move declares, with the target's index.
    #[inline]
    pub fn attack(self) -> Option<(u8, usize)> {
        (self.2 != 0).then(|| (self.2 >> 6, usize::from(self.2 & 63) - 1))
    }

    /// This path with a charge or DFA at its end.
    pub(crate) fn with_attack(self, kind: u8, target: usize) -> Self {
        debug_assert!(target < 63 && (1..=2).contains(&kind));
        Self(self.0, self.1, (kind << 6) | (target as u8 + 1), self.3, self.4, self.5)
    }

    /// The facing at the end of the path from `facing`.
    pub(crate) fn end_facing(self, mut facing: u8) -> u8 {
        let mut bits = self.0;
        for mp in self.shifts() {
            bits &= !(3 << (2 * mp));
        }
        let mut mp=0;
        while bits != 0 {
            let n=self.turn_size(mp);
            mp+=1;
            match bits & 3 {
                2 => facing = rotate_facing(facing, -n),
                3 => facing = rotate_facing(facing, n),
                _ => {}
            }
            bits >>= 2;
        }
        facing
    }
    /// True if any step of the path is backward.
    #[inline]
    pub fn has_backward(self) -> bool {
        self.marks().any(|mp| !self.is_shift(mp))
    }

    /// The changes of facing, each once, after its last hexside: (hex, facing after it, MP spent). The facing chosen on
    /// standing up is none.
    pub(crate) fn turns(self, mut pos: Coord, facing: u8, standing_up: bool) -> impl Iterator<Item = (Coord, u8, u8)> {
        let (mut left, mut facing) = self.actions(facing, standing_up);
        let mut turned = None; // the MP of the last action, if it was a turn
        std::iter::from_fn(move || {
            while let Some((action, mp)) = left.peek() {
                // A marked turn is a shift.
                let shift = action >= 2 && self.1 >> mp & 1 != 0;
                if let Some(last) = turned {
                    if action < 2 || shift || mp != last + 1 {
                        turned = None;
                        return Some((pos, facing, last + 1));
                    }
                }
                left.pass(mp);
                if action == 1 {
                    pos = pos.neighbor(if self.1 >> mp & 1 != 0 { opposite_facing(facing) } else { facing });
                } else if shift {
                    pos = self.shifted(pos, facing, u32::from(mp));
                } else {
                    facing = rotate_facing(facing, self.turn_size(mp.into()) * if action == 2 { -1 } else { 1 });
                    turned = Some(mp);
                }
            }
            turned.take().map(|last| (pos, facing, last + 1))
        })
    }

    /// Entered hex and facing, once per step, in execution order.
    pub fn entries(self, pos: Coord, facing: u8, standing_up: bool) -> impl Iterator<Item = (Coord, u8)> {
        self.steps(pos, facing, standing_up).map(|(p, f, _, _)| (p, f))
    }

    pub(crate) fn steps(self, mut pos: Coord, facing: u8, standing_up: bool)
        -> impl Iterator<Item = (Coord, u8, bool, u8)> {
        let (mut left, mut facing) = self.actions(facing, standing_up);
        std::iter::from_fn(move || {
            while let Some((action, before)) = left.peek() {
                left.pass(before);
                let marked = self.1 >> before & 1 != 0;
                if action == 1 {
                    pos = pos.neighbor(if marked { opposite_facing(facing) } else { facing });
                    return Some((pos, facing, marked, before));
                }
                if marked {
                    pos = self.shifted(pos, facing, u32::from(before));
                    return Some((pos, facing, self.1 >> (before + 1) & 1 != 0, before + 1));
                }
                let n = self.turn_size(before.into());
                facing = rotate_facing(facing, if action == 2 { -n } else { n });
            }
            None
        })
    }

    /// The actions of the path and the facing it starts with.
    #[inline]
    fn actions(self, facing: u8, standing_up: bool) -> (Actions, u8) {
        let (low, high) = (self.0 as u64, (self.0 >> 64) as u64);
        if standing_up { (Actions { low: low & !15, high }, (low & 15) as u8) } else { (Actions { low, high }, facing) }
    }
}

/// The actions of a path that are still to come, two bits per MP in two words: almost every path ends in the first. MP without
/// an action are passed over.
#[derive(Clone, Copy)]
struct Actions {
    low: u64,
    high: u64,
}

impl Actions {
    /// The next action and its MP.
    #[inline(always)]
    fn peek(&self) -> Option<(u8, u8)> {
        let (word, base) = if self.low != 0 { (self.low, 0) } else if self.high != 0 { (self.high, 32) } else { return None };
        let k = word.trailing_zeros() & !1;
        Some(((word >> k & 3) as u8, base + (k / 2) as u8))
    }

    /// Takes the action at `mp`.
    #[inline(always)]
    fn pass(&mut self, mp: u8) {
        if mp < 32 { self.low &= !(3 << (2 * mp)) } else { self.high &= !(3 << (2 * mp - 64)) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MoveCandidate {
    pub dest: Coord,
    pub facing: u8,
    pub mode: MoveMode,
    pub hexes_moved: u8,
    pub mp_spent: u8,
    pub heat: u8,
    pub attempt_stand: bool,
    pub end_prone: bool,
    /// True if the move entered a water hex or landed in one.
    pub entered_water: bool,
    /// Ordered ground actions, including turns before a water entry.
    pub run_path: RunPath,
    /// Devices activated for this run (Core p.204): `boosters::MASC`, `SUPERCHARGER` or both.
    pub boost: u8,
    /// New equipment, by `x6()` and `x6_mut()`: see x6.rs.
    pub x6: crate::x6::MoveX6,
}
crate::x6::debug_x6!(MoveCandidate {
    dest, facing, mode, hexes_moved, mp_spent, heat, attempt_stand, end_prone, entered_water, run_path, boost,
});

impl MoveCandidate {
    // A jump has no ground actions. Reuse their word for the chosen path
    // instead of enlarging every ground candidate (Core pp.51, 132).
    pub fn jump_route(&self) -> u32 {
        if self.mode == MoveMode::Jump { self.run_path.0 as u32 } else { 0 }
    }

    pub(crate) fn set_jump_route(&mut self, path: u32) {
        debug_assert_eq!(self.mode, MoveMode::Jump);
        self.run_path.0 = u128::from(path);
    }

    /// Target movement modifier for a mode and hexes moved.
    #[inline]
    pub const fn tmm_for(mode: MoveMode, hexes_moved: u8) -> i32 {
        let base = match hexes_moved {
            0..=2 => 0,
            3..=4 => 1,
            5..=6 => 2,
            7..=9 => 3,
            10..=17 => 4,
            _ => 5,
        };
        if matches!(mode, MoveMode::Jump) {
            base + 1
        } else {
            base
        }
    }

    /// The move named by its content, for traces: end hex, facing, mode, hexes, MP, heat, stand, prone, boosters and
    /// path.
    pub fn key(&self) -> String {
        let RunPath(mut a, b, c, ..) = self.run_path;
        let wide=self.run_path.wide();
        let mut extra=if wide==0 {String::new()} else {format!(".v1-{wide:x}")};
        extra.push_str(&self.x6().key());
        if self.jump_route() != 0 {
            extra.push_str(&format!(",j1.{a:x}"));
            a = 0;
        }
        format!("{},{},{},{},{},{},{},{},{},{},{:x}.{:x}.{}", self.dest.x, self.dest.y, self.facing, self.mode as u8,
            self.hexes_moved, self.mp_spent, self.heat, u8::from(self.attempt_stand), u8::from(self.end_prone),
            self.boost, a, b, c) + &extra + &self.run_path.marks_key()
    }

    /// Ends as `other` does, for a search that takes one move per end. A boosted run may fail, so it is another choice; so is the
    /// roof of a building beside its inside, or a deck beside the ground under it.
    pub fn same_end(&self, other: &Self) -> bool {
        self.dest == other.dest && self.facing == other.facing && (self.boost != 0) == (other.boost != 0)
            // Core pp.78, 194, 196. The same approach can end in three different charges.
            && self.x6().charge_weapon == other.x6().charge_weapon
            && self.x6().stand == other.x6().stand
            && self.jump_route() == other.jump_route()
    }

    /// Target movement modifier this move earns.
    #[inline]
    pub fn tmm(&self) -> i32 {
        Self::tmm_for(self.mode, self.hexes_moved)
    }

    /// Attacker movement modifier of this move.
    #[inline]
    pub fn attacker_fire_mod(&self) -> i32 {
        // Core pp.63, 67. Prone firing is additional to movement.
        let movement = match self.mode {
            MoveMode::Stationary => 0,
            MoveMode::Walk => 1,
            MoveMode::Run => 2,
            MoveMode::Jump => 3,
        };
        movement + if self.end_prone { 2 } else { 0 }
    }
}

/// MP to step from `from` to the adjacent hex `to` (Core pp.46-48, 51). `max_elev`: 2, or 1 with a damaged hip or
/// destroyed leg (pp.47, 90). Road to road: 1 MP less for a level change (p.53), but no level more: Core patch 0014.
/// The two hexes alone: on a board, which may have structures or know where its roads lead, ask `step_mp_on`.
#[inline]
pub fn step_mp_cost(from: Hex, to: Hex, max_elev: i8) -> Option<u8> {
    let f_floor = from.floor_elevation();
    let t_floor = to.floor_elevation();
    let floor_diff = t_floor.abs_diff(f_floor);

    let road_to_road = from.road && to.road;
    if floor_diff > max_elev as u8 || to.pit || to.impassable {
        return None;
    }

    let cost: i32 = if to.water > 0 {
        1 + i32::from(to.water.min(2)) + i32::from(floor_diff) + crate::ground::swamp_mp(from, to)
            + crate::ground::bottom_mp(from, to)
    } else {
        let mut elev_cost = floor_diff as i32;
        if road_to_road && elev_cost > 0 {
            elev_cost -= 1; // Core p.53
        }
        let mut c = 1 + elev_cost;
        if to.woods == 1 {
            c += 1;
        } else if to.woods >= 2 {
            c += 2;
        }
        c + to.rough_mp(road_to_road) + crate::ground::swamp_mp(from, to)
    };

    // Core pp.48, 132. Ground steps only.
    Some(cost as u8 + u8::from(to.building_class != 0) + crate::ground::rapids_mp(from, to))
}

/// `step_mp_cost` from the hex `a` to its neighbour `b`, each at its ground level: with the exits of the roads (Core p.53), if the
/// board knows them.
#[inline]
pub fn step_mp_on(board: &Board, a: Coord, b: Coord, max_elev: i8) -> Option<u8> {
    if board.has_records() {
        let (from, to) = (board.site(a), board.site(b));
        let less = crate::terrain6::relief(from, to);
        let (from, to) = crate::terrain6::meet(from, to);
        return step_mp_cost(from, to, max_elev).map(|mp| mp - less);
    }
    step_mp_cost(board.get(a), board.get(b), max_elev)
}

/// The step from hex `a` (`from`) to its neighbour `b` (`to`) for a search, `None` if it is closed to `m`.
#[inline]
pub(crate) fn ordinary_step(board: &Board, (a, from): (Coord, Hex), (b, to): (Coord, Hex), max_elev: i8, m: &Mech) -> Option<u8> {
    if board.has_records() {
        let (from, to) = (board.site(a), board.site(b));
        if crate::bldmove6::asks(from, to) {
            return crate::bldmove6::step(from, to, max_elev, m);
        }
        return met_step(from, to, max_elev, m);
    }
    plain_step(from, to, max_elev, m)
}

/// `plain_step` on a board that knows its roads.
pub(crate) fn met_step(from: crate::x6::Site, to: crate::x6::Site, max_elev: i8, m: &Mech) -> Option<u8> {
    let less = crate::terrain6::relief(from, to);
    let (from, to) = crate::terrain6::meet(from, to);
    plain_step(from, to, max_elev, m).map(|mp| mp - less)
}

/// The step between two hexes without a record.
#[inline]
pub(crate) fn plain_step(from: Hex, to: Hex, max_elev: i8, m: &Mech) -> Option<u8> {
    if to.building_class != 0 {
        // Core pp.131-133. Forced entry only; careful entry is a separate whole-turn order.
        let class = match m.tonnage {
            0..=35 => 1,
            36..=55 => 2,
            56..=75 => 3,
            _ => 4,
        };
        if to.building_class > 4 || to.building_class > class + u8::from(m.tsm_active()) {
            return None;
        }
    }
    let cost=step_mp_cost(from, to, max_elev)?;
    if m.is_superheavy() && (to.water==0 || !crate::ground::along_road(from,to)) {
        return Some(cost - u8::from(to.woods!=0) - to.rough_mp(from.road && to.road) as u8
            - u8::from(crate::ground::rapids_mp(from, to) != 0));
    }
    Some(cost)
}

/// Core p.49. A legal first step beyond the MP available is a complete run and cannot be extended.
fn minimum_forward(board: &Board, m: &Mech, occupied: &[bool], max_elev: i8) -> Option<MoveCandidate> {
    let run = crate::boosters::run_limit(m);
    if run == 0 || m.prone || m.has_destroyed_gyro() {
        return None;
    }
    let dest = m.pos.neighbor(m.facing);
    if !board.in_bounds(dest) || occupied[board.index(dest)] {
        return None;
    }
    let to = board.get(dest);
    let cost = ordinary_step(board, (m.pos, board.get(m.pos)), (dest, to), max_elev, m)?;
    (cost > run).then_some(MoveCandidate {
        dest, facing: m.facing, mode: MoveMode::Run, hexes_moved: 1, mp_spent: cost, heat: 2,
        attempt_stand: false, end_prone: false, entered_water: to.water > 0, boost: 0,
        run_path: RunPath::default().forward(0), x6: Default::default(),
    })
}

fn add_minimum_step(out: &mut Vec<MoveCandidate>, step: MoveCandidate) -> usize {
    if let Some(index) = out.iter().position(|c| c.mode == MoveMode::Run && c.hexes_moved == 1
        && c.dest == step.dest && c.facing == step.facing && c.mp_spent == step.mp_spent)
    {
        out[index] = step;
        index
    } else {
        out.push(step);
        out.len() - 1
    }
}

/// Core pp.46-47. A backward step changes level by at most one, and not at all with a damaged hip or missing leg.
pub(crate) fn reverse_allowed(board: &Board, (a, from): (Coord, Hex), (b, to): (Coord, Hex), restricted: bool) -> bool {
    if board.has_records() {
        return crate::bldmove6::reverse(board.site(a), board.site(b), restricted);
    }
    from.floor_elevation().abs_diff(to.floor_elevation()) <= u8::from(!restricted)
}

/// Core p.50. A submerged jet gives no MP.
pub fn launch_mp(mech: &Mech, origin: Hex) -> u8 {
    let jump = mech.effective_jump_mp();
    if jump == 0 || origin.water == 0 || mech.has_mechanical_jump() {
        return jump;
    }
    if origin.water >= 2 {
        return 0;
    }
    let mut under = 0;
    for &leg in crate::quad6::legs(mech) {
        if leg==crate::big_meks::CL || mech.leg_flooded(leg) { continue; }
        under += mech.working_jets(leg);
    }
    crate::cooling6::launch(mech, jump, under)
}

/// Reusable buffers for move enumeration.
pub struct MoveScratch {
    walk_mp: Vec<u8>,
    walk_hexes: Vec<u8>,
    walk_water: Vec<bool>,
    run_mp: Vec<u8>,
    run_hexes: Vec<u8>,
    run_water: Vec<bool>,
    run_path: Vec<RunPath>,
    pub(crate) occupied_enemy: Vec<bool>,
    pub(crate) occupied_any: Vec<bool>,
    /// The roofs and decks of `occupied_any` and `occupied_enemy`; empty on a board without structures.
    pub upper_any: Vec<bool>,
    pub upper_enemy: Vec<bool>,
    jump_parent: Vec<u8>,
    jump_queue: Vec<Coord>,
    pareto_hexes: Vec<i16>,
    pareto_mp: Vec<u8>,
    /// Actual final facing, which can differ from the search slot in reverse.
    pareto_facing: Vec<u8>,
    pareto_emitted_mp: Vec<u8>,
    pareto_water: Vec<bool>,
    /// Piloting rolls of the best path (low nibble: water hexes entered; high nibble: backward level changes).
    pareto_haz: Vec<u8>,
    /// Hazard count per move of the last `enumerate_moves_full` call, in its output order.
    pub full_hazards: Vec<u8>,
    /// Each entry carries its own prefix: a later visit can replace the slot before the entry is expanded.
    full_buckets: [Vec<(u16, u8, u8, u8, bool, RunPath)>; RunPath::MAX_MP as usize + 1],
    /// Dial's algorithm buckets by MP spent.
    buckets: [Vec<(u16, u8, u8, bool)>; RunPath::MAX_MP as usize + 1],
    pub(crate) ground_paths: crate::move_window::SearchScratch,
    /// Extra drop and charge sources of the last menu (`move_paths::Sources`).
    pub(crate) path_sources: crate::move_paths::Sources,
}

impl Default for MoveScratch {
    fn default() -> Self {
        Self::new(0) // `prepare_occupancy` gives it the size of the board
    }
}

impl MoveScratch {
    pub fn new(num_hexes: usize) -> Self {
        Self {
            walk_mp: vec![u8::MAX; num_hexes * 6],
            walk_hexes: vec![0; num_hexes * 6],
            walk_water: vec![false; num_hexes * 6],
            run_mp: vec![u8::MAX; num_hexes * 6],
            run_hexes: vec![0; num_hexes * 6],
            run_water: vec![false; num_hexes * 6],
            run_path: vec![RunPath::default(); num_hexes * 6],
            occupied_enemy: vec![false; num_hexes],
            occupied_any: vec![false; num_hexes],
            upper_any: Vec::new(),
            upper_enemy: Vec::new(),
            jump_parent: Vec::new(),
            jump_queue: Vec::new(),
            pareto_hexes: vec![-1; num_hexes * 6],
            pareto_mp: vec![u8::MAX; num_hexes * 6],
            pareto_facing: vec![0; num_hexes * 6],
            pareto_emitted_mp: vec![u8::MAX; num_hexes * 6],
            pareto_water: vec![false; num_hexes * 6],
            pareto_haz: vec![0; num_hexes * 6],
            full_hazards: Vec::new(),
            full_buckets: std::array::from_fn(|_| Vec::new()),
            buckets: std::array::from_fn(|_| Vec::new()),
            ground_paths: Default::default(),
            path_sources: Default::default(),
        }
    }

    fn ensure_size(&mut self, num_hexes: usize) {
        if self.occupied_any.len() < num_hexes {
            self.walk_mp.resize(num_hexes * 6, u8::MAX);
            self.walk_hexes.resize(num_hexes * 6, 0);
            self.walk_water.resize(num_hexes * 6, false);
            self.run_mp.resize(num_hexes * 6, u8::MAX);
            self.run_hexes.resize(num_hexes * 6, 0);
            self.run_water.resize(num_hexes * 6, false);
            self.run_path.resize(num_hexes * 6, RunPath::default());
            self.occupied_enemy.resize(num_hexes, false);
            self.occupied_any.resize(num_hexes, false);
            self.pareto_hexes.resize(num_hexes * 6, -1);
            self.pareto_mp.resize(num_hexes * 6, u8::MAX);
            self.pareto_facing.resize(num_hexes * 6, 0);
            self.pareto_emitted_mp.resize(num_hexes * 6, u8::MAX);
            self.pareto_water.resize(num_hexes * 6, false);
            self.pareto_haz.resize(num_hexes * 6, 0);
        }
    }
}

thread_local! {
    static POOLED: std::cell::RefCell<MoveScratch> = std::cell::RefCell::new(MoveScratch::default());
}

/// `f` with this thread's `MoveScratch`, or a fresh one if a caller further up holds it. The menu does not depend on
/// what earlier calls left there.
pub fn with_scratch<R>(f: impl FnOnce(&mut MoveScratch) -> R) -> R {
    POOLED.with(|c| match c.try_borrow_mut() {
        Ok(mut s) => f(&mut s),
        Err(_) => f(&mut MoveScratch::default()),
    })
}

/// All legal moves of `mech`.
pub fn enumerate_moves(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    scratch: &mut MoveScratch,
    out: &mut Vec<MoveCandidate>,
) {
    if !crate::bldmove6::menu(board, mechs, mech_idx, scratch, out) {
        list_moves(board, mechs, mech_idx, scratch, out);
    }
    if mech_idx < mechs.len() {
        if mechs[mech_idx].run_only && !crate::map_entry::chooses_again(board, &mechs[mech_idx]) {
            as_runs(out);
        }
        // A 'Mech that fell in magma can do no more than stand up where it is
        let m = &mechs[mech_idx];
        if m.held_prone {
            out.retain(|c| !c.attempt_stand || c.dest == m.pos && c.facing == m.facing && c.hexes_moved == m.hexes_moved * u8::from(m.mwin.is_some()));
        }
        finish_menu(board, m, out);
        if board.has_bld() {
            crate::bldcalc6::leave_out(m, out);
        }
    }
}

/// The menu of a declared run (Core pp.44-45): no jump and no backward step; standing still is a run of 0 hexes.
fn as_runs(out: &mut Vec<MoveCandidate>) {
    out.retain(|c| c.mode != MoveMode::Jump && !c.run_path.has_backward());
    for c in out.iter_mut() {
        (c.mode, c.heat) = (MoveMode::Run, 2);
    }
}

/// The menu of a board without structures, or of one search copy of a board with them (`bldmove6::menu`).
pub(crate) fn list_moves(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    scratch: &mut MoveScratch,
    out: &mut Vec<MoveCandidate>,
) {
    out.clear();
    let mech = &mechs[mech_idx];
    if !mech.alive {
        return;
    }
    // Core p.51: after a fall or failed stand the unit decides again how to spend its remaining MP.
    if mech.mwin.is_some() && (board.mines.active() || crate::move_rules::on(crate::move_rules::CONTINUED_MOVE)) {
        crate::move_window::window_menu(board, mechs, mech_idx, scratch, out);
        return;
    }
    // Core p.37: a waiting unit walks on from its home edge
    if mech.walk_on != 0 {
        crate::map_entry::menu(board, mechs, mech_idx, scratch, out);
        return;
    }

    out.push(MoveCandidate {
        dest: mech.pos,
        facing: mech.facing,
        mode: MoveMode::Stationary,
        hexes_moved: 0,
        mp_spent: 0,
        heat: 0,
        attempt_stand: false,
        end_prone: mech.prone,
        entered_water: false,
        run_path: RunPath::default(),
        boost: 0, x6: Default::default(),
    });

    if mech.is_immobile() || mech.stuck {
        return;
    }

    let eff_walk = mech.effective_walk_mp();
    // A unit whose booster failed keeps the MP of the one that did not (Core p.204).
    let eff_run = if mech.run_only { crate::boosters::run_limit(mech) } else { mech.effective_run_mp() };
    let eff_jump = launch_mp(mech, crate::bldbridge6::underfoot(board, mech));
    if eff_walk == 0 && eff_jump == 0 {
        return;
    }

    prepare_occupancy(board, mechs, mech_idx, scratch);
    let reach = eff_run.max(eff_walk).max(eff_jump).max(if crate::boosters::ready(mech, false) != 0 { crate::boosters::run_mp(mech, 2) } else { 0 });
    let charges = &mut scratch.path_sources.charges;
    if crate::menu_memo::menu(board, mechs, mech_idx, reach, (&scratch.occupied_any, &scratch.occupied_enemy), out, charges) {
        #[cfg(feature = "check_hits")]
        {
            let (kept, sources) = (std::mem::take(out), charges.clone());
            out.push(kept[0]);
            own_moves(board, mech, (eff_walk, eff_run, eff_jump), scratch, out);
            assert!(*out == kept && scratch.path_sources.charges == sources, "menu kept");
        }
    } else {
        scratch.path_sources.clear();
        own_moves(board, mech, (eff_walk, eff_run, eff_jump), scratch, out);
        crate::menu_memo::keep(board, mech, out, &scratch.path_sources.charges);
    }
    // Core pp.78-79: charges and deaths from above after the ordinary moves.
    if crate::attack_rules::on(crate::attack_rules::CHARGES | crate::attack_rules::DFA) {
        crate::charge_dfa::append_attacks(board, mechs, mech_idx, &scratch.path_sources.charges, out);
    }
    crate::boosters::name_devices(mech, out);
}

/// The moves of a unit that can move, without charges and deaths from above. Of the other units it knows only the hexes they hold, in
/// `scratch`: `menu_memo` relies on it.
fn own_moves(board: &Board, mech: &Mech, (eff_walk, eff_run, eff_jump): (u8, u8, u8), scratch: &mut MoveScratch,
    out: &mut Vec<MoveCandidate>) {
    let n_hexes = (board.width as usize) * (board.height as usize);
    let start_idx = board.index(mech.pos);
    let hip_or_leg_restricted = mech.has_hip_or_leg_level_restriction();
    let max_elev: i8 = if hip_or_leg_restricted { 1 } else { 2 };

    // Prone turns cost 1 MP per hexside. Standing costs 2 and keeps the declared mode.
    if mech.prone {
        let turn_limit = if mech.has_destroyed_gyro() { eff_walk.min(1) } else { eff_walk };
        for df in [-1i8, 1i8, -2, 2, 3] {
            if mech.turn_cost(df) <= turn_limit {
                let nf = rotate_facing(mech.facing, df);
                out.push(MoveCandidate {
                    dest: mech.pos,
                    facing: nf,
                    mode: MoveMode::Walk,
                    hexes_moved: 0,
                    mp_spent: mech.turn_cost(df),
                    heat: 1,
                    attempt_stand: false,
                    end_prone: true,
                    entered_water: false,
                    run_path: RunPath::default(),
                    boost: 0, x6: Default::default(),
                });
            } else if crate::move_rules::on(crate::move_rules::PRONE_RUN_TURN) && !mech.has_destroyed_gyro() && mech.turn_cost(df) <= eff_run {
                // Core pp.44, 51: a prone unit declares walk or run first, so a declared run may turn up to its
                // Running MP.
                out.push(MoveCandidate {
                    dest: mech.pos,
                    facing: rotate_facing(mech.facing, df),
                    mode: MoveMode::Run,
                    hexes_moved: 0,
                    mp_spent: mech.turn_cost(df),
                    heat: 2,
                    attempt_stand: false,
                    end_prone: true,
                    entered_water: false,
                    run_path: RunPath::default(),
                    boost: 0, x6: Default::default(),
                });
            }
        }
        if !crate::move_window::can_attempt_stand(mech) || (eff_walk < 2 && eff_run < 2) {
            return;
        }
    }

    let stand_cost: u8 = if mech.prone { 2 } else { 0 };
    let attempt_stand = mech.prone;

    // Walk (Core p.46: backward level changes are allowed unless hip or leg damage forbids them).
    if eff_walk >= stand_cost && eff_walk > 0 && !mech.run_only {
        let max_mp = eff_walk.min(RunPath::MAX_MP);
        if crate::move_rules::on(crate::move_rules::MOST_HEXES_PATH) || crate::quad6::can_shift(mech) {
            // Core p.63: the search state holds the direction of the last step, so ties in MP go to the most hexes
            // since the last reversal.
            let seed = crate::move_window::Seed {
                start_idx, facings: if attempt_stand { 0x3F } else { 1 << mech.facing },
                start_mp: stand_cost, budget: max_mp, hexes: 0, back: false,
                standing_up: attempt_stand, backward_ok: true, max_elev, restricted: hip_or_leg_restricted,
            };
            crate::move_window::ground_search(board, mech, &scratch.occupied_enemy, &seed, &mut scratch.ground_paths);
            for st in 0..n_hexes * 6 {
                let (mp, hexes, water, path) = scratch.ground_paths.best(st);
                scratch.walk_mp[st] = mp;
                scratch.walk_hexes[st] = hexes;
                scratch.walk_water[st] = water;
                scratch.run_path[st] = path;
            }
        } else {
        let n_states = n_hexes * 6;
        for s in 0..n_states {
            scratch.walk_mp[s] = u8::MAX;
            scratch.walk_hexes[s] = 0;
            scratch.walk_water[s] = false;
        }
        for b in 0..=(max_mp as usize) {
            scratch.buckets[b].clear();
        }

        // A successful stand may choose any facing.
        for offset in 0..if attempt_stand { 6 } else { 1 } {
            let facing = (mech.facing + offset) % 6;
            let st = start_idx * 6 + facing as usize;
            scratch.walk_mp[st] = stand_cost;
            scratch.walk_hexes[st] = 0;
            scratch.walk_water[st] = false;
            scratch.run_path[st] = RunPath::start(attempt_stand, facing);
            scratch.buckets[stand_cost as usize].push((start_idx as u16, facing, 0, false));
        }

        for mp in (stand_cost as usize)..=(max_mp as usize) {
            let mut cursor = 0;
            while cursor < scratch.buckets[mp].len() {
                let (h_idx_u16, fac, hexes, water) = scratch.buckets[mp][cursor];
                cursor += 1;
                let h_idx = h_idx_u16 as usize;
                let st = h_idx * 6 + (fac as usize);
                if (mp as u8) > scratch.walk_mp[st]
                    || ((mp as u8) == scratch.walk_mp[st] && hexes < scratch.walk_hexes[st])
                {
                    continue;
                }

                let cur_x = (h_idx % (board.width as usize)) as i16;
                let cur_y = (h_idx / (board.width as usize)) as i16;
                let cur_coord = Coord::new(cur_x, cur_y);
                let cur_hex = board.hexes[h_idx];

                if mp + 1 <= max_mp as usize {
                    let nmp = (mp + 1) as u8;
                    for &df in mech.turns_available(mp) {
                        let nf = rotate_facing(fac, df);
                        let nst = h_idx * 6 + (nf as usize);
                        if nmp < scratch.walk_mp[nst]
                            || (nmp == scratch.walk_mp[nst] && hexes > scratch.walk_hexes[nst])
                        {
                            scratch.walk_mp[nst] = nmp;
                            scratch.walk_hexes[nst] = hexes;
                            scratch.walk_water[nst] = water;
                            scratch.run_path[nst] = scratch.run_path[st].turn(mp, df);
                            scratch.buckets[nmp as usize].push((h_idx_u16, nf, hexes, water));
                        }
                    }
                }

                let fwd = cur_coord.neighbor(fac);
                if board.in_bounds(fwd) {
                    let f_idx = board.index(fwd);
                    if !scratch.occupied_enemy[f_idx] {
                        let to_hex = board.hexes[f_idx];
                        if let Some(cost) = ordinary_step(board, (cur_coord, cur_hex), (fwd, to_hex), max_elev, mech) {
                            let nmp = (mp as u8).saturating_add(cost);
                            if nmp <= max_mp {
                                let nhex = scratch.run_path[st].segment(hexes, false);
                                let nwat = water || to_hex.water > 0;
                                let nst = f_idx * 6 + (fac as usize);
                                if nmp < scratch.walk_mp[nst]
                                    || (nmp == scratch.walk_mp[nst] && nhex > scratch.walk_hexes[nst])
                                {
                                    scratch.walk_mp[nst] = nmp;
                                    scratch.walk_hexes[nst] = nhex;
                                    scratch.walk_water[nst] = nwat;
                                    scratch.run_path[nst] = scratch.run_path[st].forward(mp);
                                    scratch.buckets[nmp as usize].push((f_idx as u16, fac, nhex, nwat));
                                }
                            }
                        }
                    }
                }

                let back = cur_coord.neighbor(opposite_facing(fac));
                if board.in_bounds(back) {
                    let b_idx = board.index(back);
                    if !scratch.occupied_enemy[b_idx] {
                        let to_hex = board.hexes[b_idx];
                        let elev_ok = reverse_allowed(board, (cur_coord, cur_hex), (back, to_hex), hip_or_leg_restricted);
                        if elev_ok {
                            if let Some(cost) = ordinary_step(board, (cur_coord, cur_hex), (back, to_hex), max_elev, mech) {
                                let nmp = (mp as u8).saturating_add(cost);
                                if nmp <= max_mp {
                                    let nhex = scratch.run_path[st].segment(hexes, true);
                                    let nwat = water || to_hex.water > 0;
                                    let nst = b_idx * 6 + (fac as usize);
                                    if nmp < scratch.walk_mp[nst]
                                        || (nmp == scratch.walk_mp[nst] && nhex > scratch.walk_hexes[nst])
                                    {
                                        scratch.walk_mp[nst] = nmp;
                                        scratch.walk_hexes[nst] = nhex;
                                        scratch.walk_water[nst] = nwat;
                                        scratch.run_path[nst] = scratch.run_path[st].backward(mp);
                                        scratch.buckets[nmp as usize].push((b_idx as u16, fac, nhex, nwat));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        }

        for h_idx in 0..n_hexes {
            if scratch.occupied_any[h_idx] {
                continue;
            }
            let x = (h_idx % (board.width as usize)) as i16;
            let y = (h_idx / (board.width as usize)) as i16;
            let dest = Coord::new(x, y);
            for fac in 0..6u8 {
                let st = h_idx * 6 + (fac as usize);
                let mp = scratch.walk_mp[st];
                if mp == u8::MAX {
                    continue;
                }
                let hexes = scratch.walk_hexes[st];
                if !attempt_stand && h_idx == start_idx && fac == mech.facing && hexes == 0 {
                    continue;
                }
                out.push(MoveCandidate {
                    dest,
                    facing: fac,
                    mode: MoveMode::Walk,
                    hexes_moved: hexes,
                    mp_spent: mp,
                    heat: 1,
                    attempt_stand,
                    end_prone: false,
                    entered_water: scratch.walk_water[st],
                    run_path: scratch.run_path[st],
                    boost: 0, x6: Default::default(),
                });
            }
        }
    }

    // Run (Core p.90: a one-legged 'Mech can run 2 MP).
    if (eff_run > eff_walk || mech.run_only) && eff_run >= stand_cost {
        let max_mp = eff_run.min(RunPath::MAX_MP);
        let n_states = n_hexes * 6;
        for s in 0..n_states {
            scratch.run_mp[s] = u8::MAX;
            scratch.run_hexes[s] = 0;
            scratch.run_water[s] = false;
        }
        for b in 0..=(max_mp as usize) {
            scratch.buckets[b].clear();
        }

        let (ahead, _) = crate::quad6::shifts_apart(mech);
        // A successful stand may choose any facing.
        for offset in 0..if attempt_stand { 6 } else { 1 } {
            let facing = (mech.facing + offset) % 6;
            let st = start_idx * 6 + facing as usize;
            scratch.run_mp[st] = stand_cost;
            scratch.run_hexes[st] = 0;
            scratch.run_water[st] = false;
            scratch.run_path[st] = RunPath::start(attempt_stand, facing);
            scratch.buckets[stand_cost as usize].push((start_idx as u16, facing, 0, false));
        }

        for mp in (stand_cost as usize)..=(max_mp as usize) {
            let mut cursor = 0;
            while cursor < scratch.buckets[mp].len() {
                let (h_idx_u16, fac, hexes, water) = scratch.buckets[mp][cursor];
                cursor += 1;
                let h_idx = h_idx_u16 as usize;
                let st = h_idx * 6 + (fac as usize);
                if (mp as u8) > scratch.run_mp[st]
                    || ((mp as u8) == scratch.run_mp[st] && hexes < scratch.run_hexes[st])
                {
                    continue;
                }

                let cur_x = (h_idx % (board.width as usize)) as i16;
                let cur_y = (h_idx / (board.width as usize)) as i16;
                let cur_coord = Coord::new(cur_x, cur_y);
                let cur_hex = board.hexes[h_idx];

                if mp + 1 <= max_mp as usize {
                    let nmp = (mp + 1) as u8;
                    for &df in mech.turns_available(mp) {
                        let nf = rotate_facing(fac, df);
                        let nst = h_idx * 6 + (nf as usize);
                        if nmp < scratch.run_mp[nst]
                            || (nmp == scratch.run_mp[nst] && hexes > scratch.run_hexes[nst])
                        {
                            scratch.run_mp[nst] = nmp;
                            scratch.run_hexes[nst] = hexes;
                            scratch.run_water[nst] = water;
                            scratch.run_path[nst] = scratch.run_path[st].turn(mp, df);
                            scratch.buckets[nmp as usize].push((h_idx_u16, nf, hexes, water));
                        }
                    }
                }

                // No backward steps while running. Ahead, then a quad's lateral shifts.
                for way in 0..=ahead.len() {
                let shift = way.checked_sub(1).map(|k| ahead[k]);
                let fwd = shift.map_or_else(|| cur_coord.neighbor(fac), |s| s.to(cur_coord, fac));
                if board.in_bounds(fwd) {
                    let f_idx = board.index(fwd);
                    if !scratch.occupied_enemy[f_idx] {
                        let to_hex = board.hexes[f_idx];
                        if let Some(cost) = ordinary_step(board, (cur_coord, cur_hex), (fwd, to_hex), max_elev, mech) {
                            let nmp = (mp as u8).saturating_add(cost + if shift.is_some() { crate::quad6::Shift::EXTRA } else { 0 });
                            if nmp <= max_mp {
                                let nhex = hexes + 1;
                                let nwat = water || to_hex.water > 0;
                                let nst = f_idx * 6 + (fac as usize);
                                if nmp < scratch.run_mp[nst]
                                    || (nmp == scratch.run_mp[nst] && nhex > scratch.run_hexes[nst])
                                {
                                    scratch.run_mp[nst] = nmp;
                                    scratch.run_hexes[nst] = nhex;
                                    scratch.run_water[nst] = nwat;
                                    let path = scratch.run_path[st];
                                    scratch.run_path[nst] = shift.map_or_else(|| path.forward(mp), |s| s.extend(path, mp));
                                    scratch.buckets[nmp as usize].push((f_idx as u16, fac, nhex, nwat));
                                }
                            }
                        }
                    }
                }
                }
            }
        }

        // Emit a run only where it improves on the walk.
        for h_idx in 0..n_hexes {
            if scratch.occupied_any[h_idx] {
                continue;
            }
            let x = (h_idx % (board.width as usize)) as i16;
            let y = (h_idx / (board.width as usize)) as i16;
            let dest = Coord::new(x, y);
            for fac in 0..6u8 {
                let st = h_idx * 6 + (fac as usize);
                let mp = scratch.run_mp[st];
                if mp == u8::MAX || mp <= if mech.run_only { 0 } else { eff_walk } {
                    continue;
                }
                let r_hexes = scratch.run_hexes[st];
                let w_mp = scratch.walk_mp[st];
                if eff_walk >= stand_cost && !mech.run_only && w_mp != u8::MAX && r_hexes <= scratch.walk_hexes[st] {
                    continue;
                }
                out.push(MoveCandidate {
                    dest,
                    facing: fac,
                    mode: MoveMode::Run,
                    hexes_moved: r_hexes,
                    mp_spent: mp,
                    heat: 2,
                    attempt_stand,
                    end_prone: false,
                    entered_water: scratch.run_water[st],
                    run_path: scratch.run_path[st],
                    boost: 0, x6: Default::default(),
                });
            }
        }
    }

    // Core pp.44-46, 63: every path not dominated on mode, modifier band and piloting rolls (`move_paths`).
    if crate::game_rules::on(crate::game_rules::PATHS) {
        let base = crate::move_window::Seed {
            start_idx, facings: if attempt_stand { 0x3F } else { 1 << mech.facing }, start_mp: stand_cost,
            budget: 0, hexes: 0, back: false, standing_up: attempt_stand, backward_ok: true, max_elev,
            restricted: hip_or_leg_restricted,
        };
        let mut seeds = [(MoveMode::Walk, base, 0, 0, 0); 4];
        let mut n_seeds = 0;
        if eff_walk >= stand_cost && eff_walk > 0 && !mech.run_only {
            seeds[n_seeds] = (MoveMode::Walk, crate::move_window::Seed { budget: eff_walk, ..base }, 0, 1, 0);
            n_seeds += 1;
        }
        if (eff_run > eff_walk || mech.run_only) && eff_run >= stand_cost {
            seeds[n_seeds] = (MoveMode::Run, crate::move_window::Seed { budget: eff_run, backward_ok: false, ..base }, 0, 2, 0);
            n_seeds += 1;
        }
        // Core pp.45, 204: with MASC, a supercharger or both, wherever that gains on a walk or a plain run.
        for (boost, mp) in crate::boosters::tiers(mech).filter(|t| t.1 >= stand_cost) {
            seeds[n_seeds] = (MoveMode::Run, crate::move_window::Seed { budget: mp, backward_ok: false, ..base }, 0, 2, boost);
            n_seeds += 1;
        }
        crate::move_paths::append(board, mech, &scratch.occupied_enemy, &scratch.occupied_any, &seeds[..n_seeds], 0, out,
            Some(&mut scratch.path_sources));
    } else {
        scratch.path_sources.clear();
    }
    // Core pp.44, 51: a prone unit may declare a run to keep MP for later stand attempts.
    if attempt_stand && crate::move_rules::on(crate::move_rules::CONTINUED_MOVE) && eff_walk >= stand_cost && eff_run > eff_walk {
        for boost in std::iter::once(0).chain(crate::boosters::tiers(mech).map(|t| t.0)) {
            for offset in 0..6 {
                let facing = (mech.facing + offset) % 6;
                out.push(MoveCandidate {
                    dest: mech.pos, facing, mode: MoveMode::Run, hexes_moved: 0, mp_spent: stand_cost,
                    heat: 2, attempt_stand: true, end_prone: false, entered_water: false,
                    run_path: RunPath::start(true, facing), boost, x6: Default::default(),
                });
            }
        }
    }
    if let Some(step) = minimum_forward(board, mech, &scratch.occupied_any, max_elev) {
        add_minimum_step(out, step);
    }
    // Core p.51: drop to the ground at the end of any ground move, for 1 MP.
    if crate::game_rules::on(crate::game_rules::DROP_PRONE) && !mech.prone {
        append_drops(board, mech, eff_walk, eff_run, &scratch.path_sources.drops, out);
    }
    // Jump: standing only, any final facing.
    emit_jump_moves(board, mech, eff_jump, scratch, out);
    append_jump_in_place(board, mech, eff_jump, out); // Core p.50
}

/// Core p.51: a unit that did not jump may drop to the ground for 1 MP, without damage. For every standing ground
/// move with 1 MP left, the same move ending prone. `sources` are extra paths used only for drops.
fn append_drops(board: &Board, mech: &Mech, walk: u8, run: u8, sources: &[MoveCandidate],
    out: &mut Vec<MoveCandidate>) {
    let risky_run = mech.gyro_forces_running_psr() || mech.legs_forcing_running_psr() > 0;
    let n = out.len();
    // A drop that another drop to the same hex and facing equals or beats on mode, movement band and rolls is not
    // offered.
    let cut = crate::game_rules::on(crate::game_rules::CUT_DOMINATED_DROPS);
    let first = out.len();
    for k in 0..n + sources.len() {
        let c = if k < n { out[k] } else { sources[k - n] };
        if c.end_prone || c.attempt_stand || c.run_path.attack().is_some() {
            continue;
        }
        let (mode, limit) = match c.mode {
            MoveMode::Stationary => (MoveMode::Walk, walk),
            MoveMode::Walk => (MoveMode::Walk, walk),
            MoveMode::Run if c.boost != 0 => (MoveMode::Run, crate::boosters::run_mp(mech, c.boost.count_ones())),
            MoveMode::Run => (MoveMode::Run, run),
            MoveMode::Jump => continue,
        };
        if mode == MoveMode::Run && risky_run && c.hexes_moved > 0 && !crate::game_rules::on(crate::game_rules::PLAYER_CHOICES) {
            continue;
        }
        if c.mp_spent >= limit {
            continue; // no MP left
        }
        out.push(MoveCandidate { mode, mp_spent: c.mp_spent + 1, heat: if mode == MoveMode::Run { 2 } else { 1 },
            end_prone: true, ..c });
    }
    if cut {
        let keep = drop_frontier(board, mech, &out[first..]);
        let mut i = 0;
        out.retain(|_| {
            i += 1;
            i <= first || keep[i - 1 - first]
        });
    }
}

/// Dominance key of a drop, lower is better: mode, minus the movement band, piloting rolls.
pub fn drop_key(board: &Board, mech: &Mech, c: &MoveCandidate) -> (u8, i8, u8) {
    (crate::move_paths::mode_rank(c), -(MoveCandidate::tmm_for(c.mode, c.hexes_moved) as i8), crate::move_paths::path_cost(board, mech, c))
}

/// Which of `drops` to keep: per hex and facing, those no other drop equals or beats; on equal keys the earlier one.
pub fn drop_frontier(board: &Board, mech: &Mech, drops: &[MoveCandidate]) -> Vec<bool> {
    // Burning hexes entered are a fourth component
    let fire = crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) && crate::fire_smoke::any_fire(board);
    let keys: Vec<(usize, (u8, i8, u8), u8)> = drops.iter().map(|c| (board.index(c.dest) * 6 + c.facing as usize,
        drop_key(board, mech, c), if fire { crate::fire_smoke::entered(board, mech, c) } else { 0 })).collect();
    let mut order: Vec<usize> = (0..drops.len()).collect();
    order.sort_by_key(|&i| (keys[i].0, i));
    let mut keep = vec![true; drops.len()];
    let mut g = 0;
    while g < order.len() {
        let mut e = g;
        while e < order.len() && keys[order[e]].0 == keys[order[g]].0 {
            e += 1;
        }
        for a in g..e {
            let (i, k, kf) = (order[a], keys[order[a]].1, keys[order[a]].2);
            keep[i] = !(g..e).any(|b| {
                let (j, q, qf) = (order[b], keys[order[b]].1, keys[order[b]].2);
                j != i && q.0 <= k.0 && q.1 <= k.1 && q.2 <= k.2 && qf <= kf && ((q, qf) != (k, kf) || j < i)
            });
        }
        g = e;
    }
    keep
}

#[inline]
fn legal_jump_step(board: &Board, origin: Coord, next: Coord, radius: i32, ceiling: i32) -> bool {
    let hex = board.get(next);
    !hex.impassable && origin.distance(next) == radius && i32::from(hex.floor_elevation()) <= ceiling
}

/// Core pp.50-51. Only steps that increase the distance to the origin by one, so every path is shortest. Occupants
/// block landing, not overflight.
fn prepare_jump_paths(board: &Board, origin: Coord, mp: u8, scratch: &mut MoveScratch) {
    let ceiling = i32::from(board.get(origin).floor_elevation()) + i32::from(mp);
    let parent = &mut scratch.jump_parent;
    parent.resize(board.hexes.len(), u8::MAX);
    parent.fill(u8::MAX);
    let queue = &mut scratch.jump_queue;
    queue.clear();
    queue.push(origin);
    parent[board.index(origin)] = 6;
    let mut first = 0;
    for radius in 1..=i32::from(mp) {
        let limit = queue.len();
        if first == limit {
            break;
        }
        for i in first..limit {
            let here = queue[i];
            for dir in 0..6 {
                let next = here.neighbor(dir);
                if !board.in_bounds(next) {
                    continue;
                }
                let index = board.index(next);
                if parent[index] == u8::MAX && legal_jump_step(board, origin, next, radius, ceiling)
                {
                    parent[index] = dir;
                    queue.push(next);
                }
            }
        }
        first = limit;
    }
}

#[inline]
/// Core p.50: a jump in place costs 1 MP: any facing, 0 hexes moved, 3 heat.
pub(crate) fn append_jump_in_place(board: &Board, mech: &Mech, eff_jump: u8, out: &mut Vec<MoveCandidate>) {
    if mech.has_mechanical_jump() { return; }
    if !crate::game_rules::on(crate::game_rules::COCKPITS_AND_BOOSTERS) || eff_jump == 0 || mech.prone || mech.mwin.is_some() || board.get(mech.pos).impassable {
        return;
    }
    let here = crate::bldbridge6::underfoot(board, mech);
    for fac in 0..6u8 {
        out.push(MoveCandidate {
            dest: mech.pos,
            facing: fac,
            mode: MoveMode::Jump,
            hexes_moved: 0,
            mp_spent: 1,
            heat: 3,
            attempt_stand: false,
            end_prone: false,
            entered_water: here.water > 0,
            run_path: RunPath::default(),
            boost: 0, x6: Default::default(),
        });
    }
}

pub(crate) fn emit_jump_moves(
    board: &Board,
    mech: &Mech,
    eff_jump: u8,
    scratch: &mut MoveScratch,
    out: &mut Vec<MoveCandidate>,
) {
    if eff_jump > 0 && !mech.prone {
        prepare_jump_paths(board, mech.pos, eff_jump, scratch);
        let jump_i32 = eff_jump as i32;
        let min_x = (mech.pos.x - eff_jump as i16).max(0);
        let max_x = (mech.pos.x + eff_jump as i16).min(board.width - 1);
        let min_y = (mech.pos.y - eff_jump as i16).max(0);
        let max_y = (mech.pos.y + eff_jump as i16).min(board.height - 1);

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dest = Coord::new(x, y);
                let dist = mech.pos.distance(dest);
                if dist <= 0 || dist > jump_i32 {
                    continue;
                }
                let d_idx = board.index(dest);
                if scratch.occupied_any[d_idx] {
                    continue;
                }
                let dest_hex = board.hexes[d_idx];
                if scratch.jump_parent[d_idx] == u8::MAX || dest_hex.pit {
                    continue;
                }
                let heat = mech.jump_heat(dist as u8);
                for fac in 0..6u8 {
                    if mech.has_mechanical_jump() && fac != mech.facing { continue; }
                    out.push(MoveCandidate {
                        dest,
                        facing: fac,
                        mode: MoveMode::Jump,
                        hexes_moved: dist as u8,
                        mp_spent: dist as u8,
                        heat,
                        attempt_stand: false,
                        end_prone: false,
                        entered_water: dest_hex.water > 0,
                        run_path: RunPath::default(),
                        boost: 0, x6: Default::default(),
                    });
                }
            }
        }
    }
}

/// Longest-path search over ground MP, as MegaMek's `LongestPathFinder`: forward up to `max_mp` or, with
/// `allow_backward`, backward.
fn run_longest_path_dijkstra(
    board: &Board,
    mech: &Mech,
    start_idx: usize,
    stand_cost: u8,
    max_mp: u8,
    max_elev: i8,
    hip_or_leg_restricted: bool,
    allow_forward: bool,
    allow_backward: bool,
    scratch: &mut MoveScratch,
) {
    #[inline]
    fn add_water(h: u8) -> u8 {
        (h & 0xF0) | ((h & 0x0F).saturating_add(1).min(0x0F))
    }
    #[inline]
    fn add_back_elev(h: u8) -> u8 {
        (h & 0x0F) | (((h >> 4).saturating_add(1).min(0x0F)) << 4)
    }

    // MegaMek compares reversing paths in the opposite facing's slot. Turns keep the reverse flag until the next
    // step.
    #[inline]
    fn slot(idx: usize, facing: u8, reversing: bool) -> usize {
        let key = if reversing { opposite_facing(facing) } else { facing };
        idx * 6 + key as usize
    }

    let n_hexes = (board.width as usize) * (board.height as usize);
    let n_states = n_hexes * 6;
    let max_mp_usize = max_mp.min(RunPath::MAX_MP) as usize;
    for s in 0..n_states {
        scratch.pareto_hexes[s] = -1;
        scratch.pareto_mp[s] = u8::MAX;
        scratch.pareto_emitted_mp[s] = u8::MAX;
        scratch.pareto_water[s] = false;
        scratch.pareto_haz[s] = 0;
    }
    for b in 0..=max_mp_usize {
        scratch.full_buckets[b].clear();
    }

    if (stand_cost as usize) > max_mp_usize {
        return;
    }
    let (ahead, behind) = crate::quad6::shifts_apart(mech);
    // A stand allows free turns until the first step: seed all six facings at the same cost.
    for offset in 0..if mech.prone { 6 } else { 1 } {
        let facing = (mech.facing + offset) % 6;
        let path = RunPath::start(mech.prone, facing);
        scratch.full_buckets[stand_cost as usize].push((start_idx as u16, facing, 0, 0, false, path));
    }

    for mp in (stand_cost as usize)..=max_mp_usize {
        let mp_u8 = mp as u8;
        // First pass: paths with more hexes than any at lower MP, or fewer rolls at equal hexes.
        for &(h_idx_u16, fac, hexes, haz, reversing, path) in &scratch.full_buckets[mp] {
            let st = slot(h_idx_u16 as usize, fac, reversing);
            let h_i16 = hexes as i16;
            if h_i16 > scratch.pareto_hexes[st]
                || (scratch.pareto_mp[st] == mp_u8
                    && h_i16 == scratch.pareto_hexes[st]
                    && scratch.pareto_haz[st] > haz)
            {
                scratch.pareto_hexes[st] = h_i16;
                scratch.pareto_mp[st] = mp_u8;
                scratch.pareto_facing[st] = fac;
                scratch.pareto_haz[st] = haz;
                scratch.pareto_water[st] = (haz & 0x0F) > 0;
                scratch.run_path[st] = path;
            }
        }

        // Second pass: expand each of them once.
        let bucket_len = scratch.full_buckets[mp].len();
        for ci in 0..bucket_len {
            let (h_idx_u16, fac, hexes, haz, reversing, path) = scratch.full_buckets[mp][ci];
            let h_idx = h_idx_u16 as usize;
            let st = slot(h_idx, fac, reversing);
            if scratch.pareto_mp[st] != mp_u8
                || scratch.pareto_facing[st] != fac
                || scratch.pareto_hexes[st] != (hexes as i16)
                || scratch.pareto_haz[st] != haz
                || scratch.pareto_emitted_mp[st] == mp_u8
            {
                continue;
            }
            scratch.pareto_emitted_mp[st] = mp_u8;

            let cur_x = (h_idx % (board.width as usize)) as i16;
            let cur_y = (h_idx / (board.width as usize)) as i16;
            let cur_coord = Coord::new(cur_x, cur_y);
            let cur_hex = board.hexes[h_idx];

            if mp + 1 <= max_mp_usize {
                let nmp = (mp + 1) as u8;
                for &df in mech.turns_available(mp) {
                    let nf = rotate_facing(fac, df);
                    let nst = slot(h_idx, nf, reversing);
                    if (hexes as i16) > scratch.pareto_hexes[nst] {
                        scratch.full_buckets[nmp as usize].push((h_idx_u16, nf, hexes, haz, reversing, path.turn(mp, df)));
                    }
                }
            }

            // Changing between forward and backward resets the hex count; MP and hazards accumulate.
            let back = cur_coord.neighbor(opposite_facing(fac));
            if allow_forward || (allow_backward && !board.in_bounds(back)) {
                for way in 0..=ahead.len() {
                let shift = way.checked_sub(1).map(|k| ahead[k]);
                let fwd = shift.map_or_else(|| cur_coord.neighbor(fac), |s| s.to(cur_coord, fac));
                if board.in_bounds(fwd) {
                    let f_idx = board.index(fwd);
                    if !scratch.occupied_enemy[f_idx] {
                        let to_hex = board.hexes[f_idx];
                        if let Some(cost) = ordinary_step(board, (cur_coord, cur_hex), (fwd, to_hex), max_elev, mech) {
                            let nmp = mp_u8.saturating_add(cost + if shift.is_some() { crate::quad6::Shift::EXTRA } else { 0 });
                            if (nmp as usize) <= max_mp_usize {
                                let nhex = if reversing { 1 } else { hexes + 1 };
                                let nhaz = if to_hex.water > 0 { add_water(haz) } else { haz };
                                let nst = slot(f_idx, fac, false);
                                if (nhex as i16) > scratch.pareto_hexes[nst] {
                                    scratch.full_buckets[nmp as usize].push((f_idx as u16, fac, nhex, nhaz, false, shift.map_or_else(|| path.forward(mp), |s| s.extend(path, mp))));
                                }
                            }
                        }
                    }
                }
                }
            }

            // Core p.46: MegaMek rolls for each backward step that changes level
            for way in 0..if allow_backward { 1 + behind.len() } else { 0 } {
                let shift = way.checked_sub(1).map(|k| behind[k]);
                let back = shift.map_or(back, |s| s.to(cur_coord, fac));
                if board.in_bounds(back) {
                    let b_idx = board.index(back);
                    if !scratch.occupied_enemy[b_idx] {
                        let to_hex = board.hexes[b_idx];
                        let elev_change = to_hex.floor_elevation() != cur_hex.floor_elevation();
                        let elev_ok = reverse_allowed(board, (cur_coord, cur_hex), (back, to_hex), hip_or_leg_restricted);
                        if elev_ok {
                            if let Some(cost) = ordinary_step(board, (cur_coord, cur_hex), (back, to_hex), max_elev, mech) {
                                let nmp = mp_u8.saturating_add(cost + if shift.is_some() { crate::quad6::Shift::EXTRA } else { 0 });
                                if (nmp as usize) <= max_mp_usize {
                                    let nhex = if reversing { hexes + 1 } else { 1 };
                                    let mut nhaz = if to_hex.water > 0 { add_water(haz) } else { haz };
                                    if elev_change {
                                        nhaz = add_back_elev(nhaz);
                                    }
                                    let nst = slot(b_idx, fac, true);
                                    if (nhex as i16) > scratch.pareto_hexes[nst] {
                                        scratch.full_buckets[nmp as usize].push((b_idx as u16, fac, nhex, nhaz, true, shift.map_or_else(|| path.backward(mp), |s| s.extend(path, mp))));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Prepare occupancy masks and basic movement state in `scratch`.
pub(crate) fn prepare_occupancy(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    scratch: &mut MoveScratch,
) {
    let mech = &mechs[mech_idx];
    let n_hexes = (board.width as usize) * (board.height as usize);
    scratch.ensure_size(n_hexes);
    for i in 0..n_hexes {
        scratch.occupied_any[i] = false;
        scratch.occupied_enemy[i] = false;
    }
    scratch.upper_any.clear();
    scratch.upper_enemy.clear();
    if board.has_bld() {
        scratch.upper_any.resize(n_hexes, false);
        scratch.upper_enemy.resize(n_hexes, false);
    }
    for (i, other) in mechs.iter().enumerate() {
        if i == mech_idx || !crate::displace::occupies_ground(other) {
            continue;
        }
        let idx = board.index(other.pos);
        // Core p.49: a 'Mech may pass through the hex of an immobile enemy, but not end there.
        let bars = other.is_superheavy() || mech.is_superheavy() && other.team == mech.team
            || other.team != mech.team && !(crate::attack_rules::on(crate::attack_rules::PASS_IMMOBILE_ENEMY) && other.is_immobile());
        let at = crate::bld6::place(other);
        // Core p.241: no superheavy goes in below a unit on a roof that it would reach through.
        let above = mech.is_superheavy() && board.has_bld() && at.1 == crate::bld6::ROOF && board.bld(other.pos).levels < 3;
        if above || !board.has_bld() || crate::bld6::same_place(board, at, (other.pos, crate::bld6::GROUND)) {
            scratch.occupied_any[idx] = true;
            scratch.occupied_enemy[idx] |= bars;
        }
        if board.has_bld() && (crate::bld6::same_place(board, at, (other.pos, crate::bld6::ROOF)) || crate::bldsight6::fills_roof(board, other)) {
            scratch.upper_any[idx] = true;
            scratch.upper_enemy[idx] |= bars;
        }
    }
}

/// Move menu as MegaMek's `PathEnumerator` builds it. Unlike `enumerate_moves` it keeps runs that a walk equals.
pub fn enumerate_moves_full(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    scratch: &mut MoveScratch,
    out: &mut Vec<MoveCandidate>,
) {
    out.clear();
    scratch.full_hazards.clear();
    enumerate_moves_full_inner(board, mechs, mech_idx, scratch, out);
    // Moves without a recorded hazard carry none.
    scratch.full_hazards.resize(out.len(), 0);
    if mech_idx < mechs.len() {
        finish_menu(board, &mechs[mech_idx], out);
    }
}

// Core p.183. Every list the planners compare carries the same unjam declaration.
fn finish_menu(board: &Board, m: &Mech, out: &mut [MoveCandidate]) {
    crate::build6::heat_menu(m, out);
    crate::fire_smoke::price_menu(board, m, out);
    crate::ac6::plan_unjam(m, out);
}

fn enumerate_moves_full_inner(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    scratch: &mut MoveScratch,
    out: &mut Vec<MoveCandidate>,
) {
    let mech = &mechs[mech_idx];
    if !mech.alive {
        return;
    }
    if mech.walk_on != 0 {
        crate::map_entry::menu(board, mechs, mech_idx, scratch, out); // Core p.37
        return;
    }

    out.push(MoveCandidate {
        dest: mech.pos,
        facing: mech.facing,
        mode: MoveMode::Stationary,
        hexes_moved: 0,
        mp_spent: 0,
        heat: 0,
        attempt_stand: false,
        end_prone: mech.prone,
        entered_water: false,
        run_path: RunPath::default(),
        boost: 0, x6: Default::default(),
    });

    if mech.is_immobile() || mech.stuck {
        return;
    }

    let eff_walk = mech.effective_walk_mp();
    let eff_run = mech.effective_run_mp();
    let eff_jump = launch_mp(mech, crate::bldbridge6::underfoot(board, mech));
    if eff_walk == 0 && eff_jump == 0 {
        return;
    }

    prepare_occupancy(board, mechs, mech_idx, scratch);
    let n_hexes = (board.width as usize) * (board.height as usize);
    let start_idx = board.index(mech.pos);
    let hip_or_leg_restricted = mech.has_hip_or_leg_level_restriction();
    let max_elev: i8 = if hip_or_leg_restricted { 1 } else { 2 };

    if mech.prone {
        let turn_limit = if mech.has_destroyed_gyro() { eff_walk.min(1) } else { eff_walk };
        for df in [-1i8, 1i8, -2i8, 2i8, 3i8] {
            let mp_req = mech.turn_cost(df);
            if mp_req <= turn_limit {
                let nf = rotate_facing(mech.facing, df);
                out.push(MoveCandidate {
                    dest: mech.pos,
                    facing: nf,
                    mode: MoveMode::Walk,
                    hexes_moved: 0,
                    mp_spent: mp_req,
                    heat: 1,
                    attempt_stand: false,
                    end_prone: true,
                    entered_water: false,
                    run_path: RunPath::default(),
                    boost: 0, x6: Default::default(),
                });
            } else if crate::move_rules::on(crate::move_rules::PRONE_RUN_TURN) && !mech.has_destroyed_gyro() && mech.turn_cost(df) <= eff_run {
                // Core pp.44, 51: a prone unit declares walk or run first, so a declared run may turn up to its
                // Running MP.
                out.push(MoveCandidate {
                    dest: mech.pos,
                    facing: rotate_facing(mech.facing, df),
                    mode: MoveMode::Run,
                    hexes_moved: 0,
                    mp_spent: mech.turn_cost(df),
                    heat: 2,
                    attempt_stand: false,
                    end_prone: true,
                    entered_water: false,
                    run_path: RunPath::default(),
                    boost: 0, x6: Default::default(),
                });
            }
        }
        if !crate::move_window::can_attempt_stand(mech) || (eff_walk < 2 && eff_run < 2) {
            return;
        }
    }

    let stand_cost: u8 = if mech.prone { 2 } else { 0 };
    let attempt_stand = mech.prone;

    let fwd_cap = eff_run.max(eff_walk);
    if fwd_cap > 0 && fwd_cap >= stand_cost {
        run_longest_path_dijkstra(
            board,
            mech,
            start_idx,
            stand_cost,
            fwd_cap,
            max_elev,
            hip_or_leg_restricted,
            true,
            false,
            scratch,
        );
        for h_idx in 0..n_hexes {
            if scratch.occupied_any[h_idx] {
                continue;
            }
            let x = (h_idx % (board.width as usize)) as i16;
            let y = (h_idx / (board.width as usize)) as i16;
            let dest = Coord::new(x, y);
            for slot in 0..6 {
                let st = h_idx * 6 + slot;
                let fac = scratch.pareto_facing[st];
                let mp = scratch.pareto_mp[st];
                if mp == u8::MAX {
                    continue;
                }
                let hexes = scratch.pareto_hexes[st].max(0) as u8;
                if !attempt_stand && h_idx == start_idx && fac == mech.facing && hexes == 0 {
                    continue;
                }
                let mode = if mp <= eff_walk { MoveMode::Walk } else { MoveMode::Run };
                let heat = if mode == MoveMode::Walk {
                    1
                } else {
                    2
                };
                scratch.full_hazards.resize(out.len(), 0);
                scratch.full_hazards.push(scratch.pareto_haz[st]);
                out.push(MoveCandidate {
                    dest,
                    facing: fac,
                    mode,
                    hexes_moved: hexes,
                    mp_spent: mp,
                    heat,
                    attempt_stand,
                    end_prone: false,
                    entered_water: scratch.pareto_water[st],
                    run_path: scratch.run_path[st],
                    boost: 0, x6: Default::default(),
                });
            }
        }
    }

    let fwd_end_idx = out.len();

    if eff_walk > 0 && eff_walk >= stand_cost {
        run_longest_path_dijkstra(
            board,
            mech,
            start_idx,
            stand_cost,
            eff_walk,
            max_elev,
            hip_or_leg_restricted,
            false,
            true,
            scratch,
        );
        for h_idx in 0..n_hexes {
            if scratch.occupied_any[h_idx] {
                continue;
            }
            let x = (h_idx % (board.width as usize)) as i16;
            let y = (h_idx / (board.width as usize)) as i16;
            let dest = Coord::new(x, y);
            for slot in 0..6 {
                let st = h_idx * 6 + slot;
                let fac = scratch.pareto_facing[st];
                let mp = scratch.pareto_mp[st];
                if mp == u8::MAX {
                    continue;
                }
                let hexes = scratch.pareto_hexes[st].max(0) as u8;
                if !attempt_stand && h_idx == start_idx && fac == mech.facing && hexes == 0 {
                    continue;
                }
                let dup = out[1..fwd_end_idx].iter().any(|c| {
                    c.mode == MoveMode::Walk
                        && !c.end_prone
                        && c.dest == dest
                        && c.facing == fac
                        && c.hexes_moved == hexes
                });
                if dup {
                    continue;
                }
                scratch.full_hazards.resize(out.len(), 0);
                scratch.full_hazards.push(scratch.pareto_haz[st]);
                out.push(MoveCandidate {
                    dest,
                    facing: fac,
                    mode: MoveMode::Walk,
                    hexes_moved: hexes,
                    mp_spent: mp,
                    heat: 1,
                    attempt_stand,
                    end_prone: false,
                    entered_water: scratch.pareto_water[st],
                    run_path: scratch.run_path[st],
                    boost: 0, x6: Default::default(),
                });
            }
        }
    }

    if let Some(step) = minimum_forward(board, mech, &scratch.occupied_any, max_elev) {
        let index = add_minimum_step(out, step);
        scratch.full_hazards.resize(out.len(), 0);
        scratch.full_hazards[index] = u8::from(step.entered_water);
    }
    emit_jump_moves(board, mech, eff_jump, scratch, out);
    append_jump_in_place(board, mech, eff_jump, out); // Core p.50
}

/// Hexes and facings an unmoved unit can reach: `out_facing_mask[hex_idx]` is a 6-bit mask of legal end facings.
pub fn compute_unit_reach(
    board: &Board,
    mechs: &[Mech],
    mech_idx: usize,
    scratch: &mut MoveScratch,
    out_facing_mask: &mut Vec<u8>,
) {
    if let Some((b, ms)) = crate::bldmove6::reach_view(board, mechs, mech_idx) {
        return compute_unit_reach(&b, &ms, mech_idx, scratch, out_facing_mask);
    }
    let n_hexes = (board.width as usize) * (board.height as usize);
    out_facing_mask.resize(n_hexes, 0);
    out_facing_mask.fill(0);

    let mech = &mechs[mech_idx];
    if !mech.alive {
        return;
    }
    let start_idx = board.index(mech.pos);
    out_facing_mask[start_idx] |= 1u8 << (mech.facing % 6);

    if mech.is_immobile() || mech.stuck {
        return;
    }

    let eff_walk = mech.effective_walk_mp();
    let eff_run = mech.effective_run_mp();
    let eff_jump = launch_mp(mech, crate::bldbridge6::underfoot(board, mech));
    if eff_walk == 0 && eff_jump == 0 {
        return;
    }

    prepare_occupancy(board, mechs, mech_idx, scratch);
    let hip_or_leg_restricted = mech.has_hip_or_leg_level_restriction();
    let max_elev: i8 = if hip_or_leg_restricted { 1 } else { 2 };

    if mech.prone {
        let turn_limit = if mech.has_destroyed_gyro() { eff_walk.min(1) } else { eff_walk };
        for df in [-1i8, 1i8, -2i8, 2i8, 3i8] {
            if mech.turn_cost(df) <= turn_limit
                || (crate::move_rules::on(crate::move_rules::PRONE_RUN_TURN) && !mech.has_destroyed_gyro() && mech.turn_cost(df) <= eff_run)
            {
                let nf = rotate_facing(mech.facing, df);
                out_facing_mask[start_idx] |= 1u8 << nf;
            }
        }
        if !crate::move_window::can_attempt_stand(mech) || (eff_walk < 2 && eff_run < 2) {
            return;
        }
    }

    let stand_cost: u8 = if mech.prone { 2 } else { 0 };

    if eff_run > 0 && eff_run >= stand_cost {
        run_longest_path_dijkstra(
            board,
            mech,
            start_idx,
            stand_cost,
            eff_run,
            max_elev,
            hip_or_leg_restricted,
            true,
            false,
            scratch,
        );
        for h_idx in 0..n_hexes {
            if scratch.occupied_any[h_idx] {
                continue;
            }
            let mut mask = 0u8;
            for slot in 0..6 {
                let st = h_idx * 6 + slot;
                if scratch.pareto_mp[st] != u8::MAX {
                    mask |= 1u8 << scratch.pareto_facing[st];
                }
            }
            out_facing_mask[h_idx] |= mask;
        }
    }

    if eff_walk > 0 && eff_walk >= stand_cost {
        run_longest_path_dijkstra(
            board,
            mech,
            start_idx,
            stand_cost,
            eff_walk,
            max_elev,
            hip_or_leg_restricted,
            false,
            true,
            scratch,
        );
        for h_idx in 0..n_hexes {
            if scratch.occupied_any[h_idx] {
                continue;
            }
            let mut mask = 0u8;
            for slot in 0..6 {
                let st = h_idx * 6 + slot;
                if scratch.pareto_mp[st] != u8::MAX {
                    mask |= 1u8 << scratch.pareto_facing[st];
                }
            }
            out_facing_mask[h_idx] |= mask;
        }
    }

    if let Some(step) = minimum_forward(board, mech, &scratch.occupied_any, max_elev) {
        out_facing_mask[board.index(step.dest)] |= 1u8 << step.facing;
    }
    if eff_jump > 0 && !mech.prone {
        prepare_jump_paths(board, mech.pos, eff_jump, scratch);
        let jump_i32 = eff_jump as i32;
        let min_x = (mech.pos.x - eff_jump as i16).max(0);
        let max_x = (mech.pos.x + eff_jump as i16).min(board.width - 1);
        let min_y = (mech.pos.y - eff_jump as i16).max(0);
        let max_y = (mech.pos.y + eff_jump as i16).min(board.height - 1);

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dest = Coord::new(x, y);
                let dist = mech.pos.distance(dest);
                if dist <= 0 || dist > jump_i32 {
                    continue;
                }
                let d_idx = board.index(dest);
                if scratch.occupied_any[d_idx] {
                    continue;
                }
                if scratch.jump_parent[d_idx] == u8::MAX || board.hexes[d_idx].pit {
                    continue;
                }
                out_facing_mask[d_idx] |= if mech.has_mechanical_jump() { 1 << mech.facing } else { 0x3F };
            }
        }
    }
}

// Continue an interrupted command. MP, heat and hexes are cumulative.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    pub actor: usize,
    pub paid: u8,
    pub mode: MoveMode,
    pub backward: bool,
}

impl Window {
    fn limit(&self, m: &Mech) -> u8 {
        match self.mode {
            MoveMode::Walk => m.effective_walk_mp(),
            MoveMode::Run => m.effective_run_mp(),
            _ => self.paid,
        }
    }

    pub(crate) fn menu(&self, state: &crate::combat::GameState, out: &mut Vec<MoveCandidate>) {
        out.clear();
        let m = &state.mechs[self.actor];
        assert!(m.prone && !m.is_immobile());
        let left = self.limit(m).saturating_sub(self.paid);
        let stop = MoveCandidate {
            dest: m.pos,
            facing: m.facing,
            mode: self.mode,
            mp_spent: self.paid,
            hexes_moved: m.hexes_moved,
            heat: m.movement_heat,
            attempt_stand: false,
            end_prone: true,
            entered_water: false,
            boost: 0,
            run_path: RunPath::default(), x6: Default::default(),
        };
        out.push(stop);
        for offset in [-1i8, 1, -2, 2, 3] {
            let cost = m.turn_cost(offset);
            if cost <= left && (!m.has_destroyed_gyro() || cost == 1) {
                out.push(MoveCandidate {
                    facing: rotate_facing(m.facing, offset),
                    mp_spent: self.paid + cost,
                    ..stop
                });
            }
        }
        if left < 2 || !crate::move_window::can_attempt_stand(m) {
            return;
        }
        let shifts = crate::quad6::shifts(m);
        for offset in 0..6 {
            let face = (m.facing + offset) % 6;
            let rise = MoveCandidate {
                facing: face,
                mp_spent: self.paid + 2,
                attempt_stand: true,
                end_prone: false,
                run_path: RunPath::start(true, face),
                ..stop
            };
            out.push(rise);
            if left < 3 {
                continue;
            }
            // A paid turn made before rising affects the facing if the stand fails.
            if offset == 1 || offset == 5 {
                out.push(MoveCandidate {
                    mp_spent: self.paid + 3,
                    ..rise
                });
            }
            for way in 0..2 + shifts.len() {
                let shift = way.checked_sub(2).map(|k| shifts[k]);
                let back = shift.map_or(way == 1, |s| s.back);
                if back && self.mode == MoveMode::Run {
                    continue;
                }
                let next = match shift {
                    None => m.pos.neighbor(if back { opposite_facing(face) } else { face }),
                    Some(s) => s.to(m.pos, face),
                };
                let board = &state.board;
                if !board.in_bounds(next) || state.mechs.iter().any(|u| u.pos == next && crate::displace::occupies_ground(u)) {
                    continue;
                }
                let a = board.get(m.pos);
                let b = board.get(next);
                let limited = m.has_hip_or_leg_level_restriction();
                if back && !reverse_allowed(board, (m.pos, a), (next, b), limited) {
                    continue;
                }
                let Some(cost) = ordinary_step(board, (m.pos, a), (next, b), if limited { 1 } else { 2 }, m) else {
                    continue;
                };
                let cost = cost + if shift.is_some() { crate::quad6::Shift::EXTRA } else { 0 };
                // Into a building or onto a bridge only in a new order (`move_window`, `bldmove6::menu`).
                if cost > left - 2 || b.building_class != 0 || board.has_bld() && board.bld(next).class != 0 {
                    continue;
                }
                let history = match shift {
                    None if back => rise.run_path.backward(2),
                    None => rise.run_path.forward(2),
                    Some(s) => s.extend(rise.run_path, 2),
                };
                let count = if back == self.backward {
                    m.hexes_moved + 1
                } else {
                    1
                };
                out.push(MoveCandidate {
                    dest: next,
                    mp_spent: self.paid + 2 + cost,
                    hexes_moved: count,
                    entered_water: b.water > 0,
                    run_path: history,
                    ..rise
                });
            }
        }
    }
}

pub(crate) fn commit_windowed(
    state: &mut crate::combat::GameState,
    id: usize,
    command: MoveCandidate,
    pending: &mut Option<Window>,
    paid_total: &mut u8,
) -> bool {
    let prior = pending.take();
    let before = state.mechs[id];
    let mut segment = command;
    let already = prior.map_or(0, |w| w.paid);
    let mut turned = 0;
    if let Some(window) = prior {
        assert_eq!(window.actor, id);
        assert_eq!(window.mode, command.mode);
        if !command.attempt_stand {
            // A stop or a paid prone turn must not rerun terrain checks.
            state.mechs[id].facing = command.facing;
            *paid_total = command.mp_spent;
            return true;
        }
        if command.dest == before.pos && command.mp_spent == already + 3 {
            turned = 1;
            state.mechs[id].facing = command.facing;
        }
        segment.mp_spent -= already + turned;
        segment.hexes_moved = u8::from(command.dest != before.pos);
    }
    let mut paid = 0;
    crate::combat::apply_move_segment(
        &mut state.board,
        &mut state.mechs,
        id,
        segment,
        &mut state.rng,
        &mut paid,
    );
    let actor = &mut state.mechs[id];
    let total = already + turned + paid;
    *paid_total = total;
    if prior.is_some() {
        actor.hexes_moved = if actor.pos == before.pos {
            before.hexes_moved
        } else {
            command.hexes_moved
        };
    }
    let fall = actor.prone && (!before.prone || command.attempt_stand);
    // Core pp.90, 127, 238. A new leg loss ends this turn's movement at once.
    let lost_leg = crate::quad6::legs_lost(actor) > crate::quad6::legs_lost(&before);
    if !fall
        || lost_leg
        || actor.is_immobile()
        || total >= actor.effective_run_mp()
        || !matches!(actor.move_mode, MoveMode::Walk | MoveMode::Run)
    {
        return true;
    }
    let mut back = prior.is_some_and(|w| w.backward);
    for (to, _, reverse, slot) in
        segment
            .run_path
            .steps(before.pos, before.facing, segment.attempt_stand)
    {
        if slot >= paid {
            break;
        }
        if to == actor.pos {
            back = reverse;
        }
    }
    // The new command starts from the current position and paid MP; it never repeats the move that led to the fall.
    *pending = Some(Window {
        actor: id,
        paid: total,
        mode: actor.move_mode,
        backward: back,
    });
    false
}

#[cfg(test)]
#[test]
fn mek_b_long_route_preserves_the_last_step_and_turn() {
    let path = RunPath::start(false, 0).forward(0).turn(32, 1).backward(39);
    let from = Coord::new(4, 4);
    let steps: Vec<_> = path.steps(from, 0, false).collect();
    assert_eq!(steps, [(from.neighbor(0), 0, false, 0), (from.neighbor(0).neighbor(4), 1, true, 39)]);
    assert_eq!(path.end_facing(0), 1);
    assert_eq!(path.segment(1, true), 2);
}

#[cfg(test)]
#[path = "path_walk_checks.rs"]
mod path_walk_checks;
