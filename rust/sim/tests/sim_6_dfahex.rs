//! DFA_MISS_HEX: the hex a death from above displaces its target into, Core p.80. The switch is off in play.
use bot_sim::combat;
use bot_sim::dfahex6::{self, Pick};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::equipment_switches::{EquipmentSwitches, DFA_MISS_HEX};
use bot_sim::movement;

const ON: EquipmentSwitches = EquipmentSwitches::of(DFA_MISS_HEX);
const T: Coord = Coord { x: 8, y: 8 };

fn board(switches: EquipmentSwitches) -> Board {
    let mut b = Board::new_flat(17, 17);
    b.switches = switches;
    b
}

fn unit(id: u8, team: u8, at: Coord, facing: u8) -> Mech {
    let mut m = Mech::new_empty(id, team, 255, "Test", 50, 1000, false, EngineType::Standard, false, 4, 4, 10, [30; 11], [true; 2], [true; 2]);
    (m.pos, m.facing) = (at, facing);
    m
}

/// Unit 0 is in the air south of unit 1 for a death from above northward.
fn in_the_air() -> Vec<Mech> {
    let mut b = Board::new_flat(17, 17);
    let mut mechs = vec![unit(0, 0, T.neighbor(3).neighbor(3), 0), unit(1, 1, T, 3)];
    mechs[1].moved_this_turn = true;
    let mut menu = vec![];
    movement::with_scratch(|s| movement::enumerate_moves(&b, &mechs, 0, s, &mut menu));
    let dfa = menu.into_iter().find(|c| c.run_path.attack() == Some((2, 1)) && c.dest == T.neighbor(3)).unwrap();
    combat::apply_move(&mut b, &mut mechs, 0, dfa, &mut Rng::new(1));
    assert!(mechs[0].charge.is_some_and(|o| o.dfa));
    mechs
}

/// The Physical Attack Phase with these first dice, and the choices made in it.
fn phase(b: &Board, mechs: &mut Vec<Mech>, faces: &[u8], told: Option<Vec<Pick>>) -> Vec<Pick> {
    let mut rng = (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        faces.iter().all(|&f| r.d6() == f)
    }).unwrap();
    let mut board = b.clone();
    dfahex6::play(told, [None; 2], || combat::resolve_physical_phase(&mut board, mechs, &[], &mut rng)).1
}

#[test]
fn every_open_hex_is_offered() {
    let mut b = board(ON);
    b.get_mut(T.neighbor(1)).elevation = 3;
    b.get_mut(T.neighbor(2)).elevation = 2;
    let mut mechs = in_the_air();
    mechs.push(unit(2, 1, T.neighbor(4), 0));
    assert_eq!(dfahex6::options(&b, &mechs, 1, 0), [0, 5, 2, 4, 3], "not three levels up; an occupied hex is open");
    mechs[1].pos = Coord { x: 8, y: 0 };
    assert!(dfahex6::options(&b, &mechs, 1, 0).iter().all(|&d| b.in_bounds(mechs[1].pos.neighbor(d))));
}

#[test]
fn a_miss_leaves_the_hex_to_the_target() {
    let mut b = board(ON);
    b.get_mut(T.neighbor(4)).woods = 2;
    let mut mechs = in_the_air();
    let made = phase(&b, &mut mechs, &[1, 1], None);
    assert_eq!(made, [(1, 4)], "into cover");
    assert_eq!((mechs[0].pos, mechs[0].prone, mechs[1].pos), (T, true, T.neighbor(4)));
    assert_eq!(dfahex6::line(7, made[0]), "DH 7 1 4");

    let mut again = in_the_air();
    let told = dfahex6::recorded("R 7\nDH 7 1 2\nDH 8 1 0\n", 7);
    assert_eq!(phase(&b, &mut again, &[1, 1], Some(told)), [(1, 2)]);
    assert_eq!(again[1].pos, T.neighbor(2), "a replay does not choose again");

    b.switches = EquipmentSwitches::NONE;
    let mut mechs = in_the_air();
    assert!(phase(&b, &mut mechs, &[1, 1], None).is_empty());
    assert_eq!(mechs[1].pos, T.neighbor(0), "off: the automatic hex");
}

#[test]
fn a_deep_drop_is_avoided() {
    let mut b = board(ON);
    for d in [0, 1, 5] {
        b.get_mut(T.neighbor(d)).elevation = -2;
    }
    let mechs = in_the_air();
    let open = dfahex6::options(&b, &mechs, 1, 0);
    assert!(open.contains(&0));
    assert!(!matches!(dfahex6::best(&b, &mechs, 1, &open, 0), 0 | 1 | 5));
}

#[test]
fn after_a_hit_only_equally_near_hexes() {
    let mut b = board(ON);
    b.get_mut(T.neighbor(0)).elevation = 3;
    b.get_mut(T.neighbor(5)).woods = 2;
    for (switches, to, made) in [(ON, 5, 1), (EquipmentSwitches::NONE, 1, 0)] {
        b.switches = switches;
        let mut mechs = in_the_air();
        assert_eq!(phase(&b, &mut mechs, &[6, 6], None).len(), made);
        assert_eq!(mechs[1].pos, T.neighbor(to));
    }
    // Straight on is open: no choice.
    b.get_mut(T.neighbor(0)).elevation = 0;
    b.switches = ON;
    let mut mechs = in_the_air();
    assert!(phase(&b, &mut mechs, &[6, 6], None).is_empty());
    assert_eq!(mechs[1].pos, T.neighbor(0));
}
