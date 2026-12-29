//! Corrections after the review of the loads and of the rotary autocannons (findings M1-M5, S1-S11 of `reviews/STAGES_F2_review.md`).
//! The loads with a row of their own are main's now; what the findings said of them is asked here of munitions.
use bot_sim::ac6::{self, RateRow};
use bot_sim::combat::{self, WeaponDeclaration, AIM_NONE, BIN_AUTO};
use bot_sim::equipment_rules::{self, BinPolicy};
use bot_sim::fire6::{self, HexShot};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, MoveCandidate, MoveScratch};
use bot_sim::fire_smoke::HexAttack;
use bot_sim::rng::Rng;
use bot_sim::x6::HexAttackX6;
use bot_sim::{alternating_turns, bot, fire_smoke, phase_history};

const RAC5: WeaponType = WeaponType::RAC5;
const AC10: WeaponType = WeaponType::AC10;
const AP: Munition = Munition::ArmorPiercing;
const PLAIN: Munition = Munition::Standard;

fn unit(team: u8, guns: &[(WeaponType, usize)], bins: &[(WeaponType, Munition, u16)]) -> Mech {
    let mut m = Mech::new_empty(team, team, 255, "F2", 50, 1000, false, EngineType::Standard, false, 4, 0, 20,
        [20, 25, 20, 20, 20, 20, 20, 20, 8, 8, 8], [true; 2], [true; 2]);
    for &(w, loc) in guns {
        m.add_weapon(w, loc, false).unwrap();
    }
    for (i, &(w, munition, shots)) in bins.iter().enumerate() {
        m.add_ammo(w, LOC_RA, 1);
        (m.ammo[i].munition, m.ammo[i].shots) = (munition, shots);
    }
    m
}
fn rac(rounds: u16) -> Mech {
    racs(1, &[rounds])
}
fn racs(guns: usize, bins: &[u16]) -> Mech {
    let bins: Vec<_> = bins.iter().map(|&n| (RAC5, PLAIN, n)).collect();
    unit(0, &[(RAC5, LOC_RT), (RAC5, LOC_LT)][..guns], &bins)
}
/// Two AC/10 that share a bin of armour-piercing and one of standard shells.
fn cannons(ap: u16, standard: u16) -> Mech {
    unit(0, &[(AC10, LOC_RT), (AC10, LOC_LT)], &[(AC10, AP, ap), (AC10, PLAIN, standard)])
}
fn at(mut m: Mech, x: i16, y: i16, facing: u8, id: u8) -> Mech {
    (m.pos, m.facing, m.id) = (Coord::new(x, y), facing, id);
    m
}
fn duel(a: Mech, dist: i16) -> (Board, Vec<Mech>) {
    let mut ms = vec![at(a, 4, 35, 0, 0), at(unit(1, &[], &[]), 4, 35 - dist, 3, 1)];
    combat::begin_round(&mut ms);
    (Board::new_flat(16, 40), ms)
}
fn shoot(mask: u32) -> WeaponDeclaration {
    WeaponDeclaration { target_idx: 1, weapon_mask: mask, ..WeaponDeclaration::hold(0) }
}
fn burst(rate: u8) -> WeaponDeclaration {
    let mut d = shoot(1);
    d.x6_mut().shots[0] = rate;
    d
}
fn jam(m: &mut Mech) {
    m.x6_mut().mounts[0].flags |= MOUNT_JAMMED;
}
fn jammed(m: &Mech) -> bool {
    m.mount(0).flags & MOUNT_JAMMED != 0
}

// M1, S11
#[test]
fn a_shot_that_cannot_hit_jams_by_its_dice_only() {
    for seed in 0..300 {
        for rate in [1, 2, 6] {
            let (mut b, mut ms) = duel(rac(20), 5);
            ms[0].gunnery = 13;
            let mut rng = Rng::new(seed);
            combat::resolve_weapon_phase(&mut b, &mut ms, &[burst(rate)], &mut rng);
            let mut want = Rng::new(seed);
            let jams = rate > 1 && i32::from(want.roll_2d6()) <= ac6::jam_roll(rate);
            assert_eq!(jammed(&ms[0]), jams, "{rate} rounds");
            assert_eq!((ms[0].total_damage_dealt, ms[0].weapon_heat_this_turn, ms[0].ammo[0].shots), (0, rate, 20 - u16::from(rate)));
            if rate == 1 {
                assert_eq!(rng.next_u64(), Rng::new(seed).next_u64(), "one round has nothing to roll for");
            }
        }
    }
}

// M2
#[test]
fn hex_shots_count_with_the_volley() {
    let m = racs(2, &[8]);
    let hex = |shots| [HexShot::declared(&m, 1, 0, shots)];
    assert_eq!(fire6::check_with(&m, &burst(4), &hex(4)), Ok(()));
    assert_eq!(hex(0)[0].shots, 6, "0 is the full rate");
    assert!(fire6::check_with(&m, &burst(4), &[HexShot::declared(&m, 0, 0, 1)]).is_err(), "one weapon, two attacks");
    let hexed = |shots| HexAttack { attacker: 0, w_idx: 1, hex: Coord::new(4, 33), secondary: true, twist: 0,
        x6: HexAttackX6 { shots, ..Default::default() } };
    assert_eq!(phase_history::check_volley(&m, &burst(4), &[hexed(4)]), Ok(()));
    assert!(phase_history::check_volley(&m, &burst(4), &[hexed(5)]).is_err(), "9 rounds of 8");
    // Of one munition no more than its rounds, however many the other bins hold.
    let m = cannons(1, 20);
    let mut d = shoot(1);
    d.bin[0] = 0;
    let hex = |bin| [HexShot::declared(&m, 1, bin, 0)];
    assert_eq!(fire6::check_with(&m, &d, &hex(2)), Ok(()));
    assert_eq!(fire6::check_with(&m, &d, &hex(1)), Err("shared ammunition overcommitted"));
    assert!(fire6::check_with(&m, &d, &hex(3)).is_err(), "no such bin");
}

#[test]
fn a_burst_stays_in_its_munition() {
    let mut m = unit(0, &[(RAC5, LOC_RT)], &[(RAC5, AP, 2), (RAC5, PLAIN, 20)]);
    assert_eq!(fire6::draw_burst(&mut m, 0, 0, 4), 2);
    assert_eq!((m.ammo[0].shots, m.ammo[1].shots), (0, 20));
    let mut m = racs(1, &[2, 20]);
    assert_eq!(fire6::draw_burst(&mut m, 0, 0, 6), 6);
    assert_eq!((m.ammo[0].shots, m.ammo[1].shots), (0, 16));
}

// M3, S11
#[test]
fn a_knocked_out_pilot_clears_nothing() {
    for off in [false, true] {
        let mut m = rac(20);
        jam(&mut m);
        m.x6_mut().unjam = 1;
        (m.pilot_unconscious, m.shutdown) = (!off, off);
        let mut rng = Rng::new(5);
        ac6::resolve_unjam(&mut m, &mut rng);
        assert!(jammed(&m) && m.x6().unjam == 0);
        assert_eq!(rng.next_u64(), Rng::new(5).next_u64(), "no roll");
    }
}

#[test]
fn a_failed_stand_keeps_the_unjam() {
    let (mut stood, mut fell, mut out) = (0, 0, 0);
    for seed in 0..400 {
        let (mut b, mut ms) = duel(rac(20), 9);
        ms[0].prone = true;
        jam(&mut ms[0]);
        let mut moves = vec![];
        enumerate_moves(&b, &ms, 0, &mut MoveScratch::default(), &mut moves);
        let mut mv: MoveCandidate = *moves.iter().find(|c| c.attempt_stand && c.mode == MoveMode::Walk && c.dest == ms[0].pos).unwrap();
        assert_eq!(ac6::unjam_options(&ms[0], &mv), [false, true]);
        mv.x6_mut().unjam = true;
        combat::apply_move(&mut b, &mut ms, 0, mv, &mut Rng::new(seed));
        assert_eq!(ms[0].x6().unjam, 1, "declared before the roll to stand");
        if ms[0].prone { fell += 1 } else { stood += 1 }
        let asleep = ms[0].pilot_unconscious;
        combat::resolve_weapon_phase(&mut b, &mut ms, &[WeaponDeclaration::hold(0)], &mut Rng::new(seed ^ 9));
        assert!(!asleep || jammed(&ms[0]));
        out += u32::from(!jammed(&ms[0]));
    }
    assert!(stood > 0 && fell > 0 && out > 100);
}

// M4
#[test]
fn every_rate_and_every_aimed_round_is_offered() {
    let (b, mut ms) = duel(rac(20), 5);
    let rows = |ms: &[Mech], rounds| ac6::rate_options(&b, &ms[0], &ms[1], 0, 4, false, rounds);
    let shots = |r: Vec<RateRow>| r.iter().map(|x| x.shots).collect::<Vec<_>>();
    assert_eq!(shots(rows(&ms, 20)), [1, 2, 3, 4, 5, 6]);
    assert_eq!(shots(rows(&ms, 3)), [1, 2, 3]);
    assert!(rows(&ms, 0).is_empty());
    ms[1].shutdown = true;
    let all = rows(&ms, 20);
    let aimed: Vec<_> = all.iter().filter(|x| x.aim != AIM_NONE).collect();
    assert_eq!((all.len(), aimed.len()), (14, 8));
    assert!(aimed.iter().all(|x| x.shots == 1));
    let (b, ms) = duel(cannons(5, 5), 5);
    assert!(ac6::rate_options(&b, &ms[0], &ms[1], 0, 4, false, 20).is_empty(), "no rotary gun");
}

// M5
#[test]
fn the_bin_step_splits_at_a_full_burst() {
    let options = |bins: &[u16]| equipment_rules::bin_options(&racs(1, bins), 0).len();
    assert_eq!([options(&[3, 20]), options(&[7, 20]), options(&[3, 6])], [2, 1, 1]);
    let ac = |n: [u16; 2]| equipment_rules::bin_options(&unit(0, &[(WeaponType::AC5, LOC_RT)], &n.map(|n| (WeaponType::AC5, PLAIN, n))), 0).len();
    assert_eq!((ac([3, 20]), ac([2, 20])), (1, 2), "other guns as before");
}

// S1
#[test]
fn an_empty_gun_is_not_worth_clearing() {
    let (b, mut ms) = duel(rac(20), 9);
    jam(&mut ms[0]);
    let mut moves = vec![];
    enumerate_moves(&b, &ms, 0, &mut MoveScratch::default(), &mut moves);
    // The list itself carries the mark on exactly the moves that allow it; without it a Council with a jammed gun stopped.
    assert!(moves.iter().any(|c| ac6::may_unjam(&ms[0], c)) && moves.iter().all(|c| c.x6().unjam == ac6::may_unjam(&ms[0], c)));
    let mv = moves.iter().find(|c| c.x6().unjam).unwrap();
    assert!(ac6::unjam_value(&ms[0], mv) > 0.0);
    ms[0].ammo[0].shots = 0;
    assert_eq!(ac6::unjam_value(&ms[0], mv), 0.0);
}

// S3
#[test]
fn scarce_rounds_are_kept_for_good_shots() {
    assert_eq!(ac6::useful_rate(&rac(20), 0, 9, 20), 6);
    assert_eq!(ac6::useful_rate(&rac(12), 0, 9, 12), 4, "three volleys of 12");
    assert_eq!(ac6::useful_rate(&rac(2), 0, 9, 2), 1);
    assert_eq!(ac6::useful_rate(&rac(12), 0, 7, 12), 6);
    assert_eq!(ac6::useful_rate(&rac(5), 0, 7, 5), 5);
}

// S2
#[test]
fn a_salvo_plans_only_rounds_it_has() {
    let (b, ms) = duel(racs(2, &[8]), 5);
    let s = bot::best_salvo_vs_target_full_ex(&b, &ms, 0, None, 1, None, 30, None);
    assert_eq!(s.shots[0] + s.shots[1], 8);
    let mut d = shoot(s.mask);
    d.x6_mut().shots = s.shots;
    assert_eq!(phase_history::check_volley(&ms[0], &d, &[]), Ok(()));
}

// S5
#[test]
fn an_open_rate_follows_the_planners_cap() {
    let (b, ms) = duel(rac(20), 5);
    for (cap, most) in [(13, 6), (-17, 3)] {
        let mut d = shoot(1);
        ac6::name_rates(&b, &ms, &mut d, cap);
        assert!(d.x6().shots[0] >= 1 && d.x6().shots[0] <= most, "{cap}: {}", d.x6().shots[0]);
    }
}

// S7
#[test]
fn the_front_target_takes_no_second_target_modifier() {
    let mut ms = vec![at(cannons(20, 20), 4, 30, 0, 0), at(unit(1, &[], &[]), 9, 32, 3, 1), at(unit(1, &[], &[]), 4, 25, 3, 2)];
    combat::begin_round(&mut ms);
    let d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, secondary_target_idx: Some(2), secondary_weapon_mask: 2, ..WeaponDeclaration::hold(0) };
    assert_eq!((fire6::aimed_at(&ms, &d, 0), fire6::aimed_at(&ms, &d, 1)), ((1, true), (2, false)));
    let d = WeaponDeclaration { target_idx: 2, secondary_target_idx: Some(1), ..d };
    assert_eq!((fire6::aimed_at(&ms, &d, 0), fire6::aimed_at(&ms, &d, 1)), ((2, false), (1, true)));
    assert_eq!(fire6::aimed_at(&ms, &shoot(1), 0), (1, false));
}

// S11
#[test]
fn a_burst_runs_on_into_the_next_bin_of_its_munition() {
    let start = |bins: [u16; 3]| {
        let mut all: Vec<_> = bins.iter().map(|&n| (RAC5, AP, n)).collect();
        all.push((RAC5, PLAIN, 1));
        unit(0, &[(RAC5, LOC_RT)], &all)
    };
    for (bins, committed, left) in [([2, 5, 20], false, [0, 1, 20]), ([2, 5, 20], true, [0, 1, 20]), ([2, 20, 5], true, [0, 16, 5]),
        ([2, 20, 5], false, [0, 20, 1])] {
        let start = start(bins);
        let mut m = start;
        for _ in 0..6 {
            assert_eq!(fire6::draw(&mut m, &start, 0, 0, committed), Some(true));
        }
        assert_eq!([0, 1, 2].map(|i| m.ammo[i].shots), left, "{bins:?}, committed {committed}");
        assert_eq!(m.ammo[3].shots, 1);
    }
    assert_eq!(fire6::draw(&mut rac(5), &rac(5), 0, BIN_AUTO, true), None, "bins alike: main's own draw");
}

#[test]
fn published_munitions_and_rates_resolve() {
    alternating_turns::clear();
    fire_smoke::begin_phase();
    assert!(phase_history::active(false), "the test needs alternating play");
    let (mut b, mut ms) = duel(cannons(20, 20), 5);
    let mut plan = shoot(3);
    plan.bin[1] = 1;
    let d = phase_history::publish(&b, &mut ms, plan, &[plan], BinPolicy::Drain);
    assert_eq!([0, 1].map(|w| fire6::munition(&ms[0], w, d.bin[w]))[1], PLAIN, "the named munition stands");
    let shots = alternating_turns::declared();
    phase_history::resolve(&mut b, &mut ms, &shots, &mut Rng::new(3));
    assert_eq!(ms[0].ammo[0].shots + ms[0].ammo[1].shots, 38);
    alternating_turns::clear();
    fire_smoke::begin_phase();
    let (mut b, mut ms) = duel(rac(20), 5);
    let d = phase_history::publish(&b, &mut ms, shoot(1), &[shoot(1)], BinPolicy::Drain);
    let shots = alternating_turns::declared();
    phase_history::resolve(&mut b, &mut ms, &shots, &mut Rng::new(3));
    assert_eq!((ms[0].weapon_heat_this_turn, ms[0].ammo[0].shots), (d.x6().shots[0], 20 - u16::from(d.x6().shots[0])));
    assert!(d.x6().shots[0] >= 1);
    alternating_turns::clear();
}

/// Core p.183. Full and reduced lists mark exactly the eligible moves, including a stand attempt.
#[test]
fn full_move_menu_marks_jammed_guns() {
    let (b, mut ms) = duel(rac(20), 9);
    jam(&mut ms[0]);
    for prone in [false, true] {
        ms[0].prone = prone;
        let mut moves = vec![];
        bot_sim::movement::enumerate_moves_full(&b, &ms, 0, &mut MoveScratch::default(), &mut moves);
        assert!(moves.iter().any(|c| ac6::may_unjam(&ms[0], c)));
        assert!(moves.iter().all(|c| c.x6().unjam == ac6::may_unjam(&ms[0], c)));
    }
}
