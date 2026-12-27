//! Heat sinks switched off (Core p.103).
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{self, Policy, Question, Shared, Step};
use bot_sim::equipment_switches::{EquipmentSwitches, SINKS_OFF};
use bot_sim::{combat, sinks6};

const ON: EquipmentSwitches = EquipmentSwitches::of(SINKS_OFF);

/// A flat board on which sinks may be switched off.
fn field(width: i16, height: i16) -> Board {
    let mut b = Board::new_flat(width, height);
    b.switches = ON;
    b
}

/// A unit with `located` sinks in the locations named and the rest of `total` in the engine.
fn unit(total: u8, double: bool, located: &[(usize, u8)]) -> Mech {
    let mut m = Mech::from_template(0, 0, 1);
    for loc in 0..8 {
        for k in 0..m.crit_counts[loc] as usize {
            if m.crits[loc][k] == CritSlot::HeatSink {
                m.crits[loc][k] = CritSlot::Inert;
            }
        }
    }
    (m.active_heat_sinks, m.leg_heat_sinks, m.double_heat_sinks) = (total, 0, double);
    for &(loc, n) in located {
        m.add_heat_sinks(loc, n);
    }
    m.num_ammo = 0;
    m.pos = Coord::new(4, 4);
    m
}

/// Points the unit loses in a Heat Phase.
fn cooled(board: &Board, m: &mut Mech) -> i16 {
    m.heat = 29;
    let mut ms = [*m];
    combat::resolve_end_phase(board, &mut ms, &mut Rng::new(1));
    *m = ms[0];
    29 - m.heat
}

struct Off(u8);
impl Policy for Off {
    fn answer(&mut self, _: Step, _: &Board, _: &[Mech], _: usize, q: Question, options: &[u8]) -> usize {
        assert_eq!(q, Question::Sinks);
        options.iter().position(|&v| v == self.0).unwrap()
    }
}

#[test]
fn every_unit_may_switch_any_number_at_the_start_and_in_the_end_phase() {
    let mut m = unit(10, false, &[]);
    for step in [Step::Start, Step::Movement, Step::Ranged, Step::Physical, Step::Heat, Step::End] {
        let asked = steps6::questions(step, ON, &m);
        assert_eq!(asked, if matches!(step, Step::Start | Step::End) { vec![Question::Sinks] } else { vec![] }, "{step:?}");
        assert!(steps6::questions(step, EquipmentSwitches::NONE, &m).is_empty());
    }
    assert_eq!(Question::Sinks.options(&m), (0..=10).collect::<Vec<u8>>());
    m.shutdown = true;
    assert_eq!(steps6::choice_order(&[m], 0, |m| !steps6::questions(Step::End, ON, m).is_empty()), [0], "a shut-down 'Mech may");
}

#[test]
fn a_switch_takes_effect_next_turn() {
    let board = field(8, 8);
    let mut m = unit(10, false, &[]);
    assert_eq!(cooled(&board, &mut m), 10);
    let mut ms = [m];
    steps6::run(Step::End, &board, &mut ms, 0, &mut Off(4));
    assert_eq!(ms[0].x6().sinks_off, 4);
    assert_eq!(cooled(&board, &mut ms[0]), 6);
    steps6::run(Step::End, &board, &mut ms, 0, &mut Off(0));
    assert_eq!(cooled(&board, &mut ms[0]), 10);
    ms[0].double_heat_sinks = true;
    ms[0].x6_mut().sinks_off = 4;
    assert_eq!(cooled(&board, &mut ms[0]), 12);
}

#[test]
fn water_cools_only_sinks_that_are_on() {
    let mut board = field(8, 8);
    let mut m = unit(10, false, &[(LOC_LL, 2), (LOC_RL, 1)]);
    board.get_mut(m.pos).water = 1;
    // Seven in the engine go off first, then the right leg's, then the left leg's.
    for (off, points) in [(0, 13), (7, 6), (8, 4), (9, 2), (10, 0)] {
        m.x6_mut().sinks_off = off;
        assert_eq!(cooled(&board, &mut m), points, "{off} off in Depth 1");
    }
    board.get_mut(m.pos).water = 2;
    for (off, points) in [(0, 16), (3, 13), (6, 8), (10, 0)] {
        m.x6_mut().sinks_off = off;
        assert_eq!(cooled(&board, &mut m), points, "{off} off in Depth 2");
    }
}

#[test]
fn without_myomer_the_bots_leave_every_sink_on() {
    let mut ms: Vec<Mech> = (0..2).map(|t| Mech::from_template(t, t, 1)).collect();
    (ms[0].pos, ms[1].pos) = (Coord::new(3, 14), Coord::new(3, 2));
    let board = field(8, 16);
    for heat in [0, 5, 9, 14, 25] {
        ms[0].heat = heat;
        steps6::run(Step::End, &board, &mut ms, 0, &mut Shared);
        assert_eq!(ms[0].x6().sinks_off, 0, "heat {heat}");
    }
    ms[0].x6_mut().sinks_off = 5;
    steps6::run(Step::End, &board, &mut ms, 0, &mut Shared);
    assert_eq!(ms[0].x6().sinks_off, 0);
}

#[test]
fn with_myomer_they_hold_the_heat() {
    let mut ms: Vec<Mech> = (0..2).map(|t| Mech::from_template(t, t, 1)).collect();
    (ms[0].pos, ms[1].pos) = (Coord::new(3, 38), Coord::new(3, 2));
    ms[0].has_tsm = true;
    ms[0].heat = 9;
    let best = (0..=ms[0].active_heat_sinks).max_by(|a, b| sinks6::off_value(&ms, 0, *a).total_cmp(&sinks6::off_value(&ms, 0, *b)));
    // Too far to fire: only sinks that are off keep it at 9.
    let off = best.unwrap();
    assert!(off > 0, "{off}");
    let kept = 9 + 2 - i32::from(ms[0].base_cooling()) + i32::from(off) * if ms[0].double_heat_sinks { 2 } else { 1 };
    assert!((9..=11).contains(&kept), "{kept}");
}

#[test]
fn leg_sinks_go_off_last() {
    let mut board = field(8, 8);
    let mut m = unit(10, false, &[(LOC_LL, 1), (LOC_RL, 2), (LOC_LA, 2)]);
    board.get_mut(m.pos).water = 1;
    // Five in the engine, two in the arm, then the legs.
    for (off, points) in [(5, 8), (6, 7), (7, 6), (8, 4), (9, 2)] {
        m.x6_mut().sinks_off = off;
        assert_eq!(cooled(&board, &mut m), points, "{off} off in Depth 1");
    }
}

#[test]
fn submerged_double_sinks_cool_twice_as_much() {
    let mut board = field(8, 8);
    board.get_mut(Coord::new(4, 4)).water = 2;
    for (total, off, points) in [(2, 0, 8), (3, 1, 8), (1, 0, 4), (4, 0, 14)] {
        let mut m = unit(total, true, &[]);
        m.x6_mut().sinks_off = off;
        assert_eq!(cooled(&board, &mut m), points, "{total} sinks, {off} off (p.103)");
    }
}

#[test]
fn a_lost_location_takes_its_own_sinks() {
    // Two in the left torso are off with the six of the engine; two in the right leg are on.
    let mut m = unit(10, false, &[(LOC_RL, 2), (LOC_LT, 2)]);
    m.x6_mut().sinks_off = 8;
    let (mut leg, mut wet) = (m, m);
    combat::destroy_location(&mut m, LOC_LT);
    assert_eq!((m.active_heat_sinks, m.x6().sinks_off), (8, 6), "both were off");
    combat::destroy_location(&mut leg, LOC_RL);
    assert_eq!((leg.active_heat_sinks, leg.x6().sinks_off, leg.leg_heat_sinks), (8, 8, 0), "both were on");
    let mut board = field(8, 8);
    board.get_mut(wet.pos).water = 2;
    wet.armor[LOC_LT] = 1;
    combat::apply_damage(&board, &mut wet, LOC_LT, false, 1, false, false, true, &mut Rng::new(1));
    assert!(wet.hull_breached(LOC_LT));
    assert_eq!((wet.active_heat_sinks, wet.x6().sinks_off), (8, 6), "a breach takes the same two");
}

#[test]
fn the_calculator_counts_wing_and_stealth() {
    let mut m = unit(10, false, &[]);
    (m.has_tsm, m.heat) = (true, 12);
    let mut far = Mech::from_template(1, 1, 1);
    (m.pos, far.pos) = (Coord::new(3, 38), Coord::new(3, 2));
    let best = |m: Mech| {
        let ms = [m, far];
        (0..=10).max_by(|a, b| sinks6::off_value(&ms, 0, *a).total_cmp(&sinks6::off_value(&ms, 0, *b))).unwrap()
    };
    // 12 and 2 for a run, less the sinks that are on, must leave 9.
    assert_eq!(best(m), 5);
    m.x6_mut().wing = 1;
    assert_eq!(best(m), 8, "a partial wing takes 3 more");
    m.x6_mut().wing = 0;
    (m.heat, m.stealth_active) = (7, true);
    assert_eq!(best(m), 0, "stealth armour adds 10");
}

#[test]
fn without_the_switch_and_in_snow() {
    let m = unit(4, true, &[]);
    // Main counts submerged sinks once each, at most 6; the switch brings p.103's "as much again as it cools".
    assert_eq!([false, true].map(|on| sinks6::water_bonus(&m, 2, on)), [4, 6]);
    assert_eq!([false, true].map(|on| sinks6::water_bonus(&m, 0, on)), [0, 0]);
    // Snow is no water: its cooling stays with the switch on.
    let mut board = field(8, 8);
    board.get_mut(m.pos).snow = true;
    let mut m = unit(10, false, &[]);
    m.x6_mut().sinks_off = 4;
    assert_eq!(cooled(&board, &mut m), 6 + 2);
}
