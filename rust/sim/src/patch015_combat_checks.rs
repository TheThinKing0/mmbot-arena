use super::*;
use crate::mech::EngineType;

fn unit(id: u8, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, id, 0, "Test", 55, 1000, false, EngineType::Standard, false,
        5, 0, 10, [20; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(4, y);
    m
}

fn dice(rolls: &[u8]) -> Rng {
    (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        rolls.iter().all(|&n| r.roll_2d6() == n)
    }).unwrap()
}

#[test]
fn successful_dfa_gravity_roll_is_separate_and_takes_plus_two() {
    crate::game_rules::set_all_off(false);
    let mut b = Board::new_flat(12, 12);
    let mut play = |gravity, roll| {
        let mut ms = [unit(0, 8), unit(1, 7)];
        ms[0].piloting = 5;
        ms[0].weather.gravity = gravity;
        ms[1].alive = false; // The hit eliminated the target, so only the landing remains.
        let mut rng = dice(&[roll]);
        let th = ms[1].pos;
        displace_cd(&mut b, &mut ms, CdDisplacement::DfaHit { a: 0, t: 1, dir: 0, th, stand: crate::bld6::GROUND }, &mut rng);
        assert_eq!(ms[0].pos, th);
        (ms[0].prone, rng)
    };
    assert!(!play(0, 5).0);
    for gravity in [-3, 3] {
        assert!(play(gravity, 5).0, "5 would pass an ordinary jump's roll");
        let (prone, mut after) = play(gravity, 6);
        let mut want = dice(&[6]);
        want.roll_2d6();
        assert!(!prone);
        assert_eq!(after.next_u64(), want.next_u64(), "exactly one landing roll before the physical checks");
    }
}

#[test]
fn floating_tac_rerolls_location_once_and_skips_partial_cover() {
    let mut b = Board::new_flat(12, 12);
    let victim = unit(1, 7);
    let side = Arc::Right;
    assert_eq!(roll_on(&b, &victim, side, &mut dice(&[2, 12])), (LOC_RT, false, true));
    b = Board::from_megamek_board_str("size 12 12\n# bot-options-v1 floating_crits\nend\n").unwrap();
    assert_eq!(b.get(victim.pos).recorded_flags(b.floating_crits), 4);
    assert_eq!(roll_on(&b, &victim, side, &mut dice(&[2, 12])), (LOC_HD, false, true));
    let mut rolls = dice(&[2, 2, 12]);
    assert_eq!(roll_on(&b, &victim, side, &mut rolls), (LOC_RT, false, true));
    assert_eq!(rolls.roll_2d6(), 12, "a second 2 just supplies the torso");
    let mut rolls = dice(&[2, 5, 12]);
    assert_eq!(roll_on_with_cover(&b, &victim, Arc::Rear, true, &mut rolls), (LOC_HD, true, true));
    assert_eq!(roll_on_with_cover(&b, &victim, Arc::Front, true, &mut dice(&[5, 12])), (LOC_RL, false, false),
        "an ordinary shot can still strike cover");
}

#[test]
fn floating_tac_calculator_keeps_the_roll_and_redistributes_its_damage() {
    let victim = unit(1, 7);
    let mut shares = crate::aiming::shares(Arc::Front);
    shares[LOC_LL] = 0.0;
    shares[LOC_RL] = 0.0;
    let original = shares;
    let tac = crate::floating_crits::redistribute(&mut shares, &victim, Arc::Front);
    let close = |a: f32, b: f32| assert!((a - b).abs() < 1e-6, "{a} != {b}");
    close(tac.iter().sum(), 1.0 / 36.0);
    close(tac[LOC_HD], 1.0 / (36.0 * 28.0));
    close(shares[LOC_CT], original[LOC_CT] - 1.0 / 36.0 + tac[LOC_CT]);
    close(shares[LOC_HD], original[LOC_HD] + tac[LOC_HD]);
    close(shares.iter().sum(), original.iter().sum());
    assert_eq!(tac[LOC_LL] + tac[LOC_RL], 0.0);
}

#[test]
fn floating_crit_wears_a_shield_even_when_it_absorbs_all_damage() {
    let mut board = Board::new_flat(12, 12);
    let mut victim = unit(1, 7);
    let armor = victim.armor;
    let crits = victim.crit_hit;
    let mut simulate = |floating_crits, roll| {
        board.floating_crits = floating_crits;
        victim.x6_mut().shield_size[0] = 3;
        victim.x6_mut().shield_da[0] = 7;
        victim.x6_mut().shield_dc[0] = 25;
        crate::melee6::external_hit(&board, &mut victim, LOC_LA, false, 2, HitClass::default(), true, false, false, &mut dice(&[roll]));
        assert_eq!(victim.armor, armor);
        assert_eq!(victim.crit_hit, crits);
        (victim.x6().shield_da[0], victim.x6().shield_dc[0])
    };
    assert_eq!(simulate(false, 8), (7, 24));
    assert_eq!(simulate(true, 7), (7, 24));
    assert_eq!(simulate(true, 8), (6, 19));
    assert_eq!(simulate(true, 12), (4, 9));
}
