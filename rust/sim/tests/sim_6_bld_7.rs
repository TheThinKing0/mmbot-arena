//! U7: civilian buildings and Castles Brian (Core pp.130-136), and what a stay is worth to a bot.
use bot_sim::bld6::{BRIDGE, CASTLE_BRIAN, CIVILIAN, GROUND, HARDENED, INSIDE, LIGHT, ROOF};
use bot_sim::bldfall6::{self, Entry};
use bot_sim::bldfire6::{self, Ledger};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::movement::MoveCandidate;
use bot_sim::x6::Bld;
use bot_sim::{bldcalc6, bldcivil6, combat};

fn at(row: i16) -> Coord {
    Coord::new(2, row - 1)
}

fn board(buildings: &[(i16, u8, u8)]) -> Board {
    let mut b = Board::new_flat(5, 8);
    for &(row, class, levels) in buildings {
        *b.bld_mut(at(row)) = Bld { class, levels, ..Default::default() };
    }
    b
}

fn unit(tons: u8, row: i16, stand: u8) -> Mech {
    let mut m = Mech::from_template(0, 0, 3);
    (m.tonnage, m.pos, m.facing) = (tons, at(row), 0);
    m.x6_mut().stand = stand;
    m
}

/// The next total of these dice.
fn next(rng: &Rng) -> u8 {
    let mut r = *rng;
    r.roll_2d6()
}

#[test]
fn f1_1_and_f1_2_what_is_left_of_it() {
    for (levels, rubble) in [(1, false), (2, false), (3, false), (4, true), (6, true)] {
        let mut b = board(&[(2, CIVILIAN, levels)]);
        let mut u = [unit(55, 2, INSIDE)];
        let before = (u[0].armor, u[0].internal);
        let mut rng = Rng::new(7);
        let dice = next(&rng);
        bldfall6::collapse(&mut b, &mut u, at(2), true, &mut rng);
        assert_eq!(next(&rng), dice, "no roll");
        let h = b.get(at(2));
        assert_eq!((b.bld(at(2)), h.rubble, h.rough), (Bld::default(), rubble, rubble), "p.136: {levels} levels");
        assert_eq!(((u[0].armor, u[0].internal), u[0].prone, u[0].x6().stand), (before, false, GROUND));
    }
}

#[test]
fn f1_8_a_jump_through_a_high_one() {
    // Panther, 4 Jumping MP, from 0104 to 0101; the column is walled in by hills, so there is one path.
    let mut b = board(&[(3, CIVILIAN, 2), (2, CIVILIAN, 6)]);
    for x in [0, 1, 3, 4] {
        for y in 0..8 {
            b.get_mut(Coord::new(x, y)).elevation = 9;
        }
    }
    assert_eq!(bldcivil6::jump_breaks(&b, &unit(35, 4, GROUND), 4, at(1)), [at(2)], "C6");
    assert_eq!(bldcivil6::jump_breaks(&b, &unit(35, 4, GROUND), 4, at(3)), [at(3)], "p.132: it lands in it");
    assert!(bldcivil6::jump_breaks(&b, &unit(35, 2, INSIDE), 4, at(4)).is_empty(), "p.132: no way out through a building");
    let mut u = [unit(35, 4, GROUND)];
    let mv = MoveCandidate {
        dest: at(1), facing: 0, mode: MoveMode::Jump, hexes_moved: 3, mp_spent: 3, heat: 3, attempt_stand: false, end_prone: false,
        entered_water: false, run_path: Default::default(), boost: 0, x6: Default::default(),
    };
    combat::apply_move(&mut b, &mut u, 0, mv, &mut Rng::new(1));
    assert_eq!([2, 3].map(|r| (b.bld(at(r)).class, b.get(at(r)).rubble)), [(0, true), (CIVILIAN, false)], "F1.8");
    // Under a Level 8 bridge in 0101: its deck is out of reach, the ground below it is not.
    let mut b = board(&[(2, CIVILIAN, 6)]);
    for x in [0, 1, 3, 4] {
        for y in 0..8 {
            b.get_mut(Coord::new(x, y)).elevation = 9;
        }
    }
    *b.bld_mut(at(1)) = Bld { class: LIGHT, kind: BRIDGE, deck: 8, ..Default::default() };
    assert_eq!(bldcivil6::jump_breaks(&b, &unit(35, 4, GROUND), 4, at(1)), [at(2)], "it ends under the deck");
    // Around it on open ground nothing breaks.
    let b = board(&[(2, CIVILIAN, 6)]);
    assert!(bldcivil6::jump_breaks(&b, &unit(35, 4, GROUND), 4, Coord::new(3, 0)).is_empty());
}

#[test]
fn forced_into() {
    for seed in 1..50 {
        let mut rng = Rng::new(seed);
        let dice = next(&rng);
        let mut into = |class| bldfall6::enter(&board(&[(2, class, 2)]), at(2), &mut rng);
        assert_eq!(into(CASTLE_BRIAN), Entry::Held, "C3, p.134");
        assert_eq!(into(CIVILIAN), Entry::Breaks);
        assert_eq!(next(&rng), dice, "neither rolls");
    }
}

#[test]
fn a_castle_carries_everyone() {
    let b = Bld { class: CASTLE_BRIAN, levels: 2, ..Default::default() };
    assert_eq!(bldfall6::overload(b, &unit(100, 2, ROOF)), 0, "F1.6");
}

/// p.131 (tables.md:531): the support of a civilian structure is "None". p.239 (rules.md:8343) makes a quad one class lighter, not
/// weightless: a light quad is not carried either.
#[test]
fn a_civilian_roof_carries_no_one() {
    let b = Bld { class: CIVILIAN, levels: 2, ..Default::default() };
    for tons in [20, 35, 55] {
        let mut m = unit(tons, 2, ROOF);
        for kind in [0, bot_sim::x6::QUAD] {
            m.x6_mut().entity_kind = kind;
            assert!(bldfall6::overload(b, &m) > 0, "{tons} tons, kind {kind}");
            let mut wall = board(&[(2, CIVILIAN, 2)]);
            assert!(bldfall6::support(&mut wall, &mut [m], 0, false, &mut Rng::new(1)));
            assert_eq!(wall.bld(at(2)).class, 0);
        }
    }
}

#[test]
fn heat_alone_breaks_a_civilian_building() {
    let mut b = board(&[(2, CIVILIAN, 2), (3, LIGHT, 1)]);
    let mut ledger = Ledger::default();
    ledger.add_heat(0, at(2), 2);
    ledger.add_heat(0, at(3), 2);
    ledger.add_heat(1, at(3), 3);
    ledger.finish_all(&mut b, &mut Rng::new(1));
    assert_eq!((b.bld(at(2)).doomed, b.bld(at(3)).doomed), (1, 0), "p.135");
    assert_eq!(ledger.heated(), [(at(2), 2), (at(3), 5)], "p.136: all attackers together");
    assert!(bldfire6::may_attack(WeaponType::Flamer));
}

#[test]
fn risk_of_staying() {
    let mut e = unit(80, 6, GROUND);
    (e.team, e.id) = (1, 1);
    for w in 0..e.num_weapons as usize {
        e.weapons[w].wtype = WeaponType::PPC;
    }
    let me = |stand| unit(55, 2, stand);
    let risk = |class, levels, stand| bldcalc6::stay_risk(&board(&[(2, class, levels)]), &[me(stand), e], &me(stand));
    assert_eq!(risk(LIGHT, 2, INSIDE), 0.0, "p.136: no taller than the unit");
    assert!(risk(LIGHT, 6, INSIDE) > risk(HARDENED, 3, INSIDE) && risk(HARDENED, 3, INSIDE) > 0.0);
    assert_eq!(risk(CIVILIAN, 6, INSIDE), 0.0);
    assert!(risk(LIGHT, 2, ROOF) > 0.0);
}

/// New in the port. p.137: gravity multiplies the sum of the collapse damage, rounded up.
#[test]
fn a_collapse_under_gravity() {
    let lost = |gravity| {
        let (mut b, mut u) = (board(&[(2, HARDENED, 3)]), [unit(55, 2, INSIDE)]);
        u[0].armor = [100; 11];
        u[0].weather.gravity = gravity;
        bldfall6::collapse(&mut b, &mut u, at(2), true, &mut Rng::new(3));
        u[0].armor.iter().map(|&n| 100 - u32::from(n)).sum::<u32>()
    };
    assert_eq!((lost(0), lost(1), lost(5)), (8, 9, 12), "half of 16, one level");
}

/// p.136: the collapse puts the fire out, on a bridge too (owner, 22 Dec).
#[test]
fn a_bridge_that_falls_burns_no_more() {
    let mut b = Board::new_flat(5, 8);
    *b.bld_mut(at(2)) = Bld { class: LIGHT, kind: BRIDGE, deck: 2, ..Default::default() };
    b.get_mut(at(2)).fire = 1;
    b.spans_mut().push(bot_sim::x6::Span { original: vec![at(2)], destroyed: vec![] });
    bldfall6::collapse(&mut b, &mut [], at(2), false, &mut Rng::new(1));
    let h = b.get(at(2));
    assert_eq!((b.bld(at(2)), h.fire, h.rubble), (Bld::default(), 0, true), "BLD-N6: it leaves rubble");
}

fn jump_menu(b: &Board, m: Mech, dest: Coord) -> Vec<MoveCandidate> {
    let mut moves = vec![];
    bot_sim::movement::with_scratch(|s| bot_sim::movement::enumerate_moves(b, &[m], 0, s, &mut moves));
    moves.retain(|c| c.mode == MoveMode::Jump && c.facing == 0 && c.dest == dest && c.run_path.attack().is_none());
    moves
}

#[test]
fn jump_on_checks_the_first_hex_for_landing_clearance_and_collision() {
    for (levels, row, survives) in [(2, 1, false), (2, 2, true), (6, 2, false)] {
        let mut b = Board::new_flat(1, 5);
        let e = Coord::new(0, 0);
        *b.bld_mut(e) = Bld { class: CIVILIAN, levels, ..Default::default() };
        let mut m = unit(35, 1, GROUND);
        (m.walk_on, m.base_jump, m.active_jump_jets) = (1, 4, 4);
        let mv = jump_menu(&b, m, Coord::new(0, row - 1))[0];
        let mut ms = [m];
        bot_sim::map_entry::commit(&mut b, &mut ms, 0, mv, &mut Rng::new(1), &mut 0);
        assert_eq!(b.bld(e).class != 0, survives, "levels {levels} row {row}");
        assert_eq!(ms[0].x6().stand, GROUND);
    }
}

#[test]
fn shortest_jump_routes_with_different_civilian_losses_are_distinct_orders() {
    let mut b = board(&[(3, CIVILIAN, 6)]);
    let mut m = unit(35, 4, GROUND);
    (m.base_jump, m.active_jump_jets) = (4, 4);
    let dest = Coord::new(3, 1);
    let moves = jump_menu(&b, m, dest);
    let mut seen = [false; 2];
    let mut keys = std::collections::HashSet::new();
    for mv in moves {
        let mut ms = [m];
        let mut copy = b.clone();
        combat::apply_move(&mut copy, &mut ms, 0, mv, &mut Rng::new(1));
        assert_eq!(ms[0].pos, dest);
        seen[usize::from(copy.bld(at(3)).class == CIVILIAN)] = true;
        keys.insert(mv.key());
    }
    assert_eq!(seen, [true; 2]);
    assert!(keys.len() >= 2);
}

#[test]
fn civilian_turret_obeys_civilian_ground_and_jump_rules() {
    let mut b = board(&[(3, CIVILIAN, 6)]);
    b.bld_mut(at(3)).kind = bot_sim::bld6::WALL;
    let mut m = unit(35, 4, GROUND);
    (m.base_jump, m.active_jump_jets) = (4, 4);
    assert_eq!(bldcivil6::jump_breaks(&b, &m, 4, at(2)), [at(3)]);
    let mut moves = vec![];
    bot_sim::movement::with_scratch(|s| bot_sim::movement::enumerate_moves(&b, &[m], 0, s, &mut moves));
    for mode in [MoveMode::Walk, MoveMode::Jump] {
        let mv = *moves.iter().find(|c| c.dest == at(3) && c.mode == mode && c.facing == 0).unwrap();
        let mut u = [m];
        let mut copy = b.clone();
        combat::apply_move(&mut copy, &mut u, 0, mv, &mut Rng::new(7));
        assert_eq!((copy.bld(at(3)).class, u[0].x6().stand), (0, GROUND));
    }
}
