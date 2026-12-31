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

/// Search over nearby spans, even if a map numbers them beyond bit 31.
/// RunPath numbers only those actually visited, in order of encounter.
pub(crate) fn routes(board: &Board, at: Option<Coord>, reach: i32) -> Vec<Vec<u8>> {
    nearby(board, at, reach, if enabled() { 256 } else { 32 })
}

fn nearby(board: &Board, at: Option<Coord>, reach: i32, limit: usize) -> Vec<Vec<u8>> {
    let spans: Vec<_> = board.spans().iter().enumerate().take(limit).filter_map(|(s, span)| {
        span.original.iter().any(|&c| {
            let h = board.site(c);
            is_bridge(h) && clears(h, false) && at.is_none_or(|p| p.distance(c) <= reach)
        }).then_some(s as u8)
    }).collect();
    if spans.len() <= 4 {
        (0..1usize << spans.len()).map(|mask| spans.iter().enumerate()
            .filter_map(|(k, &id)| (mask >> k & 1 != 0).then_some(id)).collect()).collect()
    } else {
        // Bound the menu on dense maps. Every span still has both choices.
        [vec![], spans.clone()].into_iter().chain(spans.into_iter().map(|id| vec![id])).collect()
    }
}

/// Legacy bit mask used by the small-board conformance fixtures.
pub fn choices(board: &Board, at: Option<Coord>, reach: i32) -> Vec<u32> {
    nearby(board, at, reach, 32).into_iter().map(|ids| ids.into_iter()
        .fold(0, |bits, id| bits | 1 << id)).collect()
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

/// Same process-wide gate as the lobby and the server. A game never changes it mid-request.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BOT_BRIDGES").as_deref() == Ok("1"))
}

/// A bridge can be lost even when the hex under this unit is left alone (p.131).
/// Estimate the cost of exposing another friendly unit to the same span failure.
/// Already doomed hexes count once. This is a price, never a stacking prohibition.
pub(crate) fn shared_loss(board: &Board, mechs: &[Mech], me: &Mech) -> f32 {
    let b = board.bld(me.pos);
    if b.kind != BRIDGE || me.x6().stand != DECK || !enabled() { return 0.0; }
    let Some(span) = board.spans().get(b.span as usize) else { return 0.0 };
    let pending = span.original.iter().filter(|&&c| board.bld(c).doomed != 0).count();
    let needed = (span.original.len() / 2 + 1).saturating_sub(span.destroyed.len() + pending);
    // One more loss brings the others down with certainty. Farther away,
    // discount each additional required Destroy Check by half.
    let weight = 0.5f32.powi(needed.saturating_sub(1).min(16) as i32);
    weight * mechs.iter().filter(|m| m.alive && m.walk_on == 0 && m.id != me.id && m.team == me.team
        && m.pos != me.pos && span.original.contains(&m.pos) && m.x6().stand == DECK)
        .map(|m| crate::bldcalc6::collapse_loss(board, m)).sum::<f32>()
}

/// Extra steps to reconnect the two ends of a deck hex without that section.
/// A bounded dry-ground flood fill counts another bridge or a nearby ford as
/// an alternative. This forecast omits facing, other units and piloting rolls.
fn detour(board: &Board, cut: Coord, a: Coord, b: Coord) -> f32 {
    use std::collections::{HashSet, VecDeque};
    let level = |c| {
        let h = board.site(c);
        if c != cut && is_bridge(h) { bld6::hex_floor(h, DECK) } else { h.floor_elevation() }
    };
    let mut seen = HashSet::from([a]);
    let mut q = VecDeque::from([(a, 0u8)]);
    while let Some((p, steps)) = q.pop_front() {
        if p == b { return f32::from(steps.saturating_sub(2)); }
        if steps == 8 { continue; }
        for d in 0..6 {
            let n = p.neighbor(d);
            if !board.in_bounds(n) || seen.contains(&n) { continue; }
            let h = board.site(n);
            if h.impassable || level(n).abs_diff(level(p)) > 2 { continue; }
            let water = h.water > 0 && (n == cut || !is_bridge(h));
            if water && h.water > 1 { continue; }
            seen.insert(n);
            q.push_back((n, steps + 1));
        }
    }
    7.0
}

/// Price a lost crossing from both sides. A short-ranged ground force needs
/// to close more than one with jump jets or guns already in effective range.
fn denial(board: &Board, units: &[Mech], cut: Coord, team: u8) -> f32 {
    let h = board.site(cut);
    let ends: Vec<_> = (0..6).filter(|&d| h.bld.exits >> d & 1 != 0)
        .map(|d| cut.neighbor(d)).filter(|&p| board.in_bounds(p) && !board.get(p).impassable).collect();
    if ends.len() != 2 || ends[0].distance(ends[1]) != 2 { return 0.0; }
    let side = |p: Coord| (p.distance(ends[0]) - p.distance(ends[1])).signum();
    let mut net = 0.0;
    for m in units.iter().filter(|m| m.alive && m.walk_on == 0 && m.pos != cut && m.pos.distance(cut) <= 10) {
        let bank = side(m.pos);
        if bank == 0 { continue; }
        let Some(range) = units.iter().filter(|t| t.alive && t.walk_on == 0 && t.team != m.team && side(t.pos) == -bank)
            .map(|t| m.pos.distance(t.pos)).min() else { continue };
        let reach = m.weapons[..m.num_weapons as usize].iter().enumerate()
            .filter(|(w, _)| m.weapon_ready(*w)).map(|(_, w)| w.wtype.spec().short_range).max().unwrap_or(1);
        let need = ((range - reach + 2) as f32 / 5.0).clamp(0.1, 1.0);
        let jump = f32::from(m.effective_jump_mp());
        let close = 1.0 / (1.0 + m.pos.distance(cut) as f32 / 5.0);
        let price = need * close / (1.0 + jump * 0.6);
        net += if m.team == team { -price } else { price };
    }
    if net.abs() < 0.01 { return 0.0; }
    (net * detour(board, cut, ends[0], ends[1]) * 2.0).clamp(-10.0, 10.0)
}

/// Other seats' public sheets retain the base elevation. A unit flying above
/// a deck is not on it. Use a bounded estimate, leaving resolution to the server.
pub(crate) fn other_loss(board: &Board, mechs: &[Mech], team: u8, hexes: &[Coord]) -> f32 {
    let Some(enc) = board.bystanders.as_ref() else { return 0.0 };
    let ours = enc.beside(mechs, team);
    enc.sheets.others.iter().filter(|u| u.alive && !u.doomed && enc.sheets.attachment(u.id).is_none())
        .filter_map(|u| {
            let c = u.pose.hex.filter(|c| hexes.contains(c))?;
            let h = board.site(c);
            let up = u.pose.elevation;
            let deck = i16::from(h.bld.deck);
            if up > deck { return None; }
            let harm = if up == deck {
                (u.mass_kg.div_ceil(10_000).max(1) as f32 * f32::from(1 + deck + i16::from(h.water))).min(30.0)
            } else { bld6::collapse_damage(h.bld, 1) as f32 };
            Some(if u.team == ours { -harm } else { harm })
        }).sum()
}

/// Empty sections compete with ordinary targets, including a reachable
/// neighbouring section that would take down an occupied span (p.131).
pub(crate) fn offers(board: &Board, units: &[Mech], i: usize) -> Vec<(Coord, f32)> {
    let actor = &units[i];
    if board.spans().is_empty() || !enabled() || actor.walk_on != 0 { return vec![]; }
    let mut out = Vec::new();
    for span in board.spans() {
        let whole = (span.destroyed.len() + 1) * 2 > span.original.len();
        for &c in &span.original {
            if c == actor.pos || !is_bridge(board.site(c)) || board.bld(c).doomed != 0 { continue; }
            let value = denial(board, units, c, actor.team);
            if value != 0.0 || whole || board.bystanders.is_some() {
                out.push((c, value));
            }
        }
    }
    out
}

#[cfg(test)]
mod crossing_tests {
    use super::*;
    use crate::x6::{Bld, Span};

    #[test]
    fn a_late_span_still_has_an_underpass() {
        let mut b = Board::new_flat(1, 34);
        for id in 0..34 {
            let c = Coord::new(0, id);
            *b.bld_mut(c) = Bld { kind: BRIDGE, class: bld6::MEDIUM, deck: 2, span: id as u8, ..Default::default() };
            b.spans_mut().push(Span { original: vec![c], destroyed: vec![] });
        }
        assert_eq!(nearby(&b, Some(Coord::new(0, 33)), 0, 256), [vec![], vec![33]]);
    }

    #[test]
    fn a_second_crossing_and_jump_jets_reduce_the_cost_of_losing_one() {
        let mut b = Board::new_flat(9, 9);
        let c = Coord::new(4, 4);
        for x in 0..9 { b.get_mut(Coord::new(x, 4)).water = 3; }
        *b.bld_mut(c) = Bld { kind: BRIDGE, class: bld6::MEDIUM, exits: 9, deck: 1, ..Default::default() };
        b.spans_mut().push(Span { original: vec![c], destroyed: vec![] });
        let mut units = [Mech::from_template(0, 0, 3), Mech::from_template(1, 1, 3)];
        for (m, y) in units.iter_mut().zip([1, 7]) {
            m.pos = Coord::new(4, y);
            m.num_weapons = 0;
            m.active_jump_jets = 0;
        }
        assert_eq!(denial(&b, &units, c, 0), 0.0);
        units[0].active_jump_jets = 5;
        let lost = denial(&b, &units, c, 0);
        assert!(lost > 0.0);
        assert_eq!(denial(&b, &units, c, 1), -lost);
        b.get_mut(Coord::new(5, 4)).water = 0;
        assert!(denial(&b, &units, c, 0) < lost);
    }
}
