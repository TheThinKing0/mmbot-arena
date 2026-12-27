// Core pp.80, 98, 110: piloting rolls for a damaged heavy-duty gyro after an attack.
use super::*;

#[test]
fn landing_after_a_death_from_above_and_the_fourth_hit() {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    crate::game_rules::set_all_off(false);
    crate::game_rules::set_options(None);
    let board = Board::new_flat(8, 8);
    let mut m = Mech::from_template(0, 0, 1);
    m.pos = Coord::new(4, 4);
    m.x6_mut().gyro_kind = 1;
    for hits in 1..=3 {
        m.gyro_hits = hits;
        let mut now = m;
        crate::move_rules::roll_log_start();
        let landed = PhysicalChecks { landing: true, ..Default::default() };
        resolve_attack_checks(&board, &mut now, &m, landed, &mut Rng::new(1));
        let first = crate::move_rules::roll_log_take().into_iter().find(|r| r.0 == b'P').map(|r| r.2);
        assert_eq!(first, Some(i32::from(m.piloting) + 2), "{hits} hits");
    }
    // Rolls due together share their modifiers (Core pp.80, 110): the attack's own roll takes the +2 too.
    m.gyro_hits = 1;
    let both = PhysicalChecks { count: 1, landing: true, ..Default::default() };
    let mut rng = (1..100_000).map(Rng::new).find(|r| { let mut r = *r; (0..2).all(|_| r.roll_2d6() >= 10) }).unwrap();
    crate::move_rules::roll_log_start();
    resolve_attack_checks(&board, &mut m.clone(), &m, both, &mut rng);
    let made: Vec<i32> = crate::move_rules::roll_log_take().into_iter().filter(|r| r.0 == b'P').map(|r| r.2 - i32::from(m.piloting)).collect();
    assert_eq!(made, [2, 2]);
    m.gyro_hits = 3;
    let mut now = m;
    now.gyro_hits = 4;
    resolve_attack_checks(&board, &mut now, &m, PhysicalChecks::default(), &mut Rng::new(1));
    assert!(now.prone, "a destroyed gyro: an automatic fall (p.98)");
}
