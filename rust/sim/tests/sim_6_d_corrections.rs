//! Corrections to E11-B and E11-D after the review of 21 Dec, and rules that had no test: quads with AES and hardened armour,
//! transferred hits, two critical hits on reactive armour, HarJel after an explosion.
use bot_sim::armour6::{self, HitClass, Source};
use bot_sim::combat::{self, apply_damage, apply_damage_from, apply_internal_explosion};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::x6::{QUAD, SYS_BLUE_SHIELD};
use bot_sim::{gear6, move_rules, attack_rules, game_rules};

const FULL: [u8; 11] = [9, 20, 20, 20, 14, 14, 20, 20, 10, 10, 10];
const HERE: Coord = Coord { x: 5, y: 5 };

fn on<T>(f: impl FnOnce() -> T) -> T {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    f()
}

fn board() -> Board {
    Board::new_flat(16, 16)
}

fn unit(kind: u8) -> Mech {
    let mut m = Mech::new_empty(0, 0, 255, "Test", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, FULL, [true; 2], [true; 2]);
    m.pos = HERE;
    m.x6_mut().armor_kind = kind;
    m
}

fn quad(kind: u8) -> Mech {
    let mut m = unit(kind);
    m.x6_mut().entity_kind = QUAD;
    m
}

fn hits(m: &Mech, loc: usize) -> usize {
    m.crit_hit[loc].iter().filter(|&&h| h).count()
}

fn repaired(m: Mech) -> [u8; 11] {
    let mut ms = [m];
    on(|| gear6::repair(&mut ms));
    ms[0].armor
}

/// M4.
#[test]
fn quads_with_aes_and_hardened_armour() {
    on(|| {
        let (plain, hard) = (quad(0), quad(ARMOR_KIND_HARDENED));
        assert_eq!(hard.psr_forecast_mod() - plain.psr_forecast_mod(), 1, "p.202");
        let mut m = plain;
        m.x6_mut().aes = 1 << LOC_LL | 1 << LOC_RL;
        assert_eq!((gear6::legs_mod(&m), gear6::psr_mod(&m)), (0, 0), "p.206: all legs");
        m.x6_mut().aes |= 1 << LOC_LA | 1 << LOC_RA;
        assert_eq!(m.psr_forecast_mod() - plain.psr_forecast_mod(), -2);
        let mut foe = unit(0);
        (foe.team, foe.pos, foe.facing) = (1, HERE.neighbor(0), 3);
        let kick = |m: &Mech| combat::kick_to_hit(&board(), m, &foe).unwrap();
        assert_eq!(kick(&m) - kick(&plain), -1);
        assert_eq!(gear6::arm_mod(&m, LOC_RA), 0, "a front leg is no arm");
        let w = usize::from(m.add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap());
        assert_eq!(gear6::fire_mod(&m, &m.weapons[w]), 0);
        combat::destroy_location(&mut m, LOC_LA);
        assert_eq!(gear6::psr_mod(&m), 0);
    });
}

/// S1: a hit on a lost arm strikes the torso.
#[test]
fn the_armour_that_is_struck_decides() {
    on(|| {
        let mut m = unit(ARMOR_KIND_HEAT_DISSIPATING);
        combat::destroy_location(&mut m, LOC_LA);
        assert!(armour6::dissipates(&m, LOC_LA, false));
        m.armor[LOC_LT] = 0;
        assert!(!armour6::dissipates(&m, LOC_LA, false) && armour6::dissipates(&m, LOC_LA, true));
        let mut m = unit(ARMOR_KIND_REACTIVE);
        combat::destroy_location(&mut m, LOC_LA);
        assert_eq!(armour6::acid_damage(&m, LOC_LA, false), 3);
        let mut m = unit(ARMOR_KIND_HARDENED);
        combat::destroy_location(&mut m, LOC_LA);
        assert!(!armour6::ap_check(&m, LOC_LA, false));
    });
}

/// Reading E11-R3.
#[test]
fn ferro_lamellor_reduces_a_transferred_hit_again() {
    on(|| {
        for (points, lost) in [(12, 2), (10, 0)] {
            let mut m = unit(ARMOR_KIND_FERRO_LAMELLOR);
            m.armor[LOC_LA] = 0;
            apply_damage_from(&board(), &mut m, LOC_LA, false, points, HitClass::of(Source::Physical), false, false, false, &mut Rng::new(1));
            assert_eq!((m.internal[LOC_LA], 20 - m.armor[LOC_LT]), (0, lost), "9 points of structure, then the torso");
        }
    });
}

/// S2: the first hit sets the armour off, the second finds nothing there and goes inward (p.95).
#[test]
fn two_critical_hits_on_reactive_armour() {
    let seed = (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 10 && { r.gen_range(12); r.roll_2d6() == 2 } && r.roll_2d6() < 8
    }).unwrap();
    let mut m = unit(ARMOR_KIND_REACTIVE);
    for _ in 0..12 {
        m.push_crit(LOC_RT, CritSlot::Reactive);
        m.push_crit(LOC_CT, CritSlot::Inert);
    }
    on(|| apply_internal_explosion(&board(), &mut m, LOC_RT, 1, false, &mut { seed }));
    assert_eq!((m.armor[LOC_RT], m.armor[ARMOR_RTR], hits(&m, LOC_CT)), (0, 0, 1));
}

/// Point c: as MegaMek, one hit for the armour and one for the point of structure, besides the explosion's own.
#[test]
fn reactive_armour_in_the_head() {
    let seed = (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 8 && { r.gen_range(6); r.roll_2d6() == 2 } && r.roll_2d6() < 8
    }).unwrap();
    let mut m = unit(ARMOR_KIND_REACTIVE);
    for _ in 0..6 {
        m.push_crit(LOC_HD, CritSlot::Reactive);
    }
    on(|| apply_internal_explosion(&board(), &mut m, LOC_HD, 1, false, &mut { seed }));
    assert_eq!((m.armor[LOC_HD], m.internal[LOC_HD], m.pilot_hits), (0, 1, 3));
}

#[test]
fn harjel_repairs_a_bare_facing_beside_an_armoured_one() {
    let mut m = unit(0);
    m.x6_mut().harjel[LOC_RT] = 2;
    (m.max_armor[LOC_RT], m.max_armor[ARMOR_RTR]) = (20, 8);
    (m.armor[LOC_RT], m.armor[ARMOR_RTR]) = (0, 7);
    m.x6_mut().armor_hit_turn = 1 << LOC_RT;
    let armor = repaired(m);
    assert_eq!((armor[LOC_RT], armor[ARMOR_RTR]), (1, 8), "p.208; the test of fix 0287");
}

/// Core pp.96-97, 208, 0463. CASE deals armour damage to the rear.
/// Only an uncased vent leaves HarJel II idle.
#[test]
fn harjel_after_an_explosion() {
    for cased in [true, false] {
        let mut m = unit(0);
        m.internal[LOC_LT] = 40;
        m.has_case[LOC_LT] = cased;
        m.x6_mut().harjel[LOC_LT] = 2;
        on(|| apply_internal_explosion(&board(), &mut m, LOC_LT, 400, false, &mut Rng::new(4)));
        assert_eq!((m.armor[ARMOR_LTR], m.armor[LOC_LT]), (0, 20));
        assert_eq!(repaired(m)[ARMOR_LTR], if cased { 2 } else { 0 }, "CASE {cased}");
    }
}

/// p.127: every component of a flooded leg stops working. Each slot counts once, also when the leg is lost later.
#[test]
fn new_slots_in_a_flooded_leg() {
    let mut b = board();
    b.get_mut(HERE).water = 1;
    let mut m = unit(0);
    for slot in [CritSlot::CoolantPod, CritSlot::PartialWing, CritSlot::BlueShield] {
        m.push_crit(LOC_LL, slot);
    }
    {
        let mut x = m.x6_mut();
        (x.cool_pods, x.wing) = (2, 1);
        (x.sys_fitted, x.sys_on) = (SYS_BLUE_SHIELD, SYS_BLUE_SHIELD);
    }
    on(|| {
        apply_damage(&b, &mut m, LOC_LL, false, 20, false, false, false, &mut Rng::new(1));
        assert!(m.leg_flooded(LOC_LL) && m.internal[LOC_LL] > 0);
        assert_eq!((m.x6().cool_pods, m.x6().wing_hits, m.x6().sys_fitted, m.x6().sys_on), (1, 1, 0, 0));
        combat::destroy_location(&mut m, LOC_LL);
        assert_eq!((m.x6().cool_pods, m.x6().wing_hits), (1, 1));
    });
}

/// A unit with `slot` in its left leg, which loses its armour in Depth 1 and floods.
fn flooded_with(slot: CritSlot, fit: impl FnOnce(&mut Mech)) -> Mech {
    let mut b = board();
    b.get_mut(HERE).water = 1;
    let mut m = unit(0);
    m.push_crit(LOC_LL, slot);
    fit(&mut m);
    on(|| apply_damage(&b, &mut m, LOC_LL, false, 20, false, false, false, &mut Rng::new(1)));
    assert!(m.leg_flooded(LOC_LL) && m.internal[LOC_LL] > 0 && !m.crit_hit[LOC_LL][0]);
    m
}

/// BREACH-GEAR, p.127.
#[test]
fn boosters_stop_in_a_flooded_leg() {
    for (k, slot) in [CritSlot::MASC, CritSlot::Supercharger].into_iter().enumerate() {
        let m = flooded_with(slot, |m| m.boosters.iter_mut().for_each(|b| b.works = true));
        assert_eq!((m.boosters[k].works, m.boosters[1 - k].works), (false, true), "{slot:?}: only the one in the leg");
    }
}

/// BREACH-GEAR, p.127.
#[test]
fn a_targeting_computer_stops_in_a_flooded_leg() {
    assert!(!flooded_with(CritSlot::TargetingComputer, |m| m.has_targeting_computer = true).has_targeting_computer);
    assert!(flooded_with(CritSlot::Inert, |m| m.has_targeting_computer = true).has_targeting_computer, "one elsewhere works on");
}
