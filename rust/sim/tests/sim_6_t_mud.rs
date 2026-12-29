//! Mud and sand where v6 adds to main: the ways round them on a walk onto the map (switch `WALK_ON_PATHS`; Core pp.122, 124), and mud
//! under a building. The rule itself is main's (`ground_checks.rs`).
use bot_sim::bld6::{INSIDE, LIGHT};
use bot_sim::equipment_switches::{EquipmentSwitches, WALK_ON_PATHS};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::x6::Bld;
use bot_sim::{combat, move_paths};

fn unit(walk: u8, pos: Coord) -> Mech {
    let mut m = Mech::from_template(0, 0, 3);
    (m.tonnage, m.base_walk, m.piloting, m.active_jump_jets, m.has_tsm) = (55, walk, 5, 0, false);
    m.boosters = Default::default();
    (m.pos, m.facing) = (pos, 0);
    m.armor = [30; 11];
    m.armor[LOC_HD] = 9;
    m.max_armor = m.armor;
    m
}

fn menu(b: &Board, m: &Mech) -> Vec<MoveCandidate> {
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(b, &[*m], 0, s, &mut out));
    out
}

fn dice(want: &[u8]) -> Rng {
    (1..9_000_000).map(Rng::new).find(|r| {
        let mut r = *r;
        want.iter().all(|w| r.roll_2d6() == *w)
    }).expect("no such dice")
}

#[test]
fn a_walk_onto_the_map_offers_the_dry_way_too() {
    let mut more = 0;
    let mut rng = Rng::new(3);
    for _ in 0..20 {
        let mut b = Board::new_flat(7, 8);
        b.switches = EquipmentSwitches::NONE;
        for h in b.hexes.iter_mut() {
            (h.mud, h.sand, h.elevation) = (rng.d6() <= 2, rng.d6() == 1, i8::from(rng.d6() == 1));
        }
        let mut m = unit(4, Coord::new(3, 7));
        m.walk_on = 3;
        let plain = menu(&b, &m);
        b.switches = EquipmentSwitches::of(WALK_ON_PATHS);
        let all = menu(&b, &m);
        assert!(plain.iter().all(|c| all.contains(c)), "nothing is taken away");
        for c in all.iter().filter(|c| !plain.contains(c)) {
            more += 1;
            for p in plain.iter().filter(|p| (p.dest, p.facing, p.mode) == (c.dest, c.facing, c.mode)) {
                assert!(move_paths::path_cost(&b, &m, c) < move_paths::path_cost(&b, &m, p) || c.tmm() > p.tmm() || c.hexes_moved > p.hexes_moved, "{}", c.key());
            }
            let (mut b2, mut u) = (b.clone(), [m]);
            combat::apply_move(&mut b2, &mut u, 0, *c, &mut Rng::new(7));
            assert!(u[0].prone || u[0].pos == c.dest, "it walks as it reads: {}", c.key());
        }
    }
    assert!(more > 0);
}

#[test]
fn a_map_without_mud_or_sand_offers_what_it_did() {
    let mut b = Board::new_flat(7, 8);
    let mut m = unit(4, Coord::new(3, 7));
    m.walk_on = 3;
    b.switches = EquipmentSwitches::NONE;
    let plain = menu(&b, &m);
    b.switches = EquipmentSwitches::of(WALK_ON_PATHS);
    assert!(plain == menu(&b, &m));
}

#[test]
fn a_building_in_mud_does_not_spare_the_roll() {
    // Page 124 names no exception for buildings.
    let here = Coord::new(2, 5);
    let (mut b, mut m) = (Board::new_flat(7, 8), unit(2, here));
    b.get_mut(here).mud = true;
    *b.bld_mut(here) = Bld { class: LIGHT, levels: 2, ..Default::default() };
    m.x6_mut().stand = INSIDE;
    let mv = menu(&b, &m).into_iter().find(|c| (c.dest, c.facing, c.mode, c.mp_spent, c.end_prone) == (here, 3, MoveMode::Run, 3, false)).expect("about-face");
    assert_eq!(move_paths::path_psrs(&b, &m, &mv), 1);
    for (roll, falls) in [(3, true), (4, false)] {
        let (mut b, mut u) = (b.clone(), [m]);
        combat::apply_move(&mut b, &mut u, 0, mv, &mut dice(&[roll]));
        assert_eq!((u[0].prone, u[0].facing, u[0].x6().stand), (falls, 3, INSIDE));
    }
}
