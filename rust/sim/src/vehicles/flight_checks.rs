use super::{design, flight::*, plan};
use crate::{
    blk::Blk,
    other_targets::{
        resolve::{self as hits, Critical, FollowUp, Power},
        wire,
    },
    rng::Rng,
    unit::*,
};
use std::fs::read_to_string;
fn fixtures() -> Option<std::path::PathBuf> {
    std::env::var_os("FLIGHT_ORACLE").map(Into::into)
}

#[test]
fn flight_designs() {
    let Some(dir) = fixtures() else { return };
    let mut count = 0;
    for row in read_to_string(dir.join("archive.tsv")).unwrap().lines() {
        let f: Vec<_> = row.split('\t').collect();
        let file = read_to_string(dir.join(format!("{}.blk", f[0]))).unwrap();
        let b = Blk::read(&file).unwrap_or_else(|e| panic!("{row} {e}"));
        let unit = design::read(&b).unwrap_or_else(|e| panic!("{row} {e}"));
        assert_eq!(unit.kg.to_string(), f[1]);
        assert_eq!(unit.cruise.to_string(), f[2]);
        let armor = (1..=6)
            .filter_map(|i| unit.body.location(i))
            .map(|l| unit.body.section(l).unwrap().armor.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(armor, f[3], "{row}");
        assert_eq!(
            unit.body
                .section(Location::Rotor)
                .unwrap()
                .internal
                .to_string(),
            f[4]
        );
        count += 1;
    }
    assert_eq!(count, 131);
    let mut sheets = 0;
    for raw in read_to_string(dir.join("sheets.tsv"))
        .unwrap()
        .split_terminator("END\n")
    {
        let state = wire::read(raw, &[]).unwrap_or_else(|e| panic!("{e}: {raw}"));
        assert_eq!(state.others[0].body.location(5), Some(Location::Rotor));
        sheets += 1;
    }
    println!("{count} designs and {sheets} VTOL sheets");
    assert_eq!(sheets, 131);
}

fn actor(dir: &std::path::Path) -> OtherUnit {
    let raw = read_to_string(dir.join("3.menu")).unwrap();
    let sheets = raw
        .split_once('\n')
        .unwrap()
        .1
        .split_once("\nMENU")
        .unwrap()
        .0;
    wire::read(sheets, &[]).unwrap().others.remove(0)
}
#[test]
fn flight_core() {
    let Some(dir) = fixtures() else { return };
    let u = actor(&dir);
    let mut n = 0;
    for line in read_to_string(dir.join("cases.tsv")).unwrap().lines() {
        let f: Vec<_> = line.split('\t').collect();
        let val = |i: usize| f[i].parse::<i16>().unwrap();
        match f[0] {
            "arc" => {
                let at = crate::hex::Coord::new(val(2), val(3));
                assert_eq!(
                    super::rules::in_arc(Location::Front, u.pose.hex.unwrap(), val(1) as u8, at),
                    f[4] == "true",
                    "{line}"
                );
            }
            "rotor" => {
                let mut b = u.body.clone();
                if let Body::Vtol(_, ref mut flight) = b {
                    flight.rotor.armor = 50;
                }
                assert_eq!(
                    crate::other_targets::damage(
                        &mut b,
                        Location::Rotor,
                        val(2) as u32,
                        f[1] == "true"
                    ),
                    Some(val(3) as u32),
                    "{line}"
                );
            }
            "hit" => {
                let hit = crate::other_targets::vehicle_hit(
                    true,
                    0,
                    val(2) as u8,
                    val(3) as u8,
                    1,
                    f[1] == "true",
                );
                assert_eq!(
                    (hit.index, hit.motive, hit.critical),
                    (val(4) as u8, f[5] == "true", f[6] == "true"),
                    "{line}"
                );
            }
            "fall" => {
                assert_eq!(
                    fall_damage(val(1) as u32 * 1000, val(2) as u16, 1.),
                    val(3) as u32,
                    "{line}"
                );
                assert_eq!(val(4), 0);
            }
            "valid" => {
                let s = Surface {
                    depth: val(1),
                    foliage: (val(2) >= 0).then(|| val(2)),
                    roof: (val(3) >= 0).then(|| val(3)),
                    ..Surface::default()
                };
                assert_eq!(s.valid(val(4)), f[5] == "true", "{line}");
            }
            "move" => {
                let h = val(1);
                let (code, delta) = match f[2] {
                    "UP" => ("U", 1),
                    "DOWN" => ("D", -1),
                    "TURN_LEFT" => ("L", 0),
                    "TURN_RIGHT" => ("R", 0),
                    "FORWARDS" => ("F", 0),
                    _ => panic!(),
                };
                let mut a = u.clone();
                a.pose.elevation = h;
                let path = format!("{code}:{}:0", h + delta);
                let result = route(&a, 0, &path, 1, u16::from(code == "F"), 1);
                assert_eq!(result.is_ok(), val(3) == 1, "{line}");
                if let Ok(r) = result {
                    assert_eq!(r.unit.pose.elevation, val(4), "{line}");
                }
            }
            "step" => {
                let s = Surface {
                    level: val(1),
                    foliage: (val(3) > 0).then(|| val(3)),
                    ..Surface::default()
                };
                assert_eq!(s.cross(val(2)).unwrap_or(-1), val(4), "{line}");
            }
            "tmm" => {
                let air = val(1) > 0;
                let spent = f[2] != "MOVE_NONE";
                assert_eq!(modifier(val(3) as u16, air, spent), val(4) as u32, "{line}");
                assert_eq!(flak(air, spent), f[5] == "true", "{line}");
            }
            "crit" => {
                let effect = hits::critical(
                    &u,
                    Location::Rotor,
                    val(1) as u8,
                    Power::CombustionOrFuelCell,
                    false,
                );
                let id = match effect {
                    None => -1,
                    Some(Critical::Rotor) => 17,
                    Some(Critical::LostRotor) => 18,
                    Some(Critical::FlightStabiliser) => 19,
                    _ => panic!(),
                };
                assert_eq!(id, val(2), "{line}");
            }
            "slip" => assert_eq!(
                val(1) > 1 && f[2] == "MOVE_VTOL_RUN",
                f[3] == "true",
                "{line}"
            ),
            "drift" => assert_eq!(
                slip_distance(val(1) as u16 + 1, val(2) as u16, false),
                val(3) as u16,
                "{line}"
            ),
            "crash" => assert_eq!(
                slip_damage(val(2) as u32 * 1000, val(1) as u16),
                val(3) as u32,
                "{line}"
            ),
            _ => panic!("{line}"),
        }
        n += 1;
    }
    println!("{n} Core flight rows");
    assert_eq!(n, 571);
}
#[test]
fn flight_orders() {
    let Some(dir) = fixtures() else { return };
    for n in 1..=9 {
        let raw = read_to_string(dir.join(format!("{n}.menu"))).unwrap();
        for role in ["queen", "council"] {
            let packet = raw.replacen("queen", role, 1);
            let r = plan::answer(&packet, role).unwrap_or_else(|e| panic!("{n}: {e}"));
            let i: usize = r.strip_prefix("GROUND\t1\t10\t").unwrap().parse().unwrap();
            let order = packet
                .lines()
                .filter(|s| s.starts_with("V1\t") || s.starts_with("F1\t"))
                .nth(i)
                .unwrap();
            println!("{n} {role} {order}");
            if matches!(n, 4 | 8) {
                assert!(order.starts_with("F1\t10\t11\t"));
            }
            if matches!(n, 2 | 6 | 9) {
                assert_eq!(order, "F1\t10\t-1\t-1\t-1\t-");
            }
            if n % 2 == 1 && n < 9 {
                assert!(order.starts_with("V1\t10\t"));
                assert!(plan::answer(&packet.replacen("F:", "U:", 1), role).is_err());
            }
        }
    }
}
#[test]
fn flight_followups() {
    let Some(dir) = fixtures() else { return };
    let mut rng = Rng::new(7);
    let u = actor(&dir);
    let site = Site {
        minimum: 0,
        landing_allowed: true,
        slip_can_land: true,
        water: false,
        gravity: 1.,
        fusion: true,
        power: Power::FusionOrFission,
        effective: false,
    };
    for roll in [8, 9] {
        let mut a = u.clone();
        let mut events = vec![];
        hits::apply_critical(
            &mut a,
            Location::Rear,
            Critical::Engine,
            &mut rng,
            &mut events,
        );
        assert_eq!(events, [FollowUp::ForcedLanding]);
        let crash = resolve(&mut a, Failure::Hit(events[0]), &site, roll, 2, &mut rng).unwrap();
        assert_eq!(crash.damage, if roll == 9 { 0 } else { 10 });
        assert_eq!(a.pose.elevation, 0);
        assert!(crash
            .groups
            .iter()
            .all(|g| g.location != Some(Location::Rotor)));
    }
    let mut a = u.clone();
    let mut events = vec![];
    hits::apply_critical(
        &mut a,
        Location::Rotor,
        Critical::LostRotor,
        &mut rng,
        &mut events,
    );
    assert_eq!(events, [FollowUp::Crash]);
    let crash = resolve(&mut a, Failure::Hit(events[0]), &site, 12, 1, &mut rng).unwrap();
    assert_eq!(crash.damage, 10);
    assert_eq!(a.pose.facing, 0);
    apply_pending(&mut a).unwrap();
    assert_eq!(a.mobility.current_mp, 0);
    assert!(crash
        .groups
        .iter()
        .all(|g| g.location != Some(Location::Rotor)));
    let mut a = u.clone();
    let crash = resolve(
        &mut a,
        Failure::Slip { hexes: 4, side: 1 },
        &site,
        0,
        0,
        &mut rng,
    )
    .unwrap();
    assert_eq!(crash.damage, 9);
    assert!(matches!(
        a.body,
        Body::Vtol(
            _,
            Flight {
                crashed_this_turn: true,
                ..
            }
        )
    ));
    assert_eq!(u.pose.elevation, 4);
    let mut a = u.clone();
    assert!(drift_step(
        &mut a,
        0,
        Surface {
            level: 1,
            ..Surface::default()
        },
        3
    )
    .unwrap()
    .is_none());
    assert_eq!(a.pose.elevation, 3);
    let event = drift_step(
        &mut a,
        1,
        Surface {
            level: 2,
            foliage: Some(2),
            ..Surface::default()
        },
        3,
    )
    .unwrap();
    assert!(matches!(event, Some(Failure::Slip { hexes: 2, side: 1 })));
    assert_eq!(
        resolve(&mut a, event.unwrap(), &site, 0, 0, &mut rng)
            .unwrap()
            .damage,
        5
    );
    assert_eq!(a.pose.elevation, 0);
}
#[test]
fn flight_rounding() {
    assert_eq!(slip_distance(4, 4, false), 2);
    assert_eq!(slip_distance(1, 2, true), 1);
    assert_eq!(slip_damage(21000, 4), 9);
    assert_eq!(fall_damage(21000, 3, 1.), 8);
    assert_eq!(fall_damage(15000, 2, 0.5), 3);
}

#[test]
fn flight_live_loadouts() {
    let Some(dir) = fixtures() else { return };
    let mut shots = 0;
    for n in 1..=129 {
        let raw = read_to_string(dir.join(format!("fire-{n}.menu"))).unwrap();
        for role in ["queen", "council"] {
            let packet = raw.replacen("queen", role, 1);
            let r = plan::answer(&packet, role).unwrap_or_else(|e| panic!("{n}: {e}"));
            let index: usize = r.strip_prefix("GROUND\t1\t10\t").unwrap().parse().unwrap();
            let order = packet
                .lines()
                .filter(|l| l.starts_with("F1\t"))
                .nth(index)
                .unwrap();
            shots += usize::from(order.starts_with("F1\t10\t11\t"));
        }
    }
    println!("258 firing decisions, {shots} selected volleys");
    assert_eq!(shots, 224);
}

#[test]
fn flight_server_interruptions() {
    let Some(dir) = fixtures() else { return };
    // Reproduce the server fixture's 8s on the normal location table.
    let seed = (0..100000)
        .find(|&seed| {
            let mut r = Rng::new(seed);
            (0..3).all(|_| r.roll_2d6() == 8)
        })
        .unwrap();
    let mut checked = 0;
    for row in read_to_string(dir.join("interruptions.tsv"))
        .unwrap()
        .lines()
    {
        let name = row.split('\t').next().unwrap();
        let mut u = actor(&dir);
        u.piloting = Some(if name == "land" { 4 } else { 5 });
        u.mounts.clear();
        u.bins.clear();
        let Body::Vtol(v, f) = &mut u.body else {
            panic!()
        };
        for s in [
            &mut v.front,
            &mut v.right,
            &mut v.left,
            &mut v.rear,
            &mut f.rotor,
        ] {
            s.armor = 50;
            s.max_armor = 50;
        }
        let site = Site {
            minimum: 0,
            landing_allowed: true,
            slip_can_land: name != "trees",
            water: false,
            gravity: 1.,
            fusion: false,
            power: Power::CombustionOrFuelCell,
            effective: false,
        };
        let mut rng = Rng::new(seed);
        if matches!(name, "drift" | "trees") {
            u.mobility.hexes_moved = 4;
            for i in 0..slip_distance(5, 2, false) {
                let surface = if name == "trees" && i == 1 {
                    Surface {
                        level: 2,
                        foliage: Some(2),
                        ..Surface::default()
                    }
                } else {
                    Surface::default()
                };
                if let Some(event) = drift_step(&mut u, 0, surface, 3).unwrap() {
                    resolve(&mut u, event, &site, 8, 4, &mut rng).unwrap();
                    break;
                }
            }
        } else {
            if matches!(name, "land" | "failed") {
                v.motive.mp_loss = 8;
            }
            let effect = if name == "lost" {
                Critical::LostRotor
            } else {
                Critical::Rotor
            };
            let mut events = vec![];
            hits::apply_critical(&mut u, Location::Rotor, effect, &mut rng, &mut events);
            for event in events {
                resolve(&mut u, Failure::Hit(event), &site, 8, 4, &mut rng).unwrap();
            }
        }
        let Body::Vtol(v, f) = &u.body else { panic!() };
        let at = u.pose.hex.unwrap();
        let actual = format!(
            "{name}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            at.x,
            at.y,
            u.pose.elevation,
            u.pose.facing,
            v.motive.mp_loss,
            v.motive.pending_immobilisation,
            f.crashed_this_turn,
            f.airborne,
            u.doomed,
            v.front.armor,
            v.right.armor,
            v.left.armor,
            v.rear.armor,
            f.rotor.armor
        );
        assert_eq!(actual, row);
        checked += 1;
    }
    assert_eq!(checked, 6);
}

#[test]
fn flight_stabiliser_landing() {
    let Some(dir) = fixtures() else { return };
    let mut u = actor(&dir);
    u.pose.elevation = 1;
    u.mobility.current_mp = 6;
    let Body::Vtol(v, f) = &mut u.body else {
        panic!()
    };
    v.motive.mp_loss = 3;
    f.rotor.stabiliser_hit = true;
    let prefix = "R:1:0,F:1:0,F:1:0,F:1:0,F:1:0,L:1:0";
    let result = route(&u, 0, &format!("{prefix},D:0:0"), 7, 4, 2).unwrap();
    assert_eq!(result.unit.mobility.mode, Travel::Run);
    assert_eq!(result.unit.pose.elevation, 0);
    assert!(route(&u, 0, &format!("{prefix},U:2:0"), 7, 4, 2).is_err());
}
