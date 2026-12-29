//! Against `tests/fixtures/group_d_cases.txt`: what the patched game itself did with the same sheets and the same dice
//! (arena/livebot/tools/mek_coverage/GroupDOracleTest.java).
use super::*;
use crate::combat::{apply_single_crit, resolve_weapon_phase, weapon_to_hit};
use crate::hex::Coord;

const CASES: &str = include_str!("../tests/fixtures/group_d_cases.txt");

fn design(file: &str, id: u8) -> Mech {
    let root = std::path::PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap());
    let mut m = crate::unit_file::parse(&std::fs::read_to_string(root.join(file)).unwrap(), id, id).unwrap_or_else(|e| panic!("{file}: {e:?}"));
    m.pos = Coord::new(5, 5);
    m
}

fn dice(total: u8) -> Rng {
    (1..100_000).map(Rng::new).find(|r| r.clone().roll_2d6() == total).unwrap()
}

/// As `GroupDOracleTest.state`.
fn state(m: &Mech) -> String {
    let places: String = (0..8).map(|l| format!("{},{} ", m.internal[l], m.armor[l])).collect();
    let engine = m.crits.iter().zip(&m.crit_hit).flat_map(|(c, h)| c.iter().zip(h)).filter(|(c, h)| **c == CritSlot::Engine && **h).count();
    format!("{places}{engine} {}", m.pilot_hits)
}

fn row(m: &Mech) -> String {
    format!("{},{},{},0,{}", u8::from(coolant_works(m)), coolant_level(m), u8::from(m.x6().mek_c2 & WENT_UP != 0), u8::from(coolant_damaged(m)))
}

fn cases(kind: &str) -> Vec<Vec<&'static str>> {
    let rows: Vec<Vec<&str>> = CASES.lines().map(|l| l.split('\t').collect::<Vec<_>>()).filter(|r| r[0] == kind).collect();
    assert!(!rows.is_empty(), "{kind}");
    rows
}

fn n(s: &str) -> usize { s.parse().unwrap() }

#[test]
fn the_coolant_system_as_the_game_rolls_it() {
    let b = Board::new_flat(12, 12);
    for r in cases("coolant") {
        let mut m = design(r[1], 0);
        assert!(read_coolant(&mut m, &[1, n(r[2]) as u64, n(r[3]) as u64, 0, 0]));
        m.heat = n(r[5]) as i16;
        end_phase(&b, std::slice::from_mut(&mut m), &mut dice(n(r[4]) as u8));
        // The game's level goes on past the last one that can work.
        let theirs = r[7].replacen(",5,", ",4,", 1);
        assert_eq!((m.heat.to_string().as_str(), row(&m).as_str()), (r[6], theirs.as_str()), "{r:?}");
        assert_eq!(state(&m), r[10], "{r:?}");
        let heat = |mode| crate::build6::movement_heat(&m, mode, 0).to_string();
        assert_eq!((heat(MoveMode::Walk).as_str(), heat(MoveMode::Run).as_str()), (r[8], r[9]), "{r:?}");
    }
}

#[test]
fn a_hit_on_the_coolant_system() {
    let b = Board::new_flat(12, 12);
    for r in cases("leak") {
        let mut m = design(r[1], 0);
        let (l, k) = (0..8).flat_map(|l| (0..12).map(move |k| (l, k))).find(|&(l, k)| m.crits[l][k] == CritSlot::EmergencyCoolant).unwrap();
        // The first roll of the explosion is its critical check: 4 finds none.
        apply_single_crit(&b, &mut m, l, k, false, &mut dice(4));
        assert_eq!((row(&m).as_str(), state(&m).as_str()), (r[2], r[4]), "{r:?}");
        assert_eq!(crate::build6::movement_heat(&m, MoveMode::Walk, 0).to_string(), r[3]);
        m.x6_mut().fired = true;
        assert_eq!(crate::cooling6::firing_heat(&m), 1);
        // A snapshot of the hit slot takes nothing twice, and a leak goes on.
        let before = m;
        crate::combat::live_spent_crit(&b, &mut m, l, k);
        assert!(m == before);
    }
}

#[test]
fn modules_find_their_lasers_and_change_the_shot() {
    for r in cases("laser") {
        let m = design(r[1], 0);
        let w = (0..m.num_weapons as usize).find(|&w| m.crits[n(r[2])][n(r[3])] == CritSlot::Weapon(w as u8)).unwrap();
        assert_eq!(pulses(&m, w), r[4] == "1", "{r:?}");
        if r[4] == "0" { continue; }
        assert_eq!(m.crits[n(r[5])][n(r[6])], CritSlot::PulseModule(w as u8), "{r:?}");
        for (level, hit, heat) in [(BEAM, r[7], r[8]), (PULSES, r[9], r[10])] {
            assert_eq!((crate::special6::level_mod(&m, w, level).to_string().as_str(),
                crate::special6::declared(&m, w, level).heat.to_string().as_str()), (hit, heat), "{r:?}");
        }
    }
}

#[test]
fn a_module_explodes_on_a_natural_two_of_its_own_shots() {
    let b = Board::new_flat(12, 12);
    let at = |m: &Mech, r: &[&str]| (0..m.num_weapons as usize).find(|&w| m.crits[n(r[2])][n(r[3])] == CritSlot::Weapon(w as u8));
    for r in cases("check") {
        let mut m = design(r[1], 0);
        let w = at(&m, &r).unwrap();
        check_shot(&b, &mut m, w, n(r[4]) as u8, n(r[5]) as i32, &mut Rng::new(1));
        assert_eq!((u8::from(m.weapons[w].destroyed).to_string().as_str(), state(&m).as_str()), (r[6], r[7]), "{r:?}");
    }
    for r in cases("module") {
        let mut m = design(r[1], 0);
        let CritSlot::PulseModule(w) = m.crits[n(r[2])][n(r[3])] else { panic!("{r:?}") };
        apply_single_crit(&b, &mut m, n(r[2]), n(r[3]), false, &mut Rng::new(1));
        assert_eq!((u8::from(m.weapons[w as usize].destroyed).to_string().as_str(), state(&m).as_str()), (r[4], r[5]), "{r:?}");
        assert!(!pulses(&m, w as usize));
    }
}

#[test]
fn carried_gear_can_be_hit_and_does_not_explode() {
    let b = Board::new_flat(12, 12);
    for r in cases("carried") {
        let mut m = design(r[1], 0);
        let (l, k) = (n(r[2]), n(r[3]));
        assert_eq!(m.crits[l][k], CritSlot::Inert, "{r:?}");
        apply_single_crit(&b, &mut m, l, k, false, &mut Rng::new(1));
        assert!(m.crit_hit[l][k]);
        assert_eq!(state(&m), r[5], "{r:?}");
    }
}

/// Two shots of the same laser: the pulses hit where the beam misses by two, for two more heat.
#[test]
fn a_volley_fires_in_the_mode_it_names() {
    let mut b = Board::new_flat(12, 12);
    let (mut a, mut t) = (design("XTRs/RISC/Wendigo-XR.mtf", 0), design("3039u/Raven RVN-1X.mtf", 1));
    (a.pos, a.facing, t.pos, t.facing) = (Coord::new(5, 9), 0, Coord::new(5, 3), 3);
    let w = (0..a.num_weapons as usize).find(|&w| pulses(&a, w)).unwrap();
    let tn = weapon_to_hit(&b, &a, &t, w, 0, false).unwrap().0;
    let mut hits = [0; 2];
    for seed in 0..400 {
        for level in [BEAM, PULSES] {
            let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1 << w, ..WeaponDeclaration::hold(0) };
            d.x6_mut().level[w] = level;
            assert!(crate::special6::check(&a, &d, d.weapon_mask).is_ok());
            let mut ms = [a, t];
            resolve_weapon_phase(&mut b, &mut ms, &[d], &mut Rng::new(seed));
            assert_eq!(ms[0].weapon_heat_this_turn, 5 + 2 * (level - 1));
            hits[level as usize - 1] += u32::from(ms[1].total_armor() < t.total_armor());
        }
    }
    let expected = [prob_2d6(tn), prob_2d6(tn - 2)].map(|p| p * 400.0);
    for (got, want) in hits.iter().zip(expected) { assert!((*got as f32 - want).abs() < 40.0, "{hits:?} {expected:?}"); }
    let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1 << w, ..WeaponDeclaration::hold(0) };
    d.x6_mut().level[w] = 3;
    assert!(crate::special6::check(&a, &d, d.weapon_mask).is_err());
}

/// The mode is chosen by its worth: pulses for a doubtful shot of a cool unit, the beam when it is sure to hit or the unit is hot.
#[test]
fn pulses_are_a_choice() {
    let b = Board::new_flat(14, 14);
    let (mut a, mut t) = (design("XTRs/RISC/Templar TLR1-ORISC.mtf", 0), design("3039u/Raven RVN-1X.mtf", 1));
    (a.pos, a.facing, t.pos, t.facing) = (Coord::new(5, 12), 0, Coord::new(5, 1), 3);
    let w = (0..a.num_weapons as usize).find(|&w| pulses(&a, w) && a.weapons[w].wtype.spec().heat == 12).unwrap();
    let chosen = |a: Mech, t: Mech| {
        let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1 << w, ..WeaponDeclaration::hold(0) };
        crate::special6::settle(&b, &[a, t], &mut d);
        d.x6().level[w]
    };
    a.gunnery = 4;
    a.heat = 0;
    assert_eq!(chosen(a, t), PULSES);
    let mut hot = a;
    hot.heat = 30;
    assert_eq!(chosen(hot, t), BEAM);
    let (mut sure, mut near) = (a, t);
    sure.gunnery = 1;
    near.pos = Coord::new(5, 10);
    assert_eq!(chosen(sure, near), BEAM);
}

/// The price of heat knows what the system will take off again, and what it costs when it has been used too often.
#[test]
fn heat_above_the_start_is_cheaper_with_a_fresh_system() {
    let mut m = design("XTRs/RISC/Wendigo-XR.mtf", 0);
    assert_eq!((carried(&m, 13), carried(&m, 14), carried(&m, 20)), (13, 4, 10));
    assert!(read_coolant(&mut m, &[1, 3, 1, 0, 0]));
    assert!(carried(&m, 14) > 20);
    assert!(read_coolant(&mut m, &[0, 0, 0, 0, 1]));
    assert_eq!(carried(&m, 14), 14);
    assert!(!read_coolant(&mut design("3039u/Raven RVN-1X.mtf", 0), &[1, 0, 0, 0, 0]));
}

#[test]
fn the_two_odd_sheets() {
    // 27 laser sinks, 15 of them in a slot each: a superheavy's whole sink takes one.
    let m = design("XTRs/RISC/Malice MAL-Y-SH-RISC.mtf", 0);
    assert_eq!((m.active_heat_sinks, m.sink_cooling()), (27, 54));
    let mut hit = m;
    apply_single_crit(&Board::new_flat(8, 8), &mut hit, LOC_LA, 2, false, &mut Rng::new(1));
    assert_eq!(hit.active_heat_sinks, 26);
    apply_single_crit(&Board::new_flat(8, 8), &mut hit, LOC_LA, 3, false, &mut Rng::new(1));
    assert_eq!(hit.active_heat_sinks, 25);

    let s = design("XTRs/Boondocks/Spindrift Aquatic SecurityMech SDT-1.mtf", 0);
    use crate::armour6::at;
    assert_eq!([LOC_HD, LOC_CT, LOC_LT, LOC_RT, LOC_LA, LOC_RA, LOC_LL, LOC_RL, ARMOR_CTR, ARMOR_LTR].map(|f| at(&s, f)),
        [0, 0, ARMOR_KIND_REFLECTIVE, ARMOR_KIND_REFLECTIVE, ARMOR_KIND_REACTIVE, ARMOR_KIND_REACTIVE, 0, 0, 0, ARMOR_KIND_REFLECTIVE]);
    assert_eq!(s.armor[..8], [5, 10, 6, 6, 8, 8, 7, 7]);
}

/// Core p.64: every secondary target pays +1, in the front arc too, in the value of a volley as in its resolution.
#[test]
fn a_second_target_in_front_pays_its_modifier() {
    let b = Board::new_flat(14, 14);
    let raven = "3039u/Raven RVN-1X.mtf";
    let (mut a, mut t, mut s) = (design(raven, 0), design(raven, 1), design(raven, 2));
    (t.team, s.team) = (1, 1);
    (a.pos, a.facing, t.pos, s.pos) = (Coord::new(6, 10), 0, Coord::new(6, 7), Coord::new(7, 7));
    let ms = [a, t, s];
    let w = (0..a.num_weapons as usize).find(|&w| weapon_to_hit(&b, &a, &s, w, 0, true).is_some() && !a.weapons[w].wtype.spec().uses_ammo).unwrap();
    let other = (0..a.num_weapons as usize).find(|&k| k != w && weapon_to_hit(&b, &a, &t, k, 0, false).is_some()).unwrap();
    let both = WeaponDeclaration { target_idx: 1, weapon_mask: 1 << other, secondary_target_idx: Some(2), secondary_weapon_mask: 1 << w, ..WeaponDeclaration::hold(0) };
    let first = WeaponDeclaration { secondary_target_idx: None, secondary_weapon_mask: 0, ..both };
    let alone = WeaponDeclaration { target_idx: 2, weapon_mask: 1 << w, ..first };
    let value = |d| crate::spotter_plan::value(&b, &ms, &[d]);
    let (tn, second) = (weapon_to_hit(&b, &a, &s, w, 0, false).unwrap().0, value(both) - value(first));
    let share = if crate::stealth6::true_roles() { prob_2d6(tn + 1) / prob_2d6(tn) } else { 1.0 };
    assert!((second - value(alone) * share).abs() < 0.01, "{second} {} {share}", value(alone));
}

/// The Tessen's chain whip may strike the middle leg of a tripod, which has no place among the eight locations.
#[test]
fn a_chain_whip_reaches_every_leg_of_a_tripod() {
    use crate::combat::{resolve_physical_phase, PhysicalDeclaration, PhysicalKind};
    let mut b = Board::new_flat(12, 12);
    let (mut a, mut t) = (design("XTRs/Royal Fantasy/Tessen TSN-X4R _Rapunzel_.mtf", 0), design("XTRs/RISC/'Battle Tripod' R_H3L-2X.mtf", 1));
    (a.pos, a.facing, t.pos, t.facing) = (Coord::new(5, 6), 0, Coord::new(5, 5), 3);
    let arm = (0..2).find(|&k| a.melee_weapon[k] == MeleeWeapon::ChainWhip).unwrap();
    let kind = [PhysicalKind::MeleeLeft, PhysicalKind::MeleeRight][arm];
    let mut middle = 0;
    for seed in 0..300 {
        let mut ms = [a, t];
        let d = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind, physical_twist: 0, table: crate::combat::PhysTable::Full, x6: Default::default() };
        resolve_physical_phase(&mut b, &mut ms, &[d], &mut Rng::new(seed));
        middle += u32::from(ms[1].x6().center_leg[0] < t.x6().center_leg[0]);
    }
    assert!(middle > 0);
}
