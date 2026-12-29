//! Coolant pods, radical heat sinks, partial wing, super-cooled myomer (Core pp.103, 180, 204-205, 208-209).
use bot_sim::cooling6::{RHS_DESTROYED, RHS_WORKS};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::steps6::{self, Policy, Question, Shared, Step};
use bot_sim::{build6::movement_heat, combat, equipment_switches::EquipmentSwitches};

fn asked(m: &Mech) -> Vec<Question> {
    steps6::questions(Step::Heat, EquipmentSwitches::NONE, m)
}

/// A Jenner (35 tons, five jump jets) with ten single sinks and these slots in its right torso.
fn unit(slots: &[(CritSlot, usize)]) -> Mech {
    let mut m = Mech::from_template(0, 0, 1);
    (m.num_ammo, m.active_heat_sinks, m.leg_heat_sinks, m.double_heat_sinks) = (0, 10, 0, false);
    m.crits[LOC_RT] = [CritSlot::Empty; 12];
    m.crit_counts[LOC_RT] = 0;
    for &(slot, n) in slots {
        for _ in 0..n {
            m.push_crit(LOC_RT, slot);
        }
        match slot {
            CritSlot::CoolantPod => m.x6_mut().cool_pods += n as u8,
            CritSlot::RadicalSink => m.x6_mut().rhs = RHS_WORKS,
            CritSlot::PartialWing => m.x6_mut().wing = 1,
            CritSlot::SuperCooledMyomer => m.x6_mut().scm = 1,
            _ => {}
        }
    }
    m.pos = Coord::new(4, 4);
    m
}

struct Order(u8);
impl Policy for Order {
    fn answer(&mut self, _: Step, _: &Board, _: &[Mech], _: usize, _: Question, options: &[u8]) -> usize {
        options.iter().position(|&v| v == self.0).unwrap()
    }
}

/// Points lost in a turn with this heat order.
fn turn(m: &mut Mech, order: u8, rng: &mut Rng) -> i16 {
    let board = Board::new_flat(8, 8);
    // Core pp.103–104. Leave enough heat to measure full cooling without
    // forcing shutdown before the next pod or radical-sink order.
    assert!(!m.shutdown);
    let initial = if m.double_heat_sinks { 31 } else { 21 };
    m.heat = initial;
    let mut ms = [*m];
    steps6::run(Step::Heat, &board, &mut ms, 0, &mut Order(order));
    assert_eq!(ms[0].x6().heat_order, order);
    combat::resolve_end_phase(&board, &mut ms, rng);
    combat::begin_round(&mut ms);
    *m = ms[0];
    initial - m.heat
}

fn dice(want: impl Fn(u8) -> bool) -> Rng {
    (1..10_000).map(Rng::new).find(|r| want({ *r }.roll_2d6())).unwrap()
}

#[test]
fn one_pod_a_turn_once_each() {
    let mut m = unit(&[(CritSlot::CoolantPod, 2)]);
    assert_eq!(asked(&m), [Question::HeatOrder]);
    assert_eq!(Question::HeatOrder.options(&m), [0, 1]);
    assert_eq!((turn(&mut m, 1, &mut Rng::new(1)), m.x6().cool_pods, m.x6().heat_order), (20, 1, 0));
    assert_eq!((turn(&mut m, 0, &mut Rng::new(1)), m.x6().cool_pods), (10, 1));
    m.x6_mut().sinks_off = 4;
    assert_eq!((turn(&mut m, 1, &mut Rng::new(1)), m.x6().cool_pods), (12, 0), "only sinks that are on");
    assert!(asked(&m).is_empty());
    let mut m = unit(&[(CritSlot::CoolantPod, 1)]);
    m.double_heat_sinks = true;
    assert_eq!(turn(&mut m, 1, &mut Rng::new(1)), 30);
}

#[test]
fn a_radical_system_works_until_it_fails() {
    let mut m = unit(&[(CritSlot::RadicalSink, 3)]);
    assert_eq!(Question::HeatOrder.options(&m), [0, 2]);
    for uses in 1..=2 {
        assert_eq!((turn(&mut m, 2, &mut dice(|r| r == 12)), m.x6().rhs_uses), (20, uses));
    }
    turn(&mut m, 0, &mut Rng::new(1));
    assert_eq!(m.x6().rhs_uses, 1, "an idle turn lowers the interval by one (p.180)");
    let mut kept = m;
    assert_eq!((turn(&mut kept, 2, &mut dice(|r| r == 5)), kept.x6().rhs), (20, RHS_WORKS));
    assert_eq!((turn(&mut m, 2, &mut dice(|r| r == 4)), m.x6().rhs), (10, RHS_DESTROYED));
    assert!(m.crit_hit[LOC_RT][0] && !m.crit_hit[LOC_RT][1], "the uppermost slot");
    assert!(asked(&m).is_empty());
}

#[test]
fn a_destroyed_system_heats_moving_and_firing() {
    let mut m = unit(&[(CritSlot::RadicalSink, 3)]);
    combat::destroy_location(&mut m, LOC_RT);
    assert_eq!(m.x6().rhs, RHS_DESTROYED);
    assert_eq!([MoveMode::Stationary, MoveMode::Walk, MoveMode::Run].map(|x| movement_heat(&m, x, 1)), [0, 2, 3]);
    assert_eq!(movement_heat(&m, MoveMode::Jump, 4), 5);
    assert_eq!(turn(&mut m, 0, &mut Rng::new(1)), 10);
    m.x6_mut().fired = true;
    m.weapon_heat_this_turn = 3;
    assert_eq!(turn(&mut m, 0, &mut Rng::new(1)), 6);
}

#[test]
fn a_wing_lifts_cools_and_jumps_cold() {
    let mut m = unit(&[(CritSlot::PartialWing, 6)]);
    assert_eq!((m.effective_jump_mp(), m.base_cooling()), (7, 13));
    assert_eq!([4, 5, 6, 7].map(|h| movement_heat(&m, MoveMode::Jump, h)), [3, 3, 4, 5]);
    for (hits, jump, cooling) in [(1, 6, 12), (2, 5, 11), (3, 5, 10), (6, 5, 10)] {
        m.x6_mut().wing_hits = hits;
        assert_eq!((m.effective_jump_mp(), m.base_cooling()), (jump, cooling), "{hits} hits");
    }
    m.x6_mut().wing_hits = 0;
    m.tonnage = 60;
    assert_eq!(m.effective_jump_mp(), 6);
    m.active_jump_jets = 0;
    assert_eq!((m.effective_jump_mp(), m.base_cooling()), (0, 13), "it cools without jets");
    combat::destroy_location(&mut m, LOC_RT);
    assert_eq!(m.base_cooling(), 10);
}

#[test]
fn a_wing_does_not_lift_submerged_jets() {
    let mut m = unit(&[(CritSlot::PartialWing, 6)]);
    m.crits.iter_mut().flatten().filter(|s| **s == CritSlot::JumpJet).for_each(|s| *s = CritSlot::Inert);
    // The left leg of this unit has one free slot, the right leg two.
    m.active_jump_jets = 2;
    m.add_jump_jets(LOC_RL, 2);
    let mut board = Board::new_flat(8, 8);
    board.get_mut(m.pos).water = 1;
    let mut out: Vec<MoveCandidate> = vec![];
    with_scratch(|s| enumerate_moves(&board, &[m], 0, s, &mut out));
    assert!(!out.iter().any(|c| c.mode == MoveMode::Jump));
}

#[test]
fn cooled_myomer_moves_cold_until_its_last_slot() {
    let mut m = unit(&[(CritSlot::SuperCooledMyomer, 6)]);
    m.engine_type = EngineType::XXL;
    assert_eq!([MoveMode::Stationary, MoveMode::Walk, MoveMode::Run].map(|x| movement_heat(&m, x, 1)), [0, 0, 0]);
    assert_eq!(movement_heat(&m, MoveMode::Jump, 4), 8);
    m.x6_mut().scm_hits = 5;
    assert_eq!(movement_heat(&m, MoveMode::Run, 1), 0);
    m.x6_mut().scm_hits = 0;
    m.active_heat_sinks = 8;
    combat::destroy_location(&mut m, LOC_RT);
    assert_eq!((m.x6().scm_hits, m.active_heat_sinks), (6, 2), "a sink for each slot");
    assert_eq!(movement_heat(&m, MoveMode::Run, 1), 6);
}

#[test]
fn the_bots_cool_when_it_hurts() {
    let board = Board::new_flat(8, 8);
    let mut ms = [unit(&[(CritSlot::CoolantPod, 1), (CritSlot::RadicalSink, 3)])];
    let mut choice = |heat: i16, uses: u8| {
        ms[0].heat = heat;
        ms[0].x6_mut().rhs_uses = uses;
        ms[0].x6_mut().heat_order = 0;
        steps6::run(Step::Heat, &board, &mut ms, 0, &mut Shared);
        ms[0].x6().heat_order
    };
    assert_eq!(choice(8, 0), 0, "cool enough");
    assert_eq!(choice(30, 0), 2, "the system is nearly safe");
    assert_eq!(choice(30, 4), 1, "the system would probably fail");
}

/// The unit after a hit of `points` on its right torso, which has no armour.
fn struck(m: &Mech, points: u32, rng: &mut Rng) -> Mech {
    let mut m = *m;
    m.armor[LOC_RT] = 0;
    m.ammo.iter_mut().for_each(|b| b.shots = 0);
    combat::apply_damage(&Board::new_flat(8, 8), &mut m, LOC_RT, false, points, false, false, true, rng);
    m
}

#[test]
fn an_unused_pod_explodes_with_its_location() {
    let m = unit(&[(CritSlot::CoolantPod, 1)]);
    let whole = u32::from(m.internal[LOC_RT]);
    let lost = struck(&m, whole, &mut dice(|r| r == 8));
    assert_eq!((lost.internal[LOC_RT], lost.x6().cool_pods), (0, 0));
    assert_eq!(lost.internal[LOC_CT], m.internal[LOC_CT] - 2, "2 points inward (pp.91, 208)");
    assert_eq!(lost.pilot_hits, m.pilot_hits + 1);
    let quiet = struck(&m, whole, &mut dice(|r| r == 7));
    assert_eq!((quiet.internal[LOC_CT], quiet.pilot_hits, quiet.x6().cool_pods), (m.internal[LOC_CT], m.pilot_hits, 0));
    let mut wet = m;
    wet.hull_breaches |= 1 << LOC_RT;
    let wet = struck(&wet, whole, &mut dice(|r| r == 8));
    assert_eq!((wet.internal[LOC_CT], wet.pilot_hits), (m.internal[LOC_CT], m.pilot_hits), "a breached pod does not work (p.127)");
    // Nothing explosive: no die is rolled.
    let mut rng = dice(|r| r == 8);
    let before = rng;
    struck(&unit(&[(CritSlot::RadicalSink, 3)]), whole, &mut rng);
    assert_eq!(format!("{rng:?}"), format!("{before:?}"));
}

#[test]
fn a_critical_hit_on_a_pod_is_two_points() {
    let m = unit(&[(CritSlot::CoolantPod, 1)]);
    let hit = struck(&m, 1, &mut dice(|r| r == 8));
    assert_eq!((hit.internal[LOC_RT], hit.x6().cool_pods, hit.pilot_hits), (m.internal[LOC_RT] - 3, 0, m.pilot_hits + 1));
    let mut used = m;
    turn(&mut used, 1, &mut Rng::new(1));
    let hit = struck(&used, 1, &mut dice(|r| r == 8));
    assert_eq!((hit.internal[LOC_RT], hit.pilot_hits), (used.internal[LOC_RT] - 1, used.pilot_hits), "a used pod is inert");
}

#[test]
fn both_at_once_only_use_up_the_pod() {
    let mut m = unit(&[(CritSlot::CoolantPod, 1), (CritSlot::RadicalSink, 3)]);
    assert_eq!(Question::HeatOrder.options(&m), [0, 1, 2, 3]);
    assert_eq!((turn(&mut m, 3, &mut dice(|r| r == 12)), m.x6().cool_pods, m.x6().rhs_uses), (20, 0, 1), "one cooling (p.208)");
    let mut m = unit(&[(CritSlot::CoolantPod, 1), (CritSlot::RadicalSink, 3)]);
    assert_eq!((turn(&mut m, 3, &mut dice(|r| r == 2)), m.x6().cool_pods, m.x6().rhs), (10, 0, RHS_DESTROYED), "the pod has no effect");
}

#[test]
fn the_player_names_the_pod() {
    let mut m = unit(&[(CritSlot::CoolantPod, 1)]);
    m.push_crit(LOC_LT, CritSlot::CoolantPod);
    m.x6_mut().cool_pods = 2;
    let named = Question::HeatOrder.options(&m)[2];
    assert_eq!(Question::HeatOrder.options(&m).len(), 3);
    let unused = |m: &Mech, l: usize| (0..m.crit_counts[l] as usize).filter(|&k| m.crits[l][k] == CritSlot::CoolantPod).count();
    let (mut a, mut b) = (m, m);
    assert_eq!((turn(&mut a, 1, &mut Rng::new(1)), turn(&mut b, named, &mut Rng::new(1))), (20, 20));
    assert_eq!((a.x6().cool_pods, b.x6().cool_pods), (1, 1));
    assert_eq!([unused(&a, LOC_LT) + unused(&b, LOC_LT), unused(&a, LOC_RT) + unused(&b, LOC_RT)], [1, 1], "one from each place");
    // A pod in a breached location is out of use: the other one is spent.
    m.hull_breaches |= 1 << LOC_LT;
    m.x6_mut().cool_pods = 1;
    assert_eq!(Question::HeatOrder.options(&m), [0, 1]);
    turn(&mut m, 1, &mut Rng::new(1));
    assert_eq!([unused(&m, LOC_LT), unused(&m, LOC_RT)], [1, 0]);
}

#[test]
fn the_bots_spend_the_pod_that_is_in_danger() {
    let board = Board::new_flat(8, 8);
    for bare in [LOC_LT, LOC_RT] {
        let mut m = unit(&[(CritSlot::CoolantPod, 1)]);
        m.push_crit(LOC_LT, CritSlot::CoolantPod);
        m.x6_mut().cool_pods = 2;
        m.heat = 30;
        m.armor[bare] = 0;
        let mut ms = [m];
        steps6::run(Step::Heat, &board, &mut ms, 0, &mut Shared);
        combat::resolve_end_phase(&board, &mut ms, &mut Rng::new(1));
        let left = |l: usize| ms[0].crits[l].contains(&CritSlot::CoolantPod);
        assert!(!left(bare) && left(LOC_LT + LOC_RT - bare));
    }
}

#[test]
fn a_breach_ends_a_radical_system() {
    let mut m = unit(&[(CritSlot::RadicalSink, 3), (CritSlot::CoolantPod, 1)]);
    let mut board = Board::new_flat(8, 8);
    board.get_mut(m.pos).water = 2;
    m.armor[LOC_RT] = 1;
    combat::apply_damage(&board, &mut m, LOC_RT, false, 1, false, false, true, &mut Rng::new(1));
    assert!(m.hull_breached(LOC_RT));
    assert_eq!((m.x6().rhs, m.x6().cool_pods, m.pilot_hits), (RHS_DESTROYED, 0, 0));
    assert!(asked(&m).is_empty());
}

#[test]
fn a_heatless_shot_from_the_torso_is_firing() {
    let mut m = unit(&[(CritSlot::RadicalSink, 3)]);
    m.x6_mut().rhs = RHS_DESTROYED;
    m.num_weapons = 0;
    m.add_weapon(WeaponType::MachineGun, LOC_CT, false);
    m.add_ammo(WeaponType::MachineGun, LOC_LT, 1);
    let mut far = Mech::from_template(1, 1, 1);
    (m.facing, far.pos) = (0, Coord::new(4, 2));
    for (mask, lost) in [(1, 9), (0, 10)] {
        let mut board = Board::new_flat(8, 8);
        let mut ms = [m, far];
        ms[0].heat = 13;
        let d = combat::WeaponDeclaration { target_idx: 1, weapon_mask: mask, ..combat::WeaponDeclaration::hold(0) };
        combat::resolve_weapon_phase(&mut board, &mut ms, &[d], &mut Rng::new(1));
        assert_eq!((ms[0].x6().fired, ms[0].weapon_heat_this_turn), (mask == 1, 0));
        combat::resolve_end_phase(&board, &mut ms, &mut Rng::new(1));
        assert_eq!((13 - ms[0].heat, ms[0].x6().fired), (lost, false), "Core p.209");
    }
}

#[test]
fn a_system_in_a_limb_that_comes_off_heats_nothing() {
    let mut m = unit(&[]);
    m.crits[LOC_LA] = [CritSlot::Empty; 12];
    m.crit_counts[LOC_LA] = 0;
    (0..3).for_each(|_| m.push_crit(LOC_LA, CritSlot::RadicalSink));
    m.x6_mut().rhs = RHS_WORKS;
    let board = Board::new_flat(8, 8);
    let strike = |m: &Mech, points: u32, rng: &mut Rng| {
        let mut m = *m;
        m.armor[LOC_LA] = 0;
        combat::apply_damage(&board, &mut m, LOC_LA, false, points, false, false, true, rng);
        m
    };
    let blown = strike(&m, 1, &mut dice(|r| r == 12));
    assert_eq!((blown.internal[LOC_LA], blown.x6().rhs), (0, 0), "blown off");
    assert_eq!(movement_heat(&blown, MoveMode::Walk, 1), 1);
    assert!(asked(&blown).is_empty());
    let mut fell = m;
    combat::destroy_location(&mut fell, LOC_LT);
    assert_eq!((fell.internal[LOC_LA], fell.x6().rhs), (0, 0), "off with its side torso");
    let shot_away = strike(&m, u32::from(m.internal[LOC_LA]), &mut Rng::new(1));
    assert_eq!((shot_away.internal[LOC_LA], shot_away.x6().rhs), (0, RHS_DESTROYED), "destroyed by damage (p.209)");
    let mut broken = strike(&m, 1, &mut dice(|r| r == 8));
    assert_eq!(broken.x6().rhs, RHS_DESTROYED);
    combat::destroy_location(&mut broken, LOC_LT);
    assert_eq!(broken.x6().rhs, RHS_DESTROYED, "it was destroyed before");
}

/// Core pp.102-104, 188, 208. The policy and the resolved phase see the
/// same carried heat, held capacitor, uncapped magma and temperature adjustment.
#[test]
fn fix25_pod_decision_uses_resolved_heat() {
    let b = Board::new_flat(8, 8);
    let mut results = vec![];
    for (charge, magma, cold, buildup, carried) in [
        (2, 0, 0, 4, 10), (1, 0, 0, 4, 10), (0, 5, 0, 4, 10),
        (0, 0, 4, 9, 10), (0, 0, 6, 0, 19),
    ] {
        let mut m = unit(&[(CritSlot::CoolantPod, 1)]);
        m.armor[LOC_RT] = 10;
        m.heat = carried;
        m.weapon_heat_this_turn = buildup;
        m.magma_heat = magma;
        m.weather.cooling = cold;
        let w = m.add_weapon(WeaponType::PPC, LOC_RT, false).unwrap() as usize;
        m.x6_mut().mounts[w].flags |= MOUNT_CAPACITOR;
        m.x6_mut().mounts[w].charge = charge;
        let mut after = [m];
        combat::resolve_heat_phase(&b, &mut after, &mut Rng::new(4));
        let q = Question::HeatOrder;
        let options = q.options(&m);
        let order = options[steps6::best(Step::Heat, &b, &[m], 0, q, &options)];
        results.push((after[0].heat, order));
    }
    assert_eq!(results, [(9, 1), (9, 1), (9, 1), (5, 0), (9, 1)]);
}
