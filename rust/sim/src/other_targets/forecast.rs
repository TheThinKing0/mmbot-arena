//! Generic one-turn threat model, independent of player or controller. The live server never
//! receives these orders. Forecast only straight, level open-ground advances and holds.
use super::resolve;
use crate::{
    hex::{Board, Coord, Hex},
    los::{self, Arc},
    mech::{cluster_hits, WeaponType},
    rng::Rng,
    unit::*,
};

#[derive(Clone, Copy, Debug)]
struct Gun {
    index: EquipmentId,
    weapon: WeaponType,
    location: Location,
    bin: Option<EquipmentId>,
    /// The bin holds inferno missiles: heat, no damage (Core p.192).
    fire: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Battery {
    guns: Vec<Gun>,
    // Unrecognised working guns still matter for exposure, but cannot produce a simulated packet.
    unknown: usize,
    pub(super) groups: Vec<GroupGun>,
    pub(super) leg: u32,
    pub(super) swarm: u32,
}

#[derive(Clone, Debug)]
pub(super) struct GroupGun {
    pub equipment: Option<EquipmentId>,
    pub points_milli: u32,
    pub range: Vec<i32>,
    pub count: u8,
}

impl Battery {
    pub fn from_sheet(unit: &OtherUnit) -> Self {
        let mut result = Self::default();
        if unit
            .body
            .vehicle()
            .is_some_and(|v| v.crew.stunned_turns > 0 || v.crew.dead)
        {
            return result;
        }
        for w in &unit.mounts {
            if w.spent
                || w.fired
                || w.state.destroyed
                || w.state.jammed
                || w.state.disabled
                || w.bin.is_some_and(|id| {
                    !unit.bins.iter().any(|b| {
                        b.id == id && b.rounds > 0 && !b.state.disabled && !b.state.destroyed
                    })
                })
                || matches!(
                    w.design.as_str(),
                    "SwarmMek" | "StopSwarm" | "LegAttack" | "SwarmWeapon" | "SwarmWeaponMek"
                )
            {
                continue;
            }
            if let Some((weapon, false)) = crate::mtf::weapon_of_line(&w.design, false)
                .filter(|_| unit.body.vehicle().is_some())
            {
                result.guns.push(Gun {
                    index: w.id,
                    weapon,
                    location: w.location,
                    bin: w.bin,
                    fire: w.bin.is_some_and(|id| {
                        unit.bins.iter().any(|b| b.id == id && b.design.to_ascii_lowercase().contains("inferno"))
                    }),
                });
            } else {
                result.unknown += 1
            }
        }
        result
    }
}

#[derive(Clone, Debug)]
pub struct Forecast {
    pub pose: Pose,
    pub distance: u16,
    pub expected: f32,
    shots: Vec<(Gun, i32)>,
    range: i32,
    grouped: Vec<(Option<EquipmentId>, u32, u8, i32)>,
}

pub(super) fn clear(hex: Hex) -> bool {
    hex.water == 0
        && hex.ice.is_none()
        && hex.woods == 0
        && hex.building_class == 0
        && !hex.rough
        && !hex.swamp
        && !hex.mud
        && !hex.snow
        && !hex.sand
        && !hex.pit
        && hex.magma == 0
        && hex.fire == 0
}

/// Compute.missilesHit has additional rack sizes for depleted platoons.
/// The five bands are 2-3, 4, 5-8, 9-10 and 11-12. Small racks use the simulator table.
pub fn troopers(count: u8, roll: u8) -> u8 {
    if count <= 10 || count == 40 {
        return cluster_hits(count, i32::from(roll));
    }
    const TABLE: [[u8; 4]; 20] = [
        [4, 5, 7, 9],
        [4, 5, 8, 10],
        [4, 5, 8, 11],
        [5, 6, 9, 11],
        [5, 6, 9, 12],
        [5, 7, 10, 13],
        [5, 7, 10, 14],
        [6, 8, 11, 14],
        [6, 8, 11, 15],
        [6, 9, 12, 16],
        [7, 9, 13, 17],
        [7, 9, 14, 18],
        [7, 10, 15, 19],
        [8, 10, 16, 20],
        [8, 10, 16, 21],
        [9, 11, 17, 21],
        [9, 11, 17, 22],
        [9, 11, 17, 23],
        [10, 12, 18, 23],
        [10, 12, 18, 24],
    ];
    if count > 30 {
        return troopers(30, roll) + troopers(count - 30, roll);
    }
    let band = match roll {
        2 | 3 => 0,
        4 => 1,
        5..=8 => 2,
        9 | 10 => 3,
        _ => return count,
    };
    TABLE[usize::from(count - 11)][band]
}
fn group_mean(count: u8) -> f32 {
    [1, 2, 3, 4, 5, 6, 5, 4, 3, 2, 1]
        .into_iter()
        .enumerate()
        .map(|(i, n)| n as f32 * f32::from(troopers(count, i as u8 + 2)))
        .sum::<f32>()
        / 36.
}

fn covers(u: &OtherUnit, gun: Gun, at: Coord, to: Coord) -> bool {
    let Some(v) = u.body.vehicle() else {
        return true;
    };
    let facing = u.pose.facing;
    let arc = los::relative_arc(at, facing, to);
    match gun.location {
        Location::Front => arc == Arc::Front,
        Location::Rear => arc == Arc::Rear,
        Location::Right => arc == Arc::Right,
        Location::Left => arc == Arc::Left,
        Location::Turret | Location::Turret2 => {
            let t = if gun.location == Location::Turret {
                &v.turret
            } else {
                &v.turret2
            };
            t.as_ref().is_some_and(|t| {
                !t.section.destroyed
                    && ((!t.locked && !t.jammed)
                        || los::relative_arc(at, t.facing, to) == Arc::Front)
            })
        }
        _ => false,
    }
}

pub(super) fn chance(tn: i32) -> f32 {
    [36, 35, 33, 30, 26, 21, 15, 10, 6, 3, 1, 0][(tn.clamp(2, 13) - 2) as usize] as f32 / 36.
}

/// Infantry and squads that jump farther than they walk.
pub fn leaps(unit: &OtherUnit) -> bool {
    matches!(unit.body, Body::Infantry(_) | Body::BattleArmor(_)) && unit.mobility.jump_mp > unit.mobility.current_mp
}

/// Clear ground without a structure.
pub(super) fn free(board: &Board, c: Coord) -> bool {
    clear(board.get(c)) && !(board.has_bld() && board.bld(c).class != 0)
}

pub fn choose(
    board: &Board,
    unit: &OtherUnit,
    battery: &Battery,
    (to, stand): crate::bld6::Place,
    prone: bool,
    tmm: i32,
    occupied: impl Fn(Coord) -> bool,
) -> Option<Forecast> {
    choose_in(board, &[], unit, battery, (to, stand), prone, tmm, occupied)
}

pub fn choose_in(
    board: &Board,
    meks: &[crate::mech::Mech],
    unit: &OtherUnit,
    battery: &Battery,
    (to, stand): crate::bld6::Place,
    prone: bool,
    tmm: i32,
    occupied: impl Fn(Coord) -> bool,
) -> Option<Forecast> {
    let mut at = unit.pose.hex?;
    // Tank.isEligibleForFiring also excludes a surviving VTOL after a crash.
    if matches!(&unit.body, Body::Vtol(_, f) if f.crashed_this_turn || f.pending_crash) {
        return None;
    }
    if !board.in_bounds(at) || !board.in_bounds(to) || unit.doomed || !unit.alive {
        return None;
    }
    let mut best: Option<(f32, Forecast)> = None;
    let may_move = !unit.mobility.moved
        && !unit.body.vehicle().is_some_and(|v| {
            v.motive.immobilised
                || v.motive.pending_immobilisation
                || v.engine_hit
                || v.crew.stunned_turns != 0
                || v.hull_down
        });
    // Jump troops and squads leap over what stops a walk. They land on dry ground, never in the Mek's own hex here.
    let leap = leaps(unit);
    let start = board.get(at).elevation;
    let mp = if may_move && leap {
        unit.mobility.jump_mp
    } else if may_move && free(board, at) {
        unit.mobility.current_mp
    } else {
        0
    };
    for distance in 0..=mp {
        if distance > 0 {
            let infantry = matches!(unit.body, Body::Infantry(_) | Body::BattleArmor(_));
            let dest = at.neighbor(if infantry {
                at.direction_to(to)
            } else {
                unit.pose.facing
            });
            if leap {
                if dest == to || !board.in_bounds(dest) {
                    break;
                }
                at = dest;
                let h = board.get(dest);
                if h.water > 0 || h.building_class != 0 || board.has_bld() && board.bld(dest).class != 0 || occupied(dest) || i32::from(h.elevation) - i32::from(start) > mp as i32 {
                    continue;
                }
            } else if dest == to
                || !board.in_bounds(dest)
                || !free(board, dest)
                || occupied(dest)
                || board.get(dest).elevation != board.get(at).elevation
            {
                break;
            }
            at = dest;
        }
        let pose = Pose {
            hex: Some(at),
            ..unit.pose
        };
        let sight = los::target_los_from(board, (to, stand), prone, false, pose);
        let range = to.distance(at);
        let mut f = Forecast {
            pose,
            distance,
            expected: 0.,
            shots: vec![],
            grouped: vec![],
            range,
        };
        if sight.has_los {
            let terrain = (sight.modifier - i32::from(sight.target_woods)).max(0)
                + i32::from(board.get(to).shelter(prone));
            let base = i32::from(unit.gunnery) + tmm + terrain + i32::from(distance > 0);
            let target = Pose { hex: Some(to), height: u8::from(!prone),
                elevation: i16::from(crate::bld6::floor_at(board,to,stand)) - i16::from(board.get(to).elevation), ..Pose::default() };
            let pair = crate::c3net6::mixed::pair(board, meks, None, unit.id, pose, target);
            for &gun in &battery.guns {
                if !covers(unit, gun, at, to) {
                    continue;
                }
                let Some(bracket) = crate::c3net6::range(gun.weapon, range, false, false, pair) else {
                    continue;
                };
                let tn = base + bracket + i32::from(gun.weapon.spec().to_hit_mod);
                if tn <= 12 {
                    // Two points of heat a missile, as munition6::worth prices them on a cool target.
                    f.expected += chance(tn) * if gun.fire {
                        crate::mech::expected_cluster_hits(gun.weapon.spec().cluster_rack, 0)
                    } else {
                        gun.weapon.expected_damage_on_hit_with_mod(range, 0)
                    };
                    f.shots.push((gun, tn));
                }
            }
            for gun in &battery.groups {
                let Some(modifier) = gun.range.get(range as usize) else {
                    continue;
                };
                let saving = if pair.0 >= 256 && gun.range.iter().all(|v| matches!(v, 0 | 2 | 4)) {
                    crate::c3net6::saving(range, pair, |r| gun.range[r as usize] / 2)
                } else { 0 };
                let tn = base.saturating_add(*modifier - saving);
                if tn > 12 || gun.count == 0 {
                    continue;
                }
                let count = group_mean(gun.count);
                let damage = count * gun.points_milli as f32 / 1000.;
                f.expected += damage * chance(tn);
                f.grouped
                    .push((gun.equipment, gun.points_milli, gun.count, tn));
            }
            if battery.groups.is_empty() {
                f.expected += battery.unknown.min(6) as f32 * chance(base + range / 3) * 2.;
            }
        }
        let contact = match &unit.body {
            Body::BattleArmor(s) if s.anti_mek && range <= 1 => f32::from(s.shooting_strength),
            _ => 0.,
        };
        let gain = f.expected + contact - range as f32 * 0.05;
        if best.as_ref().is_none_or(|(value, _)| gain > *value) {
            best = Some((gain, f));
        }
    }
    best.map(|(_, f)| f)
}

/// Apply the selected advance and ordinary direct/missile shots on a branch copy.
/// No heat or Mek fall check for the shooter. Keep per-bin debit and per-group rolls.
pub fn play(
    board: &Board,
    u: &mut OtherUnit,
    victim: &mut crate::mech::Mech,
    order: &Forecast,
    rng: &mut Rng,
) {
    u.pose = order.pose;
    if order.distance > 0 {
        u.mobility.hexes_moved = order.distance;
        u.mobility.mp_spent = order.distance;
        u.mobility.mode = match u.body {
            Body::Ground(..) => Travel::Cruise,
            Body::Vtol(..) => Travel::VtolWalk,
            _ => Travel::Walk,
        };
    }
    u.mobility.moved = true;
    let Some(at) = u.pose.hex else { return };
    let side = los::hit_arc(victim.pos, victim.facing, at);
    for &(id, damage, strength, tn) in &order.grouped {
        if let Some(id) = id {
            let Some(w) = u
                .mounts
                .iter_mut()
                .find(|w| w.id == id && !w.fired && !w.spent)
            else {
                continue;
            };
            if let Some(bin) = w.bin {
                let Some(b) = u.bins.iter_mut().find(|b| b.id == bin && b.rounds > 0) else {
                    continue;
                };
                b.rounds -= 1;
            }
            w.fired = true;
        }
        if i32::from(rng.roll_2d6()) < tn {
            continue;
        }
        let hits = if strength == 1 {
            1
        } else {
            troopers(strength, rng.roll_2d6())
        };
        if id.is_none() || damage % 1000 != 0 {
            let mut left = (damage * u32::from(hits) + 500) / 1000;
            while left > 0 {
                let group = left.min(5);
                resolve::incoming(board, victim, side, &[group], false, rng);
                left -= group;
            }
        } else {
            for _ in 0..hits {
                resolve::incoming(board, victim, side, &[damage / 1000], false, rng);
            }
        }
    }
    for &(gun, tn) in &order.shots {
        let Some(w) = u.mounts.iter_mut().find(|w| w.id == gun.index && !w.fired) else {
            continue;
        };
        if let Some(id) = gun.bin {
            let Some(b) = u.bins.iter_mut().find(|b| b.id == id && b.rounds > 0) else {
                continue;
            };
            b.rounds -= 1;
        }
        w.fired = true;
        if i32::from(rng.roll_2d6()) < tn {
            continue;
        }
        let spec = gun.weapon.spec();
        let hits = if spec.cluster_rack == 0 {
            1
        } else {
            cluster_hits(
                spec.cluster_rack,
                i32::from(rng.roll_2d6()) + i32::from(spec.cluster_mod),
            )
        };
        if gun.fire {
            crate::munition6::burn(board, victim, hits, false, side, rng);
            continue;
        }
        let mut left = u32::from(hits) * u32::from(gun.weapon.damage_at_range(order.range));
        let size = if spec.cluster_rack == 0 {
            left.max(1)
        } else {
            u32::from(spec.cluster_group.max(1))
        };
        while left > 0 {
            let points = size.min(left);
            resolve::incoming(board, victim, side, &[points], false, rng);
            left -= points;
        }
    }
}
