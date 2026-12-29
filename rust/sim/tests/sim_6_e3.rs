//! E3: missile guidance that can be switched off, launchers with Artemis and other missiles, who fires indirectly, and bins of
//! several munitions. ATM, MML, LB-X and Artemis themselves are main's: `batch_three_checks.rs`, `new_design_checks.rs`.
use bot_sim::combat::{self, WeaponDeclaration, BIN_AUTO};
use bot_sim::equipment_switches::{EquipmentSwitches, ELECTRONICS_OFF};
use bot_sim::ecm6::EcmFlags;
use bot_sim::fire6;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{questions, Question, Step};
use bot_sim::{alternating_turns, equipment_rules, guidance, phase_history};

fn unit(team: u8, guns: &[(WeaponType, usize)], bins: &[(WeaponType, Munition, u16)]) -> Mech {
    let mut m = Mech::new_empty(team, team, 255, "E3", 50, 1000, false, EngineType::Standard, false, 4, 0, 20, [20; 11], [true; 2], [true; 2]);
    for &(w, loc) in guns {
        m.add_weapon(w, loc, false).unwrap();
    }
    for (i, &(w, munition, shots)) in bins.iter().enumerate() {
        m.add_ammo(w, LOC_LT, 1);
        (m.ammo[i].munition, m.ammo[i].shots) = (munition, shots);
    }
    m
}

/// An LRM 10 with an Artemis system of this kind and these bins.
fn guided(five: bool, bins: &[Munition]) -> Mech {
    let bins: Vec<_> = bins.iter().map(|&m| (WeaponType::LRM10, m, 12)).collect();
    let mut m = unit(0, &[(WeaponType::LRM10, LOC_RT)], &bins);
    (m.weapons[0].has_artemis_iv, m.weapons[0].artemis_v) = (!five, five);
    fire6::mark_mixed(&mut m);
    m
}

fn field(mut a: Mech, dist: i16) -> (Board, Vec<Mech>) {
    let mut b = unit(1, &[], &[]);
    (a.pos, a.facing) = (Coord::new(4, 35), 0);
    (b.pos, b.facing) = (Coord::new(4, 35 - dist), 3);
    let mut ms = vec![a, b];
    combat::begin_round(&mut ms);
    (Board::new_flat(16, 40), ms)
}

fn shoot(mask: u32) -> WeaponDeclaration {
    WeaponDeclaration { target_idx: 1, weapon_mask: mask, ..WeaponDeclaration::hold(0) }
}

// E3-R2
#[test]
fn a_system_that_is_off_guides_nothing() {
    for (five, bonus, easier) in [(false, 2, 0), (true, 3, 1)] {
        let capable = if five { Munition::ArtemisV } else { Munition::ArtemisIv };
        let (b, mut ms) = field(guided(five, &[capable]), 10);
        let seen = |ms: &[Mech]| (guidance::cluster_mod(&b, ms, &ms[0], 0, &ms[1], false),
            combat::weapon_to_hit_full(&b, ms, 0, 1, 0, 0, false).unwrap().0);
        let (on, tn) = seen(&ms);
        assert_eq!(on, bonus);
        assert_eq!(guidance::cluster_mod_in(&ms[0], 0, true, EcmFlags::NONE), 0, "indirect");
        assert_eq!(guidance::cluster_mod_in(&ms[0], 0, false, true.into()), 0, "hostile ECM");
        let q = Question::Guidance(0);
        assert!(questions(Step::End, EquipmentSwitches::NONE, &ms[0]).is_empty());
        assert_eq!(questions(Step::End, EquipmentSwitches::of(ELECTRONICS_OFF), &ms[0]), [q]);
        ms[0].x6_mut().mounts[0].flags |= MOUNT_FCS_OFF;
        assert_eq!(q.get(&ms[0]), 0);
        assert_eq!(seen(&ms), (0, tn + easier));
        assert!(ms[0].weapon_ready(0));
    }
}

#[test]
fn standard_missiles_from_a_guided_launcher() {
    let (b, ms) = field(guided(false, &[Munition::ArtemisIv, Munition::Standard]), 10);
    let bonus = |bin: u8| fire6::altered(&ms[0], 0, bin)
        .map_or_else(|| guidance::cluster_mod(&b, &ms, &ms[0], 0, &ms[1], false), |s| s.cluster_mod(&ms[1], false, EcmFlags::NONE));
    assert_eq!([0, 1].map(bonus), [2, 0]);
    let (_, ms) = field(guided(false, &[Munition::ArtemisIv, Munition::ArtemisIv]), 10);
    assert!(fire6::altered(&ms[0], 0, 0).is_none(), "bins alike: main's own row");
    assert!(ms[0].x6_empty() && !fire6::special(&ms[0]));
}

/// The bin that supplies the shot decides, whatever is left in the others (Core pp.192, 197).
#[test]
fn an_empty_artemis_bin_leaves_standard_missiles() {
    for (five, own) in [(false, Munition::ArtemisIv), (true, Munition::ArtemisV)] {
        let (b, ms) = field(guided(five, &[own, Munition::Standard]), 10);
        let seen = |ms: &[Mech], bin: u8| {
            let units = fire6::firing(ms, 0, 0, bin);
            let bonus = fire6::altered(&ms[0], 0, bin)
                .map_or_else(|| guidance::cluster_mod(&b, ms, &ms[0], 0, &ms[1], false), |s| s.cluster_mod(&ms[1], false, EcmFlags::NONE));
            (bonus, combat::weapon_to_hit_full(&b, &units, 0, 1, 0, 0, false).unwrap().0)
        };
        let (with, tn) = seen(&ms, 0);
        assert_eq!(with, if five { 3 } else { 2 });
        let plain = (0, tn + i32::from(five));
        assert_eq!(seen(&ms, 1), plain, "both bins have rounds");
        for lost in [false, true] {
            let mut ms = ms.clone();
            if lost { ms[0].ammo[0].destroyed = true } else { ms[0].ammo[0].shots = 0 }
            assert_eq!([BIN_AUTO, 1].map(|bin| seen(&ms, bin)), [plain; 2], "Artemis bin destroyed: {lost}");
        }
        // The standard bin empty: guided as before.
        let mut ms = ms.clone();
        ms[0].ammo[1].shots = 0;
        assert_eq!(seen(&ms, BIN_AUTO), (with, tn));
    }
}

/// Two launchers, one Artemis round: the second fires standard missiles, and both munitions are announced (Core p.190).
#[test]
fn the_second_launcher_takes_the_other_bin() {
    let mut a = unit(0, &[(WeaponType::LRM10, LOC_RT), (WeaponType::LRM10, LOC_LT)],
        &[(WeaponType::LRM10, Munition::ArtemisIv, 1), (WeaponType::LRM10, Munition::Standard, 12)]);
    a.weapons[..2].iter_mut().for_each(|w| w.has_artemis_iv = true);
    fire6::mark_mixed(&mut a);
    let (mut b, mut ms) = field(a, 10);
    let mut d = shoot(3);
    fire6::settle(&b, &ms, &mut d);
    assert_eq!((d.weapon_mask, d.bin[0], d.bin[1]), (3, 0, 1));
    assert_eq!(fire6::announced(&ms[0], &d)[..2], [0, 1]);
    assert_eq!([0, 1].map(|w| fire6::altered(&ms[0], w, d.bin[w]).is_some()), [false, true], "the second is not guided");
    combat::resolve_weapon_phase(&mut b, &mut ms, &[d], &mut Rng::new(1));
    assert_eq!((ms[0].ammo[0].shots, ms[0].ammo[1].shots), (0, 11));
}

/// An MML's bins count together: Artemis LRMs beside standard SRMs.
#[test]
fn an_mml_is_guided_by_the_bin_it_fires_from() {
    use WeaponType::{MML5, MML5SRM};
    let of = |srm: Munition| {
        let mut m = unit(0, &[(MML5, LOC_RT)], &[(MML5, Munition::ArtemisIv, 12), (MML5SRM, srm, 12)]);
        m.weapons[0].has_artemis_iv = true;
        fire6::mark_mixed(&mut m);
        [MML5, MML5SRM].map(|load| {
            m.weapons[0].wtype = load;
            fire6::altered(&m, 0, BIN_AUTO).is_some()
        })
    };
    assert_eq!((of(Munition::Standard), of(Munition::ArtemisIv)), ([false, true], [false, false]));
}

// Core p.187: no Streak LRMs, no torpedoes, no ATMs; an MML with its LRMs only.
#[test]
fn who_fires_indirectly() {
    use WeaponType::*;
    for (w, yes) in [(LRM10, true), (MML5, true), (EnhancedLRM5, true), (Thunderbolt10, true), (MML5SRM, false), (SRM6, false), (ATM9, false),
        (ClanStreakLRM10, false), (MRM20, false), (RocketLauncher15, false), (INarcBeacon, false)] {
        let mut m = unit(0, &[(w, LOC_RT)], &[]);
        assert_eq!(fire6::may_fire_indirectly(&m, 0), yes, "{w:?}");
        m.x6_mut().mounts[0].flags |= MOUNT_TORPEDO;
        assert!(!fire6::may_fire_indirectly(&m, 0));
    }
}

fn two_guns(ap: u16, standard: u16) -> Mech {
    unit(0, &[(WeaponType::AC10, LOC_RT), (WeaponType::AC10, LOC_LT)],
        &[(WeaponType::AC10, Munition::ArmorPiercing, ap), (WeaponType::AC10, Munition::Standard, standard)])
}

// E3-R3
#[test]
fn a_dry_bin_never_draws_another_munition() {
    let start = two_guns(1, 20);
    for committed in [false, true] {
        let mut m = start;
        assert_eq!(fire6::draw(&mut m, &start, 0, 0, committed), Some(true));
        assert_eq!(fire6::draw(&mut m, &start, 1, 0, committed), Some(false));
        assert_eq!((m.ammo[0].shots, m.ammo[1].shots), (0, 20));
        assert_eq!(fire6::draw(&mut m, &start, 1, 1, committed), Some(true));
        assert_eq!(m.ammo[1].shots, 19);
    }
    let plain = unit(0, &[(WeaponType::AC10, LOC_RT)], &[(WeaponType::AC10, Munition::Standard, 5)]);
    assert_eq!(fire6::draw(&mut plain.clone(), &plain, 0, BIN_AUTO, true), None, "main's own draw");
}

#[test]
fn a_settled_volley_can_be_paid() {
    let (b, ms) = field(two_guns(1, 20), 8);
    let mut d = shoot(3);
    fire6::settle(&b, &ms, &mut d);
    assert_eq!(d.weapon_mask, 3);
    let mut named = [d.bin[0], d.bin[1]];
    named.sort_unstable();
    assert_eq!(named, [0, 1], "one round of the first munition for two guns");
    assert_eq!(fire6::check_with(&ms[0], &d, &[]), Ok(()));
    (d.bin[0], d.bin[1]) = (0, 0);
    assert!(fire6::check_with(&ms[0], &d, &[]).is_err(), "promised beyond its rounds");

    let (b, ms) = field(two_guns(1, 0), 8);
    let mut d = shoot(3);
    fire6::settle(&b, &ms, &mut d);
    assert_eq!(d.weapon_mask.count_ones(), 1, "the second gun has no round");

    let (b, ms) = field(two_guns(5, 5), 8);
    for bin in [0, 1] {
        let mut d = shoot(1);
        d.bin[0] = bin;
        fire6::settle(&b, &ms, &mut d);
        assert_eq!(d.bin[0], bin, "a named bin stands");
    }
}

#[test]
fn two_guns_fire_two_munitions() {
    for seed in 0..50 {
        let (mut b, mut ms) = field(two_guns(10, 10), 7);
        let mut d = shoot(3);
        (d.bin[0], d.bin[1]) = (0, 1);
        combat::resolve_weapon_phase(&mut b, &mut ms, &[d], &mut Rng::new(seed));
        assert_eq!((ms[0].ammo[0].shots, ms[0].ammo[1].shots), (9, 9));
        assert_eq!(ms[0].weapon_heat_this_turn, 6);
    }
}

/// The munition of a shot is announced (Core pp.56, 190), its bin is not: the enemy sees the first bin with that munition.
#[test]
fn the_enemy_learns_the_munition_and_not_the_bin() {
    let ap = |shots| (WeaponType::AC10, Munition::ArmorPiercing, shots);
    let standard = |shots| (WeaponType::AC10, Munition::Standard, shots);
    let seen = |bins: &[(WeaponType, Munition, u16)], bin: u8| {
        let ms = [unit(0, &[(WeaponType::AC10, LOC_RT)], bins), unit(1, &[], &[])];
        let mut d = shoot(1);
        d.bin[0] = bin;
        alternating_turns::clear();
        alternating_turns::declare(d);
        let [own, foe] = [0, 1].map(|side| phase_history::capture_prefix(&ms, side).declared()[0].bin[0]);
        alternating_turns::clear();
        assert_eq!(own, bin, "one's own record is complete");
        (foe, (foe != BIN_AUTO).then(|| fire6::munition(&ms[0], 0, foe)))
    };
    let several = [ap(3), standard(4), ap(8), standard(9)];
    let of = |bin: u8| seen(&several, bin);
    assert_eq!([of(0).1, of(1).1], [Some(Munition::ArmorPiercing), Some(Munition::Standard)]);
    assert_eq!((of(0), of(1)), (of(2), of(3)), "nothing tells the bins of one munition apart");
    assert_eq!(seen(&[standard(3), standard(8)], 1), (BIN_AUTO, None), "bins of one munition stay private");
}

/// Bins named by the rounds left keep the munition of the shot.
#[test]
fn bins_named_later_keep_the_munition() {
    let ms = [two_guns(3, 9), unit(1, &[], &[])];
    for bin in [0u8, 1] {
        let mut d = shoot(1);
        d.bin[0] = bin;
        let named = std::mem::replace(&mut d.bin, combat::NO_BIN);
        equipment_rules::declare_bins(&ms, &mut d, equipment_rules::BinPolicy::Drain);
        fire6::keep_munitions(&ms[0], &mut d, &named);
        assert_eq!(fire6::munition(&ms[0], 0, d.bin[0]), ms[0].ammo[bin as usize].munition);
    }
}
