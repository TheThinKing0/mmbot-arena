//! M2: armour-piercing, precision, flak and caseless rounds.
use bot_sim::combat::{self, WeaponDeclaration};
use bot_sim::equipment_switches::{EquipmentSwitches, HEX_SHOTS, MUNITIONS};
use bot_sim::fire6;
use bot_sim::fire_smoke::{self, HexAttack};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::munition6;

const ON: EquipmentSwitches = EquipmentSwitches::of(MUNITIONS);
const HEAD: &str = "chassis:Test\nmodel:T-1\nConfig:Biped\ntechbase:Inner Sphere\nmass:50\nengine:200 Fusion Engine\nstructure:IS Standard\n\
myomer:Standard\nheat sinks:10 Single\nwalk mp:4\njump mp:0\narmor:Standard(Inner Sphere)\nLA armor:5\nRA armor:5\nLT armor:5\n\
RT armor:5\nCT armor:5\nHD armor:9\nLL armor:5\nRL armor:5\nRTL armor:2\nRTR armor:2\nRTC armor:2\nweapons:0\n";

fn design(tech: &str, items: &[(usize, &[&str])]) -> String {
    let mut t = HEAD.replace("techbase:Inner Sphere", &format!("techbase:{tech}"));
    for (name, loc) in [("Left Arm", LOC_LA), ("Right Arm", LOC_RA), ("Left Torso", LOC_LT), ("Right Torso", LOC_RT),
        ("Center Torso", LOC_CT), ("Head", LOC_HD), ("Left Leg", LOC_LL), ("Right Leg", LOC_RL)] {
        t += &format!("\n{name}:\n");
        let fixed: &[&str] = match loc {
            LOC_LA | LOC_RA => &["Shoulder", "Upper Arm Actuator"],
            LOC_CT => &["Fusion Engine", "Fusion Engine", "Fusion Engine", "Gyro", "Gyro", "Gyro", "Gyro", "Fusion Engine",
                "Fusion Engine", "Fusion Engine"],
            LOC_HD => &["Life Support", "Sensors", "Cockpit", "-Empty-", "Sensors", "Life Support"],
            LOC_LL | LOC_RL => &["Hip", "Upper Leg Actuator", "Lower Leg Actuator", "Foot Actuator"],
            _ => &[],
        };
        for s in fixed.iter().chain(items.iter().filter(|i| i.0 == loc).flat_map(|i| i.1)) {
            t += &format!("{s}\n");
        }
    }
    t
}
/// An AC/10 in the right torso with one bin of this munition.
fn ac10(munition: &str) -> Mech {
    let text = design("Inner Sphere", &[(LOC_RT, &["ISAC10"; 7]), (LOC_LT, &["IS Ammo AC/10"])]);
    munition6::parse(ON, &text, &format!("LT.0={munition}"), 0, 0).unwrap()
}
fn target() -> Mech {
    let mut m = munition6::parse(ON, &design("Inner Sphere", &[]), "", 1, 1).unwrap();
    (m.armor, m.max_armor) = ([30; 11], [30; 11]);
    m
}
fn field(mut a: Mech, mut b: Mech) -> (Board, Vec<Mech>) {
    (a.pos, a.facing) = (Coord::new(4, 35), 0);
    (b.pos, b.facing) = (Coord::new(4, 30), 3);
    let mut ms = vec![a, b];
    combat::begin_round(&mut ms);
    (Board::new_flat(16, 40), ms)
}
fn shoot() -> WeaponDeclaration {
    WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) }
}
fn slots_hit(m: &Mech) -> usize {
    m.crit_hit.iter().flatten().filter(|h| **h).count()
}

#[test]
fn piercing_check_on_armour_only() {
    let b = Board::new_flat(4, 4);
    let run = |t: &Mech, loc: usize, points: u32, ap: i32| {
        (0..600).map(|seed| {
            let mut m = *t;
            combat::apply_damage(&b, &mut m, loc, false, points, false, false, false, &mut Rng::new(seed));
            let before = slots_hit(&m);
            munition6::ap_check(&b, &mut m, t, loc, false, ap, &mut Rng::new(seed ^ 77));
            slots_hit(&m) - before
        }).filter(|n| *n > 0).count()
    };
    let t = target();
    let hits = [-3, -2, -1].map(|ap| run(&t, LOC_RL, 10, ap));
    assert!(hits[0] > 15 && hits[0] < hits[1] && hits[1] < hits[2] && hits[2] < 230, "3, 6 and 10 in 36: {hits:?}");
    let mut exact = t;
    exact.armor[LOC_RL] = 10;
    assert!(run(&exact, LOC_RL, 10, -1) > 100, "the last point of armour is still armour");
    let mut thin = t;
    thin.armor[LOC_RL] = 4;
    assert_eq!(run(&thin, LOC_RL, 10, -1), 0, "structure damage: the ordinary check only");
    let mut arm = t;
    (arm.armor[LOC_LA], arm.internal[LOC_LA]) = (0, 1);
    assert_eq!(run(&arm, LOC_LA, 10, -1), 0, "E28");
    (arm.internal[LOC_LA], arm.armor[LOC_LT]) = (0, 30);
    for k in 0..arm.crit_counts[LOC_LA] as usize {
        arm.crit_hit[LOC_LA][k] = true;
    }
    let bare = arm.crit_counts[LOC_LT] == 0;
    assert!(bare || run(&arm, LOC_LA, 10, -1) > 100, "a location lost before passes the shell on");
    for kind in [ARMOR_KIND_ABA, ARMOR_KIND_BALLISTIC_REINFORCED, ARMOR_KIND_HARDENED] {
        let mut special = t;
        special.x6_mut().armor_kind = kind;
        assert_eq!(run(&special, LOC_RL, 10, -1), 0);
    }
}

#[test]
fn piercing_modifier_by_rating() {
    use WeaponType::*;
    for (w, ap) in [(AC2, -3), (LightAC2, -3), (ProtoAC2, -3), (AC5, -2), (LightAC5, -2), (ProtoAC4, -2), (AC10, -1), (AC20, -1), (ProtoAC8, -1)] {
        assert_eq!(fire6::shot_profile(w, Munition::ArmorPiercing).ap, ap, "{w:?}");
        assert_eq!(fire6::shot_profile(w, Munition::Standard).ap, 0);
    }
}

#[test]
fn precision_takes_two_off_the_movement_modifier() {
    for (hexes, mode, want) in [(0, MoveMode::Stationary, 4), (3, MoveMode::Walk, 4), (5, MoveMode::Run, 4), (7, MoveMode::Run, 5),
        (10, MoveMode::Run, 6), (5, MoveMode::Jump, 5)] {
        let (b, mut ms) = field(ac10("precision"), target());
        (ms[1].hexes_moved, ms[1].move_mode, ms[1].moved_this_turn) = (hexes, mode, true);
        assert_eq!(combat::weapon_to_hit(&b, &ms[0], &ms[1], 0, 0, false).unwrap().0, want, "{hexes} {mode:?}");
    }
    let (b, mut ms) = field(ac10("precision"), target());
    ms[1].shutdown = true;
    assert_eq!(combat::weapon_to_hit(&b, &ms[0], &ms[1], 0, 0, false).unwrap().0, 0);
}

#[test]
fn flak_is_a_cluster_round() {
    let (b, mut ms) = field(ac10("flak"), target());
    ms[0].has_targeting_computer = true;
    assert_eq!(combat::weapon_to_hit(&b, &ms[0], &ms[1], 0, 0, false).unwrap().0, 4, "no computer, no modifier");
    ms[1].shutdown = true;
    assert!(!combat::aim_legal(&b, &ms[0], &ms[1], 0, LOC_LT, 1, false, false));
    let s = fire6::spec(&ms[0], 0, combat::BIN_AUTO);
    assert_eq!((s.cluster_rack, s.cluster_group, s.damage), (10, 5, 1));
    assert_eq!(fire6::explosion_per_shot(&ms[0].ammo[0]), 10);
    let mut most = 0;
    for seed in 0..300 {
        let (mut b, mut ms) = field(ac10("flak"), target());
        combat::resolve_weapon_phase(&mut b, &mut ms, &[shoot()], &mut Rng::new(seed));
        most = most.max(ms[0].total_damage_dealt);
    }
    assert_eq!(most, 10);
}

// F2-R2
#[test]
fn eight_missiles_use_megameks_column() {
    assert_eq!((2..=12).map(|r| cluster_hits(8, r)).collect::<Vec<_>>(), [2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 8]);
}

#[test]
fn caseless_feed_breaks_on_a_two() {
    let start = ac10("caseless");
    let mut seen = [0; 4];
    for seed in 0..400 {
        for roll in [2, 3] {
            let mut m = start;
            let broke = munition6::feed_breaks(&mut m, 0, fire6::altered(&start, 0, combat::BIN_AUTO).as_ref(), roll, &mut Rng::new(seed));
            assert_eq!((broke, m.weapon_ready(0)), (roll == 2, roll != 2));
            let hit: Vec<usize> = (0..12).filter(|&k| m.crit_hit[LOC_RT][k]).collect();
            assert_eq!(hit, (0..hit.len()).collect::<Vec<_>>(), "from the top");
            assert_eq!((m.internal, m.pilot_hits, m.weapons[0].destroyed), (start.internal, 0, hit.len() > 1));
            seen[hit.len()] += u32::from(roll == 2);
        }
    }
    assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
    let ordinary = ac10("ap");
    assert!(!munition6::feed_breaks(&mut ordinary.clone(), 0, fire6::altered(&ordinary, 0, combat::BIN_AUTO).as_ref(), 2, &mut Rng::new(1)));
}

#[test]
fn a_broken_feed_misses_even_at_target_number_two() {
    let mut broken = 0;
    for seed in 0..400 {
        let (mut b, mut ms) = field(ac10("caseless"), target());
        ms[1].shutdown = true;
        combat::resolve_weapon_phase(&mut b, &mut ms, &[shoot()], &mut Rng::new(seed));
        let two = Rng::new(seed).roll_2d6() == 2;
        assert_eq!(ms[0].total_damage_dealt == 0, two);
        assert_eq!(ms[0].weapon_ready(0), !two);
        assert_eq!(ms[0].ammo[0].shots, 19);
        broken += u32::from(two);
    }
    assert!(broken > 0);
}

/// The same at an empty hex, with `HEX_SHOTS` (Core pp.56, 191).
#[test]
fn a_caseless_feed_breaks_at_a_hex() {
    for (munition, breaks) in [("caseless", true), ("ap", false)] {
        let mut broken = 0;
        for seed in 0..400 {
            let (mut b, ms) = field(ac10(munition), target());
            b.switches = EquipmentSwitches::of(MUNITIONS | HEX_SHOTS);
            let hex = Coord::new(ms[0].pos.x, ms[0].pos.y - 3);
            let at = HexAttack { attacker: 0, w_idx: 0, hex, secondary: false, twist: 0, x6: Default::default() };
            let mut out = ms.clone();
            fire_smoke::begin_phase();
            fire_smoke::resolve(&b, &ms, &mut out, &[at], &mut Rng::new(seed));
            let two = Rng::new(seed).roll_2d6() == 2;
            assert_eq!(out[0].weapon_ready(0), !(two && breaks), "{munition}, seed {seed}");
            assert_eq!(out[0].ammo[0].shots, ms[0].ammo[0].shots - 1);
            broken += u32::from(!out[0].weapon_ready(0));
        }
        assert_eq!(broken > 0, breaks);
    }
}

#[test]
fn a_shot_has_the_munition_of_its_bin() {
    let text = design("Inner Sphere", &[(LOC_RT, &["ISAC10"; 7]), (LOC_LT, &["IS Ammo AC/10", "IS Ammo AC/10", "IS Ammo AC/10"])]);
    let a = munition6::parse(ON, &text, "LT.1=precision,LT.2=ap", 0, 0).unwrap();
    let (mut b, mut ms) = field(a, target());
    (ms[1].hexes_moved, ms[1].move_mode, ms[1].moved_this_turn) = (9, MoveMode::Run, true);
    assert_eq!(fire6::munitions(&ms[0], 0).len(), 3);
    let plain = combat::weapon_to_hit_full(&b, &fire6::firing(&ms, 0, 0, 0), 0, 1, 0, 0, false).unwrap().0;
    for (bin, munition, less) in [(0, Munition::Standard, 0), (1, Munition::Precision, 2), (2, Munition::ArmorPiercing, 0)] {
        assert_eq!((fire6::munition(&ms[0], 0, bin), fire6::bin_of(&ms[0], 0, munition)), (munition, Some(bin)));
        let units = fire6::firing(&ms, 0, 0, bin);
        assert_eq!(combat::weapon_to_hit_full(&b, &units, 0, 1, 0, 0, false).unwrap().0, plain - less, "{munition:?}");
        let mut after = ms.clone();
        combat::resolve_weapon_phase(&mut b, &mut after, &[WeaponDeclaration { bin: { let mut n = combat::NO_BIN; n[0] = bin; n }, ..shoot() }], &mut Rng::new(1));
        let spent: Vec<usize> = (0..3).filter(|&k| after[0].ammo[k].shots < ms[0].ammo[k].shots).collect();
        assert_eq!(spent, [bin as usize]);
    }
}

#[test]
fn a_loadout_needs_the_switch() {
    let text = design("Inner Sphere", &[(LOC_RT, &["ISAC10"; 7]), (LOC_LT, &["IS Ammo AC/10"])]);
    assert!(munition6::parse(EquipmentSwitches::NONE, &text, "LT.0=ap", 0, 0).is_err());
    assert!(munition6::parse(EquipmentSwitches::NONE, &text, "", 0, 0).is_ok());
    assert!(munition6::parse(ON, &text, "LT.0=cluster", 0, 0).is_err() && munition6::parse(ON, &text, "LT.0=er", 0, 0).is_err());
}
