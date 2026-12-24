// Tests of rubble, sand, swamp, mud, foliage and ultra sublevels (Core pp.46, 50, 53, 79, 113, 114, 122, 124, 127, 231). TREE_CLUB_MTF names the file of a 'Mech with two hands and jump jets.
use super::*;
use crate::combat::apply_move;
use crate::hex::Coord;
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
fn falls(b: &Board, ms: &[Mech], mv: MoveCandidate) -> (f64, Vec<Coord>) {
    let (mut n, mut at) = (0, vec![]);
    for seed in 0..7200 {
        let mut u = ms.to_vec();
        apply_move(b, &mut u, 0, mv, &mut Rng::new(seed));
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
    assert_eq!(step_rolls(clear, Hex { water: 1, ..hex(true, false, 0) }), 0);
}

#[test]
fn walking_running_and_backing_into_rubble_roll_at_plus_zero() {
    let (mut b, mut ms) = field();
    lay(&mut b, north(1));
    let walk = pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Walk && c.facing == 0);
    assert_eq!(walk.mp_spent, 2);
    let (share, at) = falls(&b, &ms, walk);
    near(share, 1);
    assert_eq!(at, [north(1)]);
    // a fall halfway leaves the unit there with the MP it has not spent
    let through = pick(&b, &ms, |c| c.dest == north(5) && c.mode == MoveMode::Run && c.facing == 0 && c.hexes_moved == 5 && count(&b, &ms[0], c) == 1);
    let (share, at) = falls(&b, &ms, through);
    near(share, 1);
    assert_eq!(at, [north(1)]);
    let fallen = (0..99).find_map(|seed| {
        let mut u = ms.clone();
        apply_move(&b, &mut u, 0, through, &mut Rng::new(seed));
        u[0].prone.then_some(u[0])
    }).unwrap();
    assert_eq!((fallen.hexes_moved, fallen.mwin.map(|w| w.paid)), (1, Some(2)));
    ms[0].facing = 3;
    near(falls(&b, &ms, pick(&b, &ms, |c| c.dest == north(1) && c.facing == 3 && c.run_path.has_backward())).0, 1);
    // backward and one level up: a roll for each
    b.get_mut(north(1)).elevation = 1;
    let up = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 3 && c.run_path.has_backward());
    assert_eq!(crate::move_paths::path_psrs(&b, &ms[0], &up), 2);
    near(falls(&b, &ms, up).0, 2);
}

#[test]
fn every_rubble_hex_has_its_own_roll() {
    let (mut b, ms) = field();
    for x in 0..12 { for y in 5..8 { lay(&mut b, Coord::new(x, y)); } }
    let mv = pick(&b, &ms, |c| c.dest == north(2) && c.mode == MoveMode::Walk && c.facing == 0);
    assert_eq!((mv.mp_spent, crate::move_paths::path_psrs(&b, &ms[0], &mv)), (4, 2));
    let (share, mut at) = falls(&b, &ms, mv);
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
    let (share, at) = falls(&b, &ms, onto);
    near(share, 1);
    assert_eq!(at, [north(2)]);
    let over = pick(&b, &ms, |c| c.dest == north(3) && c.mode == MoveMode::Jump);
    assert_eq!(falls(&b, &ms, over).0, 0.0);
    // a jump on the spot does not enter the hex
    lay(&mut b, START);
    let spot = pick(&b, &ms, |c| c.dest == START && c.mode == MoveMode::Jump);
    assert_eq!((count(&b, &ms[0], &spot), falls(&b, &ms, spot).0), (0, 0.0));
}

#[test]
fn turning_leaving_and_roads_need_no_roll() {
    let (mut b, ms) = field();
    lay(&mut b, START);
    assert_eq!(falls(&b, &ms, pick(&b, &ms, |c| c.dest == START && c.facing == 2)).0, 0.0);
    assert_eq!(falls(&b, &ms, pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Walk)).0, 0.0);
    lay(&mut b, north(1));
    b.get_mut(START).road = true;
    b.get_mut(north(1)).road = true;
    let mv = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == MoveMode::Walk);
    assert_eq!((mv.mp_spent, falls(&b, &ms, mv).0), (1, 0.0));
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
        apply_move(&b, &mut u, 0, mv, &mut Rng::new(seed));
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
        apply_move(&b, &mut u, 0, mv, &mut Rng::new(seed));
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
    assert_eq!((flat.mp_spent, falls(&b, &ms, flat).0), (1, 0.0));
    for level in [1, -2] {
        b.get_mut(north(1)).elevation = level;
        let mv = step(&b, &ms);
        assert_eq!((mv.mp_spent, crate::move_paths::path_psrs(&b, &ms[0], &mv)), (1 + level.unsigned_abs(), 1));
        let (share, at) = falls(&b, &ms, mv);
        near(share, 1);
        assert_eq!(at, [north(1)]);
    }
    // a run through it, a jump into it, a step along a road
    b.get_mut(north(1)).elevation = 1;
    let run = pick(&b, &ms, |c| c.dest == north(4) && c.facing == 0 && c.mode == MoveMode::Run && count(&b, &ms[0], c) == 1);
    near(falls(&b, &ms, run).0, 1);
    let jump = pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Jump);
    assert_eq!((count(&b, &ms[0], &jump), falls(&b, &ms, jump).0), (0, 0.0));
    b.get_mut(START).road = true;
    b.get_mut(north(1)).road = true;
    let mv = step(&b, &ms);
    assert_eq!(falls(&b, &ms, mv).0, 0.0);
    // backward: the level change has its own roll
    b.get_mut(START).road = false;
    ms[0].facing = 3;
    let back = step(&b, &ms);
    assert_eq!(crate::move_paths::path_psrs(&b, &ms[0], &back), 2);
    near(falls(&b, &ms, back).0, 2);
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
        assert_eq!((mv.mp_spent, falls(&b, &ms, mv).0), (if mode == MoveMode::Walk { 2 } else { 1 }, 0.0));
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
        run_path: turn(RunPath::start(false, 0)) };
    // two hexes on, then three hexsides in the mud: one roll there
    let end = path(MoveMode::Run, |p| p.forward(0).forward(1).turn(2, 1).turn(3, 1).turn(4, 1), north(2), 3, 5);
    assert_eq!((mud_turns(&b, &ms[0], &end), crate::move_paths::path_psrs(&b, &ms[0], &end)), (1, 1));
    let (share, at) = falls(&b, &ms, end);
    slip(share, 1);
    assert_eq!(at, [north(2)]);
    // a turn there and back in the first hex, then one in the mud ahead
    let twice = path(MoveMode::Run, |p| p.turn(0, 1).turn(1, -1).forward(2).forward(3).turn(4, -1), north(2), 5, 5);
    assert_eq!(mud_turns(&b, &ms[0], &twice), 2);
    let (share, mut at) = falls(&b, &ms, twice);
    slip(share, 2);
    at.sort_by_key(|c| c.y);
    assert_eq!(at, [north(2), START]);
    let fallen = (0..999).find_map(|seed| {
        let mut u = ms.clone();
        apply_move(&b, &mut u, 0, twice, &mut Rng::new(seed));
        (u[0].prone && u[0].pos == START).then_some(u[0])
    }).unwrap();
    assert_eq!((fallen.hexes_moved, fallen.facing, fallen.mwin.map(|w| w.paid)), (0, 0, Some(2)));
    // walking, or straight on
    assert_eq!(falls(&b, &ms, MoveCandidate { mode: MoveMode::Walk, ..end }).0, 0.0);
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
    crate::displace::resolve_push(&b, &mut u, 0, 1, &mut Rng::new(1));
    assert!(!u[1].alive && u[0].alive && u[0].pos == north(1));
}

fn points(m: &Mech) -> [i32; 2] {
    let of = |l: usize| i32::from(m.armor[l]) + i32::from(m.internal[l]);
    [of(LOC_LL) + of(LOC_RL), (0..m.armor.len()).map(|l| i32::from(m.armor[l])).sum::<i32>() + (0..m.internal.len()).map(|l| i32::from(m.internal[l])).sum::<i32>()]
}

/// Units 0 after `mv` with 600 seeds.
fn after(b: &Board, ms: &[Mech], mv: MoveCandidate) -> Vec<Mech> {
    (0..600).map(|seed| {
        let mut u = ms.to_vec();
        apply_move(b, &mut u, 0, mv, &mut Rng::new(seed));
        u[0]
    }).collect()
}

fn hold(m: &Mech) -> MoveCandidate {
    MoveCandidate { dest: m.pos, facing: m.facing, mode: MoveMode::Stationary, hexes_moved: 0, mp_spent: 0, heat: 0, attempt_stand: false,
        end_prone: m.prone, entered_water: false, boost: 0, run_path: RunPath::default() }
}

#[test]
fn liquid_magma_burns_the_legs_and_holds_who_jumps_in() {
    let (mut b, ms) = field();
    b.get_mut(north(1)).magma = 2;
    let [legs, all] = points(&ms[0]);
    let walk = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == MoveMode::Walk);
    assert_eq!((walk.mp_spent, harm(&b, &ms[0], &walk)), (2, 4));
    assert_eq!(walk.heat, 1 + 10, "it stands in magma in the Heat Phase");
    let walked = after(&b, &ms, walk);
    assert!(walked.iter().filter(|m| m.prone).count() < 60 && walked.iter().all(|m| m.prone == m.stuck), "who falls in it is held");
    for m in walked.into_iter().filter(|m| !m.prone) {
        let [l, a] = points(&m);
        assert!((4..=24).contains(&(legs - l)) && all - a == legs - l && !m.stuck, "{l} {a}");
        assert_eq!((m.movement_heat, m.outside_heat), (1, 0));
    }
    // through it and out: 5 heat for the hex left
    let past = pick(&b, &ms, |c| c.dest == north(2) && c.facing == 0 && c.mode == MoveMode::Walk && harm(&b, &ms[0], c) > 0);
    assert!(after(&b, &ms, past).iter().all(|m| (m.outside_heat, m.magma_heat) == (0, 5)));
    assert!(menu(&b, &ms).iter().any(|c| c.dest == north(2) && c.facing == 0 && harm(&b, &ms[0], c) == 0), "a way round it");
    // a jump into it
    let jump = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == MoveMode::Jump);
    let landed = after(&b, &ms, jump);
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
    let mean = |ms: &[Mech], mv| after(&b, ms, mv).iter().map(|m| f64::from(legs - points(m)[0])).sum::<f64>() / 600.0;
    let stay = mean(&ms, hold(&ms[0]));
    // 28 points, and a little from falls on a damaged leg
    assert!(stay > 27.0 && stay < 31.0, "{stay}");
    assert_eq!((price(&b, &ms[0], &hold(&ms[0])), harm(&b, &ms[0], &hold(&ms[0]))), (4, 0));
    let out = pick(&b, &ms, |c| c.dest == north(1) && c.mode == MoveMode::Walk);
    let leave = mean(&ms, out);
    assert!((leave - 14.0).abs() < 1.0, "{leave}");
    // a prone 'Mech burns everywhere
    ms[0].prone = true;
    let one = &after(&b, &ms, hold(&ms[0]))[0];
    assert!((0..11).all(|l| one.armor[l] < ms[0].armor[l] || !one.alive), "front and rear");
}

#[test]
fn magma_crust_breaks_on_a_six_or_under_a_jump_on_four() {
    let (mut b, ms) = field();
    b.get_mut(north(1)).magma = 1;
    for (mode, share) in [(MoveMode::Walk, 1.0 / 6.0), (MoveMode::Jump, 0.5)] {
        let mv = pick(&b, &ms, |c| c.dest == north(1) && c.facing == 0 && c.mode == mode);
        let all = after(&b, &ms, mv);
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
    let units = after(&b, &ms, walk);
    assert!(units.iter().all(|m| all - points(m)[1] <= 12 && !m.stuck && m.outside_heat == 0));
    assert!(units.iter().all(|m| m.prone || legs - points(m)[0] == all - points(m)[1]), "only the legs");
    // deeper, or prone: anywhere
    let mut deep = b.clone();
    deep.get_mut(north(1)).water = 2;
    let mut under = ms.clone();
    under[0].pos = north(1);
    assert!(after(&deep, &under, hold(&under[0])).iter().any(|m| legs - points(m)[0] < all - points(m)[1]));
    let mean = units.iter().map(|m| f64::from(all - points(m)[1])).sum::<f64>() / 600.0;
    let hurt = units.iter().filter(|m| points(m)[1] < all).count() as f64 / 600.0;
    assert!((mean - 3.0).abs() < 0.4 && (hurt - 2.0 / 3.0).abs() < 0.06, "{mean} {hurt}");
    ms[0].pos = north(1);
    let stay = after(&b, &ms, hold(&ms[0])).iter().map(|m| f64::from(all - points(m)[1])).sum::<f64>() / 600.0;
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
        crate::displace::resolve_push(&b, &mut u, 0, 1, &mut Rng::new(seed));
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
    for m in after(&b, &ms, up).iter().filter(|m| m.alive) {
        if m.prone {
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
