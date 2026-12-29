//! Identical stock sheets and orders from MekAComparison.java, plus boundary cases.
use crate::combat::{apply_single_crit, heat_ammo_roll, live_spent_crit};
use crate::hex::{Board, Coord};
use crate::industrial::{self, FISSION, FUEL_CELL, ICE};
use crate::mech::*;
use crate::rng::Rng;
use crate::unit_file::{parse_admitting, Item, ADMITTED};
use std::path::PathBuf;

fn design(name: &str) -> Mech {
    let path = PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap()).join(name);
    let mut items = ADMITTED.to_vec();
    items.extend([Item::AdvancedSinks, Item::IndustrialMek]);
    let mut m = parse_admitting(&std::fs::read_to_string(path).unwrap(), 0, 0, &items).unwrap();
    m.pos = Coord::new(1, 1);
    m
}

fn dice(total: u8) -> Rng {
    (1..10000).map(Rng::new).find(|r| r.clone().roll_2d6() == total).unwrap()
}

// TWGameManager.checkForIndustrialCrit rolls one normal front location.
// The same stream starts 2, 8, 6. Without floating the 8 is the critical
// check. With floating it selects the left torso and the 6 is the check.
#[test]
fn industrial_end_location_uses_the_boards_floating_option() {
    let rng = (1..100_000).map(Rng::new).find(|r| {
        let mut r = *r;
        [r.roll_2d6(), r.roll_2d6(), r.roll_2d6()] == [2, 8, 6]
    }).unwrap();
    for (floating, expected) in [(false, [2, 0]), (true, [0, 1])] {
        let mut b = Board::new_flat(4, 5);
        b.floating_crits = floating;
        let mut m = design("Operation Klondike/Marco MR-8E.mtf");
        for loc in [LOC_CT, LOC_LT] {
            m.crits[loc].fill(CritSlot::Inert);
            m.crit_counts[loc] = 12;
        }
        industrial::physical_hit(&mut m);
        industrial::end_phase(&mut crate::terrain6::Land::shown(&b), std::slice::from_mut(&mut m), &mut rng.clone());
        let hits = [LOC_CT, LOC_LT].map(|loc| m.crit_hit[loc].iter().filter(|&&hit| hit).count());
        assert_eq!(hits, expected);
        assert!(!m.x6().industrial_crit());
    }
}

#[test]
fn gravity_after_an_attack_can_stall_an_ice_engine() {
    let mut m = design("3150/Raider JL-3B.mtf");
    m.weather.gravity = 1;
    m.piloting = 5;
    let b = Board::new_flat(4, 5);
    let rng = (1..10000).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 5 && r.roll_2d6() < 5
    }).unwrap();
    assert!(!crate::ground::falls_in_strange_gravity(&b, &mut m, 0, &mut rng.clone()));
    assert!(crate::ground::falls_in_strange_gravity(&b, &mut m, 2, &mut rng.clone()));
    assert!(m.x6().stalled() && m.x6().stall_new());
}

#[test]
#[ignore = "requires the TSV produced by compare_a.ps1"]
fn compare_stock_sheets_and_orders() {
    let oracle = std::fs::read_to_string(std::env::var_os("MEK_A_ORACLE").unwrap()).unwrap();
    let b = Board::new_flat(4, 5);
    let mut unit = None;
    let mut errors = vec![];
    let mut designs = 0;
    for line in oracle.lines() {
        let mut fields = line.split('\t');
        let name = fields.next().unwrap();
        let order = fields.next().unwrap();
        if order == "fresh" {
            designs += 1;
            unit = Some(design(name));
        }
        let m = unit.as_mut().unwrap();
        match &order.split(':').collect::<Vec<_>>()[..] {
            ["fresh"] => {}
            ["active", count] => m.x6_mut().sinks_off = m.active_heat_sinks - count.parse::<u8>().unwrap(),
            ["hit", loc, slot] => live_spent_crit(&b, m, loc.parse().unwrap(), slot.parse().unwrap()),
            _ => panic!("unexpected oracle order {order}"),
        }
        let dry = m.sink_cooling();
        let legs = dry + crate::sinks6::water_bonus(m, 1, true);
        m.prone = true;
        let deep = dry + crate::sinks6::water_bonus(m, 1, true);
        m.prone = false;
        let x = m.x6();
        let actual = [
            i32::from(m.active_heat_sinks), i32::from(crate::sinks6::physical_on(m, x.sinks_off)),
            i32::from(dry), i32::from(legs), i32::from(deep),
            i32::from(crate::build6::movement_heat(m, MoveMode::Walk, 1)),
            i32::from(crate::build6::movement_heat(m, MoveMode::Run, 2)),
            m.total_max_armor() as i32, m.max_internal.iter().map(|&v| i32::from(v)).sum(),
            if x.commercial() { 5 } else { 10 }, m.psr_forecast_mod(),
            i32::from((!x.industrial() || x.sealed()) && x.drive() != ICE),
        ];
        let expected = fields.map(|v| v.parse::<i32>().unwrap()).collect::<Vec<_>>();
        if actual != expected[..] {
            errors.push(format!("{name} {order} {actual:?} expected {expected:?}"));
        }
    }
    println!("{designs} designs, {} cases, {} differences", oracle.lines().count(), errors.len());
    assert!(designs > 0 && errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn compact_mount_and_pod_count_physical_sinks() {
    let mut m = design("XTRs/Republic II/Hornet HNT-182.mtf");
    assert_eq!((m.active_heat_sinks, m.sink_cooling()), (9, 10));
    let choices = crate::steps6::questions(crate::steps6::Step::End,
        crate::equipment_switches::EquipmentSwitches::NONE, &m);
    assert!(choices.contains(&crate::steps6::Question::Sinks));
    m.x6_mut().sinks_off = 8;
    assert_eq!(m.sink_cooling(), 2);
    m.x6_mut().cool_pods = 1;
    m.x6_mut().heat_order = 1;
    assert_eq!(crate::cooling6::spend(&mut m, &mut dice(7)), 2);
    m.x6_mut().sinks_off = 1;
    assert!(crate::sinks6::set_slot_masks(&mut m, &[0, 1 << 10, 0, 0, 0, 0, 0, 0]));
    assert_eq!(m.sink_cooling(), 8);
    live_spent_crit(&Board::new_flat(4, 5), &mut m, LOC_CT, 10);
    assert_eq!((m.active_heat_sinks, m.sink_cooling(), m.x6().sinks_off), (8, 8, 0));
}

#[test]
fn only_the_ordinary_ammo_check_has_the_laser_bonus() {
    let mut m = design("3145/Clans/Eyrie.mtf");
    m.heat = 19;
    let b = Board::new_flat(4, 5);
    let mut plain = m;
    plain.x6_mut().set_laser_sinks(false);
    let index = crate::combat::heat_explosion_bin(&m).unwrap();
    heat_ammo_roll(&mut crate::terrain6::Land::shown(&b), std::slice::from_mut(&mut m), 0, 0, true, &mut dice(3));
    heat_ammo_roll(&mut crate::terrain6::Land::shown(&b), std::slice::from_mut(&mut plain), 0, 0, true, &mut dice(3));
    assert!(m.ammo[index].shots > 0);
    assert_eq!(plain.ammo[index].shots, 0);
    m.ammo[index].munition = Munition::Inferno;
    m.heat = 10;
    crate::munition6::inferno_rolls(&mut crate::terrain6::Land::shown(&b), std::slice::from_mut(&mut m), 0, 0, false, &mut dice(3));
    assert_eq!(m.ammo[index].shots, 0);
}

#[test]
fn stalled_and_overheated_are_independent() {
    let b = Board::new_flat(4, 5);
    for thermal in [true, false] {
        let mut m = design("3150/Raider JL-3B.mtf");
        assert_eq!(m.x6().drive(), ICE);
        m.shutdown = thermal;
        industrial::failed_psr(&mut m, &mut dice(2));
        assert!(m.x6().stalled() && m.shutdown);
        industrial::end_phase(&mut crate::terrain6::Land::shown(&b), std::slice::from_mut(&mut m), &mut dice(12));
        assert!(m.x6().stalled() && !m.x6().stall_new());
        industrial::end_phase(&mut crate::terrain6::Land::shown(&b), std::slice::from_mut(&mut m), &mut dice(2));
        assert!(m.x6().stalled());
        industrial::end_phase(&mut crate::terrain6::Land::shown(&b), std::slice::from_mut(&mut m), &mut dice(12));
        assert_eq!((m.x6().stalled(), m.shutdown), (false, thermal));
    }
}

#[test]
fn non_fusion_explosion_thresholds_and_damage_import() {
    let b = Board::new_flat(4, 5);
    for drive in [ICE, FISSION, FUEL_CELL] {
        for (already, tn) in [(0, 10), (1, 7), (2, 4)] {
            let mut m = design("3150/Raider JL-3B.mtf");
            m.x6_mut().set_drive(drive);
            for k in 0..already { live_spent_crit(&b, &mut m, LOC_CT, k); }
            assert_eq!(m.engine_heat(), 0);
            assert_eq!(m.engine_hits as usize, already);
            let mut safe = m;
            apply_single_crit(&b, &mut safe, LOC_CT, already, false, &mut dice(tn - 1));
            assert_eq!(safe.pilot_hits, 0);
            assert_eq!(safe.alive, already < 2);
            apply_single_crit(&b, &mut m, LOC_CT, already, false, &mut dice(tn));
            assert!(!m.alive && m.pilot_hits == 6 && m.internal[LOC_CT] == 0);
        }
    }
}

#[test]
fn water_death_has_one_escape_turn() {
    let mut board = Board::new_flat(4, 5);
    let mut m = design("3075/Patron LoaderMech.mtf");
    board.get_mut(m.pos).water = 1;
    industrial::moved(&board, &mut m);
    assert!(!m.x6().water_entry());
    m.prone = true;
    industrial::moved(&board, &mut m);
    assert!(m.x6().water_entry() && !m.x6().water_due());
    industrial::end_phase(&mut crate::terrain6::Land::shown(&board), std::slice::from_mut(&mut m), &mut dice(7));
    assert!(m.alive && m.x6().water_due());
    let mut escaped = m;
    escaped.prone = false;
    industrial::moved(&board, &mut escaped);
    let mut units = [m, escaped];
    industrial::end_phase(&mut crate::terrain6::Land::shown(&board), &mut units, &mut dice(7));
    assert!(!units[0].alive && units[1].alive);
}

#[test]
fn industrial_fire_control_sensors_and_deferred_crit() {
    let mut m = design("3075/Patron PTN-1 LoaderMech.mtf");
    assert_eq!(m.sensor_fire_mod(), 2);
    m.sensor_hits = 1;
    assert!(m.sensors_blind());
    assert_eq!(crate::struct6::check_mod(&m), 2);
    industrial::physical_hit(&mut m);
    industrial::fell(&mut m, 1);
    industrial::physical_hit(&mut m);
    assert!(m.x6().industrial_crit() && m.x6().levels_fallen() == 2);
    industrial::end_phase(&mut crate::terrain6::Land::shown(&Board::new_flat(4, 5)), std::slice::from_mut(&mut m), &mut dice(7));
    assert!(!m.x6().industrial_crit() && m.x6().levels_fallen() == 0);
}

#[test]
fn commercial_checks_start_above_bar_five() {
    let b = Board::new_flat(4, 5);
    for (points, total, expected) in [(5, 12, 0), (6, 5, 0), (6, 6, 1), (6, 8, 2), (6, 10, 3), (6, 12, 4)] {
        let mut m = design("TRO Irregulars/Heavy Forester HFL-1M LoggerMech MOD.mtf");
        m.armor[LOC_LT] = 20;
        m.crits[LOC_LT].fill(CritSlot::Inert);
        m.crit_counts[LOC_LT] = 12;
        crate::combat::apply_damage(&b, &mut m, LOC_LT, false, points, false, false, false, &mut dice(total));
        assert_eq!(m.armor[LOC_LT], 20 - points as u8);
        assert_eq!(m.crit_hit[LOC_LT].iter().filter(|&&hit| hit).count(), expected);
    }
}

#[test]
fn cockpit_modifiers_match_the_same_medium_laser_shot() {
    let b = Board::new_flat(4, 5);
    let mut shooter = design("Operation Klondike/Marco MR-8E.mtf");
    let mut target = design("3039u/Quickdraw QKD-4G.mtf");
    target.team = 1;
    target.id = 1;
    target.pos = Coord::new(1, 3);
    shooter.facing = 3;
    let weapon = shooter.weapons.iter().position(|w| w.wtype == WeaponType::MediumLaser).unwrap();
    let shot = |m: Mech| crate::combat::weapon_to_hit_full(&b, &[m, target], 0, 1, weapon, 0, false).map(|r| r.0);
    assert_eq!(shooter.sensor_fire_mod(), 1);
    for (cockpit, adjustment) in [("standardcockpit", 0), ("industrialcockpit", 1),
        ("primitiveindustrialcockpit", 2), ("primitivecockpit", 1)] {
        industrial::configure(&mut shooter, "isindustrial", "standard", cockpit, "fusionengine", true);
        assert_eq!(shot(shooter), Some(4 + adjustment));
    }
    shooter.sensor_hits = 1;
    assert!(shot(shooter).is_none());
}
