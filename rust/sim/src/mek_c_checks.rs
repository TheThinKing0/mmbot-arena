use super::*;
use crate::combat::{resolve_heat_phase, resolve_weapon_phase, weapon_to_hit, WeaponDeclaration};
use crate::hex::Coord;

fn unit(tons: u8) -> Mech {
    let mut m = Mech::new_empty(0, 0, 0, "Test", tons, 0, false, EngineType::Standard, false,
        5, 0, 10, [10; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(3, 3);
    m
}

#[test]
fn pulse_thresholds_and_lock() {
    let mut t = unit(100);
    pulse_roll(&mut t, 8);
    assert_eq!(fire_mod(&t), 0);
    pulse_roll(&mut t, 8);
    assert_eq!(fire_mod(&t), 2);
    pulse_roll(&mut t, 9);
    pulse_roll(&mut t, 4);
    assert!(locked(&t) && t.shutdown);
    let b = Board::new_flat(8, 8);
    let mut rng = Rng::new(1);
    resolve_heat_phase(&b, std::slice::from_mut(&mut t), &mut rng);
    assert!(t.shutdown && !locked(&t));
    resolve_heat_phase(&b, std::slice::from_mut(&mut t), &mut rng);
    assert!(!t.shutdown);
}

#[test]
fn missed_shots_recharge_independently() {
    let mut a = unit(50);
    let b = Board::new_flat(8, 8);
    let mut rng = Rng::new(2);
    for (i, wt) in [Tsemp, TsempOneShot, TsempRepeating].into_iter().enumerate() {
        a.add_weapon(wt, [LOC_LT, LOC_RT, LOC_LA][i], false);
        assert!(a.weapon_ready(i));
        assert!(!fired(&b, &mut a, i, 3, &mut rng));
        assert!(!a.weapon_ready(i));
    }
    assert_eq!(fire_mod(&a), 2);
    next_round(&mut a);
    assert_eq!(fire_mod(&a), 2);
    assert!(!a.weapon_ready(0) && !a.weapon_ready(1) && a.weapon_ready(2));
    next_round(&mut a);
    assert_eq!(fire_mod(&a), 0);
    assert!(a.weapon_ready(0) && !a.weapon_ready(1));
    assert!(fired(&b, &mut a, 2, 2, &mut rng));
    assert!(a.weapons[2].destroyed);
    assert_eq!(a.internal[LOC_LA], 0);
}

#[test]
fn taser_heat_and_modifiers_expire_together() {
    let b = Board::new_flat(8, 8);
    let mut t = unit(50);
    let cold = crate::cooling6::before_order(&b, &t, 0);
    let pilot = t.psr_forecast_mod();
    taser_roll(&mut t, 10);
    for turns in (1..=3).rev() {
        assert_eq!(t.x6().status().taser_turns, turns);
        assert_eq!(t.psr_forecast_mod(), pilot + 2);
        assert_eq!(crate::cooling6::before_order(&b, &t, 0), cold + 5);
        assert_eq!(fire_mod(&t), 2);
        next_round(&mut t);
    }
    assert_eq!(t.psr_forecast_mod(), pilot);
    assert_eq!(crate::cooling6::before_order(&b, &t, 0), cold);
    assert!(t.x6_empty());
    taser_roll(&mut t, 11);
    for turns in (1..=3).rev() {
        assert_eq!(t.x6().status().taser_lock, turns);
        resolve_heat_phase(&b, std::slice::from_mut(&mut t), &mut Rng::new(1));
        assert!(t.shutdown);
    }
    resolve_heat_phase(&b, std::slice::from_mut(&mut t), &mut Rng::new(1));
    assert!(!t.shutdown);
}

#[test]
fn volley_consumes_the_ammunition_and_reaches_the_victim() {
    let b = Board::new_flat(8, 8);
    for gun in [Tsemp, TsempOneShot, TsempRepeating, MekTaser] {
        let mut a = unit(50);
        a.gunnery = 0;
        a.add_weapon(gun, LOC_RT, false);
        if gun == MekTaser { a.add_ammo(gun, LOC_LT, 1); }
        let mut t = unit(50);
        t.team = 1;
        t.id = 1;
        t.pos = Coord::new(3, 2);
        assert!(weapon_to_hit(&b, &a, &t, 0, 0, false).unwrap().0 <= 2);
        let mut d = WeaponDeclaration::hold(0);
        d.target_idx = 1;
        d.weapon_mask = 1;
        let mut ms = [a, t];
        resolve_weapon_phase(&mut b.clone(), &mut ms, &[d], &mut Rng::new(42));
        assert_eq!(ms[0].weapon_heat_this_turn, gun.spec().heat);
        if gun == MekTaser {
            assert_eq!(ms[0].ammo[0].shots, 4);
            assert!(disrupted(&ms[1]));
            assert_eq!(ms[1].total_armor() + 1, t.total_armor());
        } else {
            assert_eq!(ms[1].x6().status().tsemp_hits, 1);
            assert_eq!(ms[1].total_armor(), t.total_armor());
            assert_eq!(fire_mod(&ms[0]), 2);
        }
    }
}

#[test]
fn taser_does_not_leave_half_a_pip() {
    for kind in [ARMOR_KIND_HARDENED, ARMOR_KIND_FERRO_LAMELLOR] {
        let hit = crate::armour6::HitClass::weapon(MekTaser);
        assert_eq!(crate::armour6::absorb(kind, hit, 3, false, 1), (1, 0, false));
    }
}

/// The oracle writes a fresh file each run. A missing file is an error when this test is requested.
#[test]
#[ignore = "run MekCOracleTest.java and set MEK_C_ORACLE"]
fn java_effects() {
    let rows = std::fs::read_to_string(std::env::var_os("MEK_C_ORACLE").unwrap()).unwrap();
    let armor = [0, ARMOR_KIND_HARDENED, ARMOR_KIND_FERRO_LAMELLOR, ARMOR_KIND_ABA,
        ARMOR_KIND_REACTIVE, ARMOR_KIND_REFLECTIVE, ARMOR_KIND_IMPACT_RESISTANT];
    let mut cases = std::collections::HashSet::new();
    for row in rows.lines() {
        let (op, numbers) = row.split_once(' ').unwrap();
        let n = numbers.split_whitespace().map(|v| v.parse::<u8>().unwrap()).collect::<Vec<_>>();
        assert!(cases.insert((op, n[0], n[1], n[2])));
        match op {
            "pulse" => {
                let mut m = unit(n[0]);
                m.x6_mut().set_status(Status { tsemp_hits: n[1], ..Default::default() });
                pulse_roll(&mut m, n[2]);
                assert_eq!([m.x6().status().tsemp_effect, u8::from(m.shutdown)], n[3..], "{row}");
            }
            "taser" => {
                let mut m = unit(50);
                m.x6_mut().armor_kind = armor[n[0] as usize];
                m.armor[ARMOR_CTR] = n[1];
                let kind = protection(&m, LOC_CT, true);
                m.armor[ARMOR_CTR] = 0;
                if let Some(bonus) = taser_bonus(kind) { taser_roll(&mut m, i32::from(n[2]) + bonus); }
                let x = m.x6().status();
                assert_eq!([x.taser_lock, x.taser_turns, x.taser_penalty, u8::from(x.taser_heat)], n[3..], "{row}");
            }
            _ => panic!("{row}"),
        }
    }
    assert_eq!(cases.len(), 242);
}

#[test]
#[ignore = "run MekCOracleTest.java and set MEK_C_DESIGNS and BOT_TEST_MEKS"]
fn java_designs() {
    assert!(enabled());
    let root = std::path::PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap());
    let rows = std::fs::read_to_string(std::env::var_os("MEK_C_DESIGNS").unwrap()).unwrap();
    let mut compared = 0;
    let mut seen = std::collections::HashSet::new();
    let board = Board::new_flat(12, 12);
    let mut bad = vec![];
    for row in rows.lines() {
        let (path, values) = row.split_once('\t').unwrap();
        let Ok(mut m) = crate::mtf::parse_mtf_file(root.join(path), 0, 0) else { continue };
        m.pos = Coord::new(3, 3);
        m.piloting = 5;
        m.gunnery = 4;
        let ecm = if crate::ecm6::suite_works(&m) && !crate::stealth6::silences(&m) { crate::ecm6::radius(&m) } else { 0 };
        let mut actual = vec![i32::from(m.effective_walk_mp()), 5 + m.psr_forecast_mod(), ecm, crate::probe::range(&m),
            nova_heat(&m) / 2, i32::from(m.x6().drone_os()), i32::from(m.cockpit == COCKPIT_INTERFACE),
            1 + i32::from(m.cockpit == COCKPIT_CONSOLE),
            (0..m.num_weapons as usize).filter(|&i| insulated(&m, i)).count() as i32];
        for loc in 0..8 {
            actual.extend([i32::from(m.max_internal[loc]), i32::from(m.max_armor[loc])]);
        }
        let expected: Vec<i32> = values.split_whitespace().map(|v| v.parse().unwrap()).collect();
        if actual != expected[..] { bad.push(format!("{path}: {actual:?} vs {expected:?}")); }
        if m.cockpit == COCKPIT_INTERFACE {
            for k in [2, 3] {
                let mut victim = m;
                assert_eq!(victim.crits[LOC_HD][k], CritSlot::Cockpit);
                assert!(!victim.has_destroyed_gyro());
                crate::combat::apply_single_crit(&board, &mut victim, LOC_HD, k, false, &mut Rng::new(1));
                assert!(!victim.alive && victim.pilot_hits == 6);
            }
        }
        if m.x6().drone_os() {
            let (l, k) = m.crits.iter().enumerate().find_map(|(l, slots)|
                slots.iter().position(|&c| c == CritSlot::DroneOs).map(|k| (l, k))).unwrap();
            crate::combat::apply_single_crit(&board, &mut m, l, k, false, &mut Rng::new(1));
            assert!(m.x6().drone_os() && m.crit_hit[l][k]);
            assert_eq!(i32::from(m.effective_walk_mp()), actual[0]);
            assert_eq!(5 + m.psr_forecast_mod(), actual[1]);
        }
        seen.insert(path);
        compared += 1;
    }
    eprintln!("{compared} designs compared");
    assert!(compared >= 76);
    if let Some(gained) = std::env::var_os("MEK_C_GAINED") {
        for line in std::fs::read_to_string(gained).unwrap().lines() {
            let path = line.split_once('\t').unwrap().1;
            assert!(seen.contains(path), "uncompared admission {path}");
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn short_range_suite_and_heat_choice() {
    use crate::ecm6::{reaches, SYS_WATCHDOG};
    use crate::steps6::{Question, Step, value};
    let b = Board::new_flat(10, 10);
    let mut m = unit(50);
    m.has_ecm = true;
    m.has_bap = true;
    m.probe_in_suite = true;
    m.probe_range = 5;
    m.x6_mut().ecm_kind = ECM_NOVA;
    m.push_crit(LOC_HD, CritSlot::ECM);
    let q = Question::System(SYS_WATCHDOG);
    assert!(reaches(&b, &m, 1, Coord::new(3, 6)));
    assert!(!reaches(&b, &m, 1, Coord::new(3, 7)));
    assert_eq!(nova_heat(&m), 2);
    assert!(value(Step::End, &b, &[m], 0, q, 1) > value(Step::End, &b, &[m], 0, q, 0));
    m.heat = 13;
    assert!(value(Step::End, &b, &[m], 0, q, 1) < value(Step::End, &b, &[m], 0, q, 0));
    q.set(&mut m, 0);
    assert_eq!((nova_heat(&m), crate::probe::range(&m)), (0, 0));
    q.set(&mut m, 1);
    assert_eq!((nova_heat(&m), crate::probe::range(&m)), (2, 5));
    crate::combat::apply_single_crit(&b, &mut m, LOC_HD, 0, false, &mut Rng::new(1));
    assert_eq!((nova_heat(&m), crate::probe::range(&m)), (0, 0));
}

#[test]
fn front_panel_does_not_protect_rear_and_spills_excess() {
    let b = Board::new_flat(8, 8);
    let mut t = unit(50);
    let mut rng = Rng::new(8);
    t.push_crit(LOC_CT, panel_slot(LOC_CT, 10));
    t.x6_mut().mek_c1 |= PLATES;
    assert_eq!(t.effective_walk_mp(), 4);
    crate::combat::apply_damage(&b, &mut t, LOC_CT, true, 4, false, false, false, &mut rng);
    assert_eq!(t.armor[ARMOR_CTR], 6);
    assert_eq!(remaining(&t, LOC_CT), 10);
    crate::combat::apply_damage(&b, &mut t, LOC_CT, false, 4, false, false, false, &mut rng);
    assert_eq!(remaining(&t, LOC_CT), 6);
    assert_eq!(t.armor[LOC_CT], 10);
    crate::combat::apply_damage(&b, &mut t, LOC_CT, false, 8, false, false, false, &mut rng);
    assert_eq!(t.armor[LOC_CT], 8);
    assert_eq!(t.damage_taken_this_phase, 16);
    assert_eq!(t.effective_walk_mp(), 5);
    assert!(!modular(&t));
}

#[test]
fn patchwork_follows_the_facing() {
    let mut m = unit(50);
    m.x6_mut().patchwork = 1 << LOC_LT;
    m.x6_mut().armor_kind = ARMOR_KIND_HARDENED;
    assert_eq!(crate::armour6::psr_mod(&m), 1);
    assert_eq!(crate::armour6::run_penalty(&m), 0);
    for (face, expected) in [(LOC_LT, 2), (ARMOR_LTR, 2), (LOC_LL, 4), (ARMOR_RTR, 4)] {
        let hit = crate::armour6::HitClass::weapon(WeaponType::MediumLaser);
        assert_eq!(crate::armour6::strike(&mut m, face, 4, hit, &mut false, &mut 0), expected);
    }
}

#[test]
fn vehicle_flamer_uses_one_round_and_heats_both_units() {
    let b = Board::new_flat(8, 8);
    let mut a = unit(50);
    a.gunnery = 0;
    a.add_weapon(WeaponType::VehicleFlamer, LOC_RT, false);
    a.add_ammo(WeaponType::VehicleFlamer, LOC_LT, 1);
    let mut t = unit(50);
    t.team = 1;
    t.id = 1;
    t.pos = Coord::new(3, 2);
    let mut d = WeaponDeclaration::hold(0);
    d.target_idx = 1;
    d.weapon_mask = 1;
    let mut ms = [a, t];
    resolve_weapon_phase(&mut b.clone(), &mut ms, &[d], &mut Rng::new(42));
    assert_eq!((ms[0].ammo[0].shots, ms[0].weapon_heat_this_turn), (19, 3));
    assert_eq!(ms[1].total_armor() + 2, t.total_armor());
    assert_eq!(ms[1].heat + i16::from(ms[1].outside_heat), 2);
}

#[test]
fn insulated_laser_check_and_hyper_failure() {
    let b = Board::new_flat(8, 8);
    let mut m = unit(60);
    m.add_weapon(WeaponType::MediumPulseLaser, LOC_RT, false);
    m.push_crit(LOC_RT, CritSlot::Insulator(u8::MAX));
    let mut faults = Vec::new();
    link_insulators(&mut m, &mut faults);
    assert!(faults.is_empty());
    assert_eq!(crate::special6::declared(&m, 0, 0).heat, 3);
    let k = m.crits[LOC_RT].iter().position(|c| *c == CritSlot::Insulator(0)).unwrap();
    for seed in 0..64 {
        let mut a = m;
        let mut rng = Rng::new(seed);
        let fails = rng.clone().roll_2d6() >= 8;
        assert!(!check_shot(&b, &mut a, 0, 2, &mut rng));
        assert_eq!(a.weapons[0].destroyed, fails);
    }
    crate::combat::apply_single_crit(&b, &mut m, LOC_RT, k, false, &mut Rng::new(1));
    assert_eq!(crate::special6::declared(&m, 0, 0).heat, 4);
    m.add_weapon(WeaponType::RiscHyperLaser, LOC_LA, false);
    assert!(!check_shot(&b, &mut m, 1, 4, &mut Rng::new(1)));
    assert!(check_shot(&b, &mut m, 1, 3, &mut Rng::new(1)));
    assert!(m.weapons[1].destroyed);
}

#[test]
fn plate_changes_both_charge_packets_until_a_slot_is_hit() {
    let mut a = unit(55);
    let t = unit(100);
    a.x6_mut().entity_kind = QUAD;
    for l in [LOC_CT, LOC_LT, LOC_RT] {
        a.push_crit(l, CritSlot::RamPlate);
    }
    assert_eq!((charge_dealt(&a, 1), charge_taken(&a, &t)), (17, 5));
    a.crit_hit[LOC_LT][0] = true;
    assert_eq!((charge_dealt(&a, 1), charge_taken(&a, &t)), (11, 10));
}
