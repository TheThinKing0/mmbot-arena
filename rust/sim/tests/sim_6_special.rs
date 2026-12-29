//! E9: Core pp.102-103, 123, 127, 184-192, 206. HAG, variable speed pulse lasers, the plasma weapons of release 0.1.3 and Artemis V
//! are main's: `batch_three_checks.rs`.
use bot_sim::combat::{self, WeaponDeclaration as Shot};
use bot_sim::equipment_switches::{EquipmentSwitches, HEX_SHOTS};
use bot_sim::fire_smoke::{self, HexAttack};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{best, questions, Question, Step};
use bot_sim::{phase_history, special6, table6};
use WeaponType::*;

const OFF: EquipmentSwitches = EquipmentSwitches::NONE;

fn unit(id: u8, team: u8, y: i16, weapons: &[(WeaponType, usize)]) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "special", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [30; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(4, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 0;
    for &(w, loc) in weapons {
        m.add_weapon(w, loc, false).unwrap();
        if w.spec().uses_ammo {
            m.add_ammo(w, LOC_LT, 1);
        }
    }
    m
}

fn pair(weapons: &[(WeaponType, usize)], distance: i16) -> (Board, Vec<Mech>) {
    (Board::new_flat(12, 34), vec![unit(10, 0, 30, weapons), unit(21, 1, 30 - distance, &[])])
}

fn shot(mask: u32) -> Shot {
    Shot { target_idx: 1, weapon_mask: mask, ..Shot::hold(0) }
}

fn play(b: &mut Board, ms: &[Mech], d: Shot, seed: u64) -> Vec<Mech> {
    let mut out = ms.to_vec();
    combat::resolve_weapon_phase(b, &mut out, &[d], &mut Rng::new(seed));
    out
}

fn lost(before: &Mech, after: &Mech) -> u32 {
    (0..11).map(|l| u32::from(before.armor[l] - after.armor[l])).sum()
}

/// Loss totals seen over many phases, misses left out.
fn totals(b: &mut Board, ms: &[Mech], d: Shot, n: u64) -> Vec<u32> {
    let seen: std::collections::BTreeSet<u32> = (0..n).map(|s| lost(&ms[1], &play(b, ms, d, s)[1])).filter(|&t| t > 0).collect();
    seen.into_iter().collect()
}

fn charged(ppc: WeaponType) -> (Board, Vec<Mech>) {
    let (b, mut ms) = pair(&[(ppc, LOC_RT)], 5);
    ms[0].push_crit(LOC_RT, CritSlot::Capacitor(0));
    let mut x = ms[0].x6_mut();
    (x.mounts[0].flags, x.mounts[0].charge) = (MOUNT_CAPACITOR, 2);
    drop(x);
    (b, ms)
}

#[test]
fn mpod_size_by_range_and_one_shot() {
    for (d, most) in [(1, 15), (2, 10), (3, 5)] {
        let (mut b, ms) = pair(&[(MPod, LOC_RT)], d);
        assert_eq!(*totals(&mut b, &ms, shot(1), 300).last().unwrap(), most);
        assert!(!play(&mut b, &ms, shot(1), 1)[0].weapon_ready(0));
    }
}

#[test]
fn light_and_heavy_plasma_rifles() {
    for (w, damage, heat) in [(LightPlasmaRifle, 4, 1..=3), (HeavyPlasmaRifle, 12, 2..=12)] {
        let (mut b, ms) = pair(&[(w, LOC_RT)], 4);
        let mut seen = std::collections::BTreeSet::new();
        for s in 0..600 {
            let out = play(&mut b, &ms, shot(1), s);
            assert_eq!(lost(&ms[1], &out[1]), if out[1].outside_heat > 0 { damage } else { 0 }, "{w:?}: the heat is counted once");
            seen.insert(out[1].outside_heat);
        }
        seen.remove(&0);
        assert_eq!((seen.first(), seen.last()), (Some(heat.start()), Some(heat.end())), "{w:?}");
    }
}

#[test]
fn plasma_lights_woods_at_four_heat() {
    let (mut b, ms) = pair(&[(PlasmaRifle, LOC_RT)], 6);
    b.switches = EquipmentSwitches::of(HEX_SHOTS);
    let hex = Coord::new(4, 27);
    let lit = (0..400u64).filter(|&s| {
        let (mut b, mut out) = (b.clone(), ms.clone());
        b.get_mut(hex).woods = 1;
        fire_smoke::begin_phase();
        let at = HexAttack { attacker: 0, w_idx: 0, hex, secondary: false, twist: 0, x6: Default::default() };
        fire_smoke::resolve(&b, &ms, &mut out, &[at], &mut Rng::new(s));
        assert_eq!((out[0].weapon_heat_this_turn, out[0].ammo[0].shots), (10, 9));
        !fire_smoke::end_ranged_phase(&mut b).is_empty()
    }).count();
    assert!((150..=250).contains(&lit), "{lit}: every shot hits, half the dice give 4 or more");
}

#[test]
fn rifles_lose_three_points_to_armour() {
    let s = HeavyRifle.spec();
    let mut t = unit(1, 1, 1, &[]);
    assert_eq!(special6::rifle_damage(&s, &t, LOC_LT, false, 9), 6);
    t.armor[LOC_LT] = 0;
    assert_eq!(special6::rifle_damage(&s, &t, LOC_LT, false, 9), 9);
    assert_eq!(special6::rifle_damage(&s, &t, LOC_LT, true, 9), 6, "the rear facing still has armour");
    assert_eq!(special6::rifle_damage(&PPC.spec(), &t, LOC_RT, false, 10), 10);
}

#[test]
fn bombast_levels() {
    for (charge, extra) in [(0, 1), (2, 0)] {
        let (mut b, mut ms) = pair(&[(BombastLaser, LOC_RT)], 5);
        ms[0].x6_mut().mounts[0].charge = charge;
        for level in 0..3u8 {
            let mut d = shot(1);
            d.x6_mut().level[0] = level + 1;
            assert!(special6::check(&ms[0], &d, 1).is_ok());
            assert_eq!(special6::level_mod(&ms[0], 0, level + 1), i32::from(level) * extra);
            let out = play(&mut b, &ms, d, 3);
            assert_eq!((out[0].weapon_heat_this_turn, out[0].mount(0).charge), (6 + 3 * level, 0));
            assert_eq!(totals(&mut b, &ms, d, 40), [u32::from(8 + 4 * level)]);
        }
        let mut d = shot(1);
        d.x6_mut().level[0] = 4;
        assert!(special6::check(&ms[0], &d, 1).is_err());
    }
}

#[test]
fn a_capacitor_charges_holds_and_fires() {
    let (mut b, mut ms) = charged(ERPPC);
    ms[0].x6_mut().mounts[0].charge = 0;
    let mut d = Shot::hold(0);
    d.x6_mut().charge_mask = 1;
    assert!(special6::check(&ms[0], &d, 0).is_ok() && special6::check(&ms[0], &d, 1).is_err(), "instead of firing");
    let mut out = play(&mut b, &ms, d, 1);
    assert_eq!((out[0].mount(0).charge, special6::charge_heat(&out[0])), (1, 5));
    assert!(!out[0].weapon_ready(0) && table6::blast(&out[0], 0) == 0, "charged from the next turn");
    combat::begin_round(&mut out);
    assert_eq!((out[0].mount(0).charge, special6::charge_heat(&out[0])), (2, 5));
    out[0].shutdown = true;
    assert_eq!(special6::charge_heat(&out[0]), 0);
    out[0].shutdown = false;
    let fired = play(&mut b, &out, shot(1), 1);
    assert_eq!((fired[0].weapon_heat_this_turn, special6::charge_heat(&fired[0])), (20, 0));
    assert_eq!(totals(&mut b, &out, shot(1), 40), [15]);
}

#[test]
fn a_charged_capacitor_takes_the_ppc_with_it() {
    for (ppc, blast) in [(LightPPC, 6), (PPC, 8), (HeavyPPC, 10)] {
        let (_, ms) = charged(ppc);
        let mut m = ms[0];
        assert_eq!(special6::capacitor_hit(&mut m, 0), blast);
        assert!(m.weapons[0].destroyed && m.crit_hit[LOC_RT][..usize::from(ppc.spec().crit_slots) + 1].iter().all(|&h| h));
        let mut m = ms[0];
        assert_eq!(special6::weapon_hit(&mut m, 0), blast);
        let mut m = ms[0];
        special6::discharge(&mut m, 0);
        assert_eq!(special6::capacitor_hit(&mut m, 0), 0);
        assert!(!m.weapons[0].destroyed && m.mount(0).flags & MOUNT_CAPACITOR == 0);
    }
    let mut laser = unit(1, 0, 1, &[(BombastLaser, LOC_RT)]);
    assert_eq!(table6::blast(&laser, 0), 0);
    laser.x6_mut().mounts[0].charge = 2;
    assert_eq!(table6::blast(&laser, 0), 6);
    assert_eq!(table6::blast(&unit(1, 0, 1, &[(SilverBulletGauss, LOC_RT)]), 0), 14);
}

fn with_laser_ams(kind: u8) -> (Board, Vec<Mech>) {
    let (b, mut ms) = pair(&[(StreakSRM6, LOC_RT), (StreakSRM6, LOC_LT), (StreakSRM6, LOC_RT)], 3);
    let mut x = ms[1].x6_mut();
    x.pd[0] = PointDefence { kind, loc: LOC_LT as u8, destroyed: 0, used: 0 };
    (x.sys_fitted, x.sys_on) = (SYS_POINT_DEFENCE, SYS_POINT_DEFENCE);
    drop(x);
    (b, ms)
}

#[test]
fn a_laser_ams_engages_twice_for_heat() {
    for (kind, heat) in [(2, 7), (3, 5)] {
        let (mut b, mut ms) = with_laser_ams(kind);
        let out = play(&mut b, &ms, shot(7), 1);
        assert_eq!(out[1].weapon_heat_this_turn, 2 * heat, "two of three flights");
        assert_eq!(play(&mut b, &ms, shot(1), 1)[1].weapon_heat_this_turn, heat);
        ms[1].x6_mut().pd_rear = 1;
        assert_eq!(play(&mut b, &ms, shot(1), 1)[1].weapon_heat_this_turn, 0, "it faces the rear, the flight comes from the front");
        ms[1].x6_mut().pd_rear = 0;
        ms[1].x6_mut().sys_on = 0;
        assert_eq!(play(&mut b, &ms, shot(7), 1)[1].weapon_heat_this_turn, 0);
        ms[1].x6_mut().sys_on = SYS_POINT_DEFENCE;
        ms[1].x6_mut().pd[0].destroyed = 1;
        assert_eq!(play(&mut b, &ms, shot(7), 1)[1].weapon_heat_this_turn, 0);
    }
}

#[test]
fn questions_between_the_phases() {
    let (_, ms) = charged(PPC);
    assert_eq!(questions(Step::Start, OFF, &ms[0]), [Question::Charge(0)]);
    assert_eq!(questions(Step::End, OFF, &ms[0]), [Question::Charge(0)]);
    let mut empty = ms[0];
    empty.x6_mut().mounts[0].charge = 0;
    assert!(questions(Step::End, OFF, &empty).is_empty());
    assert_eq!(questions(Step::End, OFF, &with_laser_ams(2).1[1]), [Question::System(SYS_POINT_DEFENCE)]);
}

#[test]
fn bots_use_the_new_choices() {
    let (b, mut ms) = charged(PPC);
    let keep = |ms: &[Mech]| best(Step::End, &b, ms, 0, Question::Charge(0), &[0, 2]);
    assert_eq!(keep(&ms), 1, "cool, a target near");
    ms[0].heat = 20;
    assert_eq!(keep(&ms), 0, "too hot to hold");
    ms[0].heat = 0;
    ms[0].x6_mut().mounts[0].charge = 0;
    let mut idle = Shot::hold(0);
    special6::settle(&b, &ms, &mut idle);
    assert_eq!(idle.x6().charge_mask, 1, "an idle PPC charges");
    let (b, ms) = pair(&[(BombastLaser, LOC_RT)], 3);
    let mut d = shot(1);
    special6::settle(&b, &ms, &mut d);
    assert_eq!(d.x6().level[0], 3, "a sure hit on a cool unit");
}

#[test]
fn a_volley_with_charge_and_shot_is_refused() {
    let (_, mut ms) = charged(PPC);
    ms[0].x6_mut().mounts[0].charge = 0;
    let mut d = shot(1);
    assert!(phase_history::check_volley(&ms[0], &d, &[]).is_ok());
    d.x6_mut().charge_mask = 1;
    assert!(phase_history::check_volley(&ms[0], &d, &[]).is_err());
}
