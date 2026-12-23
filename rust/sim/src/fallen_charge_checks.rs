// Tests of a charge whose attacker fell before the Physical Attack Phase (Core p.78): it stands and misses.
use super::*;
use crate::hex::Coord;
use crate::mech::{EngineType, MoveMode};

// Unit 0 charged unit 2 to its north and fell; unit 1 stands behind unit 2, unit 3 beside unit 1.
fn setup() -> (Board, Vec<Mech>) {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    let ms: Vec<Mech> = [(0, 6, 7, 0), (0, 6, 5, 3), (1, 6, 6, 0), (1, 7, 4, 4)].into_iter().enumerate().map(|(i, (team, x, y, facing))| {
        let mut m = Mech::new_empty(i as u8, team, 0, "Test", 55, 1000, false,
            EngineType::Standard, false, 5, 0, 10, [12; 11], [true; 2], [true; 2]);
        m.pos = Coord::new(x, y);
        m.facing = facing;
        m.moved_this_turn = true;
        m.move_mode = MoveMode::Run;
        m
    }).collect();
    (Board::new_flat(16, 16), ms)
}

fn order(ms: &mut [Mech], fell: bool) {
    crate::charge_dfa::live_charge_order(ms, 0, 2, false, 6);
    let o = ms[0].charge.as_mut().unwrap();
    o.seq = 1;
    o.forced_miss = fell;
    ms[0].prone = fell;
}

#[test]
fn a_fallen_chargers_charge_is_accepted_and_its_target_cannot_be_pushed() {
    let (board, mut ms) = setup();
    let push = |ms: &[Mech]| {
        let p = project_physical(&board, ms, 0, 0, &[]).unwrap();
        (push_to_hit_after(&board, ms, &p, 1, 2).is_some(), p.pool(&board, ms))
    };
    assert_eq!(push(&ms), (true, vec![0, 1]));
    order(&mut ms, true);
    ms[0].facing = 2; // the fall turned it
    assert_eq!(push(&ms), (false, vec![1]));
    // Its target may still attack; the view that the bots plan with keeps the charge.
    assert!(physical_turn_eligible(&board, &ms, 2));
    let view = attack_view(&ms).unwrap();
    check_settled_cd(&board, &view).unwrap();
    choose_physical_after(&board, &ms, &project_physical(&board, &ms, 0, 0, &[]).unwrap(), 1).unwrap();
}

#[test]
fn only_an_attacker_that_is_down_misses() {
    let (board, mut ms) = setup();
    order(&mut ms, true);
    ms[0].prone = false;
    assert_eq!(check_cd_state(&board, &ms), Err("invalid displacement order"));
    order(&mut ms, false);
    ms[0].prone = true;
    assert_eq!(check_settled_cd(&board, &ms), Err("unsettled movement displacement"));
    // The target of a charge that was not cancelled still has to stand.
    order(&mut ms, false);
    ms[2].prone = true;
    assert_eq!(check_settled_cd(&board, &ms), Err("unsettled movement displacement"));
}

#[test]
fn a_modelled_phase_after_a_fallen_charge_resolves_without_it() {
    let (board, mut ms) = setup();
    order(&mut ms, true);
    let before = ms[2].armor;
    let done = physical_continuation(&board, &mut ms, 0, &mut Rng::new(5)).unwrap();
    assert!(done.iter().all(|d| d.attacker_idx != 0));
    assert_eq!((ms[0].pos, before[1] >= ms[2].armor[1]), (Coord::new(6, 7), true));
}

#[test]
fn an_attacker_in_the_air_is_seen_at_its_height() {
    // Core p.79: the higher of both hexes, plus the target's height, plus its own.
    let (mut board, mut ms) = setup();
    ms[0].pos = Coord::new(6, 7);
    ms[3].pos = Coord::new(6, 13);
    let hill = Coord::new(6, 10);
    let seen = |board: &Board, ms: &[Mech]| crate::los::combat_los(board, &ms[3], &ms[0]);
    let mut dfa = ms.clone();
    crate::charge_dfa::live_charge_order(&mut dfa, 0, 2, true, 1);
    for (level, target_level, prone, ground, air) in [(1, 0, false, true, true), (2, 0, false, false, true), (3, 0, false, false, true),
                                                      (4, 0, false, false, false), (3, 0, true, false, false), (4, 1, false, false, true)] {
        board.get_mut(hill).elevation = level;
        board.get_mut(ms[2].pos).elevation = target_level;
        dfa[0].charge.as_mut().unwrap().target_prone = prone;
        assert_eq!((seen(&board, &ms).has_los, seen(&board, &dfa).has_los), (ground, air), "hill {level}, target on {target_level}, prone {prone}");
    }
    // Woods and water of the hex below do not cover it.
    board.get_mut(hill).elevation = 0;
    for (woods, water, modifier) in [(1, 0, 1), (0, 1, 1)] {
        board.get_mut(ms[0].pos).woods = woods;
        board.get_mut(ms[0].pos).water = water;
        assert_eq!((seen(&board, &ms).modifier, seen(&board, &dfa).modifier), (modifier, 0));
    }
}

#[test]
fn a_pilot_hurt_on_a_cancelled_dfas_landing_rolls_before_the_physical_phase() {
    let (board, base) = setup();
    let mut hurt = 0;
    for seed in 0..200 {
        let mut ms = base.clone();
        ms[0].pos = Coord::new(6, 7);
        ms[0].piloting = 7;
        ms[0].gyro_hits = 1;
        ms[0].move_mode = MoveMode::Jump;
        crate::charge_dfa::live_charge_order(&mut ms, 0, 2, true, 3);
        ms[0].charge.as_mut().unwrap().seq = 1;
        ms[2].alive = false; // destroyed before the Physical Attack Phase (Core p.80)
        combat::resolve_weapon_phase(&board, &mut ms, &[], &mut Rng::new(seed));
        assert_eq!(ms[0].pos, Coord::new(6, 6));
        hurt += usize::from(ms[0].pilot_hits > 0);
        check_boundary(&ms).unwrap();
    }
    assert!(hurt > 0, "no landing hurt the pilot");
}
