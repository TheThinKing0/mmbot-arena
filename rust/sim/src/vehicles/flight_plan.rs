//! Evaluate flight endpoints without changing the ground policy.
use super::*;
use crate::vehicles::flight;

/// Public range brackets. A short-range gun never contributes the damage
/// of a longer companion at the latter's maximum reach.
#[derive(Debug)]
pub(super) struct Bands {
    minimum: i32,
    short: i32,
    medium: i32,
    pub(super) long: i32,
    pub(super) power: f64,
}

impl Bands {
    pub(super) fn read(raw: &str) -> Result<Self> {
        let fields: Vec<_> = raw.split(':').collect();
        let &[min, s, m, l, dmg] = fields.as_slice() else {
            return Err("flight gun profile");
        };
        let long = bounded(l, 1000)?;
        let medium = bounded(m, long)?;
        Ok(Self {
            minimum: bounded(min, 1000)?,
            short: bounded(s, medium)?,
            medium,
            long,
            power: f64::from(bounded(dmg, 10000)?),
        })
    }
    fn penalty(&self, r: i32) -> i32 {
        if r > self.long {
            return 99;
        }
        (self.minimum + 1 - r).max(0)
            + if r > self.medium {
                4
            } else if r > self.short {
                2
            } else {
                0
            }
    }
}

#[derive(Debug)]
pub(super) struct Threat {
    reach: i32,
    moved: i32,
    top: i32,
    guns: Vec<Bands>,
}
impl Threat {
    pub(super) fn read(reach: &str, moved: &str, top: &str, guns: &str) -> Result<Self> {
        let guns = if guns == "-" {
            vec![]
        } else {
            guns.split(',')
                .map(Bands::read)
                .collect::<Result<Vec<_>>>()?
        };
        if guns.len() > 1024 {
            return Err("too many threat guns");
        }
        Ok(Self {
            reach: bounded(reach, 255)?,
            moved: bounded(moved, 6)?,
            top: i32::from(number::<i16>(top)?),
            guns,
        })
    }
    fn incoming(&self, skill: i32, range: i32, terrain: i32, protection: i32) -> f64 {
        let fire = |range, extra| {
            self.guns
                .iter()
                .map(|w| w.power * chance(skill + extra + protection + w.penalty(range)))
                .sum::<f64>()
        };
        let now = fire(range, self.moved + terrain);
        if self.reach == 0 {
            return now;
        }
        // A contact still to move can clear an intervening hill, change
        // bearing or shorten the range. Discount the run for time spent
        // turning. Do not assume a particular opposing policy.
        let closing = (range - self.reach / 2).max(1);
        let cross = fire(closing, 2);
        let bearing = fire(range, 1);
        let opportunity = (self.reach as f64 / (self.reach + range.max(1)) as f64).min(0.85);
        now * (1. - opportunity) + opportunity * (0.6 * cross + 0.4 * bearing)
    }
}

impl Menu<'_> {
    pub(super) fn flight(&self, id: EntityId, fields: &[&str], drift: Option<sideslip::Risk>) -> Result<f64> {
        let &[x, y, face, mp, dist, speed, surface, path, los] = fields else {
            return Err("bad flight order");
        };
        let (u, _) = self.actor(id)?;
        let speed = bounded(speed, 2)?;
        let mp = bounded(mp, 255)? as u16;
        let dist = bounded(dist, 255)? as u16;
        let route = flight::route(u, number(surface)?, path, mp, dist, speed as u8)?;
        let end = &route.unit;
        let Body::Vtol(v, f) = &end.body else {
            return Err("missing rotor");
        };
        let at = coord(x, y)?;
        let facing = bounded(face, 5)? as u8;
        if end.pose.hex != Some(at) || end.pose.facing != facing {
            return Err("flight endpoint");
        }
        let mut lines = los.split(',');
        let mut best = 0f64;
        let mut risk = 0.;
        let mut nearest = i32::MAX;
        let mut follow = 0.0f64;
        let level: i16 = if path == "-" {
            number(surface)?
        } else {
            number(path.rsplit(':').next().ok_or("surface")?)?
        };
        let top = i32::from(level) + i32::from(end.pose.elevation);
        let protection = flight::modifier(dist, f.airborne, mp != 0) as i32;
        let rotor_hp = (u32::from(f.rotor.armor) + u32::from(f.rotor.internal)).max(1);
        let rotor_odds = if v.turret.is_some() {
            8. / 36.
        } else {
            11. / 36.
        };
        let height = end.pose.elevation.max(0) as u16;
        let fall = f64::from(flight::fall_damage(u.mass_kg, height, 1.));
        for e in &self.enemies {
            let terrain = bounded(lines.next().ok_or("missing flight LOS")?, 99)?;
            let range = at.distance(e.at);
            nearest = nearest.min(range);
            let side = presented_side(at, facing, e.at);
            let section = match side {
                1 => &v.front,
                2 => &v.right,
                3 => &v.left,
                _ => &v.rear,
            };
            let hull = f64::from(section.armor) + f64::from(section.internal);
            let incoming = if let Some(t) = &e.threat {
                t.incoming(e.gun, range, terrain, protection)
            } else {
                e.power * chance(e.gun + range_mod(range, e.range) + protection + terrain)
            };
            // Damage to the rotor also costs mobility. Model the extra risk of
            // losing the last MP or taking a long fall with a compromised rotor.
            risk += incoming
                * (1.
                    + (incoming / hull.max(1.)).min(1.)
                    + rotor_odds
                        * (1.
                            + fall / f64::from(rotor_hp)
                            + 4. / f64::from(u.mobility.current_mp.max(1))));
            // Landing sacrifices next turn's first MP and exposes the craft
            // to physical contact. Price reachable approaches even in cover.
            let reach = e.threat.as_ref().map_or(0, |t| t.reach);
            let vertical = e.threat.as_ref().map_or(i32::from(height), |t| top - t.top);
            let contact = if range <= 1 {
                1.
            } else if reach > 0 && range <= reach + 1 {
                0.5 * f64::from(reach + 2 - range) / f64::from(reach + 1)
            } else {
                0.
            };
            if vertical <= 1 && vertical >= -2 {
                risk += contact * 0.10 * f64::from(e.kg) / 1000. / (1. + f64::from(protection));
            }
            if !f.airborne {
                risk += 0.12 + 0.9 * contact + incoming * 0.12;
            }
            if !can_fire(v) || f.crashed_this_turn {
                continue;
            }
            let mut volley = 0.;
            for (_, gun) in self.guns.iter().filter(|(a, _)| *a == id) {
                let m = u
                    .mounts
                    .iter()
                    .find(|m| m.id == gun.id)
                    .ok_or("flight mount")?;
                if !loaded(u, m) {
                    continue;
                }
                let bears = if gun.sponson {
                    let angle =
                        (at.relative_angle_deg(facing, e.at).round() as i32).rem_euclid(360);
                    match m.location {
                        Location::Left => angle == 0 || angle >= 180,
                        Location::Right => angle <= 180,
                        _ => return Err("invalid sponson"),
                    }
                } else if m.location == Location::Turret {
                    v.turret.as_ref().is_some_and(|t| {
                        !(t.jammed || t.locked) || in_arc(m.location, at, t.facing, e.at)
                    })
                } else {
                    in_arc(m.location, at, facing, e.at)
                };
                if bears {
                    let stab = u.body.section(m.location).is_some_and(|s| s.stabiliser_hit);
                    let bracket = gun
                        .bands
                        .as_ref()
                        .map_or_else(|| range_mod(range, gun.range), |b| b.penalty(range));
                    let motion = if reach > 0 {
                        e.tmm.max(tmm((reach * 2 / 3) as u16) as i32)
                    } else {
                        e.tmm
                    };
                    let base =
                        i32::from(u.gunnery) + speed * (1 + i32::from(stab)) + motion + bracket;
                    let angle = at.relative_angle_deg(facing, e.at).rem_euclid(360.);
                    let central = if m.location == Location::Front && reach > 0 {
                        1. - 0.35 * (angle.min(360. - angle) / 60.).min(1.) * f64::from(reach)
                            / f64::from((range + reach).max(1))
                    } else {
                        1.
                    };
                    volley += gun.damage * chance(base + terrain) * central;
                    // Retaining a useful firing line is worth more than
                    // repeatedly hiding close to the nearest unit.
                    follow = follow.max(
                        gun.damage
                            * chance(i32::from(u.gunnery) + 1 + motion + bracket + terrain.min(2))
                            * central,
                    );
                }
            }
            best = best.max(volley.min(e.hp));
        }
        if lines.next().is_some() {
            return Err("extra flight LOS");
        }
        let slip = if let Some(p) = drift {
            self.slip_loss(id, p, best + 0.35 * follow)?
        } else {
            route.slip_risk * (best + f64::from(flight::slip_damage(u.mass_kg, dist)) + 2.)
        };
        Ok(best + 0.35 * follow
            - risk * if self.council { 0.94 } else { 0.82 }
            - slip
            - 0.02 * f64::from(nearest)
            - 0.01 * f64::from(mp))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flight_profiles() {
        let rifles = Threat::read("0", "0", "1", "0:3:6:9:5,3:6:12:18:5").unwrap();
        assert_eq!(rifles.incoming(4, 12, 0, 1), 5. * chance(7));
        assert_eq!(rifles.incoming(4, 6, 99, 1), 0.);
        let mobile = Threat::read("9", "0", "1", "0:3:6:9:5").unwrap();
        assert!(mobile.incoming(4, 6, 99, 1) > mobile.incoming(4, 6, 99, 5));
        assert_eq!(mobile.incoming(4, 20, 0, 1), 0.);
        let lrm = Bands::read("6:7:14:21:7").unwrap();
        assert!(lrm.penalty(2) > lrm.penalty(8));
        assert!(Bands::read("0:8:4:10:6").is_err());
    }
}
