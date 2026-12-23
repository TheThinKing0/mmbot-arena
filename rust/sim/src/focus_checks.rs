// Tests of focus_or_next.
use super::*;

fn unit(id: u8, team: u8, x: i16, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "Test", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [12; 11],
        [true; 2], [true; 2]);
    m.pos = Coord::new(x, y);
    m
}

#[test]
fn the_focus_moves_on_only_when_its_target_is_destroyed() {
    let board = Board::new_flat(16, 17);
    let mut mechs = vec![unit(0, 0, 8, 14), unit(1, 0, 6, 14), unit(2, 1, 8, 10), unit(3, 1, 8, 2), unit(4, 1, 2, 2)];
    for i in 2..5 {
        assert_eq!(focus_or_next(&board, &mechs, 0, Some(i)), Some(i));
    }
    for held in [2, 3, 4] {
        mechs[held].alive = false;
        let next = focus_or_next(&board, &mechs, 0, Some(held));
        assert_eq!(next, select_lance_focus_target_los(&board, &mechs, 0));
        assert!(next.is_some_and(|i| i != held && mechs[i].alive && mechs[i].team == 1));
        mechs[held].alive = true;
    }
    for m in &mut mechs[2..] {
        m.alive = false;
    }
    assert_eq!(focus_or_next(&board, &mechs, 0, Some(2)), None);
}
