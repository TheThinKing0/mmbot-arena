//! Same deck, orders and outcomes as the Core bridge harness on wx3 + 1220 and 1221.
use bot_sim::bld6::{self, BRIDGE, DECK, GROUND, HEAVY, MEDIUM, UNDER};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::{Mech, MoveMode};
use bot_sim::movement::{enumerate_moves, with_scratch};
use bot_sim::rng::Rng;
use bot_sim::unit::*;
use bot_sim::x6::{Bld, Span};
use bot_sim::{bldbridge6, bldburn6, bldcalc6, bldfall6, bldfire6, bldwire6, los};

fn at(row: i16) -> Coord { Coord::new(0, row - 1) }

fn span(class: u8, deck: u8, n: i16) -> Board {
    let mut b = Board::new_flat(1, 6);
    let original: Vec<_> = (2..2+n).map(at).collect();
    for &c in &original {
        *b.bld_mut(c) = Bld { class, deck, kind: BRIDGE, exits: 9, ..Default::default() };
    }
    b.spans_mut().push(Span { original, destroyed: vec![] });
    b
}

fn mek(id: u8, team: u8, row: i16, tons: u8, stand: u8) -> Mech {
    let mut m = Mech::from_template(id, team, 3);
    (m.pos, m.facing, m.base_walk, m.tonnage) = (at(row), 0, 5, tons);
    m.x6_mut().big_version = 1;
    bld6::stand_on(&mut m, stand);
    m
}

#[test]
fn two_ppcs_at_a_heavy_bridge_core_bridge_damage() {
    for (second, roll, falls) in [(0, 10, true), (0, 9, false), (1, 12, false)] {
        let mut b = span(HEAVY, 2, 1);
        let mut ledger = bldfire6::Ledger::default();
        ledger.add(0, at(2), 10);
        ledger.add(second, at(2), 10);
        let mut dice = (1..10000).map(Rng::new).find(|rng| { let mut copy = *rng; copy.roll_2d6() == roll }).unwrap();
        ledger.finish_all(&mut b, &mut dice);
        assert_eq!(b.bld(at(2)).class, HEAVY, "p.136 still present");
        assert_eq!(b.bld(at(2)).doomed != 0, falls, "p.135 per attacker");
        bldfall6::end_attack_phase(&mut b, &mut [], |_| 0, &mut dice);
        assert_eq!(b.bld(at(2)).class == 0, falls);
    }
}

#[test]
fn four_inferno_heat_core_building_fire() {
    for (class, deck, depth, burns) in [(bld6::LIGHT, 1, 0, true), (MEDIUM, 2, 3, true), (MEDIUM, 3, 0, false)] {
        let mut b = span(class, deck, 1);
        b.get_mut(at(2)).water = depth;
        assert_eq!(bldburn6::heat_needed(b.site(at(2))).unwrap() <= 4, burns, "pp.136, 192");
    }
}

#[test]
fn ice_and_dried_bed_preserve_absolute_deck_height() {
    // CoreWeather.setup sends the changed HEX and deck level. The native side never reapplies weather.
    for (surface, water, ice, deck, fits) in [(0, 2, None, 1, true), (-2, 0, None, 3, true), (0, 0, Some(2), 1, false)] {
        let mut b = span(bld6::LIGHT, deck, 1);
        let h = b.get_mut(at(2));
        (h.elevation, h.water, h.ice) = (surface, water, ice);
        assert_eq!(bld6::floor_at(&b, at(2), DECK), 1);
        assert_eq!(bldbridge6::clears(b.site(at(2)), false), fits, "pp.53, 124");
    }
}

#[test]
fn a_fresh_span_row_preserves_the_second_collapse() {
    let mut b = Board::new_flat(2, 3);
    for row in ["BLD\t1\t1 0 3 2 0 2 0 0 0 9", "BLD\t1\t1 2 3 2 0 2 0 0 0 9", "SPAN\t1\t0\t1,0;1,1;1,2\t1,1"] {
        bldwire6::read(row, &mut b).unwrap();
    }
    bldfall6::collapse(&mut b, &mut [], Coord::new(1, 0), true, &mut Rng::new(1));
    assert_eq!(b.spans()[0].destroyed.len(), 3, "p.131 two of three");
}

#[test]
fn a_longer_clearance_does_not_open_a_hole_in_the_deck() {
    if std::env::var("BOT_STABILITY").as_deref() != Ok("1") {
        assert!(std::process::Command::new(std::env::current_exe().unwrap())
            .env("BOT_STABILITY", "1").args(["--exact", "a_longer_clearance_does_not_open_a_hole_in_the_deck"])
            .status().unwrap().success());
        return;
    }
    let mut b = span(MEDIUM, 0, 2);
    b.get_mut(at(3)).water = 1;
    b.get_mut(at(2)).water = 2;
    let m = mek(1, 0, 3, 45, DECK);
    let mut menu = vec![];
    with_scratch(|s| enumerate_moves(&b, &[m], 0, s, &mut menu));
    let step = |stand| menu.iter().any(|c| c.dest == at(2) && c.mode == MoveMode::Walk && c.x6().stand == stand);
    assert!(step(DECK));
    assert!(!step(UNDER));
}

#[test]
fn bridge_passage_and_public_sheets() {
    // Exercise the actual program setting without changing the test runner's environment.
    if !bldbridge6::enabled() {
        assert!(std::process::Command::new(std::env::current_exe().unwrap())
            .env("BOT_BRIDGES", "1").args(["--exact", "bridge_passage_and_public_sheets"])
            .status().unwrap().success());
        return;
    }
    let m = mek(1, 0, 3, 150, GROUND);
    assert_eq!(m.height_levels(), 3);
    for deck in [1, 2, 3] {
        let b = span(MEDIUM, deck, 1);
        let mut menu = vec![];
        with_scratch(|s| enumerate_moves(&b, &[m], 0, s, &mut menu));
        let under = menu.iter().find(|c| c.dest == at(2) && c.mode == MoveMode::Walk
            && c.x6().stand == UNDER && c.mp_spent == 1);
        assert_eq!(under.is_some(), deck >= 2, "pp.53, 241 deck {deck}");
        if deck != 2 { continue; }
        let over = menu.iter().find(|c| c.dest == at(2) && c.mode == MoveMode::Walk && c.x6().stand == DECK).unwrap();
        for body in [Body::Ground(Drive::Tracked, Vehicle::default()), Body::Infantry(Platoon {
            initial_men: 28, men: 28, shooting_strength: 28, armor: String::new(), damage_divisor: (1, 1),
            mechanised: false, dug_in: 0, taking_cover: false,
        })] {
            let mut state = MixedState::default();
            state.others.push(OtherUnit {
                id: EntityId(2), owner: 1, team: 1, design: String::new(), mass_kg: 5000, gunnery: 4, piloting: Some(5),
                pose: Pose { hex: Some(at(2)), elevation: 2, ..Default::default() },
                mobility: Mobility { base_mp: 4, current_mp: 4, jump_mp: 0, mode: Travel::Stationary,
                    mp_spent: 0, hexes_moved: 0, moved: false },
                alive: true, doomed: false, mounts: vec![], bins: vec![], body,
            });
            let mut enc = bot_sim::other_targets::round::Encounter::new(&state, &[1], &[]).unwrap();
            enc.blocked.push((at(2), true));
            assert!(enc.clear_on(&b, &m, under.unwrap()));
            assert!(!enc.clear_on(&b, &m, over));
            enc.sheets.others[0].pose.elevation = 0;
            assert!(!enc.clear_on(&b, &m, under.unwrap()));
            assert!(enc.clear_on(&b, &m, over));
        }
        assert_eq!([0, 2, 3].map(|e| los::pose_stand(&b, at(2), e)), [UNDER, DECK, GROUND]);
    }
    let mut b = span(MEDIUM, 2, 3);
    let mut defenders = [mek(1, 0, 2, 75, DECK), mek(2, 0, 3, 75, DECK), mek(3, 0, 4, 75, DECK)];
    bldfall6::collapse(&mut b, &mut [], at(3), true, &mut Rng::new(1));
    defenders[1].alive = false;
    assert!(bldcalc6::destroyed_value(&b, &defenders, at(2), 1) > 40.0, "both remaining friends fall");
    assert!(bldcalc6::destroyed_value(&b, &defenders, at(2), 0) < -40.0);
}
