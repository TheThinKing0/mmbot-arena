//! E8 and the power switch of Gauss rifles: Core pp.96, 107, 127, 180-187, 206. The snub-nose PPC under water is main's.
use bot_sim::combat::{self, WeaponDeclaration as Shot};
use bot_sim::equipment_switches::{EquipmentSwitches, WEAPONS_OFF};
use bot_sim::fire_smoke;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{best, questions, Question, Step};
use bot_sim::table6;

fn unit(id: u8, team: u8, y: i16, weapons: &[(WeaponType, usize)]) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "table", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [30; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(4, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 4;
    for &(w, loc) in weapons {
        m.add_weapon(w, loc, false).unwrap();
        if w.spec().uses_ammo && !table6::is_array(w) {
            m.add_ammo(w, LOC_LT, 1);
        }
    }
    m
}

fn pair(weapons: &[(WeaponType, usize)], distance: i16) -> (Board, Vec<Mech>) {
    (Board::new_flat(12, 24), vec![unit(10, 0, 20, weapons), unit(21, 1, 20 - distance, &[])])
}

/// An array of `n` machine guns: weapon 0 is the array.
fn array(n: usize) -> (Board, Vec<Mech>) {
    let mut w = vec![(WeaponType::MGArray, LOC_RT)];
    w.extend(vec![(WeaponType::MachineGun, LOC_RT); n]);
    let (b, mut ms) = pair(&w, 1);
    ms[0].x6_mut().mounts[..=n].iter_mut().for_each(|w| w.group = 1);
    (b, ms)
}

fn fire(b: &mut Board, ms: &[Mech], mask: u32, seed: u64) -> Vec<Mech> {
    let mut out = ms.to_vec();
    let d = Shot { target_idx: 1, weapon_mask: mask, ..Shot::hold(0) };
    combat::resolve_weapon_phase(b, &mut out, &[d], &mut Rng::new(seed));
    out
}

fn lost(before: &Mech, after: &Mech) -> Vec<u8> {
    (0..11).map(|l| before.armor[l] - after.armor[l]).collect()
}

fn rounds(m: &Mech) -> u16 {
    m.ammo[..m.num_ammo as usize].iter().map(|b| b.shots).sum()
}

#[test]
fn a_linked_array_fires_as_one_weapon() {
    let (mut b, ms) = array(4);
    assert!(ms[0].weapon_ready(0) && (1..5).all(|w| !ms[0].weapon_ready(w)));
    let mut hits = std::collections::BTreeSet::new();
    for seed in 0..300 {
        let done = fire(&mut b, &ms, 1, seed);
        assert_eq!(rounds(&ms[0]) - rounds(&done[0]), 4);
        let struck: Vec<u8> = lost(&ms[1], &done[1]).into_iter().filter(|&n| n > 0).collect();
        assert!(struck.len() <= 1, "one location for every hit");
        hits.extend(struck);
    }
    assert_eq!(hits.into_iter().collect::<Vec<_>>(), [4, 6, 8], "cluster roll +2 never gives a single hit");
}

#[test]
fn an_array_that_is_off_or_lost_frees_its_guns() {
    let (_, ms) = array(3);
    let mut off = ms[0];
    Question::Weapon(0).set(&mut off, 0);
    let mut hit = ms[0];
    hit.weapons[0].destroyed = true;
    for m in [off, hit] {
        assert!(!m.weapon_ready(0) && (1..4).all(|w| m.weapon_ready(w)));
    }
    let mut short = ms[0];
    // Each gun of the test unit brings a bin of its own.
    short.ammo.iter_mut().for_each(|b| b.shots = 0);
    short.ammo[0].shots = 2;
    assert_eq!(table6::array_shots(&short, 0), 2);
    short.weapons[1].destroyed = true;
    short.weapons[2].destroyed = true;
    assert_eq!(table6::array_shots(&short, 0), 1);
}

#[test]
fn a_one_shot_weapon_fires_once() {
    let (mut b, mut ms) = pair(&[(WeaponType::RocketLauncher10, LOC_RT), (WeaponType::SRM4, LOC_RT)], 3);
    ms[0].x6_mut().mounts[1].flags = MOUNT_ONE_SHOT;
    ms[0].num_ammo = 0;
    assert!(ms[0].weapon_ready(0) && ms[0].weapon_ready(1), "a one-shot launcher needs no bin");
    let done = fire(&mut b, &ms, 3, 1);
    assert_eq!(done[0].weapon_heat_this_turn, 3 + 3);
    assert!(!done[0].weapon_ready(0) && !done[0].weapon_ready(1));
    assert!(!ms[0].has_live_ammo());
    assert_eq!((table6::blast(&ms[0], 0), table6::blast(&ms[0], 1)), (0, 0));
}

#[test]
fn a_thunderbolt_is_one_hit_or_none() {
    let (mut b, mut ms) = pair(&[(WeaponType::Thunderbolt15, LOC_RT)], 6);
    ms[0].gunnery = 0;
    let mut count = |ms: &[Mech]| {
        (0..400).filter(|&s| {
            let l = lost(&ms[1], &fire(&mut b, ms, 1, s)[1]);
            assert!(l.iter().all(|n| matches!(n, 0 | 15)));
            l.contains(&15)
        }).count()
    };
    let free = count(&ms);
    assert!(ms[1].add_ams(LOC_CT, false));
    ms[1].ams_ammo = 12;
    let guarded = count(&ms);
    assert!((free as f32 * 0.4..=free as f32 * 0.6).contains(&(guarded as f32)), "{guarded} of {free}");
}

#[test]
fn flamers_heat_by_their_row() {
    for (w, heat) in [(WeaponType::Flamer, 2), (WeaponType::ERFlamer, 1), (WeaponType::HeavyFlamer, 4)] {
        let (mut b, mut ms) = pair(&[(w, LOC_RT)], 1);
        ms[0].gunnery = 0;
        let seen: Vec<u8> = (0..60).map(|s| fire(&mut b, &ms, 1, s)[1].outside_heat).collect();
        assert!(seen.contains(&heat) && seen.iter().all(|&h| h == 0 || h == heat), "{w:?}");
    }
}

/// RULINGS_V6 part D, 10: cover that takes a flamer's hit takes its heat (Core p.66). It holds for the flamer of release 0.1.3 too.
#[test]
fn a_flamer_that_strikes_cover_heats_nobody() {
    for w in [WeaponType::Flamer, WeaponType::HeavyFlamer] {
        let (mut b, mut ms) = pair(&[(w, LOC_RT)], 1);
        ms[0].gunnery = 0;
        b.get_mut(Coord::new(4, 19)).water = 1;
        let seen: Vec<(u32, u8)> = (0..300).map(|s| fire(&mut b, &ms, 1, s))
            .map(|m| (lost(&ms[1], &m[1]).iter().map(|&n| u32::from(n)).sum(), m[1].outside_heat)).collect();
        assert!(seen.iter().all(|&(points, heat)| (points > 0) == (heat > 0)), "{w:?}");
        assert!(seen.iter().any(|x| x.0 > 0));
    }
}

/// Core p.202: heat-dissipating armour lets no outside heat through, a plasma weapon's no more than a flamer's.
#[test]
fn heat_dissipating_armour_stops_the_heat_of_weapons() {
    for w in [WeaponType::Flamer, WeaponType::PlasmaRifle, WeaponType::HeavyPlasmaRifle, WeaponType::LightPlasmaRifle] {
        let (mut b, mut ms) = pair(&[(w, LOC_RT)], 1);
        ms[0].gunnery = 0;
        let mut heat = |ms: &[Mech]| (0..40).map(|s| u32::from(fire(&mut b, ms, 1, s)[1].outside_heat)).sum::<u32>();
        assert!(heat(&ms) > 0);
        ms[1].x6_mut().armor_kind = ARMOR_KIND_HEAT_DISSIPATING;
        assert_eq!(heat(&ms), 0, "{w:?}");
    }
}

/// A heavy flamer lights a hex alone, but not without a round for it.
#[test]
fn a_flamer_at_a_hex_needs_its_round() {
    let (mut b, mut ms) = pair(&[(WeaponType::HeavyFlamer, LOC_RT), (WeaponType::HeavyFlamer, LOC_LT)], 2);
    ms[0].gunnery = 0;
    ms[1].shutdown = true;
    b.get_mut(ms[1].pos).woods = 1;
    let mut made = |ms: &[Mech]| {
        fire(&mut b, ms, 1, 1);
        fire_smoke::last_attacks().len()
    };
    assert!(made(&ms) > 0);
    ms[0].ammo.iter_mut().for_each(|b| b.shots = 0);
    ms[0].ammo[0].shots = 1;
    assert!(made(&ms) <= 1, "one round, one shot");
}

#[test]
fn torpedoes_run_through_water_only() {
    let (mut b, mut ms) = pair(&[(WeaponType::SRM4, LOC_LL)], 3);
    ms[0].x6_mut().mounts[0].flags = MOUNT_TORPEDO;
    ms[0].x6_mut().torpedo_bins = 1;
    let legal = |b: &Board| combat::weapon_to_hit(b, &ms[0], &ms[1], 0, 0, false).is_some();
    assert!(!legal(&b), "dry");
    b.hexes.iter_mut().for_each(|h| h.water = 2);
    assert!(legal(&b));
    b.get_mut(Coord::new(4, 19)).water = 0;
    assert!(!legal(&b), "land between");
}

const OFF: EquipmentSwitches = EquipmentSwitches::NONE;
const ON: EquipmentSwitches = EquipmentSwitches::of(WEAPONS_OFF);

#[test]
fn switches_of_new_and_of_released_weapons() {
    let m = unit(1, 0, 1, &[(WeaponType::GaussRifle, LOC_RT), (WeaponType::Magshot, LOC_LT)]);
    assert!(m.x6_empty(), "so `questions` must not stop at an empty record");
    assert_eq!(questions(Step::End, OFF, &m), [Question::Weapon(1)]);
    let asked = |m: &Mech| questions(Step::End, ON, m);
    assert_eq!(asked(&m), [Question::Weapon(0), Question::Weapon(1)]);
    assert_eq!(questions(Step::Start, ON, &m), asked(&m));
    assert!(questions(Step::Movement, ON, &m).is_empty());
    let mut out = m;
    out.pilot_unconscious = true;
    assert!(asked(&out).is_empty());
    let mut hit = m;
    hit.weapons[0].destroyed = true;
    assert_eq!(asked(&hit), [Question::Weapon(1)]);
}

#[test]
fn a_rifle_that_is_off_neither_fires_nor_explodes() {
    let mut m = unit(1, 0, 1, &[(WeaponType::GaussRifle, LOC_RT)]);
    assert_eq!((m.weapon_ready(0), table6::blast(&m, 0)), (true, 14));
    Question::Weapon(0).set(&mut m, 0);
    assert_eq!((m.weapon_ready(0), table6::blast(&m, 0)), (false, 0));
    Question::Weapon(0).set(&mut m, 1);
    assert!(m.weapon_ready(0) && m.x6_empty());
    let laser = unit(1, 0, 1, &[(WeaponType::ClanImprovedHeavyMediumLaser, LOC_RT), (WeaponType::ClanHeavyMediumLaser, LOC_RT)]);
    assert_eq!((table6::blast(&laser, 0), table6::blast(&laser, 1)), (4, 0));
}

#[test]
fn bots_switch_a_useless_rifle_off_and_a_useful_one_on() {
    let (b, mut ms) = pair(&[(WeaponType::GaussRifle, LOC_RT)], 10);
    let choice = |ms: &[Mech]| best(Step::End, &b, ms, 0, Question::Weapon(0), &[0, 1]);
    assert_eq!(choice(&ms), 1);
    ms[0].ammo[0].shots = 0;
    assert_eq!(choice(&ms), 0, "no ammunition left");
    ms[0].ammo[0].shots = 8;
    Question::Weapon(0).set(&mut ms[0], 0);
    assert_eq!(choice(&ms), 1);
}

#[test]
fn a_rocket_waits_for_a_better_shot() {
    let (_, ms) = pair(&[(WeaponType::RocketLauncher10, LOC_RT), (WeaponType::MediumLaser, LOC_RT)], 3);
    assert!(table6::keep(&ms[0], 0, 9, 15) && !table6::keep(&ms[0], 0, 5, 5));
    assert!(!table6::keep(&ms[0], 1, 9, 9), "only one-shot weapons wait");
}

/// Core p.187. LRT and LRM mounts use the same weapon row but never the same round.
#[test]
fn review_independent_torpedo_reservations() {
    let mut m = unit(1, 0, 4, &[(WeaponType::LRM5, LOC_RT), (WeaponType::LRM5, LOC_LT)]);
    m.x6_mut().mounts[1].flags = MOUNT_TORPEDO;
    m.x6_mut().torpedo_bins = 2;
    for b in &mut m.ammo[..2] { b.shots = 1; }
    for w in 0..2 {
        let mut v = bot_sim::fire6::Volley::default();
        v.take(&m, w, w as u8, 1);
        assert_eq!(v.free(&m, w, w as u8), 0);
        assert_eq!(v.free(&m, 1 - w, (1 - w) as u8), 1);
    }
}

/// Core pp.72, 182, 186. The neighbouring reloadable gun has first call on both external bins.
#[test]
fn one_shot_never_names_or_reserves_a_bin() {
    use bot_sim::{equipment_rules::{bin_options, declare_bins, BinPolicy}, fire6};
    for wt in [WeaponType::SRM4, WeaponType::MML9] {
        let (b, mut ms) = pair(&[(wt, LOC_LL), (wt, LOC_RT)], 3);
        ms[0].x6_mut().mounts[0].flags = MOUNT_ONE_SHOT;
        ms[0].ammo[0].loc = LOC_LL as u8;
        for shots in [1, 0] {
            for bin in &mut ms[0].ammo[..2] { bin.shots = shots; }
            assert!(bin_options(&ms[0], 0).is_empty());
            assert_eq!(fire6::rounds(&ms[0], 0), 0);
            for policy in [BinPolicy::Drain, BinPolicy::Princess] {
                let mut d = Shot { target_idx: 1, weapon_mask: if shots == 0 { 1 } else { 3 }, ..Shot::hold(0) };
                let mut other = Shot { weapon_mask: d.weapon_mask & 2, ..d };
                declare_bins(&ms, &mut other, policy);
                declare_bins(&ms, &mut d, policy);
                assert_eq!(d.bin, other.bin);
            }
            let out = fire(&mut b.clone(), &ms, 1, 1);
            assert!(!out[0].weapon_ready(0));
            assert_eq!(rounds(&out[0]), 2 * shots);
        }
    }
}

/// Core pp.182, 186. A one-shot MML has one fixed load, even with loose short-range rounds.
#[test]
fn os_mml_does_not_switch_to_the_other_guns_ammunition() {
    let (_, mut ms) = pair(&[(WeaponType::MML9, LOC_RT), (WeaponType::MML9, LOC_LT)], 3);
    let a = &mut ms[0];
    a.x6_mut().mounts[0].flags = MOUNT_ONE_SHOT;
    a.ammo[0].wtype = WeaponType::MML9SRM;
    a.ammo[1].shots = 0;
    a.settle_loads();
    assert_eq!(a.weapons[0].wtype, WeaponType::MML9);
    assert_eq!(a.weapons[1].wtype, WeaponType::MML9SRM);
    assert!(!a.set_load(0, 1));
    assert_eq!(bot_sim::loads::at_distance(a, 2).weapons[0].wtype, WeaponType::MML9);
    let mut d = Shot { target_idx: 1, weapon_mask: 1, ..Shot::hold(0) };
    d.bin[0] = 0;
    assert!(bot_sim::phase_history::check_volley(a, &d, &[]).is_err());
}
