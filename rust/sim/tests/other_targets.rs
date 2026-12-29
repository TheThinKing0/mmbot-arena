//! Run after the two local MegaMek probes with TARGET_ORACLE pointing to oracle.tsv.
use bot_sim::{
    other_targets::{self as rules, resolve, wire},
    unit::*,
};

#[test]
fn full_sheet_effects() {
    let Some(path) = std::env::var_os("TARGET_ORACLE") else {
        return;
    };
    let root = std::path::Path::new(&path)
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("sheets");
    let mut states: Vec<_> = (0..=1)
        .map(|n| {
            let data = std::fs::read_to_string(root.join(format!("sheets-{n}.tsv"))).unwrap();
            wire::read(&data, &[EntityId(101)]).unwrap()
        })
        .collect();
    let mut totals = [0; 2];
    for line in std::fs::read_to_string(root.join("effects.tsv"))
        .unwrap()
        .lines()
    {
        let row: Vec<_> = line.split('\t').collect();
        let n = |i: usize| row[i].parse::<u16>().unwrap();
        let state = &mut states[usize::from(n(1))];
        match row[0] {
            "motive" => {
                let drive = match row[2] {
                    "TRACKED" => Drive::Tracked,
                    "WHEELED" => Drive::Wheeled,
                    "HOVER" => Drive::Hover,
                    _ => panic!("{line}"),
                };
                let effective = state.options.tacops_vehicle_effective;
                let hit = rules::vehicle_hit(false, 1, n(3) as u8, 3, 1, effective);
                let grade = rules::grade(drive, hit.modifier, effective, false, false, n(4) as u8);
                let mut motive = Motive::default();
                rules::movement_damage(&mut motive, 7, grade);
                assert_eq!(
                    [
                        motive.mp_loss,
                        motive.check_modifier as u16,
                        motive.pending_immobilisation as u16
                    ],
                    [n(5), n(6), n(7)],
                    "{line}"
                );
                totals[0] += 1;
            }
            "damage" => {
                let u = &mut state.others[usize::from(n(2))];
                let loc = u.body.location(n(3) as u8).unwrap();
                let result = if let Body::Infantry(p) = &mut u.body {
                    p.men -= rules::losses(p, u32::from(n(4)), true);
                    [0, p.men]
                } else {
                    rules::damage(&mut u.body, loc, u32::from(n(4)), false).unwrap();
                    let s = u.body.section(loc).unwrap();
                    [s.armor, s.internal]
                };
                assert_eq!(result, [n(5), n(6)], "{line}");
                totals[1] += 1;
            }
            _ => panic!("{line}"),
        }
    }
    assert_eq!(totals, [264, 26]);
}

#[test]
fn charge_including_wet_attacker() {
    assert_eq!(resolve::charge(50_000, 55_000, 2, false), (30, 6));
    assert_eq!(resolve::charge(50_000, 55_000, 2, true), (15, 3));
}

use bot_sim::{
    hex::{Board, Coord},
    mech::{EngineType, Mech},
    other_targets::{forecast, round},
    rng::Rng,
};

fn probe() -> Option<std::path::PathBuf> {
    let p = std::env::var_os("TARGET_ORACLE")?;
    Some(std::path::Path::new(&p).parent()?.parent()?.join("sheets"))
}

fn loaded(root: &std::path::Path, flag: i32) -> MixedState {
    let raw = std::fs::read_to_string(root.join(format!("sheets-{flag}.tsv"))).unwrap();
    wire::read(&raw, &[EntityId(101)]).unwrap()
}

#[test]
fn return_tables_match_manager() {
    let Some(root) = probe() else { return };
    let mut counts = [0; 4];
    for row in std::fs::read_to_string(root.join("rounds.tsv"))
        .unwrap()
        .lines()
    {
        let mut parts = row.split('\t');
        let kind = parts.next().unwrap();
        let v: Vec<i32> = parts.map(|n| n.parse().unwrap()).collect();
        match kind {
            "squad" => {
                assert_eq!(
                    round::anti_mek_numbers(v[1], v[0] as u8, false, false),
                    Some((v[2], v[3])),
                    "{row}"
                );
                counts[0] += 1;
            }
            "group" => {
                assert_eq!(
                    forecast::troopers(v[0] as u8, v[1] as u8) as i32,
                    v[2],
                    "{row}"
                );
                counts[1] += 1;
            }
            "charge" => {
                assert_eq!(
                    round::charge_damage(50000, 50, v[1] as u8, false),
                    (v[2] as u32, v[3] as u32),
                    "{row}"
                );
                counts[2] += 1;
            }
            "crash" => {
                let mut board = Board::new_flat(14, 14);
                let state = loaded(&root, v[0]);
                board.encounter = Some(std::sync::Arc::new(
                    round::Encounter::new(&state, &[101], &[]).unwrap(),
                ));
                let mut air = state.others[1].clone();
                let mut rng = (0..10000)
                    .map(Rng::new)
                    .find(|r| {
                        let mut dice = *r;
                        i32::from(dice.d6()) == v[1] && dice.roll_2d6() == 6
                    })
                    .unwrap();
                let points =
                    round::flight_effect(&board, &mut air, resolve::FollowUp::Crash, &mut rng);
                let hull = air.body.vehicle().unwrap();
                assert_eq!(
                    [
                        i32::from(air.pose.elevation),
                        points as i32,
                        hull.front.armor as i32,
                        hull.rear.armor as i32
                    ],
                    v[2..],
                    "{row}"
                );
                counts[3] += 1;
            }
            _ => panic!("{row}"),
        }
    }
    assert_eq!(counts, [5, 330, 12, 4]);
}

fn mek() -> Mech {
    let mut m = Mech::new_empty(
        1,
        0,
        0,
        "observer",
        50,
        1000,
        false,
        EngineType::Standard,
        false,
        5,
        0,
        10,
        [18; 11],
        [true; 2],
        [true; 2],
    );
    m.pos = Coord::new(5, 9);
    m.facing = 0;
    m.piloting = 5;
    m.gunnery = 4;
    m.moved_this_turn = true;
    m
}

#[test]
fn plan_and_play_four_kinds() {
    let Some(root) = probe() else { return };
    let profiles = std::fs::read_to_string(root.join("response.tsv")).unwrap();
    for id in 102..=105 {
        let mut state = loaded(&root, 1);
        state.others.retain(|u| u.id == EntityId(id));
        let rows: Vec<_> = profiles
            .lines()
            .filter(|l| l.starts_with(&format!("RT1\t{id}\t")))
            .map(str::to_owned)
            .collect();
        let u = &mut state.others[0];
        u.pose.hex = Some(Coord::new(5, 7));
        u.mobility.moved = true;
        let mut board = Board::new_flat(14, 14);
        board.encounter = Some(std::sync::Arc::new(
            round::Encounter::new(&state, &[101], &rows).unwrap(),
        ));
        let before = mek();
        let mut damaged = 0;
        for seed in 1..=24 {
            let mut ms = vec![before.clone()];
            let mut rng = Rng::new(seed);
            let orders = round::declare(&board, &ms);
            assert_eq!(orders.0.len(), 1);
            assert!(orders.0[0].value > 0., "id {id}");
            let charges = orders.fire(&board, &mut ms, &mut rng);
            charges.finish(&mut board, &mut ms, &mut rng);
            damaged += usize::from(ms[0].armor != before.armor);
        }
        assert!(damaged > 0, "no damage in 24 trials from {id}");
    }
}

#[test]
fn declared_charge_and_squad_choices() {
    let Some(root) = probe() else { return };
    for (id, special) in [(102, "charge"), (104, "leg"), (104, "attach")] {
        let mut state = loaded(&root, 1);
        state.others.retain(|u| u.id == EntityId(id));
        let u = &mut state.others[0];
        u.pose.hex = Some(Coord::new(5, 6));
        u.mounts.clear();
        u.bins.clear();
        u.mobility.current_mp = 4;
        let mut board = Board::new_flat(14, 14);
        let rows = match special {
            "leg" => vec!["RT1\t104\t-2\t0\t14\t2\t0".into()],
            "attach" => vec!["RT1\t104\t-2\t0\t4\t40\t0".into()],
            _ => vec![],
        };
        board.encounter = Some(std::sync::Arc::new(
            round::Encounter::new(&state, &[101], &rows).unwrap(),
        ));
        let mut success = 0;
        for seed in 0..24 {
            let mut ms = vec![mek()];
            let original = ms[0].clone();
            let mut rng = Rng::new(seed);
            let orders = round::declare(&board, &ms);
            assert!(matches!(
                (special, &orders.0[0].action),
                ("charge", round::Action::Charge { .. })
                    | ("leg", round::Action::Leg { .. })
                    | ("attach", round::Action::Attach { .. })
            ));
            let results = orders
                .fire(&board, &mut ms, &mut rng)
                .finish(&mut board, &mut ms, &mut rng);
            success += usize::from(match special {
                "charge" => ms[0].pos != original.pos && ms[0].armor != original.armor,
                "leg" => ms[0].armor != original.armor,
                _ => {
                    !results.links.is_empty()
                        && ms[0].armor == original.armor
                        && results.pending_swarm > 0.
                }
            });
        }
        assert!(success > 0, "{special} never resolved");
    }
}

/// Along the map's edge a straight way can leave the map (kit game of 28 December: the program ended).
#[test]
fn squads_at_the_edge_of_the_map() {
    let Some(root) = probe() else { return };
    let mut state = loaded(&root, 1);
    state.others.retain(|u| u.id == EntityId(104));
    state.others[0].mobility.current_mp = 12;
    for (from, to) in (0..14).flat_map(|x| (0..14).map(move |y| (x, y))) .flat_map(|a| [(a, (0, 0)), (a, (7, 0)), (a, (13, 13)), (a, (0, 6))]) {
        let mut board = Board::new_flat(14, 14);
        let mut at = state.clone();
        at.others[0].pose.hex = Some(Coord::new(from.0, from.1));
        let rows = vec!["RT1\t104\t-2\t0\t14\t40\t0".to_string()];
        board.encounter = Some(std::sync::Arc::new(round::Encounter::new(&at, &[101], &rows).unwrap()));
        let mut m = mek();
        m.pos = Coord::new(to.0, to.1);
        round::declare(&board, &[m]);
    }
}

/// Our own tank, squad and platoon draw fire and shoot at the enemy's Mek.
#[test]
fn both_sides_have_others() {
    let Some(root) = probe() else { return };
    let mut state = loaded(&root, 1);
    state.others.retain(|u| u.id == EntityId(102) || u.id == EntityId(103));
    state.others[0].pose.hex = Some(Coord::new(5, 5));
    state.others[1].pose.hex = Some(Coord::new(5, 8));
    let ours = mek();
    let mut theirs = mek();
    theirs.team = 1;
    theirs.pos = Coord::new(5, 2);
    let run = |state: &MixedState| {
        let mut board = Board::new_flat(14, 14);
        let context = round::Encounter::new(state, &[101, 201], &[]).unwrap().bind(&[ours.clone(), theirs.clone()]);
        board.encounter = Some(std::sync::Arc::new(context));
        round::declare(&board, &[ours.clone(), theirs.clone()]).0
    };
    let alone = run(&state);
    assert!(alone.iter().all(|o| o.victim == 0 && !o.elsewhere), "{alone:?}");
    // The helicopter is ours now: it shoots at their Mek or their tank, never at our own.
    state.others[1].team = 0;
    let shared = run(&state);
    assert!(shared.iter().filter(|o| !o.elsewhere).all(|o| (state.others[o.unit].team == 1) == (o.victim == 0)), "{shared:?}");
    assert!(shared.iter().any(|o| state.others[o.unit].team == 0), "{shared:?}");
}

/// A squad with three jump MP closes in one turn over woods that stop its walk.
#[test]
fn squads_jump() {
    let Some(root) = probe() else { return };
    let mut state = loaded(&root, 1);
    state.others.retain(|u| u.id == EntityId(104));
    let u = &mut state.others[0];
    u.pose.hex = Some(Coord::new(5, 5));
    u.mobility.current_mp = 1;
    u.mobility.jump_mp = 3;
    let mut board = Board::new_flat(14, 14);
    board.get_mut(Coord::new(5, 6)).woods = 1;
    let rows = vec!["RT1\t104\t-2\t0\t14\t2\t0".to_string()];
    board.encounter = Some(std::sync::Arc::new(round::Encounter::new(&state, &[101], &rows).unwrap()));
    let order = |y: i16| {
        let mut m = mek();
        m.pos = Coord::new(5, y);
        round::declare(&board, &[m]).0.into_iter().next().map(|o| o.action)
    };
    assert!(matches!(order(8), Some(round::Action::Leg { .. })), "{:?}", order(8));
    assert!(!matches!(order(9), Some(round::Action::Leg { .. })), "{:?}", order(9));
}

/// A tank of ours that has gone stands where it would shoot from and stays there. Nobody else moves, and it is not sent twice.
#[test]
fn a_unit_that_went_first_stays() {
    let Some(root) = probe() else { return };
    let mut state = loaded(&root, 1);
    state.others.truncate(1);
    let u = &mut state.others[0];
    u.team = 0;
    u.pose.hex = Some(Coord::new(5, 1));
    u.pose.facing = 3;
    let mut board = Board::new_flat(14, 30);
    let enc = round::Encounter::new(&state, &[101], &[]).unwrap();
    board.encounter = Some(std::sync::Arc::new(enc.clone()));
    let mut enemy = mek();
    enemy.team = 1;
    enemy.pos = Coord::new(5, 21);
    let gone = enc.committed(&board, &[enemy], |_| true);
    let at = gone.sheets.others[0].pose.hex.unwrap();
    assert!(at.distance(enemy.pos) < 20, "{at:?}");
    assert!(gone.sheets.others[0].mobility.moved);
    assert!(!enc.committed(&board, &[enemy], |_| false).sheets.others[0].mobility.moved);
    board.encounter = Some(std::sync::Arc::new(gone));
    enemy.pos = Coord::new(5, 12);
    for order in round::declare(&board, &[enemy]).0 {
        if let round::Action::Shoot(plan) = order.action { assert_eq!(plan.pose.hex, Some(at)); }
    }
}
