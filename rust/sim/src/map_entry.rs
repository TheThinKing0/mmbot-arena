//! Walk-on deployment (Core p.37): the loser of a 2d6 roll chooses its home edge, the winner takes the opposite one,
//! and each unit enters through a hex of its edge when it moves. The entry hex costs MP as an ordinary step.
use crate::hex::{Board, Coord};
use crate::mech::{Mech, MoveMode};
use crate::movement::{plain_step, prepare_occupancy, MoveCandidate, MoveScratch, RunPath};
use crate::rng::Rng;
use crate::move_window::{ground_search_from, MoveWindow, Seed, NO_DIR};

/// The hexes of home edge `edge` (0 north, 1 east, 2 south, 3 west) in a fixed order. MegaMek's lobby also has corners
/// (4 NW, 5 NE, 6 SE, 7 SW: half of each side) and "Edge" (8, all four), and a zone can lie `edge / 10` hexes further in.
pub fn edge_hexes(board: &Board, edge: u8) -> Vec<Coord> {
    let (w, h) = (board.width as i16, board.height as i16);
    if edge > 3 {
        let o = i16::from(edge / 10);
        let zone = |x: i16, y: i16| {
            let (west, east, north, south) = (x == o, x == w - 1 - o, y == o, y == h - 1 - o);
            let inside = x >= o && x < w - o && y >= o && y < h - o;
            match edge % 10 {
                0 => north,
                1 => east,
                2 => south,
                3 => west,
                4 => inside && (west && y < h / 2 || north && x < w / 2),
                5 => inside && (east && y < h / 2 || north && x > w / 2),
                6 => inside && (east && y > h / 2 || south && x > w / 2),
                7 => inside && (west && y > h / 2 || south && x < w / 2),
                _ => inside && (west || east || north || south),
            }
        };
        return (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| zone(x, y)).map(|(x, y)| Coord::new(x, y)).collect();
    }
    match edge {
        0 => (0..w).map(|x| Coord::new(x, 0)).collect(),
        1 => (0..h).map(|y| Coord::new(w - 1, y)).collect(),
        2 => (0..w).map(|x| Coord::new(x, h - 1)).collect(),
        _ => (0..h).map(|y| Coord::new(0, y)).collect(),
    }
}

/// MP to enter hex `c` from off the map (Core pp.37, 224): a step from a hex of its own level and depth. Depth 1 costs 2.
pub fn entry_cost(board: &Board, m: &Mech, c: Coord) -> Option<u8> {
    let h = board.get(c);
    let max_elev = if m.has_hip_or_leg_level_restriction() { 1 } else { 2 };
    if board.has_records() {
        let to = board.site(c);
        let land = crate::terrain6::outside(to);
        return if to.bld.class != 0 { crate::bldmove6::step(land, to, max_elev, m) } else { crate::movement::met_step(land, to, max_elev, m) };
    }
    plain_step(crate::hex::Hex { elevation: h.elevation, water: h.water, ..Default::default() }, h, max_elev, m)
}

/// Every walking or running move through a hex of the unit's home edge, any facing in the entry hex. A unit with no
/// entry gets one stationary move, which destroys it (p.37). With Core 0206/0991 a friendly edge hex can start
/// a path but never finish it. The minimum-movement exception is a stop.
/// A 'Mech whose gyro was destroyed before the game has no entry: it "cannot stand up or leave its hex" (p.98), and a unit that
/// cannot move onto the battlefield "is destroyed" (p.224; ruling of 23 Dec 2026).
pub fn menu(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>) {
    menu_for(board, mechs, idx, scratch, out, crate::rows::enabled());
}

fn menu_for(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>, through: bool) {
    out.clear();
    let m = &mechs[idx];
    let walk = m.effective_walk_mp();
    let enters = !m.has_destroyed_gyro();
    if enters && !m.is_immobile() && walk > 0 {
        prepare_occupancy(board, mechs, idx, scratch);
        let restricted = m.has_hip_or_leg_level_restriction();
        let barred = if through { &scratch.occupied_enemy } else { &scratch.occupied_any };
        let edge = edge_hexes(board, m.walk_on - 1);
        let n_hexes = board.width as usize * board.height as usize;
        // After a failed booster the unit chooses again, a run and nothing else (Core pp.44, 204).
        let again = chooses_again(board, m);
        let mut ways = if again {
            vec![(MoveMode::Run, crate::boosters::run_limit(m), 2, 0)]
        } else {
            vec![(MoveMode::Walk, walk, 1u8, 0u8), (MoveMode::Run, m.effective_run_mp(), 2, 0)]
        };
        let devices = crate::boosters::ready(m, board.switches.on(crate::equipment_switches::BOOSTED_WALK_ON));
        ways.extend(crate::boosters::tiers_with(m, devices).map(|(boost, mp)| (MoveMode::Run, mp, 2, boost)));
        // The MP that a cheaper way has: walking, a plain run, a run with one device.
        let mut below = if again { 0 } else { walk };
        for (mode, limit, heat, boost) in ways {
            let limit = limit.min(RunPath::MAX_MP);
            let starts: Vec<(usize, u8, bool)> = edge
                .iter()
                .filter_map(|&e| {
                    let i = board.index(e);
                    let c = entry_cost(board, m, e)?;
                    (!barred[i] && c <= limit).then_some((i, c, board.get(e).water > 0))
                })
                .collect();
            let seed = Seed {
                start_idx: 0, facings: 0x3F, start_mp: 0, budget: limit, hexes: 1, back: false, standing_up: false,
                backward_ok: mode == MoveMode::Walk, max_elev: if restricted { 1 } else { 2 }, restricted,
            };
            ground_search_from(board, m, &scratch.occupied_enemy, &seed, &starts, &mut scratch.ground_paths);
            for h in 0..n_hexes {
                if scratch.occupied_any[h] {
                    continue;
                }
                let dest = Coord::new((h % board.width as usize) as i16, (h / board.width as usize) as i16);
                for facing in 0..6u8 {
                    let (mp, hexes, water, path) = scratch.ground_paths.best(h * 6 + facing as usize);
                    // running within the walking MP is dominated (more heat, same modifiers)
                    if mp == u8::MAX || (mode == MoveMode::Run && mp <= below) {
                        continue;
                    }
                    out.push(MoveCandidate {
                        dest, facing, mode, hexes_moved: hexes, mp_spent: mp, heat, attempt_stand: false,
                        end_prone: false, entered_water: water, run_path: path, boost, x6: Default::default(),
                    });
                }
            }
            if crate::terrain6::offers_ways_round(board) {
                ways_round(board, m, (mode, seed, heat, boost), &starts, scratch, out);
            }
            if mode == MoveMode::Run {
                below = limit;
            }
        }
        crate::boosters::name_devices_of(devices, out);
    }
    if enters {
        minimum_entries(board, mechs, idx, scratch, out);
        jump_entries(board, mechs, idx, scratch, out, through);
    }
    if out.is_empty() {
        out.push(MoveCandidate {
            dest: m.pos, facing: m.facing, mode: MoveMode::Stationary, hexes_moved: 0, mp_spent: 0, heat: 0,
            attempt_stand: false, end_prone: false, entered_water: false, run_path: RunPath::default(), boost: 0, x6: Default::default(),
        });
    }
}

/// Minimum Movement onto the map (Core pp.49, 224; Core patch 0264): with 1 MP a unit may enter a hex of its edge "even if it does
/// not have the MP normally required". It is a run, and the only thing the unit does; it stands there with any facing.
fn minimum_entries(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>) {
    let m = &mechs[idx];
    let full = if chooses_again(board, m) { crate::boosters::run_limit(m) } else { m.effective_run_mp() };
    let run = full.min(RunPath::MAX_MP);
    if m.is_immobile() || run == 0 || m.prone {
        return;
    }
    prepare_occupancy(board, mechs, idx, scratch);
    for e in edge_hexes(board, m.walk_on - 1) {
        let Some(cost) = entry_cost(board, m, e).filter(|&c| c > run && !scratch.occupied_any[board.index(e)]) else { continue };
        for facing in 0..6u8 {
            out.push(MoveCandidate {
                dest: e, facing, mode: MoveMode::Run, hexes_moved: 1, mp_spent: cost, heat: 2, attempt_stand: false,
                end_prone: false, entered_water: board.get(e).water > 0, run_path: RunPath::default(), boost: 0, x6: Default::default(),
            });
        }
    }
}

/// Under the switch `WALK_ON_PATHS`, on a map with sand or mud: the paths onto the map that another path to the same end does not beat,
/// such as a drier one (`move_paths`; Core pp.122, 124), after the ordinary entries of the mode. One search for each entry hex, whose
/// own rolls and fire count.
fn ways_round(board: &Board, m: &Mech, (mode, seed, heat, boost): (MoveMode, Seed, u8, u8), starts: &[(usize, u8, bool)],
    scratch: &MoveScratch, out: &mut Vec<MoveCandidate>) {
    let run = mode == MoveMode::Run;
    let seeds: Vec<_> = starts.iter().map(|&(start_idx, start_mp, _)| (mode, Seed { start_idx, start_mp, ..seed }, 0, heat, boost)).collect();
    let entries: Vec<_> = starts.iter().map(|&(start_idx, _, water)| {
        let h = board.hexes[start_idx];
        let c = Coord::new((start_idx % board.width as usize) as i16, (start_idx / board.width as usize) as i16);
        crate::move_paths::Entry {
            rolls: u8::from(water && run) + u8::from(h.rubble) + crate::bldmove6::rolls(board, c),
            fires: u8::from(h.fire != 0),
            water,
        }
    }).collect();
    crate::move_paths::append_from(board, m, &scratch.occupied_enemy, &scratch.occupied_any, &seeds, &entries, 0, out, None);
}

/// Distance from `e` of each hex a jump can land in with `radius` MP after the entry hex is paid (`u8::MAX`: none),
/// under the ordinary jump rules (Core pp.50-51).
fn jump_reach(board: &Board, e: Coord, radius: u8, mp: u8) -> Vec<u8> {
    let ceiling = i32::from(crate::bldmove6::edge_level(board, e)) + i32::from(mp);
    let mut dist = vec![u8::MAX; board.hexes.len()];
    if i32::from(board.get(e).floor_elevation()) > ceiling {
        return dist;
    }
    dist[board.index(e)] = 0;
    let mut ring = vec![e];
    for r in 1..=radius {
        let mut next = Vec::new();
        for &h in &ring {
            for dir in 0..6 {
                let n = h.neighbor(dir);
                if !board.in_bounds(n) || e.distance(n) != i32::from(r) {
                    continue;
                }
                let i = board.index(n);
                let hex = board.get(n);
                if dist[i] == u8::MAX && !hex.impassable && i32::from(hex.floor_elevation()) <= ceiling {
                    dist[i] = r;
                    next.push(n);
                }
            }
        }
        ring = next;
    }
    dist
}

/// Jumping MP through entry hex `e`: the jets of a unit that comes through water work as they would there (Core pp.50, 224).
fn jump_mp_from(board: &Board, m: &Mech, e: Coord) -> u8 {
    let hex = board.get(e);
    if hex.impassable { 0 } else { crate::movement::launch_mp(m, hex).min(RunPath::MAX_MP) }
}

/// MP, hexes moved and heat of a jump-on that lands `d` hexes from its entry hex, which counts as one more.
#[inline]
fn jump_on_hexes(d: u8) -> u8 {
    d + 1
}

/// Jump-on moves (Core pp.37, 50-51). Per landing hex only distances not beaten on (movement modifier, heat). The
/// entry hex is the first in `edge_hexes` order from which the jump is legal; `origin` relies on this.
fn jump_entries(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>, through: bool) {
    let m = &mechs[idx];
    let mp = m.effective_jump_mp().min(RunPath::MAX_MP);
    if m.is_immobile() || mp == 0 || m.prone || chooses_again(board, m) {
        return;
    }
    prepare_occupancy(board, mechs, idx, scratch);
    let n = board.hexes.len();
    // reach[h]: bit d set when some edge hex reaches h at distance d
    let mut reach = vec![0u32; n];
    for e in edge_hexes(board, m.walk_on - 1).into_iter().filter(|&e| through || !scratch.occupied_any[board.index(e)]) {
        let here = jump_mp_from(board, m, e);
        if here == 0 {
            continue;
        }
        for (h, &d) in jump_reach(board, e, here - 1, here).iter().enumerate() {
            if d != u8::MAX {
                reach[h] |= 1 << d;
            }
        }
    }
    let band = |h: u8| MoveCandidate::tmm_for(MoveMode::Jump, h);
    let heat = |h: u8| crate::build6::movement_heat(m, MoveMode::Jump, h);
    for (h, &bits) in reach.iter().enumerate() {
        if bits == 0 || scratch.occupied_any[h] || board.hexes[h].pit {
            continue;
        }
        let dest = Coord::new((h % board.width as usize) as i16, (h / board.width as usize) as i16);
        let ds: Vec<u8> = (0..mp).filter(|&d| bits >> d & 1 != 0).collect();
        for &d in &ds {
            let k = jump_on_hexes(d);
            let beaten = ds.iter().any(|&d2| {
                let k2 = jump_on_hexes(d2);
                d2 != d && band(k2) >= band(k) && heat(k2) <= heat(k) && (band(k2) > band(k) || heat(k2) < heat(k) || d2 < d)
            });
            if beaten {
                continue;
            }
            for facing in 0..6u8 {
                out.push(MoveCandidate {
                    dest, facing, mode: MoveMode::Jump, hexes_moved: k, mp_spent: k, heat: heat(k), attempt_stand: false,
                    end_prone: false, entered_water: board.get(dest).water > 0, run_path: RunPath::default(), boost: 0, x6: Default::default(),
                });
            }
        }
    }
}

/// Stand the units in `waiting`, one side's that share a zone, in separate hexes along it: where they are until they move.
/// Returns false before moving anyone if the offset leaves no entry hex.
pub fn park(board: &Board, mechs: &mut [Mech], waiting: &[usize], zone: u8) -> bool {
    let hexes = edge_hexes(board, zone);
    if hexes.is_empty() && !waiting.is_empty() {
        return false;
    }
    for (k, &i) in waiting.iter().enumerate() {
        let m = &mut mechs[i];
        m.walk_on = zone + 1;
        m.pos = hexes[(k + 1) * hexes.len() / (waiting.len() + 1)];
        let far = [(m.pos.y, 3), (board.width as i16 - 1 - m.pos.x, 4), (board.height as i16 - 1 - m.pos.y, 0), (m.pos.x, 2)];
        m.facing = far.into_iter().min().unwrap().1;
    }
    true
}

#[test]
fn empty_walk_on_corner() {
    let board = Board::new_flat(5, 5);
    let mut units = [crate::new_design_checks::plain()];
    let before = units;
    assert!(!park(&board, &mut units, &[0], 24)); // northwest, offset 2
    assert_eq!(units, before);
    assert!(park(&board, &mut units, &[0], 14));
}

/// The entry hex and facing of a walk-on move, or None. The path's turns fix the start facing and its steps the start
/// hex.
pub fn origin(board: &Board, m: &Mech, mv: &MoveCandidate) -> Option<(Coord, u8)> {
    origin_beside(board, m, mv, &[])
}

/// `origin` with the units on the board, `others`, whose hexes block an unpatched jump-on. Without them a jump-on may name another hex.
fn origin_beside(board: &Board, m: &Mech, mv: &MoveCandidate, others: &[Mech]) -> Option<(Coord, u8)> {
    if m.walk_on != 0 && mv.mode == MoveMode::Jump && mv.hexes_moved > 0 {
        if let Some((b, there)) = crate::bldmove6::jump_on_view(board, m, mv, others) {
            return origin_beside(&b, m, mv, &there);
        }
        let d = mv.hexes_moved - 1;
        return edge_hexes(board, m.walk_on - 1).into_iter().map(|e| (e, jump_mp_from(board, m, e)))
            .find(|&(e, mp)| e.distance(mv.dest) == i32::from(d) && d < mp && (crate::rows::enabled() || !others.iter().any(|o| o.pos == e && crate::displace::occupies_ground(o))) && jump_reach(board, e, d, mp)[board.index(mv.dest)] == d)
            .map(|(e, _)| (e, mv.facing));
    }
    if m.walk_on == 0 || !matches!(mv.mode, MoveMode::Walk | MoveMode::Run) {
        return None;
    }
    let f = (0..6u8).find(|&f| mv.run_path.end_facing(f) == mv.facing)?;
    edge_hexes(board, m.walk_on - 1).into_iter().find(|&e| {
        if board.get(e).impassable { return false; }
        let mut end = e;
        for (p, ..) in mv.run_path.steps(e, f, false) {
            if !board.in_bounds(p) || board.get(p).impassable {
                return false;
            }
            end = p;
        }
        end == mv.dest
    }).map(|e| (e, f))
}

/// The waiting unit as it stands in the entry hex of `mv`.
#[inline]
pub fn at_origin(board: &Board, m: &Mech, mv: &MoveCandidate) -> Option<(Mech, Coord)> {
    if m.walk_on == 0 { return None; }
    at_origin_beside(board, m, mv, &[])
}

pub fn at_origin_beside(board: &Board, m: &Mech, mv: &MoveCandidate, others: &[Mech]) -> Option<(Mech, Coord)> {
    let (e, f) = origin_beside(board, m, mv, others)?;
    let mut u = *m;
    u.walk_on = 0;
    u.pos = e;
    u.facing = f;
    Some((u, e))
}

/// A booster failed as the unit walked onto the map: it chooses its entry again. Only `BOOSTED_WALK_ON` lets it use one there.
#[inline]
pub(crate) fn chooses_again(board: &Board, m: &Mech) -> bool {
    m.run_only && m.walk_on != 0 && board.switches.on(crate::equipment_switches::BOOSTED_WALK_ON)
}

/// Execute a walk-on move: enter (a run into water and any step into rubble roll there, Core pp.45, 113, 122), then continue as in an open window.
/// A unit with no entry is destroyed (p.37).
pub fn commit(board: &mut Board, mechs: &mut [Mech], idx: usize, mv: MoveCandidate, rng: &mut Rng, paid: &mut u8) {
    if chooses_again(board, &mechs[idx]) {
        mechs[idx].run_only = false; // the new choice is made
    }
    let Some((e, f)) = origin_beside(board, &mechs[idx], &mv, mechs) else {
        let m = &mut mechs[idx];
        m.walk_on = 0;
        m.alive = false;
        *paid = 0;
        return;
    };
    crate::game_rules::count(crate::game_rules::C_WALK_ON);
    if mv.mode == MoveMode::Jump {
        // Core pp.132, 224. The first edge hex is already part of the jump.
        if board.has_bld() && crate::bldcivil6::is_civilian(board.site(e)) {
            let top = i32::from(board.get(e).elevation) + i32::from(board.bld(e).levels);
            let ceiling = i32::from(crate::bldmove6::edge_level(board, e)) + i32::from(jump_mp_from(board, &mechs[idx], e));
            if mv.dest == e || top > ceiling {
                crate::bldmove6::come_down(board, mechs, e, rng);
            }
        }
        // The landing surface is now ground if the first hex just collapsed.
        let mut mv = mv;
        if board.has_bld() && mv.dest == e && board.bld(e).class == 0 {
            mv.x6_mut().stand = crate::bld6::GROUND;
        }
        // a jump-on: its MP and hexes include the entry hex
        let m = &mut mechs[idx];
        m.walk_on = 0;
        m.pos = e;
        m.facing = f;
        crate::combat::apply_move_recorded(board, mechs, idx, mv, rng, paid);
        return;
    }
    let cost = crate::bldmove6::edge_cost(board, &mechs[idx], e, &mv).expect("menu entry hex");
    {
        let m = &mut mechs[idx];
        m.walk_on = 0;
        m.pos = e;
        m.facing = f;
        m.hexes_moved = 1;
        m.move_mode = mv.mode;
        m.movement_heat = mv.heat;
        m.moved_this_turn = true;
    }
    let h = crate::bldmove6::set_down(board, &mut mechs[idx], e, &mv);
    if crate::mines6::enter(board, &mut mechs[idx], e, true, rng) {
        *paid = cost;
        crate::move_window::end_move(board, mechs, idx, NO_DIR, rng);
        return;
    }
    let before = crate::quad6::legs_lost(&mechs[idx]);
    let fell = h.rubble && !crate::industrial::check(board, &mut mechs[idx], e, 0, rng)
        || mv.mode == MoveMode::Run && h.water > 0 && !crate::industrial::water_check(board, &mut mechs[idx], e, rng)
        || crate::combat::walk_on_floods(board, &mut mechs[idx]);
    if fell {
        *paid = cost;
        if !mechs[idx].alive { return; }
        crate::combat::apply_fall(board, &mut mechs[idx], 0, true, rng);
        crate::terrain6::settle(board, mechs, idx, true, rng);
    }
    if !crate::bldmove6::enter_map(board, mechs, idx, e, &mv, cost, fell, rng) {
        *paid = cost;
        let m = &mechs[idx];
        // As in `move_window::apply`: a leg lost on the way ends the move
        if m.alive && crate::quad6::legs_lost(m) == before && !m.is_immobile() && cost < crate::move_window::mode_limit(m) {
            mechs[idx].mwin = Some(MoveWindow { paid: cost, backward: false, entered: NO_DIR });
            crate::move_rules::count(crate::move_rules::C_WINDOW);
        } else {
            crate::move_window::end_move(board, mechs, idx, NO_DIR, rng);
        }
        return;
    }
    mechs[idx].mwin = Some(MoveWindow { paid: 0, backward: false, entered: NO_DIR });
    crate::move_window::set_entering(true);
    crate::move_window::apply(board, mechs, idx, mv, rng, paid);
    crate::move_window::set_entering(false);
}

/// Cover within four hexes of edge `edge`: woods and height count for, water against.
fn edge_cover(board: &Board, edge: u8) -> f32 {
    let (w, h) = (board.width as i16, board.height as i16);
    let n = board.hexes.len().max(1) as f32;
    let mean = board.hexes.iter().map(|x| f32::from(x.floor_elevation())).sum::<f32>() / n;
    let mut sum = 0.0f32;
    let mut cnt = 0.0f32;
    for y in 0..h {
        for x in 0..w {
            let d = match edge % 4 { 0 => y, 1 => w - 1 - x, 2 => h - 1 - y, _ => x };
            if d >= 4 {
                continue;
            }
            let c = board.get(Coord::new(x, y));
            sum += f32::from(c.woods.min(2)) + 0.5 * (f32::from(c.floor_elevation()) - mean).max(0.0)
                - 0.5 * f32::from(u8::from(c.water > 0));
            cnt += 1.0;
        }
    }
    sum / cnt.max(1.0)
}

/// The home edge the loser chooses (Core p.37): the one whose cover beats the opposite edge's by the most, ties to
/// the lower index.
pub fn choose_edge(board: &Board) -> u8 {
    let v = |e: u8| edge_cover(board, e) - edge_cover(board, (e + 2) % 4);
    (0..4u8).fold(0u8, |best, e| if v(e) > v(best) { e } else { best })
}

/// Deploy both sides to walk on: roll, edges, and a separate parking hex for every living unit. Returns (loser,
/// loser's edge).
pub fn deploy(board: &Board, mechs: &mut [Mech], rng: &mut Rng) -> (u8, u8) {
    let loser = loop {
        let (a, b) = (rng.roll_2d6(), rng.roll_2d6());
        if a != b {
            break u8::from(a > b);
        }
    };
    let edge = choose_edge(board);
    for team in 0..2u8 {
        let e = if team == loser { edge } else { (edge + 2) % 4 };
        let hexes = edge_hexes(board, e);
        let units: Vec<usize> = (0..mechs.len()).filter(|&i| mechs[i].alive && mechs[i].team == team).collect();
        for (k, &i) in units.iter().enumerate() {
            let m = &mut mechs[i];
            m.walk_on = e + 1;
            m.pos = hexes[(k + 1) * hexes.len() / (units.len() + 1)];
            m.facing = [3, 4, 0, 2][e as usize];
        }
    }
    (loser, edge)
}

/// The unit waits to walk on.
#[inline]
pub fn waiting(m: &Mech) -> bool {
    m.walk_on != 0
}


#[test]
fn friendly_edge_is_a_paid_step_never_a_stop() {
    let mut board = Board::new_flat(3, 5);
    let mut units = vec![Mech::from_template(0, 0, 1)];
    units[0].walk_on = 1;
    units[0].active_jump_jets = 0;
    units[0].base_jump = 0;
    units[0].pos = Coord::new(1, 0);
    for x in 0..3 {
        let mut resident = Mech::from_template(x + 1, 0, 1);
        resident.pos = Coord::new(i16::from(x), 0);
        units.push(resident);
    }
    let mut moves = Vec::new();
    let mut scratch = MoveScratch::default();
    menu_for(&board, &units, 0, &mut scratch, &mut moves, false);
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].mode, MoveMode::Stationary);
    menu_for(&board, &units, 0, &mut scratch, &mut moves, true);
    assert!(moves.iter().all(|c| c.dest.y > 0));
    let choice = *moves.iter().find(|c| c.mode == MoveMode::Walk && c.mp_spent == 2).unwrap();
    let mut hostile = units.clone();
    for m in &mut hostile[1..] { m.team = 1; }
    menu_for(&board, &hostile, 0, &mut scratch, &mut moves, true);
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].mode, MoveMode::Stationary);
    hostile[0].active_jump_jets = 3;
    hostile[0].base_jump = 3;
    menu_for(&board, &hostile, 0, &mut scratch, &mut moves, true);
    assert!(!moves.is_empty() && moves.iter().all(|c| c.mode == MoveMode::Jump && c.dest.y > 0));
    let residents = units[1..].to_vec();
    let mut paid = 0;
    commit(&mut board, &mut units, 0, choice, &mut Rng::new(1), &mut paid);
    assert_eq!((units[0].pos, paid, units[0].walk_on), (choice.dest, 2, 0));
    assert_eq!(units[1..], residents);
}
