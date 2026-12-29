//! Structures read from the text of a `.board` file under `STRUCTURES` (Core pp.53, 130-131; rulings C12, C13, BLD-N4, BLD-N5).
use bot_sim::bld6::{BRIDGE, CASTLE_BRIAN, CIVILIAN, HARDENED, HEAVY, LIGHT, MEDIUM, STANDARD, WALL};
use bot_sim::equipment_switches::{EquipmentSwitches, STRUCTURES};
use bot_sim::hex::{Board, Coord};
use bot_sim::x6::Bld;

fn read(on: EquipmentSwitches, hexes: &[&str]) -> Result<Board, String> {
    let mut text = "size 5 8\n".to_string();
    hexes.iter().for_each(|h| text.push_str(&format!("hex {h} \"\"\n")));
    Board::from_megamek_board_str_under(&(text + "end\n"), on)
}

fn board(hexes: &[&str]) -> Result<Board, String> {
    read(EquipmentSwitches::of(STRUCTURES), hexes)
}

/// Hex 03rr.
fn at(row: i16) -> Coord {
    Coord::new(2, row - 1)
}

/// What stands in 0302 with this terrain, at Level 0.
fn one(terrain: &str) -> Result<Bld, String> {
    board(&[&format!("0302 0 \"{terrain}\"")]).map(|b| b.bld(at(2)))
}

#[test]
fn classes_and_markers() {
    // p.131 (tables.md, Buildings Table), ruling C12: types 1 to 4, the marker for the two classes MegaMek's types do not have.
    for (kind, class) in [(1, LIGHT), (2, MEDIUM), (3, HEAVY), (4, HARDENED)] {
        for (marker, want) in [("", class), (";bldg_core_class:0", class), (";bldg_core_class:1", CIVILIAN), (";bldg_core_class:2", CASTLE_BRIAN)] {
            let b = one(&format!("building:{kind};bldg_elev:3;bldg_cf:40{marker}"));
            assert_eq!(b, Ok(Bld { class: want, kind: STANDARD, levels: 3, ..Default::default() }), "type {kind}{marker}");
        }
    }
    for bad in ["building:0;bldg_elev:3", "building:6;bldg_elev:3", "building:1;bldg_elev:3;bldg_core_class:3", "building:1", "building:1;bldg_elev:0",
        "building:1;bldg_elev:3;water:1", "fuel_tank:1;fuel_tank_elev:1"] {
        assert!(one(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_wall_by_its_factor() {
    // p.131 (rules.md:3374) gives a wall a class, a board file none: ruling C13.
    for (factor, class) in [(1, LIGHT), (15, LIGHT), (16, MEDIUM), (40, MEDIUM), (41, HEAVY), (90, HEAVY), (91, HARDENED), (150, HARDENED)] {
        let b = one(&format!("building:5;bldg_elev:2;bldg_cf:{factor}"));
        assert_eq!(b, Ok(Bld { class, kind: WALL, levels: 2, ..Default::default() }), "factor {factor}");
    }
    assert!(one("building:5;bldg_elev:2").is_err(), "no factor");
}

#[test]
fn hangars_fortresses_and_gun_emplacements() {
    // BLD-N5 (owner, 22 Dec): the Core building of their type; p.131 (rules.md:3370): "Turret hexes are treated as Wall hexes".
    for (shape, kind) in [(0, STANDARD), (1, STANDARD), (2, STANDARD), (3, WALL)] {
        let b = one(&format!("building:3;bldg_elev:2;bldg_cf:90;bldg_class:{shape}"));
        assert_eq!(b, Ok(Bld { class: HEAVY, kind, levels: 2, ..Default::default() }), "shape {shape}");
    }
    assert_eq!(one("building:3;bldg_elev:1;bldg_class:3;bldg_core_class:1").map(|b| (b.class, b.kind)), Ok((CIVILIAN, WALL)));
    assert!(one("building:3;bldg_elev:2;bldg_class:4").is_err());
}

#[test]
fn a_bridge_and_its_type() {
    // p.53 (rules.md:800): "If the bridge type is not defined, assume it is a medium bridge". BLD-N4: so do the two hexes of type 5.
    for (kind, class) in [(0, MEDIUM), (1, LIGHT), (2, MEDIUM), (3, HEAVY), (4, HARDENED), (5, MEDIUM), (9, MEDIUM)] {
        let b = one(&format!("bridge:{kind}:9;bridge_elev:2;bridge_cf:40"));
        assert_eq!(b, Ok(Bld { class, kind: BRIDGE, deck: 2, exits: 9, ..Default::default() }), "type {kind}");
    }
    // p.53 (:798): over water or lower ground; flush with dry ground it is a road.
    let b = board(&["0302 0 \"bridge:2:9;bridge_elev:0\"", "0304 0 \"water:1;bridge:2:9;bridge_elev:0\""]).unwrap();
    assert_eq!((b.bld(at(2)).class, b.get(at(2)).road, b.bld(at(4)).class, b.spans().len()), (0, true, MEDIUM, 1));
    assert!(one("bridge:2:9").is_err(), "no level");
    assert!(one("bridge:2:9;bridge_elev:1;building:1;bldg_elev:1").is_err());
}

#[test]
fn hexes_that_lead_into_each_other_are_one_bridge() {
    // p.131 (rules.md:3358): each hex counts by itself, more than half of them take the rest along.
    let spans = |exits: [&str; 3]| {
        let hexes: Vec<String> = exits.iter().zip(2..).map(|(e, row)| format!("03{row:02} -1 \"bridge:2{e};bridge_elev:1\"")).collect();
        let b = board(&hexes.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
        for (s, span) in b.spans().iter().enumerate() {
            assert!(span.destroyed.is_empty() && span.original.iter().all(|&c| usize::from(b.bld(c).span) == s));
        }
        b.spans().iter().map(|s| s.original.clone()).collect::<Vec<_>>()
    };
    // Exits: 1 north, 8 south.
    assert_eq!(spans([":8", ":9", ":1"]), [vec![at(2), at(3), at(4)]]);
    assert_eq!(spans(["", "", ""]), [vec![at(2), at(3), at(4)]], "without exits: every bridge beside it");
    assert_eq!(spans([":8", ":1", ":8"]), [vec![at(2), at(3)], vec![at(4)]], "0303 and 0304 lead away from each other");
    assert_eq!(spans([":8", ":36", ":1"]), [vec![at(2), at(3), at(4)]], "one of two is enough");
}

#[test]
fn without_the_switch_nothing_is_read() {
    for terrain in ["building:9;bldg_elev:3", "bridge:5:9;bridge_elev:2"] {
        let b = read(EquipmentSwitches::NONE, &[&format!("0302 0 \"{terrain}\"")]).unwrap();
        assert!(!b.has_bld() && b.structures_of().is_none(), "{terrain}");
    }
}

/// What `bldwire6::rows` writes reads back: on a board wider than 255 hexes, and in the middle of a forced entry (`doomed` 2).
#[test]
fn the_rows_of_a_board_read_back() {
    use bot_sim::bldwire6::{read, rows};
    let plain = || {
        let mut b = Board::new_flat(300, 3);
        b.switches = EquipmentSwitches::of(STRUCTURES);
        b
    };
    let mut b = plain();
    for doomed in 0..3 {
        *b.bld_mut(Coord::new(297 + i16::from(doomed), 1)) = Bld { class: HEAVY, kind: STANDARD, levels: 2, doomed, ..Default::default() };
    }
    let mut back = plain();
    rows(&b).iter().for_each(|r| read(r, &mut back).unwrap());
    assert!(rows(&b).len() == 3 && back.structures_of() == b.structures_of());
    for bad in ["300 1 4 0 2 0 0 0 0", "-1 1 4 0 2 0 0 0 0", "9 1 4 0 2 0 0 3 0", "9 1 4 0 2 0 0 0", "9"] {
        assert!(read(&format!("BLD\t1\t{bad}"), &mut plain()).is_err(), "{bad}");
    }
}
