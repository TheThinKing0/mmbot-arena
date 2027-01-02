//! Exercise the mixed-round callers, not just the movement table.
use super::*;
use crate::mech::{EngineType, WeaponType, LOC_RT};

fn mek() -> Mech {
    let mut m = Mech::new_empty(
        0,
        0,
        0,
        "Test",
        55,
        1000,
        false,
        EngineType::Standard,
        false,
        5,
        0,
        10,
        [20; 11],
        [true; 2],
        [true; 2],
    );
    m.pos = Coord::new(4, 5);
    m.facing = 0;
    m.gunnery = 2;
    m.add_weapon(WeaponType::MediumLaser, LOC_RT, false);
    m
}

fn unit(body: Body) -> OtherUnit {
    OtherUnit {
        id: EntityId(2),
        owner: 2,
        team: 1,
        design: "Test".into(),
        mass_kg: 4000,
        gunnery: 4,
        piloting: Some(5),
        pose: Pose {
            hex: Some(Coord::new(4, 3)),
            ..Pose::default()
        },
        mobility: Mobility {
            base_mp: 4,
            current_mp: 4,
            jump_mp: 0,
            mode: Travel::Stationary,
            mp_spent: 0,
            hexes_moved: 0,
            moved: true,
        },
        alive: true,
        doomed: false,
        mounts: vec![],
        bins: vec![],
        body,
    }
}

fn squad() -> OtherUnit {
    let mut suit = Suit::default();
    suit.section.internal = 1;
    unit(Body::BattleArmor(Squad {
        suits: vec![suit; 4],
        shooting_strength: 4,
        anti_mek: true,
        movement: "INF_JUMP".into(),
    }))
}

#[test]
fn tank_advances_into_the_vacated_charge_hex_without_an_attack_roll() {
    let mut board = Board::new_flat(6, 9);
    let mut tank = unit(Body::Ground(Drive::Tracked, Vehicle::default()));
    tank.mass_kg = 60_000;
    let origin = Coord::new(2, 7);
    let target_hex = Coord::new(2, 6);
    tank.pose.hex = Some(origin);
    let mut target = mek();
    target.tonnage = 100;
    target.pos = Coord::new(2, 5);
    let order = Order {
        unit: 0, victim: 0, target_hex, value: 0., elsewhere: false,
        action: Action::Charge { origin, direction: 0, steps: 3, tn: 6 },
    };
    let charges = Charges { pending: vec![(tank, order)], ..Default::default() };
    let mut rng = (0..).map(Rng::new).find(|r| r.clone().roll_2d6() == 12).unwrap();
    let after = charges.finish(&mut board, &mut [target], &mut rng);
    assert_eq!(after.survivors.len(), 1);
    assert_eq!(after.survivors[0].pose.hex, Some(target_hex));
    assert_eq!(rng.roll_2d6(), 12);
}

#[test]
fn leg_and_swarm_follow_the_mek() {
    let board = Board::new_flat(9, 9);
    let mut target = mek();
    let mut attacker = squad();
    attacker.pose.hex = Some(target.pos);
    let mut battery = Battery::default();
    battery.leg = 4;
    // Compute.getLegAttackBaseToHit and getSwarmMekBaseToHit, four suits, pilot 5.
    for (distance, leg, swarm) in [(0, 5, 7), (5, 7, 9), (10, 9, 11)] {
        target.hexes_moved = distance;
        target.move_mode = if distance == 0 {
            MoveMode::Stationary
        } else {
            MoveMode::Run
        };
        battery.swarm = 0;
        let action = shot_value(&board, &[target], &attacker, &battery, &target, |_| false)
            .unwrap()
            .1;
        assert!(
            matches!(action, Action::Leg { tn, .. } if tn == leg),
            "{distance}: {action:?}"
        );
        // Make attachment the better choice even at the longest range of movement.
        battery.swarm = 50;
        let action = shot_value(&board, &[target], &attacker, &battery, &target, |_| false)
            .unwrap()
            .1;
        assert!(
            matches!(action, Action::Attach { tn, .. } if tn == swarm),
            "{distance}: {action:?}"
        );
    }
}

#[test]
fn vtol_motion_in_mek_volley() {
    let board = Board::new_flat(9, 9);
    let shooter = mek();
    let mut state = MixedState::default();
    state
        .others
        .push(unit(Body::Vtol(Vehicle::default(), Flight::default())));
    let mut enc = Encounter::new(&state, &[1], &[]).unwrap();
    let mut mismatches = vec![];
    // FlightOracle's 108 Compute.getTargetMovementModifier cases. A final
    // DOWN can be MOVE_WALK. Hovering still earns one, standing on land none.
    for height in [0, 1, 3] {
        for mode in [
            Travel::Stationary,
            Travel::Walk,
            Travel::VtolWalk,
            Travel::VtolRun,
        ] {
            let bonus = i32::from(height != 0 || mode != Travel::Stationary);
            for (distance, base) in [
                (0, 0),
                (2, 0),
                (3, 1),
                (4, 1),
                (5, 2),
                (7, 3),
                (10, 4),
                (18, 5),
                (25, 6),
            ] {
                let t = &mut enc.sheets.others[0];
                t.pose.elevation = height;
                let Body::Vtol(_, flight) = &mut t.body else {
                    unreachable!()
                };
                flight.airborne = height > 0;
                t.mobility.mode = mode;
                t.mobility.hexes_moved = distance;
                let volley = aim(&board, &[shooter], &shooter, &enc, &Orders::default(), 1).unwrap();
                let actual = volley.shots[0].tn - i32::from(shooter.gunnery);
                if actual != base + bonus {
                    mismatches.push((height, mode, distance, actual, base + bonus));
                }
            }
        }
    }
    assert_eq!(
        mismatches.len(),
        0,
        "first mismatch: {:?}",
        mismatches.first()
    );
}

#[test]
fn other_units_allow_for_jumps_flight_and_fast_ground_moves() {
    let mut board = Board::new_flat(9, 9);
    let mut shooter = squad();
    shooter.team = 0;
    shooter.id = EntityId(1);
    shooter.pose.hex = Some(Coord::new(4, 5));
    let flying = Flight {
        airborne: true,
        ..Flight::default()
    };
    for (mut t, mode, distance, modifier) in [
        (squad(), Travel::Walk, 3, 1),
        (squad(), Travel::Jump, 3, 2),
        (
            unit(Body::Ground(Drive::Tracked, Vehicle::default())),
            Travel::Cruise,
            5,
            2,
        ),
        (
            unit(Body::Ground(Drive::Hover, Vehicle::default())),
            Travel::Flank,
            25,
            6,
        ),
        (
            unit(Body::Vtol(Vehicle::default(), flying)),
            Travel::VtolRun,
            10,
            5,
        ),
    ] {
        t.mobility.mode = mode;
        t.mobility.hexes_moved = distance;
        if mode == Travel::VtolRun {
            t.pose.elevation = 1;
        }
        let mut state = MixedState::default();
        state.others = vec![shooter.clone(), t];
        let mut enc = Encounter::new(&state, &[], &[]).unwrap();
        enc.guns[0].groups.push(GroupGun {
            equipment: None,
            points_milli: 1000,
            range: vec![0; 3],
            count: 1,
        });
        board.encounter = Some(std::sync::Arc::new(enc));
        let orders = declare(&board, &[]);
        let order = orders
            .0
            .iter()
            .find(|o| o.unit == 0 && o.elsewhere)
            .unwrap();
        assert_eq!(
            order.value,
            forecast::chance(4 + modifier),
            "{mode:?} {distance}"
        );
    }
}

#[test]
fn attached_squad_follows_tank_without_a_mek_slot() {
    let mut board = Board::new_flat(17, 17);
    for reverse in [false, true] {
        let mut state = MixedState::default();
        let mut rider = squad();
        rider.id = EntityId(103);
        rider.pose.hex = Some(Coord::new(14, 15));
        let mut host = unit(Body::Ground(Drive::Hover, Vehicle::default()));
        host.id = EntityId(206);
        host.team = 0;
        host.owner = 1;
        host.pose.hex = Some(Coord::new(11, 12));
        state.links.push(Attachment { rider: rider.id, host: host.id, connection: Connection::Swarm,
            since_round: 7, since_phase: "FIRING".into(), exposure: vec![], blocked: vec![] });
        state.others = if reverse { vec![host, rider] } else { vec![rider, host] };
        let load = |state: &MixedState| std::sync::Arc::new(Encounter::new(state, &[], &[
            "RT1\t103\t-2\t0\t0\t9\t0".into()]).unwrap());
        board.encounter = Some(load(&state));
        let orders = declare(&board, &[]);
        let attack = orders.0.iter().find(|o| matches!(o.action, Action::Swarm { points: 9 })).unwrap();
        assert!(attack.elsewhere);
        assert_eq!(attack.target_hex, Coord::new(11, 12));
        assert_eq!(other_fire(&board, &[], &orders, &[]), -9.);
        orders.fire(&board, &mut [], &mut Rng::new(1));
        state.others[usize::from(!reverse)].doomed = true;
        board.encounter = Some(load(&state));
        assert!(declare(&board, &[]).0.is_empty());
    }
}
