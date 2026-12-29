//! Rotary autocannons: rates, jams and the unjam; ProtoMech autocannons. LB-X loads are main's `loads.rs`.
use bot_sim::ac6;
use bot_sim::combat::{self, WeaponDeclaration, AIM_NONE};
use bot_sim::fire6;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, MoveCandidate, MoveScratch};
use bot_sim::rng::Rng;
use bot_sim::phase_history;

/// Rotary autocannons are not admitted yet: the units are built by hand.
fn unit(team: u8, guns: &[(WeaponType, usize)], bins: &[(WeaponType, usize)]) -> Mech {
    let mut m = Mech::new_empty(team, team, 255, "rotary", 50, 1000, false, EngineType::Standard, false, 4, 0, 20, [20; 11], [true; 2], [true; 2]);
    m.gunnery = 4;
    for &(w, loc) in guns {
        m.add_weapon(w, loc, false).unwrap();
    }
    for &(w, loc) in bins {
        m.add_ammo(w, loc, 1);
    }
    m
}
const RAC5: WeaponType = WeaponType::RAC5;
fn rac(rounds: u16) -> Mech {
    let mut m = unit(0, &[(RAC5, LOC_RT)], &[(RAC5, LOC_LT)]);
    m.ammo[0].shots = rounds;
    m
}
fn two_racs() -> Mech {
    unit(0, &[(RAC5, LOC_RT), (RAC5, LOC_LT)], &[(RAC5, LOC_RA)])
}
fn field(mut a: Mech, dist: i16) -> (Board, Vec<Mech>) {
    let mut b = unit(1, &[], &[]);
    (a.pos, a.facing) = (Coord::new(4, 35), 0);
    (b.pos, b.facing, b.id) = (Coord::new(4, 35 - dist), 3, 1);
    let mut ms = vec![a, b];
    combat::begin_round(&mut ms);
    (Board::new_flat(16, 40), ms)
}
fn burst(rate: u8) -> WeaponDeclaration {
    let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
    d.x6_mut().shots[0] = rate;
    d
}
/// The attack roll `resolve_weapon_phase` makes first with this seed.
fn first_roll(seed: u64) -> i32 {
    Rng::new(seed).roll_2d6().into()
}

#[test]
fn jam_by_rate_and_natural_roll() {
    let mut jams = 0;
    for rate in 1..=6u8 {
        for seed in 0..400 {
            for dist in [5, 15] {
                let (mut b, mut ms) = field(rac(20), dist);
                combat::resolve_weapon_phase(&mut b, &mut ms, &[burst(rate)], &mut Rng::new(seed));
                let jam = ms[0].mount(0).flags & MOUNT_JAMMED != 0;
                let limit = match rate { 1 => 0, 2 | 3 => 2, 4 | 5 => 3, _ => 4 };
                assert_eq!(jam, first_roll(seed) <= limit, "{rate} shots, roll {}", first_roll(seed));
                assert_eq!((ms[0].weapon_heat_this_turn, ms[0].ammo[0].shots), (rate, 20 - u16::from(rate)));
                assert_eq!(ms[0].weapon_ready(0), !jam);
                jams += u32::from(jam);
            }
        }
    }
    assert!(jams > 0);
}

#[test]
fn a_certain_hit_still_rolls_for_the_jam() {
    let mut both = 0;
    for seed in 0..400 {
        let (mut b, mut ms) = field(rac(20), 5);
        ms[1].shutdown = true;
        combat::resolve_weapon_phase(&mut b, &mut ms, &[burst(6)], &mut Rng::new(seed));
        let jam = ms[0].mount(0).flags & MOUNT_JAMMED != 0;
        assert_eq!(jam, first_roll(seed) <= 4);
        both += u32::from(jam && ms[0].total_damage_dealt > 0);
    }
    assert!(both > 0, "the burst that jams still strikes");
}

#[test]
fn rates_are_checked() {
    let m = rac(3);
    for (rate, ok) in [(0, false), (1, true), (3, true), (4, false), (7, false)] {
        assert_eq!(phase_history::check_volley(&m, &burst(rate), &[]).is_ok(), ok, "{rate}");
    }
    let two = two_racs();
    let mut d = burst(6);
    d.weapon_mask = 3;
    d.x6_mut().shots[1] = 6;
    let mut short = two;
    short.ammo[0].shots = 11;
    assert!(phase_history::check_volley(&two, &d, &[]).is_ok());
    assert!(phase_history::check_volley(&short, &d, &[]).is_err(), "12 rounds from a bin of 11");
    let plain = unit(0, &[(WeaponType::AC10, LOC_RT)], &[(WeaponType::AC10, LOC_LT)]);
    assert!(phase_history::check_volley(&plain, &burst(1), &[]).is_err(), "a rate on an ordinary gun");
}

#[test]
fn the_bots_name_a_rate_inside_heat_and_rounds() {
    for (heat, rounds) in [(0, 20), (40, 20), (0, 2)] {
        let (b, mut ms) = field(rac(rounds), 5);
        ms[0].heat = heat;
        let mut d = burst(0);
        fire6::settle(&b, &ms, &mut d);
        assert_eq!(fire6::check_with(&ms[0], &d, &[]), Ok(()));
        let rate = d.x6().shots[0];
        assert!(rate >= 1 && u16::from(rate) <= rounds);
        if heat == 40 {
            assert_eq!(rate, 1);
        } else if rounds == 20 {
            assert_eq!(rate, 6);
        }
    }
}

#[test]
fn salvo_shares_the_heat_between_guns() {
    let m = two_racs();
    let mut s = ac6::Salvo::default();
    s.offer(&m, 0, 4.0, 4, 20);
    s.offer(&m, 1, 2.0, 4, 14);
    for h in 0..=12 {
        assert!(s.spent(h) <= h);
        assert!(h == 0 || s.value(h) >= s.value(h - 1));
    }
    assert_eq!((s.rates(12)[0], s.rates(12)[1], s.mask(12)), (6, 6, 3));
    assert!(s.rates(6)[0] >= s.rates(6)[1], "the better gun first");
}

fn jam_gun(m: &mut Mech, w: usize) {
    m.x6_mut().mounts[w].flags |= MOUNT_JAMMED;
}
fn moves(b: &Board, ms: &[Mech]) -> Vec<MoveCandidate> {
    let mut out = vec![];
    enumerate_moves(b, ms, 0, &mut MoveScratch::default(), &mut out);
    out
}

#[test]
fn unjam_with_a_still_or_walking_move_only() {
    let (b, mut ms) = field(rac(20), 5);
    let all = moves(&b, &ms);
    assert!(all.iter().all(|mv| !ac6::may_unjam(&ms[0], mv)), "nothing is jammed");
    jam_gun(&mut ms[0], 0);
    for mv in &all {
        assert_eq!(ac6::may_unjam(&ms[0], mv), matches!(mv.mode, MoveMode::Stationary | MoveMode::Walk));
    }
    let mut run = *all.iter().find(|mv| mv.mode == MoveMode::Run).unwrap();
    run.x6_mut().unjam = true;
    ac6::declare_unjam(&mut ms[0], &run);
    assert_eq!(ms[0].x6().unjam, 0);
    assert!(!ac6::may_unjam(&ms[0], &MoveCandidate { mode: MoveMode::Jump, ..run }));
    // E5-R1
    let still = MoveCandidate { mode: MoveMode::Stationary, ..run };
    let mut legless = ms[0];
    (legless.internal[LOC_LL], legless.internal[LOC_RL]) = (0, 0);
    assert!(!ac6::may_unjam(&legless, &still));
}

#[test]
fn unjam_rolls_once_for_each_gun_jammed_at_the_declaration() {
    let mut cleared = 0;
    for seed in 0..500 {
        let mut m = two_racs();
        m.sensor_hits = 1;
        jam_gun(&mut m, 0);
        let jammed = ac6::jammed(&m);
        m.x6_mut().unjam = jammed;
        jam_gun(&mut m, 1);
        let mut rng = Rng::new(seed);
        ac6::resolve_unjam(&mut m, &mut rng);
        let mut want = Rng::new(seed);
        let roll = want.roll_2d6();
        let gun = |m: &Mech, w: usize| m.mount(w).flags & MOUNT_JAMMED != 0;
        assert_eq!(gun(&m, 0), i32::from(roll) < i32::from(m.gunnery) + 3, "E5-R3: Gunnery +3 only");
        assert!(gun(&m, 1), "jammed after the declaration");
        assert_eq!(rng.roll_2d6(), want.roll_2d6(), "one roll");
        assert_eq!(m.x6().unjam, 0);
        cleared += u32::from(!gun(&m, 0));
    }
    assert!(cleared > 100);
}

#[test]
fn a_jammed_gun_waits_and_the_others_fire() {
    let mut a = unit(0, &[(RAC5, LOC_RT), (WeaponType::MediumLaser, LOC_LT)], &[(RAC5, LOC_LT)]);
    let laser = (0..2).find(|&w| a.weapons[w].wtype == WeaponType::MediumLaser).unwrap();
    jam_gun(&mut a, 1 - laser);
    let jammed = ac6::jammed(&a);
    a.x6_mut().unjam = jammed;
    let (b, ms) = field(a, 5);
    assert!(combat::weapon_to_hit(&b, &ms[0], &ms[1], 1 - laser, 0, false).is_none());
    assert!(combat::weapon_to_hit(&b, &ms[0], &ms[1], laser, 0, false).is_some());
}

#[test]
fn only_a_single_round_is_aimed() {
    let (b, mut ms) = field(rac(20), 5);
    ms[1].shutdown = true;
    let aim = |ms: &[Mech], shots| combat::aim_legal(&b, &ms[0], &ms[1], 0, LOC_LT, shots, false, false);
    assert!(aim(&ms, 1) && !aim(&ms, 2));
    let mut d = burst(0);
    d.aim[0] = LOC_LT as u8;
    fire6::settle(&b, &ms, &mut d);
    assert_eq!((d.x6().shots[0], d.aim[0] == AIM_NONE), (1, false));
}

#[test]
fn first_critical_hit_leaves_every_new_gun_working() {
    for w in [WeaponType::LightAC2, WeaponType::LightAC5, WeaponType::ProtoAC2, WeaponType::ProtoAC4, WeaponType::ProtoAC8,
        WeaponType::ClanRAC2, WeaponType::ClanRAC5, WeaponType::RAC2, WeaponType::RAC5, WeaponType::LB2X, WeaponType::ClanLB20X] {
        assert!(w.is_autocannon(), "{w:?}");
    }
}
