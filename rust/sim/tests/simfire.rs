//! Same fire as BlindFireCheck.java. Two CN9-A Meks fire their forward
//! medium lasers at range four, with a right twist, while two others pass.
use bot_sim::{alternating_turns as turns, combat, equipment_rules::BinPolicy,
    hex::{Board, Coord}, mech::{WeaponType, LOC_LT}, mtf, phase_history, rng::Rng};

#[test]
fn reciprocal_lasers_both_arrival_orders() {
    let file = std::path::PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap())
        .join("3039u/Centurion CN9-A.mtf");
    let design = std::fs::read_to_string(file).unwrap();
    let board = Board::new_flat(16, 16);
    turns::blind::enable();
    for roll in [4, 8] {
        let dice = (1..100_000).map(Rng::new).find(|seed| {
            let mut rng = *seed;
            (0..4).all(|_| rng.roll_2d6() == roll)
        }).unwrap();
        for first in [0, 1] {
            turns::clear();
            let mut ms: Vec<_> = (0..4).map(|i| {
                let mut m = mtf::parse_mtf_str(&design, i, i % 2).unwrap();
                m.pos = Coord::new(7 + i16::from(i/2), if m.team == 0 {9} else {5});
                m.facing = if m.team == 0 {0} else {3};
                m.gunnery = 4;
                m
            }).collect();
            let mut phase = turns::blind::Phase::start(&ms).unwrap();
            let initial = ms[0].armor;
            for i in [first, 1-first, 2, 3] {
                phase.enter(&mut ms, (i % 2) as u8);
                let mut d = combat::WeaponDeclaration::hold(i);
                if i < 2 {
                    let w = ms[i].weapons.iter().position(|w| w.wtype == WeaponType::MediumLaser && !w.rear_mounted).unwrap();
                    d.weapon_mask = 1 << w;
                    d.target_idx = 1-i;
                    d.set_posture(1);
                    assert_eq!(combat::weapon_to_hit(&board, &ms[i], &ms[1-i], w, 1, false).unwrap().0, 6);
                }
                phase_history::publish(&board, &mut ms, d, &[d], BinPolicy::Drain);
            }
            phase.finish(&mut ms);
            let shots = turns::declared();
            assert_eq!(shots.len(), 4);
            assert_eq!(shots[0].attacker_idx, first);
            phase_history::resolve(&mut board.clone(), &mut ms, &shots, &mut dice.clone());
            for (i, m) in ms.iter().enumerate() {
                let mut expected = initial;
                if i < 2 && roll == 8 { expected[LOC_LT] -= 5; }
                assert_eq!(m.armor, expected);
                assert_eq!(m.weapon_heat_this_turn, if i < 2 {3} else {0});
                assert_eq!(m.torso_twist, if i < 2 {1} else {0});
            }
        }
    }
}
