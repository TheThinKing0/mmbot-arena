//! Ground that slows or trips a 'Mech. Rubble (Core p.122): +1 MP and a roll at +0 for each hex entered. Sand (p.122): a roll at +0
//! for a ground step with a level change. Swamp (p.127): +1 MP. Mud (p.124): a roll at -1 for a running 'Mech after each change of
//! facing. None has an effect on line of sight or attacks. An ultra sublevel (`Hex::pit`; p.231, MapPack: Alien Worlds) destroys
//! whatever enters it: no menu offers it, and a displacement into it counts as one off the map.
use crate::hex::{Board, Coord, Hex};
use crate::combat::{apply_damage, roll_on, roll_psr, roll_psr_at};
use crate::los::Arc;
use crate::mech::{Mech, MoveMode, LOC_CT, LOC_LT, LOC_RT};
use crate::movement::MoveCandidate;
use crate::rng::Rng;

/// A step along a road or pavement, which costs no terrain MP and needs no terrain roll (Core p.53).
#[inline]
pub fn along_road(from: Hex, to: Hex) -> bool {
    from.road && to.road
}

/// Rolls of a ground step from `from` into `to` (Core pp.46, 47, 122): one for rubble, one for sand if the level changes. On the
/// bottom of water too, beside the roll for the water (p.47: "all modifiers (including Piloting Skill Rolls required) are
/// cumulative"; Core patch 0272).
#[inline]
pub fn step_rolls(from: Hex, to: Hex) -> u8 {
    if !(to.rubble || to.sand) || along_road(from, to) {
        return 0;
    }
    u8::from(to.rubble) + u8::from(to.sand && from.floor_elevation() != to.floor_elevation())
}

/// `step_rolls` from the hex `a` to its neighbour `b`, each at its ground level: with the exits of the roads (Core p.53), if the
/// board knows them.
#[inline]
pub fn step_rolls_on(board: &Board, a: Coord, b: Coord) -> u8 {
    if board.has_records() {
        return crate::terrain6::entry_rolls(board.site(a), board.site(b));
    }
    step_rolls(board.get(a), board.get(b))
}

/// Extra MP to enter a swamp, also under water (Core p.127), or liquid magma; none along a road.
#[inline]
pub fn swamp_mp(from: Hex, to: Hex) -> i32 {
    if along_road(from, to) { 0 } else { i32::from(to.swamp) + i32::from(to.magma == 2) }
}

// Rapids and torrents, which MegaMek makes of the water in heavy rain and strong wind. Core has no rule for them. Rolls
// made there are at +2 or +3, except the roll for entering the water. MoveStep omits the current on the bottom,
// but charges Terrain.movementCost on ice, even when the rapids appeared after the lake froze.
#[inline]
pub fn rapids_mp(from: Hex, to: Hex) -> u8 {
    if to.rapids != 0 && to.ice.is_some() && !along_road(from, to) && crate::stability() {
        to.rapids
    } else { 0 }
}

/// The roll for entering water at `c` (Core pp.45, 50).
pub fn roll_into_water(board: &Board, m: &Mech, c: Coord, rng: &mut Rng) -> bool {
    roll_psr_at(board, m, c, -current(board.get(c)), rng)
}

/// Modifier of the other piloting rolls in rapids.
#[inline]
pub fn current(h: Hex) -> i32 {
    if h.rapids == 0 { 0 } else { 1 + i32::from(h.rapids) }
}

/// Heat that snow takes off `m` in the Heat Phase (Core pp.103, 125): 1 for each leg, 4 if prone.
#[inline]
pub fn snow_cooling(h: Hex, m: &Mech) -> u8 {
    if !h.snow || h.water > 0 {
        0
    } else if m.prone {
        4
    } else {
        crate::quad6::legs(m).iter().map(|&l| u8::from(m.structure_at(l) > 0)).sum()
    }
}

/// Extra MP of woods, jungle, rough and rubble on the bottom of water (Core pp.47, 48; Core patch 0272).
#[inline]
pub fn bottom_mp(from: Hex, to: Hex) -> i32 {
    if along_road(from, to) { 0 } else { i32::from(to.woods.min(2)) + to.rough_mp(false) }
}

/// A jump of at least one hex into `to` needs the roll on landing (Core p.50).
#[inline]
pub fn landing_rolls(to: Hex, hexes: u8) -> bool {
    to.rubble && hexes > 0
}

/// The roll that every jump needs where gravity is not Terran standard (Core p.121).
pub const STRANGE_GRAVITY_ROLL: i32 = -1;

/// `m`, which has just landed from a jump, falls for that roll.
#[inline]
pub(crate) fn falls_in_strange_gravity(board: &Board, m: &mut Mech, attack_modifier: i32, rng: &mut Rng) -> bool {
    m.weather.gravity != 0 && !crate::industrial::check(board, m, m.pos, STRANGE_GRAVITY_ROLL + attack_modifier, rng)
}

/// Modifier of the roll for a change of facing in mud (Core p.124).
pub const MUD_ROLL: i32 = -1;

/// Changes of facing in this hex need the roll, also on the bottom of water (Core p.123: the effects of terrain modifications
/// stack "with those of the original terrain modified"; Core patch 0272).
#[inline]
pub fn muddy(h: Hex) -> bool {
    h.mud
}

/// Changes of facing in mud that need a roll, `m` being the unit before the move: only when it runs (Core p.124), and never for a
/// quad (p.239).
pub fn mud_turns(board: &Board, m: &Mech, mv: &MoveCandidate) -> u8 {
    if mv.mode != MoveMode::Run || m.prone && !mv.attempt_stand || m.is_quad() || m.is_tripod() {
        return 0;
    }
    if let Some(n) = crate::bldmove6::along(board, m, mv, |b, u| mud_turns(b, u, mv)) {
        return n;
    }
    mv.run_path.turns(m.pos, m.facing, mv.attempt_stand).filter(|t| board.in_bounds(t.0) && muddy(board.get(t.0))).count() as u8
}

/// A displacement to `c` is the end of the unit: off the map, or an ultra sublevel.
#[inline]
pub fn lost(board: &Board, c: Coord) -> bool {
    !board.in_bounds(c) || board.get(c).pit
}

/// Rubble, sand and mud rolls of a move, `m` being the unit before it, also one that waits at the edge.
pub fn count(board: &Board, m: &Mech, mv: &MoveCandidate) -> u8 {
    if let Some(n) = crate::bldmove6::along(board, m, mv, |b, u| count(b, u, mv)) {
        return n;
    }
    if let Some((u, e)) = crate::map_entry::at_origin(board, m, mv) {
        let h = board.get(e);
        return u8::from(mv.mode != MoveMode::Jump && h.rubble).saturating_add(count(board, &u, mv));
    }
    match mv.mode {
        MoveMode::Jump if mv.run_path.attack().is_some() => 0,
        MoveMode::Jump => u8::from(landing_rolls(board.get(mv.dest), mv.hexes_moved))
            + u8::from(m.weather.gravity != 0) + u8::from(m.x6().prototype_jets == 1) + u8::from(m.weather.core_wind),
        MoveMode::Walk | MoveMode::Run => {
            if m.prone && !mv.attempt_stand {
                return 0;
            }
            let mut prior = m.pos;
            let mut n = 0u8;
            let records = board.has_records();
            let mut previous = None;
            for (next, ..) in mv.run_path.steps(m.pos, m.facing, mv.attempt_stand) {
                if !board.in_bounds(next) {
                    break;
                }
                let rolls = if records {
                    step_rolls_on(board, prior, next)
                } else {
                    let to = board.get(next);
                    let from = previous.replace(to).unwrap_or_else(|| board.get(prior));
                    step_rolls(from, to)
                };
                n = n.saturating_add(rolls);
                prior = next;
            }
            n.saturating_add(mud_turns(board, m, mv))
        }
        MoveMode::Stationary => 0,
    }
}

// Magma and hazardous liquid by Tactical Operations: Advanced Rules pp.34-35, 47 and 60; Core has no rule (pp.202, 231). Crust breaks
// into liquid on a 6 when a unit enters, on 4+ when it jumps in. Liquid magma costs +1 MP and does 2D6 to each leg, or to every
// location of a prone 'Mech, front and rear, when entered, when a move starts in it, and once more when that move also ends in it.
// A unit that jumps or falls in is stuck, a displaced one if it fails a roll. One that fell needs three rolls: free from the prone
// hold, stand up, free from the hex. Neither changes piloting rolls. Heat: 2 or 5 for each such hex left, 5 or 10 in the Heat Phase,
// on top of the outside heat cap. Hazardous liquid does random damage when entered and when a move starts in it.
//
// Crust that broke is liquid only for the unit that broke it (`Mech::sunk`) until the server sends the board again.

/// `m` stands on a roof or a deck of its hex, above the ground.
#[inline]
fn above(m: &Mech) -> bool {
    matches!(m.x6().stand, crate::bld6::ROOF | crate::bld6::DECK)
}

/// What `m` meets at `c`: 0 no magma, 1 crust, 2 liquid. None in its own hex if it stands on a bridge over it.
#[inline]
pub fn magma(board: &Board, m: &Mech, c: Coord) -> u8 {
    if board.get(c).magma != 0 && c == m.pos && above(m) {
        return 0;
    }
    match board.get(c).magma {
        1 if m.sunk == Some(c) => 2,
        n => n,
    }
}

fn burn(board: &Board, m: &mut Mech, immediate: bool, rng: &mut Rng) {
    if crate::fall_risk::watching() { return; }
    for loc in 0..8 {
        if m.prone || m.is_leg(loc) {
            for rear in [false, true] {
                if !rear || matches!(loc, LOC_CT | LOC_LT | LOC_RT) {
                    let points = u32::from(rng.roll_2d6());
                    apply_damage(board, m, loc, rear, points, false, false, immediate, rng);
                }
            }
        }
    }
}

fn corrode(board: &Board, m: &mut Mech, immediate: bool, rng: &mut Rng) {
    if crate::fall_risk::watching() { return; }
    let mut points = match rng.d6() {
        1 | 2 => return,
        3 => u32::from(rng.d6() / 2),
        4 => u32::from(rng.d6()),
        5 => u32::from(rng.d6()) + 2,
        _ => u32::from(rng.roll_2d6()),
    };
    let legs = !m.prone && board.get(m.pos).water <= 1;
    let arc = if legs { Arc::Front } else { [Arc::Front, Arc::Rear, Arc::Left, Arc::Right][rng.gen_range(4)] };
    while points > 0 {
        let group = points.min(5);
        points -= group;
        let (loc, rear, tac) = if legs { (crate::quad6::kick_location(m, arc, rng), false, false) } else { roll_on(board, m, arc, rng) };
        apply_damage(board, m, loc, rear, group, tac, false, immediate, rng);
    }
}

/// `m` enters `at`; crust breaks on `breaks` or more. Leaves `m.pos` as it was unless the unit is destroyed.
pub(crate) fn enter(board: &Board, m: &mut Mech, at: Coord, breaks: u8, immediate: bool, rng: &mut Rng) {
    let h = board.get(at);
    if h.magma == 0 && !h.acid || !m.alive || at == m.pos && above(m) {
        return;
    }
    let from = m.pos;
    m.pos = at;
    if magma(board, m, at) == 1 && rng.d6() >= breaks {
        m.sunk = Some(at);
    }
    if magma(board, m, at) == 2 {
        burn(board, m, immediate, rng);
    }
    if h.acid {
        corrode(board, m, immediate, rng);
    }
    if m.alive {
        m.pos = from;
    }
}

/// A move starts here. True if that is in liquid magma.
pub(crate) fn start(board: &Board, m: &mut Mech, rng: &mut Rng) -> bool {
    if !m.alive || !board.in_bounds(m.pos) {
        return false;
    }
    let liquid = magma(board, m, m.pos) == 2;
    if liquid {
        burn(board, m, true, rng);
    }
    if board.get(m.pos).acid && !above(m) {
        corrode(board, m, true, rng);
    }
    liquid
}

/// The move that started in liquid magma has ended.
pub(crate) fn stay(board: &Board, m: &mut Mech, rng: &mut Rng) {
    if m.alive && magma(board, m, m.pos) == 2 {
        burn(board, m, true, rng);
    }
}

/// A jump has landed.
pub(crate) fn land(board: &Board, m: &mut Mech, rng: &mut Rng) {
    crate::mines6::enter(board, m, m.pos, true, rng);
    enter(board, m, m.pos, 4, true, rng);
    m.stuck |= magma(board, m, m.pos) == 2;
}

/// `m` was displaced into its hex, without a fall, or `landed` there with a death from above.
pub(crate) fn shoved(board: &Board, m: &mut Mech, landed: bool, immediate: bool, rng: &mut Rng) {
    (m.stuck, m.held_prone) = (false, false);
    // A DFA already triggered its field at cd_land, including on a miss.
    if !landed { crate::mines6::enter(board, m, m.pos, immediate, rng); }
    enter(board, m, m.pos, 6, immediate, rng);
    if m.alive && magma(board, m, m.pos) == 2 {
        m.stuck = landed || !roll_psr(m, 0, rng);
    }
}

/// At the end of a round: what is rolled before the next attacks. A stuck unit tries to get free, and each unit makes its sensor
/// check against Low Visibility.
pub fn next_round(board: &Board, mechs: &mut [Mech], rng: &mut Rng) {
    for m in mechs.iter_mut().filter(|m| m.alive && m.stuck) {
        m.stuck = !roll_psr_at(board, m, m.pos, 0, rng);
    }
    crate::probe::sensor_checks(mechs, rng);
}

/// Damage points to expect on entering `h`.
pub fn entry_damage(h: Hex, jump: bool) -> f32 {
    (match h.magma {
        0 => 0.0,
        1 => 14.0 / if jump { 2.0 } else { 6.0 },
        _ => 14.0,
    }) + if h.acid { 3.0 } else { 0.0 }
}

/// The damage of entering `h` in piloting rolls, for the menu and the scores: one roll for each 4 points, or part of them.
#[inline]
pub fn step_harm(h: Hex, jump: bool) -> u8 {
    if h.magma == 0 && !h.acid {
        return 0;
    }
    (entry_damage(h, jump) / 4.0).ceil() as u8 + u8::from(jump && h.magma > 0)
}

/// `step_harm` of every hex that `mv` enters.
pub fn harm(board: &Board, m: &Mech, mv: &MoveCandidate) -> u8 {
    if let Some(n) = crate::bldmove6::along(board, m, mv, |b, u| harm(b, u, mv)) {
        return n;
    }
    if let Some((u, e)) = crate::map_entry::at_origin(board, m, mv) {
        return if mv.mode == MoveMode::Jump { 0 } else { step_harm(board.get(e), false) }.saturating_add(harm(board, &u, mv));
    }
    match mv.mode {
        MoveMode::Jump => if mv.run_path.attack().is_some() { 0 } else { step_harm(board.get(mv.dest), true) },
        MoveMode::Walk | MoveMode::Run => mv.run_path.steps(m.pos, m.facing, mv.attempt_stand)
            .filter(|s| board.in_bounds(s.0))
            .fold(0u8, |n, s| n.saturating_add(step_harm(board.get(s.0), false))),
        MoveMode::Stationary => 0,
    }
}

/// `harm`, and that of ending a move in liquid magma that started in it, which is the same for every way to one place.
pub fn price(board: &Board, m: &Mech, mv: &MoveCandidate) -> u8 {
    price_known(board, m, mv, true)
}

/// `price`, where `hurts` is false if `move_paths::path_look` found the way harmless.
pub(crate) fn price_known(board: &Board, m: &Mech, mv: &MoveCandidate, hurts: bool) -> u8 {
    let stays = m.walk_on == 0 && magma(board, m, m.pos) == 2 && magma(board, m, mv.dest) == 2;
    let mut cost = if hurts { harm(board, m, mv) } else { 0 }.saturating_add(if stays { 4 } else { 0 });
    if m.x6().industrial() && board.in_bounds(mv.dest)
        && crate::industrial::drowning(m, crate::bldbridge6::covered(board.site(mv.dest), mv.x6().stand).water, mv.end_prone) {
        // Price a forced escape like a certain fall. On the last chance to
        // leave, all the surviving armour and structure are at stake.
        let loss = if m.x6().water_due() {
            let pips = m.total_armor() + m.internal.iter().map(|&v| u32::from(v)).sum::<u32>();
            pips.div_ceil(4).min(128) as u8
        } else { crate::move_paths::CERTAIN_FALL };
        cost = cost.saturating_add(loss).min(192);
    }
    cost.saturating_add(crate::mines6::path_price(board, m, mv))
}

/// Heat Phase heat of magma under `m`.
#[inline]
pub fn magma_heat(board: &Board, m: &Mech, at: Coord) -> u8 {
    5 * magma(board, m, at)
}

/// Heat of the magma hexes that `mv` enters and leaves again while less than `paid` MP is spent; `m` is the unit before the move, `sunk` the crust
/// that broke under it since.
pub fn heat_left(board: &Board, m: &Mech, sunk: Option<Coord>, mv: &MoveCandidate, paid: u8) -> u8 {
    if let Some(n) = crate::bldmove6::along(board, m, mv, |b, u| heat_left(b, u, sunk, mv, paid)) {
        return n;
    }
    if m.walk_on != 0 {
        return crate::map_entry::at_origin(board, m, mv).map_or(0, |(u, _)| heat_left(board, &u, sunk, mv, paid));
    }
    let mut u = *m;
    u.sunk = sunk.or(m.sunk);
    let leave = |c: Coord| match magma(board, &u, c) {
        0 => 0u8,
        1 => 2,
        _ => 5,
    };
    match mv.mode {
        MoveMode::Walk | MoveMode::Run => {
            let mut prior = m.pos;
            let mut heat = 0u8;
            for (next, _, _, spent) in mv.run_path.steps(m.pos, m.facing, mv.attempt_stand) {
                if spent >= paid || !board.in_bounds(next) {
                    break;
                }
                if prior != m.pos {
                    heat = heat.saturating_add(leave(prior));
                }
                prior = next;
            }
            heat
        }
        _ => 0,
    }
}

#[cfg(test)]
#[path = "ground_checks.rs"]
mod ground_checks;
