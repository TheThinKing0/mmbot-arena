//! Compare the Java oracle and the actual shared wire reader and simulator.
//! Inputs are local fixtures, never a shipped roster or a training record.
use bot_sim::{
    battle_armor::{resolve::*, *},
    other_targets::wire,
    unit::*,
};
use std::{env, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from(env::args_os().nth(1).expect("oracle directory"));
    let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
    let swarm = read("swarm.in");
    let start = swarm.find("UNITS\t").unwrap();
    let end = swarm.find("O1\t").unwrap();
    let state = wire::read(&swarm[start..end], &[EntityId(2)]).unwrap();
    let mut seen = 0;
    for line in read("damage.tsv").lines() {
        let mut t = line.split('\t');
        let _class = t.next().unwrap();
        let kind = match t.next().unwrap() {
            "NONE" | "ANTI_INFANTRY" | "INCENDIARY" => Packet::Normal,
            "FLECHETTE" => Packet::Flechette,
            "FRAGMENTATION" => Packet::Fragmentation,
            "NONPENETRATING" => Packet::Nonpenetrating,
            "NAIL_RIVET" => Packet::NailRivet { bar: 10 },
            _ => panic!("{line}"),
        };
        let v: Vec<u32> = t.map(|s| s.parse().unwrap()).collect();
        let mut copy = state.clone();
        let u = &mut copy.others[0];
        let impact = if v[1] == 1 {
            Impact::Area
        } else {
            Impact::Direct(2)
        };
        hit(u, impact, kind, v[0]).unwrap();
        let Body::BattleArmor(s) = &u.body else {
            unreachable!()
        };
        assert_eq!(s.shooting_strength as u32, v[2], "{line}");
        assert_eq!(survivors(s).count_ones(), v[3], "{line}");
        for (i, suit) in s.suits.iter().enumerate() {
            assert_eq!(
                [suit.section.armor as u32, suit.section.internal as u32],
                v[4 + i * 2..6 + i * 2],
                "{line}"
            );
        }
        settle(&mut copy);
        let Body::BattleArmor(s) = &copy.others[0].body else {
            unreachable!()
        };
        assert_eq!(s.shooting_strength as u32, v[12], "{line}");
        assert_eq!(copy.others[0].alive, v[12] > 0);
        assert_eq!(copy.links.is_empty(), v[12] == 0);
        seen += 1;
    }
    assert_eq!(seen, 144);
    let mut clusters = 0;
    let Body::BattleArmor(s) = &state.others[0].body else {
        unreachable!()
    };
    for row in read("cluster.tsv").lines() {
        let v: Vec<u8> = row.split('\t').map(|s| s.parse().unwrap()).collect();
        let mut squad = s.clone();
        squad.suits.resize(v[0] as usize, s.suits[0].clone());
        squad.shooting_strength = v[0];
        assert_eq!(
            gun_hits(&squad, Location::Squad, false, v[1].into()),
            Some(v[2]),
            "{row}"
        );
        clusters += 1;
    }
    assert_eq!(clusters, 66);
    let mut menus = 0;
    for file in [
        "walk.in",
        "aimed.in",
        "move.in",
        "fire.in",
        "contact.in",
        "swarm.in",
    ] {
        for (role, name) in [(12, "queen"), (17, "council")] {
            let menu = read(file).replacen("queen", name, 1);
            let answer = orders::choose(&menu, role).unwrap();
            let key: usize = answer.rsplit('\t').next().unwrap().parse().unwrap();
            let selected = menu
                .lines()
                .filter(|l| l.starts_with("O1\t"))
                .nth(key)
                .unwrap();
            assert!(!selected.ends_with("PASS"));
            println!("{name} {file} {selected}");
            assert!(orders::choose(&menu.replace("UNITS\t1", "UNITS\t9"), role).is_err());
            assert!(orders::choose(&menu.replace("strength=4", "strength=7"), role).is_err());
            menus += 1;
        }
    }
    let mut shared = 0;
    if let Some(file) = env::args_os().nth(2) {
        for row in fs::read_to_string(file)
            .unwrap()
            .lines()
            .filter(|row| row.starts_with("ba\t"))
        {
            let v: Vec<u8> = row
                .split('\t')
                .skip(1)
                .map(|n| n.parse().unwrap())
                .collect();
            let mut damaged = s.clone();
            damaged.suits[1].section.pending_destruction = true;
            let first = bot_sim::other_targets::suit(&damaged, v[1]);
            assert_eq!(
                [
                    first
                        .or_else(|| bot_sim::other_targets::suit(&damaged, 3))
                        .unwrap(),
                    1 + first.is_none() as u8
                ],
                v[2..]
            );
            shared += 1;
        }
        assert_eq!(shared, 12);
    }
    let pose = state.others[0].pose;
    // One incoming link, followed through a later movement phase.
    let mut host = bot_sim::mech::Mech::new_empty(
        1,
        0,
        0,
        "target",
        50,
        0,
        false,
        bot_sim::mech::EngineType::Standard,
        false,
        5,
        0,
        10,
        [0; 11],
        [true; 2],
        [true; 2],
    );
    host.team = 1;
    host.alive = true;
    host.pos = pose.hex.unwrap();
    let mut branch = state.clone();
    branch.links.clear();
    let view = Unit::Mek(EntityId(2), &host);
    assert!(attach(&mut branch, EntityId(1), view, 3));
    assert_eq!(branch.links[0].since_round, 3);
    assert!(!attach(&mut branch, EntityId(1), view, 3));
    let mut second = branch.others[0].clone();
    second.id = EntityId(3);
    branch.others.push(second);
    assert!(!attach(&mut branch, EntityId(3), view, 3));
    let dest = host.pos.neighbor(1);
    follow(&mut branch, EntityId(2), dest, -1);
    assert_eq!(branch.others[0].pose.hex, Some(dest));
    assert_eq!(branch.others[0].pose.elevation, -1);
    assert_eq!(branch.others[1].pose, pose);
    assert_eq!(state.others[0].pose, pose);
    branch.validate(&[EntityId(2)]).unwrap();
    for (cause, damage) in [
        (Detach::Voluntary, 0),
        (Detach::HostDestroyed, 0),
        (Detach::Jump { mp_used: 3 }, 12),
        (Detach::Fall { suit: 3, roll: 6 }, 6),
        (Detach::Fall { suit: 2, roll: 12 }, 11),
        (Detach::BrushOff { suit: 3, points: 5 }, 5),
        (Detach::Drowned, 0),
        (Detach::Captured, 0),
    ] {
        let mut copy = state.clone();
        assert_eq!(
            dislodge(&mut copy, EntityId(1), EntityId(2), pose, cause),
            Some(damage)
        );
        assert!(copy.links.is_empty());
        let actor = &copy.others[0];
        if let Detach::HostDestroyed = cause {
            assert!(!actor.mobility.moved);
        } else {
            assert!(actor.mobility.moved);
        }
        if let Detach::Fall { suit: 3, roll: 6 } = cause {
            assert_eq!(actor.body.section(Location::Suit(3)).unwrap().armor, 4);
        }
        if let Detach::Jump { mp_used: 3 } = cause {
            for n in 1..=4 {
                assert_eq!(actor.body.section(Location::Suit(n)).unwrap().armor, 7);
            }
        }
        assert_eq!(
            dislodge(&mut copy, EntityId(1), EntityId(2), pose, cause),
            None
        );
    }
    println!("{seen} packets, {clusters} cluster rolls, {menus} decisions, {shared} shared suit rolls, 8 detach checks");
}
