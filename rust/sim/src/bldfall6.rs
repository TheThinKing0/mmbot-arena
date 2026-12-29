//! Destroyed structures: collapse, the falls and damage it causes, and what is left of the hex (Core pp.115-116, 131-137).
use crate::bld6::{self, BRIDGE, CASTLE_BRIAN, CIVILIAN, DECK, GROUND, READ, ROOF, WALL};
use crate::armour6::{HitClass, Source};
use crate::bldhit6::{put, upper};
use crate::combat::{apply_fall, apply_fall_arc, roll_hit_location, PhysTable};
use crate::displace::{destroy, displace, in_air, Displaced};
use crate::hex::{Board, Coord};
use crate::los::Arc;
use crate::mech::Mech;
use crate::melee6::dropped_on;
use crate::rng::Rng;
use crate::x6::{Bld, Site};

pub(crate) use crate::bldmove6::come_down;

const FALL: HitClass = HitClass::of(Source::Fall);

/// Core p.135: a Destroy Check with `bonus` on the roll. A civilian hex has none: it is destroyed.
pub fn destroy_check(b: Bld, bonus: i32, rng: &mut Rng) -> bool {
    b.class != 0 && (b.class == CIVILIAN || i32::from(rng.roll_2d6()) + bonus >= bld6::row(b.class).destroy_tn)
}

/// The living units in the hex: `upper` those on its roof or deck, else those inside, under or on its ground.
pub fn units(mechs: &[Mech], hex: Coord, upper: bool) -> Vec<usize> {
    (0..mechs.len())
        .filter(|&i| {
            let m = &mechs[i];
            m.alive && m.pos == hex && m.walk_on == 0 && !in_air(m) && crate::bldhit6::upper(m.x6().stand) == upper
        })
        .collect()
}

/// p.136: takes the structure off the board. A 'Mech-scale building leaves rubble, a civilian one from four levels up.
/// BLD-N6: a bridge leaves its own, whatever lies under it, as MegaMek plays it; water stays.
pub(crate) fn clear(board: &mut Board, hex: Coord) {
    let b = std::mem::take(board.bld_mut(hex));
    let h = board.get_mut(hex);
    (h.building_class, h.building_height) = (0, 0);
    if b.class != CIVILIAN || b.levels >= 4 {
        // Rough ground of the hex stays, and costs its own MP (p.47).
        (h.rough_too, h.rubble, h.rough) = (h.rough && (h.rough_too || !h.rubble), true, true);
    }
    // p.136: the collapse puts the fire out. A bridge burns as any building, the hex under its deck too (owner, 22 Dec, F-R1).
    if h.fire != 0 {
        h.fire = 0;
        crate::fire_smoke::set_haze(h);
    }
}

/// Destroys the structure of `hex` now and settles what happens to the units in it. `immediate`: consciousness rolls
/// at once (Movement Phase). The last hex of a bridge that may fall takes the rest with it (p.131).
pub fn collapse(board: &mut Board, mechs: &mut [Mech], hex: Coord, immediate: bool, rng: &mut Rng) {
    collapse_with(board, mechs, hex, immediate, &|_| 0, rng)
}

fn collapse_with(board: &mut Board, mechs: &mut [Mech], hex: Coord, immediate: bool, prior: &dyn Fn(usize) -> i32, rng: &mut Rng) {
    let b = board.bld(hex);
    if b.class == 0 {
        return;
    }
    // p.137: the unit at the bottom first.
    for i in units(mechs, hex, false) {
        bury(board, &mut mechs[i], b, immediate, rng);
        crate::terrain6::settle(board, mechs, i, immediate, rng);
    }
    let _down = crate::terrain6::coming_down(hex);
    for i in units(mechs, hex, true) {
        let levels = (bld6::floor(board, &mechs[i]) - bld6::floor_at(board, hex, GROUND)).max(0) as u8;
        match units(mechs, hex, false).first() {
            Some(&low) if levels < 2 => fall_among(board, mechs, i, low, levels, immediate, rng),
            Some(&low) => fall_onto(board, mechs, i, low, levels, immediate, prior(low), rng),
            None => {
                mechs[i].x6_mut().stand = GROUND;
                apply_fall(board, &mut mechs[i], levels, immediate, rng);
                crate::terrain6::settle(board, mechs, i, immediate, rng);
            }
        }
    }
    clear(board, hex);
    for m in mechs.iter_mut().filter(|m| m.pos == hex) {
        m.x6_mut().stand = GROUND;
    }
    if b.kind == BRIDGE {
        let Some(s) = board.spans_mut().get_mut(b.span as usize) else { return };
        s.destroyed.push(hex);
        if s.destroyed.len() * 2 > s.original.len() {
            for c in s.original.clone() {
                if board.bld(c).kind == BRIDGE {
                    collapse_with(board, mechs, c, immediate, prior, rng);
                }
            }
        }
    }
}

/// pp.136-137: collapse damage from the front on the Hit Location Table, in 5-point groups. A shield counts, here and against
/// a 'Mech that falls on the unit (p.195, external sources); to special armour both are falls (p.202). Gravity multiplies the sum,
/// rounded up (p.137).
fn bury(board: &Board, m: &mut Mech, b: Bld, immediate: bool, rng: &mut Rng) {
    let mut rem = m.weather.fall(bld6::collapse_damage(b, m.height_levels()));
    while rem > 0 && m.alive {
        let points = rem.min(5);
        rem -= points;
        let (loc, rear, tac) = crate::quad6::physical_location(board, m, PhysTable::Full, Arc::Front, rng);
        dropped_on(board, m, loc, rear, points, FALL, tac, immediate, rng);
    }
}

/// p.116 asks for two levels. A shorter fall, from a Level 1 bridge with a prone unit under it, is an ordinary one, and then
/// a domino effect in the direction of the fall, as MegaMek plays it.
fn fall_among(board: &mut Board, mechs: &mut [Mech], faller: usize, low: usize, levels: u8, immediate: bool, rng: &mut Rng) {
    mechs[faller].x6_mut().stand = GROUND;
    let (arc, ahead) = if rng.d6() == 1 { (Arc::Rear, 3) } else { (Arc::Front, 0) };
    apply_fall_arc(board, &mut mechs[faller], levels, immediate, rng, Some(arc));
    if crate::terrain6::settle(board, mechs, faller, immediate, rng) {
        return; // an avalanche has taken it out of the hex
    }
    if mechs[faller].alive && mechs[low].alive {
        let ways = legal_ways(board, mechs, low, mechs[low].pos);
        let dir = [0, 1, 5, 2, 4, 3].iter().map(|o| (ahead + o) % 6).find(|d| ways.contains(d)).unwrap_or(ahead);
        crate::displace::domino(board, mechs, faller, low, dir, immediate, rng);
    }
}

/// p.116: `faller` comes down with its roof or deck on the unit below.
fn fall_onto(board: &mut Board, mechs: &mut [Mech], faller: usize, low: usize, levels: u8, immediate: bool, prior: i32, rng: &mut Rng) {
    let here = mechs[low].pos;
    let t = mechs[low];
    crate::move_rules::count(crate::move_rules::C_FALL_ABOVE);
    mechs[faller].x6_mut().stand = GROUND;
    if i32::from(rng.roll_2d6()) >= 7 + t.earned_tmm() + i32::from(crate::bldsight6::target_cover(board.site(here), t.x6().stand, t.prone)) {
        let per = u32::from(mechs[faller].tonnage).div_ceil(10);
        let mut rem = per * (i32::from(levels) - i32::from(t.height_levels())).max(1) as u32;
        if crate::bldsight6::water(board, &t) >= t.height_levels() {
            rem /= 2;
        }
        let table = if t.prone { PhysTable::Full } else { PhysTable::Punch };
        while rem > 0 && mechs[low].alive {
            let points = rem.min(5);
            rem -= points;
            let (loc, rear, tac) = crate::quad6::physical_location(board, &mechs[low], table, Arc::Front, rng);
            dropped_on(board, &mut mechs[low], loc, rear, points, FALL, tac, immediate, rng);
        }
        let slid = crate::terrain6::settle(board, mechs, low, immediate, rng);
        apply_fall_arc(board, &mut mechs[faller], levels, immediate, rng, Some(Arc::Rear));
        crate::terrain6::settle(board, mechs, faller, immediate, rng);
        if !mechs[low].alive || slid {
            return;
        }
        let legal = legal_ways(board, mechs, low, here);
        push_out_with(board, mechs, low, legal, immediate, prior, rng);
    } else {
        let top = i32::from(bld6::floor_at(board, here, GROUND)) + i32::from(levels);
        let mut near: Vec<Coord> = legal_ways(board, mechs, faller, here).into_iter().map(|d| here.neighbor(d))
            .filter(|&n| board.in_bounds(n)).collect();
        // p.116: an adjacent hex, an empty one if there is one; p.131: another one if a wall holds.
        while !near.is_empty() {
            let below = |n: Coord| (0..mechs.len()).find(|&j| {
                let (m, stand) = (&mechs[j], beside(board.site(n), top, mechs[faller].prone));
                j != faller && m.alive && !in_air(m) && bld6::same_place(board, bld6::place(m), (n, stand))
            });
            let empty: Vec<Coord> = near.iter().copied().filter(|&n| below(n).is_none()).collect();
            let pool = if empty.is_empty() { &near } else { &empty };
            let n = pool[rng.gen_range(pool.len())];
            if board.get(n).pit {
                return destroy(&mut mechs[faller], true);
            }
            let there = below(n);
            let entry = if onto_roof(board.site(n), top) { Entry::Free } else { enter(board, n, rng) };
            if entry == Entry::Held {
                near.retain(|&c| c != n);
                continue;
            }
            if let Some(v) = there {
                crate::displace::domino(board, mechs, faller, v, here.direction_to(n), immediate, rng);
            }
            land_beside(board, mechs, faller, n, top, entry, immediate, rng);
            return;
        }
        destroy(&mut mechs[faller], false);
    }
}

/// p.116: the unit fallen on goes to a random adjacent hex, with a roll at +2.
pub(crate) fn push_out(board: &mut Board, mechs: &mut [Mech], unit: usize, legal: Vec<u8>, immediate: bool, rng: &mut Rng) {
    push_out_with(board, mechs, unit, legal, immediate, 0, rng)
}

fn push_out_with(board: &mut Board, mechs: &mut [Mech], unit: usize, mut legal: Vec<u8>, immediate: bool, prior: i32, rng: &mut Rng) {
    while !legal.is_empty() {
        let dir = legal[rng.gen_range(legal.len())];
        match displace(board, mechs, unit, dir, Some(2 + prior), false, immediate, rng) {
            Displaced::Prohibited | Displaced::Held => legal.retain(|&d| d != dir),
            _ => return,
        }
    }
    destroy(&mut mechs[unit], false);
}

/// Reading C11: a unit that falls from level `top` stays on the roof of a lower building, as MegaMek plays it.
fn onto_roof(h: Site, top: i32) -> bool {
    !READ.scatter_inside && !matches!(h.bld.class, 0 | CIVILIAN) && h.bld.kind != BRIDGE && i32::from(bld6::hex_floor(h, ROOF)) <= top
}

/// Where a unit that falls from level `top` into the hex ends: at its ground level, but on a deck below it (BLD-N7).
pub(crate) fn beside(h: Site, top: i32, prone: bool) -> u8 {
    if onto_roof(h, top) { ROOF } else { crate::bldbridge6::displaced_to(h, top as i8, prone) }
}

/// p.133, reading C11: the unit falls from level `top` into `n`, to the ground level inside a building there.
#[allow(clippy::too_many_arguments)]
fn land_beside(board: &mut Board, mechs: &mut [Mech], unit: usize, n: Coord, top: i32, entry: Entry, immediate: bool, rng: &mut Rng) {
    let stand = beside(board.site(n), top, mechs[unit].prone);
    put(&mut mechs[unit], (n, stand));
    let drop = (top - i32::from(bld6::floor(board, &mechs[unit]))).max(0) as u8;
    apply_fall(board, &mut mechs[unit], drop, immediate, rng);
    if crate::terrain6::settle(board, mechs, unit, immediate, rng) {
        return;
    }
    if upper(stand) {
        support(board, mechs, unit, immediate, rng);
    } else {
        settle_entry(board, mechs, unit, entry, immediate, rng);
    }
}

/// The directions in which `unit` may be displaced from `from` (p.116, by MegaMek's test of a displacement), without those into a
/// Castle Brian (p.134). `displace` asks it only on a board with structures. Unchecked: whether MegaMek measures the rise for a unit
/// that has fallen from a roof and missed from that roof; here, its `stand` being GROUND by then, from the ground of the hex.
pub fn legal_ways(board: &Board, mechs: &[Mech], unit: usize, from: Coord) -> Vec<u8> {
    (0..6u8)
        .filter(|&d| {
            let n = from.neighbor(d);
            crate::combat::mm_valid_displacement(board, mechs, unit, from, d, 0) && !crate::equipment_rules::advance_excluded(n)
                && !(board.has_bld() && board.in_bounds(n) && refuses(board.bld(n)))
        })
        .collect()
}

/// p.134: nothing forces a 'Mech into a Castle Brian.
pub fn refuses(b: Bld) -> bool {
    b.class == bld6::CASTLE_BRIAN && b.kind != BRIDGE
}

/// What a hex does to a unit that something other than its own movement forces in at ground level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// It enters, and the structure, if any, stands.
    Free,
    /// It enters, and the structure collapses once the unit's fall or piloting roll is made (reading C4).
    Breaks,
    /// It stays where it is: a wall that stands (p.131) or a Castle Brian (p.134).
    Held,
}

/// pp.131, 133-134: the immediate Destroy Check of an involuntary entry into `hex`.
pub fn enter(board: &Board, hex: Coord, rng: &mut Rng) -> Entry {
    let b = board.bld(hex);
    if b.class == 0 || b.kind == BRIDGE {
        Entry::Free
    } else if refuses(b) {
        Entry::Held
    } else if destroy_check(b, 0, rng) {
        Entry::Breaks
    } else if b.kind == bld6::WALL {
        Entry::Held
    } else {
        Entry::Free
    }
}

/// The unit is in its new hex, its fall or roll made: it is inside now, and what gave way comes down.
pub fn settle_entry(board: &mut Board, mechs: &mut [Mech], unit: usize, entry: Entry, immediate: bool, rng: &mut Rng) {
    let pos = mechs[unit].pos;
    if !board.in_bounds(pos) {
        return;
    }
    put(&mut mechs[unit], (pos, bld6::ground_stand(board.site(pos))));
    if entry == Entry::Breaks {
        if immediate { come_down(board, mechs, pos, rng) } else { collapse(board, mechs, pos, false, rng) }
    }
}

/// What a roof or deck lacks to carry a 'Mech, in weight classes (pp.131, 134-135). 0 carries it. A civilian structure has "None" in
/// the table: it carries no 'Mech, a light quad (class 0, p.239) no more than another.
pub fn overload(b: Bld, m: &Mech) -> i32 {
    let (class, support) = (crate::bldburn6::carried_class(m), bld6::row(b.class).support);
    i32::from(if support == 0 { class.max(1) } else { class.saturating_sub(support) })
}

/// pp.134-135: the check for a unit that has just moved, or been moved, onto a roof or deck. True if it collapsed.
pub fn support(board: &mut Board, mechs: &mut [Mech], unit: usize, immediate: bool, rng: &mut Rng) -> bool {
    if !board.has_bld() || !mechs[unit].alive || !board.in_bounds(mechs[unit].pos) {
        return false;
    }
    let (pos, stand) = bld6::place(&mechs[unit]);
    let b = board.bld(pos);
    if b.class == 0 || !upper(stand) {
        return false;
    }
    let over = overload(b, &mechs[unit]);
    if over == 0 || !destroy_check(b, 2 * over, rng) {
        return false;
    }
    if immediate { come_down(board, mechs, pos, rng) } else { collapse(board, mechs, pos, false, rng) }
    true
}

/// Where a unit placed in the hex `c` as the game starts stands, if nobody says otherwise: at the ground level, inside a building
/// (p.132); on a deck too low to stand under (p.53); on a wall (p.131) or a Castle Brian (p.132), which nobody starts inside.
pub fn start_stand(board: &Board, c: Coord, prone: bool) -> u8 {
    if !board.has_bld() {
        return GROUND;
    }
    let h = board.site(c);
    match (h.bld.class, h.bld.kind) {
        (0, _) => GROUND,
        (_, BRIDGE) if !crate::bldbridge6::clears(h, prone) => DECK,
        (class, WALL) if class != CIVILIAN => ROOF,
        (CASTLE_BRIAN, bld6::STANDARD) => ROOF,
        _ => bld6::ground_stand(h),
    }
}

/// `start_stand` for every unit on the map that has no place of its own in a structure's hex.
pub fn stand_placed(board: &Board, mechs: &mut [Mech]) {
    if !board.has_bld() {
        return;
    }
    for m in mechs.iter_mut().filter(|m| m.alive && m.walk_on == 0 && m.x6().stand == GROUND && board.in_bounds(m.pos)) {
        let place = (m.pos, start_stand(board, m.pos, m.prone));
        put(m, place);
    }
}

/// The start of a game, for the loop that plays it: once, with all units placed, before the first Initiative roll. Never for a
/// state from within a game, whose units have stood there before. A board without structures: nothing, no die.
pub fn begin_game(board: &mut Board, mechs: &mut [Mech], rng: &mut Rng) {
    if board.has_bld() {
        stand_placed(board, mechs);
        weigh_placed(board, mechs, |_| true, rng);
    }
}

/// The units of `placed` have just been placed. BLD-C6: a roof or deck is weighed, as MegaMek does (p.134); a start inside a
/// civilian building destroys it (p.132). What this does to a unit is over before the first phase.
pub fn weigh_placed(board: &mut Board, mechs: &mut [Mech], placed: impl Fn(usize) -> bool, rng: &mut Rng) {
    if !board.has_bld() {
        return;
    }
    for i in 0..mechs.len() {
        let (pos, stand) = bld6::place(&mechs[i]);
        if !placed(i) || !mechs[i].alive || mechs[i].walk_on != 0 {
            continue;
        }
        if board.bld(pos).class == CIVILIAN && !matches!(stand, ROOF | DECK) && board.bld(pos).kind != BRIDGE {
            come_down(board, mechs, pos, rng);
        } else {
            support(board, mechs, i, true, rng);
        }
    }
    crate::combat::rolls_for_twenty(board, mechs, rng);
    mechs.iter_mut().for_each(|m| m.damage_taken_this_phase = 0);
}

/// p.137: every hex marked in this attack phase collapses, then the rolls that its damage calls for: one roll at most for
/// 20 points in the phase (p.110, reading C4b). `earlier`: each unit's modifiers from physical attacks. The hexes.
pub fn end_attack_phase(board: &mut Board, mechs: &mut [Mech], earlier: impl Fn(usize) -> i32, rng: &mut Rng) -> Vec<Coord> {
    if !board.has_bld() {
        return vec![];
    }
    let doomed: Vec<Coord> = (0..board.hexes.len())
        .filter(|&i| board.bld_at(i).doomed != 0)
        .map(|i| Coord::new((i % board.width as usize) as i16, (i / board.width as usize) as i16))
        .collect();
    if doomed.is_empty() {
        return doomed;
    }
    let before = mechs.to_vec();
    // Only rolls already owed before this collapse contribute. A new 20-point roll waits until afterwards.
    let prior = |i: usize| earlier(i) + i32::from(before[i].damage_taken_this_phase >= 20);
    for &c in &doomed {
        collapse_with(board, mechs, c, false, &prior, rng);
    }
    roll_after(board, mechs, &before, earlier, rng);
    doomed
}

/// The rolls that a collapse in an attack phase calls for, once each. `before`: the units before it.
pub(crate) fn roll_after(board: &mut Board, mechs: &mut [Mech], before: &[Mech], earlier: impl Fn(usize) -> i32, rng: &mut Rng) {
    for (i, b) in before.iter().enumerate() {
        crate::combat::checks_after_collapse(board, &mut mechs[i], b, earlier(i), rng);
        crate::terrain6::settle(board, mechs, i, false, rng);
    }
}
