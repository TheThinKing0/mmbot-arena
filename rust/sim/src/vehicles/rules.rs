//! Ordinary, open-map full sheets. Unsupported equipment and urban surfaces need
//! additional context. Road presence and a connected pavement step are distinct.
use crate::hex::Coord;
use crate::unit::*;

#[derive(Default, Clone, Copy, Debug)]
pub struct Crossing {
    pub slope: i16,
    pub road: bool,
    pub road_from: bool,
    pub paved_step: bool,
    pub impassable: bool,
    pub woods: u8,
    pub rubble: u8,
    pub rough: u8,
    pub water: u8,
}

/// Tank.isLocationProhibited, MoveStep.calcMovementCostFor and CoreRulesTerrain.
/// Caller supplies an ordinary surface crossing, no bridge, ice or special gear.
pub fn cost(d: Drive, h: Crossing) -> Option<u16> {
    let delta = h.slope.unsigned_abs();
    // MoveStep uses the road-adjusted maximum only on descent. The MP saving is per step.
    let road = h.road_from && h.road;
    if h.impassable || (delta > 1 && !(road && h.slope == -2)) || (h.water > 0 && d != Drive::Hover)
    {
        return None;
    }
    if !h.road
        && !h.paved_step
        && match d {
            Drive::Tracked => h.woods > 1 || h.rough > 1 || h.rubble > 5,
            Drive::Wheeled => h.woods > 0 || h.rough > 0 || h.rubble > 0,
            Drive::Hover => h.woods > 0 || h.rough > 1 || h.rubble > 5,
        }
    {
        return None;
    }
    let terrain = if h.paved_step {
        0
    } else {
        u16::from(h.woods) + u16::from(h.rough) + u16::from(h.rubble > 0)
    };
    Some(1 + terrain + delta * 2 - u16::from(road && delta > 0))
}

/// Compute.stackingViolation, intersecting grounded levels after excluding the mover,
/// passengers, hidden foes and DFA. Enemy transit and special large units are separate.
pub fn stacking_violation(friends: usize, enemies: usize) -> bool {
    friends >= 2 || friends + enemies >= 4
}

pub fn limits(v: &Vehicle, current: u16, all_paved: bool) -> (u16, u16) {
    if v.crew.dead || v.motive.immobilised || v.engine_hit || current == 0 {
        return (0, 0);
    }
    let bonus = u16::from(all_paved);
    let cruise = current.saturating_add(bonus);
    let flank = if v.crew.stunned_turns > 0 {
        cruise
    } else {
        current
            .saturating_add(current.div_ceil(2))
            .saturating_add(bonus)
    };
    (cruise, flank)
}

pub fn can_fire(v: &Vehicle) -> bool {
    !v.crew.dead && v.crew.stunned_turns == 0
}
pub fn can_charge(
    v: &Vehicle,
    drive: Drive,
    no_hover: bool,
    reversed: bool,
    victim: UnitKind,
) -> bool {
    can_fire(v)
        && !v.engine_hit
        && !v.motive.immobilised
        && !reversed
        && !(drive == Drive::Hover && no_hover)
        && matches!(victim, UnitKind::Mek | UnitKind::Ground)
}

/// Core pp.122,124 has no skids. MovePathHandler still checks hover sideslip.
/// Angle change is measured since the last hex entered, not the immediately prior turn step.
pub fn slip(d: Drive, flank: bool, distance: u16, turned: bool, lateral: bool) -> Option<i16> {
    if d != Drive::Hover {
        return None;
    }
    if flank && distance > 1 && turned {
        Some(0)
    } else if !turned && lateral {
        Some(-1)
    } else {
        None
    }
}

pub fn rotate(v: &mut Vehicle, old: u8, new: u8) {
    for t in [&mut v.turret, &mut v.turret2].into_iter().flatten() {
        t.facing = (t.facing + 6 + new - old) % 6;
    }
}
pub fn allowed(t: &Turret, facing: u8) -> bool {
    facing < 6 && (t.facing == facing || !(t.jammed || t.locked))
}

/// FacingArc boundaries in integral MegaMek degrees. A jam fixes the bearing,
/// not the weapons. Standard hull and turret mounts only.
pub fn in_arc(loc: Location, from: Coord, facing: u8, target: Coord) -> bool {
    let angle = (from.relative_angle_deg(facing, target).round() as i32).rem_euclid(360);
    match loc {
        Location::Front | Location::Body | Location::Turret | Location::Turret2 => {
            angle <= 60 || angle >= 300
        }
        Location::Right => angle > 60 && angle <= 120,
        Location::Left => (240..300).contains(&angle),
        Location::Rear => angle > 120 && angle < 240,
        _ => false,
    }
}

/// ComputeArc includes both longitudinal boundaries for each sponson.
pub fn sponson(loc: Location, from: Coord, facing: u8, target: Coord) -> bool {
    let angle = (from.relative_angle_deg(facing, target).round() as i32).rem_euclid(360);
    match loc {
        Location::Left => angle == 0 || angle >= 180,
        Location::Right => angle <= 180,
        _ => false,
    }
}

pub fn tmm(distance: u16) -> u32 {
    match distance {
        0..=2 => 0,
        3..=4 => 1,
        5..=6 => 2,
        7..=9 => 3,
        10..=17 => 4,
        18..=24 => 5,
        _ => 6,
    }
}
/// CoreRulesPhysical, pp.77–78. No special equipment. The charge step is included.
pub fn impact(kg: u32, victim_kg: u32, distance: u16, submerged: bool) -> (u32, u32) {
    crate::other_targets::resolve::charge(kg, victim_kg, tmm(distance) as u8, submerged)
}

#[test]
fn driving_and_stun() {
    let mut v = Vehicle::default();
    assert_eq!(limits(&v, 4, true), (5, 7));
    assert_eq!(limits(&v, 4, false), (4, 6));
    assert_eq!(slip(Drive::Hover, true, 2, true, false), Some(0));
    assert_eq!(slip(Drive::Hover, true, 1, true, false), None);
    assert_eq!(slip(Drive::Wheeled, true, 2, true, false), None);
    assert!(can_charge(&v, Drive::Tracked, false, false, UnitKind::Mek));
    assert!(!can_charge(&v, Drive::Tracked, false, true, UnitKind::Mek));
    v.crew.stunned_turns = 1;
    assert_eq!(limits(&v, 4, true), (5, 5));
    assert!(!can_fire(&v));
    assert!(!can_charge(
        &v,
        Drive::Wheeled,
        false,
        false,
        UnitKind::Ground
    ));
    v.crew.stunned_turns = 0;
    v.motive.immobilised = true;
    assert_eq!(limits(&v, 4, true), (0, 0));
    assert!(can_fire(&v));
}

/// Entity.sideTable for an ordinary tank. Estimate tied lines using the default
/// branch when no divided LOS result is available. Weapon arcs are wider in front.
pub fn presented_side(at: Coord, face: u8, attacker: Coord) -> u8 {
    if at == attacker {
        return 1;
    }
    match (at.relative_angle_deg(face, attacker).round() as i32).rem_euclid(360) {
        31..=150 => 2,
        151..=209 => 4,
        210..=329 => 3,
        _ => 1,
    }
}
#[test]
fn hull_sides_are_not_the_weapon_arcs() {
    let c = Coord::new(4, 4);
    for f in 0..6 {
        for (turn, expected) in [1, 2, 2, 4, 3, 3].into_iter().enumerate() {
            assert_eq!(
                presented_side(c, f, c.neighbor((f + turn as u8) % 6)),
                expected
            );
        }
        assert!(in_arc(Location::Front, c, f, c.neighbor((f + 1) % 6)));
    }
}
