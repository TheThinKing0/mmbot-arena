//! U9: bridges: the deck, the way under it, support, collapse of a span (Core pp.53, 131, 134-135, 137).
use bot_sim::bld6::{BRIDGE, DECK, GROUND, HEAVY, MEDIUM, UNDER};
use bot_sim::bldbridge6::{self, choices, clears, displaced_to, stand_in};
use bot_sim::bldfire6::{self, AT_BRIDGE};
use bot_sim::bldsight6;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::x6::{Bld, Span};
use bot_sim::{bldcalc6, bldfall6};

fn at(row: i16) -> Coord {
    Coord::new(2, row - 1)
}

/// Each span is a list of rows with a bridge of this class, its deck at this level over Level 0.
fn board(class: u8, level: u8, spans: &[&[i16]]) -> Board {
    let mut b = Board::new_flat(5, 8);
    for (s, rows) in spans.iter().enumerate() {
        for &r in *rows {
            *b.bld_mut(at(r)) = Bld { class, kind: BRIDGE, deck: level, span: s as u8, ..Default::default() };
        }
        b.spans_mut().push(Span { original: rows.iter().map(|&r| at(r)).collect(), destroyed: vec![] });
    }
    b
}

fn unit(tons: u8, row: i16, stand: u8) -> Mech {
    let mut m = Mech::from_template(0, 0, 3);
    (m.tonnage, m.pos, m.facing) = (tons, at(row), 0);
    m.x6_mut().stand = stand;
    m.armor = [30; 11];
    m.armor[LOC_HD] = 9;
    m.max_armor = m.armor;
    m
}

fn lost(m: &Mech) -> u32 {
    let of = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(x, y)| u32::from(x - y)).sum::<u32>();
    of(&m.max_armor, &m.armor) + of(&m.max_internal, &m.internal)
}

fn dice(total: u8) -> Rng {
    (1..10_000).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == total
    }).unwrap()
}

#[test]
fn both_places_of_a_choice() {
    let b = board(MEDIUM, 2, &[&[2], &[4], &[6]]);
    assert_eq!(choices(&b, Some(at(2)), 2), [0, 1, 2, 3], "the third is out of reach");
    assert_eq!(choices(&b, None, 0).len(), 8);
    assert_eq!([0, 1, 2].map(|c| stand_in(b.site(at(4)), c)), [DECK, DECK, UNDER]);
    assert_eq!(choices(&board(MEDIUM, 1, &[&[2]]), None, 0), [0], "F3.6: nobody passes under Level 1");
    let low = board(MEDIUM, 1, &[&[2]]).site(at(2));
    assert!(clears(low, true) && !clears(low, false));
}

#[test]
fn a_deck_is_dry() {
    let mut b = board(MEDIUM, 1, &[&[2]]);
    let h = b.get_mut(at(2));
    (h.water, h.woods, h.rough) = (2, 2, true);
    assert_eq!([GROUND, UNDER, DECK].map(|s| bldsight6::water(&b, &unit(55, 2, s))), [2, 2, 0]);
    assert_eq!(bldbridge6::underfoot(&b, &unit(55, 2, DECK)).elevation, 1);
    assert_eq!(bldbridge6::underfoot(&b, &unit(55, 2, UNDER)), b.get(at(2)));
}

#[test]
fn a_fall_on_a_deck_over_water_is_a_fall_on_dry_ground() {
    let mut b = board(MEDIUM, 1, &[&[2]]);
    b.get_mut(at(2)).water = 2;
    for (stand, points) in [(DECK, 6), (UNDER, 3)] {
        let mut m = unit(55, 2, stand);
        bot_sim::combat::apply_fall(&b, &mut m, 0, false, &mut Rng::new(5));
        assert_eq!(lost(&m), points);
    }
}

#[test]
fn f3_2_and_f3_3_support() {
    for (roll, falls) in [(5, true), (4, false)] {
        let mut b = board(MEDIUM, 2, &[&[2]]);
        let mut u = [unit(100, 2, DECK)];
        assert_eq!(bldfall6::support(&mut b, &mut u, 0, true, &mut dice(roll)), falls, "4 for two classes over, against 9");
        let state = (lost(&u[0]), u[0].prone, u[0].x6().stand, b.bld(at(2)).class);
        assert_eq!(state, if falls { (30, true, GROUND, 0) } else { (0, false, DECK, MEDIUM) });
        assert_eq!(b.get(at(2)).rubble, falls, "BLD-N6: it leaves its own");
    }
    let mut b = board(MEDIUM, 2, &[&[2]]);
    assert!(!bldfall6::support(&mut b, &mut [unit(55, 2, DECK)], 0, true, &mut dice(12)), "F3.1: it carries a Medium 'Mech");
}

#[test]
fn f3_4_more_than_half() {
    let mut b = board(MEDIUM, 2, &[&[2, 3, 4]]);
    let mut u = [unit(55, 4, DECK)];
    for (row, standing) in [(3, true), (2, false)] {
        b.bld_mut(at(row)).doomed = 1;
        bldfall6::end_attack_phase(&mut b, &mut u, |_| 0, &mut Rng::new(2));
        assert_eq!(b.bld(at(4)).class != 0, standing, "p.131");
    }
    assert_eq!((lost(&u[0]), u[0].prone, u[0].x6().stand), (18, true, GROUND));
    assert_eq!(b.spans()[0].destroyed.len(), 3);
}

#[test]
fn f3_5_under_a_falling_bridge() {
    let mut b = board(HEAVY, 3, &[&[2]]);
    let mut u = [unit(100, 2, UNDER)];
    bldfall6::collapse(&mut b, &mut u, at(2), false, &mut Rng::new(4));
    assert_eq!((lost(&u[0]), u[0].x6().stand), (7, GROUND), "p.137: as one level of a Heavy building");
}

#[test]
fn displaced_into_a_bridge_hex() {
    let h = board(MEDIUM, 2, &[&[2]]).site(at(2));
    assert_eq!([4, 3, 2, 1, 0].map(|level| displaced_to(h, level, false)), [UNDER, DECK, DECK, UNDER, UNDER], "BLD-N7");
    let low = board(MEDIUM, 1, &[&[2]]).site(at(2));
    assert_eq!([displaced_to(low, 0, false), displaced_to(low, 0, true)], [DECK, UNDER]);
}

#[test]
fn a_bridge_is_a_target() {
    let b = board(MEDIUM, 2, &[&[2, 3]]);
    assert_eq!(bldfire6::target_kind(&b, at(2)), Some(AT_BRIDGE));
    let m = unit(55, 5, GROUND);
    assert!(bldfire6::to_hit(&b, &m, 1, at(2), 0, false).is_some(), "p.53; the bridge between does not hide it");
    // An enemy on one of two hexes: one hex is not more than half, two are.
    let mut enemy = unit(55, 3, DECK);
    enemy.team = 1;
    let units = [m, enemy];
    assert_eq!(bldcalc6::destroyed_value(&b, &units, at(2), 0), 0.0);
    let mut half = b.clone();
    half.spans_mut()[0].destroyed.push(at(4));
    half.spans_mut()[0].original.push(at(4));
    assert!(bldcalc6::destroyed_value(&half, &units, at(2), 0) >= 18.0, "two of three");
}

#[test]
fn a_miss_from_a_falling_roof_ends_on_a_deck_below_it() {
    // BLD-N7: every neighbour is a bridge at Level 2; the roof was at Level 3.
    let mut seen = 0;
    for seed in 1..120 {
        let mut b = board(HEAVY, 2, &[&[1]]);
        for n in (0..6).map(|d| at(3).neighbor(d)) {
            *b.bld_mut(n) = Bld { class: HEAVY, kind: BRIDGE, deck: 2, ..Default::default() };
        }
        *b.bld_mut(at(3)) = Bld { class: HEAVY, levels: 3, ..Default::default() };
        let mut u = [unit(70, 3, bot_sim::bld6::INSIDE), unit(55, 3, bot_sim::bld6::ROOF)];
        (u[1].id, u[1].team) = (1, 1);
        bldfall6::collapse(&mut b, &mut u, at(3), false, &mut Rng::new(seed));
        if u[1].pos != at(3) {
            assert_eq!((u[1].x6().stand, lost(&u[1])), (DECK, 12), "one level down");
            seen += 1;
        }
    }
    assert!(seen > 0);
}

#[test]
fn a_fall_of_one_level_is_no_fall_from_above() {
    // p.116: two levels. A prone unit under a Level 1 bridge is moved on by a domino effect.
    for seed in 1..100 {
        let mut b = board(MEDIUM, 1, &[&[3]]);
        let mut u = [unit(70, 3, UNDER), unit(55, 3, DECK)];
        u[0].prone = true;
        (u[1].id, u[1].team) = (1, 1);
        bldfall6::collapse(&mut b, &mut u, at(3), false, &mut Rng::new(seed));
        assert_eq!((lost(&u[1]), u[1].prone, u[1].pos), (12, true, at(3)));
        assert_eq!((lost(&u[0]), u[0].pos.distance(at(3))), (5, 1), "the bridge only");
    }
}
