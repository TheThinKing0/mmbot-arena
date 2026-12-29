//! Jumps through civilian buildings (Core p.132). Their other rules, and those of Castles Brian, are in the class table
//! (`bld6::row`), in `bldfall6` and in `bldmove6`.
use crate::bld6::{self, BRIDGE, CIVILIAN, INSIDE};
use crate::bldmove6::come_down;
use crate::hex::{Board, Coord};
use crate::mech::Mech;
use crate::rng::Rng;
use crate::movement::MoveCandidate;
use crate::x6::Site;

#[inline]
pub fn is_civilian(h: Site) -> bool {
    h.bld.class == CIVILIAN && h.bld.kind != BRIDGE
}

/// The level a jump path must clear in this hex: the roof or deck, but the ground of a civilian hex (pp.50, 132).
fn jump_level(h: Site) -> i8 {
    if h.bld.class == 0 || is_civilian(h) {
        h.floor_elevation()
    } else {
        h.elevation + if h.bld.kind == BRIDGE { h.bld.deck } else { h.bld.levels } as i8
    }
}

/// p.132, reading BLD-M3: the first hex of a jump out of a building has no building, wall or bridge.
fn shuts_in(board: &Board, m: &Mech, first: Coord) -> bool {
    m.x6().stand == INSIDE && board.bld(first).class != 0
}

/// p.132: a death from above destroys the civilian buildings it goes through on its way to `dest`, the hex beside its target.
/// It does not land there, so a building low enough to jump over stands.
pub(crate) fn jump_through(board: &mut Board, mechs: &mut [Mech], idx: usize, mv: &MoveCandidate, rng: &mut Rng) {
    let dest = mv.dest;
    if !board.has_bld() || !mechs[idx].alive {
        return;
    }
    let m = mechs[idx];
    let mp = crate::movement::launch_mp(&m, crate::bldbridge6::underfoot(board, &m));
    let ceiling = i32::from(bld6::floor(board, &m)) + i32::from(mp);
    for c in selected_breaks(board, &m, mp, mv) {
        if c == dest && i32::from(bld6::floor_at(board, c, bld6::ROOF)) <= ceiling {
            continue;
        }
        come_down(board, mechs, c, rng);
    }
}

/// One shortest path per distinct set of civilian buildings destroyed. At each step at
/// most two neighbours shorten the remaining distance. Keep one bit per step, low
/// bit first. The last step has only one possible direction, leaving room for +1
/// to distinguish an explicit path from the legacy empty record.
#[derive(Default)]
struct Path {
    at: Coord,
    broken: Vec<Coord>,
    bits: u32,
}

fn towards(at: Coord, dest: Coord) -> impl Iterator<Item = (u8, Coord)> {
    let d = at.distance(dest);
    (0..6).map(move |dir| (dir, at.neighbor(dir))).filter(move |(_, c)| c.distance(dest) + 1 == d)
}

/// Exact directions for the kit and for replay. Return no route for a malformed mark.
pub fn directions(mut at: Coord, mv: &MoveCandidate) -> Option<Vec<u8>> {
    let mut bits = mv.jump_route().checked_sub(1)?;
    let mut path = Vec::new();
    while at != mv.dest {
        let (dir, next) = towards(at, mv.dest).nth((bits & 1) as usize)?;
        bits >>= 1;
        path.push(dir);
        at = next;
    }
    (bits == 0).then_some(path)
}

fn paths(board: &Board, m: &Mech, mp: u8, dest: Coord, approach: bool) -> Vec<Path> {
    let ceiling = i32::from(bld6::floor(board, m)) + i32::from(mp);
    let far = m.pos.distance(dest);
    let mut layer = vec![Path { at: m.pos, ..Default::default() }];
    for r in 1..=far {
        let mut next: Vec<Path> = vec![];
        for p in layer {
            for (choice, (_, n)) in towards(p.at, dest).enumerate() {
                if !board.in_bounds(n) || r == 1 && shuts_in(board, m, n) { continue; }
                let h = board.site(n);
                let below = n == dest && h.bld.class != 0 && h.bld.kind == BRIDGE;
                if !below && i32::from(jump_level(h)) > ceiling { continue; }
                let mut broken = p.broken.clone();
                if is_civilian(h) && (n == dest && !approach || i32::from(h.elevation) + i32::from(h.bld.levels) > ceiling) {
                    broken.push(n);
                }
                if !next.iter().any(|q| q.at == n && q.broken == broken) {
                    next.push(Path { at: n, broken, bits: p.bits | ((choice as u32) << (r - 1)) });
                }
            }
        }
        layer = next;
    }
    layer
}

/// The unmarked route used by old records. A new menu names every consequential path.
pub fn jump_breaks(board: &Board, m: &Mech, mp: u8, dest: Coord) -> Vec<Coord> {
    if !has_civilians(board) { return vec![]; }
    paths(board, m, mp, dest, false).into_iter().min_by_key(|p| p.broken.len()).map_or_else(Vec::new, |p| p.broken)
}

fn has_civilians(board: &Board) -> bool {
    board.has_bld() && (0..board.hexes.len()).any(|i| {
        let b = board.bld_at(i);
        b.class == CIVILIAN && b.kind != BRIDGE
    })
}

pub(crate) fn selected_breaks(board: &Board, m: &Mech, mp: u8, mv: &MoveCandidate) -> Vec<Coord> {
    let Some(dirs) = directions(m.pos, mv) else { return jump_breaks(board, m, mp, mv.dest) };
    let ceiling = i32::from(bld6::floor(board, m)) + i32::from(mp);
    let mut at = m.pos;
    dirs.into_iter().filter_map(|d| {
        at = at.neighbor(d);
        let h = board.site(at);
        (is_civilian(h) && (at == mv.dest && mv.run_path.attack().is_none()
            || i32::from(h.elevation) + i32::from(h.bld.levels) > ceiling)).then_some(at)
    }).collect()
}

pub(crate) fn expand(board: &Board, mechs: &[Mech], idx: usize, moves: &mut Vec<MoveCandidate>) {
    if !has_civilians(board) { return; }
    let m = &mechs[idx];
    let mut variants = vec![];
    for mv in moves.iter_mut().filter(|mv| mv.mode == crate::mech::MoveMode::Jump) {
        let origin = crate::map_entry::at_origin_beside(board, m, mv, mechs).map_or(*m, |(u, _)| u);
        if !board.in_bounds(origin.pos) || origin.pos.distance(mv.dest) < 2 { continue; }
        let mp = crate::movement::launch_mp(&origin, crate::bldbridge6::underfoot(board, &origin));
        let routes = paths(board, &origin, mp, mv.dest, mv.run_path.attack().is_some());
        if routes.len() < 2 { continue; }
        mv.set_jump_route(routes[0].bits + 1);
        for p in &routes[1..] {
            let mut extra = *mv;
            extra.set_jump_route(p.bits + 1);
            variants.push(extra);
        }
    }
    moves.extend(variants);
}
