//! Ground actor orders, version 1. The kit builds a legal menu with MovePath and
//! WeaponAttackAction. The native worker chooses the actor and order together.
//! Never reconstruct a Mek to evaluate a vehicle. Distances and to-hit are public.
use super::rules::*;
use super::sideslip;
#[path = "flight_plan.rs"]
mod flight_plan;
use crate::{hex::Coord, other_targets, unit::*};
use std::str::FromStr;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Debug)]
struct Opponent {
    id: i32,
    at: Coord,
    kg: u32,
    hp: f64,
    gun: i32,
    range: i32,
    power: f64,
    tmm: i32,
    threat: Option<flight_plan::Threat>,
}

pub(super) fn chance(tn: i32) -> f64 {
    const WAYS: [u8; 13] = [36, 36, 36, 35, 33, 30, 26, 21, 15, 10, 6, 3, 1];
    WAYS.get(tn.max(0) as usize).copied().unwrap_or(0) as f64 / 36.
}
fn range_mod(distance: i32, long: i32) -> i32 {
    if distance > long {
        99
    } else if distance * 3 > long * 2 {
        4
    } else if distance * 3 > long {
        2
    } else {
        0
    }
}
fn number<T: FromStr>(s: &str) -> Result<T> {
    s.parse().map_err(|_| "invalid vehicle number")
}
fn bounded(s: &str, max: i32) -> Result<i32> {
    let n = number(s)?;
    if (0..=max).contains(&n) {
        Ok(n)
    } else {
        Err("vehicle field out of range")
    }
}
fn coord(x: &str, y: &str) -> Result<Coord> {
    Ok(Coord::new(
        bounded(x, 16383)? as i16,
        bounded(y, 16383)? as i16,
    ))
}

#[derive(Debug)]
struct Gun {
    sponson: bool,
    bands: Option<flight_plan::Bands>,
    id: EquipmentId,
    range: i32,
    damage: f64,
}
fn ready(s: &EquipmentState) -> bool {
    !s.disabled && !s.destroyed && !s.jammed
}
fn loaded(u: &OtherUnit, m: &Mount) -> bool {
    !m.spent
        && !m.fired
        && ready(&m.state)
        && m.bin.map_or(true, |key| {
            u.bins
                .iter()
                .any(|b| b.id == key && ready(&b.state) && b.rounds > 0)
        })
}

/// Compare projected return fire against the facing presented to each enemy.
/// The exposure term uses the same motive table as actual hits, not a flat side bonus.
fn danger(drive: Drive, v: &Vehicle, side: u8, incoming: f64, effective: bool) -> f64 {
    let section = match side {
        1 => &v.front,
        2 => &v.right,
        3 => &v.left,
        _ => &v.rear,
    };
    let hp = f64::from(section.armor) + f64::from(section.internal);
    let mut risk = 0.;
    if !v.motive.immobilised {
        for roll in 2..=12 {
            let h = other_targets::vehicle_hit(
                false,
                u8::from(v.turret.is_some()) + u8::from(v.turret2.is_some()),
                side,
                roll,
                3,
                effective,
            );
            if h.motive {
                for r in 2..=12 {
                    let grade =
                        other_targets::grade(drive, h.modifier as i8, effective, false, false, r);
                    risk += f64::from((6 - roll.abs_diff(7)) * (6 - r.abs_diff(7)))
                        * f64::from(grade)
                        / 1296.;
                }
            }
        }
    }
    incoming * (1. + 0.45 * risk + 0.9 * (incoming / hp.max(1.)).min(1.))
}

struct Menu<'a> {
    state: &'a MixedState,
    enemies: Vec<Opponent>,
    guns: Vec<(EntityId, Gun)>,
    council: bool,
}
impl Menu<'_> {
    fn actor(&self, id: EntityId) -> Result<(&OtherUnit, &Vehicle)> {
        let u = self
            .state
            .others
            .iter()
            .find(|u| u.id == id && u.team == 0)
            .ok_or("missing ground actor")?;
        let v = u.body.vehicle().ok_or("wrong actor")?;
        if v.crew.dead || !u.alive || u.doomed {
            return Err("dead actor");
        }
        Ok((u, v))
    }
    fn opponent(&self, id: i32) -> Result<&Opponent> {
        self.enemies
            .iter()
            .find(|e| e.id == id)
            .ok_or("missing ground target")
    }
    fn slip_loss(&self, id: EntityId, risk: sideslip::Risk, opportunity: f64) -> Result<f64> {
        let (u, _) = self.actor(id)?;
        let value = sideslip::value(u, self.guns.iter().filter(|(a, _)| *a == id)
            .map(|(_, g)| (g.id.0, g.damage)));
        Ok(risk.loss(u, value) + risk.interrupted * opportunity.max(0.))
    }
    fn movement(&self, id: EntityId, f: &[&str], risk: Option<sideslip::Risk>) -> Result<f64> {
        let (u, v) = self.actor(id)?;
        let Body::Ground(d, _) = &u.body else {
            return Err("ground path for aircraft");
        };
        let d = *d;
        let &[x, y, face, mp, dist, modifier, cover, slips, charge, tn, path] = f else {
            return Err("bad movement order");
        };
        let at = coord(x, y)?;
        let facing = bounded(face, 5)? as u8;
        let dist = bounded(dist, 255)? as u16;
        let moved = bounded(modifier, 2)?;
        let mp = bounded(mp, 255)?;
        let cover = bounded(cover, 8)?;
        let slips = bounded(slips, 255)?;
        let charge: i32 = number(charge)?;
        let tn = bounded(tn, 12)?;
        if moved == 2 && v.crew.stunned_turns > 0
            || (mp > 0 && limits(v, u.mobility.current_mp, true).1 == 0)
        {
            return Err("unavailable movement");
        }
        let mut pos = u.pose.hex.ok_or("offboard")?;
        let mut angle = u.pose.facing;
        let mut reversed = false;
        let mut endpoint = u.pose;
        if path != "-" {
            for step in path.split(',') {
                let (kind, elev) = step.split_once(':').ok_or("invalid step")?;
                let elevation: i16 = number(elev)?;
                match kind {
                    "L" => angle = (angle + 5) % 6,
                    "R" => angle = (angle + 1) % 6,
                    "F" | "C" => pos = pos.neighbor(angle),
                    "H" => {},
                    "B" => {
                        reversed = true;
                        pos = pos.neighbor((angle + 3) % 6);
                    }
                    _ => return Err("unsupported vehicle step"),
                }
                if kind != "C" {
                    endpoint.hex = Some(pos);
                    endpoint.facing = angle;
                    endpoint.elevation = elevation;
                }
            }
        }
        if pos != at
            || angle != facing
            || (charge >= 0) != path.rsplit(',').next().unwrap().starts_with("C:")
        {
            return Err("inconsistent path");
        }
        let mode = match moved {
            0 => Travel::Stationary,
            1 => Travel::Cruise,
            _ => Travel::Flank,
        };
        let branch = super::round::move_to(u, endpoint, mode, mp as u16, dist)?;
        let v = branch.body.vehicle().unwrap();
        let mut outgoing = 0.0f64;
        let mut incoming = 0.;
        let mut closest = i32::MAX;
        for enemy in &self.enemies {
            let range = endpoint.hex.unwrap().distance(enemy.at);
            closest = closest.min(range);
            // A declared charge waits in the approach hex through firing.
            let side = presented_side(endpoint.hex.unwrap(), facing, enemy.at);
            let damage = enemy.power
                * chance(enemy.gun + range_mod(range, enemy.range) + tmm(dist) as i32 + cover);
            incoming += danger(
                d,
                v,
                side,
                damage,
                self.state.options.tacops_vehicle_effective,
            );
            if !can_fire(v) || charge >= 0 {
                continue;
            }
            let mut volley = 0.;
            for (_, gun) in self.guns.iter().filter(|(a, _)| *a == id) {
                let m = u
                    .mounts
                    .iter()
                    .find(|m| m.id == gun.id)
                    .ok_or("unknown gun")?;
                if !loaded(u, m) {
                    continue;
                }
                let turret = match m.location {
                    Location::Turret => v.turret.as_ref(),
                    Location::Turret2 => v.turret2.as_ref(),
                    _ => None,
                };
                let bears = if gun.sponson {
                    sponson(m.location, at, facing, enemy.at)
                } else if let Some(t) = turret {
                    !(t.locked || t.jammed) || in_arc(m.location, at, t.facing, enemy.at)
                } else {
                    in_arc(m.location, at, facing, enemy.at)
                };
                if bears {
                    let stab = u.body.section(m.location).is_some_and(|s| s.stabiliser_hit);
                    volley += gun.damage
                        * chance(
                            i32::from(u.gunnery)
                                + moved * (1 + i32::from(stab))
                                + enemy.tmm
                                + range_mod(range, gun.range),
                        );
                }
            }
            outgoing = outgoing.max(volley);
        }
        if charge >= 0 {
            let e = self.opponent(charge)?;
            let kind = if self.state.others.iter().any(|t| t.id.0 == charge) {
                UnitKind::Ground
            } else {
                UnitKind::Mek
            };
            if !can_charge(v, d, false, reversed, kind) || e.at != at {
                return Err("invalid charge");
            }
            let (hit, back) = impact(u.mass_kg, e.kg, dist, false);
            outgoing = chance(tn) * (f64::from(hit).min(e.hp) - f64::from(back));
        }
        let slip_loss = if let Some(risk) = risk {
            if d != Drive::Hover { return Err("sideslip for non-hover"); }
            self.slip_loss(id, risk, outgoing)?
        } else if slips > 0 {
            let skill =
                i32::from(u.piloting.ok_or("missing driver")?) + i32::from(v.motive.check_modifier)
                    + i32::from(v.crew.commander_hit) + 2 * i32::from(v.crew.driver_hit);
            (1. - chance(skill).powi(slips)) * (outgoing + 6.)
        } else {
            0.
        };
        Ok(outgoing
            - incoming * if self.council { 1.1 } else { 0.9 }
            - slip_loss
            - 0.18 * f64::from(closest)
            - 0.01 * f64::from(mp))
    }
    fn fire(&self, id: EntityId, f: &[&str]) -> Result<f64> {
        let (u, v) = self.actor(id)?;
        let &[target, primary, secondary, shots] = f else {
            return Err("bad fire order");
        };
        if shots == "-" && target == "-1" {
            return Ok(0.);
        }
        if !can_fire(v) {
            return Err("stunned shooter");
        }
        let e = self.opponent(number(target)?)?;
        let bearing = |s: &str| {
            if s == "-1" {
                Ok(None)
            } else {
                number(s).map(Some)
            }
        };
        let faces = [bearing(primary)?, bearing(secondary)?];
        let mut volley = Vec::new();
        let mut damage = 0.;
        let mut cost = 0.;

        for item in shots.split(',') {
            let fields: Vec<_> = item.split(':').collect();
            let &[gun, bin, rounds, tn, power] = fields.as_slice() else {
                return Err("bad shot");
            };
            let key = EquipmentId(number(gun)?);
            let amount = bounded(rounds, 1000)? as u32;
            let bin = if bin == "-" {
                None
            } else {
                Some(EquipmentId(number(bin)?))
            };
            volley.push(super::round::Shot {
                weapon: key,
                bin,
                rounds: amount,
            });
            damage += chance(bounded(tn, 12)?) * f64::from(bounded(power, 1000000)?) / 100.;
        }
        let after = super::round::fire(u, faces, &volley)?;
        for (before, after) in u.bins.iter().zip(&after.bins) {
            cost += 0.3 * f64::from(before.rounds - after.rounds) / f64::from(before.rounds.max(1));
        }
        Ok(damage.min(e.hp)
            * (1. + (damage / e.hp).min(1.) * if self.council { 0.35 } else { 0.2 })
            - cost)
    }
}

/// No implicit opt-in. Only the kit's versioned ground request reaches this code.
pub fn answer(raw: &str, policy: &str) -> Result<String> {
    let (head, rest) = raw.split_once('\n').ok_or("missing ground header")?;
    let fields: Vec<_> = head.split('\t').collect();
    let &["GROUND", "1", role, phase] = fields.as_slice() else {
        return Err("bad ground version");
    };
    if role != policy || !matches!(phase, "MOVE" | "FIRE") {
        return Err("wrong ground policy or phase");
    }
    let (sheets, orders) = rest.split_once("\nMENU\n").ok_or("missing ground menu")?;
    let state = other_targets::wire::read(sheets, &[])?;
    let mut menu = Menu {
        state: &state,
        enemies: vec![],
        guns: vec![],
        council: role == "council",
    };
    let mut best = None;
    let mut index = 0;
    let mut costs = sideslip::PriceCache::default();
    for line in orders
        .strip_suffix("END\n")
        .ok_or("incomplete vehicle menu")?
        .lines()
    {
        let fields: Vec<_> = line.split('\t').collect();
        match fields.as_slice() {
            ["O1", id, x, y, kg, hp, gun, range, power, tmm] if index == 0 => {
                let id = bounded(id, i32::MAX)?;
                if menu.enemies.iter().any(|e| e.id == id)
                    || state.others.iter().any(|a| a.id.0 == id && a.team == 0)
                {
                    return Err("invalid target id");
                }
                menu.enemies.push(Opponent {
                    id,
                    at: coord(x, y)?,
                    kg: bounded(kg, 500000)? as u32,
                    hp: f64::from(bounded(hp, 10000)?.max(1)),
                    gun: bounded(gun, 20)?,
                    range: bounded(range, 1000)?,
                    power: f64::from(bounded(power, 10000)?),
                    tmm: bounded(tmm, 12)?,
                    threat: None,
                });
            }
            ["AIR1", id, reach, moved, top, weapons] if phase == "MOVE" && index == 0 => {
                let id = number(id)?;
                let enemy = menu
                    .enemies
                    .iter_mut()
                    .find(|e| e.id == id && e.threat.is_none())
                    .ok_or("unknown or duplicate threat")?;
                enemy.threat = Some(flight_plan::Threat::read(reach, moved, top, weapons)?);
            }
            ["FG1", a, key, sponson, profile] if phase == "MOVE" && index == 0 => {
                let bands = flight_plan::Bands::read(profile)?;
                menu.guns.push((
                    EntityId(number(a)?),
                    Gun {
                        id: EquipmentId(number(key)?),
                        sponson: bounded(sponson, 1)? == 1,
                        range: bands.long,
                        damage: bands.power,
                        bands: Some(bands),
                    },
                ));
            }
            [tag @ ("G1" | "GS1"), a, key, range, power] if index == 0 => menu.guns.push((
                EntityId(number(a)?),
                Gun {
                    sponson: *tag == "GS1",
                    bands: None,
                    id: EquipmentId(number(key)?),
                    range: bounded(range, 1000)?,
                    damage: f64::from(bounded(power, 10000)?),
                },
            )),
            [tag, actor, rest @ ..] if !menu.enemies.is_empty() && index < 65536 => {
                let id = EntityId(number(actor)?);
                let (rest, risk) = match rest.split_last() {
                    Some((field, body)) if field.starts_with("S4=") && !sideslip::PriceCache::enabled() =>
                        (body, None),
                    Some((field, body)) if phase == "MOVE" && (field.starts_with("S3=") || field.starts_with("S4=")) => {
                        let (u, _) = menu.actor(id)?;
                        let guns = menu.guns.iter().filter(|(a, _)| *a == id).map(|(_, gun)| (gun.id.0, gun.damage));
                        (body, Some(costs.read(field, u, guns)?))
                    }
                    _ => (rest, None),
                };
                let value = match (*tag, phase) {
                    ("V1", "MOVE") => menu.flight(id, rest, risk)?,
                    ("M1", "MOVE") => menu.movement(id, rest, risk)?,
                    ("F1", "FIRE") => menu.fire(id, rest)?,
                    _ => return Err("wrong ground order"),
                };
                if best.is_none_or(|(s, _, _)| value > s) {
                    best = Some((value, index, id));
                }
                index += 1;
            }
            _ => return Err("unsupported ground menu"),
        }
    }
    let (_, i, id) = best.ok_or("empty ground menu")?;
    Ok(format!("GROUND\t1\t{}\t{}", id.0, i))
}
