//! E2: Angel suites, suites and probes switched off, Streak launchers, the switch step. The field itself, the probe ranges, smoke
//! and the piloting pod are main's: `new_design_checks.rs`.
use bot_sim::combat::{self, WeaponDeclaration};
use bot_sim::ecm6::{self, EcmFlags};
use bot_sim::equipment_switches::{EquipmentSwitches, ELECTRONICS_OFF};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{self, Policy, Question, Shared, Step};
use bot_sim::{alternating_turns, fire_smoke, probe};

const ON: EquipmentSwitches = EquipmentSwitches::of(ELECTRONICS_OFF);
const GUARDIAN: u8 = 0;

/// 55 tons, column 8, facing up the column (team 0) or down (team 1).
fn unit(id: u8, team: u8, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "E2", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [20; 11],
        [true; 2], [true; 2]);
    m.pos = Coord::new(8, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m
}

/// A suite as release 0.1.3 has it, or an Angel.
fn fit_ecm(m: &mut Mech, kind: u8, loc: usize) {
    m.has_ecm = true;
    m.push_crit(loc, CritSlot::ECM);
    if kind != GUARDIAN {
        m.x6_mut().ecm_kind = kind;
    }
}

fn fit_probe(m: &mut Mech, range: u8) {
    (m.has_bap, m.probe_range) = (true, range);
    m.push_crit(LOC_LT, CritSlot::BAP);
}

/// The systems have a switch, and it is on.
fn switchable(m: &mut Mech, bits: u16) {
    let mut x = m.x6_mut();
    x.sys_fitted |= bits;
    x.sys_on |= bits;
}

fn smoke(b: &mut Board, y: i16, level: u8) {
    let h = b.get_mut(Coord::new(8, y));
    h.smoke = level;
    fire_smoke::set_haze(h);
}

fn inside(b: &Board, ms: &[Mech], i: usize) -> bool {
    ecm6::pair(b, ms, &ms[i], &ms[i]).attacker()
}

#[test]
fn what_stops_a_suite() {
    let b = Board::new_flat(16, 30);
    for kind in [GUARDIAN, ECM_ANGEL] {
        let mut ms = vec![unit(0, 0, 20), unit(1, 1, 14)];
        assert!(!inside(&b, &ms, 0), "no suite");
        fit_ecm(&mut ms[1], kind, LOC_RT);
        assert!(inside(&b, &ms, 0) && !inside(&b, &ms, 1), "6 hexes, and not its own side");
        assert_eq!(ecm6::pair(&b, &ms, &ms[0], &ms[0]).breaks_streak(), kind == ECM_ANGEL);
        ms[1].pilot_unconscious = true;
        assert!(inside(&b, &ms, 0), "an unconscious pilot does not switch it off");
        let off: [(&str, fn(&mut Mech)); 5] = [
            ("shut down", |m| m.shutdown = true),
            ("destroyed suite", |m| m.has_ecm = false),
            ("breached location (p.127)", |m| m.hull_breaches |= 1 << LOC_RT),
            ("switched off", |m| m.x6_mut().sys_fitted |= SYS_ECM),
            ("still off the map", |m| m.walk_on = 1),
        ];
        for (why, f) in off {
            let mut other = ms.clone();
            f(&mut other[1]);
            assert!(!inside(&b, &other, 0), "{why}");
        }
        ms[1].hull_breaches |= 1 << LOC_LT;
        assert!(inside(&b, &ms, 0), "a breach elsewhere");
    }
}

#[test]
fn only_the_ends_of_the_line_count() {
    let b = Board::new_flat(16, 30);
    let mut ms = vec![unit(0, 0, 20), unit(1, 1, 6), unit(2, 1, 13)];
    fit_ecm(&mut ms[2], GUARDIAN, LOC_RT);
    assert_eq!(ecm6::pair(&b, &ms, &ms[0], &ms[1]), EcmFlags::NONE, "7 from both ends");
    ms[2].pos.y = 14;
    let f = ecm6::pair(&b, &ms, &ms[0], &ms[1]);
    assert!(f.attacker() && !f.target() && !f.attacker_angel());
    ms[2].pos.y = 12;
    ms[2].x6_mut().ecm_kind = ECM_ANGEL;
    let f = ecm6::pair(&b, &ms, &ms[0], &ms[1]);
    assert!(!f.attacker() && f.target() && f.target_angel() && f.breaks_streak());
}

/// The suite of a forecast copy moves with it if the unit has new state; that of release 0.1.3 stays, so that no score changes.
#[test]
fn a_forecast_copy_and_its_field() {
    let b = Board::new_flat(16, 30);
    for (kind, moves) in [(GUARDIAN, false), (ECM_ANGEL, true)] {
        let mut ms = vec![unit(0, 0, 25), unit(1, 1, 5)];
        fit_ecm(&mut ms[0], kind, LOC_RT);
        assert!(!ecm6::pair(&b, &ms, &ms[1], &ms[0]).attacker());
        let mut moved = ms[0];
        moved.pos.y = 11;
        let f = ecm6::pair(&b, &ms, &ms[1], &moved);
        assert_eq!((f.attacker(), f.target()), (moves, moves));
    }
}

fn tn(b: &Board, ms: &[Mech]) -> Option<i32> {
    let mut ms = ms.to_vec();
    combat::refresh_pods(b, &mut ms);
    combat::weapon_to_hit_full(b, &ms, 0, 1, 0, 0, false).map(|t| t.0)
}

#[test]
fn an_angel_jams_a_bloodhound_and_a_switch_ends_a_probe() {
    let mut b = Board::new_flat(16, 30);
    let mut ms = vec![unit(0, 0, 20), unit(1, 1, 16), unit(2, 1, 14)];
    ms[0].add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap();
    let clear = tn(&b, &ms).unwrap();
    smoke(&mut b, 16, 1);
    fit_probe(&mut ms[0], probe::BLOODHOUND);
    fit_ecm(&mut ms[2], GUARDIAN, LOC_RT);
    assert_eq!(tn(&b, &ms), Some(clear), "a Bloodhound ignores a Guardian");
    ms[2].x6_mut().ecm_kind = ECM_ANGEL;
    assert_eq!(tn(&b, &ms), Some(clear + 1));
    ms[2].pos.y = 13;
    assert_eq!(tn(&b, &ms), Some(clear), "E2-R2: only the target is inside");
    ms[0].x6_mut().sys_fitted |= SYS_PROBE;
    assert_eq!(tn(&b, &ms), Some(clear + 1), "probe switched off");
}

/// Rounds used and damage done by Streak SRM 6 attacks over many seeds.
fn streaks(kind: Option<u8>, ecm_y: i16, ams: bool) -> Vec<(u16, u32)> {
    (0..200).map(|seed| {
        let mut b = Board::new_flat(16, 30);
        let mut ms = vec![unit(0, 0, 18), unit(1, 1, 15), unit(2, 1, ecm_y)];
        ms[0].add_weapon(WeaponType::StreakSRM6, LOC_RT, false).unwrap();
        ms[0].add_ammo(WeaponType::StreakSRM6, LOC_LT, 1);
        if let Some(kind) = kind {
            fit_ecm(&mut ms[2], kind, LOC_RT);
        }
        if ams {
            assert!(ms[1].add_ams(LOC_CT, false));
            ms[1].ams_ammo = 12;
        }
        let total = |m: &Mech| m.total_armor() + m.total_internal();
        let (rounds, points) = (ms[0].ammo[0].shots, total(&ms[1]));
        let d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
        combat::resolve_weapon_phase(&mut b, &mut ms, &[d], &mut Rng::new(seed));
        (rounds - ms[0].ammo[0].shots, points - total(&ms[1]))
    }).collect()
}

#[test]
fn streak_under_an_angel_suite() {
    let hits = |v: &[(u16, u32)]| v.iter().filter(|x| x.0 == 1).map(|x| x.1).collect::<Vec<_>>();
    for (kind, y) in [(None, 5), (Some(GUARDIAN), 10), (Some(ECM_ANGEL), 5)] {
        let v = streaks(kind, y, false);
        assert!(v.iter().any(|x| x.0 == 0) && !hits(&v).is_empty());
        assert!(v.iter().all(|x| x.1 == 12 * u32::from(x.0)), "every missile hits, or nothing is fired");
    }
    // 6 from the target alone, 6 from the shooter alone
    for y in [9, 24] {
        let v = streaks(Some(ECM_ANGEL), y, false);
        assert!(v.iter().any(|x| x.0 == 0), "a missed roll still does not fire");
        let d = hits(&v);
        assert!(d.iter().all(|&x| (4..=12).contains(&x)) && d.iter().any(|&x| x < 12) && d.contains(&12));
    }
    assert!(hits(&streaks(None, 5, true)).iter().all(|&x| x == 8), "AMS: the fixed row 7");
    assert!(hits(&streaks(Some(ECM_ANGEL), 9, true)).contains(&0), "AMS and Angel: a roll at -4");
}

#[test]
fn a_departed_probe_has_no_hex_to_jam() {
    let b=Board::new_flat(16,17);
    let mut suite=unit(103,0,1);
    fit_ecm(&mut suite,GUARDIAN,LOC_RT);
    let mut departed=unit(204,1,-1);
    departed.pos=Coord::new(7,-1);
    fit_probe(&mut departed,5);
    departed.alive=false;
    let mut roster=[suite,departed];
    combat::refresh_pods(&b,&mut roster);
    assert!(!roster[1].probe_jammed);
    assert!(!ecm6::reaches(&b,&suite,1,departed.pos));
    roster[1].alive=true;
    roster[1].pos=Coord::new(7,0);
    combat::refresh_pods(&b,&mut roster);
    assert!(roster[1].probe_jammed);
}

/// The lasers resolve first and nearly always take the suite's torso; the Streak salvo must still roll for its missiles.
#[test]
fn a_suite_lost_in_the_phase_works_to_its_end() {
    let mut b = Board::new_flat(16, 30);
    let mut ms = vec![unit(0, 0, 18), unit(1, 1, 15), unit(2, 0, 16)];
    for _ in 0..12 {
        ms[2].add_weapon(WeaponType::MediumLaser, LOC_CT, false).unwrap();
    }
    ms[0].add_weapon(WeaponType::StreakSRM6, LOC_RT, false).unwrap();
    ms[0].add_ammo(WeaponType::StreakSRM6, LOC_LT, 1);
    (ms[0].gunnery, ms[2].gunnery) = (0, 0);
    fit_ecm(&mut ms[1], ECM_ANGEL, LOC_RT);
    ms[1].armor = [250; 11];
    (ms[1].armor[LOC_RT], ms[1].internal[LOC_RT]) = (0, 1);
    let shot = |i, mask| WeaponDeclaration { target_idx: 1, weapon_mask: mask, ..WeaponDeclaration::hold(i) };
    let (mut lost, mut full, n) = (0, 0, 100);
    for seed in 0..n {
        let mut after = ms.clone();
        combat::resolve_weapon_phase(&mut b, &mut after, &[shot(2, 0xfff), shot(0, 1)], &mut Rng::new(seed));
        lost += u64::from(after[1].internal[LOC_RT] == 0);
        full += u64::from(after[0].total_damage_dealt == 12);
    }
    assert!(lost * 2 > n && full * 4 < n, "{lost} suites lost, {full} full salvos in {n}");
}

struct AllOff(Vec<usize>);
impl Policy for AllOff {
    fn answer(&mut self, _: Step, _: &Board, _: &[Mech], i: usize, q: Question, options: &[u8]) -> usize {
        assert!(matches!(q, Question::System(SYS_ECM | SYS_PROBE)));
        self.0.push(i);
        options.iter().position(|&v| v == 0).unwrap()
    }
}

#[test]
fn switches() {
    let mut b = Board::new_flat(16, 30);
    let mut ms = vec![unit(0, 0, 20), unit(1, 1, 15), unit(2, 0, 10)];
    ms[0].vr_pod = true;
    for m in &mut ms[..2] {
        fit_ecm(m, GUARDIAN, LOC_RT);
        switchable(m, SYS_ECM);
    }
    fit_probe(&mut ms[1], 4);
    switchable(&mut ms[1], SYS_PROBE);
    assert!([Step::Start, Step::End].iter().all(|&s| steps6::questions(s, EquipmentSwitches::NONE, &ms[0]).is_empty()), "ELECTRONICS_OFF");
    b.switches = ON;
    for step in [Step::Start, Step::End] {
        assert_eq!([0, 1, 2].map(|i| steps6::questions(step, ON, &ms[i]).len()), [1, 2, 0]);
    }
    assert!(steps6::questions(Step::Movement, ON, &ms[0]).is_empty());
    ms[1].has_ecm = false;
    assert_eq!(steps6::questions(Step::End, ON, &ms[1]), [Question::System(SYS_PROBE)], "a destroyed suite has no switch");
    ms[1].has_ecm = true;

    // side 1 lost Initiative and chooses first
    combat::refresh_pods(&b, &mut ms);
    assert!(ms[0].pod_blind && ms[1].probe_jammed);
    let mut off = AllOff(vec![]);
    steps6::run(Step::End, &b, &mut ms, 1, &mut off);
    assert_eq!(off.0, [1, 1, 0]);
    assert!(!inside(&b, &ms, 0) && ms[..2].iter().all(|m| m.x6().sys_on == 0));
    assert!(!ms[0].pod_blind && !ms[1].probe_jammed, "refreshed after the change");

    // the bots switch everything on again
    steps6::run(Step::End, &b, &mut ms, 0, &mut Shared);
    assert_eq!([ms[0].x6().sys_on, ms[1].x6().sys_on], [SYS_ECM, SYS_ECM | SYS_PROBE]);
    assert!(ms[0].pod_blind && ms[1].probe_jammed);

    // Core pp.103–104,117 and 0461. Neither may change electronics.
    ms[0].pilot_unconscious = true;
    ms[1].shutdown = true;
    let mut off = AllOff(vec![]);
    steps6::run(Step::End, &b, &mut ms, 0, &mut off);
    assert!(off.0.is_empty());
}

/// The board's word is the one source: a unit of a design of 0.1.3, made without it, is asked and goes off and on.
#[test]
fn the_board_gives_a_plain_suite_its_switch() {
    let mut b = Board::new_flat(16, 30);
    let mut ms = vec![unit(0, 0, 20), unit(1, 1, 15)];
    fit_ecm(&mut ms[1], GUARDIAN, LOC_RT);
    fit_probe(&mut ms[1], 4);
    combat::refresh_pods(&b, &mut ms);
    let before = ms.clone();
    b.switches = EquipmentSwitches::NONE;
    steps6::run(Step::End, &b, &mut ms, 0, &mut AllOff(vec![]));
    assert!(ms == before && inside(&b, &ms, 0), "nobody is asked");
    b.switches = ON;
    assert_eq!(steps6::questions(Step::End, ON, &ms[1]), [Question::System(SYS_ECM), Question::System(SYS_PROBE)]);
    assert!([SYS_ECM, SYS_PROBE].iter().all(|&s| Question::System(s).get(&ms[1]) == 1), "on from the start");
    steps6::run(Step::End, &b, &mut ms, 0, &mut Shared);
    assert!(ms == before && ms[1].x6_empty(), "a bot leaves both on, without a record");
    steps6::run(Step::End, &b, &mut ms, 0, &mut AllOff(vec![]));
    assert!(!ecm6::suite_works(&ms[1]) && !inside(&b, &ms, 0) && probe::range(&ms[1]) == 0);
    steps6::run(Step::End, &b, &mut ms, 0, &mut Shared);
    assert!(ecm6::suite_works(&ms[1]) && inside(&b, &ms, 0) && probe::range(&ms[1]) == 4);
}

#[test]
fn a_watchdog_has_one_switch() {
    let mut b = Board::new_flat(16, 30);
    b.switches = ON;
    let mut ms = vec![unit(0, 0, 20)];
    fit_ecm(&mut ms[0], GUARDIAN, LOC_RT);
    (ms[0].has_bap, ms[0].probe_range, ms[0].probe_in_suite) = (true, 5, true);
    switchable(&mut ms[0], ecm6::SYS_WATCHDOG);
    let q = Question::System(ecm6::SYS_WATCHDOG);
    assert_eq!(steps6::questions(Step::End, ON, &ms[0]), [q]);
    q.set(&mut ms[0], 0);
    assert!(!ecm6::suite_works(&ms[0]) && probe::range(&ms[0]) == 0);
    steps6::run(Step::End, &b, &mut ms, 0, &mut Shared);
    assert_eq!(ms[0].x6().sys_on, ecm6::SYS_WATCHDOG);
    assert!(ecm6::suite_works(&ms[0]) && probe::range(&ms[0]) == 5);
}

#[test]
fn calculators() {
    let b = Board::new_flat(16, 30);
    let mut ms = vec![unit(0, 0, 20), unit(1, 1, 14), unit(2, 0, 18)];
    ms[1].add_weapon(WeaponType::StreakSRM6, LOC_RT, false).unwrap();
    ms[1].add_ammo(WeaponType::StreakSRM6, LOC_LT, 1);
    let spec = WeaponType::StreakSRM6.spec();
    assert_eq!(ecm6::streak_share(&spec, true.into()), 1.0, "a Guardian does nothing");
    assert_eq!(ecm6::cover_value(&b, &ms, 0, &ms[0]), 0.0);
    fit_ecm(&mut ms[0], GUARDIAN, LOC_RT);
    switchable(&mut ms[0], SYS_ECM);
    assert_eq!(ecm6::cover_value(&b, &ms, 0, &ms[0]), 0.0, "nothing for a Guardian to spoil");
    let shot = [WeaponDeclaration { target_idx: 2, weapon_mask: 1, ..WeaponDeclaration::hold(1) }];
    let open = alternating_turns::incoming_declared(&b, &ms, &shot, 2).damage;
    ms[0].x6_mut().ecm_kind = ECM_ANGEL;
    let v = ecm6::cover_value(&b, &ms, 0, &ms[0]);
    assert!(v > 0.0);
    let mut far = ms[0];
    far.pos.y = 29;
    assert_eq!(ecm6::cover_value(&b, &ms, 0, &far), 0.0);
    assert!(alternating_turns::incoming_declared(&b, &ms, &shot, 2).damage < open);
}

/// A push moves the pod out of the field or not. The state is noted for the next phase, not in the middle of this one.
#[test]
fn field_state_follows_a_push() {
    let mut pushed = 0;
    for seed in 0..60 {
        let mut b = Board::new_flat(16, 30);
        let mut ms = vec![unit(0, 0, 20), unit(1, 1, 14), unit(2, 1, 19)];
        ms[0].vr_pod = true;
        fit_ecm(&mut ms[1], ECM_ANGEL, LOC_RT);
        let push = combat::PhysicalDeclaration { attacker_idx: 2, target_idx: 0, kind: combat::PhysicalKind::Push, physical_twist: 0,
            table: combat::PhysTable::Full, x6: Default::default() };
        combat::resolve_physical_phase(&mut b, &mut ms, &[push], &mut Rng::new(seed));
        let away = ms[0].pos.distance(ms[1].pos) == 7;
        pushed += u32::from(away);
        combat::resolve_end_phase(&b, &mut ms, &mut Rng::new(seed));
        assert_eq!(ms[0].pod_blind, !away);
    }
    assert!(pushed > 0);
}

/// Core pp.79,196,200. Legacy field query on an occupied hex and a unit-to-unit
/// forecast must agree. The terrain-only query still addresses the lake bed.
#[test]
fn fix25_main_ecm_receiver() {
    let mut b = Board::new_flat(16, 30);
    b.switches = EquipmentSwitches::NONE;
    let mut ms = [unit(0, 0, 20), unit(1, 1, 12), unit(2, 1, 10), unit(3, 0, 13)];
    fit_ecm(&mut ms[2], GUARDIAN, LOC_CT);
    let pos = ms[1].pos;
    b.get_mut(pos).water = 2;
    assert!(!combat::is_under_enemy_ecm(&b, &ms, 0, pos));
    bot_sim::charge_dfa::live_charge_order(&mut ms, 1, 3, true, 3);
    for depth in [0, 2] {
        b.get_mut(ms[2].pos).water = depth;
        assert_eq!(combat::is_under_enemy_ecm(&b, &ms, 0, pos), depth == 0);
        assert_eq!(ecm6::pair(&b, &ms, &ms[0], &ms[1]).target(), depth == 0);
        assert_eq!(ecm6::reaches(&b, &ms[2], 0, pos), depth == 2);
        assert_eq!(combat::is_under_enemy_ecm(&b, &ms, 0, ms[0].pos), false);
    }
}
