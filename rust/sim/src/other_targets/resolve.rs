//! Normal full-sheet hits and return attacks. Keep consequences needing a board/crew decision explicit.
use super::{damage, grade, movement_damage, section_mut, suit, vehicle_hit};
use crate::{combat, hex::Board, los::Arc, mech::*, rng::Rng, unit::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Critical {
    Driver,
    Commander,
    Stun,
    Crew,
    Sensor,
    Stabiliser,
    JamWeapon,
    Weapon,
    Ammo,
    Engine,
    Fuel,
    JamTurret,
    LockTurret,
    Turret,
    Pilot,
    Copilot,
    Rotor,
    FlightStabiliser,
    LostRotor,
    Cargo,
}
#[derive(Clone, Copy, Debug)]
pub enum Power {
    NoEngine,
    FusionOrFission,
    CombustionOrFuelCell,
    Other,
}

/// Tank.getCriticalEffect and VTOL.getCriticalEffect. Fall through unavailable effects,
/// then wrap once, e.g. a weaponless side can still stun the crew.
pub fn critical(
    u: &OtherUnit,
    loc: Location,
    roll: u8,
    power: Power,
    cargo: bool,
) -> Option<Critical> {
    use Critical::*;
    if roll < 6 {
        return None;
    }
    let v = u.body.vehicle()?;
    let air = matches!(u.body, Body::Vtol(..));
    let section = u.body.section(loc)?;
    let table = match loc {
        Location::Front if air => [Copilot, JamWeapon, Stabiliser, Sensor, Pilot, Weapon, Crew],
        Location::Front => [
            Driver, JamWeapon, Stabiliser, Sensor, Commander, Weapon, Crew,
        ],
        Location::Turret | Location::Turret2 => [
            Stabiliser, JamTurret, JamWeapon, LockTurret, Weapon, Ammo, Turret,
        ],
        Location::Rotor if air => [
            Rotor,
            Rotor,
            Rotor,
            FlightStabiliser,
            FlightStabiliser,
            LostRotor,
            LostRotor,
        ],
        Location::Rear if air => [Cargo, JamWeapon, Stabiliser, Weapon, Sensor, Engine, Fuel],
        Location::Rear => [JamWeapon, Cargo, Stabiliser, Weapon, Engine, Ammo, Fuel],
        Location::Left | Location::Right if air => {
            [JamWeapon, Cargo, Stabiliser, Weapon, Engine, Ammo, Fuel]
        }
        Location::Left | Location::Right => {
            [Cargo, JamWeapon, Stun, Stabiliser, Weapon, Engine, Fuel]
        }
        _ => return None,
    };
    let lock = if loc == Location::Turret {
        &v.turret
    } else {
        &v.turret2
    };
    let c = &v.crew;
    for &effect in table
        .iter()
        .skip((roll.min(12) - 6) as usize)
        .chain(table.iter())
    {
        match effect {
            Driver | Commander | Crew | Stun if c.dead => continue,
            Driver if c.driver_hit => return Some(if c.commander_hit { Crew } else { Stun }),
            Commander if c.commander_hit => return Some(if c.driver_hit { Crew } else { Stun }),
            Stun if c.driver_hit && c.commander_hit => return Some(Crew),
            Pilot if c.commander_hit => return Some(Crew),
            Copilot if c.driver_hit => return Some(Crew),
            Sensor if v.sensor_hits >= 4 => continue,
            Cargo if !cargo => continue,
            Stabiliser
                if !(air && loc == Location::Turret)
                    && (section.stabiliser_hit || !u.mounts.iter().any(|w| w.location == loc)) =>
            {
                continue
            }
            JamWeapon | Weapon
                if !u.mounts.iter().any(|w| {
                    w.location == loc
                        && !w.state.destroyed
                        && !w.state.pending_destruction
                        && (effect == Weapon || !w.state.jammed)
                }) =>
            {
                continue
            }
            Ammo if !u
                .bins
                .iter()
                .any(|b| !b.built_in && !b.state.destroyed && !b.state.pending_destruction) =>
            {
                continue
            }
            Engine if v.engine_hit => continue,
            Engine if matches!(power, Power::NoEngine) => return None,
            Fuel => match power {
                Power::NoEngine => return None,
                Power::FusionOrFission if !v.engine_hit => return Some(Engine),
                Power::FusionOrFission => continue,
                Power::Other if !air => continue,
                _ => return Some(Fuel),
            },
            JamTurret | LockTurret if !air && lock.as_ref()?.locked => continue,
            Rotor if v.motive.immobilised => continue,
            FlightStabiliser if section.stabiliser_hit => continue,
            _ => return Some(effect),
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowUp {
    ForcedLanding,
    Crash,
    PilotCheck,
    AmmoExplosion,
    PassengerHit,
    HoverSinkCheck,
}

fn rotor_loss(v: &mut Vehicle, f: &Flight, mp: u16, next: &mut Vec<FollowUp>) {
    if f.rotor.destroyed || f.rotor.pending_destruction {
        return;
    }
    v.motive.mp_loss = v.motive.mp_loss.saturating_add(1);
    if v.motive.mp_loss >= mp {
        v.motive.pending_immobilisation = true;
        if f.airborne {
            next.push(FollowUp::ForcedLanding)
        }
    }
}

pub fn apply_critical(
    u: &mut OtherUnit,
    loc: Location,
    effect: Critical,
    rng: &mut Rng,
    next: &mut Vec<FollowUp>,
) {
    use Critical::*;
    let air = matches!(&u.body,Body::Vtol(_,f) if f.airborne);
    let v = match &mut u.body {
        Body::Vtol(v, _) | Body::Ground(_, v) => v,
        _ => return,
    };
    match effect {
        Driver | Pilot => {
            v.crew.driver_hit = true;
            if effect == Pilot && air {
                next.push(FollowUp::PilotCheck)
            }
        }
        Commander | Copilot => v.crew.commander_hit = true,
        Stun => v.crew.stunned_turns = v.crew.stunned_turns.saturating_add(1).max(2),
        Crew => {
            v.crew.dead = true;
            u.doomed = true;
            if air {
                next.push(FollowUp::Crash)
            }
        }
        Fuel | Turret => u.doomed = true,
        Sensor => v.sensor_hits += 1,
        Stabiliser | FlightStabiliser => {
            if let Some(s) = section_mut(&mut u.body, loc) {
                s.stabiliser_hit = true
            }
        }
        JamTurret | LockTurret => {
            let t = if loc == Location::Turret {
                &mut v.turret
            } else {
                &mut v.turret2
            };
            if let Some(t) = t {
                // Tank.isTurretLocked includes temporary jams.
                t.locked = true;
                if effect == JamTurret {
                    t.jammed = true;
                }
            }
        }
        Weapon | JamWeapon => {
            let mut choices: Vec<_> = u
                .mounts
                .iter_mut()
                .filter(|w| {
                    w.location == loc
                        && !w.state.destroyed
                        && !w.state.pending_destruction
                        && (effect == Weapon || !w.state.jammed)
                })
                .collect();
            let n = choices.len();
            if n > 0 {
                let state = &mut choices[rng.gen_range(n)].state;
                if effect == Weapon {
                    state.pending_destruction = true
                } else {
                    state.jammed = true
                }
            }
        }
        Engine => {
            v.engine_hit = true;
            v.motive.pending_immobilisation = true;
            if air {
                next.push(FollowUp::ForcedLanding)
            }
        }
        Ammo => next.push(FollowUp::AmmoExplosion),
        Cargo => next.push(FollowUp::PassengerHit),
        Rotor => {
            if let Body::Vtol(v, f) = &mut u.body {
                rotor_loss(v, f, u.mobility.base_mp, next)
            }
        }
        LostRotor => {
            v.motive.pending_immobilisation = true;
            if let Body::Vtol(_, f) = &mut u.body {
                f.pending_crash = air;
                if air {
                    next.push(FollowUp::Crash)
                }
            }
        }
    }
}

pub struct Group {
    pub side: u8,
    pub points: u32,
    pub physical: bool,
    pub armored_motive: bool,
    pub power: Power,
    pub cargo: bool,
    pub effective: bool,
}
#[derive(Default, Debug)]
pub struct Outcome {
    pub location: Option<Location>,
    pub points: u32,
    pub criticals: Vec<Critical>,
    pub follow_up: Vec<FollowUp>,
}

/// Resolve one ordinary cluster after special ammunition, cover and armour adjustments.
/// A new call and location are required for each group. Infantry uses losses() instead.
pub fn group(u: &mut OtherUnit, g: &Group, rng: &mut Rng) -> Result<Outcome, &'static str> {
    vehicle_group(u, g, rng, false)
}

pub(crate) fn vehicle_group(u: &mut OtherUnit, g: &Group, rng: &mut Rng, reroll_rotor: bool) -> Result<Outcome, &'static str> {
    let mut out = Outcome::default();
    if u.doomed || !u.alive || g.points == 0 {
        return Ok(out);
    }
    if let Body::BattleArmor(s) = &u.body {
        if !(1..=6).any(|i| suit(s, i).is_some()) {
            return Err("no live suits");
        }
        let n = loop {
            if let Some(n) = suit(s, rng.d6()) {
                break n;
            }
        };
        let loc = Location::Suit(n);
        out.location = Some(loc);
        out.points = damage(&mut u.body, loc, g.points, g.physical).ok_or("dead suit")?;
        if let Body::BattleArmor(s) = &u.body {
            u.doomed = !(1..=6).any(|i| suit(s, i).is_some());
        }
        return Ok(out);
    }
    let v = u.body.vehicle().ok_or("not a vehicle")?;
    if v.hull_down || !(1..=4).contains(&g.side) {
        return Err("need hull entry direction or normal side");
    }
    let turrets = v.turret.is_some() as u8 + v.turret2.is_some() as u8;
    let roll = loop {
        let n = rng.roll_2d6();
        if !reroll_rotor || vehicle_hit(true, turrets, g.side, n, 1, g.effective).index != 5 {
            break n;
        }
    };
    let die = if turrets == 2 && roll >= 10 {
        rng.d6()
    } else {
        1
    };
    let hit = vehicle_hit(
        matches!(u.body, Body::Vtol(..)),
        turrets,
        g.side,
        roll,
        die,
        g.effective,
    );
    apply_vehicle_hit(u, g, hit, rng)
}

/// Apply the host's location roll to the current sheet. Sideslip pricing
/// integrates location rolls; ordinary combat draws them above.
pub(crate) fn apply_vehicle_hit(u: &mut OtherUnit, g: &Group, hit: super::Impact, rng: &mut Rng)
    -> Result<Outcome, &'static str>
{
    let mut out = Outcome::default();
    let loc = u.body.location(hit.index).ok_or("invalid face")?;
    let before = u.body.section(loc).ok_or("invalid sheet")?.internal;
    out.location = Some(loc);
    out.points = damage(&mut u.body, loc, g.points, g.physical).ok_or("invalid location")?;
    let after = u.body.section(loc).unwrap().internal;
    if after == 0 {
        u.doomed = true;
        return Ok(out);
    }
    if hit.motive {
        match &mut u.body {
            Body::Ground(d, v) => {
                let level = grade(
                    *d,
                    hit.modifier,
                    g.effective,
                    false,
                    g.armored_motive,
                    rng.roll_2d6(),
                );
                movement_damage(&mut v.motive, u.mobility.base_mp, level);
                if *d == Drive::Hover && v.motive.mp_loss >= u.mobility.base_mp {
                    out.follow_up.push(FollowUp::HoverSinkCheck)
                }
            }
            Body::Vtol(v, f) => rotor_loss(v, f, u.mobility.base_mp, &mut out.follow_up),
            _ => unreachable!(),
        }
    }
    for _ in 0..(hit.critical as u8 + (before > after) as u8) {
        if let Some(c) = critical(u, loc, rng.roll_2d6(), g.power, g.cargo) {
            apply_critical(u, loc, c, rng, &mut out.follow_up);
            out.criticals.push(c);
            if u.doomed {
                break;
            }
        }
    }
    Ok(out)
}

/// CoreRulesPhysical.getChargeDamage and getChargeDamageTakenBy, Core p. 78.
/// Use the server's earned target movement modifier, excluding jump/air bonuses.
pub fn charge(kg: u32, target_kg: u32, tmm: u8, wet: bool) -> (u32, u32) {
    let d = if wet { 10000 } else { 5000 };
    (
        (kg * (u32::from(tmm) + 1)).div_ceil(d),
        target_kg.div_ceil(d * 2),
    )
}

/// Apply declared hits from a generic attacker. Per-group location rolls, no synthetic Mek shooter.
pub fn incoming(board: &Board, m: &mut Mech, arc: Arc, groups: &[u32], cover: bool, rng: &mut Rng) {
    for &points in groups {
        if !m.alive {
            break;
        }
        let (loc, rear, tac) = combat::roll_hit_location(arc, rng);
        combat::apply_damage(board, m, loc, rear, points, tac, cover, false, rng);
    }
}

pub fn leg_attack(board: &Board, m: &mut Mech, arc: Arc, bonus: u32, crit_mod: i32, rng: &mut Rng) {
    let mut loc = combat::roll_kick_location(arc, rng);
    if m.internal[loc] == 0 {
        loc = if loc == LOC_RL { LOC_LL } else { LOC_RL };
    }
    combat::apply_damage(board, m, loc, false, 4 + bonus, false, false, false, rng);
    combat::roll_critical_check_mod(board, m, loc, crit_mod, false, rng);
}

pub fn swarm_damage(board: &Board, m: &mut Mech, points: u32, rng: &mut Rng) {
    let (loc, rear) = match rng.roll_2d6() {
        2 | 12 => (LOC_HD, false),
        3 | 11 => (LOC_CT, true),
        4 => (LOC_RT, true),
        5 => (LOC_RT, false),
        6 => (LOC_RA, false),
        7 => (LOC_CT, false),
        8 => (LOC_LA, false),
        9 => (LOC_LT, false),
        _ => (LOC_LT, true),
    };
    if points > 0 {
        combat::apply_damage(board, m, loc, rear, points, false, false, false, rng);
    }
    combat::roll_critical_check(board, m, loc, false, rng);
}
