//! U4: sight and to-hit with structures (Core pp.57-58, 66, 70, 135-136). One column of hexes, 0101 in the north.
use bot_sim::bld6::{BRIDGE, CIVILIAN, DECK, GROUND, HEAVY, INSIDE, LIGHT, MEDIUM, ROOF, UNDER};
use bot_sim::bldsight6::{self, Cover};
use bot_sim::hex::{Board, Coord};
use bot_sim::los::{struck_cover, unit_los, LosResult};
use bot_sim::mech::Mech;
use bot_sim::x6::Bld;
use bot_sim::{attack_rules, game_rules, move_rules};

fn on<T>(f: impl FnOnce() -> T) -> T {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    f()
}

fn at(row: i16) -> Coord {
    Coord::new(0, row - 1)
}

/// Rows of (row, class, levels) on seven clear hexes.
fn board(buildings: &[(i16, u8, u8)]) -> Board {
    let mut b = Board::new_flat(1, 7);
    for &(row, class, levels) in buildings {
        *b.bld_mut(at(row)) = Bld { class, levels, ..Default::default() };
    }
    b.bld_mut(at(7)); // the table is there even without a building
    b
}

fn unit(id: u8, row: i16, stand: u8, prone: bool) -> Mech {
    let mut m = Mech::from_template(id, 0, 1);
    (m.pos, m.facing) = (at(row), 0);
    m.x6_mut().stand = stand;
    m.prone = prone;
    m
}

fn sight(b: &Board, a: (i16, u8, bool), t: (i16, u8, bool)) -> LosResult {
    on(|| unit_los(b, &unit(0, a.0, a.1, a.2), &unit(1, t.0, t.1, t.2)))
}

#[test]
fn f0_7_terrain_of_the_target() {
    let from = (5, GROUND, false);
    let modifier = |levels, stand, prone| sight(&board(&[(2, HEAVY, levels)]), from, (2, stand, prone)).modifier;
    assert_eq!(sight(&board(&[]), from, (2, GROUND, false)).modifier, 0);
    assert_eq!(modifier(1, INSIDE, false), 1, "p.136: partial cover");
    assert_eq!(modifier(1, INSIDE, true), 2, "p.136: fully inside");
    assert_eq!(modifier(2, INSIDE, false), 2);
    assert_eq!(modifier(2, ROOF, false), 0);
}

#[test]
fn f12_1_and_2_one_structure() {
    let b = board(&[(2, HEAVY, 3), (3, HEAVY, 3), (4, HEAVY, 3)]);
    assert!(!sight(&b, (2, INSIDE, false), (4, INSIDE, false)).has_los);
    for (a, t) in [(2, 3), (3, 2)] {
        let s = sight(&b, (a, INSIDE, false), (t, INSIDE, false));
        assert!(s.has_los && s.modifier == 2);
    }
}

#[test]
fn f12_3_inside_and_roof() {
    for prone in [false, true] {
        let b = board(&[(2, HEAVY, 2), (3, HEAVY, 2)]);
        assert!(!sight(&b, (3, INSIDE, prone), (3, ROOF, false)).has_los, "C7");
        assert!(!sight(&b, (3, INSIDE, prone), (2, ROOF, false)).has_los);
        assert!(!sight(&b, (2, ROOF, false), (3, INSIDE, prone)).has_los);
    }
    let b = board(&[(2, HEAVY, 1), (3, HEAVY, 2)]);
    assert_eq!(sight(&b, (3, INSIDE, false), (2, ROOF, false)).modifier, 0);
    assert_eq!(sight(&b, (2, ROOF, false), (3, INSIDE, false)).modifier, 2);
}

#[test]
fn f12_4_a_building_between() {
    let to = (1, GROUND, false);
    let b = board(&[(2, HEAVY, 2), (3, HEAVY, 2)]);
    assert!(!sight(&b, (3, INSIDE, false), to).has_los);
    let b = board(&[(2, HEAVY, 1), (3, HEAVY, 2)]);
    let s = sight(&b, (3, INSIDE, false), to);
    assert!(s.has_los && s.partial_cover && s.modifier == 1);
    let struck = on(|| struck_cover(&b, &unit(0, 3, INSIDE, false), &unit(1, 1, GROUND, false)));
    assert_eq!(struck, Cover { building: Some(at(2)), civilian: None });
}

#[test]
fn f1_4_a_civilian_building_gives_no_cover() {
    let b = board(&[(2, CIVILIAN, 1)]);
    let s = sight(&b, (1, GROUND, false), (3, GROUND, false));
    assert!(s.has_los && !s.partial_cover && s.modifier == 0);
    let struck = on(|| struck_cover(&b, &unit(0, 1, GROUND, false), &unit(1, 3, GROUND, false)));
    assert_eq!(struck, Cover { building: None, civilian: Some(at(2)) });
    assert!(!sight(&board(&[(2, CIVILIAN, 2)]), (1, GROUND, false), (3, GROUND, false)).has_los, "p.130: it blocks sight");
    assert!(sight(&board(&[(2, LIGHT, 1)]), (1, GROUND, false), (3, GROUND, false)).partial_cover);
}

#[test]
fn f3_7_a_bridge_between() {
    let mut b = board(&[]);
    *b.bld_mut(at(2)) = Bld { class: MEDIUM, kind: BRIDGE, deck: 1, ..Default::default() };
    let s = sight(&b, (1, GROUND, false), (3, GROUND, false));
    assert!(s.has_los && !s.partial_cover && s.modifier == 0, "pp.58, 66");
}

#[test]
fn a_deck_over_water_is_dry() {
    let mut b = board(&[]);
    b.get_mut(at(3)).water = 2;
    *b.bld_mut(at(3)) = Bld { class: MEDIUM, kind: BRIDGE, deck: 1, ..Default::default() };
    assert!(sight(&b, (1, GROUND, false), (3, DECK, false)).has_los);
    assert!(!sight(&b, (1, GROUND, false), (3, GROUND, false)).has_los, "p.62: across the water line");
}

#[test]
fn cover_inside_holds_against_a_higher_attacker() {
    let mut b = board(&[(3, HEAVY, 1)]);
    b.get_mut(at(1)).elevation = 5;
    assert!(sight(&b, (1, GROUND, false), (3, INSIDE, false)).partial_cover, "p.66");
    let struck = on(|| struck_cover(&b, &unit(0, 1, GROUND, false), &unit(1, 3, INSIDE, false)));
    assert_eq!(struck.building, Some(at(3)));
}

#[test]
fn a_burning_building() {
    // p.135-136, F8.4: smoke over the roof, none inside
    let mut b = board(&[(2, HEAVY, 2)]);
    let h = b.get_mut(at(2));
    (h.fire, h.haze) = (bot_sim::hex::FIRE_OLD, 1);
    assert_eq!(sight(&b, (4, GROUND, false), (2, INSIDE, false)).modifier, 2);
    assert_eq!(sight(&b, (4, GROUND, false), (2, ROOF, false)).modifier, 1);
    // p.136: nor the smoke of the mission while the building burns; without the fire that smoke counts.
    b.get_mut(at(2)).smoke = 1;
    assert_eq!(sight(&b, (4, GROUND, false), (2, INSIDE, false)).modifier, 2);
    (b.get_mut(at(2)).fire, b.get_mut(at(2)).haze) = (0, 1);
    assert_eq!(sight(&b, (4, GROUND, false), (2, INSIDE, false)).modifier, 3);
    let h = b.get_mut(at(2));
    (h.fire, h.haze, h.smoke) = (bot_sim::hex::FIRE_OLD, 1, 0);
    for (hill, light) in [(1, 1), (3, 0)] {
        // attacker and target tops at hill + 2; the smoke reaches level 4
        b.get_mut(at(1)).elevation = hill;
        b.get_mut(at(4)).elevation = hill;
        let s = sight(&b, (1, GROUND, false), (4, GROUND, false));
        assert_eq!((s.has_los, s.intervening_light), (true, light), "hill {hill}");
    }
}

#[test]
fn own_hex_is_no_target() {
    let b = board(&[(2, HEAVY, 2), (3, HEAVY, 2)]);
    on(|| {
        assert!(bldsight6::own_hex(&b, &unit(0, 2, INSIDE, false), &unit(1, 2, ROOF, false)), "p.146");
        assert!(!bldsight6::own_hex(&b, &unit(0, 2, INSIDE, false), &unit(1, 3, ROOF, false)));
    });
}

/// Owner, 22 Dec: a bridge burns as any building. The fire covers the whole hex, under the deck too, and its smoke rises two
/// levels above the deck (p.136).
#[test]
fn a_burning_bridge() {
    let mut b = board(&[]);
    let h = b.get_mut(at(2));
    (h.woods, h.fire, h.haze) = (1, bot_sim::hex::FIRE_OLD, 1);
    *b.bld_mut(at(2)) = Bld { class: MEDIUM, kind: BRIDGE, deck: 3, ..Default::default() };
    assert_eq!(sight(&b, (4, GROUND, false), (2, DECK, false)).modifier, 1, "the smoke, not the woods below");
    assert_eq!(sight(&b, (4, GROUND, false), (2, UNDER, false)).modifier, 2, "woods and smoke");
    for (hill, light) in [(3, 1), (4, 0)] {
        // Tops at hill + 2: the smoke reaches level 5, the woods 2.
        b.get_mut(at(1)).elevation = hill;
        b.get_mut(at(4)).elevation = hill;
        assert_eq!(sight(&b, (1, GROUND, false), (4, GROUND, false)).intervening_light, light, "hill {hill}");
    }
}

/// p.127: under water the bottom counts, not a building's level, and no hex of it is taken for a building that gives cover.
#[test]
fn the_bottom_is_no_building() {
    let mut b = board(&[(7, HEAVY, 1)]);
    for row in 1..=4 {
        b.get_mut(at(row)).water = 3;
    }
    b.get_mut(at(3)).water = 2;
    let struck = on(|| struck_cover(&b, &unit(0, 1, GROUND, false), &unit(1, 4, GROUND, false)));
    assert_eq!(struck, Cover::default());
}

/// p.135: with real cover beside it, a leg hit does not reach the legs and the civilian building stands; an attack that ignores cover
/// (p.193) leaves the building that gives it alone.
#[test]
fn what_an_attack_strikes() {
    let both = Cover { building: Some(at(2)), civilian: Some(at(3)) };
    assert_eq!(both.of_shot(true), Cover { building: Some(at(2)), civilian: None });
    assert_eq!(both.of_shot(false), Cover { building: None, civilian: Some(at(3)) });
}

/// A table without a building in it changes no sight line: the two copies of `los::sight_x` agree on terrain alone.
#[test]
fn both_copies_of_the_sight_agree() {
    let mut rng = bot_sim::rng::Rng::new(7);
    on(|| for _ in 0..200 {
        let mut plain = Board::new_flat(9, 9);
        for h in plain.hexes.iter_mut() {
            h.elevation = rng.d6() as i8 / 3;
            h.woods = rng.d6() / 3;
            h.water = if h.woods == 0 { rng.d6() / 4 } else { 0 };
            h.haze = rng.d6() / 5;
        }
        let mut table = plain.clone();
        table.bld_mut(Coord::new(0, 0));
        assert!(table.has_bld() && !plain.has_bld());
        let mut place = |id| {
            let mut m = Mech::from_template(id, 0, 1);
            m.pos = Coord::new(i16::from(rng.d6()), i16::from(rng.d6()));
            m.prone = rng.d6() == 1;
            m.facing = rng.d6() - 1;
            m
        };
        let (a, t) = (place(0), place(1));
        assert_eq!(bot_sim::los::combat_los(&plain, &a, &t), bot_sim::los::combat_los(&table, &a, &t));
        assert_eq!(bot_sim::los::combat_arc(&plain, &a, &t), bot_sim::los::combat_arc(&table, &a, &t));
        assert_eq!(unit_los(&plain, &a, &t), unit_los(&table, &a, &t));
    });
}
