// The evaluators borrow the position to change it and give it back.
use bot_sim::{bld6::{HEAVY, INSIDE, LIGHT}, hex::{Board, Coord}, mech::Mech, x6::Bld};
use move_planner::{evaluator, PublicState};

fn position(built: bool) -> PublicState {
    let mut board = Board::new_flat(10, 12);
    if built {
        for (x, y, class, levels) in [(3, 5, LIGHT, 2), (4, 5, LIGHT, 1), (6, 6, HEAVY, 1)] {
            *board.bld_mut(Coord::new(x, y)) = Bld { class, levels, ..Default::default() };
        }
    }
    let unit = |id: u8, team: u8, x: i16, y: i16, facing: u8, inside: bool| {
        let mut m = Mech::from_template(id, team, id % 4);
        (m.pos, m.facing, m.moved_this_turn) = (Coord::new(x, y), facing, true);
        if inside && built {
            m.x6_mut().stand = INSIDE;
        }
        m
    };
    let mechs = vec![unit(0, 0, 3, 5, 0, true), unit(1, 0, 5, 8, 0, false), unit(2, 1, 3, 3, 3, false), unit(3, 1, 6, 6, 3, true)];
    PublicState { board, mechs, order: vec![], focus: [None; 2] }
}

/// A switch for what a board may hold copies no plain position for the steps before the fire (WAVE2.md, decision 3).
#[test]
fn a_plain_position_has_no_steps_before_the_fire() {
    use bot_sim::equipment_switches::{EquipmentSwitches, ROADS, STRUCTURES, WALK_ON_PATHS};
    for built in [false, true] {
        let mut s = position(built);
        s.board.switches = EquipmentSwitches::of(STRUCTURES | ROADS | WALK_ON_PATHS);
        // The units inside have a record of their place.
        assert_eq!(s.before_fire(1).is_some(), built);
    }
}

#[test]
fn an_evaluation_leaves_the_position_as_it_was() {
    for built in [false, true] {
        let mut s = position(built);
        let hexes = s.board.hexes.as_ptr();
        let before = format!("{s:?}");
        for score in [evaluator::evaluate_after_moves, position_eval::evaluate_after_moves] {
            let v = score(&mut s, 0, 7, 32);
            assert_eq!(format!("{s:?}"), before);
            // The second time nothing of the first is left, in a cache or on the board.
            assert_eq!(score(&mut s, 0, 7, 32), v);
        }
        if !built {
            assert_eq!(s.board.hexes.as_ptr(), hexes, "a plain board is not copied");
        }
    }
}
