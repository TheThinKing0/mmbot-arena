// Shared by Queen and Council. Only the opt-in target menu uses this valuation.
use super::{flag, number, Board, Coord, MoveCandidate, Snap, R};
use bot_sim::{
    other_targets::{self as rules, wire},
    unit::*,
};
use std::collections::{BTreeMap, HashMap};

pub(super) fn movement_sheets(
    raw: &str,
    ids: &[i32],
    board: &Board,
    contacts: &mut Vec<super::MixedContact>,
) -> R<Option<MixedState>> {
    if raw.is_empty() {
        return Ok(None);
    }
    let state = wire::read(raw, &ids.iter().map(|&id| EntityId(id)).collect::<Vec<_>>())?;
    for u in &state.others {
        if !u.pose.hex.is_some_and(|p| board.in_bounds(p)) {
            return Err("target off board".into());
        }
        // MoveStep and Compute.isEnemyIn use overlapping vertical spans.
        // A low VTOL at +1 overlaps a standing Mek on dry ground. Higher
        // aircraft do not prevent passage. Keep airborne state for sight.
        let floor = -i16::from(board.get(u.pose.hex.unwrap()).water);
        let overlap =
            u.pose.elevation <= floor + 1 && u.pose.elevation + i16::from(u.pose.height) >= floor;
        let blocks = state.attachment(u.id).is_none()
            && (!matches!(&u.body,Body::Vtol(_,f) if f.airborne) || overlap);
        contacts.push(super::MixedContact {
            enemy: u.team != 0,
            position: u.pose.hex,
            blocks,
            guns: Vec::new(), // the sheets carry them
            points: 0,
        });
    }
    Ok(Some(state))
}

fn ready(u: &OtherUnit) -> usize {
    if u.body
        .vehicle()
        .is_some_and(|v| v.crew.dead || v.crew.stunned_turns > 0)
    {
        return 0;
    }
    u.mounts
        .iter()
        .filter(|w| {
            !w.spent
                && !w.fired
                && !w.state.disabled
                && !w.state.destroyed
                && !w.state.jammed
                && w.bin.is_none_or(|id| {
                    u.bins.iter().any(|b| {
                        b.id == id && b.rounds > 0 && !b.state.destroyed && !b.state.disabled
                    })
                })
        })
        .count()
}

/// Re-score legal endpoints. The normal Mek search's endpoint remains a candidate and an anchor.
pub(super) fn position(
    s: &Snap,
    k: usize,
    m: &MoveCandidate,
    original: Option<MoveCandidate>,
    state: &MixedState,
    guns: &[rules::forecast::Battery],
) -> i32 {
    let actor = &s.units[k];
    let mut value = original.map_or(0, |o| {
        let diff = m.facing.abs_diff(o.facing);
        -20 * m.dest.distance(o.dest) - 7 * i32::from(diff.min(6 - diff))
    });
    let mut best = -2000;
    for (u, guns) in state.others.iter().zip(guns).filter(|(u, _)| u.team == 1) {
        let Some(at) = u.pose.hex else { continue };
        if let Some(link) = state.attachment(u.id) {
            if link.host.0 == s.ids[k] && matches!(m.mode, bot_sim::mech::MoveMode::Jump) {
                value += 180;
            }
            continue;
        }
        let d = m.dest.distance(at);
        let los = bot_sim::los::target_los_from(&s.b, (m.dest, m.x6().stand), m.end_prone, actor.is_superheavy(), u.pose);
        let turn = m.facing.abs_diff(m.dest.direction_to(at));
        // The torso may turn to one side. The legs' facing decides only what can shoot back at the rear.
        let twists: &[i8] = if m.end_prone || actor.is_quad() { &[0] } else { actor.physical_twists() };
        let ground = rules::weapons::ground(&s.b, at, u.pose.elevation, u);
        let from = Pose { hex: Some(m.dest), height: u8::from(!m.end_prone) + u8::from(actor.is_superheavy()),
            elevation: i16::from(bot_sim::bld6::floor_at(&s.b,m.dest,m.x6().stand)) - i16::from(s.b.get(m.dest).elevation),
            facing: m.facing };
        let pair = bot_sim::c3net6::mixed::pair(&s.b, &s.units, Some(state), EntityId(s.ids[k]), from, u.pose);
        let fire = twists.iter().map(|&twist| {
            let mut fire = 0;
            for (i, w) in actor.weapons[..actor.num_weapons as usize].iter().enumerate() {
                if !los.has_los
                    || !actor.weapon_ready(i)
                    || !bot_sim::los::weapon_in_arc(m.dest, m.facing, twist, w.loc as usize, w.rear_mounted, at)
                {
                    continue;
                }
                let Some(penalty) = bot_sim::c3net6::range(w.wtype, d, false, false, pair) else { continue };
                let spec = w.wtype.spec();
                let tn = (i32::from(actor.gunnery)
                    + m.attacker_fire_mod()
                    + actor.heat_fire_mod()
                    + penalty
                    + los.modifier
                    + i32::from(spec.to_hit_mod)
                    + i32::from(matches!(u.body, Body::BattleArmor(_))))
                .clamp(2, 13);
                let p = WAYS[(tn - 2) as usize..].iter().sum::<u32>() as f32 / 36.;
                let effective = rules::weapons::best(u, actor, i, d, ground).1;
                fire += (10. * (effective * p - 0.08 * f32::from(spec.heat)).max(0.)).round() as i32;
            }
            fire
        }).max().unwrap_or(0);
        let occupied = |at| {
            s.units
                .iter()
                .enumerate()
                .any(|(i, x)| i != k && x.alive && x.pos == at)
                || s.contacts
                    .iter()
                    .any(|c| c.blocks && c.position == Some(at))
        };
        if let Some(order) =
            rules::forecast::choose_in(&s.b, &s.units, u, guns, (m.dest, m.x6().stand), m.end_prone, m.tmm(), occupied)
        {
            let incoming = order.pose.hex.unwrap_or(at);
            let angle = bot_sim::los::hit_arc(m.dest, m.facing, incoming);
            let exposed = match angle {
                bot_sim::los::Arc::Rear => 1.75,
                bot_sim::los::Arc::Right | bot_sim::los::Arc::Left => 1.2,
                _ => 1.,
            };
            value -= (order.expected * 12. * exposed).round() as i32;
        }
        let reach = i32::from(u.mobility.current_mp.max(u.mobility.jump_mp));
        if let Body::BattleArmor(squad) = &u.body {
            if squad.anti_mek && d <= reach.max(1) {
                value -= 30 * i32::from(squad.shooting_strength) / (d + 1);
            }
        }
        if let Body::Ground(_, v) = &u.body {
            if !v.motive.immobilised && d <= reach && d >= 2 {
                value -= (u.mass_kg / 5000) as i32;
            }
        }
        best =
            best.max(if fire == 0 { -7 * d - 10 * i32::from(turn.min(6 - turn)) } else { fire - d });
    }
    // Only the unsheeted contacts precede the generated blockers. Keep their
    // public firing envelope in the estimate alongside the detailed batteries.
    for c in s.contacts.iter().take(s.contacts.len().saturating_sub(state.others.len())).filter(|c| c.enemy) {
        let Some(at) = c.position else { continue };
        let d = m.dest.distance(at);
        let los = bot_sim::los::compute_los(&s.b, m.dest, m.end_prone, at, false);
        let diff = m.facing.abs_diff(m.dest.direction_to(at));
        let arc = i32::from(diff.min(6 - diff));
        let mut outgoing = 0;
        if los.has_los {
            for (i, gun) in actor.weapons[..actor.num_weapons as usize].iter().enumerate() {
                if !actor.weapon_ready(i) { continue; }
                if let Some(range) = gun.wtype.range_modifier(d) {
                    let damage = gun.wtype.expected_damage_on_hit_with_mod(d, 0);
                    outgoing += (damage * (9 - range - los.modifier - 2 * arc).max(0) as f32).round() as i32;
                }
            }
            for &[damage, short, medium, long] in &c.guns {
                if d <= long {
                    let range = if d <= short { 0 } else if d <= medium { 2 } else { 4 };
                    value = value.saturating_sub(damage * (8 - range - m.tmm() - los.modifier).max(0));
                }
            }
        }
        best = best.max(outgoing - 3 * d - 10 * arc);
    }
    value.saturating_add(best.max(-2000)).saturating_sub(i32::from(m.heat) * 3) + 8 * m.tmm()
}

/// Without enemy Meks the ordinary Mek search has no round. Use the same mixed
/// declarations and damage handlers on a small shortlist with matched dice.
pub(super) fn simulated_choice(
    s: &Snap,
    legal: impl Iterator<Item = (i32, MoveCandidate)>,
    original: Option<MoveCandidate>,
) -> R<MoveCandidate> {
    let mut candidates: Vec<_> = legal.collect();
    candidates.sort_by_key(|(v, _)| std::cmp::Reverse(*v));
    let mut selected = None;
    let mut distinct = Vec::new();
    for (base, mv) in candidates {
        if distinct.contains(&(mv.dest, mv.facing)) {
            continue;
        }
        distinct.push((mv.dest, mv.facing));
        let mut score = base;
        for sample in 0..3 {
            let mut rng = bot_sim::rng::Rng::new((s.round as u64).wrapping_mul(65537) + sample);
            let (mut board, mut mechs) = (s.b.clone(), s.units.clone());
            let k = s.actor;
            let before = bot_sim::displace::remaining_points(&mechs[k]);
            bot_sim::combat::apply_move(&mut board, &mut mechs, k, mv, &mut rng);
            if mechs[k].alive && !mechs[k].mid_move() {
                let orders = rules::round::declare(&board, &mechs);
                // Own fire is sampled against the moved sheets before their declarations resolve.
                // Both sides still get the shots committed at the start of the phase.
                let dealt = rules::round::return_volley_in(&board, &mut mechs, k, &orders, &mut rng);
                score += (dealt * 2.).round() as i32;
                let incoming = orders.fire(&board, &mut mechs, &mut rng);
                bot_sim::combat::end_attack_phase(&mut mechs);
                score -=
                    (incoming.finish(&mut board, &mut mechs, &mut rng).pending_swarm * 2.).round() as i32;
            }
            let loss = if mechs[k].alive {
                before - bot_sim::displace::remaining_points(&mechs[k])
            } else {
                before + 25.
            };
            score -= (loss * if original.is_some() { 1.5 } else { 3. }).round() as i32;
            if mechs[k].prone {
                score -= 12;
            }
        }
        if selected.as_ref().is_none_or(|(v, _)| score > *v) {
            selected = Some((score, mv));
        }
        if distinct.len() == 8 {
            break;
        }
    }
    selected
        .map(|(_, m)| m)
        .ok_or("no safe target endpoint".into())
}

struct Offer<'a> {
    index: usize,
    key: &'a str,
    heat: u16,
    bin: i32,
    rounds: u32,
    spend: u32,
    value: f64,
    probability: f64,
    cost: f64,
    expected: f64,
}
const WAYS: [u32; 11] = [1, 2, 3, 4, 5, 6, 5, 4, 3, 2, 1];

fn score(
    u: &OtherUnit,
    points: f64,
    side: u8,
    distance: i32,
    physical: bool,
    effective: bool,
) -> f64 {
    let strength = ready(u).min(10) as f64;
    match &u.body {
        Body::Infantry(p) => {
            let damage =
                (points * f64::from(p.damage_divisor.1) / f64::from(p.damage_divisor.0)).ceil();
            damage.min(p.men.into())
                + if damage >= f64::from(p.men) {
                    strength + 3.
                } else {
                    0.
                }
        }
        Body::BattleArmor(s) => {
            let mut count = 0.;
            let mut value = 0.;
            for a in s
                .suits
                .iter()
                .map(|t| &t.section)
                .filter(|a| a.internal > 0 && !a.pending_destruction && !a.destroyed)
            {
                let hp = f64::from(a.armor) + f64::from(a.internal);
                count += 1.;
                value += points.min(hp) + if points >= hp { 4. + strength / 2. } else { 0. };
            }
            let risk = if s.anti_mek
                && distance <= i32::from(u.mobility.jump_mp.max(u.mobility.current_mp)).max(1)
            {
                1.6
            } else {
                1.
            };
            if count == 0. {
                0.
            } else {
                value / count * risk
            }
        }
        Body::Ground(_, v) | Body::Vtol(v, _) => {
            let air = matches!(u.body, Body::Vtol(..));
            let turrets = v.turret.is_some() as u8 + v.turret2.is_some() as u8;
            let mut total = 0.;
            for (r, w) in WAYS.iter().enumerate() {
                let n = if turrets == 2 && r >= 8 { 6 } else { 1 };
                for die in 1..=n {
                    let hit = rules::vehicle_hit(air, turrets, side, r as u8 + 2, die, effective);
                    let Some(loc) = u.body.location(hit.index) else {
                        continue;
                    };
                    let Some(a) = u.body.section(loc) else {
                        continue;
                    };
                    let hp = f64::from(a.armor) + f64::from(a.internal);
                    let dmg = if loc == Location::Rotor && !physical {
                        (points / 10.).ceil()
                    } else {
                        points
                    };
                    let mut gain = dmg.min(hp);
                    if hp > 0. && dmg >= hp {
                        gain += 12. + strength * 2.;
                    } else {
                        if hit.critical || dmg > f64::from(a.armor) {
                            gain += 2.;
                        }
                        if hit.motive && !v.motive.immobilised && !v.motive.pending_immobilisation {
                            gain += if let Body::Ground(d, _) = &u.body {
                                WAYS.iter()
                                    .enumerate()
                                    .map(|(i, p)| {
                                        f64::from(*p)
                                            * [0., 0.3, 1.5, 3., 7.][rules::grade(
                                                *d,
                                                hit.modifier,
                                                effective,
                                                false,
                                                false,
                                                i as u8 + 2,
                                            )
                                                as usize]
                                            / 36.
                                    })
                                    .sum()
                            } else if u.mobility.current_mp <= 1 {
                                9.
                            } else {
                                1.5
                            };
                        }
                    }
                    total += gain * f64::from(*w) / (36. * f64::from(n));
                }
            }
            total
        }
    }
}

pub(super) fn attack(raw: &str) -> R<String> {
    let mut best = None;
    for part in raw.split_inclusive("\nEND\n") {
        let (value, pick) = actor_attack(part)?;
        if best.as_ref().is_none_or(|(prior, _)| value > *prior) {
            best = Some((value, pick));
        }
    }
    best.map(|(_, pick)| pick).ok_or("empty attack menu".into())
}

fn actor_attack(raw: &str) -> R<(f64, String)> {
    let (head, rest) = raw.split_once('\n').ok_or("missing target menu")?;
    let ["TARGETS", version @ ("1" | "2"), actor, phase, budget, prone] = head.split('\t').collect::<Vec<_>>()[..]
    else {
        return Err("target header".into());
    };
    let actor: i32 = number(actor)?;
    let budget: u16 = number(budget)?;
    let physical = match phase {
        "FIRE" => false,
        "PHYS" => true,
        _ => return Err("target phase".into()),
    };
    let prone = flag(prone)?;
    let single = physical || (prone && !rest.contains("\nPRICE1\t"));
    let mut meks = HashMap::new();
    let mut rough = HashMap::new();
    let mut price: Option<(u16, usize, u16)> = None;
    let mut sheets = String::new();
    let mut rows = vec![];
    let mut clear = false;
    let mut end = false;
    for line in rest.lines() {
        if end {
            return Err("trailing target data".into());
        }
        if line == "END" {
            end = true;
        } else if let Some(data) = line.strip_prefix("PRICE1\t") {
            let [cool, pilot, fall] = data.split('\t').collect::<Vec<_>>()[..] else {
                return Err("bad firing costs".into());
            };
            if price
                .replace((number(cool)?, number(pilot)?, number(fall)?))
                .is_some()
                || !sheets.is_empty()
            {
                return Err("firing costs out of order".into());
            }
        } else if let Some(m) = line.strip_prefix("R1\t") {
            let (id, enemy) = m.split_once('\t').ok_or("rough id")?;
            if !sheets.is_empty() || rough.insert(EntityId(number(id)?), flag(enemy)?).is_some() {
                return Err("duplicate rough unit".into());
            }
        } else if let Some(m) = line.strip_prefix("M1\t") {
            let (id, enemy) = m.split_once('\t').ok_or("Mek id")?;
            if !sheets.is_empty() || meks.insert(EntityId(number(id)?), flag(enemy)?).is_some() {
                return Err("duplicate Mek".into());
            }
        } else if let Some(id) = line.strip_prefix("J1\t") {
            if clear || !rows.is_empty() || version != "2" || physical || number::<i32>(id)? != actor {
                return Err("invalid turret action".into());
            }
            clear = true;
        } else if let Some(row) = line.strip_prefix("O1\t") {
            rows.push(row);
        } else if rows.is_empty() {
            sheets.push_str(line);
            sheets.push('\n');
        } else {
            return Err("target row order".into());
        }
    }
    let state = wire::read(&sheets, &meks.keys().chain(rough.keys()).copied().collect::<Vec<_>>())?;
    let vehicle = !physical && state.others.iter().any(|u| u.id == EntityId(actor)
        && u.team == 0 && u.alive && !u.doomed && u.body.vehicle().is_some());
    if !end || (version == "2") != vehicle || !vehicle && meks.get(&EntityId(actor)) != Some(&false) {
        return Err("missing actor or END".into());
    }
    let (cool, pilot, fall) = price.unwrap_or((budget, 5, 5));
    // By target and by torso facing: one volley has one of each. The untwisted torso comes first and wins a tie.
    let mut plans = BTreeMap::<(i32, i32), Vec<Offer>>::new();
    // Indices belong to Java's original list. A stale offer must neither abort
    // another actor's turn nor renumber the shots after it.
    let mut add_offer = |index: usize| -> R<()> {
        let row = rows[index];
        let mut fields = row.split('\t').collect::<Vec<_>>();
        // Infernos have no damage to price: the rack follows, and the target decides what they are worth. -1 is a taser, -2 a TSEMP.
        let special: i8 = if fields.len() == 12 { number(fields.pop().unwrap())? } else { 0 };
        let twist: i32 = if fields.len() == 11 { number(fields.pop().unwrap())? } else { 0 };
        let [id, damage, tn, heat, key, side, dist, bin, rounds, spend] = fields[..] else {
            return Err("target offer".into());
        };
        let reversed = twist == 4 && super::mixed_flip_enabled();
        if special < -2 || !((-2..=3).contains(&twist) || reversed) || physical && twist != 0 {
            return Err("target twist".into());
        }
        let id = EntityId(number(id)?);
        let side: u8 = number(side)?;
        let tn: usize = number(tn)?;
        let dist: i32 = number(dist)?;
        let mut points = f64::from(number::<u32>(damage)?) / 100.;
        let bin: i32 = number(bin)?;
        let rounds: u32 = number(rounds)?;
        let spend: u32 = number(spend)?;
        if !(2..=12).contains(&tn)
            || !(1..=4).contains(&side) && !(side == 0 && rough.get(&id) == Some(&true))
            || dist < 0
            || spend > rounds
            || bin < -1
            || (bin < 0) != (spend == 0)
            || !key.is_ascii()
            || key.len() < 2
            || !key[1..].bytes().all(|b| b.is_ascii_digit())
            || !matches!(
                (physical, key.as_bytes()[0]),
                (false, b'W' | b'L' | b'R' | b'S') | (true, b'P' | b'B' | b'K' | b'C' | b'U')
            )
        {
            return Err("invalid target offer".into());
        }
        let p = f64::from(WAYS[tn - 2..].iter().sum::<u32>()) / 36.;
        let brush = key.starts_with('B');
        let gain = if (meks.get(&id) == Some(&true) || rough.get(&id) == Some(&true)) && !brush {
            points
        } else {
            let unit = state
                .others
                .iter()
                .find(|u| u.id == id && u.team == 1)
                .ok_or("missing enemy")?;
            if let Some(link) = state.attachment(id) {
                if !brush || link.host.0 != actor || link.connection != Connection::Swarm
                    || !matches!(key, "B0" | "B1" | "B2") {
                    return Err("attached target".into());
                }
            } else if brush {
                return Err("no swarmer".into());
            }
            let flight = u8::try_from(special).unwrap_or(0);
            let emp = match special {
                -1 => rules::weapons::emp(unit, bot_sim::mech::WeaponType::MekTaser),
                -2 => rules::weapons::emp(unit, bot_sim::mech::WeaponType::Tsemp),
                _ => None,
            }.unwrap_or(0.);
            if flight > 0 {
                let worth = f64::from(rules::weapons::infernos(unit, flight));
                points = worth;
                worth + if matches!(&unit.body, Body::Infantry(p) if worth >= f64::from(p.men)) { ready(unit).min(10) as f64 + 3. } else { 0. }
            } else {
                score(unit, points, side, dist, physical, state.options.tacops_vehicle_effective) + f64::from(emp)
            }
        };
        let heat = number::<u16>(heat)?;
        let ammo = if spend == 0 {
            0.
        } else {
            (0.22 + 0.06 * points) * f64::from(spend) / f64::from(rounds.max(1)).sqrt()
        };
        let risk = if key.starts_with('K') {
            (1. - p)
                * f64::from(fall)
                * f64::from(WAYS[..pilot.clamp(2, 13) - 2].iter().sum::<u32>())
                / 36.
        } else {
            0.
        };
        let cost = 0.09 * f64::from(heat) + ammo + risk;
        let value = p * gain
            + if brush {
                p * 12. - (1. - p) * points
            } else {
                0.
            }
            - cost;
        plans.entry((id.0, twist.abs() * 2 + i32::from(twist < 0))).or_default().push(Offer {
            index,
            key,
            heat,
            bin,
            rounds,
            spend,
            value,
            probability: p,
            cost,
            expected: points * p,
        });
        Ok(())
    };
    for index in 0..rows.len() {
        if let Err(reason) = add_offer(index) {
            eprintln!("skipped offer {index} for Mek {actor}: {reason}");
        }
    }
    let mut best = (0., vec![]);
    if clear {
        let v = state.others.iter().find(|u| u.id == EntityId(actor))
            .and_then(|u| u.body.vehicle()).ok_or("no turret actor")?;
        if !bot_sim::vehicles::rules::can_fire(v)
            || ![&v.turret, &v.turret2].into_iter().flatten().any(|t| t.jammed) {
            return Err("no jammed turret".into());
        }
        // Apply the same prior as ground_playout::rank(Action::Clear).
        // Repair and firing are mutually exclusive.
        best = (3.5, vec!["J1".to_owned()]);
    }
    for (&(id, _), options) in &mut plans {
        let capacity = state
            .others
            .iter()
            .find(|u| u.id.0 == id)
            .map(|u| match &u.body {
                Body::Infantry(p) => {
                    f64::from(p.men) * f64::from(p.damage_divisor.0) / f64::from(p.damage_divisor.1)
                }
                Body::BattleArmor(s) => s
                    .suits
                    .iter()
                    .filter(|t| t.section.internal > 0)
                    .map(|t| f64::from(t.section.armor) + f64::from(t.section.internal))
                    .sum::<f64>(),
                _ => (1..=7)
                    .filter_map(|n| u.body.location(n).and_then(|l| u.body.section(l)))
                    .map(|a| f64::from(a.armor) + f64::from(a.internal))
                    .fold(0., f64::max),
            })
            .unwrap_or(f64::INFINITY);
        if let Some(both) = options.iter().position(|o| o.key == "B0") {
            let arm = |key| options.iter().find(|o| o.key == key);
            if let (Some(left), Some(right)) = (arm("B1"), arm("B2")) {
                // Both rolls can injure the host but detachment is valuable only once.
                options[both].value = left.value + right.value - 12. * left.probability * right.probability;
            } else {
                eprintln!("skipped two-arm brush for Mek {actor}: missing arm");
                options.remove(both);
            }
        }
        let efficiency = |o: &Offer| o.value / if single { 1. } else { 1. + f64::from(o.heat) };
        options.sort_by(|a, b| efficiency(b).total_cmp(&efficiency(a)));
        // A prone biped can use a supporting arm or the other arm, never both.
        // Evaluate each choice together with its compatible torso weapons (Core p.67).
        for support in 0..=usize::from(prone && !physical && !single) {
            let mut used = HashMap::<i32, u32>::new();
            let mut picked = vec![];
            let mut value = 0.;
            let mut left = budget;
            let mut remaining = capacity;
            for o in options.iter() {
                if (support == 0 && o.key.starts_with('L'))
                    || (support == 1 && o.key.starts_with('R'))
                {
                    continue;
                }
                if o.key.starts_with('S') {
                    if o.heat <= budget && o.spend <= o.rounds {
                        let alone = o.value - 0.26 * f64::from(o.heat.saturating_sub(cool)).powi(2);
                        if alone > best.0 {
                            best = (alone, vec![o.index.to_string()]);
                        }
                    }
                    continue;
                }
                if o.value <= 0. || o.heat > left || picked.iter().any(|x: &&Offer| x.key == o.key)
                {
                    continue;
                }
                let spent = used.entry(o.bin).or_default();
                if o.spend > o.rounds.saturating_sub(*spent) {
                    continue;
                }
                let excess = |spent: u16| f64::from(spent.saturating_sub(cool)).powi(2);
                let hot = 0.26 * (excess(budget - left + o.heat) - excess(budget - left));
                let fraction = if physical || o.expected <= 0. {
                    1.
                } else {
                    (remaining / o.expected).min(1.)
                };
                let marginal = (o.value + o.cost) * fraction - o.cost - hot;
                if marginal <= 0. {
                    continue;
                }
                remaining = (remaining - o.expected).max(0.);
                *spent += o.spend;
                left -= o.heat;
                value += marginal;
                picked.push(&*o);
                if single {
                    break;
                }
            }
            if value > best.0 {
                best = (
                    value,
                    picked.into_iter().map(|o| o.index.to_string()).collect(),
                );
            }
        }
    }
    Ok((
        best.0,
        format!(
            "PICK\t{actor}\t{}",
            if best.1.is_empty() {
                "-".to_owned()
            } else {
                best.1.join(",")
            }
        ),
    ))
}

#[test]
fn exported_sheets() {
    let Some(oracle) = std::env::var_os("TARGET_ORACLE") else {
        return;
    };
    let root = std::path::Path::new(&oracle)
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("sheets");
    for flag in 0..=1 {
        let raw = std::fs::read_to_string(root.join(format!("sheets-{flag}.tsv"))).unwrap();
        let state = wire::read(&raw, &[EntityId(101)]).unwrap();
        assert_eq!(state.others.len(), 4);
        // A VTOL at +1 covers the upper half of a standing Mek. At +2 it clears it.
        let mut contacts = Vec::new();
        let flat = Board::new_flat(14, 14);
        movement_sheets(&raw, &[101], &flat, &mut contacts).unwrap();
        assert!(contacts[1].blocks);
        contacts.clear();
        movement_sheets(
            &raw.replace("elev=1\t", "elev=2\t"),
            &[101],
            &flat,
            &mut contacts,
        )
        .unwrap();
        assert!(!contacts[1].blocks);
        for u in &state.others[..2] {
            use rules::forecast;
            let guns = forecast::Battery::from_sheet(u);
            let threat = forecast::choose(
                &Board::new_flat(14, 14),
                u,
                &guns,
                (Coord::new(5, 10), bot_sim::bld6::GROUND),
                false,
                0,
                |_| false,
            )
            .unwrap();
            assert!(threat.expected > 0.);
        }
        use rules::resolve::{critical, Critical::*, Power};
        let board = Board::new_flat(14, 14);
        let actor = Coord::new(5, 9);
        let mut count = [0; 2];
        for row in std::fs::read_to_string(root.join(format!("cases-{flag}.tsv")))
            .unwrap()
            .lines()
        {
            let mut columns = row.split('\t');
            let kind = columns.next().unwrap();
            let v: Vec<i32> = columns.map(|s| s.parse().unwrap()).collect();
            let u = state.others.iter().find(|u| u.id.0 == v[0]).unwrap();
            match kind {
                "view" => {
                    let front = bot_sim::los::firing_arc(actor, v[1] as u8, 0, u.pose.hex.unwrap())
                        == bot_sim::los::Arc::Front;
                    let visible = bot_sim::los::target_los(&board, actor, false, u.pose).has_los;
                    assert_eq!([front as i32, visible as i32], v[2..], "{row}");
                    count[0] += 1;
                }
                "crit" => {
                    let loc = u.body.location(v[1] as u8).unwrap();
                    let got = critical(u, loc, v[2] as u8, Power::CombustionOrFuelCell, false);
                    let codes = [
                        Driver,
                        JamWeapon,
                        Weapon,
                        Stabiliser,
                        Sensor,
                        Commander,
                        Crew,
                        Stun,
                        Cargo,
                        Engine,
                        Fuel,
                        Ammo,
                        JamTurret,
                        LockTurret,
                        Turret,
                        Copilot,
                        Pilot,
                        Rotor,
                        LostRotor,
                        FlightStabiliser,
                    ];
                    assert_eq!(got, v[3].try_into().ok().map(|i: usize| codes[i]), "{row}");
                    count[1] += 1;
                }
                _ => panic!("{row}"),
            }
        }
        assert_eq!(count, [24, 110]);
        assert_eq!(state.options.tacops_vehicle_effective, flag == 1);
        for u in &state.others {
            let frame=format!("TARGETS\t1\t101\tFIRE\t4\t0\nM1\t101\t0\n{raw}O1\t{}\t500\t5\t1\tW0\t1\t4\t-1\t0\t0\nEND\n",u.id.0);
            assert_eq!(attack(&frame).unwrap(), "PICK\t101\t0");
        }
        assert!(wire::read(&raw.replace("bin=2", "bin=999"), &[EntityId(101)]).is_err());
    }
}

#[test]
fn final_enemy() {
    let frame="TARGETS\t1\t99\tFIRE\t5\t0\nM1\t99\t0\nUNITS\t1\nU1\t500\tinfantry\towner=4\tteam=1\tdesign=61\tkg=1000\tgun=4\tpilot=5\tx=0\ty=1\tface=0\telev=0\theight=0\tbase=1\tmp=1\tjump=0\ttravel=MOVE_NONE\tspent=0\tdelta=0\tmoved=0\tinitial=28\tmen=20\tstrength=20\tarmor=61\tnum=1\tden=1\tmech=0\tdug=0\tcover=0\tweapons=0\tbins=0\nO1\t500\t700\t6\t1\tW3\t1\t3\t2\t1\t1\nO1\t500\t500\t6\t1\tW4\t1\t3\t2\t1\t1\nEND\n";
    assert_eq!(attack(frame).unwrap(), "PICK\t99\t0");
    assert_eq!(attack(&frame.replace("team=1", "team=0")).unwrap(), "PICK\t99\t-");
    for bad in ["team=2", "team=1\tteam=1"] {
        assert!(attack(&frame.replace("team=1", bad)).is_err())
    }
    assert!(attack(&frame.replace("weapons=0", "weapons=1")).is_err());
    assert!(attack(&frame.replace("UNITS\t1", "UNITS\t2")).is_err());
}

#[test]
fn attached_squad_is_only_a_brush_target_for_its_host() {
    let sheet = "UNITS\t1\nU1\t5\tba\towner=2\tteam=1\tdesign=61\tkg=1000\tgun=4\tpilot=5\tx=0\ty=1\tface=0\telev=0\theight=0\tbase=1\tmp=1\tjump=3\ttravel=MOVE_NONE\tspent=0\tdelta=0\tmoved=1\tsuits=1\tstrength=1\tanti=1\tmovement=61\tweapons=0\tbins=0\nL1\t5\t1\toa=10\ta=10\ttype=28\toi=1\ti=1\tbreach=0\tfire=0\tdead=0\tpending=0\tstab=0\tdisabled=0\n";
    let link = "A1\t5\t1\tkind=swarm\tround=0\tphase=\n";
    let pick = |actor, phase, link, rows: &str| {
        attack(&format!("TARGETS\t1\t{actor}\t{phase}\t10\t0\nM1\t1\t0\nM1\t2\t0\nM1\t3\t1\n{sheet}{link}{rows}END\n")).unwrap()
    };
    let shot = "O1\t5\t500\t4\t0\tW5\t1\t0\t-1\t0\t0\n";
    let valid = "O1\t3\t500\t4\t0\tW5\t1\t1\t-1\t0\t0\n";
    let brush = "O1\t5\t500\t4\t0\tB1\t1\t0\t-1\t0\t0\n";
    assert_eq!(pick(1, "FIRE", link, &format!("{}{valid}", shot.repeat(12))), "PICK\t1\t12");
    assert_eq!(pick(2, "FIRE", link, shot), "PICK\t2\t-");
    assert_eq!(pick(1, "FIRE", "", shot), "PICK\t1\t0");
    assert_eq!(pick(2, "PHYS", link, brush), "PICK\t2\t-");
    assert_eq!(pick(1, "PHYS", "", brush), "PICK\t1\t-");
    for key in ["P1", "K1", "B0"] {
        assert_eq!(pick(1, "PHYS", link, &format!("{}{brush}", brush.replace("B1", key))), "PICK\t1\t1");
    }
    let both = format!("{brush}{}{}", brush.replace("B1", "B2"), brush.replace("B1", "B0"));
    assert_eq!(pick(1, "PHYS", link, &both), "PICK\t1\t2");
    let bad = valid.replace("W5", "P1");
    assert_eq!(pick(2, "FIRE", link, &format!("{bad}{valid}")), "PICK\t2\t1");
}

#[test]
fn detailed_and_rough_targets_share_a_large_menu() {
    let mut s = "TARGETS\t1\t400\tFIRE\t10\t0\nM1\t400\t0\nR1\t700\t1\nUNITS\t1\n".to_string();
    for i in 0..300 {
        s.push_str(&format!("U1\t{i}\tinfantry\towner=4\tteam=1\tdesign=61\tkg=1000\tgun=4\tpilot=5\tx=0\ty=1\tface=0\telev=0\theight=0\tbase=1\tmp=1\tjump=0\ttravel=MOVE_NONE\tspent=0\tdelta=0\tmoved=0\tinitial=28\tmen=20\tstrength=20\tarmor=61\tnum=1\tden=1\tmech=0\tdug=0\tcover=0\tweapons=0\tbins=0\n"));
    }
    s.push_str("O1\t299\t700\t6\t1\tW3\t1\t3\t-1\t0\t0\nO1\t700\t100\t6\t1\tW3\t1\t3\t-1\t0\t0\nEND\n");
    assert_eq!(attack(&s).unwrap(), "PICK\t400\t0");
    assert_eq!(attack(&s.replace("\t100\t6", "\t9000\t6")).unwrap(), "PICK\t400\t1");
    // A top or bottom aspect on a rough target needs no fictional armor table.
    assert_eq!(attack(&s.replace("\t100\t6", "\t9000\t6").replace("W3\t1", "W3\t0")).unwrap(), "PICK\t400\t1");
    assert!(attack(&s.replace("R1\t700", "R1\t299")).is_err());
}
