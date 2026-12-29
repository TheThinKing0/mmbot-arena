//! Bridges: on the deck, under it, and the choice between them (Core pp.53, 131, 134).
use crate::bld6::{self, BRIDGE, DECK, GROUND, UNDER};
use crate::hex::{Board, Coord, Hex};
use crate::mech::Mech;
use crate::x6::Site;

#[inline]
pub fn is_bridge(h: Site) -> bool {
    h.bld.class != 0 && h.bld.kind == BRIDGE
}

/// p.53: a 'Mech passes under if its LOS level is no higher than the bridge.
#[inline]
pub fn clears(h: Site, prone: bool) -> bool {
    h.floor_elevation() + bld6::height(prone) as i8 <= h.elevation + h.bld.deck as i8
}

/// Which bridges a unit within `reach` hexes may pass under: each value is one choice for a whole move, bit by
/// `Bld::span`; 0 takes every deck. Every set of up to four bridges; beyond that none, each one alone, and all.
pub fn choices(board: &Board, at: Option<Coord>, reach: i32) -> Vec<u32> {
    let mut spans: Vec<u8> = vec![];
    if board.has_bld() {
        for (s, span) in board.spans().iter().enumerate().take(32) {
            let open = |&c: &Coord| {
                let h = board.site(c);
                is_bridge(h) && clears(h, false) && at.is_none_or(|p| p.distance(c) <= reach)
            };
            if span.original.iter().any(open) {
                spans.push(s as u8);
            }
        }
    }
    let of = |s: u32| spans.iter().enumerate().filter(|(k, _)| s >> k & 1 == 1).fold(0u32, |set, (_, &b)| set | 1 << b);
    let every = (1u64 << spans.len()) as u32;
    if spans.len() <= 4 {
        (0..every).map(of).collect()
    } else {
        let all = spans.iter().fold(0u32, |set, &b| set | 1 << b);
        [0, all].into_iter().chain(spans.iter().map(|&b| 1u32 << b)).collect()
    }
}

/// The place in a bridge hex under one of `choices`.
#[inline]
pub fn stand_in(h: Site, under: u32) -> u8 {
    if h.bld.span < 32 && under >> h.bld.span & 1 == 1 && clears(h, false) { UNDER } else { DECK }
}

/// Where a unit that is displaced from `level` into a bridge hex comes (p.131). BLD-N7: onto the deck from the deck's level or
/// one above; else to the ground below if it fits there, as MegaMek plays it, and onto the deck if not.
pub fn displaced_to(h: Site, level: i8, prone: bool) -> u8 {
    if !is_bridge(h) {
        return bld6::ground_stand(h);
    }
    let over = level - (h.elevation + h.bld.deck as i8);
    if (0..=1).contains(&over) || !clears(h, prone) { DECK } else { UNDER }
}

/// The hex as `m` finds it where it stands: on a deck or a roof only what covers the whole hex, its snow (p.121), smoke and fire; inside
/// a building no snow (p.121). For sand, mud and swamp there Core names no exception (pp.122, 124, 127).
#[inline]
pub fn underfoot(board: &Board, m: &Mech) -> Hex {
    let stand = if m.x6_empty() { GROUND } else { m.x6().stand };
    if stand == GROUND { board.get(m.pos) } else { covered(board.site(m.pos), stand) }
}

/// The ground of the hex for a unit of this `stand`.
pub fn covered(h: Site, stand: u8) -> Hex {
    match stand {
        GROUND | UNDER => h.hex,
        bld6::INSIDE => Hex { snow: false, ..h.hex },
        _ => Hex {
            elevation: bld6::hex_floor(h, stand), road: h.road, snow: h.snow, fire: h.fire, smoke: h.smoke, haze: h.haze, rain: h.rain, wind: h.wind,
            ..Hex::default()
        },
    }
}
