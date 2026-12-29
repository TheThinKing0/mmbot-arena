//! XXL engine, also with improved jump jets, triple-strength myomer, heavy-duty gyro (Core pp.45, 90, 98, 102, 204-205).
use bot_sim::build6::{self, movement_heat};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::MoveMode::{Jump, Run, Stationary, Walk};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::{charge_dfa, combat, move_rules};

/// A Jenner (35 tons, walking 7, jumping 5) with this engine and these jets.
fn unit(xxl: bool, improved: bool) -> Mech {
    let mut m = Mech::from_template(0, 0, 1);
    if xxl {
        m.engine_type = EngineType::XXL;
    }
    m.improved_jets = improved;
    m.num_ammo = 0;
    m
}

fn menu(board: &Board, ms: &[Mech]) -> Vec<MoveCandidate> {
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(board, ms, 0, s, &mut out));
    out
}

fn pair(m: Mech) -> Vec<Mech> {
    let mut ms = vec![m, Mech::from_template(1, 1, 1)];
    (ms[0].pos, ms[0].facing) = (Coord::new(8, 14), 0);
    (ms[1].pos, ms[1].facing) = (Coord::new(8, 2), 3);
    ms
}

/// Target numbers of the piloting rolls unit 0 makes in `f`.
fn rolls(f: impl FnOnce()) -> Vec<i32> {
    move_rules::roll_log_start();
    f();
    move_rules::roll_log_take().into_iter().filter(|r| r.0 == b'P' && r.1 == 0).map(|r| r.2).collect()
}

/// Dice that pass the first `n` rolls of two dice.
fn lucky(n: usize) -> Rng {
    (1..500_000).map(Rng::new).find(|r| {
        let mut r = *r;
        (0..n).all(|_| r.roll_2d6() >= 10)
    }).unwrap()
}

#[test]
fn heat_of_a_move() {
    let table = |m: &Mech, jumps: &[u8]| jumps.iter().map(|&h| movement_heat(m, Jump, h)).collect::<Vec<_>>();
    let plain = unit(false, false);
    assert_eq!([Stationary, Walk, Run].map(|x| movement_heat(&plain, x, 1)), [0, 1, 2]);
    assert_eq!(table(&plain, &[0, 1, 3, 4, 8]), [3, 3, 3, 4, 8]);
    let xxl = unit(true, false);
    assert_eq!([Stationary, Walk, Run].map(|x| movement_heat(&xxl, x, 1)), [2, 4, 6]);
    assert_eq!(table(&xxl, &[0, 3, 4]), [6, 6, 8]);
    assert_eq!(table(&unit(false, true), &[1, 6, 7, 10]), [3, 3, 4, 5]);
    assert_eq!(table(&unit(true, true), &[1, 3, 5, 8]), [3, 3, 5, 8]);
}

#[test]
fn the_menu_and_the_heat_phase_agree() {
    for (xxl, improved) in [(true, false), (false, true), (true, true)] {
        let mut board = Board::new_flat(17, 17);
        let mut ms = pair(unit(xxl, improved));
        ms[1].moved_this_turn = true;
        ms[1].pos = Coord::new(8, 11);
        let all = menu(&board, &ms);
        assert!(all.iter().any(|c| c.run_path.attack().is_some_and(|a| a.0 == charge_dfa::DFA)));
        for c in &all {
            assert_eq!(c.heat, movement_heat(&ms[0], c.mode, c.hexes_moved), "{c:?}");
        }
        ms[1].pos = Coord::new(8, 2);
        for mode in [Stationary, Walk, Run, Jump] {
            let mv = *menu(&board, &ms).iter().find(|c| c.mode == mode && !c.end_prone).unwrap();
            let mut now = ms.clone();
            combat::apply_move(&mut board, &mut now, 0, mv, &mut lucky(4));
            now[0].heat = 20;
            combat::resolve_end_phase(&board, &mut now, &mut Rng::new(1));
            assert_eq!(now[0].heat, 20 - 10 + i16::from(mv.heat), "{mode:?}");
        }
    }
    // Reading E6-R1: an XXL engine heats a 'Mech that gets no move.
    let mut m = [unit(true, false)];
    (m[0].shutdown, m[0].heat) = (true, 20);
    combat::resolve_end_phase(&Board::new_flat(8, 8), &mut m, &mut Rng::new(1));
    assert_eq!(m[0].heat, 12);
}

#[test]
fn an_improved_jet_has_two_slots() {
    let mut m = unit(false, true);
    m.crits.iter_mut().flatten().filter(|s| **s == CritSlot::JumpJet).for_each(|s| *s = CritSlot::Inert);
    // A biped's leg has two free slots: one improved jet.
    m.active_jump_jets = 1;
    m.add_jump_jets(LOC_RL, 2);
    let mut board = Board::new_flat(17, 17);
    let mut ms = pair(m);
    board.get_mut(ms[0].pos).water = 1;
    assert!(!menu(&board, &ms).iter().any(|c| c.mode == Jump), "the jet is under water (Core p.50)");
    let mut one = ms[0];
    one.active_jump_jets = 2;
    combat::destroy_location(&mut one, LOC_RL);
    assert_eq!(one.active_jump_jets, 1, "one jet, not two");
}

#[test]
fn myomer() {
    let mut m = unit(false, false);
    m.has_tsm = true;
    for (heat, walk, run) in [(8, 6, 9), (9, 8, 12), (10, 7, 11)] {
        m.heat = heat;
        assert_eq!((m.effective_walk_mp(), m.effective_run_mp(), m.effective_jump_mp()), (walk, run, 5), "heat {heat}");
    }
    m.tonnage = 55;
    m.heat = 9;
    (m.arm_has_lower[1], m.arm_has_hand[1]) = (true, true);
    assert_eq!((m.punch_damage(1), m.kick_damage()), (12, 22));
    m.arm_upper_hit[1] = true;
    assert_eq!(m.punch_damage(1), 6);
    combat::destroy_location(&mut m, LOC_LL);
    assert_eq!((m.effective_walk_mp(), m.effective_run_mp()), (2, 3), "E6-R6");
    m.has_tsm = false;
    assert_eq!(m.effective_walk_mp(), 0);
}

#[test]
fn heavy_duty_gyro_modifiers() {
    let mut m = unit(false, false);
    m.x6_mut().gyro_kind = 1;
    for hits in 0..=4u8 {
        m.gyro_hits = hits;
        assert_eq!(m.psr_damage_mod(), i32::from(hits));
        assert!(!m.gyro_forces_running_psr());
        assert_eq!(m.has_destroyed_gyro(), hits == 4, "E6-R7");
        if hits > 0 {
            assert_eq!(m.psr_damage_mod() + m.gyro_landing_mod(), 2);
        }
    }
    m.x6_mut().gyro_kind = 0;
    m.gyro_hits = 1;
    assert!(m.gyro_forces_running_psr() && m.psr_damage_mod() == 2 && m.gyro_landing_mod() == 0);
}

#[test]
fn heavy_duty_gyro_rolls() {
    for hits in 1..=3 {
        let mut board = Board::new_flat(17, 17);
        let mut m = unit(false, false);
        m.x6_mut().gyro_kind = 1;
        m.gyro_hits = hits;
        let ms = pair(m);
        let p = i32::from(m.piloting);
        let all = menu(&board, &ms);
        let run = *all.iter().find(|c| c.mode == Run && !c.end_prone).unwrap();
        assert!(rolls(|| combat::apply_move(&mut board, &mut ms.clone(), 0, run, &mut lucky(3))).is_empty());
        let jump = *all.iter().find(|c| c.mode == Jump && c.hexes_moved == 3).unwrap();
        assert_eq!(rolls(|| combat::apply_move(&mut board, &mut ms.clone(), 0, jump, &mut lucky(3))), [p + 2]);
        board.get_mut(jump.dest).water = 1;
        let wet = *menu(&board, &ms).iter().find(|c| c.mode == Jump && c.dest == jump.dest && c.facing == jump.facing).unwrap();
        assert_eq!(rolls(|| combat::apply_move(&mut board, &mut ms.clone(), 0, wet, &mut lucky(3))), [p + 2, p + i32::from(hits)], "E6-R4");
    }
}

#[test]
fn bots_value_the_heat_that_keeps_myomer_active() {
    let mut m = unit(false, false);
    assert_eq!(build6::myomer_gain(&m, 5, 4, 3), 0.0);
    m.has_tsm = true;
    assert!(build6::myomer_gain(&m, 5, 4, 3) > 0.0);
    assert_eq!(build6::myomer_gain(&m, 5, 3, 3), 0.0);
    assert_eq!(build6::myomer_gain(&m, 9, 3, 3), 0.0);
    assert!(build6::myomer_gain(&m, 5, 4, 3) > build6::myomer_gain(&m, 5, 4, 30), "near an enemy it also doubles the kick");
}

#[test]
fn a_flooded_or_lost_leg_takes_whole_improved_jets() {
    let mut m = unit(false, true);
    m.crits.iter_mut().flatten().filter(|s| **s == CritSlot::JumpJet).for_each(|s| *s = CritSlot::Inert);
    m.active_jump_jets = 3;
    m.add_jump_jets(LOC_RL, 2);
    m.pos = Coord::new(4, 4);
    let mut lost = m;
    combat::destroy_location(&mut lost, LOC_RL);
    assert_eq!(lost.active_jump_jets, 2, "two slots are one jet");
    let mut board = Board::new_flat(8, 8);
    board.get_mut(m.pos).water = 1;
    m.armor[LOC_RL] = 1;
    combat::apply_damage(&board, &mut m, LOC_RL, false, 1, false, false, true, &mut Rng::new(1));
    assert!(m.leg_flooded(LOC_RL));
    assert_eq!(m.active_jump_jets, 2);
}
