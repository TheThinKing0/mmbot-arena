// Core pp.102,180,202. Choosing to stay off must cancel an earlier pending On.
#[test]
fn fix25_keep_current() {
    let mut ms = pair(|x| x.sys_fitted = SYS_STEALTH | SYS_ECM);
    ms[0].has_ecm = true;
    ms[0].has_stealth_armor = true;
    ms[0].active_heat_sinks = 20;
    for m in &mut ms { m.num_weapons = 0; }
    let mut s = snap("STEP", ms, &[], &["WIRE6\t2", "X6\t7\t2\tsys_on=64\tsys_pending=1", "X6\t8\t2", "STEP\tEnd"]);
    wire6_read(&mut s).unwrap();
    assert_eq!(s.units[0].x6().sys_on, SYS_ECM);
    assert_eq!(wire6_step(&s), "STEP\t7:s1=0");
}

// Simultaneous End. The next pilot must see the same public state.
#[test]
fn fix25_simultaneous_end() {
    use bot_sim::steps6::{self, Step, Question};
    struct Watch;
    impl steps6::Policy for Watch {
        fn answer(&mut self, _: Step, _: &Board, ms: &[Mech], i: usize, _: Question, _: &[u8]) -> usize {
            assert_eq!(ms[1-i].x6().sys_on, 0);
            1
        }
    }
    let mut ms = pair(|x| x.sys_fitted = SYS_NULL);
    ms[1].x6_mut().sys_fitted = SYS_NULL;
    steps6::run(Step::End, &Board::new_flat(8,8), &mut ms, 0, &mut Watch);
    assert!(ms.iter().all(|m| m.x6().sys_on == SYS_NULL));
}

// Core pp.103–104,117,207. Includes automatic stale-order resets.
#[test]
fn fix25_shutdown() {
    use bot_sim::steps6::{questions, Step, Question};
    let mut m = unit(|x| x.sys_fitted = SYS_BLUE_SHIELD);
    m.shutdown = true;
    let sw = EquipmentSwitches::of(bot_sim::equipment_switches::SINKS_OFF);
    assert_eq!(questions(Step::End, sw, &m), [Question::Sinks]);
    m.pilot_unconscious = true;
    assert!(questions(Step::End, sw, &m).is_empty());
}

#[test]
fn fix25_automatic_resets() {
    for why in 0..3 {
        let mut ms = pair(|x| x.heat_order = 2);
        ms[0].shutdown = why == 0;
        ms[0].pilot_unconscious = why == 1;
        ms[0].x6_mut().woke = why == 2;
        for step in ["STEP\tMovement", "STEP\tHeat"] {
            assert_eq!(wire6_step(&snap("STEP", ms.clone(), &[], &["WIRE6\t2", step])), "STEP", "{why} {step}");
        }
    }
}

// Core pp.180,206. Sender slots in reverse order from the file. The laser
// points south, APDS north. Only the powered system can pay for an attack.
#[test]
fn fix25_split_defence() {
    use bot_sim::{pd6, special6, mech::{WeaponType, LOC_LT}};
    let board = Board::new_flat(8,8);
    for (laser, apds) in [(0,1), (1,0), (1,1), (0,0)] {
        let mut m = unit(|x| {
            x.sys_fitted = SYS_POINT_DEFENCE;
            x.pd[0] = PointDefence {kind: 1, loc: 2, destroyed: 0, used: 0};
            x.pd[1] = PointDefence {kind: 2, loc: 1, destroyed: 0, used: 0};
            x.pd_rear = 2;
        });
        m.pos = Coord::new(3,3);
        m.facing = 0;
        m.num_ammo = 0;
        m.add_ammo(WeaponType::APDSAmmo, LOC_LT, 1);
        let power = if laser + apds > 0 { 32 } else { 0 };
        let row = format!("pd=2,1,0,0,{laser},1,2,0,0,{apds},0,0,0,0,0,0,0,0,0,0\tsys_on={power}");
        read(&mut m, &row).unwrap();
        let mask = special6::ams_covering(&board, &m, Coord::new(3,4));
        assert_eq!(mask != 0, laser == 1);
        let mut t = m;
        let engagement = bot_sim::equipment_rules::Engagement { index: 0, covers: 255, system: 0 };
        assert_eq!(special6::engage(&mut t, &engagement), laser == 1);
        assert_eq!(t.weapon_heat_this_turn, 7 * laser);
        let flight = pd6::Flight {from: Coord::new(3,2), target: 0, weapon: WeaponType::LRM10, worth: None};
        assert_eq!(pd6::allot(&board, std::slice::from_mut(&mut m), &[flight])[0].is_some(), apds == 1);
        assert_eq!(m.weapon_heat_this_turn, 2 * apds);
        read(&mut m, "sys_on=32\tpd=2,1,0,0,1,2,0,0,0,0,0,0,0,0,0,0").unwrap();
        assert!(special6::ams_ready(&m));
    }
}

#[test]
fn fix25_independent_orders() {
    use bot_sim::steps6::{self, Step, Question};
    let mut ms = pair(|x| {
        x.sys_fitted = SYS_POINT_DEFENCE;
        x.pd[0] = PointDefence { kind: 1, loc: 2, destroyed: 0, used: 0 };
        x.pd[1] = PointDefence { kind: 2, loc: 3, destroyed: 0, used: 0 };
    });
    ms[0].crits[2][5] = CritSlot::PointDefence(0);
    ms[0].crits[3][4] = CritSlot::PointDefence(1);
    let mut s = snap("STEP", ms, &[], &["WIRE6\t2", "STEP\tEnd",
        "X6\t7\t2\tsys_on=32\tsys_pending=32\tpd=1,2,0,0,1,2,3,0,0,0,0,0,0,0,0,0,0,0,0,0", "X6\t8\t2"]);
    wire6_read(&mut s).unwrap();
    let reply = wire6_step(&s);
    assert!(reply.contains("p2.5=") && reply.contains("p3.4=") && !reply.contains("s32="), "{reply}");
    let m = &mut s.units[0];
    let qs = steps6::questions(Step::End, EquipmentSwitches::NONE, m);
    assert_eq!(qs, [Question::Defence(0), Question::Defence(1)]);
    for (index, on) in [(0, 0), (1, 1), (0, 1), (1, 0)] {
        let other = qs[1-index].get(m);
        qs[index].set(m, on);
        assert_eq!((qs[index].get(m), qs[1-index].get(m)), (on, other));
    }
    assert!(read(m, "sys_on=32\tpd=1,2,0,0,1,2,3,0,0,2,0,0,0,0,0,0,0,0,0,0").is_err());
}
