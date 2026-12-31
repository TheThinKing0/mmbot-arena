//! Compare ground passengers against the transport manager export, not Asset cards.
use bot_sim::{
    battle_armor::riding::*,
    mech::{EngineType, Mech, LOC_CT, LOC_LT, LOC_RT},
    other_targets::wire,
    unit::*,
};
use std::{env, fs, path::PathBuf};
fn location(kind: Host, loc: u8, rear: bool) -> Location {
    match (kind, loc) {
        (Host::Mek, 1..=3) => Location::Mek {
            internal: [0, LOC_CT, LOC_RT, LOC_LT][loc as usize] as u8,
            rear,
        },
        (Host::Tank, 2) => Location::Right,
        (Host::Tank, 3) => Location::Left,
        (Host::Tank, 4) => Location::Rear,
        _ => Location::Body,
    }
}
fn main() {
    let root = PathBuf::from(env::args_os().nth(1).expect("oracle folder"));
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    let raw = read("fire.in");
    let mut base = wire::read(
        &raw[raw.find("UNITS\t").unwrap()..raw.find("O1\t").unwrap()],
        &[EntityId(2)],
    )
    .unwrap();
    let u = &mut base.others[0];
    let Body::BattleArmor(s) = &mut u.body else {
        unreachable!()
    };
    s.suits.resize(6, s.suits[0].clone());
    s.shooting_strength = 6;
    let rider = u.id;
    let host = EntityId(2);
    let pose = u.pose;
    let mut m = Mech::new_empty(
        1,
        0,
        0,
        "host",
        50,
        0,
        false,
        EngineType::Standard,
        false,
        5,
        0,
        10,
        [0; 11],
        [true; 2],
        [true; 2],
    );
    m.alive = true;
    m.pos = pose.hex.unwrap();
    m.team = u.team;
    let mut t = u.clone();
    t.id = host;
    t.body = Body::Ground(Drive::Hover, Vehicle::default());
    t.mounts.clear();
    t.bins.clear();
    let mut counts = [0; 4];
    for line in read("transport.tsv").lines() {
        let col: Vec<_> = line.split('\t').collect();
        let mut state = base.clone();
        let kind = if col[1] == "mek" {
            Host::Mek
        } else {
            Host::Tank
        };
        let connection = if col[1] == "bay" {
            Connection::Bay(1)
        } else {
            Connection::Grips(0)
        };
        let num = |i: usize| col[i].parse::<u8>().unwrap();
        let loc = location(kind, num(2), num(3) != 0);
        let guns = [(EquipmentId(8), loc)];
        let view = if kind == Host::Mek {
            Unit::Mek(host, &m)
        } else {
            Unit::Other(&t)
        };
        assert!(load(&mut state, rider, view, connection, 1, &guns));
        assert_eq!(state.others[0].pose.hex, None);
        assert!(!load(&mut state, rider, view, connection, 1, &guns));
        match col[0] {
            "blocked" => {
                assert_eq!(
                    state.links[0].blocked.contains(&EquipmentId(8)),
                    num(4) == 1,
                    "{line}"
                );
                assert!(unload(&mut state, rider, host, pose));
                assert_eq!(state.others[0].pose.hex, pose.hex);
                assert!(state.links.is_empty());
                counts[0] += 1;
            }
            "hit" => {
                let left =
                    intercept(&mut state, host, kind, loc, num(4), num(5) == 1, 3, &guns).unwrap();
                assert_eq!(left, u32::from(num(7)), "{line}");
                for i in 1..=6 {
                    let suit = state.others[0].body.section(Location::Suit(i)).unwrap();
                    assert_eq!(
                        10 - suit.armor,
                        if i == num(6) { u16::from(num(8)) } else { 0 },
                        "{line}"
                    );
                }
                counts[1] += 1;
            }
            "excess" => {
                let loc = location(kind, 2, false);
                let side = [(EquipmentId(9), loc)];
                assert_eq!(
                    intercept(&mut state, host, kind, loc, 6, false, 18, &side),
                    Some(u32::from(num(2)))
                );
                assert_eq!(
                    state.links[0].blocked.contains(&EquipmentId(9)),
                    num(3) == 1
                );
                counts[2] += 1;
            }
            "wreck" => {
                assert_eq!(
                    wreck(
                        &mut state,
                        rider,
                        host,
                        kind,
                        num(3) == 1,
                        num(2),
                        Some(pose)
                    ),
                    Some(num(4) == 1),
                    "{line}"
                );
                assert!(state.links.is_empty());
                assert_eq!(state.others[0].alive, num(4) == 1);
                counts[3] += 1;
            }
            _ => panic!("{line}"),
        }
    }
    assert_eq!(counts, [38, 144, 2, 21]);
    println!("blocked, intercept, excess, wreck {counts:?}");
    for file in ["load.in", "ride.in", "unload.in"] {
        for (role, policy) in [(12, "queen"), (17, "council")] {
            let frame = read(file).replacen("queen", policy, 1);
            let answer = choose(&frame, role).unwrap();
            let index = answer
                .rsplit('\t')
                .next()
                .unwrap()
                .parse::<usize>()
                .unwrap();
            let option = frame.lines().nth(index + 1).unwrap();
            println!("{file} {policy} {option}");
            let action = option.split('\t').nth(1).unwrap();
            assert_eq!(
                action,
                match file {
                    "load.in" => "LOAD",
                    "ride.in" => "STAY",
                    _ => "UNLOAD",
                }
            );
            if file == "load.in" {
                let costly = frame.replacen("\t400\t10\n", "\t9900\t10\n", 1);
                assert_eq!(choose(&costly, role).unwrap(), "RIDE1\t1\t3\t0");
            }
        }
    }
}
