// Tests of the equipment admitted after release 0.1.2 (batch three of docs/ideas/ROSTER_CENSUS_2026-12-23.md).
use crate::combat::*;
use crate::hex::Board;
use crate::mech::*;
use crate::new_design_checks::{cluster_mod_of, duel, plain, read};
use crate::rng::Rng;
use WeaponType::*;

/// (weapon, heat, damage by bracket, minimum, short, medium, long, slots, shots per ton, target number modifier)
type Row = (WeaponType, u8, [u8; 3], i32, [i32; 3], u8, u16, i8);

fn check(rows: &[Row]) {
    for &(w, heat, damage, min, range, slots, shots, tn) in rows {
        let s = w.spec();
        assert_eq!((s.heat, s.min_range, [s.short_range, s.med_range, s.long_range]), (heat, min, range), "{w:?}");
        assert_eq!(range.map(|r| w.damage_at_range(r)), damage, "{w:?}");
        assert_eq!((s.crit_slots, s.ammo_per_ton, s.uses_ammo, s.to_hit_mod), (slots, shots, shots > 0, tn), "{w:?}");
    }
}

/// The first dice of `Rng::new(seed)` that show `roll`.
fn seed(roll: u8) -> u64 {
    (0..).find(|&s| Rng::new(s).roll_2d6() == roll).unwrap()
}

// Core pp.96, 185, 251.
#[test]
fn improved_heavy_lasers() {
    check(&[
        (ClanImprovedHeavySmallLaser, 3, [6; 3], 0, [1, 2, 3], 1, 0, 0),
        (ClanImprovedHeavyMediumLaser, 7, [10; 3], 0, [3, 6, 9], 2, 0, 0),
        (ClanImprovedHeavyLargeLaser, 18, [16; 3], 0, [5, 10, 15], 3, 0, 0),
    ]);
    for (name, slots, dist) in [("CLImprovedSmallHeavyLaser", 1, 1), ("CLImprovedMediumHeavyLaser", 2, 3), ("CLImprovedHeavyLargeLaser", 3, 5)] {
        let m = read(&[], &[(LOC_RT, name, slots)]).unwrap();
        let (b, ms) = duel(m, plain(), dist);
        assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap().0, 4, "{name}: no +1");
        // The first critical hit explodes for 2 points per slot, a later one does nothing.
        let mut hit = m;
        apply_single_crit(&b, &mut hit, LOC_RT, 0, false, &mut Rng::new(seed(2)));
        assert_eq!(usize::from(m.internal[LOC_RT] - hit.internal[LOC_RT]), 2 * slots, "{name}");
        assert!(hit.weapons[0].destroyed && hit.pilot_hits == 1);
        let after = hit.internal;
        if slots > 1 {
            apply_single_crit(&b, &mut hit, LOC_RT, 1, false, &mut Rng::new(seed(2)));
        }
        assert_eq!(hit.internal, after);
    }
    let plain_heavy = read(&[], &[(LOC_RT, "CLHeavyMediumLaser", 2)]).unwrap();
    let mut hit = plain_heavy;
    apply_single_crit(&Board::new_flat(8, 8), &mut hit, LOC_RT, 0, false, &mut Rng::new(1));
    assert_eq!(hit.internal, plain_heavy.internal);
}

// Core pp.74, 96, 184, 200, 248.
#[test]
fn hyper_assault_gauss_rifles() {
    check(&[
        (HAG20, 4, [1; 3], 2, [8, 16, 24], 6, 6, 0), (HAG30, 6, [1; 3], 2, [8, 16, 24], 8, 4, 0), (HAG40, 8, [1; 3], 2, [8, 16, 24], 10, 3, 0),
    ]);
    let mut m = read(&[], &[(LOC_RT, "CLHAG30", 8), (LOC_LT, "Hyper-Assault Gauss Rifle/30 Ammo", 1), (LOC_LT, "CLTargeting Computer", 2)]).unwrap();
    assert_eq!((m.num_weapons, m.ammo[0].wtype, m.ammo[0].shots), (1, HAG30, 4));
    m.gunnery = 2;
    for (dist, tn, cluster) in [(8, 1, 2), (9, 3, 0), (16, 3, 0), (17, 5, -2), (24, 5, -2)] {
        let (mut b, ms) = duel(m, plain(), dist);
        let shot = weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap();
        assert_eq!(shot.0, tn, "{dist}: the computer helps");
        assert_eq!(declared_aim(&b, &ms[0], &ms[1], 0, LOC_LT as u8, 1, shot.0, false, false), AimedShot::None);
        let want = expected_cluster_hits(30, cluster);
        assert_eq!(HAG30.expected_damage_on_hit_with_mod(i32::from(dist), 0), want);
        assert_eq!(cluster_mod_of(&mut b, &ms, 0), cluster, "{dist}");
    }
    // The rifle explodes, its ammunition does not.
    let mut hit = m;
    apply_single_crit(&Board::new_flat(8, 8), &mut hit, LOC_RT, 0, false, &mut Rng::new(seed(2)));
    assert!(m.internal[LOC_RT] - hit.internal[LOC_RT] >= 13);
    assert_eq!(HAG30.ammo_explosion_dmg_per_shot(), 0);
}

// Core pp.200, 252. MegaMek fires it before the other weapons; the programs drop it from a firing turn, as TAG.
#[test]
fn light_tag() {
    check(&[(LightTAG, 0, [0; 3], 0, [3, 6, 9], 1, 0, 0), (TAG, 0, [0; 3], 0, [5, 9, 15], 1, 0, 0)]);
    for (name, w, reach) in [("CLLightTAG", LightTAG, 9), ("CLTAG", TAG, 15), ("ISTAG", TAG, 15)] {
        let m = read(&[], &[(LOC_RT, name, 1)]).unwrap();
        assert!(m.has_tag && m.weapons[0].wtype == w && w.is_tag());
        for dist in [reach, reach + 1] {
            let (b, ms) = duel(m, plain(), dist);
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).is_some(), dist == reach, "{name} {dist}");
        }
    }
}

// Core pp.96, 184, 248.
#[test]
fn improved_heavy_gauss_rifle() {
    check(&[(ImprovedHeavyGaussRifle, 2, [22; 3], 3, [6, 12, 19], 11, 4, 0)]);
    let m = read(&[], &[(LOC_RT, "ISImprovedHeavyGaussRifle", 11), (LOC_LT, "ISImprovedHeavyGauss Ammo", 1)]).unwrap();
    assert_eq!((m.num_weapons, m.ammo[0].wtype, m.ammo[0].shots), (1, ImprovedHeavyGaussRifle, 4));
    let mut hit = m;
    apply_single_crit(&Board::new_flat(8, 8), &mut hit, LOC_RT, 0, false, &mut Rng::new(seed(2)));
    assert!(hit.weapons[0].destroyed && hit.internal[LOC_RT] == 0, "22 points, 20 of them count");
}

// Core pp.127, 182, 185, 200, 249.
#[test]
fn variable_speed_pulse_lasers() {
    check(&[
        (SmallVSPLaser, 3, [5, 4, 3], 0, [2, 4, 6], 1, 0, -1), (MediumVSPLaser, 7, [9, 7, 5], 0, [2, 5, 9], 2, 0, -1),
        (LargeVSPLaser, 10, [11, 9, 7], 0, [4, 8, 15], 4, 0, -1),
    ]);
    for (name, slots, w) in [("ISSmallVSPLaser", 1, SmallVSPLaser), ("ISMediumVSPLaser", 2, MediumVSPLaser), ("ISLargeVSPLaser", 4, LargeVSPLaser)] {
        let mut m = read(&[], &[(LOC_RT, name, slots), (LOC_LT, "ISTargetingComputer", 2)]).unwrap();
        assert!(m.weapons[0].wtype == w && w.is_pulse());
        let s = w.spec();
        for (dist, tn, damage) in [(s.short_range, 1, w.damage_at_range(1)), (s.med_range, 4, w.damage_at_range(s.med_range)), (s.long_range, 7, s.damage)] {
            m.has_targeting_computer = false;
            let (b, mut ms) = duel(m, plain(), dist as i16);
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap().0, tn.max(1), "{name} {dist}: Gunnery 4");
            // The computer helps, but never an aim (p.200).
            ms[0].has_targeting_computer = true;
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap().0, tn - 1);
            assert_eq!(declared_aim(&b, &ms[0], &ms[1], 0, LOC_LT as u8, 1, tn - 1, false, false), AimedShot::None);
            assert_eq!(w.damage_from(dist, false), damage);
        }
        // Under water each shot counts as one bracket farther.
        assert_eq!([w.range_modifier_env(1, true), w.range_modifier_env(s.med_range, true), w.range_modifier_env(s.long_range, true)], [Some(1), Some(4), None]);
        assert_eq!([w.damage_from(1, true), w.damage_from(s.med_range, true)], [w.damage_at_range(s.med_range), s.damage]);
    }
}

fn atm9(bins: &[&'static str]) -> Mech {
    let mut put = vec![(LOC_RT, "CLATM9", 4)];
    put.extend(bins.iter().map(|b| (LOC_LT, *b, 1)));
    read(&[], &put).unwrap()
}
const ATM9_BINS: [&str; 3] = ["Clan Ammo ATM-9", "Clan Ammo ATM-9 ER", "Clan Ammo ATM-9 HE"];

fn mml7(bins: &[&'static str]) -> Mech {
    let mut put = vec![(LOC_RT, "ISMML7", 4)];
    put.extend(bins.iter().map(|b| (LOC_LT, *b, 1)));
    read(&[], &put).unwrap()
}
const MML7_BINS: [&str; 2] = ["IS Ammo MML-7 LRM", "IS Ammo MML-7 SRM"];

/// The load that weapon 0 of `m` fires at a fresh target `dist` hexes ahead.
fn fired(m: Mech, dist: i16) -> Option<WeaponType> {
    let (b, mut ms) = duel(m, plain(), dist);
    let d = crate::bot::choose_weapon_declaration(&b, &ms, 0);
    let d = crate::loads::commit(&mut ms, d);
    assert!(d.other_load.is_none());
    (d.weapon_mask & 1 == 1).then(|| ms[0].weapons[0].wtype)
}

// Core pp.70, 72, 186, 200, 252 and E33.
#[test]
fn advanced_tactical_missiles() {
    for (n, [std, er, he], heat, slots, shots) in [
        (3, [ATM3, ATM3ER, ATM3HE], 2, 2, 20), (6, [ATM6, ATM6ER, ATM6HE], 4, 3, 10), (9, [ATM9, ATM9ER, ATM9HE], 6, 4, 7),
        (12, [ATM12, ATM12ER, ATM12HE], 8, 5, 5),
    ] {
        check(&[
            (std, heat, [2; 3], 4, [5, 10, 15], slots, shots, 0), (er, heat, [1; 3], 4, [9, 18, 27], slots, shots, 0),
            (he, heat, [3; 3], 0, [3, 6, 9], slots, shots, 0),
        ]);
        for (w, damage) in [(std, 2), (er, 1), (he, 3)] {
            let s = w.spec();
            assert_eq!((s.cluster_rack, s.cluster_group, s.cluster_mod, s.is_clan), (n, 6, 2, true));
            assert_eq!(w.ammo_explosion_dmg_per_shot(), u32::from(n) * damage);
            assert_eq!(w.loads(), &[std, er, he]);
        }
    }
    let m = atm9(&ATM9_BINS);
    assert_eq!(m.ammo[..3].iter().map(|b| (b.wtype, b.shots)).collect::<Vec<_>>(), [(ATM9, 7), (ATM9ER, 7), (ATM9HE, 7)]);
    for (load, w, ranges) in [(0, ATM9, 15), (1, ATM9ER, 27), (2, ATM9HE, 9)] {
        let (mut b, mut ms) = duel(m, plain(), 5);
        assert!(ms[0].set_load(0, load) && ms[0].weapons[0].wtype == w && !ms[0].set_load(0, 3));
        assert_eq!(cluster_mod_of(&mut b, &ms, 0), 2);
        ms[1].has_ecm = true;
        assert_eq!(cluster_mod_of(&mut b, &ms, 0), 0, "hostile ECM");
        for (dist, reached) in [(ranges, true), (ranges + 1, false)] {
            let (b, mut ms) = duel(m, plain(), dist);
            ms[0].set_load(0, load);
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).is_some(), reached, "{w:?} {dist}");
        }
    }
}

#[test]
fn the_missiles_an_atm_fires() {
    let m = atm9(&ATM9_BINS);
    for (dist, want) in [(2, ATM9HE), (5, ATM9HE), (8, ATM9), (17, ATM9ER), (25, ATM9ER)] {
        assert_eq!(fired(m, dist), Some(want), "{dist}");
    }
    for (dist, want) in [(2, ATM9HE), (6, ATM9HE), (17, ATM9ER), (25, ATM9ER)] {
        assert_eq!(crate::loads::at_distance(&m, dist).weapons[0].wtype, want, "{dist}");
    }
    assert_eq!(m.reach(0), 27);
    // Only what it carries, and what is left.
    let mut m = atm9(&ATM9_BINS[..1]);
    assert_eq!((fired(m, 2), fired(m, 17), m.reach(0)), (Some(ATM9), None, 15));
    assert!(m.set_rounds(0, 2) && !m.set_rounds(0, 3));
    m.settle_loads();
    assert_eq!((m.weapons[0].wtype, m.ammo[0].wtype, m.ammo[0].munition), (ATM9HE, ATM9HE, Munition::Standard));
    let mut m = atm9(&ATM9_BINS);
    m.ammo[2].shots = 0;
    assert_ne!(fired(m, 2), Some(ATM9HE));
    // Two launchers do not share a last round.
    let mut m = read(&[], &[(LOC_RT, "CLATM9", 8), (LOC_LT, ATM9_BINS[0], 1), (LOC_LT, ATM9_BINS[2], 1)]).unwrap();
    m.ammo[1].shots = 1;
    let (b, mut ms) = duel(m, plain(), 3);
    let d = crate::bot::choose_weapon_declaration(&b, &ms, 0);
    crate::loads::commit(&mut ms, d);
    assert_eq!(d.weapon_mask, 3);
    assert_eq!(ms[0].weapons[..2].iter().filter(|w| w.wtype == ATM9HE).count(), 1);
}

// Core pp.62, 70, 72, 186, 250.
#[test]
fn multi_missile_launchers() {
    for (n, lrm, srm, heat, slots, shots) in [
        (3, MML3, MML3SRM, 2, 2, [40, 33]), (5, MML5, MML5SRM, 3, 3, [24, 20]), (7, MML7, MML7SRM, 4, 4, [17, 14]), (9, MML9, MML9SRM, 5, 5, [13, 11]),
    ] {
        check(&[(lrm, heat, [1; 3], 6, [7, 14, 21], slots, shots[0], 0), (srm, heat, [2; 3], 0, [3, 6, 9], slots, shots[1], 0)]);
        for (w, group, damage) in [(lrm, 5.min(n), 1), (srm, 2, 2)] {
            let s = w.spec();
            assert_eq!((s.cluster_rack, s.cluster_group, s.cluster_mod, s.is_lrm, s.is_srm), (n, group, 0, w == lrm, w == srm));
            assert_eq!(w.ammo_explosion_dmg_per_shot(), u32::from(n) * damage);
        }
    }
    let m = mml7(&MML7_BINS);
    for (dist, want) in [(2, MML7SRM), (6, MML7SRM), (10, MML7), (20, MML7)] {
        assert_eq!(fired(m, dist), Some(want), "{dist}");
        assert_eq!(crate::loads::at_distance(&m, i32::from(dist)).weapons[0].wtype, want, "{dist}");
    }
    assert_eq!((fired(mml7(&MML7_BINS[1..]), 10), fired(mml7(&MML7_BINS[1..]), 9)), (None, Some(MML7SRM)));
    assert_eq!(fired(mml7(&MML7_BINS[..1]), 2), Some(MML7), "at the minimum range");
    // Indirect fire is for the LRMs, which the launcher holds between two shots.
    assert!(m.weapons[0].wtype == MML7 && crate::bot::has_ready_lrm(&m));
    let (mut b, mut ms) = duel(m, plain(), 9);
    b.get_mut(crate::hex::Coord::new(6, 24)).elevation = 6;
    let mut spotter = plain();
    (spotter.id, spotter.pos) = (12, crate::hex::Coord::new(10, 21));
    ms.push(spotter);
    for (load, legal) in [(0, true), (1, false)] {
        ms[0].set_load(0, load);
        assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).map(|s| s.2), legal.then_some(true));
    }
}

// Core p.197: Artemis IV guides both kinds of missiles if both are made for it.
#[test]
fn artemis_iv_on_a_multi_missile_launcher() {
    let guided = |bins: [&'static str; 2]| read(&[], &[(LOC_RT, "ISMML7", 4), (LOC_RT, "ISArtemisIV", 1), (LOC_LT, bins[0], 1), (LOC_LT, bins[1], 1)]);
    let m = guided(["IS Ammo MML-7 LRM Artemis-capable", "IS Ammo MML-7 SRM Artemis-capable"]).unwrap();
    for load in 0..2 {
        let (mut b, mut ms) = duel(m, plain(), 7);
        ms[0].set_load(0, load);
        assert_eq!(cluster_mod_of(&mut b, &ms, 0), 2);
    }
    assert!(guided(["IS Ammo MML-7 LRM Artemis-capable", MML7_BINS[1]]).is_err());
    assert!(!guided(MML7_BINS).unwrap().weapons[0].has_artemis_iv);
}

// Core pp.96, 102-103, 127, 189, 200.
#[test]
fn plasma_weapons() {
    check(&[(PlasmaRifle, 10, [10; 3], 0, [5, 10, 15], 2, 10, 0), (ClanPlasmaCannon, 7, [0; 3], 0, [6, 12, 18], 1, 10, 0)]);
    for (gun, slots, bin, w, heat, damage) in [
        ("ISPlasmaRifle", 2, "ISPlasmaRifleAmmo", PlasmaRifle, 1..=6, 10), ("CLPlasmaCannon", 1, "CLPlasmaCannonAmmo", ClanPlasmaCannon, 2..=12, 0),
    ] {
        let m = read(&[], &[(LOC_RT, gun, slots), (LOC_LT, bin, 1)]).unwrap();
        assert!(m.weapons[0].wtype == w && w.is_energy() && w.uses_targeting_computer());
        assert_eq!((m.ammo[0].wtype, m.ammo[0].shots, w.ammo_explosion_dmg_per_shot()), (w, 10, 0));
        assert!(!m.has_live_ammo());
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..600 {
            let (mut b, mut ms) = duel(m, plain(), 5);
            let mut d = WeaponDeclaration::hold(0);
            (d.target_idx, d.weapon_mask) = (1, 1);
            resolve_weapon_phase(&mut b, &mut ms, &[d], &mut Rng::new(seed));
            assert_eq!(ms[0].ammo[0].shots, 9);
            assert_eq!(ms[0].total_damage_dealt > 0, ms[1].outside_heat > 0 && damage > 0);
            if ms[1].outside_heat > 0 {
                seen.insert(ms[1].outside_heat);
                let left = |m: &Mech| m.total_armor() + m.total_internal();
                // More goes with a limb that is blown off.
                let lost = left(&plain()) - left(&ms[1]);
                assert!(lost == damage || damage > 0 && lost > damage);
                assert!(ms[1].crit_hit == plain().crit_hit || damage > 0);
            }
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), heat.collect::<Vec<u8>>());
    }
}

/// Core pp.66, 183: a flamer hit that strikes partial cover, a hill or the water of Depth 1, brings neither damage nor heat.
#[test]
fn a_flamer_hit_on_cover_does_not_heat() {
    let m = read(&[], &[(LOC_RT, "Flamer", 1)]).unwrap();
    for wet in [false, true] {
        let (mut heated, mut covered) = (0, 0);
        for seed in 0..600 {
            let (mut b, mut ms) = duel(m, plain(), 2);
            if wet {
                b.get_mut(ms[1].pos).water = 1;
            } else {
                let between = ms[1].pos.neighbor(ms[1].pos.direction_to(ms[0].pos));
                b.get_mut(between).elevation = 1;
            }
            let (_, cover, _) = weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap();
            assert!(cover);
            let mut d = WeaponDeclaration::hold(0);
            (d.target_idx, d.weapon_mask) = (1, 1);
            resolve_weapon_phase(&mut b, &mut ms, &[d], &mut Rng::new(seed));
            assert_eq!(ms[1].outside_heat > 0, ms[1].alive && ms[0].total_damage_dealt > 0, "seed {seed}");
            heated += i32::from(ms[1].outside_heat == crate::fire_smoke::FLAMER_HEAT);
            covered += i32::from(ms[1].outside_heat == 0);
        }
        assert!(heated > 100 && covered > 50, "{heated} {covered}");
    }
}

/// Core pp.102-106: heat counts from where the target ends the turn, and more where it does harm.
#[test]
fn the_worth_of_heat() {
    let b = Board::new_flat(13, 30);
    let worth = |w, t: &Mech| crate::heat_worth::of(&b, w, t);
    let gun = |sinks: &'static str| read(&[("heat sinks", sinks)], &[(LOC_RT, "PPC", 3), (LOC_LT, "PPC", 3), (LOC_RA, "Medium Laser", 1)]).unwrap();
    let hot = gun("10 Single");
    assert_eq!(worth(MediumLaser, &hot), 0.0);
    let (rifle, cannon) = (worth(PlasmaRifle, &hot), worth(ClanPlasmaCannon, &hot));
    assert!(0.5 < rifle && rifle < cannon && cannon < 12.0, "{rifle} {cannon}");
    // Heat sinks to spare take it.
    assert_eq!(worth(ClanPlasmaCannon, &plain()), 0.0, "ten sinks, no guns");
    // A Mek that is hot already, and one with ammunition that can explode.
    let mut hotter = hot;
    hotter.heat = 26;
    assert!(worth(ClanPlasmaCannon, &hotter) > 1.5 * cannon, "{} {cannon}", worth(ClanPlasmaCannon, &hotter));
    let mut armed = read(&[], &[(LOC_RT, "PPC", 3), (LOC_LT, "PPC", 3), (LOC_RA, "Medium Laser", 1), (LOC_LT, "IS Ammo AC/20", 1)]).unwrap();
    armed.heat = 26;
    assert!(worth(ClanPlasmaCannon, &armed) > 1.2 * worth(ClanPlasmaCannon, &hotter));
    // No more than 15 points a turn come from outside.
    let mut soaked = hot;
    soaked.outside_heat = 15;
    assert_eq!(worth(ClanPlasmaCannon, &soaked), 0.0);
}

#[test]
fn a_plasma_cannon_is_fired_at_a_hot_target() {
    let m = read(&[], &[(LOC_RT, "CLPlasmaCannon", 1), (LOC_LT, "CLPlasmaCannonAmmo", 1)]).unwrap();
    let hot = read(&[], &[(LOC_RT, "PPC", 3), (LOC_LT, "PPC", 3), (LOC_RA, "Medium Laser", 1)]).unwrap();
    for (target, fires) in [(hot, true), (plain(), false)] {
        let (b, ms) = duel(m, target, 5);
        assert_eq!(crate::bot::choose_weapon_declaration(&b, &ms, 0).weapon_mask != 0, fires);
    }
}

fn arm(name: &'static str, slots: usize) -> Mech {
    read(&[], &[(LOC_RA, "Lower Arm Actuator", 1), (LOC_RA, "Hand Actuator", 1), (LOC_RA, name, slots)]).unwrap()
}

fn swing(kind: PhysicalKind, table: PhysTable) -> PhysicalDeclaration {
    PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind, physical_twist: 0, table, x6: Default::default() }
}

/// Adjacent units, unit 1 on the hex ahead of unit 0, `up` levels higher.
fn beside(a: Mech, up: i8) -> (Board, Vec<Mech>) {
    let (mut b, ms) = duel(a, plain(), 1);
    b.get_mut(ms[1].pos).elevation = up;
    (b, ms)
}

// Core pp.77, 81-82, 97, 194-196: 55 tons, Piloting 5.
#[test]
fn physical_weapons() {
    use PhysTable::{Full, Kick, Punch};
    for (name, w, tn, damage) in [
        ("Hatchet", MeleeWeapon::Hatchet, 4, 11), ("Sword", MeleeWeapon::Sword, 3, 7), ("Mace", MeleeWeapon::Mace, 6, 14),
        ("Retractable Blade", MeleeWeapon::RetractableBlade, 3, 6),
    ] {
        let m = arm(name, 4);
        assert_eq!((m.melee_weapon, m.melee_damage(1), m.piloting), ([MeleeWeapon::None, w, MeleeWeapon::None], damage, 5), "{name}");
        let (mut b, ms) = beside(m, 0);
        let hit = |ms: &[Mech], b: &Board, table| melee_to_hit_on(b, &ms[0], &ms[1], 1, 0, table);
        assert_eq!([Full, Punch, Kick].map(|t| hit(&ms, &b, t)), [Some(tn), Some(tn + 4), Some(tn + 4)], "{name}");
        for up in [-1, 1] {
            let (mut b, ms) = beside(m, up);
            assert_eq!([Full, Punch, Kick].map(|t| hit(&ms, &b, t)), [Some(tn), None, None], "{name}: the level gives the table");
        }
        let (high, mut down) = beside(m, 1);
        down[1].prone = true;
        assert_eq!([Full, Punch].map(|t| hit(&down, &high, t)), [Some(tn - 2), Some(tn + 2)]);
        // Actuators: +2 each for the upper and lower arm, never less damage.
        let mut hurt = ms.clone();
        hurt[0].arm_upper_hit[1] = true;
        hurt[0].arm_has_lower[1] = false;
        assert_eq!((hit(&hurt, &b, Full), hurt[0].melee_damage(1)), (Some(tn + 4), damage));
        // A destroyed hand bars all but the blade; one missing by design none.
        let mut lost = ms.clone();
        lost[0].arm_has_hand[1] = false;
        assert_eq!(hit(&lost, &b, Full), (name == "Retractable Blade").then_some(tn));
        let handless = read(&[], &[(LOC_RA, name, 4)]).unwrap();
        let (_, bare) = beside(handless, 0);
        assert_eq!(hit(&bare, &b, Full), Some(tn + 2), "no lower arm either");
        for bar in [|m: &mut Mech| m.arm_shoulder_hit[1] = true, |m: &mut Mech| m.arm_fired_this_turn[1] = true, |m: &mut Mech| m.arms_reversed = true] {
            let mut no = ms.clone();
            bar(&mut no[0]);
            assert_eq!(hit(&no, &b, Full), None);
        }
        // The first critical hit destroys it.
        let mut broken = m;
        apply_single_crit(&b, &mut broken, LOC_RA, 4, false, &mut Rng::new(1));
        assert_eq!(broken.melee_weapon[1], MeleeWeapon::None);
        // A hit makes the target roll for nothing, and strikes the called table.
        for (table, heads, legs) in [(Full, true, true), (Punch, true, false), (Kick, false, true)] {
            let mut struck = [0u32; 8];
            for seed in 0..500 {
                let mut after = ms.clone();
                after[1].armor = [60; 11];
                resolve_physical_phase(&mut b, &mut after, &[swing(PhysicalKind::MeleeRight, table)], &mut Rng::new(seed));
                assert!(!after[1].prone && !after[0].prone, "{name}: neither a hit nor a miss forces a roll");
                (0..8).filter(|&l| after[1].armor[l] < 60).for_each(|l| struck[l] += u32::from(60 - after[1].armor[l] == damage));
            }
            assert_eq!((struck[LOC_HD] > 0, struck[LOC_LL] + struck[LOC_RL] > 0), (heads, legs), "{name} {table:?}");
        }
    }
    assert!(read(&[], &[(LOC_RT, "Hatchet", 4)]).is_err());
    assert!(read(&[], &[(LOC_RA, "Hatchet", 4), (LOC_RA, "Sword", 4)]).is_err());
}

#[test]
fn claws() {
    let two = read(&[], &[(LOC_RA, "ISClaw", 4), (LOC_LA, "ISClaw", 4)]).unwrap();
    assert_eq!((two.claw, two.punch_damage(0), arm("ISClaw", 4).punch_damage(0)), ([true; 2], 4, 3), "halved without a lower arm");
    let (b, ms) = beside(two, 0);
    // No lower arm: +2, and half damage. No penalty for the hand.
    assert_eq!(punch_to_hit_with_twist(&b, &ms[0], &ms[1], 0, 0), Some(7));
    let one = arm("ISClaw", 4);
    let (_, ms) = beside(one, 0);
    assert_eq!((punch_to_hit_with_twist(&b, &ms[0], &ms[1], 1, 0), one.punch_damage(1)), (Some(5), 8));
    let mut down = ms.clone();
    down[1].prone = true;
    assert_eq!(punch_to_hit_with_twist(&b, &down[0], &down[1], 1, 0), None);
    // A club is at +2 for it.
    let mut club = ms.clone();
    (club[0].arm_has_lower, club[0].arm_has_hand) = ([true; 2], [true, false]);
    club[0].melee_weapon[HELD] = MeleeWeapon::Club;
    assert_eq!(melee_to_hit(&b, &club[0], &club[1], HELD, 0), Some(6));
}

/// The value decides between a weapon, its tables, a kick and punches.
#[test]
fn the_physical_attack_a_bot_makes() {
    let best = |a: Mech, change: &dyn Fn(&mut Vec<Mech>)| {
        let (b, mut ms) = beside(a, 0);
        change(&mut ms);
        let d = crate::bot::choose_physical_declaration(&b, &ms, 0);
        (d.kind, d.table)
    };
    use PhysicalKind::*;
    // 11 points at 4+ against a kick of 11 at 4+ that makes the target roll: the kick. With a damaged leg the hatchet.
    assert_eq!(best(arm("Hatchet", 4), &|_| ()).0, Kick);
    assert_eq!(best(arm("Hatchet", 4), &|ms| ms[0].leg_upper_lower_hits[0] = 1), (MeleeRight, PhysTable::Full));
    // A prone target takes no roll: the mace's 14 points at 4+.
    assert_eq!(best(arm("Mace", 5), &|ms| ms[1].prone = true).0, MeleeRight);
    // Legs without armour against a skilled pilot: the Kick table is worth its +4.
    let called = best(arm("Hatchet", 4), &|ms| {
        ms[0].piloting = 0;
        ms[0].leg_upper_lower_hits[0] = 1;
        ms[1].armor = [60; 11];
        (ms[1].armor[LOC_LL], ms[1].armor[LOC_RL]) = (0, 0);
        (ms[1].internal[LOC_LL], ms[1].internal[LOC_RL]) = (6, 6);
    });
    assert_eq!(called, (MeleeRight, PhysTable::Kick));
}

/// Physical target numbers and damage of the cases in TN_CASES (attacker|target|flags), for a comparison with MegaMek.
#[test]
#[ignore]
fn print_physical_numbers() {
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").unwrap());
    let load = |rel: &str| crate::mtf::parse_mtf_str(&std::fs::read_to_string(root.join(rel)).unwrap(), 0, 0).unwrap();
    for case in std::fs::read_to_string(std::env::var("TN_CASES").unwrap()).unwrap().lines() {
        let f: Vec<&str> = case.split('|').collect();
        let has = |c: char| f[2].contains(c);
        let (mut b, mut ms) = duel(load(f[0]), load(f[1]), 1);
        if has('w') {
            (ms[0].move_mode, ms[0].hexes_moved) = (MoveMode::Walk, 3);
        }
        if has('r') {
            (ms[1].move_mode, ms[1].hexes_moved) = (MoveMode::Run, 6);
        }
        b.get_mut(ms[1].pos).elevation = i8::from(has('U'));
        b.get_mut(ms[0].pos).elevation = i8::from(has('D'));
        b.get_mut(ms[1].pos).water = u8::from(has('W'));
        b.get_mut(ms[0].pos).water = u8::from(has('V'));
        ms[1].prone = has('p');
        for (flag, loc, slot) in [('u', LOC_LA, CritSlot::UpperArm), ('l', LOC_RA, CritSlot::LowerArm), ('a', LOC_RA, CritSlot::Hand), ('s', LOC_LA, CritSlot::Shoulder)] {
            if let Some(k) = ms[0].crits[loc].iter().position(|&c| has(flag) && c == slot) {
                apply_single_crit(&b, &mut ms[0], loc, k, false, &mut Rng::new(1));
            }
        }
        let show = |tn: Option<i32>, d: u8| tn.map_or("x".to_string(), |tn| format!("{tn}/{d}"));
        let mut out = format!("PN {case}");
        for arm in 0..2 {
            out += &format!("\tP{arm}={}", show(punch_to_hit_with_twist(&b, &ms[0], &ms[1], arm, 0), ms[0].punch_damage(arm)));
        }
        for arm in (0..2).filter(|&k| ms[0].melee_weapon[k] != MeleeWeapon::None) {
            for (n, t) in [("F", PhysTable::Full), ("P", PhysTable::Punch), ("K", PhysTable::Kick)] {
                out += &format!("\tW{arm}{n}={}", show(melee_to_hit_on(&b, &ms[0], &ms[1], arm, 0, t), ms[0].melee_damage(arm)));
            }
        }
        println!("{out}");
    }
}

// Core pp.180, 192, 197, 200.
#[test]
fn artemis_v() {
    let carrier = |bin: &'static str| read(&[("techbase", "Clan")], &[(LOC_RT, "CLLRM10", 1), (LOC_RT, "CLArtemisV", 2), (LOC_LT, bin, 1)]);
    let m = carrier("Clan Ammo LRM-10 (Clan) Artemis V-capable").unwrap();
    assert!(m.weapons[0].artemis_v && !m.weapons[0].has_artemis_iv);
    assert_eq!(m.crits[LOC_RT][1..3], [CritSlot::ArtemisV(0); 2]);
    let (mut b, ms) = duel(m, plain(), 7);
    assert_eq!((weapon_to_hit_full(&mut b, &ms, 0, 1, 0, 0, false).unwrap().0, cluster_mod_of(&mut b, &ms, 0)), (3, 3));
    // Hostile ECM at the target or at the shooter takes both.
    for (who, x) in [(1, 0), (2, 1)] {
        let mut ms = ms.clone();
        let mut e = plain();
        (e.id, e.team, e.pos) = (12, 1, crate::hex::Coord::new(6 + x, 28));
        ms.push(e);
        ms[who].has_ecm = true;
        let got = (weapon_to_hit_full(&mut b, &ms, 0, 1, 0, 0, false).unwrap().0, cluster_mod_of(&mut b, &ms, 0));
        assert_eq!(got, (4, 0), "suite on {who}");
    }
    // One critical hit on either slot ends it. Other missiles gain nothing.
    let mut hit = ms.clone();
    apply_single_crit(&b, &mut hit[0], LOC_RT, 2, false, &mut Rng::new(1));
    assert_eq!((weapon_to_hit_full(&mut b, &hit, 0, 1, 0, 0, false).unwrap().0, cluster_mod_of(&mut b, &hit, 0)), (4, 0));
    let standard = carrier("Clan Ammo LRM-10").unwrap();
    assert!(!standard.weapons[0].artemis_v);
    // E26 requires a mixed sheet for this Clan launcher on an Inner Sphere chassis.
    // Artemis IV still cannot guide its Artemis V rounds.
    let slots = [(LOC_RT, "CLLRM10", 1), (LOC_RT, "CLArtemisIV", 1), (LOC_LT, "Clan Ammo LRM-10 (Clan) Artemis V-capable", 1)];
    assert!(read(&[], &slots).is_err());
    let four = read(&[("techbase", "Mixed (IS Chassis)")], &slots).unwrap();
    assert!(!four.weapons[0].guided());
}

/// The caches of the planners tell targets apart by these: movement heat changes what a plasma hit is worth.
#[test]
fn movement_heat_counts_for_plasma() {
    let b = Board::new_flat(13, 30);
    let mut t = read(&[], &[(LOC_RT, "PPC", 3), (LOC_LT, "PPC", 3), (LOC_RA, "Medium Laser", 1)]).unwrap();
    t.heat = 12;
    let still = crate::heat_worth::of(&b, ClanPlasmaCannon, &t);
    t.movement_heat = 5;
    assert_ne!(still, crate::heat_worth::of(&b, ClanPlasmaCannon, &t));
}
