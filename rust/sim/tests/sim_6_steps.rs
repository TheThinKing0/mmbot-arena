//! Steps between the phases, and what the bots do with new equipment: legal without a name from outside, and nothing for
//! units of release 0.1.3.
use bot_sim::combat::is_under_enemy_ecm;
use bot_sim::equipment_switches::EquipmentSwitches;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{self, Question, Shared, Step};
use bot_sim::{bot, ecm6, fire6};

const STEPS: [Step; 6] = [Step::Start, Step::Movement, Step::Ranged, Step::Physical, Step::Heat, Step::End];

fn unit(id: u8, team: u8, y: i16, weapons: &[WeaponType]) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "steps", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [30; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(4, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 2;
    for &w in weapons {
        m.add_weapon(w, LOC_RT, false).unwrap();
        if w.spec().uses_ammo {
            m.add_ammo(w, LOC_LT, 1);
        }
    }
    m
}

fn four() -> Vec<Mech> {
    let lasers = [WeaponType::MediumLaser; 2];
    vec![unit(0, 0, 12, &lasers), unit(1, 0, 14, &lasers), unit(2, 1, 4, &lasers), unit(3, 1, 2, &lasers)]
}

#[test]
fn sides_alternate_from_the_loser() {
    let mut ms = four();
    assert_eq!(steps6::choice_order(&ms, 1, |_| true), [2, 0, 3, 1]);
    assert_eq!(steps6::choice_order(&ms, 0, |m| m.id != 0), [1, 2, 3]);
    ms[2].pilot_unconscious = true;
    ms[3].alive = false;
    assert_eq!(steps6::choice_order(&ms, 1, |_| true), [0, 1]);
}

#[test]
fn an_answer_is_what_is_read_back() {
    let mut m = four().remove(0);
    {
        let mut x = m.x6_mut();
        (x.shield_size, x.shield_da, x.shield_dc) = ([1, 0], [3, 0], [11, 25]);
        x.cool_pods = 1;
    }
    m.push_crit(LOC_LT, CritSlot::CoolantPod);
    for q in [Question::System(SYS_ECM), Question::Weapon(1), Question::Sinks, Question::Charge(0), Question::Shield, Question::HeatOrder, Question::Guidance(0)] {
        let options = q.options(&m);
        assert!(options.len() > 1 && options.contains(&q.get(&m)), "{q:?} {options:?}");
        for v in options {
            q.set(&mut m, v);
            assert_eq!(q.get(&m), v, "{q:?}");
        }
    }
}

#[test]
fn units_of_the_release_are_asked_nothing() {
    let (board, mut ms) = (Board::new_flat(10, 20), four());
    let (before, mut rng) = (ms.clone(), Rng::new(1));
    for step in STEPS {
        assert!(steps6::questions(step, EquipmentSwitches::NONE, &ms[0]).is_empty());
        steps6::run(step, &board, &mut ms, 0, &mut Shared);
    }
    steps6::after_movement(&board, &mut ms, 0, &mut Shared, &mut rng);
    assert!(ms == before && ms.iter().all(Mech::x6_empty));
}

/// The planners asked for the attacker's hex and the target's; `ecm6::pair` answers both.
#[test]
fn one_question_for_ecm_answers_as_two_did() {
    let board = Board::new_flat(10, 20);
    for suite in 0..4 {
        for shift in 0..8 {
            let mut ms = four();
            ms[suite].has_ecm = true;
            let mut moved = ms[0];
            moved.pos = Coord::new(4, 12 - shift);
            for (a, t) in [(&moved, &ms[2]), (&ms[2], &moved), (&ms[1], &ms[3])] {
                let both = is_under_enemy_ecm(&board, &ms, a.team, a.pos) || is_under_enemy_ecm(&board, &ms, a.team, t.pos);
                assert_eq!(ecm6::pair(&board, &ms, a, t).any(), both, "suite {suite}, {shift} hexes");
            }
        }
    }
}

#[test]
fn a_rotary_autocannon_fires_at_a_named_rate() {
    let board = Board::new_flat(10, 20);
    let mut ms = vec![unit(0, 0, 8, &[WeaponType::RAC5, WeaponType::MediumLaser]), unit(1, 1, 4, &[WeaponType::MediumLaser])];
    for rounds in [20, 3, 1] {
        ms[0].ammo[0].shots = rounds;
        let d = bot::choose_weapon_declaration(&board, &ms, 0);
        assert!(d.weapon_mask & 1 == 1 && (1..=6).contains(&d.x6().shots[0]) && u16::from(d.x6().shots[0]) <= rounds, "{d:?}");
        assert_eq!(fire6::check_with(&ms[0], &d, &[]), Ok(()));
        assert_eq!(d.x6().shots[1], 0);
    }
    // A burst is not aimed.
    ms[0].ammo[0].shots = 20;
    ms[1].shutdown = true;
    let d = bot::choose_weapon_declaration(&board, &ms, 0);
    assert_eq!(fire6::check_with(&ms[0], &d, &[]), Ok(()));
    assert_eq!(d.aim[0], bot_sim::combat::AIM_NONE);
}

/// The functions that every loop calls: for units of the release no die, no change.
#[test]
fn a_round_of_the_release_has_no_steps() {
    let (mut board, mut ms) = (Board::new_flat(10, 20), four());
    let (before, mut rng) = (ms.clone(), Rng::new(7));
    assert!(steps6::idle(&board, &ms));
    steps6::before_movement(true, &board, &mut ms, 0, &mut Shared);
    steps6::before_fire(&mut board, &mut ms, 0, &mut Shared, &mut rng);
    steps6::before_physical(&board, &mut ms, 0, &mut Shared);
    steps6::before_heat(&board, &mut ms, 0, &mut Shared);
    assert!(ms == before && steps6::answers(Step::End, &board, &ms, 0, 0, &mut Shared).is_empty());
    assert_eq!(rng.next_u64(), Rng::new(7).next_u64());
    // The end of the round is main's.
    let mut main = ms.clone();
    let (mut a, mut b) = (Rng::new(9), Rng::new(9));
    steps6::end_round(&mut board, &mut ms, 1, &mut Shared, &mut a);
    bot_sim::combat::resolve_end_phase(&board, &mut main, &mut b);
    assert!(ms == main && a.next_u64() == b.next_u64());
}

/// The roll for 20 points of damage stands at the end of the Movement Phase (Core p.110), on every board, and once.
#[test]
fn the_movement_phase_ends_before_the_fire() {
    for built in [false, true] {
        let (mut board, mut ms) = (Board::new_flat(10, 20), four());
        if built {
            *board.bld_mut(bot_sim::hex::Coord::new(9, 19)) = bot_sim::x6::Bld { class: bot_sim::bld6::LIGHT, levels: 1, ..Default::default() };
        }
        // No roll of two dice saves this pilot.
        (ms[0].damage_taken_this_phase, ms[0].piloting) = (20, 13);
        ms.iter_mut().skip(1).for_each(|m| m.moved_this_turn = true);
        let mut menu = vec![];
        bot_sim::movement::with_scratch(|s| bot_sim::movement::enumerate_moves(&board, &ms, 0, s, &mut menu));
        let stay = *menu.iter().find(|c| c.mode == MoveMode::Stationary).unwrap();
        let mut rng = Rng::new(3);
        bot_sim::combat::apply_move(&mut board, &mut ms, 0, stay, &mut rng);
        assert_eq!(ms.iter().map(|m| m.prone).collect::<Vec<_>>(), [true, false, false, false]);
        let before = (ms.clone(), rng);
        assert!(steps6::idle(&board, &ms));
        steps6::before_fire(&mut board, &mut ms, 0, &mut Shared, &mut rng);
        assert!(ms == before.0 && rng.next_u64() == { before.1 }.next_u64());
    }
}

/// A switch that says what a board may hold leaves the board as it was: no step, no question, no die. A structure changes nothing in that.
#[test]
fn a_switch_of_the_board_leaves_the_board_idle() {
    use bot_sim::equipment_switches::{AVALANCHE, ROADS, STRUCTURES, WALK_ON_PATHS};
    let on = EquipmentSwitches::of(STRUCTURES | ROADS | WALK_ON_PATHS);
    let (mut board, mut ms) = (Board::new_flat(10, 20), four());
    board.switches = on;
    assert!(steps6::idle(&board, &ms) && !board.has_records());
    assert!(STEPS.iter().all(|&s| ms.iter().all(|m| steps6::questions(s, on, m).is_empty())));
    let (before, mut rng) = (ms.clone(), Rng::new(7));
    steps6::before_movement(true, &board, &mut ms, 0, &mut Shared);
    steps6::before_fire(&mut board, &mut ms, 0, &mut Shared, &mut rng);
    steps6::before_physical(&board, &mut ms, 0, &mut Shared);
    steps6::before_heat(&board, &mut ms, 0, &mut Shared);
    assert!(ms == before && rng.next_u64() == Rng::new(7).next_u64());
    // New equipment is still asked.
    assert!(!steps6::idle(&board, &hidden()) && !steps6::questions(Step::End, on, &hidden()[0]).is_empty());
    let mut slope = board.clone();
    slope.switches = EquipmentSwitches::of(AVALANCHE);
    assert!(!steps6::idle(&slope, &ms), "no cheap test says that nothing can slide");
    *board.bld_mut(Coord::new(9, 19)) = bot_sim::x6::Bld { class: bot_sim::bld6::LIGHT, levels: 1, ..Default::default() };
    assert!(steps6::idle(&board, &ms) && board.has_records());
}

/// A unit with Null-Signature, cool and under long-range fire.
fn hidden() -> Vec<Mech> {
    let mut ms = vec![unit(0, 0, 17, &[WeaponType::MediumLaser]), unit(1, 1, 2, &[WeaponType::ERLargeLaser; 4])];
    ms[0].active_heat_sinks = 20;
    ms[0].x6_mut().sys_fitted = SYS_NULL;
    ms
}

#[test]
fn systems_come_on_in_the_first_round_and_at_the_end_of_each() {
    let mut board = Board::new_flat(10, 20);
    let mut ms = hidden();
    steps6::before_movement(false, &board, &mut ms, 0, &mut Shared);
    assert_eq!(bot_sim::stealth6::active(&ms[0]), 0, "not before the End Phase");
    let mut late = ms.clone();
    steps6::before_movement(true, &board, &mut ms, 0, &mut Shared);
    assert_eq!(bot_sim::stealth6::active(&ms[0]), SYS_NULL);
    assert_eq!(steps6::answers(Step::End, &board, &late, 0, 0, &mut Shared), [(0, Question::System(SYS_NULL), 1)]);
    assert!(steps6::answers(Step::End, &board, &late, 0, 1, &mut Shared).is_empty(), "the other side has no such system");
    steps6::end_round(&mut board, &mut late, 0, &mut Shared, &mut Rng::new(1));
    assert_eq!(bot_sim::stealth6::active(&late[0]), SYS_NULL);
    // No End step when the game is over.
    let mut won = hidden();
    won[1].alive = false;
    struct Never;
    impl steps6::Policy for Never {
        fn answer(&mut self, step: Step, _: &Board, _: &[Mech], _: usize, _: Question, _: &[u8]) -> usize {
            panic!("asked at {step:?}")
        }
    }
    steps6::end_round(&mut board, &mut won, 0, &mut Never, &mut Rng::new(1));
}

#[test]
fn an_answer_that_is_no_option_changes_nothing() {
    struct Wrong;
    impl steps6::Policy for Wrong {
        fn answer(&mut self, _: Step, _: &Board, _: &[Mech], _: usize, _: Question, options: &[u8]) -> usize {
            options.len() + 3
        }
    }
    let board = Board::new_flat(10, 20);
    let mut ms = hidden();
    let before = ms.clone();
    steps6::before_movement(true, &board, &mut ms, 0, &mut Wrong);
    assert!(ms == before);
}
