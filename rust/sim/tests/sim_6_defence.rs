//! APDS (Core p.206) and Blue Shield (p.207).
use bot_sim::combat::{self, WeaponDeclaration as Shot};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::pd6::{self, Flight};
use bot_sim::rng::Rng;
use bot_sim::steps6::{best, questions, Question, Step};
use bot_sim::equipment_switches::EquipmentSwitches;

const OFF: EquipmentSwitches = EquipmentSwitches::NONE;

fn unit(id: u8, team: u8, y: i16, weapon: Option<WeaponType>) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "defence", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [30; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(4, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 0;
    if let Some(w) = weapon {
        m.add_weapon(w, LOC_RT, false).unwrap();
        if w.spec().uses_ammo {
            m.add_ammo(w, LOC_LT, 1);
        }
    }
    m
}

fn guard(id: u8, y: i16) -> Mech {
    let mut m = unit(id, 1, y, None);
    {
        let mut x = m.x6_mut();
        x.pd[0] = PointDefence { kind: 1, loc: LOC_CT as u8, destroyed: 0, used: 0 };
        (x.sys_fitted, x.sys_on) = (SYS_POINT_DEFENCE, SYS_POINT_DEFENCE);
    }
    m.add_ammo(WeaponType::APDSAmmo, LOC_LT, 1);
    m
}

fn play(ms: &[Mech], seed: u64) -> Vec<Mech> {
    let (mut b, mut out) = (Board::new_flat(12, 24), ms.to_vec());
    let d = Shot { target_idx: 1, weapon_mask: 1, ..Shot::hold(0) };
    combat::resolve_weapon_phase(&mut b, &mut out, &[d], &mut Rng::new(seed));
    out
}

fn damage(before: &Mech, after: &Mech) -> u32 {
    (0..11).map(|l| u32::from(before.armor[l] - after.armor[l])).sum()
}

#[test]
fn modifiers_by_distance() {
    assert_eq!([Some(0), Some(1), Some(2), Some(3), None].map(pd6::cluster_mod), [-4, -3, -2, -1, 0]);
    let six = |ams, d| cluster_hits(6, pd6::streak_row(ams, d));
    assert_eq!([0, 1, 2, 3].map(|d| six(false, Some(d))), [4, 4, 5, 5]);
    assert_eq!((six(true, Some(0)), pd6::streak_row(true, None)), (2, 7));
}

#[test]
fn an_apds_protects_a_friend_within_three_hexes() {
    for (gap, left) in [(1, 8), (3, 10), (4, 12)] {
        // Target 6 hexes from the shooter, the guard behind it.
        let ms = [unit(1, 0, 20, Some(WeaponType::StreakSRM6)), unit(2, 1, 14, None), guard(3, 14 - gap)];
        let out = play(&ms, 1);
        let used = gap <= 3;
        assert_eq!(damage(&ms[1], &out[1]), left, "{gap} hexes");
        assert_eq!(out[2].weapon_heat_this_turn, if used { 2 } else { 0 });
        assert_eq!(out[2].ammo[0].shots, if used { 11 } else { 12 });
    }
}

/// p.206: a Narc or iNarc pod is a single missile. Destroyed on 4, 5 or 6 and more at 0, 1 or 2 hexes; not engaged at 3.
#[test]
fn an_apds_stops_pods() {
    for w in [WeaponType::NarcBeacon, WeaponType::INarcBeacon] {
        for (gap, stopped) in [(0, 3), (1, 2), (2, 1), (3, 0)] {
            // Gunnery 0 at short range and a target that stands: every pod hits.
            let ms = if gap == 0 {
                vec![unit(1, 0, 17, Some(w)), guard(2, 14)]
            } else {
                vec![unit(1, 0, 17, Some(w)), unit(2, 1, 14, None), guard(3, 14 - gap)]
            };
            let system = ms.len() - 1;
            let engaged = u16::from(gap < 3);
            let mut lost = 0u32;
            for seed in 0..3000 {
                let out = play(&ms, seed);
                assert_eq!((ms[system].ammo[0].shots - out[system].ammo[0].shots, u16::from(out[system].weapon_heat_this_turn)), (engaged, 2 * engaged),
                    "{w:?} at {gap} hexes: one round and 2 heat");
                lost += u32::from(out[1].x6().pods == [0; 8] && out[1].x6().pods_new == [0; 8]);
            }
            let share = lost as f32 / 3000.0;
            assert!((share - stopped as f32 / 6.0).abs() < 0.04, "{w:?} at {gap} hexes: {share}");
            assert!(gap < 3 || lost == 0);
        }
    }
}

#[test]
fn one_system_a_flight_two_flights_a_system() {
    let mut ms = [unit(1, 0, 20, None), guard(2, 14), guard(3, 13)];
    let board = Board::new_flat(12, 24);
    let f = Flight { from: ms[0].pos, target: 1, weapon: WeaponType::LRM20, worth: None };
    assert_eq!(pd6::allot(&board, &mut ms, &[f]), [Some(0)]);
    assert_eq!((ms[1].x6().pd[0].used, ms[2].x6().pd[0].used), (1, 0));
    assert_eq!(pd6::allot(&board, &mut ms, &[f, f, f, f]), [Some(0), Some(1), Some(1), None]);
    combat::begin_round(&mut ms);
    assert_eq!(pd6::allot(&board, &mut ms, &[f]), [Some(0)]);
    ms[1].x6_mut().sys_on = 0;
    assert_eq!(pd6::allot(&board, &mut ms, &[f]), [Some(1)]);
}

/// "(R)" in a unit file: the rear arc, as for an ordinary system (p.206).
#[test]
fn an_apds_to_the_rear_covers_the_rear() {
    let mut ms = [unit(1, 0, 20, None), guard(2, 14)];
    let board = Board::new_flat(12, 24);
    let f = Flight { from: ms[0].pos, target: 1, weapon: WeaponType::LRM20, worth: None };
    for (facing, rear, want) in [(3, 1, None), (0, 1, Some(0)), (0, 0, None), (3, 0, Some(0))] {
        ms[1].facing = facing;
        ms[1].x6_mut().pd_rear = rear;
        combat::begin_round(&mut ms);
        assert_eq!(pd6::allot(&board, &mut ms, &[f]), [want], "facing {facing}, rear {rear}");
    }
}

#[test]
fn a_blue_shield_halves_ppc_damage() {
    for (w, points) in [(WeaponType::LightPPC, 2), (WeaponType::PPC, 5), (WeaponType::HeavyPPC, 7), (WeaponType::MediumLaser, 5)] {
        let mut ms = [unit(1, 0, 20, Some(w)), unit(2, 1, 16, None)];
        ms[1].x6_mut().sys_fitted = SYS_BLUE_SHIELD;
        ms[1].x6_mut().sys_on = SYS_BLUE_SHIELD;
        let seen = (0..50).map(|s| damage(&ms[1], &play(&ms, s)[1])).max().unwrap();
        assert_eq!(seen, points, "{w:?}");
        ms[1].x6_mut().sys_on = 0;
        let seen = (0..50).map(|s| damage(&ms[1], &play(&ms, s)[1])).max().unwrap();
        assert_eq!(seen, u32::from(w.spec().damage));
    }
}

#[test]
fn a_blue_shield_wears_out() {
    assert_eq!([1, 5, 6, 7, 8, 9, 10, 11, 12, 100].map(pd6::avoid_number), [0, 0, 3, 5, 7, 10, 11, 11, 11, 11], "p.180: row 5+");
    let mut held = 0;
    for seed in 0..400 {
        let mut ms = [unit(1, 1, 1, None)];
        ms[0].x6_mut().sys_fitted = SYS_BLUE_SHIELD;
        ms[0].x6_mut().sys_on = SYS_BLUE_SHIELD;
        ms[0].x6_mut().blue_turns = 10;
        let mut rng = Rng::new(seed);
        let roll = { rng }.roll_2d6();
        pd6::end_phase(&mut ms, &mut rng);
        assert_eq!(pd6::shield_active(&ms[0]), roll >= 11, "the eleventh turn, roll {roll}");
        if roll >= 11 {
            held += 1;
        } else {
            assert!(questions(Step::End, OFF, &ms[0]).is_empty(), "failed for good");
        }
    }
    assert!((1..400).contains(&held), "{held}");
}

#[test]
fn a_hit_shield_explodes_only_when_active() {
    let mut on = unit(1, 1, 1, None);
    on.x6_mut().sys_fitted = SYS_BLUE_SHIELD;
    let mut off = on;
    on.x6_mut().sys_on = SYS_BLUE_SHIELD;
    assert_eq!((pd6::shield_hit(&mut on), pd6::shield_hit(&mut off)), (5, 0));
    assert_eq!((on.x6().sys_fitted, off.x6().sys_fitted), (0, 0));
}

#[test]
fn bots_raise_the_shield_against_ppcs() {
    let mut ms = [unit(1, 0, 10, Some(WeaponType::PPC)), unit(2, 1, 4, None)];
    ms[1].x6_mut().sys_fitted = SYS_BLUE_SHIELD;
    let q = Question::System(SYS_BLUE_SHIELD);
    assert_eq!(questions(Step::Start, OFF, &ms[1]), [q]);
    let b = Board::new_flat(12, 24);
    assert_eq!(best(Step::End, &b, &ms, 1, q, &[0, 1]), 1);
    ms[1].x6_mut().blue_turns = 10;
    assert_eq!(best(Step::End, &b, &ms, 1, q, &[0, 1]), 0, "it fails 33 times in 36");
    ms[1].x6_mut().blue_turns = 0;
    ms[0].weapons[0].destroyed = true;
    assert_eq!(best(Step::End, &b, &ms, 1, q, &[0, 1]), 0, "nothing to stop");
}

/// Core pp.127, 206, F3-R2. A torpedo hits but the underwater APDS cannot engage.
#[test]
fn submerged_apds_keeps_its_round_and_heat() {
    let mut b = Board::new_flat(12, 24);
    for y in 14..=20 { b.get_mut(Coord::new(4, y)).water = 2; }
    let mut ms = [unit(1, 0, 20, Some(WeaponType::LRM10)), guard(2, 14)];
    ms[0].x6_mut().mounts[0].flags |= MOUNT_TORPEDO;
    ms[0].x6_mut().torpedo_bins = 1;
    let before = ms[1];
    let d = Shot { target_idx: 1, weapon_mask: 1, ..Shot::hold(0) };
    combat::resolve_weapon_phase(&mut b, &mut ms, &[d], &mut Rng::new(1));
    assert_eq!((ms[1].ammo[0].shots, ms[1].weapon_heat_this_turn, ms[1].x6().pd[0].used), (12, 0, 0));
    assert!(damage(&before, &ms[1]) > 0);
}

/// Core pp.127, 206. In Depth 1 the leg is wet but the torso is dry.
#[test]
fn ordinary_ams_checks_each_mount() {
    let mut b = Board::new_flat(12, 24);
    let mut m = unit(2, 1, 14, None);
    assert!(m.add_ams(LOC_LL, false) && m.add_ams(LOC_CT, false));
    m.ams_ammo = 12;
    b.get_mut(m.pos).water = 1;
    assert_eq!(bot_sim::special6::ams_covering(&b, &m, Coord::new(4, 20)), 2);
}

/// Core pp.79, 196, 200. An airborne receiver is dry, the hex query still asks about the bottom.
#[test]
fn airborne_receiver_in_an_angel_field() {
    use bot_sim::{ecm6, equipment_switches::ELECTRONICS_OFF};
    let mut b = Board::new_flat(12, 24);
    let mut ms = [unit(1, 0, 20, None), unit(2, 1, 12, None), unit(3, 1, 10, None), unit(4, 0, 13, None)];
    ms[2].has_ecm = true;
    ms[2].x6_mut().ecm_kind = ECM_ANGEL;
    b.get_mut(ms[1].pos).water = 2;
    bot_sim::charge_dfa::live_charge_order(&mut ms, 1, 3, true, 3);
    for depth in [0, 2] {
        b.get_mut(ms[2].pos).water = depth;
        for bit in [0, ELECTRONICS_OFF] {
            b.switches = EquipmentSwitches::of(bit);
            let flags = ecm6::pair(&b, &ms, &ms[0], &ms[1]);
            assert!(!flags.attacker());
            let reached = depth == 0;
            assert_eq!(flags.breaks_streak(), reached);
            assert_eq!(ecm6::movement(&b, &ms)(&ms[0], &ms[1]), flags);
            let mut receiver = ms[1];
            receiver.team = 0;
            assert_eq!(ecm6::around(&b, &ms, &receiver).attacker_angel(), reached);
            assert_eq!(ecm6::pair(&b, &ms, &receiver, &ms[0]).attacker_angel(), reached);
            assert_eq!(ecm6::reaches(&b, &ms[2], 0, ms[1].pos), depth == 2);
        }
    }
}

/// Core pp.79, 127, 206. Assignment uses the guard's location, including a guard protecting a friend.
#[test]
fn apds_checks_the_guards_mount_not_the_defended_hex() {
    let mut board = Board::new_flat(12, 24);
    let mut ms = [guard(1, 14), unit(2, 0, 13, None), unit(3, 1, 15, None)];
    let f = Flight { from: Coord::new(4, 20), target: 2, weapon: WeaponType::LRM20, worth: None };
    ms[0].x6_mut().pd[0].loc = LOC_LL as u8;
    board.get_mut(ms[0].pos).water = 1;
    assert_eq!(pd6::allot(&board, &mut ms, &[f]), [None]);
    ms[0].x6_mut().pd[0].loc = LOC_CT as u8;
    assert_eq!(pd6::allot(&board, &mut ms, &[f]), [Some(1)]);
    ms[0].prone = true;
    assert_eq!(pd6::allot(&board, &mut ms, &[f]), [None]);
    ms[0].prone = false;
    board.get_mut(ms[0].pos).water = 2;
    bot_sim::charge_dfa::live_charge_order(&mut ms, 0, 1, true, 3);
    assert_eq!(pd6::allot(&board, &mut ms, &[f]), [Some(1)]);
}

/// Core pp.79,187,196,200. Shoot at the airborne Mek over Depth 2, with the
/// emitter outside six of the shooter. The first roll hits, then cluster roll 7.
#[test]
fn fix25_angel_default_missile_resolution() {
    use WeaponType::{StreakSRM6, SRM6};
    let dice = (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 10 && r.roll_2d6() == 7
    }).unwrap();
    for (gun, guided) in [(StreakSRM6, false), (SRM6, true), (SRM6, false)] {
        let mut b = Board::new_flat(12, 24);
        b.switches = OFF;
        let mut ms = [unit(1, 0, 20, Some(gun)), unit(2, 1, 12, None), unit(3, 1, 10, None), unit(4, 0, 13, None)];
        ms[2].has_ecm = true;
        ms[2].x6_mut().ecm_kind = ECM_ANGEL;
        if guided {
            ms[0].weapons[0].has_artemis_iv = true;
            ms[0].ammo[0].munition = Munition::ArtemisIv;
        }
        b.get_mut(ms[1].pos).water = 2;
        bot_sim::charge_dfa::live_charge_order(&mut ms, 1, 3, true, 3);
        let hits = [0, 2].map(|depth| {
            b.get_mut(ms[2].pos).water = depth;
            let mut out = ms;
            let d = Shot { target_idx: 1, weapon_mask: 1, ..Shot::hold(0) };
            combat::resolve_weapon_phase(&mut b, &mut out, &[d], &mut dice.clone());
            assert_eq!(ms[0].ammo[0].shots - out[0].ammo[0].shots, 1);
            damage(&ms[1], &out[1]) / 2
        });
        assert_eq!(hits, [4, if gun == StreakSRM6 { 6 } else if guided { 5 } else { 4 }], "{gun:?} guided {guided}");
    }
}

/// Core p.206, F3-R4. A guard faces north. Both the flight and the friend must be in its arc.
#[test]
fn fix25_friend_behind_the_guard() {
    let mut g = guard(2, 10);
    g.facing = 0;
    for (friend_y, shooter_y, used) in [(11, 5, false), (9, 15, false), (9, 5, true)] {
        let mut a = unit(0, 0, shooter_y, Some(WeaponType::LRM10));
        a.facing = if shooter_y < friend_y { 3 } else { 0 };
        let ms = [a, unit(1, 1, friend_y, None), g];
        let out = play(&ms, 1);
        assert_eq!(out[0].ammo[0].shots + 1, a.ammo[0].shots);
        assert_eq!((out[2].weapon_heat_this_turn, out[2].ammo[0].shots),
                   if used { (2, 11) } else { (0, 12) }, "friend {friend_y} shooter {shooter_y}");
    }
}
