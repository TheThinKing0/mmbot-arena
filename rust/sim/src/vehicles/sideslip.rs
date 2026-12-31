//! Side-slip consequences from the public MovePath, priced in the same units
//! as the existing vehicle playout. The kit sends these only on affected paths.
use crate::unit::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Risk {
    pub interrupted: f64,
    pub lost: f64,
    immobile: f64,
    damage: f64,
    struck: f64,
}

impl Risk {
    /// Each check gives failing ways out of 36, conditional loss and immobilisation
    /// in millionths and expected damage in thousandths. The categories do not
    /// count any damage or mobility loss twice on a removed vehicle.
    pub fn parse(row: &str) -> Result<Self, &'static str> {
        Self::read(row, |_| Err("strike on legacy sideslip row"))
    }

    fn read(row: &str, mut price: impl FnMut(&str) -> Result<f64, &'static str>) -> Result<Self, &'static str> {
        let mut risk = Risk::default();
        let mut reach = 1.;
        for (i, check) in row.split(';').enumerate() {
            if i >= 255 { return Err("too many sideslip checks"); }
            let mut groups = check.split('/');
            let mut fields = groups.next().unwrap().split(':');
            let mut next = || fields.next().and_then(|n| n.parse::<u32>().ok()).ok_or("sideslip field");
            let (ways, lost, immobile, damage) = (next()?, next()?, next()?, next()?);
            if fields.next().is_some() || !(1..=36).contains(&ways) || lost > 1_000_000
                || immobile > 1_000_001 - lost || damage > 100_000_000 {
                return Err("invalid sideslip distribution");
            }
            let p = f64::from(crate::fall_risk::first_failure(&mut reach, ways as f32 / 36.));
            for group in groups {
                risk.struck += p * price(group)?;
            }
            risk.interrupted += p;
            risk.lost += p * f64::from(lost) / 1_000_000.;
            risk.immobile += p * f64::from(immobile) / 1_000_000.;
            risk.damage += p * f64::from(damage) / 1000.;
        }
        Ok(risk)
    }

    pub fn loss(self, unit: &OtherUnit, value: f64) -> f64 {
        (self.lost * value + self.immobile * mobility(unit) + health(self.damage) + self.struck).min(value)
    }
}

/// Ordered checks are independent of menu order. The actor, damage packet and
/// all damage-table inputs are constant within one request.
#[derive(Default)]
pub struct PriceCache(std::collections::HashMap<(i32, Strike), f64>);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Strike {
    side: u8,    // Tank face 1..4, or 0 for a fall
    kind: u8,    // terrain, building, vehicle, crash, fall
    points: u16,
    before: u16, // ordinary building charge immediately before a VTOL crash
    stopped: u32,
    flags: u8,   // fusion, armoured motive, effective vehicles, open water
}

impl PriceCache {
    pub fn enabled() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| std::env::var("BOT_SIDESLIP").as_deref() == Ok("1"))
    }

    pub fn read(&mut self, row: &str, u: &OtherUnit, guns: impl Iterator<Item = (u32, f64)> + Clone)
        -> Result<Risk, &'static str>
    {
        if let Some(old) = row.strip_prefix("S3=") { return Risk::parse(old); }
        let row = row.strip_prefix("S4=").ok_or("unknown sideslip version")?;
        Risk::read(row, |raw| {
            let mut f = raw.split(',');
            let mut next = || f.next().and_then(|v| v.parse::<u32>().ok()).ok_or("sideslip strike field");
            let (mass, side, kind, points, before, stopped, flags) =
                (next()?, next()?, next()?, next()?, next()?, next()?, next()?);
            if f.next().is_some() || mass == 0 || mass > 1_000_000 || side > 4 || (side == 0) != (kind == 4)
                || kind > 4 || points == 0 || points > 4096 || before > 4096 || before > 0 && kind != 3
                || stopped > 1_000_000 || flags > 15 || kind == 3 && !matches!(u.body, Body::Vtol(..)) {
                return Err("invalid sideslip strike");
            }
            let strike = Strike { side: side as u8, kind: kind as u8, points: points as u16,
                before: before as u16, stopped, flags: flags as u8 };
            let loss = self.0.entry((u.id.0, strike)).or_insert_with(|| {
                let guns = guns.clone().collect::<Vec<_>>();
                strike.expected(u, &guns)
            });
            Ok(*loss * f64::from(mass) / 1_000_000.)
        })
    }
}

impl Strike {
    fn expected(self, unit: &OtherUnit, guns: &[(u32, f64)]) -> f64 {
        if self.side == 0 {
            // CoreRulesCharts.getFacingForFall: one side for the whole fall.
            return (5. * self.on_face(unit, guns, 1) + self.on_face(unit, guns, 4)) / 6.;
        }
        self.on_face(unit, guns, self.side)
    }

    fn on_face(self, unit: &OtherUnit, guns: &[(u32, f64)], side: u8) -> f64 {
        use crate::{other_targets::{vehicle_hit, resolve::{self, Group, Power}}, rng::Rng};
        let Some(v) = unit.body.vehicle() else { return 0. };
        let air = matches!(unit.body, Body::Vtol(..));
        let turrets = u8::from(v.turret.is_some()) + u8::from(v.turret2.is_some());
        let effective = self.flags & 4 != 0;
        let original = value(unit, guns.iter().copied());
        let disabled = f64::from(self.stopped) / 1_000_000.;
        let before_motion = mobility(unit);
        let mut total = 0.;
        // Integrate the first two location rolls over all 2d6 outcomes. The
        // other rolls use a local stream shared by equal impacts, never game
        // dice, a seat's policy, or the position of an offer in the menu.
        let split = self.before > 0 || self.kind != 1 && self.points > 5;
        let mut rng = Rng::new(0x53494445);
        let ways = |r: u8| f64::from(6 - r.abs_diff(7));
        for first in 2..=12 {
            let dice = if turrets == 2 && first >= 10 { 6 } else { 1 };
            for die in 1..=dice {
                for second in 2..=if split { 12 } else { 2 } {
                    let mut u = unit.clone();
                    let mut n = 0;
                    let mut left = u32::from(self.points);
                    let mut lead = u32::from(self.before);
                    while !u.doomed && (lead > 0 || left > 0) {
                        let building = lead > 0;
                        let points = if building { std::mem::take(&mut lead) } else {
                            let part = if self.kind == 1 { left } else { left.min(5) };
                            left -= part;
                            part
                        };
                        let group = Group {
                            side, points, physical: !building && matches!(self.kind, 2 | 3),
                            armored_motive: self.flags & 2 != 0, effective, cargo: false,
                            power: if self.flags & 1 != 0 { Power::FusionOrFission } else { Power::CombustionOrFuelCell },
                        };
                        let roll = match n { 0 => first, 1 => second, _ => rng.roll_2d6() };
                        let turret = if n == 0 { die } else if turrets == 2 && roll >= 10 { rng.d6() } else { 1 };
                        let hit = vehicle_hit(air, turrets, side, roll, turret, effective);
                        let internal = u.body.location(hit.index).and_then(|l| u.body.section(l)).map_or(0, |s| s.internal);
                        if internal == 0 || resolve::apply_vehicle_hit(&mut u, &group, hit, &mut rng).is_err() {
                            u.doomed = true;
                        }
                        // AirborneVehicleCrashHandler: a non-fusion aircraft
                        // explodes if a crash group penetrates a hull location.
                        if self.kind == 3 && !building && self.flags & 1 == 0 && hit.index <= 4
                            && u.body.location(hit.index).and_then(|l| u.body.section(l)).is_some_and(|s| s.internal < internal) {
                            u.doomed = true;
                        }
                        n += 1;
                    }
                    let after = u.body.vehicle().unwrap();
                    let motive = &after.motive;
                    u.mobility.current_mp = if motive.pending_immobilisation || motive.immobilised || after.engine_hit { 0 }
                        else { unit.mobility.current_mp.saturating_sub(motive.mp_loss.saturating_sub(v.motive.mp_loss)) };
                    if self.flags & 8 != 0 && matches!(u.body, Body::Ground(Drive::Hover,..)) && u.mobility.current_mp == 0 {
                        u.doomed = true;
                    }
                    let remaining = value(&u, guns.iter().copied());
                    // The collision/woods check already paid for the movement
                    // lost on its stopped branch. A wreck cannot lose it twice.
                    let motion = if u.doomed { 0. } else { mobility(&u) };
                    let damage = original - remaining - disabled * (before_motion - motion);
                    total += damage.max(0.) * ways(first) / (36. * f64::from(dice))
                        * if split { ways(second) / 36. } else { 1. };
                }
            }
        }
        total
    }
}


fn health(points: f64) -> f64 { points * 0.24 }

fn mobility(u: &OtherUnit) -> f64 {
    let v = u.body.vehicle().unwrap();
    if v.engine_hit || v.motive.immobilised { 0. } else { f64::from(u.mobility.current_mp) * 1.5 }
}

/// The existing mixed playout price, shared with local and flight menus.
/// Remaining armour and internals count, not the design's initial strength.
pub fn value(u: &OtherUnit, guns: impl Iterator<Item = (u32, f64)>) -> f64 {
    if !u.alive || u.doomed { return 0.; }
    let v = u.body.vehicle().unwrap();
    let hp = (1..=6).filter_map(|n| u.body.location(n)).filter_map(|l| u.body.section(l))
        .map(|s| f64::from(s.armor) + f64::from(s.internal)).sum();
    let mut value = health(hp) + f64::from(u.mass_kg) / 3000.;
    value += mobility(u);
    value -= f64::from(v.motive.check_modifier) * 0.6 + f64::from(v.crew.stunned_turns.min(2)) * 2.5;
    for r in [&v.turret, &v.turret2].into_iter().flatten() {
        if r.locked || r.jammed { value -= 3.5; }
    }
    for (key, damage) in guns {
        if u.mounts.iter().any(|m| m.id.0 == key && !m.state.destroyed && !m.state.pending_destruction
            && !m.state.jammed && m.bin.map_or(true, |key| u.bins.iter().any(|bin|
                bin.id == key && bin.rounds > 0 && !bin.state.destroyed))) {
            value += damage;
        }
    }
    value.max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn struck_facing_and_grouping_change_the_price() {
        let raw = include_str!("../../../tests/fixtures/hover.menu");
        let frames = raw.split_once('\n').unwrap().1.split_once("\nBOARD\n").unwrap().0;
        let mut u = crate::other_targets::wire::read(frames, &[]).unwrap().others.remove(0);
        let Body::Ground(ref mut drive, ref mut v) = u.body else { panic!() };
        *drive = Drive::Hover;
        v.left.armor = 0;
        v.left.internal = 1;
        let guns = [(0, 5.), (1, 3.)];
        let worth = value(&u, guns.into_iter());
        let mut cache = PriceCache::default();
        let mut loss = |side,kind,points| {
            let row = format!("S4=36:0:0:0/1000000,{side},{kind},{points},0,0,1");
            cache.read(&row,&u,guns.into_iter()).unwrap().loss(&u,worth)
        };
        assert!(loss(3,0,3) > loss(2,0,3));
        assert!(loss(3,2,3) > loss(2,2,3));
        assert!(loss(3,0,10) > loss(3,1,10));
        assert!((loss(0,4,9) - (5.*loss(1,0,9)+loss(4,0,9))/6.).abs()<1e-7);
        assert_eq!(cache.read("S3=36:0:0:5000",&u,guns.into_iter()).unwrap().loss(&u,worth),1.2);
        assert_eq!(cache.read("S4=36:1000000:0:0",&u,guns.into_iter()).unwrap().loss(&u,worth),worth);
        for bad in ["S4=6:0:0:0/1,7,0,2,0,0,0", "S4=6:0:0:0/1,1,1,0,0,0,0",
                    "S4=6:0:0:0/1,1,1,2,1,0,0", "S3=6:0:0:0/1,1,0,2,0,0,0"] {
            assert!(cache.read(bad,&u,guns.into_iter()).is_err());
        }
    }

    #[test]
    fn a_second_slip_requires_a_success_on_the_first() {
        let r = Risk::parse("6:500000:0:0;6:1000000:0:0").unwrap();
        assert!((r.interrupted - 11./36.).abs() < 1e-6);
        assert!((r.lost - (3./36. + 5./36.)).abs() < 1e-6);
        assert_eq!(Risk::parse("36:1000000:0:0;10:0:0:7000").unwrap().damage, 0.);
        for bad in ["", "37:1:0:0", "6:1000000:1000000:0", "6:0:0:-1", "6:0:0:0:1"] {
            assert!(Risk::parse(bad).is_err());
        }
    }
}
