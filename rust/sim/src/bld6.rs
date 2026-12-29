//! Buildings and bridges: the level a unit stands on, and which places of a hex are one place. Their state is a table beside
//! the hexes (`Board::bld`, `Board::site`, x6.rs) that a board without structures does not have; on such a board every
//! function here answers as main's code does, after one test.
use crate::hex::{Board, Coord};
use crate::mech::Mech;
use crate::x6::{Bld, Site};

/// `MechX6::stand`.
pub const GROUND: u8 = 0;
pub const INSIDE: u8 = 1;
pub const ROOF: u8 = 2;
pub const DECK: u8 = 3;
pub const UNDER: u8 = 4;
/// Not a place of a unit: the structure itself as the target of a sight line.
pub const STRUCTURE: u8 = 5;

/// `Bld::kind`.
pub const STANDARD: u8 = 0;
pub const WALL: u8 = 1;
pub const BRIDGE: u8 = 2;

/// `Bld::class`.
pub const CIVILIAN: u8 = 1;
pub const LIGHT: u8 = 2;
pub const MEDIUM: u8 = 3;
pub const HEAVY: u8 = 4;
pub const HARDENED: u8 = 5;
pub const CASTLE_BRIAN: u8 = 6;

/// Buildings Table, Core p.131.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassRow {
    pub threshold: u32,
    pub destroy_tn: i32,
    /// The heaviest weight class a roof or deck carries: 1 Light to 4 Assault, 0 none, 5 all.
    pub support: u8,
    /// The lightest weight class that may force its way in; `NO_ENTRY` for none.
    pub entry: u8,
    /// Heat for each building level that sets it on fire.
    pub fire_heat: u32,
}
pub const NO_ENTRY: u8 = u8::MAX;

/// The row of a structure's class; `class` 0 has none.
pub const fn row(class: u8) -> ClassRow {
    let (threshold, destroy_tn, support, entry, fire_heat) = match class {
        CIVILIAN => (0, 0, 0, 0, 0),
        LIGHT => (8, 7, 1, 1, 1),
        MEDIUM => (10, 9, 2, 2, 2),
        HEAVY => (14, 10, 3, 3, 3),
        HARDENED => (16, 11, 4, 4, 4),
        CASTLE_BRIAN => (20, 13, 5, NO_ENTRY, 5),
        _ => panic!("no structure"),
    };
    ClassRow { threshold, destroy_tn, support, entry, fire_heat }
}

/// Core p.32: 1 Light to 4 Assault, 5 superheavy (p.240).
pub const fn weight_class(tons: u8) -> u8 {
    match tons {
        0..=35 => 1,
        36..=55 => 2,
        56..=75 => 3,
        76..=100 => 4,
        _ => 5,
    }
}

/// Core p.135: what one attacker's damage to a hex in a phase adds to its Destroy Check roll.
pub const fn destroy_mod(points: u32) -> i32 {
    if points < 21 { 0 } else { ((points - 11) / 10) as i32 }
}

/// A 'Mech's height in levels, but for a superheavy (`Mech::height_levels`).
pub const fn height(prone: bool) -> u8 {
    if prone { 1 } else { 2 }
}

/// Core pp.136-137: damage to a 'Mech of this height inside a collapsing building, or under a collapsing bridge.
pub const fn collapse_damage(b: Bld, height: u8) -> u32 {
    if b.class == 0 || b.class == CIVILIAN {
        return 0;
    }
    let above = if b.kind == BRIDGE { 1 } else { b.levels.saturating_sub(height) };
    row(b.class).threshold / 2 * above as u32
}

/// Provisional readings (RULINGS_V6, Buildings), each decided here alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Readings {
    /// C1: MP of a roof step one level down.
    pub descent_mp: u8,
    /// C4: a displaced unit's piloting roll comes before the collapse its entry causes.
    pub rolls_before_collapse: bool,
    /// C4c: the same after a charge or a death from above.
    pub charge_rolls_before_collapse: bool,
    /// C8: a death from above may target a structure.
    pub dfa_at_structure: bool,
    /// C11: a unit that falls onto a lower building ends inside it, not on its roof.
    pub scatter_inside: bool,
    /// BLD-N1: a unit that survives a collapse may change the rest of its path.
    pub replot_after_collapse: bool,
    /// BLD-N2: physical attacks compare the levels the units stand on, not those of the hexes under them.
    pub physical_by_stand: bool,
    /// BLD-N3: kicks and punches at a structure know no level limit.
    pub structure_any_level: bool,
}
pub const READ: Readings = Readings {
    descent_mp: 2,
    rolls_before_collapse: false,
    charge_rolls_before_collapse: false,
    dfa_at_structure: false,
    scatter_inside: false,
    replot_after_collapse: true,
    physical_by_stand: true,
    structure_any_level: true,
};

/// A hex and the `stand` in it.
pub type Place = (Coord, u8);

#[inline(always)]
pub fn place(m: &Mech) -> Place {
    (m.pos, if m.x6_empty() { GROUND } else { m.x6().stand })
}

/// The level of `stand` in a hex. `GROUND` is main's `Hex::floor_elevation`, which code that has only the hex keeps calling.
#[inline(always)]
pub fn hex_floor(h: Site, stand: u8) -> i8 {
    match stand {
        INSIDE => h.elevation,
        ROOF => h.elevation + h.bld.levels as i8,
        DECK => h.elevation + h.bld.deck as i8,
        STRUCTURE => h.elevation,
        _ => h.floor_elevation(),
    }
}

#[inline(always)]
pub fn floor_at(board: &Board, c: Coord, stand: u8) -> i8 {
    if stand == GROUND { board.get(c).floor_elevation() } else { hex_floor(board.site(c), stand) }
}

/// `stand` of a unit at a hex's ground level.
#[inline]
pub const fn ground_stand(h: Site) -> u8 {
    match (h.bld.class, h.bld.kind) {
        (0, _) => GROUND,
        (_, BRIDGE) => UNDER,
        _ => INSIDE,
    }
}

/// The level the unit stands on.
#[inline(always)]
pub fn floor(board: &Board, m: &Mech) -> i8 {
    if m.x6_empty() { board.get(m.pos).floor_elevation() } else { floor_at(board, m.pos, m.x6().stand) }
}

/// Puts the unit on this place of its hex. A unit on the ground of a board without structures is not touched.
#[inline]
pub fn stand_on(m: &mut Mech, stand: u8) {
    if m.x6().stand != stand {
        m.x6_mut().stand = stand;
    }
}

/// Whether a unit on top (roof, deck) and one below it can both stand in the hex. A Level 1 building is one place.
fn two_places(h: Site) -> bool {
    h.bld.class != 0 && (h.bld.kind == BRIDGE || h.bld.levels >= 2)
}

/// Whether two units at `a` and `b` would be stacked. On a board without structures: whether they are in one hex.
#[inline]
pub fn same_place(board: &Board, a: Place, b: Place) -> bool {
    let upper = |stand: u8| stand == ROOF || stand == DECK;
    a.0 == b.0 && (upper(a.1) == upper(b.1) || !two_places(board.site(a.0)))
}

/// Run `f` on the caller's board and undo what it destroyed, for forecasts. Copies the board only if it has structures.
pub fn on_trial<T>(board: &mut Board, f: impl FnOnce(&mut Board) -> T) -> T {
    let undo = board.has_bld().then(|| board.clone());
    let out = f(board);
    if let Some(b) = undo {
        *board = b;
    }
    out
}
