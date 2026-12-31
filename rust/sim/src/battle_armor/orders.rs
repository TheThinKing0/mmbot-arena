//! A BA1 decision is an index into an immutable, server-checked menu.
//! Snapshot and orders are deliberately separate. No Mek position is fabricated.
use crate::{hex::Coord, other_targets::wire, unit::*};
use std::str::FromStr;

type Result<T> = std::result::Result<T, &'static str>;
fn num<T: FromStr>(v: &str) -> Result<T> {
    v.parse().map_err(|_| "invalid squad number")
}

struct Enemy {
    id: EntityId,
    hex: Coord,
    jump: u16,
    durability: u32,
    value: f64,
    mek: bool,
}

fn chance(tn: i16) -> f64 {
    const WAYS: [u8; 11] = [36, 35, 33, 30, 26, 21, 15, 10, 6, 3, 1];
    f64::from(WAYS[(tn.clamp(2, 12) - 2) as usize]) / 36.
}

pub fn choose(request: &str, role: u8) -> Result<String> {
    let (header, body) = request.split_once('\n').ok_or("squad header")?;
    let fields: Vec<_> = header.split('\t').collect();
    let [version @ ("BA1" | "BA2"), policy, id, phase] = fields.as_slice() else {
        return Err("squad version");
    };
    let modern = *version == "BA2";
    let actor = EntityId(num(id)?);
    if !matches!((*policy, role), ("queen", 12) | ("council", 17)) {
        return Err("squad policy");
    }
    let (enemies, rest) = body.split_once("UNITS\t").ok_or("missing squad sheet")?;
    let mut foes = Vec::new();
    let mut ids = Vec::new();
    for row in enemies.lines() {
        let v: Vec<_> = row.split('\t').collect();
        let (id, x, y, jump, hp, value, mek) = match v.as_slice() {
            ["E1", id, x, y, jump, hp] if !modern => (id, x, y, jump, hp, 1., true),
            ["E2", id, x, y, jump, hp, v, kind] if modern && matches!(*kind, "0" | "1") => (
                id,
                x,
                y,
                jump,
                hp,
                f64::from(num::<u16>(v)?) / 100.,
                *kind == "1",
            ),
            _ => return Err("squad target"),
        };
        let id = EntityId(num(id)?);
        let hex = Coord::new(num(x)?, num(y)?);
        if id.0 < 0
            || ids.contains(&id)
            || hex.x < 0
            || hex.y < 0
        {
            return Err("invalid squad enemy");
        }
        ids.push(id);
        foes.push(Enemy {
            id,
            hex,
            jump: num(jump)?,
            durability: num(hp)?,
            value,
            mek,
        });
    }
    let (rows, menu) = rest.split_once("\nO1\t").ok_or("missing squad choices")?;
    let state = wire::read(&format!("UNITS\t{rows}"), &ids)?;
    let [u] = state.others.as_slice() else {
        return Err("squad count");
    };
    let Body::BattleArmor(s) = &u.body else {
        return Err("wrong squad sheet");
    };
    if actor != u.id
        || u.team != 0
        || (!modern && foes.is_empty())
        || !matches!(s.movement.as_str(), "INF_LEG" | "INF_JUMP")
        || super::survivors(s) == 0
    {
        return Err("unsupported squad");
    }
    let host = state.attachment(actor).map(|a| a.host);
    let origin = u.pose.hex.ok_or("missing squad hex")?;
    let risk = if role == 17 { 1.2 } else { 1. };
    let mut best = None;
    let menu = menu.strip_suffix("\nEND\n").ok_or("squad terminator")?;
    for (i, row) in menu.split("\nO1\t").enumerate() {
        if i >= 8192 {
            return Err("squad choices limit");
        }
        let v: Vec<_> = row.split('\t').collect();
        let score = match (*phase, v.as_slice()) {
            ("MOVEMENT", ["MOVE", x, y, z, jump, mp, delta, cover, path, forecast @ ..])
                if host.is_none() && forecast.len() == if modern { 3 } else { 0 } =>
            {
                let dest = Coord::new(num(x)?, num(y)?);
                let elevation: i16 = num(z)?;
                let jump = match *jump {
                    "0" => false,
                    "1" => true,
                    _ => return Err("squad jump"),
                };
                let mp: u16 = num(mp)?;
                let delta: u16 = num(delta)?;
                let cover: u8 = num(cover)?;
                if dest.x < 0
                    || dest.y < 0
                    || origin.distance(dest) > i32::from(delta)
                    || path.is_empty()
                    || path.contains(['\n', '\r'])
                    || jump && (mp > u.mobility.jump_mp || delta == 0)
                    || (*path == "HOLD") != (delta == 0 && mp == 0)
                {
                    return Err("bad squad path");
                }
                let (pose, steps, jumped) = replay_path(u.pose, path)?;
                if pose.hex != Some(dest)
                    || pose.elevation != elevation
                    || steps != delta
                    || jumped != jump
                {
                    return Err("squad endpoint mismatch");
                }
                let range = foes
                    .iter()
                    .map(|e| dest.distance(e.hex))
                    .min()
                    .unwrap_or_default();
                if modern {
                    let danger = f64::from(num::<u32>(forecast[0])?) / 100.;
                    let opportunity = f64::from(num::<u32>(forecast[1])?) / 100.;
                    let next = f64::from(num::<u32>(forecast[2])?) / 100.;
                    let strength = f64::from(s.shooting_strength);
                    let armour = s
                        .suits
                        .iter()
                        .map(|t| f64::from(t.section.armor + t.section.internal))
                        .sum::<f64>();
                    let caution = risk * (1. + (strength * 6. / armour.max(1.)).min(1.));
                    let close = foes
                        .iter()
                        .filter(|e| e.mek && e.hex == dest)
                        .map(|e| e.value)
                        .fold(0., f64::max);
                    let leg = super::anti_base(s, u.piloting.unwrap_or(12), false)
                        .map_or(0., |tn| chance(tn as i16) * 3. * close);
                    let protection = f64::from(cover.min(3)) * (0.7 + 0.1 * danger.min(10.));
                    let score = opportunity + next + leg + protection
                        - caution * danger * 0.55
                        - 0.22 * f64::from(range)
                        - 0.045 * f64::from(mp);
                    if best.is_none_or(|(_, v)| score > v) {
                        best = Some((i, score))
                    }
                    continue;
                }
                // A damaged squad values cover more. Close for an anti-Mek attack only
                // if the active suits have a credible chance of connecting.
                let strength = f64::from(s.shooting_strength);
                let leg = super::anti_base(s, u.piloting.ok_or("missing anti-Mek skill")?, false);
                let contact = if range == 0 {
                    leg.map_or(-3., |tn| chance(tn as i16) * 8. - 1.)
                } else {
                    0.
                };
                let exposure = foes.iter().filter(|e| dest.distance(e.hex) <= 3).count() as f64;
                -f64::from(range)
                    + contact
                    + risk
                        * (f64::from(cover.min(3)) * (1.6 - strength / 8.)
                            + f64::from(u8::from(jump)) * 0.6
                            - exposure * 0.45)
                    - 0.03 * f64::from(mp)
            }
            ("FIRING", ["PASS"]) => 0.,
            ("FIRING", ["PACK", items]) if modern => volley(items, u, &foes, host, origin, risk)?,
            ("FIRING", ["FIRE", target, w, tn, damage]) if !modern => {
                let id = EntityId(num(target)?);
                let enemy = foes
                    .iter()
                    .find(|e| e.id == id)
                    .ok_or("unknown squad target")?;
                let eq = EquipmentId(num(w)?);
                let m = u
                    .mounts
                    .iter()
                    .find(|m| m.id == eq)
                    .ok_or("unknown squad weapon")?;
                let tn: i16 = num(tn)?;
                let amount = f64::from(num::<u32>(damage)?) / 100.;
                if tn > 12
                    || m.fired
                    || m.spent
                    || m.state.jammed
                    || m.state.destroyed
                    || m.state.disabled
                    || m.suit_mask == 0
                    || m.bin
                        .is_some_and(|id| !u.bins.iter().any(|b| b.id == id && b.rounds > 0))
                {
                    return Err("unready squad weapon");
                }
                let evade = risk * f64::from(enemy.jump.min(6));
                let hit = chance(tn);
                let contact = origin == enemy.hex && host.is_none();
                match (m.design.as_str(), host) {
                    ("LegAttack", None) if contact => hit * (amount + 2.5),
                    ("SwarmMek", None) if contact => hit * (amount * 1.5 + 2. - evade),
                    ("SwarmWeaponMek", Some(h)) if h == id => amount - evade * 0.35,
                    ("StopSwarm", Some(h)) if h == id => {
                        evade * 0.7 + 1. / f64::from(enemy.durability.max(1))
                    }
                    ("LegAttack" | "SwarmMek" | "SwarmWeaponMek" | "StopSwarm", _) => {
                        return Err("inconsistent swarm order")
                    }
                    (_, Some(_)) => return Err("illegal swarm weapon"),
                    (_, None) => {
                        hit * amount.min(f64::from(enemy.durability))
                            - if m.bin.is_some() { 0.12 } else { 0. }
                    }
                }
            }
            _ => return Err("bad squad order"),
        };
        if best.is_none_or(|(_, s)| score > s) {
            best = Some((i, score))
        }
    }
    let (index, _) = best.ok_or("no squad order")?;
    Ok(format!("{version}\t{}\t{index}", actor.0))
}
/// Replay the exact server step list, including zero-cost turns. Costs, stacking and
/// terrain admission are validated on the actual board by MovePath.isMoveLegal.
pub fn replay_path(mut pose: Pose, path: &str) -> Result<(Pose, u16, bool)> {
    if pose.facing >= 6 || pose.hex.is_none() {
        return Err("invalid squad origin");
    }
    if path == "HOLD" {
        return Ok((pose, 0, false));
    }
    let mut moved = 0;
    let mut jump = false;
    for (i, step) in path.split(',').enumerate() {
        if i > 512 {
            return Err("squad path length");
        }
        let (name, elevation) = step.split_once(':').ok_or("squad step")?;
        match name {
            "START_JUMP" if i == 0 => jump = true,
            "TURN_LEFT" => pose.facing = (pose.facing + 5) % 6,
            "TURN_RIGHT" => pose.facing = (pose.facing + 1) % 6,
            "CLIMB_MODE_ON" | "CLIMB_MODE_OFF" => {}
            "FORWARDS" => {
                let from = pose.hex.ok_or("missing squad position")?;
                if from.x == i16::MAX || from.y == i16::MAX || from.x < 0 || from.y < 0 {
                    return Err("squad boundary");
                }
                let to = from.neighbor(pose.facing);
                if to.x < 0 || to.y < 0 {
                    return Err("off board squad");
                }
                pose.hex = Some(to);
                moved += 1;
            }
            _ => return Err("unrecognised squad step"),
        }
        pose.elevation = num(elevation)?;
    }
    Ok((pose, moved, jump))
}

/// No heat cost for a squad. Charge the marginal round, cap excess damage on
/// each victim separately and compare exclusive attacks against the entire pack.
fn volley(
    items: &str,
    u: &OtherUnit,
    foes: &[Enemy],
    host: Option<EntityId>,
    origin: Coord,
    risk: f64,
) -> Result<f64> {
    use std::collections::{HashMap, HashSet};
    let mut seen = HashSet::new();
    let mut spent = HashMap::<EquipmentId, u32>::new();
    let mut delivered = vec![0.; foes.len()];
    let mut score = 0.;
    for item in items.split(',') {
        let parts: Vec<_> = item.split(':').collect();
        let [victim, weapon, ammo, roll, damage, cost, stock] = parts.as_slice() else {
            return Err("bad volley item");
        };
        let target = EntityId(num(victim)?);
        let k = foes
            .iter()
            .position(|e| e.id == target)
            .ok_or("unknown victim")?;
        let enemy = &foes[k];
        let eq = EquipmentId(num(weapon)?);
        let mount = u
            .mounts
            .iter()
            .find(|w| w.id == eq)
            .ok_or("unknown volley mount")?;
        let tn: i16 = num(roll)?;
        if !(2..=12).contains(&tn)
            || !seen.insert(eq)
            || mount.fired
            || mount.spent
            || mount.state.disabled
            || mount.state.jammed
            || mount.state.destroyed
            || mount.suit_mask == 0
        {
            return Err("unready volley mount");
        }
        let cost: u32 = num(cost)?;
        let stock: u32 = num(stock)?;
        match mount.bin {
            Some(id) => {
                let bin = u.bins.iter().find(|b| b.id == id).ok_or("missing bin")?;
                let total = spent.entry(id).or_default();
                *total = total.checked_add(cost).ok_or("shot overflow")?;
                if num::<u32>(ammo)? != id.0
                    || stock != bin.rounds
                    || *total > stock
                    || cost == 0
                    || bin.state.disabled
                    || bin.state.destroyed
                {
                    return Err("invalid ammunition reservation");
                }
                score -= risk * 0.38 * f64::from(cost) / f64::from(stock);
            }
            None if *ammo == "-1" && cost == 0 && stock == 0 => {}
            _ => return Err("unexpected bin"),
        }
        let amount = f64::from(num::<u32>(damage)?) / 100.;
        let odds = chance(tn);
        let evade = risk * f64::from(enemy.jump.min(6));
        let exclusive = !items.contains(',');
        let contact = origin == enemy.hex && exclusive;
        let gain = match (mount.design.as_str(), host) {
            ("LegAttack", None) if contact && enemy.mek => odds * (amount + 3.5),
            ("SwarmMek", None) if contact => odds * (amount * 1.6 + 2.5 - evade),
            ("SwarmWeaponMek", Some(h)) if exclusive && h == target => amount + 1. - evade * 0.35,
            ("StopSwarm", Some(h)) if exclusive && h == target => {
                evade * 0.7 + 1. / f64::from(enemy.durability.max(1))
            }
            ("LegAttack" | "SwarmMek" | "SwarmWeaponMek" | "StopSwarm", _) | (_, Some(_)) => {
                return Err("incompatible anti-Mek attack")
            }
            (_, None) => odds * amount,
        };
        let useful = gain.min((f64::from(enemy.durability) - delivered[k]).max(0.));
        delivered[k] += useful;
        score += useful * enemy.value;
    }
    Ok(score)
}
