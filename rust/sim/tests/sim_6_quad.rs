//! Quad 'Mechs, Core pp.238-239 with erratum E32. Readings are named where a test rests on one.
use bot_sim::combat::{self, PhysTable, PhysicalDeclaration, PhysicalKind, WeaponDeclaration};
use bot_sim::hex::{rotate_facing, Board, Coord};
use bot_sim::los::Arc;
use bot_sim::mech::*;
use bot_sim::movement::{self, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::{displace, equipment_rules, ground, map_entry, move_paths, move_window, quad6, unit_file};

const FL: usize = LOC_LA;
const FR: usize = LOC_RA;
const RL: usize = LOC_LL;
const RR: usize = LOC_RL;
const LEGS: [usize; 4] = [FL, FR, RL, RR];
const HERE: Coord = Coord { x: 8, y: 8 };

/// A 55-ton quad, Walking 5, 20 points of armour everywhere; `items` follow the fixed slots.
fn text(items: &[(usize, &[&str])]) -> String {
    let mut t = "chassis:Quad\nmodel:T-1\nConfig:Quad\ntechbase:Inner Sphere\nmass:55\nengine:275 Fusion Engine\n\
        structure:IS Standard\nmyomer:Standard\nheat sinks:10 Single\nwalk mp:5\njump mp:0\narmor:Standard(Inner Sphere)\n\
        FLL armor:21\nFRL armor:22\nRLL armor:23\nRRL armor:24\nLT armor:20\nRT armor:20\nCT armor:20\nHD armor:9\n\
        RTL armor:10\nRTR armor:10\nRTC armor:10\nweapons:0\n"
        .to_string();
    let leg: &[&str] = &["Hip", "Upper Leg Actuator", "Lower Leg Actuator", "Foot Actuator"];
    for (name, loc, fixed) in [
        ("Front Left Leg", FL, leg), ("Front Right Leg", FR, leg), ("Rear Left Leg", RL, leg), ("Rear Right Leg", RR, leg),
        ("Left Torso", LOC_LT, &[]), ("Right Torso", LOC_RT, &[]),
        ("Center Torso", LOC_CT, &["Fusion Engine", "Fusion Engine", "Fusion Engine", "Gyro", "Gyro", "Gyro", "Gyro",
            "Fusion Engine", "Fusion Engine", "Fusion Engine"]),
        ("Head", LOC_HD, &["Life Support", "Sensors", "Cockpit", "-Empty-", "Sensors", "Life Support"]),
    ] {
        t += &format!("\n{name}:\n");
        for s in fixed.iter().chain(items.iter().filter(|i| i.0 == loc).flat_map(|i| i.1)) {
            t += &format!("{s}\n");
        }
    }
    t
}

/// The unit of `text(items)`, built here: the parser refuses a quad until the item is admitted.
fn with(items: &[(usize, &[&str])], team: u8) -> Mech {
    let mut m = Mech::new_empty(team, team, 255, "Quad T-1", 55, 1000, false, EngineType::Standard, false, 5, 0, 10,
        [9, 20, 20, 20, 21, 22, 23, 24, 10, 10, 10], [false; 2], [false; 2]);
    m.x6_mut().entity_kind = QUAD;
    for (front, rear) in [(FL, RL), (FR, RR)] {
        (m.internal[front], m.max_internal[front]) = (m.internal[rear], m.max_internal[rear]);
    }
    use CritSlot::*;
    for l in LEGS {
        [Hip, UpperLeg, LowerLeg, Foot].into_iter().for_each(|s| m.push_crit(l, s));
    }
    [Engine, Engine, Engine, Gyro, Gyro, Gyro, Gyro, Engine, Engine, Engine].into_iter().for_each(|s| m.push_crit(LOC_CT, s));
    [LifeSupport, Sensors, Cockpit, Empty, Sensors, LifeSupport].into_iter().for_each(|s| m.push_crit(LOC_HD, s));
    for (loc, slots) in items {
        for &s in *slots {
            match s {
                "Medium Laser" | "Medium Laser (R)" | "Medium Laser (T)" => {
                    let w = m.add_weapon(WeaponType::MediumLaser, *loc, s.ends_with("(R)")).unwrap();
                    if s.ends_with("(T)") {
                        m.x6_mut().mounts[w as usize].flags |= MOUNT_QUAD_TURRET;
                    }
                }
                "Heat Sink" => m.add_heat_sinks(*loc, 1),
                "ISQuadTurret" => m.push_crit(*loc, QuadTurret),
                _ => panic!("{s}"),
            }
        }
    }
    m.pos = HERE;
    m
}

fn quad() -> Mech {
    with(&[], 0)
}

fn lose(m: &mut Mech, legs: &[usize]) {
    for &l in legs {
        combat::destroy_location(m, l);
    }
}

fn hurt(m: &mut Mech, loc: usize, slot: CritSlot) {
    let front = matches!(loc, LOC_LA | LOC_RA);
    let k = usize::from(matches!(loc, LOC_RA | LOC_RL));
    if front {
        let mut x = m.x6_mut();
        match slot {
            CritSlot::Hip => x.front_leg[k].hip = 1,
            CritSlot::Foot => x.front_leg[k].foot = 1,
            _ => x.front_leg[k].actuators += 1,
        }
        return;
    }
    match slot {
        CritSlot::Hip => m.leg_hip_hit[k] = true,
        CritSlot::Foot => m.leg_foot_hit[k] = true,
        _ => m.leg_upper_lower_hits[k] += 1,
    }
}

fn hips(legs: &[usize]) -> Mech {
    let mut m = quad();
    legs.iter().for_each(|&l| hurt(&mut m, l, CritSlot::Hip));
    m
}

/// Generators whose first dice are these faces.
fn dice(faces: &[u8]) -> Rng {
    (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        faces.iter().all(|&f| r.d6() == f)
    }).unwrap()
}

fn board() -> Board {
    Board::new_flat(17, 17)
}

#[test]
fn lost_legs() {
    for (lost, walk, run, psr, running, landing, restricted) in
        [(0, 5, 8, -2, 0, 0, false), (1, 4, 6, 1, 0, 0, false), (2, 3, 5, 2, 1, 1, true), (3, 1, 2, 4, 1, 1, true)]
    {
        let mut m = quad();
        lose(&mut m, &LEGS[..lost]);
        assert_eq!((m.effective_walk_mp(), m.effective_run_mp()), (walk, run), "{lost} lost");
        assert_eq!(m.psr_damage_mod(), psr, "{lost} lost");
        assert_eq!((m.legs_forcing_running_psr(), m.legs_forcing_landing_psr()), (running, landing), "{lost} lost");
        assert_eq!(m.has_hip_or_leg_level_restriction(), restricted, "{lost} lost");
        assert!(!m.is_immobile());
        assert_eq!(move_window::can_attempt_stand(&m), lost < 3, "{lost} lost (Q-R1)");
        assert_eq!(quad6::stands_without_roll(&m), lost == 0);
    }
    let mut m = quad();
    lose(&mut m, &LEGS);
    assert!(m.is_immobile() && m.effective_walk_mp() == 0 && !move_window::can_attempt_stand(&m));
}

#[test]
fn hip_hits() {
    for (count, walk, psr, running) in [(1, 5, -2, 0), (2, 4, -1, 1), (3, 3, 0, 2), (4, 2, 1, 3)] {
        let m = hips(&LEGS[..count]);
        assert_eq!((m.effective_walk_mp(), m.psr_damage_mod(), m.legs_forcing_running_psr()), (walk, psr, running), "{count}");
        assert_eq!(m.legs_forcing_landing_psr(), running, "{count}");
        assert_eq!(m.has_hip_or_leg_level_restriction(), count > 1);
    }
    // Q-R6
    let mut m = hips(&[FL]);
    lose(&mut m, &[RL]);
    assert_eq!((m.effective_walk_mp(), m.psr_damage_mod()), (4, 1));
    lose(&mut m, &[RR]);
    assert_eq!((m.effective_walk_mp(), m.psr_damage_mod(), m.legs_forcing_running_psr()), (3, 2, 1), "two lost, one hip");
    // p.238: with three lost a biped with one leg lost, whose other hip counts (p.99).
    let mut m = hips(&[RR]);
    lose(&mut m, &[FL, FR, RL]);
    assert_eq!((m.effective_walk_mp(), m.psr_damage_mod()), (1, 5));
    assert_eq!((m.legs_forcing_running_psr(), m.legs_forcing_landing_psr()), (2, 2));
    // Damage in a lost leg is ignored.
    let mut m = quad();
    hurt(&mut m, FL, CritSlot::UpperLeg);
    assert_eq!((m.effective_walk_mp(), m.psr_damage_mod()), (4, -1));
    lose(&mut m, &[FL]);
    assert_eq!((m.effective_walk_mp(), m.psr_damage_mod()), (4, 1));
}

#[test]
fn checks_after_an_attack_phase() {
    let whole = quad();
    assert_eq!(quad6::attack_checks(&hips(&[FL]), &whole, false), Some(0));
    assert_eq!(quad6::attack_checks(&hips(&[FL, RR]), &whole, false), Some(1));
    assert_eq!(quad6::attack_checks(&hips(&[FL, RR]), &hips(&[FL]), false), Some(1));
    assert_eq!(quad6::attack_checks(&hips(&[FL, RR]), &hips(&[FL, RR]), false), Some(0));
    assert_eq!(quad6::attack_checks(&hips(&[FL, RR]), &hips(&[FL, RR]), true), Some(1));
    let mut m = hips(&[FL]);
    hurt(&mut m, FL, CritSlot::LowerLeg);
    assert_eq!(quad6::attack_checks(&m, &whole, false), Some(1));
    lose(&mut m, &[RL]);
    assert_eq!(quad6::attack_checks(&m, &whole, false), None);
    let mut three = quad();
    lose(&mut three, &[FL, FR, RL]);
    let mut hit = three;
    hurt(&mut hit, RR, CritSlot::Hip);
    assert_eq!(quad6::attack_checks(&hit, &three, false), Some(1), "the last hip");
}

#[test]
fn location_tables() {
    let m = quad();
    let kick = |arc| [1, 2, 3, 4, 5, 6].map(|f| quad6::kick_location(&m, arc, &mut dice(&[f])));
    assert_eq!(kick(Arc::Front), [FR, FR, FR, FL, FL, FL]);
    assert_eq!(kick(Arc::Rear), [RR, RR, RR, RL, RL, RL]);
    assert_eq!(kick(Arc::Left), [FL, FL, FL, RL, RL, RL]);
    assert_eq!(kick(Arc::Right), [FR, FR, FR, RR, RR, RR]);
    let punch = |arc| [1, 2, 3, 4, 5, 6].map(|f| quad6::punch_location(&m, arc, &mut dice(&[f])));
    assert_eq!(punch(Arc::Front).map(|p| p.0), [FR, LOC_RT, LOC_CT, LOC_LT, FL, LOC_HD]);
    assert_eq!(punch(Arc::Rear).map(|p| p.0), [RR, LOC_RT, LOC_CT, LOC_LT, RL, LOC_HD]);
    assert_eq!(punch(Arc::Left).map(|p| p.0), [LOC_LT, LOC_LT, LOC_CT, FL, RL, LOC_HD]);
    assert_eq!(punch(Arc::Right).map(|p| p.0), [LOC_RT, LOC_RT, LOC_CT, FR, RR, LOC_HD]);
    assert!(punch(Arc::Rear).iter().all(|p| p.1) && !punch(Arc::Front).iter().any(|p| p.1));

    for arc in [Arc::Front, Arc::Rear, Arc::Left, Arc::Right] {
        let mut legs = 0;
        for (a, b) in (1..=6).flat_map(|a| (1..=6).map(move |b| (a, b))) {
            legs += u32::from(m.is_leg(combat::roll_hit_location(arc, &mut dice(&[a, b])).0));
        }
        assert_eq!(quad6::leg_hit_frac(&m, arc), legs as f32 / 36.0, "{arc:?}");
    }
}

#[test]
fn cover_protects_every_leg() {
    for loc in LEGS {
        let mut m = quad();
        combat::apply_damage(&board(), &mut m, loc, false, 5, false, true, false, &mut Rng::new(1));
        assert_eq!(m.armor, m.max_armor);
    }
}

#[test]
fn a_side_torso_takes_its_front_leg() {
    for (torso, front, rear) in [(LOC_LT, FL, RL), (LOC_RT, FR, RR)] {
        let mut m = quad();
        lose(&mut m, &[torso]);
        assert_eq!((m.internal[front], m.internal[rear]), (0, 13));

        let mut b = board();
        b.get_mut(HERE).water = 2;
        let mut m = quad();
        m.armor[torso] = 1;
        combat::apply_damage(&b, &mut m, torso, false, 1, false, false, false, &mut Rng::new(1));
        assert!(m.hull_breached(torso) && m.leg_unusable(front) && !m.leg_unusable(rear));
        assert_eq!((m.internal[front], quad6::legs_lost(&m)), (13, 1));
    }
}

fn facing_off(target: Coord) -> [Mech; 2] {
    let mut enemy = with(&[], 1);
    enemy.pos = target;
    enemy.facing = rotate_facing(HERE.direction_to(target), 3);
    [quad(), enemy]
}

#[test]
fn kicks_to_the_front_and_rear() {
    let b = board();
    let front = facing_off(HERE.neighbor(0));
    let rear = facing_off(HERE.neighbor(3));
    assert_eq!(combat::kick_to_hit(&b, &front[0], &front[1]), Some(4));
    assert_eq!(combat::kick_to_hit(&b, &rear[0], &rear[1]), Some(4));
    assert_eq!(quad6::kick_kind(&front[0], &front[1]), PhysicalKind::Kick);
    assert_eq!(quad6::kick_kind(&rear[0], &rear[1]), PhysicalKind::MuleKick);
    assert!(quad6::declared_kick(&b, &rear[0], &rear[1], PhysicalKind::Kick).is_none());
    assert!(quad6::declared_kick(&b, &front[0], &front[1], PhysicalKind::MuleKick).is_none());

    for (pair, near, far) in [([FL, FR], front, rear), ([RL, RR], rear, front)] {
        for loc in pair {
            let [mut a, t] = near;
            hurt(&mut a, loc, CritSlot::LowerLeg);
            assert_eq!((combat::kick_to_hit(&b, &a, &t), quad6::kick_damage(&a, &t)), (Some(6), 5));
            assert_eq!((combat::kick_to_hit(&b, &a, &far[1]), quad6::kick_damage(&a, &far[1])), (Some(4), 11));
            // Q-R2: a hip bars the kick of its own end only.
            let [mut a, t] = near;
            pair.iter().for_each(|&l| hurt(&mut a, l, CritSlot::Hip));
            assert!(combat::kick_to_hit(&b, &a, &t).is_none() && combat::kick_to_hit(&b, &a, &far[1]).is_some());
        }
    }
    let mut a = front[0];
    lose(&mut a, &[RL, RR]);
    assert!(combat::kick_to_hit(&b, &a, &front[1]).is_some(), "Q-R2");
    let mut a = front[0];
    lose(&mut a, &[FL]);
    assert!(combat::kick_to_hit(&b, &a, &front[1]).is_none() && combat::kick_to_hit(&b, &a, &rear[1]).is_none());
    // A leg whose weapon fired does not kick; the other may.
    let mut a = front[0];
    a.arm_fired_this_turn = [true, false];
    assert_eq!(quad6::kicking_leg(&b, &a, &front[1]), Some(FR));
    a.arm_fired_this_turn = [true; 2];
    assert!(quad6::kicking_leg(&b, &a, &front[1]).is_none() && quad6::kicking_leg(&b, &a, &rear[1]).is_some());
    for side in [1, 2, 4, 5] {
        let [a, t] = facing_off(HERE.neighbor(side));
        let front = matches!(side, 1 | 5);
        assert_eq!(combat::kick_to_hit(&b, &a, &t).is_some(), front, "side {side}");
    }
}

#[test]
fn a_mule_kick_strikes() {
    let mut b = board();
    let mut mechs = facing_off(HERE.neighbor(3)).to_vec();
    mechs[1].facing = 0;
    let d = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::MuleKick, physical_twist: 0, table: PhysTable::Full, x6: Default::default() };
    // 12 to hit, face 1 of the Kick Location Table from the front, a piloting roll that succeeds.
    let mut rng = dice(&[6, 6, 1, 6, 6]);
    combat::resolve_physical_phase(&mut b, &mut mechs, &[d], &mut rng);
    assert_eq!(mechs[1].armor[RR], 24, "the target shows its front");
    assert_eq!(mechs[1].armor[FR], 22 - 11);
}

#[test]
fn no_arms() {
    let b = board();
    let [mut a, t] = facing_off(HERE.neighbor(0));
    a.arm_has_hand = [true; 2];
    a.arm_has_lower = [true; 2];
    a.melee_weapon[..2].fill(MeleeWeapon::Hatchet);
    for arm in 0..2 {
        assert!(combat::punch_to_hit(&b, &a, &t, arm).is_none());
        assert!(combat::melee_to_hit(&b, &a, &t, arm, 0).is_none());
    }
    assert!(displace::push_to_hit(&b, &a, &t).is_none());
    a.melee_weapon[..2].fill(MeleeWeapon::None);
    let mut woods = board();
    woods.get_mut(HERE).woods = 1;
    assert!(equipment_rules::findable_club(&woods, &a).is_none());
}

#[test]
fn prone_fire() {
    let b = board();
    let mut a = with(&[(LOC_LT, &["Medium Laser"]), (FR, &["Medium Laser"]), (RL, &["Medium Laser"])], 0);
    let mut t = with(&[], 1);
    t.pos = Coord { x: 8, y: 5 };
    let place = |m: &Mech, loc: usize| (0..m.num_weapons as usize).find(|&w| m.weapons[w].loc as usize == loc).unwrap();
    let shot = |m: &Mech, loc: usize| combat::weapon_to_hit(&b, m, &t, place(m, loc), 0, false).map(|s| s.0);
    let standing = shot(&a, LOC_LT).unwrap();
    a.prone = true;
    assert_eq!([LOC_LT, FR, RL].map(|l| shot(&a, l)), [Some(standing); 3]);
    for lost in 1..=3 {
        let mut m = a;
        lose(&mut m, &[RR, FL, RL][..lost]);
        assert_eq!(shot(&m, LOC_LT), (lost < 3).then_some(standing + 2), "{lost} lost");
        assert_eq!(shot(&m, FR), None, "Q-R5, {lost} lost");
    }
    for hip in LEGS {
        let mut m = a;
        hurt(&mut m, hip, CritSlot::Hip);
        assert_eq!([LOC_LT, FR].map(|l| shot(&m, l)), [Some(standing + 2), None]);
    }
}

#[test]
fn front_leg_weapons_fire_forward() {
    let b = board();
    let a = with(&[(FL, &["Medium Laser"]), (FR, &["Medium Laser (R)"])], 0);
    for side in 0..6u8 {
        let mut t = with(&[], 1);
        t.pos = HERE.neighbor(side);
        let shot = |w| combat::weapon_to_hit(&b, &a, &t, w, 0, false).is_some();
        assert_eq!(shot(0), matches!(side, 0 | 1 | 5), "side {side}");
        let rear = (0..2).find(|&w| a.weapons[w].rear_mounted).unwrap();
        assert_eq!(shot(rear), side == 3, "side {side}");
        for twist in [-1, 1, combat::ARMS_REVERSED] {
            assert_eq!(combat::weapon_to_hit(&b, &a, &t, 0, twist, false).is_some(), shot(0), "no twist");
        }
    }
}

#[test]
fn punches_and_kicks_in_shallow_water() {
    let mut b = board();
    let to = HERE.neighbor(0);
    b.get_mut(HERE).water = 1;
    b.get_mut(to).water = 1;
    let mut hands = with(&[], 0);
    *hands.x6_mut() = MechX6::NONE; // a biped with two hands
    hands.arm_has_hand = [true; 2];
    hands.arm_has_lower = [true; 2];
    let mut t = with(&[], 1);
    t.pos = to;
    t.facing = 3;
    assert_eq!(combat::punch_to_hit(&b, &hands, &t, 0), Some(5));
    assert_eq!(combat::kick_to_hit(&b, &hands, &t), Some(4), "under water on the Kick Location Table");
    let mut mechs = vec![hands, t];
    let d = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::PunchLeft, physical_twist: 0, table: PhysTable::Full, x6: Default::default() };
    combat::resolve_physical_phase(&mut b, &mut mechs, &[d], &mut dice(&[6, 6, 6, 6, 1]));
    assert_eq!(mechs[1].armor, mechs[1].max_armor, "a leg result behind the water");
}

fn menu(b: &Board, m: &Mech) -> Vec<MoveCandidate> {
    let mut out = vec![];
    movement::with_scratch(|s| movement::enumerate_moves(b, std::slice::from_ref(m), 0, s, &mut out));
    out
}

#[test]
fn lateral_shifts() {
    let mut b = board();
    b.get_mut(HERE.neighbor(1)).woods = 1;
    let m = quad();
    let to = |c: &MoveCandidate, side: u8| c.dest == HERE.neighbor(side) && c.facing == m.facing && c.hexes_moved == 1;
    let cheapest = |list: &[MoveCandidate], side: u8| {
        list.iter().filter(|c| to(c, side) && c.mode == MoveMode::Walk && !c.end_prone).map(|c| c.mp_spent).min()
    };
    let all = menu(&b, &m);
    assert_eq!([0, 1, 2, 3, 4, 5].map(|s| cheapest(&all, s)), [1, 3, 2, 1, 2, 2].map(Some));
    assert!(!all.iter().any(|c| c.mode == MoveMode::Run && c.run_path.has_backward()));
    for hurt_leg in LEGS {
        let mut hurt = m;
        lose(&mut hurt, &[hurt_leg]);
        let all = menu(&b, &hurt);
        assert!([2, 4].iter().all(|&s| cheapest(&all, s).is_none_or(|mp| mp > 2)), "no shift with a lost leg");
    }
}

#[test]
fn paths_decode_to_their_ends() {
    let mut b = board();
    b.get_mut(HERE.neighbor(2)).elevation = 1;
    let mut shifts = 0;
    for prone in [false, true] {
        let mut m = quad();
        m.prone = prone;
        for c in menu(&b, &m) {
            if !matches!(c.mode, MoveMode::Walk | MoveMode::Run) || c.end_prone {
                continue;
            }
            let steps: Vec<_> = c.run_path.entries(m.pos, m.facing, c.attempt_stand).collect();
            assert_eq!(steps.last().map_or(m.pos, |s| s.0), c.dest, "{}", c.key());
            let mut at = m.pos;
            for (next, facing) in steps {
                assert_eq!(at.distance(next), 1);
                shifts += usize::from(!matches!((6 + at.direction_to(next) - facing) % 6, 0 | 3));
                at = next;
            }
            assert!(c.hexes_moved == 0 || c.mode == MoveMode::Walk || !c.run_path.has_backward());
        }
    }
    assert!(shifts > 100, "{shifts} shifts");
}

#[test]
fn shifts_after_a_fall_and_before_a_charge() {
    let b = board();
    let mut m = quad();
    (m.prone, m.move_mode, m.moved_this_turn, m.movement_heat) = (true, MoveMode::Walk, true, 1);
    m.mwin = Some(move_window::MoveWindow { paid: 1, backward: false, entered: move_window::NO_DIR });
    let all = menu(&b, &m);
    for side in [1u8, 5] {
        assert!(all.iter().any(|c| c.dest == HERE.neighbor(side) && c.facing == 0 && c.attempt_stand && c.mp_spent <= 5), "side {side}");
    }
    assert!(all.iter().all(|c| c.mp_spent <= 5));
    let mut t = with(&[], 1);
    t.pos = HERE.neighbor(1).neighbor(0);
    t.moved_this_turn = true;
    let mut out = vec![];
    movement::with_scratch(|s| movement::enumerate_moves(&b, &[quad(), t], 0, s, &mut out));
    let shifted = |c: &MoveCandidate| c.dest == HERE.neighbor(1) && c.facing == 0 && c.hexes_moved == 2 && c.mp_spent == 3;
    assert!(out.iter().any(|c| c.run_path.attack() == Some((1, 1)) && shifted(c)), "p.238: a shift, then the charge");
}

#[test]
fn one_front_leg_keeps_its_weapons() {
    let a = with(&[(FL, &["Medium Laser"]), (FR, &["Medium Laser", "Medium Laser"])], 0);
    let side = |leg: usize| (0..a.num_weapons as usize).filter(|&w| a.weapons[w].loc as usize == leg).fold(0u32, |m, w| m | 1 << w);
    assert_eq!(quad6::leg_to_spare(&a, 0b111), side(FL), "p.81: the other leg may fire");
    assert_eq!(quad6::leg_to_spare(&a, side(FR)), side(FR));
}

#[test]
fn both_rear_legs_lost_may_still_unjam() {
    let mut m = quad();
    m.add_weapon(WeaponType::RAC5, LOC_RT, false);
    m.x6_mut().mounts[0].flags |= MOUNT_JAMMED;
    let stay = menu(&board(), &m)[0];
    assert!(bot_sim::ac6::may_unjam(&m, &stay));
    lose(&mut m, &[RL, RR]);
    assert!(bot_sim::ac6::may_unjam(&m, &stay), "pp.183, 238");
    lose(&mut m, &[FL, FR]);
    assert!(!bot_sim::ac6::may_unjam(&m, &stay));
}

#[test]
fn a_shift_is_walked() {
    for side in [1u8, 2, 4, 5] {
        let mut b = board();
        let mut mechs = vec![quad()];
        let c = menu(&b, &mechs[0]).into_iter()
            .find(|c| c.mode == MoveMode::Walk && c.dest == HERE.neighbor(side) && c.facing == 0 && c.mp_spent == 2 && !c.end_prone)
            .unwrap();
        combat::apply_move(&mut b, &mut mechs, 0, c, &mut Rng::new(3));
        assert_eq!((mechs[0].pos, mechs[0].facing, mechs[0].hexes_moved), (HERE.neighbor(side), 0, 1));
    }
    // To the rear and up a level: a piloting roll (3+ for a whole quad), failed.
    let mut b = board();
    b.get_mut(HERE.neighbor(2)).elevation = 1;
    let mut mechs = vec![quad()];
    let c = menu(&b, &mechs[0]).into_iter()
        .find(|c| c.mode == MoveMode::Walk && c.dest == HERE.neighbor(2) && c.facing == 0 && c.hexes_moved == 1 && !c.end_prone)
        .unwrap();
    assert_eq!(c.mp_spent, 3);
    let mut paid = 0;
    combat::apply_move_recorded(&mut b, &mut mechs, 0, c, &mut dice(&[1, 1]), &mut paid);
    assert_eq!((mechs[0].pos, mechs[0].prone, paid), (HERE, true, 3));
}

#[test]
fn four_legs_stand_without_a_roll() {
    let stand = |m: Mech, rng: &mut Rng| {
        let mut b = board();
        let mut mechs = vec![m];
        let c = menu(&b, &m).into_iter().find(|c| c.attempt_stand && c.hexes_moved == 0).unwrap();
        assert_eq!(c.mp_spent, 2);
        combat::apply_move(&mut b, &mut mechs, 0, c, rng);
        mechs[0].prone
    };
    let mut m = quad();
    m.prone = true;
    let mut rng = dice(&[1, 1]);
    assert!(!stand(m, &mut rng));
    assert_eq!(rng.next_u64(), dice(&[1, 1]).next_u64(), "no die");
    lose(&mut m, &[FL]);
    assert!(stand(m, &mut dice(&[1, 1])));
}

#[test]
fn a_fall_keeps_plain_piloting_for_the_pilot() {
    // Q-R4: 5+, no -2. One group of 5 and one of 1: location dice, then the pilot's roll.
    for (roll, hits) in [([2, 2], 1), ([2, 3], 0)] {
        let mut m = quad();
        let faces = [6, 3, 3, 3, 3, roll[0], roll[1]];
        combat::apply_fall(&board(), &mut m, 0, false, &mut dice(&faces));
        assert_eq!(m.pilot_hits, hits, "{roll:?}");
    }
}

#[test]
fn the_bots_know() {
    let mechs = facing_off(HERE.neighbor(3));
    let (d, value) = bot_sim::bot::best_physical(&board(), &mechs, 0);
    assert!(value > 0.0);
    assert_eq!((d.kind, d.target_idx), (PhysicalKind::MuleKick, 1));
}

const TURRET: &[(usize, &[&str])] =
    &[(LOC_LT, &["ISQuadTurret", "Medium Laser (T)", "Medium Laser (T)"]), (LOC_RT, &["Medium Laser"])];

#[test]
fn the_turret_turns_to_any_side() {
    let b = board();
    let a = with(TURRET, 0);
    assert_eq!(quad6::twists(&a).len(), 6);
    assert_eq!(quad6::twists(&quad()), [0]);
    for (f, &posture) in quad6::twists(&a).iter().enumerate() {
        let mut d = WeaponDeclaration::hold(0);
        d.set_posture(posture);
        assert_eq!((d.torso_twist, d.x6().turret as usize, d.posture()), (0, f, posture));
        for side in 0..6u8 {
            let mut t = with(&[], 1);
            t.pos = HERE.neighbor(side);
            let ahead = |facing: usize| matches!((6 + side as usize - facing) % 6, 0 | 1 | 5);
            let shot = |w| combat::weapon_to_hit(&b, &a, &t, w, posture, false).is_some();
            assert_eq!((shot(0), shot(1), shot(2)), (ahead(f), ahead(f), ahead(0)), "turret {f}, side {side}");
            assert_eq!(quad6::in_forward_arc(&a, posture, t.pos), ahead(f) || ahead(0));
        }
    }
}

#[test]
fn a_turret_hit_locks_it() {
    let mut b = board();
    let mut mechs = facing_off(HERE.neighbor(2)).to_vec();
    mechs[0] = with(TURRET, 0);
    let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
    d.set_posture(quad6::TURRET + 2);
    combat::resolve_weapon_phase(&mut b, &mut mechs, &[d], &mut Rng::new(1));
    assert_eq!((mechs[0].x6().turret_facing, mechs[0].weapon_heat_this_turn), (2, 3));

    let m = &mut mechs[0];
    for seed in 0.. {
        let mut n = *m;
        n.armor[LOC_LT] = 0;
        combat::apply_damage(&b, &mut n, LOC_LT, false, 1, false, false, false, &mut Rng::new(seed));
        if n.x6().turret_locked != 0 && n.weapon_ready(0) {
            *m = n;
            break;
        }
    }
    assert_eq!(quad6::twists(m), [quad6::TURRET + 2]);
    let t = mechs[1];
    for posture in [0, quad6::TURRET + 2, quad6::TURRET + 5] {
        assert!(combat::weapon_to_hit(&b, &mechs[0], &t, 0, posture, false).is_some(), "it stays at 2");
    }
}

#[test]
fn the_turret_turns_forward_between_turns() {
    let mut mechs = [with(TURRET, 0), with(TURRET, 1)];
    mechs.iter_mut().for_each(|m| m.x6_mut().turret_facing = 2);
    mechs[1].x6_mut().turret_locked = 1;
    combat::begin_round(&mut mechs);
    assert_eq!(mechs.map(|m| m.x6().turret_facing), [0, 2], "p.205: a locked one stays");
}

#[test]
fn the_parser_waits_for_the_item() {
    let read = unit_file::parse(&text(&[(FL, &["Medium Laser"]), (FR, &["Heat Sink", "Heat Sink"]), (RL, &["Heat Sink"])]), 0, 0);
    if !unit_file::admitted(unit_file::Item::Quad) {
        assert!(read.unwrap_err().iter().any(|why| why.contains("Quad is not played yet")));
        return;
    }
    let m = read.unwrap();
    assert!(m.is_quad() && !m.can_reverse_arms());
    assert_eq!(LEGS.map(|l| m.internal[l]), [13; 4]);
    assert_eq!(LEGS.map(|l| m.armor[l]), [21, 22, 23, 24]);
    assert_eq!(m.crits[FL][..5], [CritSlot::Hip, CritSlot::UpperLeg, CritSlot::LowerLeg, CritSlot::Foot, CritSlot::Weapon(0)]);
    assert_eq!(m.leg_heat_sinks, 3);
    assert_eq!(quad6::twists(&m), [0]);
    assert!(unit_file::parse(&text(&[(FL, &["Medium Laser", "Medium Laser", "Medium Laser"])]), 0, 0).is_err());
}

#[test]
fn a_failed_masc_hits_one_of_four_legs() {
    let mut b = board();
    // MASC fails on 2, its check gives one hit on 8; then the side by the Kick table, 1-3 right (p.81), and front or rear (Q-R3).
    for (side, end, leg) in [(6, 1, FL), (6, 6, RL), (1, 1, FR), (1, 6, RR)] {
        let mut mechs = vec![quad()];
        mechs[0].boosters[0].works = true;
        let boosted = menu(&b, &mechs[0]).into_iter().find(|c| c.boost != 0 && !c.end_prone).unwrap();
        let mut rng = dice(&[1, 1, 4, 4, side, end]);
        combat::apply_move(&mut b, &mut mechs, 0, boosted, &mut rng);
        assert!(mechs[0].run_only);
        let stay = menu(&b, &mechs[0])[0];
        combat::apply_move(&mut b, &mut mechs, 0, stay, &mut rng);
        assert_eq!(LEGS.map(|l| mechs[0].crit_hit[l].contains(&true)), LEGS.map(|l| l == leg), "{side} {end}");
    }
}

// Main's terrain and weather, and the walk onto the map.

fn muddy() -> (Board, Mech, Mech) {
    let mut b = board();
    b.hexes.iter_mut().for_each(|h| h.mud = true);
    let m = quad();
    let mut biped = m;
    *biped.x6_mut() = MechX6::NONE;
    (b, m, biped)
}

#[test]
fn mud_does_not_trip_a_quad() {
    let (mut b, m, biped) = muddy();
    let turning = menu(&b, &m).into_iter()
        .find(|c| c.mode == MoveMode::Run && !c.end_prone && c.hexes_moved > 0 && ground::mud_turns(&b, &biped, c) > 0)
        .expect("a run with a turn, which trips a biped (p.124)");
    assert_eq!((ground::mud_turns(&b, &m, &turning), move_paths::path_psrs(&b, &m, &turning)), (0, 0), "p.239");
    let mut mechs = vec![m];
    combat::apply_move(&mut b, &mut mechs, 0, turning, &mut dice(&[1, 1]));
    assert_eq!((mechs[0].pos, mechs[0].prone), (turning.dest, false));
}

#[test]
fn a_shift_is_no_turn() {
    let (b, m, biped) = muddy();
    let shifted = menu(&b, &m).into_iter()
        .find(|c| c.dest == HERE.neighbor(1) && c.facing == 0 && c.mp_spent == 2 && !c.end_prone).unwrap();
    assert_eq!(ground::mud_turns(&b, &biped, &MoveCandidate { mode: MoveMode::Run, ..shifted }), 0);
}

#[test]
fn snow_cools_each_leg() {
    let mut b = board();
    b.get_mut(HERE).snow = true;
    let h = b.get(HERE);
    let mut m = quad();
    assert_eq!(ground::snow_cooling(h, &m), 4, "p.125: for each leg");
    lose(&mut m, &[FL]);
    assert_eq!(ground::snow_cooling(h, &m), 3);
    m.prone = true;
    assert_eq!(ground::snow_cooling(h, &m), 4);
}

#[test]
fn onto_the_map_with_a_shift() {
    let b = board();
    let mut m = quad();
    (m.walk_on, m.pos) = (3, Coord { x: 8, y: 16 });
    let mut shifts = 0;
    for c in menu(&b, &m).iter().filter(|c| matches!(c.mode, MoveMode::Walk | MoveMode::Run)) {
        let (e, f) = map_entry::origin(&b, &m, c).expect("every entry has its hex");
        assert_eq!(e.y, 16);
        let mut at = e;
        for (next, facing) in c.run_path.entries(e, f, false) {
            shifts += usize::from(!matches!((6 + at.direction_to(next) - facing) % 6, 0 | 3));
            at = next;
        }
        assert_eq!(at, c.dest);
        assert!(c.mode == MoveMode::Walk || !c.run_path.has_backward());
    }
    assert!(shifts > 0);
}

/// Core pp.81, 238. The chosen pair of legs changes, the attacker's state checks do not.
#[test]
fn both_kicks_need_a_free_standing_quad() {
    let board = Board::new_flat(16, 16);
    for y in [7, 9] {
        let mut t = with(&[], 1);
        t.pos = Coord::new(8, y);
        let a = quad();
        assert!(combat::kick_to_hit(&board, &a, &t).is_some());
        assert_eq!(combat::kick_to_hit_with_leg(&board, &a, &t, 2), None);
        let mut dead = t;
        dead.alive = false;
        assert_eq!(combat::kick_to_hit(&board, &a, &dead), None);
        let mut cases = [a; 5];
        cases[0].stuck = true;
        cases[1].prone = true;
        cases[2].alive = false;
        cases[3].shutdown = true;
        cases[4].pilot_unconscious = true;
        for m in cases {
            let ms = [m, t];
            assert!(bot_sim::phase_history::physical_pool(&board, &ms, 0, &[]).is_empty());
            assert_eq!(combat::kick_to_hit(&board, &m, &t), None);
            assert!(bot_sim::melee6::options(&board, &m, &t, 0, 1).is_empty());
            assert_eq!(bot_sim::bot::best_physical(&board, &ms, 0).0.kind, PhysicalKind::None);
        }
    }
}
