//! Sight past, into and out of structures (Core pp.57-58, 66, 124, 135-136). `los` comes here only on a board with structures;
//! what other files call asks the unit's record or the board first.
use crate::bld6::{self, Place, BRIDGE, CIVILIAN, DECK, INSIDE, ROOF, STRUCTURE};
use crate::hex::{Board, Coord};
use crate::mech::Mech;
use crate::x6::Site;

/// What a hit on the legs of a target strikes in its place, or as well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cover {
    /// The building that gives the target partial cover and takes the leg hits. None for a hill or water.
    pub building: Option<Coord>,
    /// A civilian building in the same place: no cover, and a leg hit destroys it (p.135).
    pub civilian: Option<Coord>,
}

impl Cover {
    /// What this attack strikes. `covered`: it counts partial cover, so a leg hit does not reach the legs and no civilian building
    /// breaks. One that ignores cover, as semi-guided missiles do (p.193), leaves the building alone.
    pub fn of_shot(self, covered: bool) -> Self {
        if covered { Self { civilian: None, ..self } } else { Self { building: None, ..self } }
    }
}

/// p.135: a building hex blocks sight like a hill of its total level; p.58: a bridge does not.
#[inline]
pub fn level(h: Site) -> i8 {
    if h.bld.class != 0 && h.bld.kind != BRIDGE { h.elevation + h.bld.levels as i8 } else { h.elevation }
}

/// The roof of a building, the deck of a bridge.
#[inline]
fn roof(h: Site) -> i8 {
    h.elevation + if h.bld.kind == BRIDGE { h.bld.deck } else { h.bld.levels } as i8
}

/// The lowest level that hides the whole structure: its total level, or the level above a bridge's deck.
pub fn top(h: Site) -> i8 {
    roof(h) + i8::from(h.bld.kind == BRIDGE)
}

/// The level that can give an adjacent 'Mech partial cover: a civilian building never does (p.135).
#[inline]
pub fn cover_level(h: Site) -> i8 {
    if h.bld.class == CIVILIAN { h.elevation } else { level(h) }
}

/// Water around a unit: none on a roof or a deck.
#[inline]
pub fn depth(h: Site, stand: u8) -> u8 {
    if matches!(stand, ROOF | DECK | STRUCTURE) { 0 } else { h.water }
}

/// The depth of water a unit stands in. Without a record of its own a unit stands on the ground: main's `Hex::water`.
#[inline(always)]
pub fn water(board: &Board, m: &Mech) -> u8 {
    if m.x6_empty() || matches!(m.x6().stand, bld6::GROUND | INSIDE | bld6::UNDER) { board.get(m.pos).water } else { 0 }
}

/// Smoke that lies in the hex by itself, and that of a burning structure, which rises over its roof (p.124). A bridge burns as
/// any building does (owner, 22 Dec). None under Wind (p.121).
#[inline]
fn smoke(h: Site) -> (u8, u8) {
    if h.fire == 0 || h.bld.class == 0 {
        (h.haze, 0)
    } else if h.haze == 0 {
        (0, 0)
    } else {
        (h.smoke.max(h.smoke_iv.min(2)), 1)
    }
}

/// Woods and smoke of one hex count at most 2 together (p.124).
const fn capped(woods: u8, smoke: u8) -> u8 {
    let s = if woods > 2 { 2 } else { woods } + smoke;
    if s > 2 { 2 } else { s }
}

/// Woods and smoke points of a hex on the line; `veils(top)` tells whether terrain up to `top` lies on it. The hex's own smoke is
/// two levels high, woods two and foliage one; the smoke of a burning structure reaches two levels above its roof (pp.124, 136).
#[inline]
pub fn intervening(h: Site, veils: impl Fn(i8) -> bool) -> u8 {
    let (own, fire) = smoke(h);
    let low = capped(if h.woods > 0 && veils(h.woods_top()) { h.woods } else { 0 }, if own > 0 && veils(h.elevation + 2) { own } else { 0 });
    capped(low, if fire > 0 && veils(roof(h) + 2) { fire } else { 0 })
}

fn without_smoke(mut h: Site) -> Site {
    (h.hex.haze, h.hex.smoke) = (0, 0);
    h
}

/// The part of `intervening` that smoke adds, for an active probe.
pub fn smoke_between(h: Site, veils: impl Fn(i8) -> bool) -> i32 {
    i32::from(intervening(h, &veils)) - i32::from(intervening(without_smoke(h), &veils))
}

/// Woods and smoke modifier of the hex a target stands or lies in.
#[inline]
pub fn target_cover(h: Site, stand: u8, prone: bool) -> u8 {
    if h.bld.class == 0 {
        return h.shelter(prone);
    }
    if stand == STRUCTURE {
        return 0; // p.65
    }
    let (own, fire) = smoke(h);
    let bare = h.above_foliage(prone) || h.low && matches!(stand, ROOF | DECK);
    let low = capped(if bare { 0 } else { h.woods }, own);
    match stand {
        // Woods and other smoke are two levels high.
        ROOF => capped(if h.bld.levels >= 2 { 0 } else { low }, fire),
        DECK => capped(if h.bld.deck >= 2 { 0 } else { low }, fire),
        // p.136: in a building on fire no smoke modifier of any source.
        INSIDE if h.fire != 0 => capped(if bare { 0 } else { h.woods }, 0),
        INSIDE => low,
        // Under a bridge nobody is inside (p.131), and the whole hex burns.
        _ => capped(low, fire),
    }
}

/// Where the unit stands for an attack on it: a unit in the air for a death from above is neither on its roof nor inside.
#[inline]
fn stand(t: &Mech) -> u8 {
    if crate::charge_dfa::airborne(t) { bld6::GROUND } else { bld6::place(t).1 }
}

/// The part of `target_cover` that smoke adds, for an active probe. Only on a board with structures.
pub fn target_smoke(board: &Board, t: &Mech) -> i32 {
    let (h, stand) = (board.site(t.pos), stand(t));
    i32::from(target_cover(h, stand, low(t))) - i32::from(target_cover(without_smoke(h), stand, low(t)))
}

/// Lies below foliage: a prone superheavy is two levels high (p.240).
#[inline]
fn low(t: &Mech) -> bool {
    t.prone && !t.is_superheavy()
}

/// `target_cover` of a unit where it stands.
#[inline]
pub fn unit_cover(board: &Board, t: &Mech) -> u8 {
    target_cover(board.site(t.pos), bld6::place(t).1, low(t))
}

/// p.136: the building hides the whole 'Mech. `big`: a superheavy, a level taller (p.241).
pub fn hidden(h: Site, stand: u8, prone: bool, big: bool) -> bool {
    stand == INSIDE && h.bld.class != 0 && h.bld.levels >= bld6::height(prone) + u8::from(big)
}

/// pp.66, 136: standing inside a Level 1 building is partial cover, against attackers above it too; for a superheavy a Level 2 one (p.241).
pub fn half_hidden(h: Site, stand: u8, prone: bool, big: bool) -> bool {
    stand == INSIDE && h.bld.class != 0 && h.bld.levels == 1 + u8::from(big) && !prone
}

/// p.241: a superheavy inside a building that does not hide it reaches through the roof, where no other 'Mech can stand.
pub fn fills_roof(board: &Board, m: &Mech) -> bool {
    m.is_superheavy() && board.has_bld() && {
        let (h, (_, stand)) = (board.site(m.pos), bld6::place(m));
        stand == INSIDE && h.bld.class != 0 && !hidden(h, stand, m.prone, true)
    }
}

/// The building `t` stands in hides it whole.
pub fn hides(board: &Board, t: &Mech) -> bool {
    hidden(board.site(t.pos), stand(t), t.prone, t.is_superheavy())
}

/// What the building around `t` adds to an attack from anywhere, apart from partial cover.
#[inline]
pub fn hidden_mod(board: &Board, t: &Mech) -> i32 {
    if board.has_bld() && hidden(board.site(t.pos), stand(t), t.prone, t.is_superheavy()) { 2 } else { 0 }
}

/// p.70: indirect fire knows only the partial cover of the building the target stands in.
#[inline]
pub fn half_hidden_unit(board: &Board, t: &Mech) -> bool {
    board.has_bld() && half_hidden(board.site(t.pos), stand(t), t.prone, t.is_superheavy())
}

/// p.135: no sight between the inside of a building of two or more levels and its roof or an adjacent roof of two or
/// more levels. Ruling C7: prone or standing.
pub fn floor_between(board: &Board, a: Place, b: Place) -> bool {
    let tall = |p: Place| board.bld(p.0).levels >= 2;
    matches!((a.1, b.1), (INSIDE, ROOF) | (ROOF, INSIDE)) && a.0.distance(b.0) <= 1 && tall(a) && tall(b)
}

/// p.146: no attack on a target in the attacker's own hex, one above or below it.
#[inline]
pub fn own_hex(board: &Board, a: &Mech, t: &Mech) -> bool {
    board.has_bld() && a.pos == t.pos && bld6::place(a).1 != bld6::place(t).1
}
