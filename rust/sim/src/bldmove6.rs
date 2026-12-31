//! Movement into, through and over structures (Core pp.46, 53, 122, 131-135, 239): menus, resolution, values.
//!
//! A search runs on a copy of the board in which every hex is the surface the unit would stand on there (`surface`,
//! `Board::on_surfaces`); the searches themselves know no buildings, `has_bld()` is false on the copy. The resolver walks the chosen
//! path on the real board, hex by hex.
use crate::bld6::{self, stand_on, Place, BRIDGE, CASTLE_BRIAN, CIVILIAN, DECK, GROUND, INSIDE, LIGHT, READ, ROOF, STANDARD, UNDER, WALL};
use crate::bldbridge6::{self, covered};
use crate::bldfall6;
use crate::combat::{apply_fall, prob_2d6, roll_psr_at};
use crate::ground;
use crate::hex::{Board, Coord, Hex};
use crate::mech::{Mech, MoveMode};
use crate::movement::{self, plain_step, MoveCandidate, MoveScratch, RunPath};
use crate::rng::Rng;
use crate::move_window::{mode_limit, Seed};
use crate::terrain6;
use crate::x6::{Bld, MoveX6, Site, EXITS_UNKNOWN, NO_EXITS};

/// `Bld::kind` of a hex in a search copy: its surface is a roof or wall top, a deck, or a deck flush with dry ground, which
/// is a road and no roof (p.53).
const ON_ROOF: u8 = 3;
const ON_DECK: u8 = 4;
const ON_ROAD: u8 = 5;
/// A level no jump clears.
const CLOSED: i8 = 100;
const RUN_HEAT: u8 = 2;

// ---- surfaces and steps ----

/// The hex as a unit with this `stand` finds it: a roof or deck is bare pavement at its own level (p.134).
pub fn surface(h: Site, stand: u8) -> Site {
    let kind = match stand {
        ROOF => ON_ROOF,
        DECK if h.bld.deck > 0 || h.water > 0 => ON_DECK,
        DECK => ON_ROAD,
        _ => return Site { hex: covered(h, stand), ..h },
    };
    // A deck leads where the bridge's own exits say, not where the road below it does.
    let exits = match (h.exits, h.bld.exits) {
        (NO_EXITS, _) => NO_EXITS,
        (_, named) if stand == DECK && named != 0 => named,
        _ => EXITS_UNKNOWN,
    };
    Site { hex: Hex { road: true, ..covered(h, stand) }, bld: Bld { kind, ..h.bld }, exits, ..h }
}

pub(crate) fn raised_surface(h: Site) -> bool {
    match mark(h) {
        ON_DECK => h.bld.deck > 0,
        ON_ROOF => h.bld.levels > 0,
        _ => false,
    }
}

fn mark(h: Site) -> u8 {
    if h.bld.class != 0 && h.bld.kind >= ON_ROOF { h.bld.kind } else { 0 }
}

/// A building hex, no wall and no bridge, to be entered at its ground level.
fn building(h: Site) -> bool {
    h.bld.class != 0 && (h.bld.kind == STANDARD || crate::bldcivil6::is_civilian(h))
}

/// A building that takes an entry roll (p.133).
fn forced(h: Site) -> bool {
    building(h) && (LIGHT..CASTLE_BRIAN).contains(&h.bld.class)
}

/// pp.132-133: the building class is one the 'Mech may enter; active triple-strength myomer counts as one weight class more.
pub fn may_force(m: &Mech, class: u8) -> bool {
    let entry = bld6::row(class).entry;
    entry != bld6::NO_ENTRY && bld6::weight_class(m.tonnage) + u8::from(m.tsm_active()) >= entry
}

/// MP of a ground step into a hex's own ground level, without the weight gate: what the hex holds, and 1 MP more for a building
/// (pp.47, 132; ruling TER-R5: rough, rubble and woods beside the building add up), which a superheavy does not pay (p.241).
fn ground_cost(from: Site, to: Site, max_elev: i8, m: &Mech) -> Option<u8> {
    let (a, b) = terrain6::meet(from, to);
    let cost = plain_step(a, Hex { building_class: 0, building_height: 0, ..b }, max_elev, m)?;
    Some(cost + u8::from(building(to) && !m.is_superheavy()) - terrain6::relief(from, to))
}

/// The step from one surface to another, with or without a structure in either hex; `None` if it is closed to `m`.
pub(crate) fn step(from: Site, to: Site, max_elev: i8, m: &Mech) -> Option<u8> {
    if to.hex.impassable {
        return None;
    }
    let (a, b) = (mark(from), mark(to));
    if a == ON_ROOF || b == ON_ROOF {
        // p.134; BLD-M2: a deck beside a roof is one too
        if [a, b].iter().any(|&k| k == 0 || k == ON_ROAD) || (b == ON_ROOF && to.bld.class == CIVILIAN) {
            return None;
        }
        return match from.elevation - to.elevation {
            0 => Some(1),
            1 => Some(READ.descent_mp),
            _ => None,
        };
    }
    // A shallow approach can force the first hex onto the deck even on
    // the underpass search. Turning climb mode off mid-span does not move
    // a Mek through that deck when the water gets deeper.
    if a == ON_DECK && bldbridge6::is_bridge(to) && from.bld.span == to.bld.span && crate::stability() {
        return None;
    }
    let closed = to.bld.class > CIVILIAN && to.bld.kind == WALL
        || building(to) && (!may_force(m, to.bld.class) || roof_ahead(from, to))
        || bldbridge6::is_bridge(to) && !bldbridge6::clears(to, false);
    if closed { None } else { ground_cost(from, to, max_elev, m) }
}

/// BLD-M2: from the deck `from` a step reaches the roof of `to`.
fn roof_ahead(from: Site, to: Site) -> bool {
    mark(from) == ON_DECK && (0..=1).contains(&(i32::from(from.elevation) - i32::from(bld6::hex_floor(to, ROOF))))
}

/// `movement::reverse_allowed` for two surfaces: no backward level change on roofs (p.134).
pub(crate) fn reverse(from: Site, to: Site, restricted: bool) -> bool {
    let change = from.floor_elevation().abs_diff(to.floor_elevation());
    if mark(from) == ON_ROOF || mark(to) == ON_ROOF { change == 0 } else { change <= u8::from(!restricted) }
}

/// Whether one of the hexes has a structure.
#[inline(always)]
pub(crate) fn asks(from: Site, to: Site) -> bool {
    (from.bld.class | to.bld.class) != 0
}

/// Where a ground step from the surface `from` ends in the hex `to`; `under`: under the bridge there and not over it. A path has
/// one reading only.
pub fn next_stand(from: Site, to: Site, under: bool) -> u8 {
    if to.bld.class == 0 {
        return GROUND;
    }
    if to.bld.kind == BRIDGE {
        return if under { UNDER } else { DECK };
    }
    if mark(from) == ON_ROOF || roof_ahead(from, to) { ROOF } else { INSIDE }
}

/// `stand` of a unit; one placed in a structure hex without it is at the ground level.
fn own_stand(board: &Board, m: &Mech) -> u8 {
    if m.x6().stand == GROUND { bld6::ground_stand(board.site(m.pos)) } else { m.x6().stand }
}

/// The bridges a path has met, in order, the one of its first hex (a walk onto the map: its entry hex) included. `RunPath::under` has
/// one bit for each: `bldbridge6::routes` takes a bridge over or under as a whole.
struct Met(Vec<u8>);

impl Met {
    fn new(first: Site) -> Self {
        let mut met = Self(vec![]);
        met.place(first);
        met
    }

    fn place(&mut self, h: Site) -> Option<usize> {
        if !bldbridge6::is_bridge(h) {
            return None;
        }
        self.0.iter().position(|&s| s == h.bld.span).or_else(|| {
            self.0.push(h.bld.span);
            Some(self.0.len() - 1)
        })
    }

    /// Whether the path goes under the bridge of `h`.
    fn under(&mut self, h: Site, path: RunPath) -> bool {
        self.place(h).is_some_and(|k| k < RunPath::MAX_BRIDGES && path.under() >> k & 1 != 0) && bldbridge6::clears(h, false)
    }
}

/// Where a walk onto the map starts in the edge hex `e`.
pub fn edge_stand(board: &Board, e: Coord, mv: &MoveCandidate) -> u8 {
    let h = board.site(e);
    next_stand(terrain6::outside(h), h, Met(vec![]).under(h, mv.run_path))
}

/// A civilian entry never consumes bit zero of the forced-entry mask.
pub fn forced_edge(board: &Board, e: Coord, mv: &MoveCandidate) -> bool {
    forced(board.site(e)) && edge_stand(board, e, mv) == INSIDE
}

/// The cost of entering the edge hex on the chosen surface.
pub(crate) fn edge_cost(board: &Board, m: &Mech, e: Coord, mv: &MoveCandidate) -> Option<u8> {
    if !board.has_bld() || board.bld(e).class == 0 {
        return crate::map_entry::entry_cost(board, m, e);
    }
    let to = surface(board.site(e), edge_stand(board, e, mv));
    step(terrain6::outside(to), to, if m.has_hip_or_leg_level_restriction() { 1 } else { 2 }, m)
}

/// A unit about to walk onto the map as it stands in the edge hex of `mv`; else the unit itself.
fn walker<'a>(board: &Board, m: &'a Mech, mv: &MoveCandidate) -> (Walker<'a>, Option<Coord>) {
    match crate::map_entry::at_origin(board, m, mv) {
        Some((mut u, e)) => {
            stand_on(&mut u, edge_stand(board, e, mv));
            (Walker::Entered(Box::new(u)), Some(e))
        }
        None => (Walker::Same(m), None),
    }
}

/// Almost always the unit itself, which is not copied.
enum Walker<'a> {
    Same(&'a Mech),
    Entered(Box<Mech>),
}
impl std::ops::Deref for Walker<'_> {
    type Target = Mech;
    #[inline]
    fn deref(&self) -> &Mech {
        match self { Self::Same(m) => m, Self::Entered(m) => m }
    }
}

/// One step of a path, both hexes as surfaces.
#[derive(Clone, Copy)]
pub struct Stage {
    pub hex: Coord,
    pub from: Site,
    pub to: Site,
    pub stand: u8,
    pub facing: u8,
    pub back: bool,
    /// MP spent before the step.
    pub slot: u8,
    /// Under the bridge of the hex.
    pub under: bool,
    /// The step's bit in `RunPath::fails`, if it takes an entry roll. Bit 0 is the first hex of the path if that is such a building:
    /// a walk onto the map enters it, any other path has it to itself.
    pub entry: Option<usize>,
}

/// The steps of `mv` as `m`, on the map, would walk them now.
pub fn stages(board: &Board, m: &Mech, mv: &MoveCandidate) -> Vec<Stage> {
    stages_of(board, m, mv).collect()
}

/// The same one after another, without a list.
fn stages_of<'a>(board: &'a Board, m: &Mech, mv: &MoveCandidate) -> impl Iterator<Item = Stage> + use<'a> {
    let path = mv.run_path;
    let own = own_stand(board, m);
    let mut from = surface(board.site(m.pos), own);
    let mut met = Met::new(board.site(m.pos));
    let mut entries = usize::from(own == INSIDE && forced(from));
    path.steps(m.pos, m.facing, mv.attempt_stand).map(move |(hex, facing, back, slot)| {
        let h = board.site(hex);
        let under = met.under(h, path);
        let stand = next_stand(from, h, under);
        let to = surface(h, stand);
        let entry = (stand == INSIDE && forced(to)).then_some(entries);
        entries += usize::from(entry.is_some());
        let s = Stage { hex, from, to, stand, facing, back, slot, under, entry };
        from = to;
        s
    })
}

/// Buildings that a unit on the map walks into on this path, each hex counted once a step.
pub fn built_steps(board: &Board, m: &Mech, mv: &MoveCandidate) -> usize {
    if !board.has_bld() || m.walk_on != 0 || !matches!(mv.mode, MoveMode::Walk | MoveMode::Run) {
        return 0;
    }
    stages_of(board, m, mv).filter(|s| s.stand == INSIDE).count()
}

fn fails_there(mv: &MoveCandidate, entry: Option<usize>) -> bool {
    entry.is_some_and(|k| k < RunPath::MAX_ENTRIES && mv.run_path.fails() >> k & 1 != 0)
}

// ---- search copies ----

/// The surface of every hex, once for each ground search: a bridge is taken over or under as a whole (`bldbridge6::routes`),
/// and a building that a deck leads onto is a roof in one search and entered in another.
fn layers(board: &Board, m: &Mech) -> Vec<Vec<u8>> {
    let (n, start, own) = (board.hexes.len(), board.index(m.pos), own_stand(board, m));
    let sites: Vec<Site> = (0..n).map(|i| board.site(coord(board, i))).collect();
    let fixed = |mut v: Vec<u8>| {
        if m.walk_on == 0 {
            v[start] = own;
        }
        v
    };
    if board.spans().is_empty() {
        let up = |h: Site| own == ROOF && h.bld.class != 0 && h.bld.kind != BRIDGE;
        return vec![fixed(sites.iter().map(|&h| if up(h) { ROOF } else { bld6::ground_stand(h) }).collect())];
    }
    let off_map = terrain6::outside(Site::bare(Hex::default()));
    let reach = m.effective_walk_mp().max(crate::boosters::run_mp(m, 2));
    let mut out: Vec<Vec<u8>> = vec![];
    for under in bldbridge6::routes(board, (m.walk_on == 0).then_some(m.pos), i32::from(reach)) {
        let below = |h: Site| bldbridge6::is_bridge(h) && under.contains(&h.bld.span) && bldbridge6::clears(h, false);
        // Of each hex: reached at its ground level or on a deck, reached on its roof.
        let mut seen = vec![[false; 2]; n];
        let mut queue: Vec<Place> = if m.walk_on == 0 {
            vec![(m.pos, own)]
        } else {
            let edge = crate::map_entry::edge_hexes(board, m.walk_on - 1);
            edge.into_iter().map(|e| (e, next_stand(off_map, sites[board.index(e)], below(sites[board.index(e)])))).collect()
        };
        for &(at, stand) in &queue {
            seen[board.index(at)][usize::from(stand == ROOF)] = true;
        }
        let mut next = 0;
        while next < queue.len() {
            let (at, stand) = queue[next];
            next += 1;
            let from = surface(sites[board.index(at)], stand);
            for c in (0..6).map(|d| at.neighbor(d)).filter(|&c| board.in_bounds(c)) {
                let h = sites[board.index(c)];
                let s = next_stand(from, h, below(h));
                let slot = &mut seen[board.index(c)][usize::from(s == ROOF)];
                if !*slot && step(from, surface(h, s), 2, m).is_some() {
                    *slot = true;
                    queue.push((c, s));
                }
            }
        }
        let both = seen.iter().any(|s| s[0] && s[1]);
        for roofs in [true, false].into_iter().take(1 + usize::from(both)) {
            let stands = sites.iter().zip(&seen).map(|(&h, s)| {
                if s[1] && (roofs || !s[0]) { ROOF } else { next_stand(off_map, h, below(h)) }
            });
            let stands = fixed(stands.collect());
            if !out.contains(&stands) {
                out.push(stands);
            }
        }
    }
    out
}

fn coord(board: &Board, i: usize) -> Coord {
    Coord::new((i % board.width as usize) as i16, (i / board.width as usize) as i16)
}

/// Where a jump ends in each hex: on a roof, never inside a building (p.132), but at the ground level of a civilian one.
fn landings(board: &Board, m: &Mech) -> Vec<u8> {
    let mut v: Vec<u8> = (0..board.hexes.len()).map(|i| match (board.bld_at(i).class, board.bld_at(i).kind) {
        (0, _) => GROUND,
        (_, BRIDGE) => DECK,
        (CIVILIAN, _) => INSIDE,
        _ => ROOF,
    }).collect();
    if m.walk_on == 0 {
        v[board.index(m.pos)] = own_stand(board, m);
    }
    v
}

fn flat_board(board: &Board, stands: &[u8]) -> Board {
    board.on_surfaces(|i, h| surface(h, stands[i]))
}

/// `flat_board`, shared by the menus of units that find the same surfaces.
fn flat_kept(board: &Board, stands: &[u8]) -> Board {
    const MOST: usize = 16;
    thread_local! { static FLAT: std::cell::RefCell<Vec<(Board, Vec<u8>, Board)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    FLAT.with(|f| {
        let f = &mut *f.borrow_mut();
        if let Some(k) = f.iter().find(|k| k.1 == stands && crate::menu_memo::same_board(&k.0, board)) {
            return k.2.clone();
        }
        if f.len() == MOST { f.remove(0); }
        f.push((board.clone(), stands.to_vec(), flat_board(board, stands)));
        f[f.len() - 1].2.clone()
    })
}

/// The units on the surfaces of `stands`; those on another floor of their hex count as not on the map. `idx`: the unit that moves.
fn flat_units(board: &Board, mechs: &[Mech], idx: Option<usize>, stands: &[u8]) -> Vec<Mech> {
    let mut ms = mechs.to_vec();
    for (i, o) in ms.iter_mut().enumerate() {
        // A unit that left the map or was pushed off it keeps a place outside.
        if Some(i) != idx && o.walk_on == 0 && (!board.in_bounds(o.pos) || {
            let there = (o.pos, stands[board.index(o.pos)]);
            // Core p.241: a superheavy that reaches through the roof keeps others off it, and stays out below a unit on such a roof.
            let through = there.1 == ROOF && crate::bldsight6::fills_roof(board, o)
                || there.1 == INSIDE && bld6::place(o).1 == ROOF && idx.is_some_and(|k| mechs[k].is_superheavy()) && board.bld(o.pos).levels < 3;
            !through && !bld6::same_place(board, bld6::place(o), there)
        }) {
            o.walk_on = 1;
        }
        stand_on(o, GROUND);
    }
    ms
}

/// The board a jump of `m` crosses.
pub fn jump_board(board: &Board, m: &Mech) -> Option<Board> {
    if !board.has_bld() {
        return None;
    }
    let mut b = flat_board(board, &landings(board, m));
    if m.walk_on == 0 && own_stand(board, m) == INSIDE {
        // p.132, BLD-M3: the first hex of the path is no building, wall or bridge
        for c in (0..6).map(|d| m.pos.neighbor(d)).filter(|&c| board.in_bounds(c)) {
            if board.bld(c).class != 0 {
                b.get_mut(c).elevation = CLOSED;
            }
        }
    }
    Some(b)
}

/// The board of a jump that ends under the bridge in `c`; it crosses other bridges at their decks.
pub fn jump_board_under(board: &Board, m: &Mech, c: Coord) -> Option<Board> {
    let mut b = jump_board(board, m)?;
    if b.get(c).elevation == CLOSED {
        return None;
    }
    b.put_surface(surface(board.site(c), UNDER));
    Some(b)
}

/// The board that the jump `mv` of a unit still off the map crosses, and the units `others` as they bar its entry hexes.
pub fn jump_on_view(board: &Board, m: &Mech, mv: &MoveCandidate, others: &[Mech]) -> Option<(Board, Vec<Mech>)> {
    if !board.has_bld() {
        return None;
    }
    let mut stands = landings(board, m);
    let flat = if mv.x6().stand == UNDER {
        stands[board.index(mv.dest)] = UNDER;
        jump_board_under(board, m, mv.dest)?
    } else {
        jump_board(board, m)?
    };
    Some((flat, flat_units(board, others, None, &stands)))
}

/// The board and units of an estimate that knows no floors (`movement::compute_unit_reach`).
pub(crate) fn reach_view(board: &Board, mechs: &[Mech], idx: usize) -> Option<(Board, Vec<Mech>)> {
    if !board.has_bld() || !mechs[idx].alive {
        return None;
    }
    let stands = layers(board, &mechs[idx]).swap_remove(0);
    Some((flat_board(board, &stands), flat_units(board, mechs, Some(idx), &stands)))
}

/// p.224: the level a jump onto the map starts from in the edge hex `e`, whose surface may be a roof.
#[inline]
pub(crate) fn edge_level(board: &Board, e: Coord) -> i8 {
    if !board.has_records() {
        return board.get(e).floor_elevation();
    }
    let h = board.site(e);
    match mark(h) {
        ON_ROOF => h.elevation - h.bld.levels as i8,
        ON_DECK | ON_ROAD => h.elevation - h.bld.deck as i8,
        _ => h.floor_elevation(),
    }
}

/// `count` on the board and unit for the counts of one path (`move_paths::path_psrs`, `ground::count` and its like): the hexes of the
/// path as surfaces, structures forgotten. `None` on a board without structures. The entry rolls of buildings are no part of those
/// counts: `risk` prices them.
///
/// One copy of the board serves every path: it is made once, and each path changes its own hexes and puts them back.
pub(crate) fn along<R>(board: &Board, m: &Mech, mv: &MoveCandidate, count: impl FnOnce(&Board, &Mech) -> R) -> Option<R> {
    if !board.has_bld() {
        return None;
    }
    let mut view = VIEW.with(|v| v.take()).filter(|v| crate::menu_memo::same_board(&v.0, board)).unwrap_or_else(|| {
        let mut bare = board.clone();
        bare.forget_structures();
        Box::new((board.clone(), bare, vec![]))
    });
    let (_, b, old) = &mut *view;
    let mut put = |s: Site| if s != board.site(s.at) || !old.is_empty() { old.push(b.put_ground(s)) };
    if mv.mode == MoveMode::Jump {
        if mv.run_path.attack().is_none() {
            put(surface(board.site(mv.dest), mv.x6().stand));
        }
    } else {
        let walker = walker(board, m, mv).0;
        if board.in_bounds(walker.pos) {
            put(surface(board.site(walker.pos), own_stand(board, &walker)));
        }
        if matches!(mv.mode, MoveMode::Walk | MoveMode::Run) {
            stages_of(board, &walker, mv).for_each(|s| put(s.to));
        }
    }
    let out = if m.x6().stand == GROUND { count(b, m) } else {
        let mut u = *m;
        stand_on(&mut u, GROUND);
        count(b, &u)
    };
    while let Some(s) = old.pop() {
        b.put_ground(s);
    }
    VIEW.with(|v| v.set(Some(view)));
    Some(out)
}

/// A board with structures, the same without them, and what a path has changed there.
type View = Box<(Board, Board, Vec<Site>)>;
thread_local! { static VIEW: std::cell::Cell<Option<View>> = const { std::cell::Cell::new(None) }; }

// ---- menus ----

/// Marks the bridges that `c`, found on the surfaces `stands`, goes under. False if the path cannot say it, or would be read back
/// another way.
fn mark_bridges(board: &Board, m: &Mech, c: &mut MoveCandidate, stands: &[u8]) -> bool {
    if board.spans().is_empty() {
        return true;
    }
    let entry = crate::map_entry::at_origin(board, m, c);
    let (at, facing) = entry.map_or((m.pos, m.facing), |(u, _)| (u.pos, u.facing));
    let mut met = Met(vec![]);
    let first = met.place(board.site(at));
    let mut under = if entry.is_some() && first.is_some() && stands[board.index(at)] == UNDER { 1u8 } else { 0 };
    for (hex, ..) in c.run_path.steps(at, facing, c.attempt_stand) {
        if let Some(k) = met.place(board.site(hex)) {
            if stands[board.index(hex)] == UNDER {
                if k >= RunPath::MAX_BRIDGES {
                    return false;
                }
                under |= 1 << k;
            }
        }
    }
    c.run_path = c.run_path.with_under(under);
    let (u, edge) = walker(board, m, c);
    edge.is_none_or(|e| u.x6().stand == stands[board.index(e)])
        && stages_of(board, &u, c).all(|s| s.stand == stands[board.index(s.hex)])
}

/// The menu of `movement::enumerate_moves` on a board with structures; false if the ordinary one serves.
pub(crate) fn menu(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>) -> bool {
    if !board.has_bld() {
        return false;
    }
    out.clear();
    let m = &mechs[idx];
    if !m.alive {
        return true;
    }
    let mut part = vec![];
    let all = layers(board, m);
    for (k, stands) in all.iter().enumerate() {
        movement::list_moves(&flat_kept(board, stands), &flat_units(board, mechs, Some(idx), stands), idx, scratch, &mut part);
        for c in part.iter_mut().filter(|c| c.mode != MoveMode::Jump) {
            if !mark_bridges(board, m, c, stands) {
                continue;
            }
            let entry = crate::map_entry::at_origin(board, m, c);
            let (at, facing) = entry.map_or((m.pos, m.facing), |(u, _)| (u.pos, u.facing));
            let path: Vec<usize> = entry.map(|(_, e)| e).into_iter()
                .chain(c.run_path.steps(at, facing, c.attempt_stand).map(|(hex, ..)| hex))
                // The place of the target too: another search may take its hex for a deck or a roof, where the target does not stand.
                .chain(c.run_path.attack().map(|(_, t)| mechs[t].pos))
                .map(|hex| board.index(hex)).collect();
            c.x6_mut().stand = stands[board.index(c.dest)];
            // An earlier search with the same surfaces along the path has found it, or a better one.
            let known = all[..k].iter().any(|old| path.iter().all(|&x| old[x] == stands[x]));
            if !known && crate::bldhit6::attack_open(board, mechs, m, c) {
                out.push(*c);
            }
        }
    }
    careful_entries(board, mechs, idx, out);
    with_failures(board, m, out);
    jumps(board, mechs, idx, scratch, out);
    jumps_under(board, mechs, idx, scratch, out);
    crate::bldcivil6::expand(board, mechs, idx, out);
    if m.walk_on != 0 {
        // p.39: without an entry by ground or jump the unit is lost
        if out.iter().any(|c| c.mode != MoveMode::Stationary) {
            out.retain(|c| c.mode != MoveMode::Stationary);
        } else if out.is_empty() {
            out.push(MoveCandidate {
                dest: m.pos, facing: m.facing, mode: MoveMode::Stationary, hexes_moved: 0, mp_spent: 0, heat: 0,
                attempt_stand: false, end_prone: false, entered_water: false, run_path: RunPath::default(), boost: 0,
                x6: Default::default(),
            });
        }
    }
    true
}

/// p.133: a failed entry roll on purpose is a choice for each building of the path: after each move its variants.
fn with_failures(board: &Board, m: &Mech, out: &mut Vec<MoveCandidate>) {
    let mut all = Vec::with_capacity(out.len());
    for c in out.iter() {
        all.push(*c);
        // p.241: a superheavy fails every entry roll as it is.
        if m.is_superheavy() || c.run_path.careful() || !matches!(c.mode, MoveMode::Walk | MoveMode::Run) {
            continue;
        }
        let entries = entry_bits(board, m, c);
        for pick in 1u32..1 << entries.len() {
            let fails = entries.iter().enumerate().filter(|(i, _)| pick >> i & 1 != 0).fold(0u16, |a, (_, k)| a | 1 << k);
            all.push(MoveCandidate { run_path: c.run_path.with_fails(fails), ..*c });
        }
    }
    *out = all;
}

/// The bits of the entry rolls of a move in `RunPath::fails`, in order.
fn entry_bits(board: &Board, m: &Mech, mv: &MoveCandidate) -> Vec<usize> {
    let (walker, edge) = walker(board, m, mv);
    let first = edge.filter(|&e| forced_edge(board, e, mv)).map(|_| 0);
    first.into_iter().chain(stages_of(board, &walker, mv).filter_map(|s| s.entry)).filter(|&k| k < RunPath::MAX_ENTRIES).collect()
}

/// p.133 (p.241: not for a superheavy): careful entry takes the whole Running move, straight ahead, as the first step.
fn careful_entries(board: &Board, mechs: &[Mech], idx: usize, out: &mut Vec<MoveCandidate>) {
    let m = &mechs[idx];
    let own = own_stand(board, m);
    if m.is_superheavy() || m.prone || m.stuck || m.walk_on != 0 || m.is_immobile() || m.mwin.is_some() || m.has_destroyed_gyro() || own == ROOF {
        return;
    }
    let dest = m.pos.neighbor(m.facing);
    let from = surface(board.site(m.pos), own);
    // BLD-M2: from a deck only where no step onto the roof takes its place.
    if !board.in_bounds(dest) || !forced(board.site(dest)) || roof_ahead(from, board.site(dest)) {
        return;
    }
    let taken = mechs.iter().enumerate().any(|(i, o)| {
        i != idx && o.alive && o.walk_on == 0 && bld6::same_place(board, bld6::place(o), (dest, INSIDE))
    });
    let max_elev = if m.has_hip_or_leg_level_restriction() { 1 } else { 2 };
    let Some(cost) = ground_cost(from, surface(board.site(dest), INSIDE), max_elev, m).filter(|_| !taken) else { return };
    // After a failed booster the MP it left (p.204); a booster only where plain Running MP do not pay for the entry.
    let plain = if m.run_only { crate::boosters::run_limit(m) } else { m.effective_run_mp() };
    let way = if cost <= plain { Some((0, plain)) } else { crate::boosters::tiers(m).find(|t| cost <= t.1) };
    let Some((boost, limit)) = way else { return };
    let mut entry = vec![MoveCandidate {
        dest, facing: m.facing, mode: MoveMode::Run, hexes_moved: 1, mp_spent: limit, heat: RUN_HEAT, attempt_stand: false,
        end_prone: false, entered_water: false, run_path: RunPath::default().forward(0).with_care(), boost,
        x6: MoveX6 { stand: INSIDE, ..Default::default() },
    }];
    crate::boosters::name_devices(m, &mut entry);
    out.append(&mut entry);
}

/// Whether the unit may jump in this order.
fn may_jump(m: &Mech) -> bool {
    !(m.prone || m.stuck || m.run_only || m.mwin.is_some() || m.is_immobile())
}

/// Core is silent on a jump that ends under a bridge; MegaMek allows it where the 'Mech fits.
fn jumps_under(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>) {
    let m = &mechs[idx];
    let reach = i32::from(m.effective_jump_mp());
    if board.spans().is_empty() || reach == 0 || !may_jump(m) {
        return;
    }
    for i in 0..board.hexes.len() {
        let dest = coord(board, i);
        let near = m.walk_on != 0 || (1..=reach).contains(&m.pos.distance(dest));
        let h = board.site(dest);
        if !near || !bldbridge6::is_bridge(h) || !bldbridge6::clears(h, false) {
            continue;
        }
        let Some(flat) = jump_board_under(board, m, dest) else { continue };
        let mut stands = landings(board, m);
        stands[i] = UNDER;
        let ms = flat_units(board, mechs, Some(idx), &stands);
        let mut part = vec![];
        if m.walk_on != 0 {
            crate::map_entry::menu(&flat, &ms, idx, scratch, &mut part);
        } else {
            let mp = movement::launch_mp(&ms[idx], flat.get(m.pos));
            movement::prepare_occupancy(&flat, &ms, idx, scratch);
            movement::emit_jump_moves(&flat, &ms[idx], mp, scratch, &mut part);
        }
        for mut c in part.into_iter().filter(|c| c.mode == MoveMode::Jump && c.dest == dest) {
            c.x6_mut().stand = UNDER;
            out.push(c);
        }
    }
}

fn jumps(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>) {
    let m = &mechs[idx];
    if !may_jump(m) {
        return;
    }
    let Some(flat) = jump_board(board, m) else { return };
    let stands = landings(board, m);
    let ms = flat_units(board, mechs, Some(idx), &stands);
    let mut part = vec![];
    if m.walk_on != 0 {
        crate::map_entry::menu(&flat, &ms, idx, scratch, &mut part);
        part.retain(|c| c.mode == MoveMode::Jump);
    } else {
        let mp = movement::launch_mp(&ms[idx], flat.get(m.pos));
        movement::prepare_occupancy(&flat, &ms, idx, scratch);
        movement::emit_jump_moves(&flat, &ms[idx], mp, scratch, &mut part);
        // p.132 bars only the inside of another building: a unit inside may jump in place
        movement::append_jump_in_place(&flat, &ms[idx], mp, &mut part);
        if crate::attack_rules::on(crate::attack_rules::CHARGES | crate::attack_rules::DFA) {
            // On the real board: a target inside a Level 1 building does not stand on its roof.
            crate::charge_dfa::append_attacks(board, mechs, idx, &[], &mut part);
        }
    }
    let indoors = m.walk_on == 0 && own_stand(board, m) == INSIDE;
    for mut c in part {
        c.x6_mut().stand = stands[board.index(c.dest)];
        // p.132: from inside one building never to the inside of another
        let attack = c.run_path.attack().is_some();
        if (attack || !(indoors && c.x6().stand == INSIDE && c.dest != m.pos)) && crate::bldhit6::attack_open(board, mechs, m, &c) {
            out.push(c);
        }
    }
}

/// Whether the unit stands with an open move window: it has survived a collapse (p.133, BLD-N1). Asked on the real board and on a
/// search copy. The window that `map_entry::commit` opens for the way on from the entry hex has paid nothing.
#[inline]
pub(crate) fn walks_on(board: &Board, m: &Mech) -> bool {
    !m.prone && m.mwin.is_some_and(|w| w.paid > 0)
        && (board.has_records() || board.switches.on(crate::equipment_switches::STRUCTURES))
}

/// The window of a unit that survived a collapse: any path within the MP left, in the declared mode.
pub(crate) fn window_menu(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>) {
    let m = &mechs[idx];
    let w = m.mwin.expect("an open window");
    let limit = mode_limit(m);
    let stop = MoveCandidate {
        dest: m.pos, facing: m.facing, mode: m.move_mode, hexes_moved: m.hexes_moved, mp_spent: w.paid, heat: m.movement_heat,
        attempt_stand: false, end_prone: false, entered_water: false, run_path: RunPath::default(), boost: 0,
        x6: Default::default(),
    };
    out.push(stop);
    if m.is_immobile() || m.stuck || limit <= w.paid {
        return;
    }
    movement::prepare_occupancy(board, mechs, idx, scratch);
    let restricted = m.has_hip_or_leg_level_restriction();
    let start_idx = board.index(m.pos);
    let seed = Seed {
        start_idx, facings: 1 << m.facing, start_mp: 0, budget: limit - w.paid, hexes: m.hexes_moved, back: w.backward,
        standing_up: false, backward_ok: m.move_mode == MoveMode::Walk, max_elev: if restricted { 1 } else { 2 }, restricted,
    };
    crate::move_window::ground_search(board, m, &scratch.occupied_enemy, &seed, &mut scratch.ground_paths);
    let width = board.width as usize;
    for h in (0..board.hexes.len()).filter(|&h| !scratch.occupied_any[h]) {
        for facing in 0..6u8 {
            let (mp, hexes, water, path) = scratch.ground_paths.best(h * 6 + facing as usize);
            if mp == u8::MAX || path == RunPath::default() {
                continue;
            }
            let dest = Coord::new((h % width) as i16, (h / width) as i16);
            out.push(MoveCandidate { dest, facing, hexes_moved: hexes, mp_spent: w.paid + mp, entered_water: water, run_path: path, ..stop });
        }
    }
    if crate::game_rules::on(crate::game_rules::PATHS) {
        let seeds = [(m.move_mode, seed, w.paid, m.movement_heat, 0)];
        crate::move_paths::append(board, m, &scratch.occupied_enemy, &scratch.occupied_any, &seeds, 0, out, None);
    }
    // Core pp.49, 133. A standing survivor may still be passing through a
    // friend's hex. Leave if possible. Otherwise only the empty path is
    // legal there, not even a turn or a voluntary drop.
    if scratch.occupied_any[start_idx] {
        if out.len() == 1 { return; }
        out.remove(0); // stop
    }
    if crate::game_rules::on(crate::game_rules::DROP_PRONE) {
        let drops: Vec<MoveCandidate> = out.iter().filter(|c| c.mp_spent < limit)
            .map(|c| MoveCandidate { mp_spent: c.mp_spent + 1, end_prone: true, ..*c }).collect();
        let keep = movement::drop_frontier(board, m, &drops);
        out.extend(drops.iter().zip(keep).filter(|x| x.1 || !crate::game_rules::on(crate::game_rules::CUT_DOMINATED_DROPS)).map(|x| *x.0));
    }
}

// ---- resolution ----

thread_local! {
    static STOPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a collapse has stopped the unit in this segment, with MP left to it. Clears the mark.
pub(crate) fn take_stopped() -> bool {
    STOPPED.with(|c| c.replace(false))
}

/// The board before a move, if its fires matter afterwards: a collapse puts a fire out (p.136), the heat of the step stays.
pub(crate) fn lit(board: &Board) -> Option<Board> {
    (board.has_bld() && crate::fire_smoke::any_fire(board)).then(|| board.clone())
}

/// Whether `walk` resolves the path of `mv`.
pub(crate) fn applies(board: &Board, m: &Mech, mv: &MoveCandidate) -> bool {
    board.has_bld() && !m.prone && matches!(mv.mode, MoveMode::Walk | MoveMode::Run)
}

/// The collapse has left the unit standing, or closed its way: it may choose again with the MP left.
fn stop() -> bool {
    STOPPED.with(|c| c.set(true));
    false
}

/// `combat::roll_psr_at` for a unit that would stand on this surface of `at`, which it has not entered yet.
fn roll_ahead(board: &Board, m: &mut Mech, (at, stand): Place, event: i32, rng: &mut Rng) -> bool {
    let mut there = *m;
    stand_on(&mut there, stand);
    let pass = roll_psr_at(board, &there, at, event, rng);
    if !pass { crate::industrial::failed_psr(m, rng); }
    pass
}

fn tumble(board: &mut Board, mechs: &mut [Mech], idx: usize, rng: &mut Rng) {
    apply_fall(board, &mut mechs[idx], 0, true, rng);
    terrain6::settle(board, mechs, idx, true, rng);
}

/// The unit falls in the hex it has just entered, whose surface is `to`. p.133: the forced entry fails with that roll, a careful one
/// (BLD-M1) does not; the fall comes before the collapse (p.137). On a deck it stepped down to, the support check follows (p.134).
fn fall_in(board: &mut Board, mechs: &mut [Mech], idx: usize, to: Site, careful: bool, rng: &mut Rng) {
    let (here, stand) = bld6::place(&mechs[idx]);
    tumble(board, mechs, idx, rng);
    if crate::fall_risk::watching() {
        return;
    }
    if stand == INSIDE && (to.bld.class == CIVILIAN || !careful) && bldfall6::destroy_check(to.bld, 0, rng) {
        come_down(board, mechs, here, rng);
    } else if matches!(stand, ROOF | DECK) && bld6::place(&mechs[idx]) == (here, stand) {
        bldfall6::support(board, mechs, idx, true, rng);
    }
}

/// The ground path of `mv` on a board with structures: `combat::run_move_segment` step by step, and what the steps bring down.
/// `hexes`, `reversed`: what the unit has moved before. False: the move stops on the way, its place, `hexes_moved` and `paid` are set.
#[allow(clippy::too_many_arguments)]
pub(crate) fn walk(board: &mut Board, mechs: &mut [Mech], idx: usize, mv: &MoveCandidate, hexes: u8, mut reversed: bool,
    rng: &mut Rng, paid: &mut u8) -> bool {
    let (start, facing) = (mechs[idx].pos, mechs[idx].facing);
    let walking = mv.mode == MoveMode::Walk;
    let careful = mv.run_path.careful();
    let pod = mechs[idx].vr_pod.then(|| mechs.to_vec());
    // The marks of the path are read before anything on the way comes down.
    let plan = stages(board, &mechs[idx], mv);
    let allowance = crate::move_window::mode_limit(&mechs[idx]);
    let planned = mv.mp_spent.saturating_add(mechs[idx].mwin.map_or(0, |w| w.paid));
    let mut distance = hexes;
    let mut from = surface(board.site(start), own_stand(board, &mechs[idx]));
    let trips = !walking && !mechs[idx].is_quad(); // in mud (pp.124, 239)
    let mut turns = mv.run_path.turns(start, facing, mv.attempt_stand).filter(move |_| trips).peekable();
    for s in plan {
        while let Some(turn) = turns.next_if(|t| t.2 <= s.slot) {
            if !keeps_footing(board, &mut mechs[idx], from, turn, distance, rng) {
                *paid = turn.2;
                return false;
            }
        }
        let stand = next_stand(from, board.site(s.hex), s.under);
        let to = surface(board.site(s.hex), stand);
        *paid = if careful {
            mv.mp_spent
        } else if let Some(mp) = step(from, to, 2, &mechs[idx]) {
            s.slot + mp
        } else {
            *paid = s.slot;
            return stop();
        };
        let traversed = if s.back == reversed { distance + 1 } else { 1 };
        let (a, b) = (from.floor_elevation(), to.floor_elevation());
        let m = &mut mechs[idx];
        if let Some(all) = &pod {
            let mut there = *m;
            there.pos = s.hex;
            m.pod_blind = crate::combat::pod_blinded(board, all, &there);
        }
        // p.46. MegaMek leaves rapids out of this roll.
        let holds = !s.back || a == b || roll_ahead(board, m, (s.hex, stand), -ground::current(to.hex), rng);
        m.facing = s.facing;
        if !holds && b > a {
            // It falls in the lower hex and has never entered the upper one: a building there is left alone (ruling BLD-Q1).
            m.hexes_moved = distance;
            tumble(board, mechs, idx, rng);
            return false;
        }
        (m.pos, m.hexes_moved) = (s.hex, traversed);
        stand_on(m, stand);
        if crate::mines6::step(board,m,s.hex,allowance,planned,rng) { return false; }
        if !holds {
            fall_in(board, mechs, idx, to, careful, rng);
            return false;
        }
        // pp.46, 47, 113, 122: rubble and sand, also beside a building (ruling TER-R5)
        for _ in 0..terrain6::entry_rolls(from, to) {
            if !crate::industrial::check(board, &mut mechs[idx], s.hex, 0, rng) {
                fall_in(board, mechs, idx, to, careful, rng);
                return false;
            }
        }
        let m = &mut mechs[idx];
        // pp.45, 51, 113, 127
        let sinks = to.water > 0 && (!walking && !crate::industrial::water_check(board, m, s.hex, rng) || walking && floods(board, m, s.hex, false));
        if sinks {
            tumble(board, mechs, idx, rng);
            return false;
        }
        ground::enter(board, m, s.hex, 6, true, rng);
        if !m.alive {
            return false;
        }
        if to.water > 0 && !walking && floods(board, m, s.hex, true) {
            tumble(board, mechs, idx, rng);
            return false;
        }
        if !arrive(board, mechs, idx, careful, fails_there(mv, s.entry), to, *paid, rng) {
            return false;
        }
        (distance, reversed, from) = (traversed, s.back, surface(board.site(s.hex), own_stand(board, &mechs[idx])));
    }
    for turn in turns {
        if !keeps_footing(board, &mut mechs[idx], from, turn, distance, rng) {
            *paid = turn.2;
            return false;
        }
    }
    *paid = mv.mp_spent;
    true
}

/// p.124: the roll after a change of facing (hex, facing, MP spent) of a running unit, if the ground is mud. False: it falls there.
fn keeps_footing(board: &Board, m: &mut Mech, on: Site, turn: (Coord, u8, u8), hexes: u8, rng: &mut Rng) -> bool {
    if !ground::muddy(on.hex) || crate::industrial::check(board, m, turn.0, ground::MUD_ROLL, rng) {
        return true;
    }
    (m.facing, m.hexes_moved) = (turn.1, hexes);
    apply_fall(board, m, 0, true, rng);
    false
}

/// Water around the unit, which has just entered it on foot, as `combat::run_move_segment` floods it (pp.51, 127). True: it falls.
fn floods(board: &Board, m: &mut Mech, at: Coord, run: bool) -> bool {
    if crate::combat::deep_entry(board, m, at) {
        return true;
    }
    if run && !crate::game_rules::on(crate::game_rules::RUN_FLOODS_LEG) || !crate::quad6::bare_leg(m) {
        return false;
    }
    for &leg in crate::quad6::legs(m) {
        if m.armor[leg] == 0 {
            crate::combat::flood_leg(m, leg);
        }
    }
    true
}

/// The unit has just entered the surface `to`, its rolls for the terrain made: the support of a roof or deck, the entry roll, the
/// Destroy Check. `fails`: the entry roll fails on purpose. `total`: MP spent in this segment. False: it stops here.
#[allow(clippy::too_many_arguments)]
fn arrive(board: &mut Board, mechs: &mut [Mech], idx: usize, careful: bool, fails: bool, to: Site, total: u8, rng: &mut Rng) -> bool {
    if crate::fall_risk::watching() {
        return true; // what the structure does has its own price (`risk`)
    }
    let (here, stand) = bld6::place(&mechs[idx]);
    if matches!(stand, ROOF | DECK) {
        return !bldfall6::support(board, mechs, idx, true, rng);
    }
    if stand != INSIDE {
        return true;
    }
    // p.133; BLD-M1: a careful entry passes whatever other roll fails
    let breaks = to.bld.class == CIVILIAN
        || !careful && (fails || mechs[idx].is_superheavy() || !crate::industrial::check(board, &mut mechs[idx], here, 1, rng)) && bldfall6::destroy_check(to.bld, 0, rng);
    if !breaks {
        return true;
    }
    come_down(board, mechs, here, rng);
    let m = &mechs[idx];
    let up = m.alive && !m.prone && m.pos == here;
    let spent = total + m.mwin.map_or(0, |w| w.paid);
    if up && (to.bld.class == CIVILIAN || !READ.replot_after_collapse || spent >= mode_limit(m)) {
        return true;
    }
    stop()
}

thread_local! {
    /// The units in the collapses under way, each as it was when its injuries were last rolled for.
    static ROLLED: std::cell::RefCell<Vec<(usize, Mech)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The units that one collapse has put into `ROLLED`; they leave it with the collapse.
struct Watched(Vec<usize>);
impl Drop for Watched {
    fn drop(&mut self) {
        ROLLED.with(|r| r.borrow_mut().retain(|u| !self.0.contains(&u.0)));
    }
}

/// A structure collapses in the Movement Phase. Rolls for new injuries at once, the one for 20 points at the end of the
/// phase (C4b, `combat::rolls_for_twenty`), for which the damage stays noted. A collapse may push a unit into a building that comes down in its
/// turn: that inner collapse rolls for all the unit has suffered so far, the outer one for what comes after it (p.110: one roll for a leg).
pub(crate) fn come_down(board: &mut Board, mechs: &mut [Mech], hex: Coord, rng: &mut Rng) {
    let below = bldfall6::units(mechs, hex, false);
    let _watched = ROLLED.with(|r| {
        let mut r = r.borrow_mut();
        let new: Vec<usize> = below.iter().copied().filter(|&i| r.iter().all(|u| u.0 != i)).collect();
        r.extend(new.iter().map(|&i| (i, mechs[i])));
        Watched(new)
    });
    bldfall6::collapse(board, mechs, hex, true, rng);
    for i in below {
        let before = ROLLED.with(|r| r.borrow().iter().find(|u| u.0 == i).map(|u| u.1)).expect("watched by this collapse or an outer one");
        crate::combat::checks_after_hits(board, &mut mechs[i], &before, rng);
        ROLLED.with(|r| r.borrow_mut().iter_mut().filter(|u| u.0 == i).for_each(|u| u.1 = mechs[i]));
        terrain6::settle(board, mechs, i, true, rng);
    }
}

/// Puts a unit that walks onto the map in the edge hex `e`, where it already is, on the surface it enters, and gives the hex as it finds it.
pub(crate) fn set_down(board: &Board, m: &mut Mech, e: Coord, mv: &MoveCandidate) -> Hex {
    if !board.has_bld() {
        return board.get(e);
    }
    let stand = edge_stand(board, e, mv);
    stand_on(m, stand);
    surface(board.site(e), stand).hex
}

/// The first hex `e` of a walk onto the map (p.224), its rolls for rubble and water made; `fell`: one of them failed. False: the unit
/// stops there.
#[allow(clippy::too_many_arguments)]
pub(crate) fn enter_map(board: &mut Board, mechs: &mut [Mech], idx: usize, e: Coord, mv: &MoveCandidate, cost: u8, fell: bool, rng: &mut Rng) -> bool {
    if !board.has_bld() || !mechs[idx].alive || mechs[idx].pos != e || crate::fall_risk::watching() {
        return !fell; // away from `e`: an avalanche has taken it
    }
    let (here, stand) = bld6::place(&mechs[idx]);
    let to = surface(board.site(here), stand);
    if fell {
        // p.133: the forced entry fails with the other roll
        if stand == INSIDE && bldfall6::destroy_check(to.bld, 0, rng) {
            come_down(board, mechs, here, rng);
        }
        return false;
    }
    let entry = (stand == INSIDE && forced(to)).then_some(0);
    arrive(board, mechs, idx, false, fails_there(mv, entry), to, cost, rng)
}

/// A jump puts the unit on the surface it chose, before its landing rolls.
#[inline]
pub(crate) fn alight(board: &Board, m: &mut Mech, mv: &MoveCandidate) {
    if board.has_bld() && mv.mode == MoveMode::Jump {
        stand_on(m, mv.x6().stand);
    }
}

/// After the landing rolls of a jump: the civilian buildings it broke (p.132), the support of a roof (p.134). `before`: the unit where
/// it took off.
pub(crate) fn landed(board: &mut Board, mechs: &mut [Mech], before: &Mech, idx: usize, mv: &MoveCandidate, rng: &mut Rng) {
    if !board.has_bld() || mv.mode != MoveMode::Jump || crate::fall_risk::watching() {
        return;
    }
    let m = &mechs[idx];
    if !m.alive || m.pos != mv.dest || m.charge.is_some() {
        return;
    }
    let mp = movement::launch_mp(before, bldbridge6::underfoot(board, before));
    for hex in crate::bldcivil6::selected_breaks(board, before, mp, mv) {
        come_down(board, mechs, hex, rng);
    }
    bldfall6::support(board, mechs, idx, true, rng);
}

// ---- values: exact 2D6 sums, no dice, one calculator for every bot ----

/// The entry roll of a building among the rolls of a step in a search copy, for the menu's choice of paths. Those for rubble, sand,
/// water and backward steps are main's (`ground::step_rolls_on`, `move_paths`).
#[inline]
pub(crate) fn rolls(board: &Board, to: Coord) -> u8 {
    if board.has_records() { u8::from(forced(board.site(to))) } else { 0 }
}

fn p_fail(m: &Mech, event: i32) -> f32 {
    1.0 - prob_2d6(i32::from(m.piloting) + m.psr_forecast_mod() + event)
}

/// What a move risks at the structures of its path, and what an avalanche adds to its falls. The falls themselves and the rolls for
/// rubble, sand and mud are in `move_paths::path_psrs`, which every role prices.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Risk {
    /// Chance that at least one structure comes down.
    pub collapse: f32,
    /// Expected points the unit loses, less what the units it brings down with it lose to its side.
    pub cost: f32,
}

/// `m` is the unit before the move `mv`; `mechs` holds it at its old place.
pub fn risk(board: &Board, mechs: &[Mech], m: &Mech, mv: &MoveCandidate) -> Risk {
    let mut r = Risk::default();
    let slides = board.switches.on(crate::equipment_switches::AVALANCHE);
    if !board.has_bld() && !slides || mv.run_path.attack().is_some_and(|a| a.0 == crate::charge_dfa::DFA) {
        return r;
    }
    if mv.attempt_stand {
        // p.125: a failed attempt to stand is a fall; the avalanche is what it costs beyond the ordinary one.
        r.cost += p_fail(m, -1) * terrain6::slide_loss(board, m);
    } else if m.prone {
        return r;
    }
    let mut stands_on = 1.0;
    // `rolls`: those at +0 for the ground of the hex. `fails`: a forced entry that fails on purpose.
    let mut visit = |hex: Coord, stand: u8, rolls: u8, to: Site, fails: bool| {
        if !matches!(stand, INSIDE | ROOF | DECK) && !(slides && rolls > 0) {
            return; // nothing here can come down
        }
        let mut u = *m;
        (u.pos, u.prone, u.walk_on) = (hex, false, 0);
        stand_on(&mut u, stand);
        if slides && rolls > 0 {
            r.cost += f32::from(rolls) * p_fail(&u, 0) * terrain6::slide_loss(board, &u);
        }
        let p = match stand {
            INSIDE if to.bld.class == CIVILIAN => 1.0,
            // p.133; BLD-M1
            INSIDE if mv.run_path.careful() => 0.0,
            INSIDE if fails || m.is_superheavy() => crate::bldcalc6::p_check(to.bld, 0),
            INSIDE => {
                // p.133: a failed roll for rubble or sand fails the entry too
                let on_foot = (1.0 - p_fail(&u, 0)).powi(i32::from(rolls));
                (1.0 - on_foot * (1.0 - p_fail(&u, 1))) * crate::bldcalc6::p_check(to.bld, 0)
            }
            ROOF | DECK => match bldfall6::overload(to.bld, &u) {
                0 => 0.0,
                over => crate::bldcalc6::p_check(to.bld, 2 * over),
            },
            _ => 0.0,
        };
        if p > 0.0 {
            // Where the move ends the cover goes too, at the price it has when an enemy loses it (`destroyed_value`).
            let own = crate::bldcalc6::crash_loss(board, mechs, &u)
                + if hex == mv.dest && stand == INSIDE { crate::bldcalc6::cover_worth(board, &u) } else { 0.0 };
            let others = if hex == m.pos || stand == DECK && crate::bldbridge6::enabled()
                && board.in_bounds(m.pos) && board.bld(m.pos).kind == BRIDGE && board.bld(m.pos).span == to.bld.span {
                let mut rest = mechs.to_vec();
                rest.iter_mut().filter(|o| o.id == m.id).for_each(|o| o.alive = false);
                crate::bldcalc6::destroyed_value(board, &rest, hex, m.team)
            } else {
                crate::bldcalc6::destroyed_value(board, mechs, hex, m.team)
            };
            // The unit walks on after a collapse (`READ.replot_after_collapse`), so that one building does not spare it the next.
            r.cost += p * (own - others);
            stands_on *= 1.0 - p;
        }
    };
    match mv.mode {
        MoveMode::Stationary => {}
        MoveMode::Jump => {
            if board.in_bounds(mv.dest) && (mv.hexes_moved > 0 || matches!(mv.x6().stand, ROOF | DECK)) {
                let to = surface(board.site(mv.dest), mv.x6().stand);
                visit(mv.dest, mv.x6().stand, u8::from(ground::landing_rolls(to.hex, mv.hexes_moved)), to, false);
            }
        }
        MoveMode::Walk | MoveMode::Run => {
            let (walker, edge) = walker(board, m, mv);
            if let Some(e) = edge {
                let stand = walker.x6().stand;
                let to = surface(board.site(e), stand);
                let entry = (stand == INSIDE && forced(to)).then_some(0);
                visit(e, stand, terrain6::entry_rolls(terrain6::outside(to), to), to, fails_there(mv, entry));
            }
            if edge.is_some() || m.walk_on == 0 {
                for s in stages_of(board, &walker, mv) {
                    visit(s.hex, s.stand, terrain6::entry_rolls(s.from, s.to), s.to, fails_there(mv, s.entry));
                }
            }
        }
    }
    r.collapse = 1.0 - stands_on;
    r
}

/// Points to take off the value of a move.
#[inline]
pub fn quick(board: &Board, mechs: &[Mech], m: &Mech, mv: &MoveCandidate) -> f32 {
    if board.has_bld() || board.switches.on(crate::equipment_switches::AVALANCHE) { risk(board, mechs, m, mv).cost } else { 0.0 }
}

/// For a role whose value takes `quick` and nothing else from `RunPath::fails`: of each move and its variants with rolls failed on
/// purpose the best one. The menu itself keeps them all.
pub fn settle_failures(board: &Board, mechs: &[Mech], idx: usize, menu: &mut Vec<MoveCandidate>) {
    if !board.has_bld() || !menu.iter().any(|c| c.run_path.fails() != 0) {
        return;
    }
    let mut kept: Vec<MoveCandidate> = Vec::with_capacity(menu.len());
    let mut best = 0.0;
    for &c in menu.iter() {
        let cost = quick(board, mechs, &mechs[idx], &c);
        if c.run_path.fails() != 0 {
            if cost < best {
                *kept.last_mut().expect("variants follow their move") = c;
                best = cost;
            }
        } else {
            kept.push(c);
            best = cost;
        }
    }
    *menu = kept;
}

/// A move offered by a scorer that sees only where moves end, and so no difference between one whose entry rolls fail on purpose and the
/// same with honest rolls: the honest one, if failing gains nothing.
pub fn honest(board: &Board, mechs: &[Mech], idx: usize, mv: MoveCandidate) -> MoveCandidate {
    if mv.run_path.fails() == 0 {
        return mv;
    }
    let plain = MoveCandidate { run_path: mv.run_path.with_fails(0), ..mv };
    let cost = |c: &MoveCandidate| quick(board, mechs, &mechs[idx], c);
    if cost(&mv) < cost(&plain) { mv } else { plain }
}

/// Points to take off the value of a move that ends as `there`: `quick`, and what enemy fire at the structure may cost.
#[inline]
pub fn price(board: &Board, mechs: &[Mech], m: &Mech, there: &Mech, mv: &MoveCandidate) -> f32 {
    let stay = if board.has_bld() { crate::bldcalc6::stay_risk(board, mechs, there) } else { 0.0 };
    quick(board, mechs, m, mv) + stay
}
