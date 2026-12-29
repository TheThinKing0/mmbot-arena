//! E11, part A: stealth armour, Null-Signature, Void-Signature, Chameleon LPS (Core pp.64, 102, 202, 207, 209).
use bot_sim::combat::{self, WeaponDeclaration};
use bot_sim::ecm6;
use bot_sim::equipment_switches::{EquipmentSwitches, TAG_STEP};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{self, Question, Step};
use bot_sim::{alternating_turns, attack_rules, fire_smoke, los, probe, queen_bot, spotter_plan, stealth6, tag6};

const OFF: EquipmentSwitches = EquipmentSwitches::NONE;

fn unit(id: u8, team: u8, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "E11", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [20; 11],
        [true; 2], [true; 2]);
    m.pos = Coord::new(8, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m
}

/// Carries a Guardian suite in `loc`, and these systems switched on.
fn hidden_at(id: u8, team: u8, y: i16, systems: u16, loc: usize) -> Mech {
    let mut m = unit(id, team, y);
    m.has_ecm = true;
    m.push_crit(loc, CritSlot::ECM);
    m.has_stealth_armor = systems & SYS_STEALTH != 0;
    let mut x = m.x6_mut();
    x.sys_fitted = SYS_ECM | systems;
    x.sys_on = SYS_ECM | systems;
    drop(x);
    m
}

fn hidden(id: u8, team: u8, y: i16, systems: u16) -> Mech {
    hidden_at(id, team, y, systems, LOC_RT)
}

fn laser(mut m: Mech) -> Mech {
    m.add_weapon(WeaponType::MediumLaser, LOC_CT, false).unwrap();
    m
}

fn tn(b: &Board, ms: &[Mech]) -> Option<i32> {
    combat::weapon_to_hit_full(b, ms, 0, 1, 0, 0, false).map(|t| t.0)
}

/// Stealth modifier at `d` hexes.
fn modifier(systems: u16, d: i16, change: impl Fn(&mut Mech)) -> i32 {
    let b = Board::new_flat(16, 30);
    let mut ms = [laser(unit(0, 0, 20)), hidden(1, 1, 20 - d, systems)];
    change(&mut ms[1]);
    let with = attack_rules::uncapped(|| tn(&b, &ms)).unwrap();
    ms[1].x6_mut().sys_on = 0;
    with - attack_rules::uncapped(|| tn(&b, &ms)).unwrap()
}

#[test]
fn modifiers_by_band() {
    for s in [SYS_STEALTH, SYS_NULL, SYS_CHAMELEON] {
        assert_eq!([3, 6, 9].map(|d| modifier(s, d, |_| {})), [0, 1, 2]);
    }
    assert_eq!([3, 6, 9].map(|d| modifier(SYS_NULL | SYS_CHAMELEON, d, |_| {})), [0, 2, 4]);
    assert_eq!(modifier(SYS_STEALTH, 9, |m| m.shutdown = true), 0);
    assert_eq!(modifier(SYS_STEALTH, 9, |m| m.has_ecm = false), 0);
    assert_eq!(modifier(SYS_STEALTH, 9, |m| m.x6_mut().sys_on &= !SYS_ECM), 0);
    assert_eq!(modifier(SYS_NULL, 9, |m| m.has_ecm = false), 2, "Null-Signature needs no suite");
    assert_eq!(modifier(SYS_STEALTH, 9, |m| m.armor[LOC_LA] = 0), 2, "E11-R6");
    let blue = |m: &mut Mech| {
        let mut x = m.x6_mut();
        x.sys_fitted |= SYS_BLUE_SHIELD;
        x.sys_on |= SYS_BLUE_SHIELD;
    };
    assert_eq!(modifier(SYS_STEALTH, 9, blue), 0, "p.207");
}

/// Core p.127: a suite in a breached location stops, and the stealth armour with it. A leg counts as well.
#[test]
fn a_breached_suite_ends_stealth_armour() {
    for loc in [LOC_RT, LOC_LL] {
        let mut m = hidden_at(0, 0, 20, SYS_STEALTH | SYS_CHAMELEON, loc);
        assert_eq!(stealth6::active(&m), SYS_STEALTH | SYS_CHAMELEON);
        if loc == LOC_LL { m.leg_breached[0] = true } else { m.hull_breaches |= 1 << loc }
        assert_eq!((stealth6::active(&m), ecm6::suite_works(&m)), (SYS_CHAMELEON, false), "location {loc}");
    }
}

#[test]
fn void_signature_by_movement() {
    for (hexes, mode, want) in [(0, MoveMode::Stationary, 3), (0, MoveMode::Walk, 2), (1, MoveMode::Walk, 2), (2, MoveMode::Walk, 2),
        (3, MoveMode::Walk, 1), (5, MoveMode::Run, 1), (6, MoveMode::Run, 0)] {
        for d in [2, 8] {
            let moved = |m: &mut Mech| {
                m.hexes_moved = hexes;
                m.move_mode = mode;
            };
            assert_eq!(modifier(SYS_VOID, d, moved), want, "{hexes} hexes");
        }
    }
    let b = Board::new_flat(16, 30);
    let ms = [laser(hidden(0, 0, 20, SYS_VOID)), unit(1, 1, 17)];
    assert_eq!(tn(&b, &ms), Some(5), "+1 on its own shots");
    // It stands alone.
    assert_eq!(modifier(SYS_VOID | SYS_CHAMELEON, 9, |_| {}), 3);
    assert_eq!(modifier(SYS_VOID | SYS_CHAMELEON, 9, |m| (m.hexes_moved, m.move_mode) = (6, MoveMode::Run)), 0);
}

#[test]
fn minimum_range_and_water() {
    let mut b = Board::new_flat(16, 30);
    let mut ms = [unit(0, 0, 20), hidden(1, 1, 17, SYS_STEALTH)];
    ms[0].add_weapon(WeaponType::LRM10, LOC_LT, false).unwrap();
    ms[0].add_ammo(WeaponType::LRM10, LOC_LT, 1);
    assert_eq!(tn(&b, &ms), Some(8), "4, and 4 for minimum range");
    b.hexes.iter_mut().for_each(|h| h.water = 2);
    let ms = [laser(unit(0, 0, 20)), hidden(1, 1, 17, SYS_STEALTH)];
    assert_eq!(tn(&b, &ms), Some(7), "the band under water");
}

#[test]
fn never_a_secondary_target() {
    let mut b = Board::new_flat(16, 30);
    for (s, legal) in [(SYS_STEALTH, false), (SYS_NULL, true), (SYS_VOID, true), (SYS_CHAMELEON, true)] {
        let ms = vec![laser(laser(unit(0, 0, 20))), unit(1, 1, 17), hidden(2, 1, 16, s)];
        assert_eq!(combat::weapon_to_hit_full(&b, &ms, 0, 2, 1, 0, true).is_some(), legal);
        let one = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
        let split = WeaponDeclaration { secondary_target_idx: Some(2), secondary_weapon_mask: 2, ..one };
        assert_eq!(stealth6::split_refused(&ms, &split, 2), !legal);
        assert!(!stealth6::split_refused(&ms, &split, 1));
        assert_eq!(spotter_plan::value(&b, &ms, &[split]) > spotter_plan::value(&b, &ms, &[one]), legal);
        let mut after = ms.clone();
        combat::resolve_weapon_phase(&mut b, &mut after, &[split], &mut Rng::new(1));
        assert_eq!(after[0].weapon_heat_this_turn, if legal { 6 } else { 3 });
    }
}

#[test]
fn own_ecm_probe_and_guidance() {
    let b = Board::new_flat(16, 30);
    for (s, field, jammed) in [(0, true, false), (SYS_STEALTH, false, true), (SYS_NULL, false, false), (SYS_VOID, false, true),
        (SYS_CHAMELEON, true, false)] {
        let mut ms = vec![hidden(0, 0, 20, s), unit(1, 1, 17)];
        assert_eq!(ecm6::pair(&b, &ms, &ms[1], &ms[1]).attacker(), field, "{s}");
        let f = ecm6::pair(&b, &ms, &ms[0], &ms[1]);
        assert_eq!((f.attacker(), f.breaks_streak()), (jammed, false), "{s}: not an Angel's field");
        assert_eq!(ecm6::pair(&b, &ms, &ms[1], &ms[0]).target(), field, "{s}: enemy guidance meets only its real field");
        (ms[0].has_bap, ms[0].probe_range) = (true, probe::BLOODHOUND);
        combat::refresh_pods(&b, &mut ms);
        assert_eq!(probe::range(&ms[0]) == 0, jammed);
    }
}

fn heat_of(systems: u16, change: impl Fn(&mut Mech)) -> i16 {
    let b = Board::new_flat(16, 30);
    let mut ms = vec![hidden(0, 0, 20, systems)];
    ms[0].active_heat_sinks = 0;
    change(&mut ms[0]);
    combat::resolve_end_phase(&b, &mut ms, &mut Rng::new(1));
    ms[0].heat
}

#[test]
fn heat() {
    for (s, want) in [(SYS_STEALTH, 10), (SYS_NULL, 10), (SYS_VOID, 10), (SYS_CHAMELEON, 6), (SYS_NULL | SYS_CHAMELEON, 16), (0, 0)] {
        assert_eq!(heat_of(s, |_| {}), want);
    }
    assert_eq!(heat_of(SYS_NULL, |m| m.shutdown = true), 0);
    assert_eq!(heat_of(SYS_STEALTH, |m| m.has_ecm = false), 0);
}

#[test]
fn a_lost_slot_ends_the_system() {
    for flood in [false, true] {
        let mut b = Board::new_flat(16, 30);
        let mut m = hidden(0, 0, 20, SYS_NULL | SYS_CHAMELEON);
        m.push_crit(LOC_LT, CritSlot::StealthSystem(SYS_NULL as u8));
        let mut points = u32::from(m.armor[LOC_LT]) + u32::from(m.internal[LOC_LT]);
        if flood {
            b.get_mut(m.pos).water = 2;
            (m.armor[LOC_LT], points) = (1, 1);
        }
        combat::apply_damage(&b, &mut m, LOC_LT, false, points, false, false, false, &mut Rng::new(1));
        assert_eq!(stealth6::active(&m), SYS_CHAMELEON, "flooded: {flood}");
        assert!(!stealth6::switches(&m).contains(&SYS_NULL));
    }
}

#[test]
fn the_switches() {
    let b = Board::new_flat(16, 30);
    let mut m = hidden(0, 0, 20, SYS_STEALTH | SYS_CHAMELEON);
    let asked = |m: &Mech, s, bit| steps6::questions(s, OFF, m).contains(&Question::System(bit));
    assert!(asked(&m, Step::Start, SYS_STEALTH) && asked(&m, Step::End, SYS_STEALTH) && !asked(&m, Step::Ranged, SYS_STEALTH));
    assert!(asked(&m, Step::End, SYS_ECM) && !asked(&hidden(0, 0, 20, SYS_NULL), Step::End, SYS_ECM), "E2-R1: the suite beside stealth armour");
    m.has_ecm = false;
    assert!(!asked(&m, Step::End, SYS_STEALTH) && asked(&m, Step::End, SYS_CHAMELEON), "stealth armour needs a suite");

    // no enemy fire: off; long-range fire and heat to spare: on
    let mut far = vec![hidden(0, 0, 25, SYS_STEALTH), unit(1, 1, 10)];
    far[0].active_heat_sinks = 20;
    far[0].x6_mut().sys_on = SYS_ECM;
    let gain = |ms: &[Mech]| stealth6::switch_value(&b, ms, 0, SYS_STEALTH, 1) - stealth6::switch_value(&b, ms, 0, SYS_STEALTH, 0);
    assert!(gain(&far) <= 0.0);
    for _ in 0..4 {
        far[1].add_weapon(WeaponType::ERLargeLaser, LOC_CT, false).unwrap();
    }
    assert!(gain(&far) > 0.0);
    steps6::run(Step::End, &b, &mut far, 0, &mut steps6::Shared);
    assert_eq!((far[0].x6().sys_on, stealth6::active(&far[0])), (SYS_ECM | SYS_STEALTH, SYS_STEALTH));
}

#[test]
fn heat_weighs_on_the_switch() {
    let b = Board::new_flat(16, 30);
    let mut ms = vec![hidden(0, 0, 25, SYS_STEALTH), unit(1, 1, 10)];
    ms[1].add_weapon(WeaponType::ERLargeLaser, LOC_CT, false).unwrap();
    ms[0].x6_mut().sys_on = SYS_ECM;
    let gain = |ms: &[Mech]| stealth6::switch_value(&b, ms, 0, SYS_STEALTH, 1) - stealth6::switch_value(&b, ms, 0, SYS_STEALTH, 0);
    assert!(gain(&ms) > 0.0, "cool: ten sinks carry it");
    ms[0].heat = 24;
    assert!(gain(&ms) < 0.0, "hot: a shutdown on 9 or less");
    steps6::run(Step::End, &b, &mut ms, 0, &mut steps6::Shared);
    assert_eq!(ms[0].x6().sys_on, SYS_ECM);
}

/// Core p.64: a second target in the front arc takes the primary place from one in the side arc.
#[test]
fn a_split_cannot_demote_stealth_armour() {
    let b = Board::new_flat(24, 30);
    let mut a = unit(0, 0, 20);
    a.add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap();
    a.add_weapon(WeaponType::MediumLaser, LOC_CT, false).unwrap();
    let mut side = hidden(1, 1, 20, SYS_STEALTH);
    side.pos = Coord::new(12, 21);
    let ms = vec![a, side, unit(2, 1, 17)];
    assert_eq!(los::firing_arc(a.pos, a.facing, 0, side.pos), los::Arc::Right);
    let split = |first, second| WeaponDeclaration { target_idx: first, weapon_mask: 1, secondary_target_idx: Some(second),
        secondary_weapon_mask: 2, ..WeaponDeclaration::hold(0) };
    let mut d = split(1, 2);
    assert!(stealth6::split_refused(&ms, &d, 1) && !stealth6::split_refused(&ms, &d, 2));
    stealth6::settle_split(&ms, &mut d);
    assert_eq!((d.target_idx, d.weapon_mask, d.secondary_target_idx, d.secondary_weapon_mask), (1, 1, None, 0));
    let search = |ms: &[Mech]| queen_bot::select_secondary_split_fire_ex(&b, ms, 0, 1, 0, 1, 3, 13, None).0;
    assert_eq!(search(&ms), None);
    let mut plain = ms.clone();
    plain[1].x6_mut().sys_on = SYS_ECM;
    assert_eq!(search(&plain), Some(2), "without stealth the split stands");

    // the other way round the stealthed unit in front is the primary target, whatever slot names it
    let mut ms = ms;
    ms[1].pos = Coord::new(8, 17);
    ms[2].pos = Coord::new(12, 21);
    let named_second = split(2, 1);
    assert!(!stealth6::split_refused(&ms, &named_second, 1));
    assert!(alternating_turns::incoming_declared(&b, &ms, &[named_second], 1).damage > 0.0);
    assert_eq!(queen_bot::select_secondary_split_fire_ex(&b, &ms, 0, 2, 0, 1, 3, 13, None).0, Some(1));
}

#[test]
fn tag_at_ten_hexes_counts_long_range() {
    let mut b = Board::new_flat(16, 30);
    b.switches = EquipmentSwitches::of(TAG_STEP);
    for (s, want) in [(SYS_STEALTH, Some(10)), (SYS_NULL | SYS_CHAMELEON, Some(12)), (0, Some(8))] {
        let mut ms = vec![unit(0, 0, 20), hidden(1, 1, 10, s)];
        ms[0].has_tag = true;
        ms[0].add_weapon(WeaponType::TAG, LOC_CT, false).unwrap();
        assert_eq!(tag6::to_hit(&b, &ms, 0, 1, 0, 0), want);
    }
}

#[test]
fn null_signature_and_chameleon_are_judged_as_a_pair() {
    let b = Board::new_flat(16, 30);
    let mut ms = vec![hidden(0, 0, 25, SYS_NULL | SYS_CHAMELEON), unit(1, 1, 10)];
    ms[1].add_weapon(WeaponType::ERLargeLaser, LOC_CT, false).unwrap();
    ms[0].active_heat_sinks = 20;
    ms[0].x6_mut().sys_on = SYS_ECM;
    let pair = stealth6::switch_value(&b, &ms, 0, SYS_NULL, 1);
    ms[0].x6_mut().sys_on = SYS_ECM | SYS_NULL;
    let chameleon = |on| stealth6::switch_value(&b, &ms, 0, SYS_CHAMELEON, on);
    assert!(chameleon(1) > chameleon(0));
    assert_eq!(pair, chameleon(1), "Null-Signature is judged with the better continuation");
}

#[test]
fn a_pilot_who_has_just_woken_is_not_asked() {
    let b = Board::new_flat(16, 30);
    let mut woken = 0;
    for seed in 0..40 {
        let mut ms = vec![hidden(0, 0, 25, SYS_STEALTH), unit(1, 1, 10)];
        (ms[0].pilot_unconscious, ms[0].pilot_hits) = (true, 1);
        combat::resolve_end_phase(&b, &mut ms, &mut Rng::new(seed));
        let asks = |m: &Mech| !steps6::questions(Step::End, OFF, m).is_empty();
        assert!(!steps6::choice_order(&ms, 0, asks).contains(&0), "asleep, or awake only since this End Phase");
        woken += u32::from(!ms[0].pilot_unconscious);
        combat::begin_round(&mut ms);
        assert_eq!(steps6::choice_order(&ms, 0, asks).contains(&0), !ms[0].pilot_unconscious, "asked again next turn");
    }
    assert!(woken > 0);
}

/// Stealth armour cannot be on while the ECM suite is off, whichever of the two is switched.
#[test]
fn no_stealth_armour_without_the_suite() {
    struct Want(u16);
    impl steps6::Policy for Want {
        fn answer(&mut self, _: Step, _: &Board, _: &[Mech], _: usize, q: Question, options: &[u8]) -> usize {
            let Question::System(bit) = q else { panic!("{q:?}") };
            options.iter().position(|&v| v == u8::from(self.0 & bit != 0)).unwrap_or(0)
        }
    }
    let b = Board::new_flat(16, 30);
    for start in [0, SYS_ECM, SYS_ECM | SYS_STEALTH] {
        for (want, got) in [(0, 0), (SYS_ECM, SYS_ECM), (SYS_ECM | SYS_STEALTH, SYS_ECM | SYS_STEALTH), (SYS_STEALTH, 0)] {
            let mut ms = vec![hidden(0, 0, 25, SYS_STEALTH), unit(1, 1, 10)];
            ms[0].x6_mut().sys_on = start;
            steps6::run(Step::End, &b, &mut ms, 0, &mut Want(want));
            assert_eq!(ms[0].x6().sys_on, got, "from {start}, wanted {want}");
        }
    }
}

#[test]
fn a_hex_is_not_hidden() {
    let b = Board::new_flat(16, 30);
    let mut a = hidden(0, 0, 20, SYS_STEALTH);
    a.add_weapon(WeaponType::Flamer, LOC_CT, false).unwrap();
    let hex = Coord::new(8, 18);
    let with = fire_smoke::hex_to_hit(&b, &a, 0, hex, 0, false);
    a.x6_mut().sys_on = SYS_ECM;
    assert_eq!(with, fire_smoke::hex_to_hit(&b, &a, 0, hex, 0, false));
}
