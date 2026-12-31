use super::{design, rules::*};
use crate::{blk::Blk, hex::Coord, unit::*};

fn drive(name: &str) -> Drive {
    match name {
        "TRACKED" => Drive::Tracked,
        "WHEELED" => Drive::Wheeled,
        "HOVER" => Drive::Hover,
        _ => panic!("{name}"),
    }
}

#[test]
fn archive_and_core() {
    let Some(dir) = std::env::var_os("VEHICLE_ORACLE") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut counts = [0; 4];
    for line in std::fs::read_to_string(dir.join("designs.tsv"))
        .unwrap()
        .lines()
    {
        let f: Vec<_> = line.split('\t').collect();
        let raw = std::fs::read_to_string(dir.join(format!("{}.blk", f[0]))).unwrap();
        let blk = Blk::read(&raw).unwrap_or_else(|e| panic!("{} {e}", f[0]));
        let parsed = design::read(&blk);
        if f[5] == "true" {
            assert_eq!(parsed.unwrap_err(), "extra hull faces");
            counts[3] += 1;
            continue;
        }
        let d = parsed.unwrap_or_else(|e| panic!("{} {e}", f[0]));
        let Body::Ground(mode, _) = &d.body else {
            panic!()
        };
        assert_eq!(*mode, drive(f[1]));
        counts[*mode as usize] += 1;
        assert_eq!(d.kg.to_string(), f[2]);
        assert_eq!(d.cruise.to_string(), f[3]);
        let armor = (1..=6)
            .filter_map(|i| d.body.location(i))
            .map(|l| d.body.section(l).unwrap().armor.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(armor, f[6], "{}", f[0]);
    }
    assert_eq!(counts, [490, 243, 299, 12]);
    let mut n = 0;
    let mut v = Vehicle::default();
    for row in std::fs::read_to_string(dir.join("cases.tsv"))
        .unwrap()
        .lines()
    {
        let f: Vec<_> = row.split('\t').collect();
        let d = drive(f[2]);
        match f[0] {
            "step" => {
                let mut h = Crossing {
                    slope: f[4].parse().unwrap(),
                    ..Crossing::default()
                };
                for terrain in f[3].split(';') {
                    let (key, value) = terrain.split_once(':').unwrap_or((terrain, "0"));
                    let level = value.split(':').next().unwrap().parse().unwrap();
                    match key {
                        "clear" => {}
                        "impassable" => h.impassable = true,
                        "rough" => h.rough = level,
                        "water" => h.water = level,
                        "woods" => h.woods = level,
                        "rubble" => h.rubble = level,
                        "road" => {
                            h.road = true;
                            h.road_from = true;
                            h.paved_step = true;
                        }
                        "pavement" => h.paved_step = true,
                        _ => panic!("{row}"),
                    }
                }
                assert_eq!(
                    cost(d, h).map(i32::from).unwrap_or(-1),
                    f[5].parse::<i32>().unwrap(),
                    "{row}"
                );
            }
            "speed" => {
                let mut tank = Vehicle::default();
                tank.crew.stunned_turns = f[4].parse().unwrap();
                let (cruise, flank) = limits(&tank, 4, f[3] == "true");
                let n: u16 = f[5].parse().unwrap();
                let movement = if n <= cruise {
                    "MOVE_WALK"
                } else if n <= flank {
                    "MOVE_RUN"
                } else {
                    "illegal"
                };
                assert_eq!(movement, f[6], "{row}");
            }
            "corner" => {
                assert_eq!(
                    slip(d, f[3] == "true", f[4].parse().unwrap(), true, false).is_some(),
                    f[5] == "true",
                    "{row}"
                );
                assert_eq!(f[6], "false", "Core skid: {row}");
            }
            "arc" => {
                let loc = match f[3] {
                    "1" => Location::Front,
                    "4" => Location::Rear,
                    "5" => Location::Left,
                    "6" => Location::Right,
                    _ => panic!(),
                };
                let a = Coord::new(2, 2);
                assert_eq!(
                    in_arc(loc, a, 0, a.neighbor(f[4].parse().unwrap())),
                    f[5] == "true",
                    "{row}"
                );
            }
            "turn" => {
                v = Vehicle::default();
                assert_eq!(&f[3..], ["1", "4"]);
            }
            "motive" => {
                crate::other_targets::movement_damage(&mut v.motive, 5, f[3].parse().unwrap());
                assert_eq!(v.motive.mp_loss.to_string(), f[4]);
                assert_eq!(v.motive.check_modifier.to_string(), f[5]);
                assert_eq!(limits(&v, 5 - v.motive.mp_loss, false).0.to_string(), f[6]);
                assert_eq!(v.motive.immobilised, f[7] == "true");
            }
            "immobile" => assert_eq!(v.motive.pending_immobilisation, f[3] == "true"),
            "impact" => assert_eq!(
                impact(45000, 45000, f[3].parse().unwrap(), false),
                (f[4].parse().unwrap(), f[5].parse().unwrap())
            ),
            "stack" => assert_eq!(stacking_violation(f[3].parse().unwrap(), 0), f[4] == "true"),
            "jam" => {
                v.turret = Some(Turret {
                    facing: 1,
                    jammed: true,
                    ..Default::default()
                });
                v.turret2 = Some(Turret {
                    facing: 5,
                    ..Default::default()
                });
                rotate(&mut v, 3, 4);
                let t = v.turret.as_ref().unwrap();
                assert_eq!(t.facing.to_string(), f[3]);
                assert_eq!(v.turret2.as_ref().unwrap().facing.to_string(), f[4]);
                assert_eq!(allowed(t, 3), f[5] == "true");
            }
            _ => panic!("{row}"),
        }
        n += 1;
    }
    assert_eq!(n, 918);
}

/// Round-trip the archive through the same kit writer and strict UNITS reader as a live actor.
#[test]
fn resolved_archive() {
    let Some(dir) = std::env::var_os("VEHICLE_ORACLE") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let sheets = std::fs::read_to_string(dir.join("../vehicle-kit/sheets.tsv")).unwrap();
    let index = std::fs::read_to_string(dir.join("designs.tsv")).unwrap();
    let designs: Vec<_> = index.lines().collect();
    let mut totals = [0; 4];
    for record in sheets.split_terminator("END\n") {
        let (head, raw) = record.split_once('\n').unwrap();
        let meta: Vec<usize> = head.split('\t').map(|x| x.parse().unwrap()).collect();
        let row: Vec<_> = designs[meta[0] - 1].split('\t').collect();
        let parsed = crate::other_targets::wire::read(raw, &[]);
        if raw.contains("\tloc=-1\tbuiltin=1\t") {
            assert!(
                crate::other_targets::wire::read(&raw.replace("\tbuiltin=1", ""), &[]).is_err()
            );
            totals[3] += 1;
        }
        let state = parsed.unwrap_or_else(|e| panic!("{head}: {e}"));
        let u = &state.others[0];
        assert_eq!(meta[1], u.mounts.len());
        assert_eq!(meta[2], u.bins.len());
        assert_eq!(meta[3].to_string(), row[4]);
        for (id, loc, key, rounds) in u
            .mounts
            .iter()
            .map(|m| (m.id, m.location, &m.design, -1))
            .chain(
                u.bins
                    .iter()
                    .map(|b| (b.id, b.location, &b.design, b.rounds as i64)),
            )
        {
            let i = (0..7).find(|&i| u.body.location(i) == Some(loc)).unwrap();
            let index = if u.bins.iter().any(|b| b.id == id && b.built_in) {
                -1
            } else {
                i as i16
            };
            let item = format!("{}:{index}:{rounds}:{key}", id.0);
            assert!(row[7..].contains(&item.as_str()), "{head} {item}");
        }
        totals[0] += 1;
        totals[1] += u.mounts.len();
        totals[2] += u.bins.len();
    }
    println!("resolved designs, weapons, bins, built-in designs {totals:?}");
    assert_eq!((totals[0], totals[3]), (1032, 49));
}
