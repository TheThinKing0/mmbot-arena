//! T_ROAD: a step along a road costs the base 1 MP and its level change less 1; a road lifts no level limit; no rubble roll along it
//! (Core pp.46, 53, 122).
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, step_mp_on, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::equipment_switches::{EquipmentSwitches, ROADS};
use bot_sim::{combat, ground, move_paths};

const OFF: EquipmentSwitches = EquipmentSwitches::NONE;
const ON: EquipmentSwitches = EquipmentSwitches::of(ROADS);

/// Column 03: from row 5 north; the road leads north and south unless the token says otherwise.
fn board(on: EquipmentSwitches, hexes: &[&str]) -> Board {
    let mut text = "size 5 6\n".to_string();
    hexes.iter().for_each(|h| text.push_str(&format!("hex {h} \"\"\n")));
    Board::from_megamek_board_str_under(&(text + "end\n"), on).unwrap()
}

fn at(row: i16) -> Coord {
    Coord::new(2, row - 1)
}

/// MP of the step from 0304 north into 0303, without the stage and with it.
fn step(from: &str, to: &str, max: i8) -> [Option<u8>; 2] {
    [OFF, ON].map(|on| {
        let b = board(on, &[&format!("0304 {from}"), &format!("0303 {to}")]);
        step_mp_on(&b, at(4), at(3), max)
    })
}

fn unit() -> Mech {
    let mut m = Mech::from_template(0, 0, 3);
    (m.tonnage, m.base_walk, m.piloting, m.active_jump_jets, m.has_tsm) = (55, 5, 5, 0, false);
    m.boosters = Default::default();
    (m.pos, m.facing) = (at(4), 0);
    m.armor = [30; 11];
    m.armor[LOC_HD] = 9;
    m.max_armor = m.armor;
    m
}

fn north(b: &Board, m: &Mech) -> Option<MoveCandidate> {
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(b, &[*m], 0, s, &mut out));
    out.into_iter().filter(|c| c.dest == at(3) && c.facing == 0 && c.mode == MoveMode::Walk && !c.end_prone).min_by_key(|c| c.mp_spent)
}

fn dice(want: &[u8]) -> Rng {
    (1..9_000_000).map(Rng::new).find(|r| {
        let mut r = *r;
        want.iter().all(|w| r.roll_2d6() == *w)
    }).expect("no such dice")
}

#[test]
fn only_the_base_mp_along_a_road() {
    // p.53
    for (terrain, before) in [("woods:1", 2), ("woods:2", 3), ("rough:1", 2), ("rubble:2", 1), ("", 1)] {
        assert_eq!(step("0 \"road:1:9\"", &format!("0 \"road:1:9;{terrain}\""), 2), [Some(before), Some(1)], "{terrain}");
    }
    assert_eq!(step("0 \"pavement:1\"", "0 \"pavement:1;woods:1\"", 2), [Some(2), Some(1)]);
}

#[test]
fn off_the_road_the_terrain_counts() {
    assert_eq!(step("0 \"\"", "0 \"road:1:9;woods:1\"", 2), [Some(2), Some(2)], "from clear ground");
    assert_eq!(step("0 \"road:1:9\"", "0 \"road:1:36;woods:1\"", 2), [Some(2), Some(2)], "the roads do not meet");
    assert_eq!(step("0 \"road:3:9\"", "1 \"road:3:9\"", 2), [Some(1), Some(1)], "the game takes the level off on a dirt road too");
    assert_eq!(step("0 \"road:1:9\"", "1 \"road:1:36;woods:1\"", 2), [Some(2), Some(2)], "p.53: between two road hexes, whether they join or not");
    assert_eq!(step("0 \"road:1:9\"", "1 \"road:1:9\"", 2), [Some(1), Some(1)], "one level less 1");
    assert_eq!(step("0 \"road:1:9\"", "2 \"road:1:9\"", 2), [Some(2), Some(2)], "two levels less 1");
}

/// As MegaMek's `Compute.canMoveOnPavement` prices it, on a map with a building and on one without.
#[test]
fn the_switch_for_buildings_brings_the_roads() {
    use bot_sim::equipment_switches::STRUCTURES;
    let hut = "0101 0 \"building:2:0;bldg_elev:1;bldg_cf:40;bldg_class:1\"";
    for more in [&[][..], &[hut][..]] {
        for (from, to, mp) in [
            ("0 \"road:1:9\"", "0 \"road:1:9;woods:2\"", 1),
            ("0 \"road:1:9\"", "1 \"road:1:9;woods:1\"", 1),
            ("0 \"road:1:9\"", "2 \"road:1:9;rough:1\"", 2),
            ("0 \"road:1:9\"", "0 \"road:1:36;woods:2\"", 3),
            ("0 \"road:1:9\"", "1 \"road:1:36;woods:1\"", 2),
            ("0 \"road:1:9\"", "2 \"road:1:36\"", 2),
            // A building that fell on pavement (a game of 28 Dec 2026): free from the pavement beside it, not from a road that passes by.
            ("0 \"pavement:1\"", "0 \"pavement:1;rubble:3\"", 1),
            ("0 \"road:1:36\"", "0 \"pavement:1;rubble:3\"", 2),
        ] {
            let (from, to) = (format!("0304 {from}"), format!("0303 {to}"));
            let b = board(EquipmentSwitches::of(STRUCTURES), &[&[from.as_str(), to.as_str()], more].concat());
            assert_eq!(b.has_bld(), !more.is_empty());
            assert_eq!(step_mp_on(&b, at(4), at(3), 2), Some(mp), "{from} {to}");
        }
    }
}

#[test]
fn a_road_lifts_no_level_limit() {
    // p.46, C75
    assert_eq!(step("0 \"road:1:9\"", "3 \"road:1:9\"", 2), [None, None]);
    assert_eq!(step("3 \"road:1:9\"", "0 \"road:1:9\"", 2), [None, None]);
    assert_eq!(step("0 \"road:1:9\"", "2 \"road:1:9\"", 1), [None, None], "a hip hit: one level");
}

#[test]
fn a_road_whose_exits_the_file_does_not_name() {
    // As MegaMek: it leads to every road beside it, and to pavement unless the board says no.
    let mp = |option: &str, to: &str| {
        let text = format!("size 5 6\n{option}hex 0304 0 \"road:1\" \"\"\nhex 0303 0 \"{to};woods:1\" \"\"\nend\n");
        step_mp_on(&Board::from_megamek_board_str_under(&text, ON).unwrap(), at(4), at(3), 2)
    };
    assert_eq!([mp("", "road:1"), mp("", "pavement:1"), mp("option exit_roads_to_pavement false\n", "pavement:1")], [Some(1), Some(1), Some(2)]);
    // Set by hand: a road the table does not name leads everywhere.
    let mut b = Board::new_flat(5, 6);
    b.switches = ON;
    (b.get_mut(at(4)).road, b.get_mut(at(3)).road, b.get_mut(at(3)).woods) = (true, true, 1);
    assert_eq!(step_mp_on(&b, at(4), at(3), 2), Some(2), "no table: as release 0.1.3");
    b.set_exits(at(4), 1);
    assert_eq!(step_mp_on(&b, at(4), at(3), 2), Some(1));
    b.set_exits(at(4), 8);
    assert_eq!(step_mp_on(&b, at(4), at(3), 2), Some(2), "its road leads south: only by the exit, as MegaMek");
    assert!(!b.has_bld(), "a table of roads makes no structures");
}

/// Orchestrator, 25 Dec: a road and a bridge beside it are one road only if both point at each other.
#[test]
fn a_road_and_a_deck_meet_by_their_exits() {
    use bot_sim::{bld6::DECK, bldmove6::surface, equipment_switches::STRUCTURES, terrain6::along_road};
    let meets = |road: &str, bridge: &str| {
        let b = board(EquipmentSwitches::of(ROADS | STRUCTURES), &[&format!("0304 0 \"{road}\""), &format!("0303 -1 \"{bridge};bridge_elev:1;bridge_cf:40\"")]);
        let (on, deck) = (b.site(at(4)), surface(b.site(at(3)), DECK));
        assert_eq!(along_road(on, deck), along_road(deck, on));
        along_road(on, deck)
    };
    assert!(meets("road:1:1", "bridge:1:8"));
    assert!(!meets("road:1:8", "bridge:1:8"), "the road leads away");
    assert!(!meets("road:1:1", "bridge:1:36"), "the deck leads elsewhere");
    assert!(meets("road:1:1", "bridge:1") && !meets("road:1:8", "bridge:1"), "a deck without exits: the road decides");
}

#[test]
fn without_the_switch_nothing_is_kept() {
    let b = board(OFF, &["0304 0 \"road:1:9;jungle:2\""]);
    assert!(!b.has_records() && b.structures_of().is_none() && !format!("{b:?}").contains("x6"));
}

#[test]
fn a_class_kept_by_the_old_reader_still_counts() {
    // ROADS without STRUCTURES: the building of 0.1.3 stays what it was.
    let menu = |on: EquipmentSwitches| north(&board(on, &["0304 0 \"road:1:1\"", "0303 0 \"building:1;bldg_elev:2;bldg_cf:15\""]), &unit()).map(|c| c.mp_spent);
    assert_eq!((menu(OFF), menu(ON)), (Some(2), Some(2)));
}

#[test]
fn the_menu_and_the_resolver_agree() {
    for (on, mp) in [(OFF, 3), (ON, 1)] {
        let mut b = board(on, &["0304 0 \"road:1:9\"", "0303 0 \"road:1:9;woods:2\""]);
        let mut u = [unit()];
        let mv = north(&b, &u[0]).unwrap();
        assert_eq!(mv.mp_spent, mp);
        let mut paid = 0;
        combat::apply_move_recorded(&mut b, &mut u, 0, mv, &mut Rng::new(1), &mut paid);
        assert_eq!((u[0].pos, u[0].prone, paid), (at(3), false, mp));
    }
}

#[test]
fn no_rubble_roll_along_a_road_that_leads_there() {
    // p.122 with p.53, as MegaMek; a roll of 2 would fail it.
    for (road, on, falls) in [("road:1:9", OFF, false), ("road:1:9", ON, false), ("road:1:36", OFF, false), ("road:1:36", ON, true)] {
        let mut b = board(on, &["0304 0 \"road:1:9\"", &format!("0303 0 \"{road};rubble:1\"")]);
        let mut u = [unit()];
        let mv = north(&b, &u[0]).unwrap();
        assert_eq!((move_paths::path_psrs(&b, &u[0], &mv), ground::count(&b, &u[0], &mv)), (u8::from(falls), u8::from(falls)), "{road}");
        combat::apply_move_recorded(&mut b, &mut u, 0, mv, &mut dice(&[2]), &mut 0);
        assert_eq!(u[0].prone, falls, "{road}");
    }
}

/// Only a table of exits makes a step ask the board: not the switch, and not jungle noted for the avalanche.
#[test]
fn a_step_asks_the_board_only_where_roads_have_exits() {
    use bot_sim::equipment_switches::AVALANCHE;
    assert!(!board(ON, &["0304 0 \"woods:1\""]).has_records() && board(ON, &["0304 0 \"road:1:9\""]).has_records());
    let b = board(EquipmentSwitches::of(AVALANCHE), &["0304 0 \"jungle:2\""]);
    assert!(b.is_jungle(at(4)) && !b.has_records());
}

/// pp.53, 224: from off the map onto a road that leads there only the base MP counts, as MegaMek prices it.
#[test]
fn a_walk_onto_a_road_through_woods() {
    let mp = |hex: &str| bot_sim::map_entry::entry_cost(&board(ON, &[&format!("0301 0 \"{hex}\"")]), &unit(), at(1));
    assert_eq!([mp("road:1:9;woods:1"), mp("road:1:8;woods:2"), mp("pavement:1;rough:1")], [Some(1); 3]);
    assert_eq!([mp("road:3:9;woods:1"), mp("woods:1")], [Some(2); 2], "a dirt road is no pavement");
}
