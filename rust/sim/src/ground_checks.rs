// Tests of rubble, sand, swamp, mud, foliage and ultra sublevels (Core pp.46, 50, 53, 79, 113, 114, 122, 124, 127, 231). TREE_CLUB_MTF names the file of a 'Mech with two hands and jump jets.
use super::*;
use crate::combat::apply_move;
use crate::hex::Coord;
use crate::mech::{LOC_LL, LOC_RL};
use crate::movement::{enumerate_moves, step_mp_cost, MoveScratch, RunPath};
use crate::rng::Rng;

const START: Coord = Coord { x: 5, y: 8 };

fn rules() {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    crate::game_rules::set_all_off(false);
    crate::game_rules::set_options(None);
}

fn field() -> (Board, Vec<Mech>) {
    rules();
    let text = std::fs::read_to_string(std::env::var("TREE_CLUB_MTF").expect("TREE_CLUB_MTF")).unwrap();
    let mut ms: Vec<Mech> = (0..2u8).map(|i| crate::mtf::parse_mtf_str(&text, i + 10, i).unwrap()).collect();
    for m in &mut ms {
        m.piloting = 5;
        m.facing = 0;
    }
    ms[0].pos = START;
    ms[1].pos = Coord::new(0, 0);
    (Board::new_flat(12, 12), ms)
}

fn lay(b: &mut Board, c: Coord) {
    let h = b.get_mut(c);
    (h.rubble, h.rough) = (true, true);
}

fn north(n: i16) -> Coord {
    Coord::new(START.x, START.y - n)
}

fn menu(b: &Board, ms: &[Mech]) -> Vec<MoveCandidate> {
    let mut out = vec![];
    enumerate_moves(b, ms, 0, &mut MoveScratch::default(), &mut out);
    out
}

fn pick(b: &Board, ms: &[Mech], ok: impl Fn(&MoveCandidate) -> bool) -> MoveCandidate {
    let all = menu(b, ms);
    *all.iter().filter(|c| !c.end_prone && c.run_path.attack().is_none() && ok(c)).min_by_key(|c| c.mp_spent).expect("no such move")
}

/// Share of falls in 7200 tries, and every hex a fallen unit lay in.
fn falls(b: &mut Board, ms: &[Mech], mv: MoveCandidate) -> (f64, Vec<Coord>) {
    let (mut n, mut at) = (0, vec![]);
    for seed in 0..7200 {
        let mut u = ms.to_vec();
        apply_move(&mut b.clone(), &mut u, 0, mv, &mut Rng::new(seed));
        if u[0].prone {
            n += 1;
            if !at.contains(&u[0].pos) { at.push(u[0].pos); }
        } else {
            assert_eq!((u[0].pos, u[0].facing), (mv.dest, mv.facing));
        }
    }
    (f64::from(n) / 7200.0, at)
}

/// Piloting 5 fails on 2 to 4: 6 of 36.
fn near(share: f64, rolls: i32) {
    let want = 1.0 - (30.0f64 / 36.0).powi(rolls);
    assert!((share - want).abs() < 0.02, "{share} is not {want}");
}

#[test]
fn a_step_costs_one_more_except_along_a_road() {
    let hex = |rubble, road, elevation| Hex { rubble, rough: rubble, road, elevation, ..Default::default() };
    let clear = Hex::default();
    assert_eq!(step_mp_cost(clear, hex(true, false, 0), 2), Some(2));
    assert_eq!(step_mp_cost(clear, hex(true, false, 1), 2), Some(3));
    assert_eq!(step_mp_cost(hex(false, true, 0), hex(true, true, 0), 2), Some(1));
    assert_eq!(step_mp_cost(clear, hex(true, true, 0), 2), Some(2));
    assert_eq!((step_rolls(clear, hex(true, false, 0)), step_rolls(clear, hex(true, true, 0))), (1, 1));
    assert_eq!((step_rolls(hex(false, true, 0), hex(true, true, 0)), step_rolls(hex(true, false, 0), clear)), (0, 0));
    assert_eq!(step_rolls(clear, Hex { water: 1, ..hex(true, false, 0) }), 1);
}

// Core pp.47, 48, 51, 122-124; Core patch 0272: "all modifiers (including Piloting Skill Rolls required) are cumulative", also on
// the bottom of water. The same cases as TerrainUnderWaterTest in Java.
#[test]
fn terrain_under_water_adds_up() {
    let clear = Hex::default();
    let kinds = [
        (Hex::default(), 0), (Hex { mud: true, ..clear }, 0), (Hex { sand: true, ..clear }, 0), (Hex { swamp: true, ..clear }, 1),
        (Hex { rough: true, ..clear }, 1), (Hex { rough: true, rubble: true, ..clear }, 1), (Hex { woods: 1, ..clear }, 1),
        (Hex { woods: 2, ..clear }, 2), (Hex { woods: 1, rough: true, ..clear }, 2),
    ];
    for (h, extra) in kinds {
        for (depth, water) in [(0u8, 1), (1, 3), (2, 5)] {
            assert_eq!(step_mp_cost(clear, Hex { water: depth, ..h }, 2), Some(water + extra), "{h:?} {depth}");
        }
    }
    let wet = |lay: fn(&mut Hex)| {
        let (mut b, ms) = field();
        for n in 1..=2 {
            b.get_mut(north(n)).water = 1;
            lay(b.get_mut(north(n)));
        }
        (b, ms)
    };
    let (rubble, sand, mud): (fn(&mut Hex), fn(&mut Hex), fn(&mut Hex)) =
        (|h| (h.rubble, h.rough) = (true, true), |h| h.sand = true, |h| h.mud = true);
    // (terrain, mode, hexes, facing, rolls)
    for (name, lay, mode, n, facing, rolls) in [
        ("rubble", rubble, MoveMode::Walk, 1, 0, 1), ("sand", sand, MoveMode::Walk, 1, 0, 1), ("mud", mud, MoveMode::Walk, 1, 1, 0),
        ("rubble", rubble, MoveMode::Run, 1, 3, 2), ("mud", mud, MoveMode::Run, 1, 3, 2), ("sand, the second hex level", sand, MoveMode::Run, 2, 1, 3),
        ("rubble", rubble, MoveMode::Jump, 1, 0, 2), ("rubble", rubble, MoveMode::Jump, 1, 2, 2), ("sand", sand, MoveMode::Jump, 1, 0, 1),
    ] {
        let (mut b, ms) = wet(lay);
        let mv = pick(&b, &ms, |c| c.dest == north(n) && c.mode == mode && c.facing == facing && !c.run_path.has_backward());
        let (share, at) = falls(&mut b, &ms, mv);
        if name == "mud" && rolls == 2 {
            // the turn in mud at -1 fails on 2 and 3 only
            assert!((share - (1.0 - 30.0 / 36.0 * 33.0 / 36.0)).abs() < 0.02, "{share}");
        } else {
            near(share, rolls);
        }
        assert!(at.iter().all(|c| (1..=n).any(|k| *c == north(k))), "{name}: a fall on the bottom");
        if mode != MoveMode::Jump {
            assert_eq!(i32::from(crate::move_paths::path_psrs(&b, &ms[0], &mv)), rolls, "{name}: what the planners count");
        }
    }
}

// Core pp.46, 47, 53, 90; Core patch 0014. The bots planned a step of three levels between two road hexes, which the server refuses.
#[test]
fn a_road_makes_a_level_change_cheaper_and_not_higher() {
    let road = |elevation| Hex { road: true, elevation, ..Default::default() };
    for (from, to) in [(0, 1), (1, 0), (0, 2), (2, 0), (0, 3), (3, 0)] {
        let levels = (to - from as i8).unsigned_abs();
        assert_eq!(step_mp_cost(road(from), road(to), 2), (levels <= 2).then_some(levels), "{from} to {to}");
        assert_eq!(step_mp_cost(road(from), road(to), 1), (levels <= 1).then_some(levels), "{from} to {to}, one level at most");
    }
    let (mut b, ms) = field();
    for n in 0..=2 { b.get_mut(north(n)).road = true; }
    b.get_mut(north(1)).elevation = 2;
    assert_eq!(pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Walk && c.facing == 0).mp_spent, 2);
    b.get_mut(north(1)).elevation = 3;
    assert!(menu(&b, &ms).iter().all(|c| c.dest != north(1) || c.mode == MoveMode::Jump), "three levels up");
    b.get_mut(START).elevation = 3;
    b.get_mut(north(1)).elevation = 0;
    assert!(menu(&b, &ms).iter().all(|c| c.dest != north(1) || c.mode == MoveMode::Jump), "three levels down");
}

#[test]
fn walking_running_and_backing_into_rubble_roll_at_plus_zero() {
    let (mut b, mut ms) = field();
    lay(&mut b, north(1));
    let walk = pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Walk && c.facing == 0);
    assert_eq!(walk.mp_spent, 2);
    let (share, at) = falls(&mut b, &ms, walk);
    near(share, 1);
    assert_eq!(at, [north(1)]);
    // a fall halfway leaves the unit there with the MP it has not spent
    let through = pick(&b, &ms, |c| c.dest == north(5) && c.mode == MoveMode::Run && c.facing == 0 && c.hexes_moved == 5 && count(&b, &ms[0], c) == 1);
    let (share, at) = falls(&mut b, &ms, through);
    near(share, 1);
    assert_eq!(at, [north(1)]);
    let fallen = (0..99).find_map(|seed| {
        let mut u = ms.clone();
        apply_move(&mut b, &mut u, 0, through, &mut Rng::new(seed));
        u[0].prone.then_some(u[0])
    }).unwrap();
    assert_eq!((fallen.hexes_moved, fallen.mwin.map(|w| w.paid)), (1, Some(2)));
    ms[0].facing = 3;
    near(falls(&mut b.clone(), &ms, pick(&b, &ms, |c| c.dest == north(1) && c.facing == 3 && c.run_path.has_backward())).0, 1);
    // backward and one level up: a roll for each
    b.get_mut(north(1)).elevation = 1;
    let up = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 3 && c.run_path.has_backward());
    assert_eq!(crate::move_paths::path_psrs(&b, &ms[0], &up), 2);
    near(falls(&mut b, &ms, up).0, 2);
}

#[test]
fn every_rubble_hex_has_its_own_roll() {
    let (mut b, ms) = field();
    for x in 0..12 { for y in 5..8 { lay(&mut b, Coord::new(x, y)); } }
    let mv = pick(&b, &ms, |c| c.dest == north(2) && c.mode == MoveMode::Walk && c.facing == 0);
    assert_eq!((mv.mp_spent, crate::move_paths::path_psrs(&b, &ms[0], &mv)), (4, 2));
    let (share, mut at) = falls(&mut b, &ms, mv);
    near(share, 2);
    at.sort_by_key(|c| c.y);
    assert_eq!(at, [north(2), north(1)]);
}

#[test]
fn a_jump_rolls_where_it_lands_and_not_on_the_way() {
    let (mut b, ms) = field();
    assert!(ms[0].effective_jump_mp() >= 2);
    lay(&mut b, north(2));
    let onto = pick(&b, &ms, |c| c.dest == north(2) && c.mode == MoveMode::Jump && c.facing == 2);
    assert_eq!((onto.mp_spent, crate::move_paths::path_psrs(&b, &ms[0], &onto)), (2, 1));
    let (share, at) = falls(&mut b, &ms, onto);
    near(share, 1);
    assert_eq!(at, [north(2)]);
    let over = pick(&b, &ms, |c| c.dest == north(3) && c.mode == MoveMode::Jump);
    assert_eq!(falls(&mut b, &ms, over).0, 0.0);
    // a jump on the spot does not enter the hex
    lay(&mut b, START);
    let spot = pick(&b, &ms, |c| c.dest == START && c.mode == MoveMode::Jump);
    assert_eq!((count(&mut b, &ms[0], &spot), falls(&mut b, &ms, spot).0), (0, 0.0));
}

#[test]
fn turning_leaving_and_roads_need_no_roll() {
    let (mut b, ms) = field();
    lay(&mut b, START);
    assert_eq!(falls(&mut b.clone(), &ms, pick(&b, &ms, |c| c.dest == START && c.facing == 2)).0, 0.0);
    assert_eq!(falls(&mut b.clone(), &ms, pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Walk)).0, 0.0);
    lay(&mut b, north(1));
    b.get_mut(START).road = true;
    b.get_mut(north(1)).road = true;
    let mv = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == MoveMode::Walk);
    assert_eq!((mv.mp_spent, falls(&mut b, &ms, mv).0), (1, 0.0));
}

#[test]
fn the_menu_keeps_the_way_round() {
    let (mut b, ms) = field();
    lay(&mut b, north(1));
    let ways: Vec<u8> = menu(&b, &ms).iter().filter(|c| c.dest == north(2) && c.facing == 0 && c.mode != MoveMode::Jump && !c.end_prone)
        .map(|c| crate::move_paths::path_psrs(&b, &ms[0], c)).collect();
    assert!(ways.contains(&0) && ways.contains(&1), "{ways:?}");
}

#[test]
fn sight_and_target_numbers_do_not_change() {
    let (mut b, mut ms) = field();
    ms[1].pos = north(5);
    let before = crate::los::compute_los(&b, START, false, north(5), false);
    for n in 0..=5 { lay(&mut b, north(n)); }
    let after = crate::los::compute_los(&b, START, false, north(5), false);
    assert_eq!((before.has_los, before.modifier), (after.has_los, after.modifier));
}

#[test]
fn a_walk_onto_the_map_into_rubble_rolls() {
    let (mut b, mut ms) = field();
    ms[0].walk_on = 3; // south
    for x in 0..12 { lay(&mut b, Coord::new(x, 11)); }
    let mut out = vec![];
    crate::map_entry::menu(&b, &ms, 0, &mut MoveScratch::default(), &mut out);
    let mv = *out.iter().find(|c| c.mode == MoveMode::Walk && c.dest == Coord::new(5, 11) && c.hexes_moved == 1).unwrap();
    assert_eq!((mv.mp_spent, crate::move_paths::path_psrs(&b, &ms[0], &mv)), (2, 1));
    let n = (0..7200).filter(|&seed| {
        let mut u = ms.clone();
        apply_move(&mut b, &mut u, 0, mv, &mut Rng::new(seed));
        u[0].prone
    }).count();
    near(n as f64 / 7200.0, 1);
}

#[test]
fn a_charge_through_rubble_rolls_on_the_way() {
    let (mut b, mut ms) = field();
    lay(&mut b, north(1));
    ms[1].pos = north(3);
    ms[1].moved_this_turn = true;
    let mv = *menu(&b, &ms).iter().find(|c| c.run_path.attack().is_some_and(|a| a.0 == crate::charge_dfa::CHARGE) && count(&b, &ms[0], c) == 1).unwrap();
    let (mut fell, mut charged) = (0, 0);
    for seed in 0..7200 {
        let mut u = ms.clone();
        apply_move(&mut b, &mut u, 0, mv, &mut Rng::new(seed));
        fell += i32::from(u[0].prone);
        charged += i32::from(u[0].charge.is_some());
    }
    assert_eq!(fell + charged, 7200);
    near(f64::from(fell) / 7200.0, 1);
}

#[test]
fn rubble_holds_a_girder() {
    let (mut b, ms) = field();
    use crate::mech::MeleeWeapon as W;
    assert_eq!(crate::equipment_rules::findable_club(&b, &ms[0]), None);
    lay(&mut b, START);
    b.get_mut(START).woods = 1;
    assert_eq!(crate::equipment_rules::findable_club(&b, &ms[0]), Some(W::Club));
}

#[test]
fn sand_rolls_for_a_ground_step_with_a_level_change() {
    let (mut b, mut ms) = field();
    b.get_mut(north(1)).sand = true;
    let step = |b: &Board, ms: &[Mech]| pick(b, ms, |c| c.dest == north(1) && c.facing == ms[0].facing && c.mode == MoveMode::Walk);
    let flat = step(&b, &ms);
    assert_eq!((flat.mp_spent, falls(&mut b, &ms, flat).0), (1, 0.0));
    for level in [1, -2] {
        b.get_mut(north(1)).elevation = level;
        let mv = step(&b, &ms);
        assert_eq!((mv.mp_spent, crate::move_paths::path_psrs(&b, &ms[0], &mv)), (1 + level.unsigned_abs(), 1));
        let (share, at) = falls(&mut b, &ms, mv);
        near(share, 1);
        assert_eq!(at, [north(1)]);
    }
    // a run through it, a jump into it, a step along a road
    b.get_mut(north(1)).elevation = 1;
    let run = pick(&b, &ms, |c| c.dest == north(4) && c.facing == 0 && c.mode == MoveMode::Run && count(&b, &ms[0], c) == 1);
    near(falls(&mut b, &ms, run).0, 1);
    let jump = pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Jump);
    assert_eq!((count(&mut b, &ms[0], &jump), falls(&mut b, &ms, jump).0), (0, 0.0));
    b.get_mut(START).road = true;
    b.get_mut(north(1)).road = true;
    let mv = step(&b, &ms);
    assert_eq!(falls(&mut b, &ms, mv).0, 0.0);
    // backward: the level change has its own roll
    b.get_mut(START).road = false;
    ms[0].facing = 3;
    let back = step(&b, &ms);
    assert_eq!(crate::move_paths::path_psrs(&b, &ms[0], &back), 2);
    near(falls(&mut b, &ms, back).0, 2);
    // rubble and sand in one hex are two rolls (p.47)
    lay(&mut b, north(1));
    assert_eq!(step_rolls(Hex::default(), b.get(north(1))), 2);
}

#[test]
fn a_swamp_costs_one_more_and_does_not_burn() {
    let hex = |woods, water, road| Hex { swamp: true, woods, water, road, ..Default::default() };
    let clear = Hex::default();
    let cost = |to| step_mp_cost(clear, to, 2);
    assert_eq!([cost(hex(0, 0, false)), cost(hex(1, 0, false)), cost(hex(2, 0, false)), cost(hex(0, 1, false)), cost(hex(0, 2, false))],
               [Some(2), Some(3), Some(4), Some(4), Some(6)]);
    assert_eq!(step_mp_cost(Hex { road: true, ..clear }, hex(0, 0, true), 2), Some(1));
    assert!(!crate::fire_smoke::flammable(hex(1, 0, false)));
    let (mut b, ms) = field();
    b.get_mut(north(1)).swamp = true;
    for mode in [MoveMode::Walk, MoveMode::Jump] {
        let mv = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == mode);
        assert_eq!((mv.mp_spent, falls(&mut b, &ms, mv).0), (if mode == MoveMode::Walk { 2 } else { 1 }, 0.0));
    }
}

#[test]
fn a_running_mech_rolls_at_minus_one_for_each_turn_in_mud() {
    let (mut b, mut ms) = field();
    for c in [START, north(2)] { b.get_mut(c).mud = true; }
    // Piloting 5 at -1 fails on 2 and 3: 3 of 36
    let slip = |share: f64, rolls: i32| assert!((share - (1.0 - (33.0f64 / 36.0).powi(rolls))).abs() < 0.015, "{share} for {rolls}");
    let path = |mode, turn: fn(RunPath) -> RunPath, dest, facing, mp| MoveCandidate {
        dest, facing, mode, hexes_moved: 2, mp_spent: mp, heat: 2, attempt_stand: false, end_prone: false, entered_water: false, boost: 0,
        run_path: turn(RunPath::start(false, 0)), x6: Default::default() };
    // two hexes on, then three hexsides in the mud: one roll there
    let end = path(MoveMode::Run, |p| p.forward(0).forward(1).turn(2, 1).turn(3, 1).turn(4, 1), north(2), 3, 5);
    assert_eq!((mud_turns(&b, &ms[0], &end), crate::move_paths::path_psrs(&b, &ms[0], &end)), (1, 1));
    let (share, at) = falls(&mut b, &ms, end);
    slip(share, 1);
    assert_eq!(at, [north(2)]);
    // a turn there and back in the first hex, then one in the mud ahead
    let twice = path(MoveMode::Run, |p| p.turn(0, 1).turn(1, -1).forward(2).forward(3).turn(4, -1), north(2), 5, 5);
    assert_eq!(mud_turns(&b, &ms[0], &twice), 2);
    let (share, mut at) = falls(&mut b, &ms, twice);
    slip(share, 2);
    at.sort_by_key(|c| c.y);
    assert_eq!(at, [north(2), START]);
    let fallen = (0..999).find_map(|seed| {
        let mut u = ms.clone();
        apply_move(&mut b, &mut u, 0, twice, &mut Rng::new(seed));
        (u[0].prone && u[0].pos == START).then_some(u[0])
    }).unwrap();
    assert_eq!((fallen.hexes_moved, fallen.facing, fallen.mwin.map(|w| w.paid)), (0, 0, Some(2)));
    // walking, or straight on
    assert_eq!(falls(&mut b, &ms, MoveCandidate { mode: MoveMode::Walk, ..end }).0, 0.0);
    assert_eq!(mud_turns(&b, &ms[0], &path(MoveMode::Run, |p| p.forward(0).forward(1), north(2), 0, 2)), 0);
    // the facing chosen on standing up is free
    ms[0].prone = true;
    let up = MoveCandidate { attempt_stand: true, run_path: RunPath::start(true, 2).forward(2), dest: START.neighbor(2), facing: 2, hexes_moved: 1, mp_spent: 3, ..end };
    assert_eq!(mud_turns(&b, &ms[0], &up), 0);
}

#[test]
fn the_menu_knows_where_to_turn() {
    let (mut b, ms) = field();
    b.get_mut(north(6)).mud = true; // six hexes on: only a run gets there and turns
    let turned: Vec<u8> = menu(&b, &ms).iter().filter(|c| c.dest == north(6) && c.facing == 1 && c.mode == MoveMode::Run && !c.end_prone)
        .map(|c| crate::move_paths::path_psrs(&b, &ms[0], c)).collect();
    assert_eq!(turned.iter().min(), Some(&1), "a turn on arrival has its roll: {turned:?}");
    // mud on the corner of a bend: the menu keeps a way that turns elsewhere
    let (mut b, ms) = field();
    let corner = north(3);
    b.get_mut(corner).mud = true;
    let end = corner.neighbor(1).neighbor(1);
    let ways: Vec<u8> = menu(&b, &ms).iter().filter(|c| c.dest == end && c.facing == 1 && c.mode == MoveMode::Run && !c.end_prone)
        .map(|c| crate::move_paths::path_psrs(&b, &ms[0], c)).collect();
    assert!(ways.contains(&0), "{ways:?}");
}

#[test]
fn foliage_is_one_level_high() {
    let (mut b, mut ms) = field();
    let target = north(4);
    ms[1].pos = target;
    let plant = |b: &mut Board, c: Coord, low: bool| { let h = b.get_mut(c); (h.woods, h.low) = (1, low); };
    let see = |b: &Board, prone: bool| { let l = crate::los::compute_los(b, START, false, target, prone); (l.has_los, l.modifier) };
    let bare = see(&b, false).1;
    let bare_prone = see(&b, true).1;
    // in the target's hex: +1 for a prone 'Mech, nothing for one that stands
    plant(&mut b, target, true);
    assert_eq!((see(&b, false).1 - bare, see(&b, true).1 - bare_prone), (0, 1));
    // a 'Mech standing in Depth 1 rises one level above the water, as high as the foliage
    b.get_mut(target).water = 1;
    let wet = see(&b, false).1;
    b.get_mut(target).woods = 0;
    assert_eq!(wet - see(&b, false).1, 1);
    // between them it is lower than both; woods are not
    let (mut b, _) = field();
    plant(&mut b, north(2), true);
    assert_eq!(see(&b, false).1, bare);
    plant(&mut b, north(2), false);
    assert_eq!(see(&b, false).1, bare + 1);
    // beside a prone target it stands in the way
    let (mut b, _) = field();
    plant(&mut b, north(3), true);
    assert_eq!((see(&b, false).1 - bare, see(&b, true).1 - bare_prone), (0, 1));
    // +1 MP, burns, no tree club
    assert_eq!(step_mp_cost(Hex::default(), b.get(north(3)), 2), Some(2));
    assert!(crate::fire_smoke::flammable(b.get(north(3))));
    ms[0].pos = north(3);
    assert_eq!(crate::equipment_rules::findable_club(&b, &ms[0]), None);
}

#[test]
fn nobody_enters_an_ultra_sublevel_and_a_push_into_one_destroys() {
    let (mut b, mut ms) = field();
    let pit = north(2);
    (b.get_mut(pit).pit, b.get_mut(pit).elevation) = (true, -2);
    let all = menu(&b, &ms);
    assert!(all.iter().all(|c| c.dest != pit && c.run_path.steps(START, 0, false).all(|(p, ..)| p != pit)));
    assert!(all.iter().any(|c| c.dest == north(3) && c.mode == MoveMode::Jump), "over it");
    // the target stands before the pit; the attacker behind the target
    ms[1].pos = north(1);
    ms[0].pos = START;
    for m in &mut ms { m.moved_this_turn = true; }
    let safe = { let mut flat = b.clone(); (flat.get_mut(pit).pit, flat.get_mut(pit).elevation) = (false, 0); flat };
    assert!(crate::displace::push_value(&b, &ms, 0, 1) > crate::displace::push_value(&safe, &ms, 0, 1) + 50.0);
    assert!(crate::displace::push_off_danger(&b, &ms, 1, &ms[1]) > 0.0);
    assert_eq!(crate::displace::push_off_danger(&safe, &ms, 1, &ms[1]), 0.0);
    let mut u = ms.clone();
    crate::displace::resolve_push(&mut b, &mut u, 0, 1, &mut Rng::new(1));
    assert!(!u[1].alive && u[0].alive && u[0].pos == north(1));
}

fn points(m: &Mech) -> [i32; 2] {
    let of = |l: usize| i32::from(m.armor[l]) + i32::from(m.internal[l]);
    [of(LOC_LL) + of(LOC_RL), (0..m.armor.len()).map(|l| i32::from(m.armor[l])).sum::<i32>() + (0..m.internal.len()).map(|l| i32::from(m.internal[l])).sum::<i32>()]
}

/// Units 0 after `mv` with 600 seeds.
fn after(b: &mut Board, ms: &[Mech], mv: MoveCandidate) -> Vec<Mech> {
    (0..600).map(|seed| {
        let mut u = ms.to_vec();
        apply_move(&mut b.clone(), &mut u, 0, mv, &mut Rng::new(seed));
        u[0]
    }).collect()
}

fn hold(m: &Mech) -> MoveCandidate {
    MoveCandidate { dest: m.pos, facing: m.facing, mode: MoveMode::Stationary, hexes_moved: 0, mp_spent: 0, heat: 0, attempt_stand: false,
        end_prone: m.prone, entered_water: false, boost: 0, run_path: RunPath::default(), x6: Default::default() }
}

#[test]
fn liquid_magma_burns_the_legs_and_holds_who_jumps_in() {
    let (mut b, ms) = field();
    b.get_mut(north(1)).magma = 2;
    let [legs, all] = points(&ms[0]);
    let walk = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == MoveMode::Walk);
    assert_eq!((walk.mp_spent, harm(&b, &ms[0], &walk)), (2, 4));
    assert_eq!(walk.heat, 1 + 10, "it stands in magma in the Heat Phase");
    let walked = after(&mut b, &ms, walk);
    assert!(walked.iter().filter(|m| m.prone).count() < 60 && walked.iter().all(|m| m.prone == m.stuck), "who falls in it is held");
    for m in walked.into_iter().filter(|m| !m.prone) {
        let [l, a] = points(&m);
        assert!((4..=24).contains(&(legs - l)) && all - a == legs - l && !m.stuck, "{l} {a}");
        assert_eq!((m.movement_heat, m.outside_heat), (1, 0));
    }
    // through it and out: 5 heat for the hex left
    let past = pick(&b, &ms, |c| c.dest == north(2) && c.facing == 0 && c.mode == MoveMode::Walk && harm(&b, &ms[0], c) > 0);
    assert!(after(&mut b, &ms, past).iter().all(|m| (m.outside_heat, m.magma_heat) == (0, 5)));
    assert!(menu(&b, &ms).iter().any(|c| c.dest == north(2) && c.facing == 0 && harm(&b, &ms[0], c) == 0), "a way round it");
    // a jump into it
    let jump = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == MoveMode::Jump);
    let landed = after(&mut b, &ms, jump);
    assert!(landed.iter().all(|m| m.stuck && points(m)[0] < legs));
    let mut stuck = ms.clone();
    stuck[0] = landed[0];
    (stuck[0].moved_this_turn, stuck[0].mwin) = (false, None);
    let only = menu(&b, &stuck);
    assert!(only.len() == 1 && only[0].mode == MoveMode::Stationary, "{only:?}");
    // Piloting 5
    let free = (0..7200).filter(|&s| { let mut u = stuck.clone(); u[0].piloting = 5; next_round(&b, &mut u, &mut Rng::new(s)); !u[0].stuck }).count();
    let sound = stuck[0].psr_damage_mod() == 0;
    assert!(!sound || (free as f64 / 7200.0 - 30.0 / 36.0).abs() < 0.02, "{free}");
}

#[test]
fn a_move_that_starts_and_ends_in_magma_burns_twice() {
    let (mut b, mut ms) = field();
    b.get_mut(START).magma = 2;
    let [legs, _] = points(&ms[0]);
    let mean = |ms: &[Mech], mv| after(&mut b.clone(), ms, mv).iter().map(|m| f64::from(legs - points(m)[0])).sum::<f64>() / 600.0;
    let stay = mean(&ms, hold(&ms[0]));
    // 28 points, and a little from falls on a damaged leg
    assert!(stay > 27.0 && stay < 31.0, "{stay}");
    assert_eq!((price(&b, &ms[0], &hold(&ms[0])), harm(&b, &ms[0], &hold(&ms[0]))), (4, 0));
    let out = pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Walk);
    let leave = mean(&ms, out);
    assert!((leave - 14.0).abs() < 1.0, "{leave}");
    // a prone 'Mech burns everywhere
    ms[0].prone = true;
    let one = &after(&mut b, &ms, hold(&ms[0]))[0];
    assert!((0..11).all(|l| one.armor[l] < ms[0].armor[l] || !one.alive), "front and rear");
}

#[test]
fn magma_crust_breaks_on_a_six_or_under_a_jump_on_four() {
    let (mut b, ms) = field();
    b.get_mut(north(1)).magma = 1;
    for (mode, share) in [(MoveMode::Walk, 1.0 / 6.0), (MoveMode::Jump, 0.5)] {
        let mv = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == mode);
        let all = after(&mut b, &ms, mv);
        let broke = all.iter().filter(|m| m.sunk == Some(north(1))).count() as f64 / 600.0;
        assert!((broke - share).abs() < 0.05, "{mode:?} {broke}");
        for m in all {
            assert_eq!(m.sunk.is_some(), points(&m)[0] < points(&ms[0])[0]);
            assert_eq!(m.stuck, m.sunk.is_some() && (mode == MoveMode::Jump || m.prone));
            assert_eq!(magma_heat(&b, &m, north(1)), if m.sunk.is_some() { 10 } else { 5 });
        }
    }
    assert_eq!(pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == MoveMode::Walk).mp_spent, 1);
}

#[test]
fn hazardous_liquid_does_three_points_or_so() {
    let (mut b, mut ms) = field();
    b.get_mut(north(1)).acid = true;
    let walk = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == MoveMode::Walk);
    let [legs, all] = points(&ms[0]);
    let units = after(&mut b, &ms, walk);
    assert!(units.iter().all(|m| all - points(m)[1] <= 12 && !m.stuck && m.outside_heat == 0));
    assert!(units.iter().all(|m| m.prone || legs - points(m)[0] == all - points(m)[1]), "only the legs");
    // deeper, or prone: anywhere
    let mut deep = b.clone();
    deep.get_mut(north(1)).water = 2;
    let mut under = ms.clone();
    under[0].pos = north(1);
    assert!(after(&mut deep, &under, hold(&under[0])).iter().any(|m| legs - points(m)[0] < all - points(m)[1]));
    let mean = units.iter().map(|m| f64::from(all - points(m)[1])).sum::<f64>() / 600.0;
    let hurt = units.iter().filter(|m| points(m)[1] < all).count() as f64 / 600.0;
    assert!((mean - 3.0).abs() < 0.4 && (hurt - 2.0 / 3.0).abs() < 0.06, "{mean} {hurt}");
    ms[0].pos = north(1);
    let stay = after(&mut b, &ms, hold(&ms[0])).iter().map(|m| f64::from(all - points(m)[1])).sum::<f64>() / 600.0;
    assert!((stay - 3.0).abs() < 0.4, "once a turn: {stay}");
}

#[test]
fn a_push_into_magma_burns_and_may_hold() {
    let (mut b, mut ms) = field();
    b.get_mut(north(2)).magma = 2;
    ms[1].pos = north(1);
    let legs = points(&ms[1])[0];
    let mut held = 0;
    for seed in 0..600 {
        let mut u = ms.clone();
        crate::displace::resolve_push(&mut b, &mut u, 0, 1, &mut Rng::new(seed));
        assert!(u[1].pos == north(2) && points(&u[1])[0] < legs);
        held += u32::from(u[1].stuck);
    }
    assert!(held > 30 && held < 300, "{held}");
    let dry = field().0;
    assert!(crate::displace::push_value(&b, &ms, 0, 1) > crate::displace::push_value(&dry, &ms, 0, 1) + 10.0);
}

#[test]
fn low_visibility_is_one_point_until_the_sensors_see() {
    let (b, mut ms) = field();
    ms[1].pos = north(4);
    let shot = |ms: &[Mech]| {
        let los = crate::los::compute_los(&b, START, false, north(4), false);
        (0..ms[0].num_weapons as usize).find_map(|w| crate::combat::weapon_to_hit_precomputed(&b, &ms[0], &ms[1], w, 0, false, los, None, false)).unwrap().0
    };
    let clear = shot(&ms);
    ms[0].obscured = 1;
    assert_eq!(shot(&ms), clear + 1);
    ms[1].obscured = 1;
    assert_eq!(shot(&ms), clear + 1, "the target's sensors do not matter");
    ms[0].obscured = 2;
    assert_eq!(shot(&ms), clear);
    // Piloting 5: 30 of 36; 7 with a sensor hit: 21 of 36; none with two, or shut down
    for (hits, shutdown, share) in [(0, false, 30.0 / 36.0), (1, false, 21.0 / 36.0), (2, false, 0.0), (0, true, 0.0)] {
        let seen = (0..7200).filter(|&s| {
            let mut u = ms.clone();
            (u[0].obscured, u[0].sensor_hits, u[0].shutdown) = (2, hits, shutdown);
            next_round(&b, &mut u, &mut Rng::new(s));
            u[0].obscured == 2
        }).count() as f64 / 7200.0;
        assert!((seen - share).abs() < 0.02, "{hits} {shutdown}: {seen}");
    }
    ms[0].obscured = 0;
    next_round(&b, &mut ms, &mut Rng::new(1));
    assert_eq!(ms[0].obscured, 0, "a clear day stays clear");
}

#[test]
fn a_mech_that_fell_in_magma_needs_three_rolls() {
    let (mut b, mut ms) = field();
    b.get_mut(START).magma = 2;
    crate::combat::apply_fall(&b, &mut ms[0], 0, true, &mut Rng::new(1));
    assert!(ms[0].alive && ms[0].prone && ms[0].stuck && ms[0].held_prone);
    assert_eq!(menu(&b, &ms).len(), 1, "stuck");
    ms[0].stuck = false; // the first roll
    let all = menu(&b, &ms);
    assert!(all.iter().all(|c| c.dest == START && c.hexes_moved == 0) && all.iter().any(|c| c.attempt_stand));
    let up = *all.iter().find(|c| c.attempt_stand && c.mode == MoveMode::Walk).unwrap();
    let mut stood = 0;
    for (seed, m) in after(&mut b, &ms, up).iter().enumerate().filter(|(_, m)| m.alive) {
        // Core p.117: damage before the stand may prevent the attempt altogether.
        let mut at_start = ms[0];
        start(&b, &mut at_start, &mut Rng::new(seed as u64));
        if at_start.is_immobile() {
            assert!(m.is_immobile() && m.prone && m.held_prone && m.movement_heat == 0);
        } else if m.prone {
            assert!(m.stuck && m.held_prone, "a failed stand is another fall");
        } else {
            stood += 1;
            assert!(m.stuck && !m.held_prone && m.pos == START);
        }
    }
    // the burning at the start of the move brings many down again
    assert!(stood > 150, "{stood}");
}

#[test]
fn magma_heat_has_no_cap() {
    let (mut b, mut ms) = field();
    b.get_mut(START).magma = 2;
    (ms[0].outside_heat, ms[0].magma_heat) = (20, 5);
    assert_eq!(crate::fire_smoke::heat_phase_outside(&b, &mut ms[0]), 15 + 5 + 10);
    assert_eq!((ms[0].outside_heat, ms[0].magma_heat), (0, 0));
}

/// Share of doses that take 1 to 12 points from each location (HD CT LT RT LA RA LL RL, rear CT LT RT), to set beside MegaMek's;
/// more than 12 is an ammunition explosion.
#[test]
#[ignore]
fn print_doses() {
    for (kind, prone, depth) in [("magma", false, 0u8), ("magma", true, 0), ("liquid", false, 0), ("liquid", false, 1), ("liquid", false, 2), ("liquid", true, 0)] {
        let (mut b, mut ms) = field();
        let h = b.get_mut(START);
        (h.magma, h.acid, h.water) = (if kind == "magma" { 2 } else { 0 }, kind == "liquid", depth);
        ms[0].prone = prone;
        ms[0].armor = [200; 11];
        let (mut sum, mut none) = ([0.0f64; 11], 0);
        for seed in 0..20000 {
            let mut m = ms[0];
            enter(&b, &mut m, START, 6, true, &mut Rng::new(seed));
            let lost: Vec<f64> = m.armor.iter().map(|&a| f64::from(200 - i32::from(a))).collect();
            none += u32::from(lost.iter().sum::<f64>() == 0.0);
            for (s, l) in sum.iter_mut().zip(lost) { *s += f64::from(u8::from((1.0..=12.0).contains(&l))); }
        }
        println!("DOSE {kind} prone={prone} depth={depth} none={:.3} {}", f64::from(none) / 20000.0, sum.map(|s| format!("{:.4}", s / 20000.0)).join(" "));
    }
}

#[test]
fn a_waiting_unit_counts_the_rolls_of_its_own_way() {
    let (mut b, mut ms) = field();
    ms[0].walk_on = 3; // south; it is parked elsewhere
    ms[0].pos = Coord::new(2, 2);
    for c in [Coord::new(2, 1), Coord::new(2, 0), Coord::new(5, 11), Coord::new(5, 10), Coord::new(7, 9)] { lay(&mut b, c); }
    let mut out = vec![];
    crate::map_entry::menu(&b, &ms, 0, &mut MoveScratch::default(), &mut out);
    let mut seen = [0; 3];
    for mv in out.iter().filter(|c| matches!(c.mode, MoveMode::Walk | MoveMode::Run) && !c.run_path.has_backward()) {
        let n = count(&b, &ms[0], mv);
        assert_eq!(n, crate::move_paths::path_psrs(&b, &ms[0], mv), "{mv:?}");
        seen[usize::from(n.min(2))] += 1;
    }
    assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
    let straight = out.iter().find(|c| c.mode == MoveMode::Walk && c.dest == Coord::new(5, 10) && c.facing == 0 && c.hexes_moved == 2).unwrap();
    assert_eq!(count(&b, &ms[0], straight), 2, "the entry hex and the next");
}

/// MegaMek's numbers for a downpour under a storm.
fn storm() -> crate::mech::Weather {
    crate::mech::Weather { shots: [2, 4, 5, 2], balance: 5, cooling: 0, gravity: 0, ..Default::default() }
}

#[test]
fn weather_changes_every_shot_by_its_kind() {
    use crate::mech::WeaponType::*;
    for (w, kind) in [(MediumLaser, 0), (ClanFlamer, 0), (AC5, 1), (LB10X, 1), (LB10XSlug, 1), (GaussRifle, 1), (MachineGun, 3), (ClanMG, 3), (LRM5, 2), (StreakSRM2, 2), (MRM10, 2),
        (NarcBeacon, 2), (ClanNarcBeacon, 2), (INarcBeacon, 2), (SilverBulletGauss, 3), (FluidGun, 3)] {
        assert_eq!(w.wind_class(), kind, "{w:?}");
    }
    let (b, mut ms) = field();
    ms[1].pos = north(4);
    let shots = |ms: &[Mech]| -> Vec<Option<i32>> {
        let los = crate::los::compute_los(&b, START, false, north(4), false);
        (0..ms[0].num_weapons as usize).map(|w| crate::combat::weapon_to_hit_precomputed(&b, &ms[0], &ms[1], w, 0, false, los, None, false).map(|x| x.0)).collect()
    };
    let clear = shots(&ms);
    ms.iter_mut().for_each(|m| m.weather = storm());
    let windy = shots(&ms);
    assert!(clear.iter().flatten().count() > 2);
    for (w, (c, n)) in clear.iter().zip(&windy).enumerate() {
        let k = ms[0].weapons[w].wtype.wind_class();
        assert_eq!(*n, c.map(|c| c + i32::from(storm().shots[k])).filter(|&n| n <= 12));
    }
}

/// What the weapons of a volley share (`PairFacts`) names no weapon: energy, ballistic and missile weapons each keep their own wind.
#[test]
fn a_volleys_shared_facts_leave_each_weapon_its_wind() {
    use crate::mech::WeaponType::*;
    let (b, mut ms) = field();
    ms[1].pos = north(3);
    ms.iter_mut().for_each(|m| m.weather = storm());
    for (w, kind) in [MediumLaser, AC5, LRM5, MachineGun].into_iter().enumerate() {
        (ms[0].weapons[w].wtype, ms[0].weapons[w].loc, ms[0].weapons[w].rear_mounted) = (kind, LOC_CT as u8, false);
    }
    (ms[0].num_weapons, ms[0].num_ammo, ms[0].gunnery) = (4, 3, 0);
    for (k, w) in [AC5, LRM5, MachineGun].into_iter().enumerate() {
        (ms[0].ammo[k].wtype, ms[0].ammo[k].munition, ms[0].ammo[k].shots, ms[0].ammo[k].destroyed) = (w, Default::default(), 10, false);
        ms[0].ammo[k].loc = LOC_CT as u8;
    }
    let los = crate::los::compute_los(&b, START, false, north(3), false);
    let numbers: Vec<_> = (0..4).map(|w| crate::combat::weapon_to_hit_precomputed(&b, &ms[0], &ms[1], w, 0, false, los, None, false).map(|x| x.0)).collect();
    assert!(numbers.iter().all(|n| n.is_some()), "every weapon can fire: {numbers:?}");
    for first in 0..4 {
        let facts = crate::combat::PairFacts::default();
        for w in (0..4).map(|k| (first + k) % 4) {
            let alone = crate::combat::weapon_to_hit_precomputed(&b, &ms[0], &ms[1], w, 0, false, los, None, false);
            assert_eq!(crate::combat::weapon_to_hit_fit(&b, &ms[0], &ms[1], w, 0, false, los, None, false, &facts), alone, "weapon {w} after {first}");
        }
    }
}

#[test]
fn wind_makes_every_piloting_roll_harder() {
    let (mut b, mut ms) = field();
    ms.iter_mut().for_each(|m| m.weather.balance = 2);
    lay(&mut b, north(1));
    let mv = pick(&b, &ms, |c| c.mode == MoveMode::Walk && c.dest == north(1));
    let (share, _) = falls(&mut b, &ms, mv);
    assert!((share - 15.0 / 36.0).abs() < 0.02, "{share}"); // 7 instead of 5
    let mut calm = ms[0].clone();
    calm.weather = Default::default();
    assert_eq!(ms[0].psr_forecast_mod(), calm.psr_forecast_mod() + 2);
}

#[test]
fn rapids_cost_mp_on_ice_but_not_on_the_bottom_or_on_a_road() {
    if !crate::stability() {
        assert!(std::process::Command::new(std::env::current_exe().unwrap())
            .env("BOT_STABILITY", "1").arg("rapids_cost_mp_on_ice").status().unwrap().success());
        return;
    }
    let from = Hex::default();
    let mut to = Hex { rapids: 1, ice: Some(4), ..from };
    assert_eq!(step_mp_cost(from, to, 2), Some(2));
    to.rapids = 2;
    assert_eq!(step_mp_cost(from, to, 2), Some(3));
    let (_, mut ms) = field();
    ms[0].tonnage = 120;
    ms[0].x6_mut().big_version = 1;
    assert_eq!(crate::movement::plain_step(from, to, 2, &ms[0]), Some(2));
    assert_eq!(step_mp_cost(Hex { road: true, ..from }, Hex { road: true, ..to }, 2), Some(1));
    to.ice = None;
    to.water = 1;
    assert_eq!(step_mp_cost(from, to, 2), Some(3));
}

#[test]
fn rapids_unbalance_except_on_entry() {
    let (mut b, mut ms) = field();
    (b.get_mut(START).water, b.get_mut(START).rapids) = (1, 2);
    assert_eq!(current(b.get(START)), 3);
    let share = |ok: &dyn Fn(&mut Rng) -> bool| (0..7200).filter(|&s| ok(&mut Rng::new(s))).count() as f64 / 7200.0;
    ms[0].piloting = 5;
    assert!((share(&|r| roll_into_water(&b, &ms[0], START, r)) - 30.0 / 36.0).abs() < 0.02);
    assert!((share(&|r| roll_psr_at(&b, &ms[0], START, 0, r)) - 15.0 / 36.0).abs() < 0.02);
}

#[test]
fn snow_and_cold_cool_and_heat_burns() {
    let (mut b, mut ms) = field();
    let heat = |b: &Board, ms: &[Mech], built: u8, stored: i16| {
        let mut u = ms.to_vec();
        (u[0].heat, u[0].movement_heat, u[0].active_heat_sinks, u[0].double_heat_sinks) = (stored, built, 3, false);
        crate::combat::resolve_heat_phase(b, &mut u, &mut Rng::new(1));
        u[0].heat
    };
    assert_eq!(heat(&b, &ms, 4, 8), 9);
    ms[0].weather.cooling = 3;
    assert_eq!((heat(&b, &ms, 4, 8), heat(&b, &ms, 1, 8)), (6, 5), "the cold takes nothing from stored heat");
    assert_eq!(ms[0].base_cooling(), ms[0].sink_cooling() + 3);
    ms[0].weather.cooling = -3;
    assert_eq!(heat(&b, &ms, 4, 8), 12);
    ms[0].weather.cooling = 0;
    b.get_mut(START).snow = true;
    assert_eq!(heat(&b, &ms, 4, 8), 7);
    ms[0].prone = true;
    assert_eq!(heat(&b, &ms, 4, 8), 5);
    ms[0].prone = false;
    ms[0].internal[LOC_LL] = 0;
    assert_eq!(snow_cooling(b.get(START), &ms[0]), 1);
}

#[test]
fn nothing_catches_fire_in_rain_or_snow() {
    let wood = Hex { woods: 1, ..Default::default() };
    assert!(crate::fire_smoke::ignitable(wood));
    assert!(!crate::fire_smoke::ignitable(Hex { rain: true, ..wood }) && !crate::fire_smoke::ignitable(Hex { snow: true, ..wood }));
}

/// Core p.117: a consciousness roll in the Movement Phase comes as soon as it is triggered. One left open stopped the next unit's turn.
#[test]
fn a_fall_from_the_damage_of_a_move_leaves_no_consciousness_roll_open() {
    for (kind, from, jump) in [("magma", false, false), ("magma", true, false), ("magma", false, true), ("liquid", false, false), ("liquid", true, false)] {
        let (mut b, mut ms) = field();
        let h = b.get_mut(if from { START } else { north(1) });
        (h.magma, h.acid) = (if kind == "magma" { 2 } else { 0 }, kind == "liquid");
        ms[0].piloting = 7;
        for leg in [LOC_LL, LOC_RL] { ms[0].armor[leg] = 1; } // critical hits, so rolls
        let mv = pick(&b, &ms, |c| c.dest == north(1) && c.hexes_moved == 1 && (c.mode == MoveMode::Jump) == jump);
        let (mut hurt, mut out) = (0, 0);
        for seed in 0..4000 {
            let mut u = ms.clone();
            apply_move(&mut b, &mut u, 0, mv, &mut Rng::new(seed));
            hurt += u32::from(u[0].alive && u[0].prone && u[0].pilot_hits > 0);
            out += u32::from(u[0].alive && u[0].pilot_unconscious);
            assert!(!u[0].alive || !u[0].pending_con_roll, "{kind} from {from} jump {jump} seed {seed}");
        }
        assert!(hurt > 0 && out > 0, "{kind} from {from} jump {jump}: {hurt} hurt, {out} unconscious");
    }
}

// Core p.117: in the Movement Phase a Consciousness Roll is made as soon as it is due. A fall from the damage of magma or hazardous
// liquid left it open, and the next decision of the round was refused ("pending consciousness").
#[test]
fn a_fall_from_the_damage_of_magma_rolls_for_consciousness_at_once() {
    let (mut b, ms) = field();
    b.get_mut(START).magma = 2;
    b.get_mut(north(1)).magma = 2;
    let through = pick(&b, &ms, |c| c.dest == north(2) && c.facing == 0 && c.mode == MoveMode::Walk && harm(&b, &ms[0], c) > 0);
    for mv in [hold(&ms[0]), through] {
        let (mut hurt, mut out) = (0, 0);
        for seed in 0..7200 {
            let mut u = ms.to_vec();
            apply_move(&mut b, &mut u, 0, mv, &mut Rng::new(seed));
            assert!(!u[0].pending_con_roll && !u[0].crew2.pending_con, "seed {seed}: a roll is left open");
            assert!(crate::phase_history::movement_view(&u).is_ok(), "seed {seed}: the next unit cannot move");
            hurt += u32::from(u[0].alive && u[0].prone && u[0].pilot_hits > 0);
            out += u32::from(u[0].alive && u[0].pilot_unconscious);
        }
        assert!(hurt > 50 && out > 0, "the case was not met: {hurt} hurt, {out} out");
    }
}

/// Core pp.117, 204: the critical hits of a failed booster come at the end of the move, still in the Movement Phase. In a fall from
/// them every hit on the MechWarrior is rolled for as soon as it is dealt; the one roll for all hits of a phase is for the combat phases.
#[test]
fn a_fall_after_a_failed_booster_rolls_for_each_hit_at_once() {
    let (b, ms) = field();
    let mut before = ms[0];
    before.piloting = 7;
    let mut hit = before;
    hit.internal[LOC_LL] = 0; // the leg is gone: a fall without a roll
    let state = |m: &Mech, r: &Rng| (m.alive, m.pilot_hits, m.pilot_unconscious, m.pending_con_roll, m.armor, m.internal, r.clone().next_u64());
    let (mut twice, mut unlike) = (0, 0);
    for seed in 0..7200 {
        let (mut m, mut r) = (hit, Rng::new(seed));
        crate::combat::checks_after_hits(&b, &mut m, &before, &mut r);
        let (mut fall, mut rf) = (hit, Rng::new(seed));
        crate::combat::apply_fall(&b, &mut fall, 0, true, &mut rf);
        assert_eq!(state(&m, &r), state(&fall, &rf), "seed {seed}: not a fall of the Movement Phase");
        let (mut one, mut ro) = (hit, Rng::new(seed));
        crate::combat::apply_fall(&b, &mut one, 0, false, &mut ro);
        crate::combat::resolve_deferred_consciousness(&mut one, &mut ro);
        twice += u32::from(m.alive && m.pilot_hits == 2);
        unlike += u32::from(state(&m, &r) != state(&one, &ro));
        // The whole of a failed MASC: no roll is left open for the next unit.
        let (mut m, mut r) = (before, Rng::new(seed));
        m.boosters[0].owed = true;
        crate::boosters::settle(&b, &mut m, &mut r);
        assert!(!m.alive || !m.pending_con_roll && !m.crew2.pending_con, "seed {seed}: a roll is left open");
    }
    assert!(twice > 50 && unlike > 50, "the case was not met: {twice} hit twice, {unlike} unlike one roll at the end");
}

// Core p.121, Gravity.
#[test]
fn every_jump_in_strange_gravity_needs_a_roll_at_one_easier() {
    let (mut b, mut ms) = field();
    let mv = pick(&b, &ms, |c| c.mode == MoveMode::Jump && c.dest == north(2));
    assert_eq!((falls(&mut b, &ms, mv).0, count(&b, &ms[0], &mv)), (0.0, 0));
    for tenths in [-3, 4] {
        ms.iter_mut().for_each(|m| m.weather.gravity = tenths);
        assert!((falls(&mut b, &ms, mv).0 - 3.0 / 36.0).abs() < 0.01); // 4 instead of 5
        assert_eq!(count(&b, &ms[0], &mv), 1);
        let walk = pick(&b, &ms, |c| c.mode == MoveMode::Walk && c.dest == north(2));
        assert_eq!((falls(&mut b, &ms, walk).0, count(&b, &ms[0], &walk)), (0.0, 0));
    }
    let far = |ms: &[Mech]| menu(&b, ms).len();
    let strange = far(&ms);
    ms.iter_mut().for_each(|m| m.weather.gravity = 0);
    assert_eq!(strange, far(&ms), "gravity changes no MP");
}

#[test]
fn a_fall_does_its_damage_times_gravity_rounded_up() {
    let (mut b, mut ms) = field();
    ms[0].tonnage = 60;
    let loss = |b: &Board, m: &Mech, levels: u8| {
        let mut u = *m;
        crate::combat::apply_fall(b, &mut u, levels, true, &mut Rng::new(3));
        m.total_armor() as i32 - u.total_armor() as i32
    };
    for (tenths, here, two_down) in [(0, 6, 18), (3, 8, 24), (-8, 2, 4), (10, 12, 36), (-9, 1, 2)] {
        ms[0].weather.gravity = tenths;
        assert_eq!((loss(&b, &ms[0], 0), loss(&b, &ms[0], 2)), (here, two_down), "{tenths}");
        assert_eq!(i32::from(ms[0].fall_damage()), here);
    }
    b.get_mut(START).water = 1;
    ms[0].weather.gravity = 5;
    assert_eq!(loss(&b, &ms[0], 0), 5); // 6, half of it in water, 4.5
}

// Core p.47: "Multiple terrain types can occur in the same hex [...] all modifiers (including Piloting Skill Rolls required) are
// cumulative." Every pair costs what its two terrains cost, dry and under water, on the level and up a level.
#[test]
fn two_terrains_in_one_hex_add_up() {
    let clear = Hex::default();
    let stone = |rough: bool, rubble: bool| Hex { rough: rough || rubble, rubble, rough_too: rough && rubble, ..clear };
    // (terrain, MP, rolls on the level, rolls with a level change)
    let kinds = [
        (stone(true, false), 1, 0, 0), (stone(false, true), 1, 1, 1), (Hex { woods: 1, ..clear }, 1, 0, 0), (Hex { woods: 2, ..clear }, 2, 0, 0),
        (Hex { swamp: true, ..clear }, 1, 0, 0), (Hex { magma: 2, ..clear }, 1, 0, 0), (Hex { sand: true, ..clear }, 0, 0, 1),
        (Hex { mud: true, ..clear }, 0, 0, 0), (Hex { snow: true, ..clear }, 0, 0, 0),
    ];
    let join = |a: Hex, b: Hex| Hex {
        woods: a.woods.max(b.woods), swamp: a.swamp || b.swamp, magma: a.magma.max(b.magma), sand: a.sand || b.sand,
        mud: a.mud || b.mud, snow: a.snow || b.snow, ..stone(a.rough && !a.rubble || b.rough && !b.rubble, a.rubble || b.rubble)
    };
    for (i, &(a, mp_a, flat_a, up_a)) in kinds.iter().enumerate() {
        for &(b, mp_b, flat_b, up_b) in &kinds[i + 1..] {
            if a.woods > 0 && b.woods > 0 { continue; } // light and heavy woods are one terrain
            for (water, climb) in [(0u8, 0i8), (0, 1), (1, 1), (2, 2)] {
                let to = Hex { water, elevation: if water > 0 { 0 } else { climb }, ..join(a, b) };
                let step = i32::from(climb) + 1 + i32::from(water);
                assert_eq!(step_mp_cost(clear, to, 2).map(i32::from), Some(step + mp_a + mp_b), "{to:?}");
                assert_eq!(step_rolls(clear, to), if climb == 0 { flat_a + flat_b } else { up_a + up_b }, "{to:?}");
            }
        }
    }
    // As a board file writes it, in either order; along a road the rubble alone is free, as before.
    for text in ["rough:1;rubble:1", "rubble:1;rough:1"] {
        let b = Board::from_megamek_board_str(&format!("size 1 1\nhex 0101 0 \"{text}\" \"\"\nend")).unwrap();
        let h = b.get(Coord::new(0, 0));
        assert_eq!(h, stone(true, true), "{text}");
        let road = Hex { road: true, ..clear };
        assert_eq!((step_mp_cost(clear, h, 2), step_mp_cost(road, Hex { road: true, ..h }, 2)), (Some(3), Some(2)));
    }
    // The menu charges it: two such hexes to the north are 6 MP.
    let (mut b, ms) = field();
    for n in 1..=2 {
        *b.get_mut(north(n)) = stone(true, true);
        for side in [-1, 1] { b.get_mut(Coord::new(START.x + side, START.y - n + 1)).pit = true; b.get_mut(Coord::new(START.x + side, START.y - n)).pit = true; }
    }
    assert_eq!(pick(&b, &ms, |c| c.dest == north(2) && c.mode != MoveMode::Jump && c.facing == 0).mp_spent, 6);
}

// Core pp.51, 127: "Submerging one or more locations without armor will automatically breach those locations", in the hex where a unit
// walks on too. A breached leg is a destroyed one: the 'Mech falls there and its move is over.
#[test]
fn a_bare_leg_floods_in_the_entry_hex() {
    let (mut b, mut ms) = field();
    ms[0].walk_on = 3; // south
    ms[0].armor[LOC_LL] = 0;
    for x in 0..12 { b.get_mut(Coord::new(x, 11)).water = 1; }
    for (mode, dry) in [(MoveMode::Walk, false), (MoveMode::Walk, true), (MoveMode::Run, false)] {
        let mut b = b.clone();
        if dry { for x in 0..12 { b.get_mut(Coord::new(x, 11)).water = 0; } }
        let all = menu(&b, &ms);
        let mv = *all.iter().filter(|c| c.mode == mode && c.hexes_moved >= 2).min_by_key(|c| c.mp_spent).unwrap();
        assert_eq!(crate::move_paths::path_psrs(&b, &ms[0], &mv) >= crate::move_paths::CERTAIN_FALL, !dry);
        for seed in 0..200 {
            let mut u = ms.clone();
            apply_move(&mut b, &mut u, 0, mv, &mut Rng::new(seed));
            if dry {
                assert!(!u[0].leg_flooded(LOC_LL) && !u[0].prone && u[0].pos == mv.dest);
            } else {
                assert!(!u[0].alive || u[0].leg_flooded(LOC_LL) && u[0].prone && u[0].pos.y == 11 && !u[0].mid_move(),
                    "{mode:?} {seed} {} {} {} {:?}", u[0].leg_flooded(LOC_LL), u[0].prone, u[0].mid_move(), u[0].internal);
            }
        }
    }
}

// Core pp.110, 111: "20+ damage in one phase" is one roll at +1, in the Movement Phase too, and falls are no exception. It is made when
// the phase ends, as in MegaMek, by a 'Mech that stands.
#[test]
fn twenty_points_in_the_movement_phase_need_a_roll_at_its_end() {
    let (b, mut ms) = field();
    ms[1].moved_this_turn = true;
    let stay = *menu(&b, &ms).iter().find(|c| c.mode == MoveMode::Stationary && !c.end_prone).unwrap();
    let share_of = |k: usize, change: fn(&mut Vec<Mech>)| {
        let mut n = 0;
        for seed in 0..7200 {
            let mut u = ms.clone();
            change(&mut u);
            let lay = u[k].prone;
            apply_move(&mut b.clone(), &mut u, 0, stay, &mut Rng::new(seed));
            n += i32::from(u[k].prone && !lay);
        }
        f64::from(n) / 7200.0
    };
    let share = |change| share_of(0, change);
    // Piloting 5 and +1: 2 to 5 fail, 10 of 36, once
    assert!((share(|u| u[0].damage_taken_this_phase = 20) - 10.0 / 36.0).abs() < 0.02);
    assert!((share(|u| u[0].damage_taken_this_phase = 45) - 10.0 / 36.0).abs() < 0.02);
    assert_eq!(share(|u| u[0].damage_taken_this_phase = 19), 0.0);
    assert_eq!(share(|u| (u[0].damage_taken_this_phase, u[1].moved_this_turn) = (20, false)), 0.0, "another unit is still to move");
    // The last move settles it for a unit that moved before.
    assert!((share_of(1, |u| u[1].damage_taken_this_phase = 20) - 10.0 / 36.0).abs() < 0.02);
    // Two falls of a 100-ton 'Mech on level ground make 20 points.
    let mut heavy = ms[0];
    (heavy.tonnage, heavy.armor) = (100, [60; 11]);
    for _ in 0..2 { crate::combat::apply_fall(&b, &mut heavy, 0, true, &mut Rng::new(4)); }
    assert_eq!((heavy.damage_taken_this_phase, heavy.prone), (20, true));
}

#[test]
fn phase_damage_expires_before_movement() {
    let (_, mut ms) = field();
    ms[0].damage_taken_this_phase = 20; // Already checked in the Heat Phase.
    crate::combat::begin_round(&mut ms);
    assert_eq!(ms[0].damage_taken_this_phase, 0);
}

#[test]
fn unconscious_at_start_of_walk() {
    let (mut b, mut ms) = field();
    let h = b.get_mut(START);
    h.water = 2;
    h.acid = true;
    ms[0].pilot_hits = 4;
    let mv = pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Walk && c.facing == 0);
    for seed in 0..4000 {
        let mut test = ms[0];
        start(&b, &mut test, &mut Rng::new(seed));
        if !test.alive || !test.pilot_unconscious { continue; }
        let mut paid = 99;
        crate::combat::apply_move_segment(&mut b.clone(), &mut ms, 0, mv, &mut Rng::new(seed), &mut paid);
        assert_eq!((ms[0].pos, ms[0].hexes_moved, paid), (START, 0, 0));
        return;
    }
    panic!("no knockout");
}

#[test]
fn dfa_over_an_occupied_hex() {
    let (b, mut ms) = field();
    ms[1].pos = north(2);
    ms[1].moved_this_turn = true;
    let mut friend = ms[0];
    friend.id = 12;
    friend.pos = north(1);
    ms.push(friend);
    let mv = menu(&b, &ms).into_iter().find(|c| c.run_path.attack() == Some((crate::charge_dfa::DFA, 1))).unwrap();
    apply_move(&mut b.clone(), &mut ms, 0, mv, &mut Rng::new(12));
    assert!(crate::charge_dfa::airborne(&ms[0]));
    assert_eq!(crate::move_window::stacked_with(&b, &ms, 2), None);
    ms[2].pos = START;
    let mut moves = vec![];
    enumerate_moves(&b, &ms, 2, &mut MoveScratch::default(), &mut moves);
    assert!(moves.iter().any(|c| c.dest == north(1) && c.mode == MoveMode::Walk));
}

#[test]
fn long_sight_lines_include_the_last_hill() {
    for y in [66, 130] {
        let mut b = Board::new_flat(16, y + 2);
        let (a, t) = (Coord::new(2, 0), Coord::new(2, y));
        b.get_mut(Coord::new(2, y - 1)).elevation = 2;
        for (from, to) in [(a, t), (t, a)] {
            assert!(!crate::los::compute_los(&b, from, false, to, false).has_los);
        }
    }
}

#[test]
fn unconscious_on_the_first_step_of_a_walk() {
    let (mut b, mut ms) = field();
    let h = b.get_mut(north(1));
    (h.acid, h.water, h.elevation) = (true, 2, 2);
    ms[0].pilot_hits = 4;
    let mv = pick(&b, &ms, |c| c.dest == north(2) && c.mode == MoveMode::Walk && c.hexes_moved == 2);
    for seed in 0..4000 {
        let mut units = ms.clone();
        let mut paid = 0;
        crate::combat::apply_move_recorded(&mut b.clone(), &mut units, 0, mv, &mut Rng::new(seed), &mut paid);
        let m = &units[0];
        if m.alive && !m.prone && m.pilot_unconscious {
            assert_eq!((m.pos, m.hexes_moved, paid), (north(1), 1, 3));
            return;
        }
    }
    panic!("no knockout");
}

#[test]
fn impassable_blocks_steps_jumps_and_displacement() {
    use crate::displace::{displace, Displaced};
    let (mut b, mut ms) = field();
    let wall = north(1);
    assert!(Board::from_megamek_board_str("size 1 1\nhex 0101 0 \"impassable:1\" \"\"\nend\n").unwrap().hexes[0].impassable);
    let jumps = |b: &Board| menu(b, &ms).iter().any(|m| m.mode == MoveMode::Jump && m.dest == north(2));
    assert!(jumps(&b));
    b.get_mut(wall).impassable = true;
    assert!(!jumps(&b), "the unique direct jump path enters the hex");
    assert!(menu(&b, &ms).iter().all(|m| m.dest != wall));
    assert_eq!(crate::map_entry::entry_cost(&b, &ms[0], wall), None);
    assert!(!crate::combat::mm_valid_displacement(&b, &ms, 0, START, 0, 0));

    let mut rng = Rng::new(1);
    assert_eq!(displace(&mut b, &mut ms, 0, 0, None, false, true, &mut rng), Displaced::Prohibited);
    assert!(ms[0].alive && ms[0].pos == START);
    ms[1].pos = START.neighbor(3);
    crate::charge::displace(&mut b, &mut ms, 1, 0);
    assert_eq!((ms[0].pos, ms[1].pos), (START, START.neighbor(3)));
    crate::displace::resolve_push(&mut b, &mut ms, 1, 0, &mut rng);
    assert_eq!((ms[0].pos, ms[1].pos), (START, START.neighbor(3)));
    assert_eq!(displace(&mut b, &mut ms, 0, 0, None, true, true, &mut rng), Displaced::Destroyed);
    assert_eq!(ms[0].pos, START);
}
