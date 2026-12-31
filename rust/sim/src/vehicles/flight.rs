//! Full-sheet VTOL flight on a ground board. Elevations are relative to the
//! surface, never aerospace altitude. Urban load/collapse belongs to buildings.
use super::rules::{rotate, tmm};
use crate::{
    other_targets::{
        self,
        resolve::{FollowUp, Group, Outcome, Power},
    },
    rng::Rng,
    unit::*,
};

/// Entity.isElevationValid for ordinary terrain. A roof can be a legal level
/// even though the kit currently declines to offer an urban landing.
#[derive(Default, Clone, Copy)]
pub struct Surface {
    pub level: i16,
    pub depth: i16,
    pub foliage: Option<i16>,
    pub roof: Option<i16>,
    pub blocked: bool,
}
impl Surface {
    pub fn minimum(self) -> i16 {
        i16::from(self.depth > 0)
            .max(self.foliage.map_or(0, |h| h - self.depth + 1))
            .max(self.roof.unwrap_or(0) - self.depth)
    }
    pub fn valid(self, elev: i16) -> bool {
        !self.blocked && (self.minimum()..=50).contains(&elev)
    }
    pub fn cross(self, absolute: i16) -> Option<i16> {
        let h = absolute.checked_sub(self.level)?;
        (self.valid(h) && h > self.roof.unwrap_or(0)).then_some(h)
    }
}
pub fn flak(airborne: bool, spent: bool) -> bool {
    airborne || spent
}
pub fn modifier(distance: u16, airborne: bool, spent: bool) -> u32 {
    tmm(distance) + u32::from(flak(airborne, spent))
}

/// MovePathHandler includes the attempted step in distance. Controlled slips
/// instead start in the entered hex and continue one additional hex.
pub fn slip_distance(distance: u16, margin: u16, lateral: bool) -> u16 {
    if lateral {
        u16::from(margin > 0)
    } else {
        margin.min(distance.saturating_sub(2))
    }
}
pub fn piloting(u: &OtherUnit) -> Option<i32> {
    let Body::Vtol(v, f) = &u.body else {
        return None;
    };
    Some(
        i32::from(u.piloting?)
            + i32::from(v.motive.check_modifier)
            + 2 * i32::from(v.crew.driver_hit)
            + 3 * i32::from(f.rotor.stabiliser_hit),
    )
}

pub struct Route {
    pub unit: OtherUnit,
    pub slip_risk: f64,
}
/// Replay a Java-validated path, independently checking hexes, headings,
/// vertical continuity and clearance. The compiler supplies terrain legality,
/// MP after special equipment and distance after a reversal.
pub fn route(
    u: &OtherUnit,
    level: i16,
    path: &str,
    mp: u16,
    distance: u16,
    speed: u8,
) -> Result<Route, &'static str> {
    let mut next = u.clone();
    let Body::Vtol(v, f) = &mut next.body else {
        return Err("not VTOL");
    };
    let pilot = piloting(u).ok_or("no pilot")?;
    if !u.alive
        || u.doomed
        || v.crew.dead
        || f.pending_crash
        || speed > 2
        || (speed == 2 && v.crew.stunned_turns > 0)
        || (path == "-") != (speed == 0)
        || (path == "-" && (mp != 0 || distance != 0))
        || (path != "-"
            && (mp == 0
                || f.crashed_this_turn
                || v.engine_hit
                || v.motive.immobilised
                || f.rotor.destroyed
                || u.mobility.current_mp == 0))
    {
        return Err("unavailable flight");
    }
    let mut at = u.pose.hex.ok_or("off board")?;
    let mut face = u.pose.facing;
    let mut previous = face;
    let mut elev = u.pose.elevation;
    let mut surface = level;
    let mut entered = 0;
    let mut cost = 0u16;
    let mut safe = 1.;
    if path != "-" {
        for (i, step) in path.split(',').enumerate() {
            let mut fields = step.split(':');
            let kind = fields.next().ok_or("step")?;
            let height: i16 = fields
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or("flight height")?;
            let floor: i16 = fields
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or("surface")?;
            if i >= 64 || fields.next().is_some() || !(0..=50).contains(&height) {
                return Err("invalid flight step");
            }
            let mut delta = 0;
            let turn = match kind {
                "U" => {
                    delta = 1;
                    None
                }
                "D" => {
                    delta = -1;
                    None
                }
                "L" => {
                    face = (face + 5) % 6;
                    None
                }
                "R" => {
                    face = (face + 1) % 6;
                    None
                }
                "F" => Some(0),
                "B" => Some(3),
                "A" => Some(5),
                "X" => Some(1),
                "Y" => Some(4),
                "Z" => Some(2),
                _ => return Err("unknown flight step"),
            };
            if i32::from(floor) + i32::from(height) != i32::from(surface) + i32::from(elev) + delta
                || (turn.is_none() && surface != floor)
                || (height == 0 && kind != "D")
            {
                return Err("discontinuous flight");
            }
            // Ordinary steps cost one, controlled lateral movement costs two.
            cost += 1;
            if let Some(dir) = turn {
                if dir % 3 != 0 {
                    cost += 1;
                }
                at = at.neighbor((face + dir) % 6);
                entered += 1;
                let lateral = dir % 3 != 0;
                if (speed == 2
                    && entered > 1
                    && previous != face
                    && slip_distance(entered, 1, lateral) > 0)
                    || (previous == face && lateral)
                {
                    safe *= super::plan::chance(pilot - i32::from(lateral && previous == face));
                }
                previous = face;
            }
            elev = height;
            surface = floor;
        }
    }
    // MoveStep gates a damaged flight stabiliser on MOVE_VTOL_RUN.
    // A final DOWN at cruise+1 is MOVE_RUN and remains legal.
    if speed == 2
        && f.rotor.stabiliser_hit
        && (elev > 0 || mp > u.mobility.current_mp.saturating_add(1))
    {
        return Err("airborne flank with damaged stabiliser");
    }
    if cost != mp && u.mobility.mp_spent == 0 {
        return Err("flight cost");
    }
    if distance > entered && u.mobility.mp_spent == 0 {
        return Err("flight distance");
    }
    rotate(v, u.pose.facing, face);
    next.pose.hex = Some(at);
    next.pose.facing = face;
    next.pose.elevation = elev;
    f.airborne = elev > 0;
    next.mobility.mode = match (speed, f.airborne) {
        (0, _) => Travel::Stationary,
        (1, true) => Travel::VtolWalk,
        (2, true) => Travel::VtolRun,
        (1, false) => Travel::Walk,
        _ => Travel::Run,
    };
    next.mobility.mp_spent = mp;
    next.mobility.hexes_moved = distance;
    next.mobility.moved = true;
    Ok(Route {
        unit: next,
        slip_risk: 1. - safe,
    })
}

/// TWGameManager.processSkid, for an unoccupied non-urban hex. The caller
/// handles board edges, collisions with residents and minefields. Unlike
/// voluntary movement, a drift into trees is a crash, not an illegal order.
pub fn drift_step(
    u: &mut OtherUnit,
    from: i16,
    to: Surface,
    direction: u8,
) -> Result<Option<Failure>, &'static str> {
    if direction >= 6
        || to.roof.is_some()
        || to.blocked
        || !matches!(u.body, Body::Vtol(_, Flight { airborne: true, .. }))
    {
        return Err("unsupported drift");
    }
    let at = u.pose.hex.ok_or("no flight position")?;
    let h = from + u.pose.elevation - to.level;
    u.pose.hex = Some(at.neighbor(direction));
    u.mobility.hexes_moved = u.mobility.hexes_moved.saturating_add(1);
    if h < -to.depth || to.foliage.is_some_and(|trees| h <= trees) {
        let side = match (u.pose.facing + 6 - direction) % 6 {
            0 => 1,
            1 | 2 => 3,
            3 => 4,
            _ => 2,
        };
        return Ok(Some(Failure::Slip {
            hexes: u.mobility.hexes_moved,
            side,
        }));
    }
    u.pose.elevation = h;
    if let Body::Vtol(_, f) = &mut u.body {
        f.airborne = h > 0;
    }
    Ok(None)
}

/// Apply movement hits after resolving the immediate crash/landing event.
/// Live sheets can additionally include weather and cargo adjustments.
pub fn apply_pending(u: &mut OtherUnit) -> Result<(), &'static str> {
    let Body::Vtol(v, f) = &mut u.body else {
        return Err("not VTOL");
    };
    if f.pending_crash {
        return Err("unresolved crash");
    }
    v.motive.immobilised |= v.motive.pending_immobilisation;
    v.motive.pending_immobilisation = false;
    u.mobility.current_mp =
        if v.engine_hit || v.motive.immobilised || f.rotor.destroyed || f.rotor.pending_destruction
        {
            0
        } else {
            u.mobility.base_mp.saturating_sub(v.motive.mp_loss)
        };
    if u.doomed || v.crew.dead {
        u.alive = false;
        f.airborne = false;
    }
    Ok(())
}

/// CoreRulesCharts.getFacingForFall. Supply the d6 rather than a TW rotation.
pub fn fall_rotation(die: u8) -> u8 {
    if die == 1 {
        3
    } else {
        0
    }
}

/// A fall rounds tons/10 before multiplying. A sideslip rounds up afterwards.
pub fn fall_damage(kg: u32, levels: u16, gravity: f32) -> u32 {
    (((kg + 5000) / 10000 * (u32::from(levels) + 1)) as f32 * gravity).round() as u32
}
pub fn slip_damage(kg: u32, hexes: u16) -> u32 {
    (u64::from(kg) * u64::from(hexes)).div_ceil(10000) as u32
}
pub struct Site {
    pub minimum: i16,
    pub landing_allowed: bool,
    /// Tank.canLandIn at the final (possibly displaced) crash position.
    /// Independent of the forced landing roll, e.g. a paved road through woods.
    pub slip_can_land: bool,
    /// True for open water or broken ice, after the ice roll.
    pub water: bool,
    pub gravity: f32,
    pub fusion: bool,
    pub power: Power,
    pub effective: bool,
}
#[derive(Clone, Copy)]
pub enum Failure {
    Slip { hexes: u16, side: u8 },
    Hit(FollowUp),
}
#[derive(Default)]
pub struct Crash {
    pub damage: u32,
    pub exploded: bool,
    pub groups: Vec<Outcome>,
}
/// Resolve the target lane's follow-ups on a non-urban hex. Caller supplies
/// the skill roll and Core facing die. Secondary ammo/passenger events
/// remain on the individual groups for the shared damage dispatcher.
pub fn resolve(
    u: &mut OtherUnit,
    why: Failure,
    site: &Site,
    roll: i32,
    facing_die: u8,
    rng: &mut Rng,
) -> Result<Crash, &'static str> {
    let skill = piloting(u).ok_or("no pilot")?;
    let Body::Vtol(v, f) = &mut u.body else {
        return Err("not VTOL");
    };
    let mut out = Crash::default();
    let h = &mut u.pose.elevation;
    let (side, reroll) = match why {
        Failure::Slip { hexes, side } if (1..=4).contains(&side) => {
            f.crashed_this_turn = true;
            out.damage = slip_damage(u.mass_kg, hexes);
            (side, false)
        }
        Failure::Hit(reason) => {
            let skip = match reason {
                FollowUp::PilotCheck => {
                    if roll >= skill {
                        return Ok(out);
                    }
                    if *h > site.minimum {
                        *h -= 1;
                    }
                    if *h > site.minimum {
                        return Ok(out);
                    }
                    false
                }
                FollowUp::ForcedLanding => {
                    if site.landing_allowed && roll >= skill + 4 {
                        *h = 0;
                        f.airborne = false;
                        f.pending_crash = false;
                        return Ok(out);
                    }
                    true
                }
                FollowUp::Crash => f.pending_crash,
                _ => return Err("not a flight event"),
            };
            if *h <= 0 {
                f.airborne = false;
                f.pending_crash = false;
                return Ok(out);
            }
            out.damage = fall_damage(u.mass_kg, *h as u16, site.gravity);
            let rotation = fall_rotation(facing_die);
            u.pose.facing = (u.pose.facing + rotation) % 6;
            let side = if rotation == 3 { 4 } else { 1 };
            if site.water {
                u.doomed = true;
            }
            (side, skip)
        }
        _ => return Err("invalid impact"),
    };
    *h = 0;
    f.airborne = false;
    f.pending_crash = false;
    let internal = |v: &Vehicle| {
        [
            v.front.internal,
            v.right.internal,
            v.left.internal,
            v.rear.internal,
        ]
    };
    let before = internal(v);
    let mut left = out.damage;
    while left > 0 && !u.doomed {
        let g = Group {
            side,
            points: left.min(5),
            physical: true,
            armored_motive: false,
            power: site.power,
            cargo: false,
            effective: site.effective,
        };
        out.groups
            .push(other_targets::resolve::vehicle_group(u, &g, rng, reroll)?);
        left -= g.points;
    }
    if !site.fusion && before != internal(u.body.vehicle().unwrap()) {
        out.exploded = true;
        u.doomed = true;
    }
    // AirborneVehicleCrashHandler.resolveSideslipCrashAftermath, TW p.68.
    if matches!(why, Failure::Slip { .. }) && !site.slip_can_land {
        u.doomed = true;
    }
    Ok(out)
}
