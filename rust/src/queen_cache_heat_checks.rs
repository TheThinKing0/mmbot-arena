// Core pp.102, 189, 192. As in the play suite's admit5_inferno_cache, a
// turn in place changes the value of a hit while leaving the target's TMM alone.
use super::*;
use bot_sim::mech::{EngineType, Munition, WeaponType, MOUNT_ONE_SHOT};

fn check(gun: WeaponType) {
    let board = Board::new_flat(10, 10);
    let mut a = Mech::new_empty(0, 0, 0, "check", 50, 1000, false, EngineType::Standard,
        false, 3, 0, 10, [25; 11], [true; 2], [true; 2]);
    let mut t = a;
    (t.id, t.team) = (1, 1);
    (a.pos, a.facing, t.pos, t.facing) = (Coord::new(4, 6), 0, Coord::new(4, 3), 3);
    let w = a.add_weapon(gun, LOC_LT, false).unwrap() as usize;
    if gun == WeaponType::SRM4 {
        a.x6_mut().mounts[w].flags |= MOUNT_ONE_SHOT;
        bot_sim::munition6::load_integral(&mut a, w, gun, Munition::Inferno, false).unwrap();
        assert!(!bot_sim::munition6::live_inferno(&a));
    } else {
        a.add_ammo(gun, LOC_RT, 1);
        t.add_weapon(WeaponType::PPC, LOC_RT, false).unwrap();
    }
    let mut turning = t;
    (turning.move_mode, turning.movement_heat, turning.facing) = (MoveMode::Walk, 1, 4);
    assert_eq!(t.tmm(), turning.tmm());

    let salvo = |cfg: &PlannerConfig, target| salvo_full(cfg, &board, &[a, target], 0, 1, 13);
    let uncached = PlannerConfig::default();
    let cold = salvo(&uncached, t);
    let warm = salvo(&uncached, turning);
    assert!(warm.0 > cold.0, "{gun:?} {cold:?} -> {warm:?}");
    let mut cfg = PlannerConfig::default();
    cfg.memo.get_mut().enable(&[a, t]);
    assert_eq!(salvo(&cfg, t), cold);
    assert_eq!(salvo(&cfg, turning), warm);
    assert_eq!(salvo(&cfg, turning), warm);
    assert_eq!(salvo(&cfg, t), cold);
    assert!(cfg.memo.borrow().hit > 0);
}

#[test]
fn outside_heat_after_movement() {
    bot_sim::move_rules::set_all_off(false);
    bot_sim::attack_rules::set_all_off(false);
    bot_sim::game_rules::set_all_off(false);
    let old = bot_sim::direct::swap(Some(bot_sim::direct::HEAT_SUM));
    let mut board = Board::new_flat(10, 10);
    let mut a = Mech::new_empty(0, 0, 0, "check", 50, 1000, false, EngineType::Standard,
        false, 3, 0, 10, [25; 11], [true; 2], [true; 2]);
    let mut t = a;
    (t.id, t.team) = (1, 1);
    (a.pos, t.pos, t.facing) = (Coord::new(4, 6), Coord::new(4, 3), 3);
    a.add_weapon(WeaponType::HeavyPlasmaRifle, LOC_LT, false).unwrap();
    a.add_ammo(WeaponType::HeavyPlasmaRifle, LOC_RT, 1);
    t.add_weapon(WeaponType::PPC, LOC_RT, false).unwrap();
    board.get_mut(t.pos).fire = 2;
    (t.move_mode, t.movement_heat, t.moved_this_turn) = (MoveMode::Walk, 1, false);
    let mut done = t;
    done.moved_this_turn = true;
    let shot = |cfg: &PlannerConfig, target| salvo_full(cfg, &board, &[a, target], 0, 1, 13);
    let off = PlannerConfig::default();
    let mut cache = PlannerConfig::default();
    cache.memo.get_mut().enable(&[a, t]);
    assert_ne!(shot(&off, t), shot(&off, done));
    for target in [t, done, t] {
        assert_eq!(shot(&cache, target), shot(&off, target));
    }
    bot_sim::direct::swap(old);
}

#[test]
fn integral_inferno() { check(WeaponType::SRM4); }

#[test]
fn light_plasma() { check(WeaponType::LightPlasmaRifle); }

#[test]
fn heavy_plasma() { check(WeaponType::HeavyPlasmaRifle); }
