//! First mixed round. Plans use the observer's public sheets; no controller identity or private order.
use super::{
    forecast::{self, Battery, Forecast, GroupGun},
    resolve::{self, FollowUp, Group, Power},
    weapons,
};
use crate::{
    displace::{self, Displaced},
    hex::{Board, Coord},
    los::{self, Arc},
    mech::{Mech, MoveMode},
    movement::MoveCandidate,
    rng::Rng,
    unit::*,
};

#[derive(Clone)]
pub struct Encounter {
    pub sheets: MixedState,
    pub guns: Vec<Battery>,
    ids: Vec<i32>,
    friendly: Option<Vec<bool>>,
    /// First moves the sheets suggest, for the search's own menu.
    pub offers: Vec<(usize, MoveCandidate)>,
    /// Hexes that others stand in, and whether they are the enemy's.
    pub blocked: Vec<(Coord, bool)>,
    /// `other_fire` counts what the enemy's Meks could do to our other units too.
    pub both: bool,
}

impl Encounter {
    /// movement_state remaps teams by initiative observer. Freeze relative
    /// allegiance before that remap, independent of which seat is playing.
    pub fn bind(mut self, roster: &[Mech]) -> Self {
        self.friendly = Some(roster.iter().map(|m| m.team == 0).collect());
        self
    }
    /// The same with some of our own units already where they would go now. They do not move again this round.
    pub fn committed(&self, board: &Board, mechs: &[Mech], who: impl Fn(EntityId) -> bool) -> Self {
        let mut after = self.clone();
        for order in declare(board, mechs).0 {
            let u = &mut after.sheets.others[order.unit];
            if u.team != 0 || u.mobility.moved || !who(u.id) { continue; }
            if let Action::Shoot(plan) = &order.action {
                if plan.pose.hex != u.pose.hex {
                    let leaps = forecast::leaps(u);
                    u.pose = plan.pose;
                    u.mobility.hexes_moved = plan.distance;
                    if leaps { u.mobility.mode = Travel::Jump; }
                }
            }
        }
        for u in &mut after.sheets.others {
            if u.team == 0 && who(u.id) { u.mobility.moved = true; }
        }
        after
    }
    /// A bridge has two places. Full sheets supply the occupied interval
    /// of each vehicle, infantry platoon or flying unit, relative to the hex.
    pub fn clear_on(&self, board: &Board, actor: &Mech, m: &MoveCandidate) -> bool {
        if board.spans().is_empty() || !crate::bldbridge6::enabled() || actor.walk_on != 0 {
            return self.clear(actor, m);
        }
        let free = |at: Coord, stand: u8, end: bool| {
            let h = board.site(at);
            if !crate::bldbridge6::is_bridge(h) {
                return !self.blocked.iter().any(|&(c, enemy)| at == c && (end || enemy));
            }
            let low = if stand == crate::bld6::DECK { i16::from(h.bld.deck) } else { -i16::from(h.water) };
            let high = low + if stand == crate::bld6::UNDER { 1 } else { i16::from(actor.height_levels()) - 1 };
            !self.sheets.others.iter().any(|u| u.alive && !u.doomed && u.pose.hex == Some(at)
                && (end || u.team != 0) && self.sheets.attachment(u.id).is_none()
                && u.pose.elevation <= high && u.pose.elevation + i16::from(u.pose.height) >= low)
        };
        (m.dest == actor.pos && m.x6().stand == actor.x6().stand || free(m.dest, m.x6().stand, true))
            && (m.mode == MoveMode::Jump || crate::bldmove6::stages(board, actor, m).iter().all(|s| free(s.hex, s.stand, false)))
    }

    /// Nobody ends in another unit's hex or passes an enemy's on the ground.
    pub fn clear(&self, actor: &Mech, m: &MoveCandidate) -> bool {
        (m.dest == actor.pos || !self.blocked.iter().any(|b| b.0 == m.dest))
            && (m.mode == MoveMode::Jump
                || m.run_path
                    .entries(actor.pos, actor.facing, m.attempt_stand)
                    .all(|(at, _)| !self.blocked.contains(&(at, true))))
    }
    /// `OtherUnit::team` of those that fight beside the Meks of `team`.
    pub fn beside(&self, mechs: &[Mech], team: u8) -> u8 {
        u8::from(!mechs.iter().enumerate().any(|(k, m)| m.team == team && self.ours(k, m)))
    }

    /// Each other unit that a blast reaches, whether it is one of `team`'s side, and its loss in points or men. The server asks for the level
    /// of the hex struck within the unit's own height, where a Mek may also stand a level higher.
    pub fn struck<'a>(&'a self, board: &'a Board, mechs: &[Mech], team: u8, blast: crate::area6::Blast) -> impl Iterator<Item = (bool, f32)> + 'a {
        let side = self.beside(mechs, team);
        let base = board.in_bounds(blast.center).then(|| i32::from(board.get(blast.center).elevation));
        self.sheets.others.iter().filter(|u| u.alive && !u.doomed).filter_map(move |u| {
            let at = u.pose.hex.filter(|&p| board.in_bounds(p))?;
            let points = match blast.center.distance(at) { 0 => blast.damage, 1 => blast.ring, _ => 0 };
            let end = super::sight(i32::from(board.get(at).elevation), u.pose);
            (points > 0 && (end.base..=end.top).contains(&base?)).then(|| {
                let open = weapons::open(board.get(at)) && los::pose_stand(board, at, u.pose.elevation) != crate::bld6::INSIDE;
                (u.team == side, weapons::blast(u, points.into(), open))
            })
        })
    }
    fn ours(&self, k: usize, m: &Mech) -> bool {
        self.friendly.as_ref().map_or(m.team == 0, |mask| mask.get(k) == Some(&true))
    }
    pub fn new(state: &MixedState, ids: &[i32], rows: &[String]) -> Result<Self, &'static str> {
        let mut guns: Vec<_> = state.others.iter().map(Battery::from_sheet).collect();
        let mut seen = std::collections::HashSet::new();
        for line in rows {
            let ["RT1", id, key, points, leg, swarm, ranges] =
                line.split('\t').collect::<Vec<_>>()[..]
            else {
                return Err("RT1 fields");
            };
            let id = EntityId(id.parse().map_err(|_| "RT1 id")?);
            let key: i32 = key.parse().map_err(|_| "RT1 equipment")?;
            if !seen.insert((id, key)) {
                return Err("duplicate return profile");
            }
            let i = state
                .others
                .iter()
                .position(|u| u.id == id)
                .ok_or("unknown RT1 actor")?;
            let u = &state.others[i];
            let gun = &mut guns[i];
            let points: u32 = points.parse().map_err(|_| "RT1 damage")?;
            let leg: u32 = leg.parse().map_err(|_| "RT1 leg")?;
            let swarm: u32 = swarm.parse().map_err(|_| "RT1 swarm")?;
            if points > 100_000 || leg > 200 || swarm > 1000 {
                return Err("RT1 limit");
            }
            let (equipment, count) = match &u.body {
                Body::Infantry(p) if key == -1 => (
                    None,
                    u8::try_from(p.shooting_strength).map_err(|_| "platoon too large")?,
                ),
                Body::BattleArmor(s) if key == -2 && points == 0 && ranges == "0" => {
                    if s.anti_mek {
                        gun.leg = leg;
                        gun.swarm = swarm;
                    }
                    continue;
                }
                Body::BattleArmor(s) if key >= 0 => {
                    let w = u
                        .mounts
                        .iter()
                        .find(|w| w.id.0 == key as u32)
                        .ok_or("missing BA mount")?;
                    if w.fired || w.spent || w.state.disabled || w.state.jammed || w.state.destroyed
                    {
                        continue;
                    }
                    (
                        Some(w.id),
                        s.shooting_strength.min(w.suit_mask.count_ones() as u8),
                    )
                }
                _ => return Err("RT1 unit kind"),
            };
            if leg != 0 || swarm != 0 {
                return Err("RT1 attack fields");
            }
            let range = ranges
                .split(',')
                .map(|v| v.parse().map_err(|_| "RT1 bracket"))
                .collect::<Result<Vec<i32>, _>>()?;
            if range.len() > 81 || range.iter().any(|&n| n < -10) {
                return Err("RT1 range");
            }
            gun.groups.push(GroupGun {
                equipment,
                count,
                points_milli: points,
                range,
            });
        }
        Ok(Self {
            sheets: state.clone(),
            guns,
            ids: ids.to_vec(),
            friendly: None,
            offers: Vec::new(),
            blocked: Vec::new(),
            both: false,
        })
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Shoot(Forecast),
    Charge {
        origin: Coord,
        direction: u8,
        steps: u8,
        tn: i32,
    },
    Leg {
        tn: i32,
        points: u32,
    },
    Attach {
        tn: i32,
        points: u32,
    },
    Swarm {
        points: u32,
    },
}

#[derive(Clone, Debug)]
pub struct Order {
    pub unit: usize,
    pub victim: usize,
    pub value: f32,
    pub action: Action,
    pub target_hex: Coord,
    /// The shot goes at a unit that is no Mek. The order only says where the shooter stands.
    pub elsewhere: bool,
}
#[derive(Default)]
pub struct Orders(pub Vec<Order>);
#[derive(Default)]
pub struct Charges {
    pending: Vec<(OtherUnit, Order)>,
    /// Points that our Meks could expect at other units above what they expect from their volleys at Meks.
    pub fire: f32,
}

#[derive(Default)]
pub struct Aftermath {
    pub survivors: Vec<OtherUnit>,
    pub links: Vec<Attachment>,
    /// An attached squad's next shot remains a threat, never immediate damage.
    pub pending_swarm: f32,
}

/// Compute.getLegAttackBaseToHit / getSwarmMekBaseToHit use phase shooting strength.
pub fn anti_mek_numbers(
    pilot: i32,
    strength: u8,
    prone: bool,
    immobile: bool,
) -> Option<(i32, i32)> {
    if strength == 0 {
        return None;
    }
    let adjust = 2 * i32::from(prone) + 4 * i32::from(immobile);
    Some((
        pilot
            + match strength {
                1 => 7,
                2 => 5,
                3 => 2,
                _ => 0,
            }
            - adjust,
        pilot + if strength >= 4 { 2 } else { 5 } - adjust,
    ))
}

fn shot_value(
    board: &Board,
    mechs: &[Mech],
    unit: &OtherUnit,
    battery: &Battery,
    victim: &Mech,
    occupied: impl Fn(Coord) -> bool,
) -> Option<(f32, Action)> {
    let plan = forecast::choose_in(
        board,
        mechs,
        unit,
        battery,
        crate::bld6::place(victim),
        victim.prone,
        victim.tmm(),
        &occupied,
    )?;
    let mut best = (plan.expected, Action::Shoot(plan));
    let start = unit.pose.hex?;
    let range = start.distance(victim.pos);
    let pilot = i32::from(unit.piloting.unwrap_or(5));
    let moved = unit.mobility.moved;
    let mp = if moved {
        0
    } else {
        i32::from(unit.mobility.current_mp)
    };
    match &unit.body {
        Body::Ground(_, v)
            if !moved
                && !v.motive.immobilised
                && !v.motive.pending_immobilisation
                && !v.engine_hit
                && v.crew.stunned_turns == 0
                && !v.hull_down
                && !victim.prone
                && range >= 2
                && range <= mp =>
        {
            let mut at = start;
            let direction = unit.pose.facing;
            for step in 1..=range {
                let to = at.neighbor(direction);
                if !board.in_bounds(to)
                    || !forecast::free(board, to)
                    || board.get(to).elevation != board.get(at).elevation
                {
                    break;
                }
                if step == range && to == victim.pos {
                    let tn = pilot + pilot
                        - if victim.is_immobile() {
                            4
                        } else {
                            i32::from(victim.piloting)
                        }
                        + 1
                        + victim.tmm();
                    let (out, back) =
                        charge_damage(unit.mass_kg, victim.tonnage, step as u8, false);
                    let value = forecast::chance(tn) * (out as f32 - back as f32);
                    if value > best.0 {
                        best = (
                            value,
                            Action::Charge {
                                origin: at,
                                direction,
                                steps: step as u8,
                                tn,
                            },
                        );
                    }
                }
                if occupied(to) {
                    break;
                }
                at = to;
            }
        }
        Body::BattleArmor(s)
            if s.anti_mek
                && battery.leg >= 4
                && s.shooting_strength > 0
                && (range <= mp || !moved && range <= i32::from(unit.mobility.jump_mp))
                && board.get(victim.pos).water == 0 =>
        {
            let mut at = start;
            // A squad that can jump there needs no clear way.
            let leap = !moved && range <= i32::from(unit.mobility.jump_mp);
            for _ in 0..if leap { 0 } else { range } {
                let to = at.neighbor(at.direction_to(victim.pos));
                if !board.in_bounds(to)
                    || !forecast::free(board, to)
                    || board.get(to).elevation != board.get(at).elevation
                    || (to != victim.pos && occupied(to))
                {
                    return Some(best);
                }
                at = to;
            }
            let (leg, swarm) = anti_mek_numbers(
                pilot,
                s.shooting_strength,
                victim.prone,
                victim.is_immobile(),
            )?;
            // Compute.getAntiMekMods adds the target's earned movement to both
            // attacks. The immobile adjustment is already in anti_mek_numbers.
            let motion = victim.earned_tmm();
            let (leg, swarm) = (leg + motion, swarm + motion);
            let leg_value = forecast::chance(leg) * (battery.leg as f32 + 4.);
            let swarm_value = forecast::chance(swarm) * (battery.swarm as f32 + 3.) * 0.8;
            if leg_value > best.0 {
                best = (
                    leg_value,
                    Action::Leg {
                        tn: leg,
                        points: battery.leg,
                    },
                );
            }
            if swarm_value > best.0 {
                best = (
                    swarm_value,
                    Action::Attach {
                        tn: swarm,
                        points: battery.swarm,
                    },
                );
            }
        }
        _ => {}
    }
    Some(best)
}

// Compute.getEarnedTargetMovementModifier counts moving and hovering VTOLs
// once, including a landing. Non-Mek movement has a further band at 25.
fn other_motion(u: &OtherUnit, distance: u16, displaced: bool, jumped: bool) -> i32 {
    let air = matches!(&u.body, Body::Vtol(_, f)
        if f.airborne || displaced || u.mobility.mode != Travel::Stationary);
    MoveCandidate::tmm_for(MoveMode::Walk, distance.min(255) as u8)
        + i32::from(distance >= 25)
        + i32::from(air || jumped || u.mobility.mode == Travel::Jump)
}

/// Freeze the target, movement and declarations before the Mek volley. A physical
/// charge is resolved only if the target is still in the declared hex.
pub fn declare(board: &Board, mechs: &[Mech]) -> Orders {
    let Some(context) = &board.encounter else {
        return Orders::default();
    };
    let state = &context.sheets;
    let mut orders = Vec::new();
    let mut occupied: Vec<_> = mechs
        .iter()
        .filter(|m| m.alive)
        .map(|m| m.pos)
        .chain(
            state
                .others
                .iter()
                .filter(|u| u.alive && !matches!(&u.body,Body::Vtol(_,f) if f.airborne))
                .filter_map(|u| u.pose.hex),
        )
        .collect();
    for (i, u) in state.others.iter().enumerate() {
        if !u.alive || u.doomed {
            continue;
        }
        let enemy = u.team == 1;
        let mut best: Option<Order> = None;
        // A swarmer follows its host. A vehicle has a full sheet but no Mek
        // slot. Keep its attack out of the Mek packet resolver.
        if let Some(link) = state.attachment(u.id).filter(|l| l.connection == Connection::Swarm) {
            if let Some(host) = state.others.iter().find(|t| t.id == link.host) {
                if host.alive && !host.doomed && host.team != u.team && matches!(host.body, Body::Ground(..) | Body::Vtol(..)) {
                    if let Some(at) = host.pose.hex.filter(|&at| board.in_bounds(at)) {
                        let points = context.guns[i].swarm;
                        orders.push(Order { unit: i, victim: usize::MAX, value: points as f32,
                            action: Action::Swarm { points }, target_hex: at, elsewhere: true });
                    }
                }
                continue;
            }
        }
        // Tanks, squads and platoons of either side draw fire too, or every Mek would face all of them alone.
        if state.attachment(u.id).is_none() {
            for t in state.others.iter().filter(|t| t.team != u.team && t.alive && !t.doomed && state.attachment(t.id).is_none()) {
                let Some(at) = t.pose.hex else { continue };
                let tmm = other_motion(t, t.mobility.hexes_moved, false, false);
                let Some(plan) = forecast::choose_in(board, mechs, u, &context.guns[i], (at, los::pose_stand(board, at, t.pose.elevation)), false, tmm, |to| occupied.contains(&to)) else { continue };
                if plan.expected > 0. && best.as_ref().is_none_or(|b| plan.expected > b.value) {
                    best = Some(Order { unit: i, victim: usize::MAX, value: plan.expected, action: Action::Shoot(plan), target_hex: at, elsewhere: true });
                }
            }
        }
        for (k, m) in mechs.iter().enumerate().filter(|(k, m)| {
            context.ours(*k, m) == enemy
                && m.alive
                && board.in_bounds(m.pos)
        }) {
            let battery = &context.guns[i];
            let (value, action) = if let Some(link) = state.attachment(u.id) {
                if context.ids.get(k) != Some(&link.host.0) || link.connection != Connection::Swarm
                {
                    continue;
                }
                (
                    battery.swarm as f32,
                    Action::Swarm {
                        points: battery.swarm,
                    },
                )
            } else if !enemy {
                // Our own others shoot as the same generic model does. Nobody plans a charge or a swarm for them.
                let Some(plan) = forecast::choose_in(board, mechs, u, battery, crate::bld6::place(m), m.prone, m.tmm(), |to| occupied.contains(&to)) else { continue };
                (plan.expected, Action::Shoot(plan))
            } else {
                let Some(pick) = shot_value(board, mechs, u, battery, m, |to| occupied.contains(&to))
                else {
                    continue;
                };
                pick
            };
            if matches!(action, Action::Attach { .. })
                && (state
                    .links
                    .iter()
                    .any(|l| context.ids.get(k) == Some(&l.host.0))
                    || orders.iter().any(|p: &Order| {
                        p.victim == k && matches!(p.action, Action::Attach { .. })
                    }))
            {
                continue;
            }
            if best.as_ref().is_none_or(|b| value > b.value) {
                best = Some(Order {
                    unit: i,
                    victim: k,
                    value,
                    action,
                    target_hex: m.pos,
                    elsewhere: false,
                })
            }
        }
        if let Some(order) = best {
            match &order.action {
                Action::Shoot(p) => {
                    if let Some(at) = p.pose.hex {
                        occupied.push(at)
                    }
                }
                Action::Charge { origin, .. } => occupied.push(*origin),
                _ => {}
            }
            orders.push(order);
        }
    }
    // A host may itself move in the forecast, even if it followed the
    // squad in sheet order. Never use the rider's old location.
    for i in 0..orders.len() {
        let rider = &orders[i];
        if !rider.elsewhere || !matches!(rider.action, Action::Swarm { .. }) { continue; }
        let Some(link) = state.attachment(state.others[rider.unit].id) else { continue };
        let next = orders.iter().find(|o| state.others[o.unit].id == link.host).and_then(|o| match &o.action {
            Action::Shoot(p) => p.pose.hex,
            Action::Charge { origin, .. } => Some(*origin),
            _ => None,
        });
        if let Some(at) = next { orders[i].target_hex = at; }
    }
    Orders(orders)
}

impl Orders {
    pub fn fire(self, board: &Board, mechs: &mut [Mech], rng: &mut Rng) -> Charges {
        let Some(context) = &board.encounter else {
            return Charges::default();
        };
        let mut charges = Vec::new();
        for plan in self.0.into_iter().filter(|plan| !plan.elsewhere) {
            let victim = &mut mechs[plan.victim];
            if !victim.alive {
                continue;
            }
            let mut unit = context.sheets.others[plan.unit].clone();
            match &plan.action {
                Action::Shoot(order) => forecast::play(board, &mut unit, victim, order, rng),
                Action::Charge { .. } => charges.push((unit, plan)),
                Action::Leg { tn, points } => {
                    if i32::from(rng.roll_2d6()) >= *tn {
                        resolve::leg_attack(board, victim, Arc::Front, *points - 4, 0, rng);
                    }
                }
                Action::Attach { tn, .. } => {
                    if i32::from(rng.roll_2d6()) >= *tn {
                        // Attachment itself causes no damage. Its first follow-up occurs next firing phase.
                        charges.push((unit, plan));
                    }
                }
                Action::Swarm { points } => resolve::swarm_damage(board, victim, *points, rng),
            }
        }
        Charges { pending: charges, fire: 0. }
    }
}

pub fn charge_damage(kg: u32, tons: u8, steps: u8, wet: bool) -> (u32, u32) {
    resolve::charge(
        kg,
        u32::from(tons) * 1000,
        MoveCandidate::tmm_for(MoveMode::Walk, steps) as u8,
        wet,
    )
}

/// Keep surviving chargers, their self-damage and new swarm links in the branch only.
impl Charges {
    pub fn finish(self, board: &mut Board, mechs: &mut [Mech], rng: &mut Rng) -> Aftermath {
        let mut after = Aftermath::default();
        for (mut unit, order) in self.pending {
            let k = order.victim;
            if !mechs[k].alive {
                continue;
            }
            match order.action {
                Action::Charge {
                    origin,
                    direction,
                    steps,
                    tn,
                } => {
                    unit.pose.hex = Some(origin);
                    unit.mobility.hexes_moved = u16::from(steps);
                    unit.mobility.mp_spent = u16::from(steps);
                    unit.mobility.moved = true;
                    if mechs[k].pos != order.target_hex {
                        // Stock vehicle charges advance into the vacated hex. Core p.78 applies to Meks.
                        unit.pose.hex = Some(order.target_hex);
                    } else if i32::from(rng.roll_2d6()) >= tn {
                        // TWGameManager.resolveChargeDamage tests motive even if no self-hit group rolls it.
                        if let Body::Ground(d, v) = &mut unit.body {
                            let effective = board
                                .encounter
                                .as_ref()
                                .unwrap()
                                .sheets
                                .options
                                .tacops_vehicle_effective;
                            let grade =
                                super::grade(*d, 0, effective, false, false, rng.roll_2d6());
                            super::movement_damage(&mut v.motive, unit.mobility.base_mp, grade);
                        }
                        let (mut out, mut back) = charge_damage(
                            unit.mass_kg,
                            mechs[k].tonnage,
                            steps,
                            board.get(origin).water > 0,
                        );
                        while back > 0 && !unit.doomed {
                            let n = back.min(5);
                            let _ = resolve::group(
                                &mut unit,
                                &Group {
                                    side: 1,
                                    points: n,
                                    physical: true,
                                    armored_motive: false,
                                    power: Power::Other,
                                    cargo: false,
                                    effective: board
                                        .encounter
                                        .as_ref()
                                        .unwrap()
                                        .sheets
                                        .options
                                        .tacops_vehicle_effective,
                                },
                                rng,
                            );
                            back -= n;
                        }
                        let side = los::hit_arc(mechs[k].pos, mechs[k].facing, origin);
                        while out > 0 && mechs[k].alive {
                            let n = out.min(5);
                            resolve::incoming(board, &mut mechs[k], side, &[n], false, rng);
                            out -= n;
                        }
                        let moved = !mechs[k].alive
                            || displace::displace(
                                board,
                                mechs,
                                k,
                                direction,
                                Some(2),
                                false,
                                false,
                                rng,
                            ) != Displaced::Prohibited;
                        crate::combat::resolve_deferred_consciousness(&mut mechs[k],rng);
                        if moved && !unit.doomed {
                            unit.pose.hex = Some(order.target_hex);
                        }
                    }
                }
                Action::Attach { points, .. } if mechs[k].pos == order.target_hex => {
                    unit.pose.hex = Some(order.target_hex);
                    if !mechs[k].prone {
                        after.links.push(Attachment {
                            rider: unit.id,
                            host: EntityId(board.encounter.as_ref().unwrap().ids[k]),
                            connection: Connection::Swarm,
                            since_round: 0,
                            since_phase: "FIRING".into(),
                            exposure: vec![],
                            blocked: vec![],
                        });
                        after.pending_swarm += points as f32 + 3.;
                    }
                }
                _ => continue,
            }
            if !unit.doomed {
                after.survivors.push(unit);
            }
        }
        after
    }
}

/// TWGameManager's airborne-vehicle handler, normal gravity and standard ground map.
pub fn flight_effect(board: &Board, u: &mut OtherUnit, effect: FollowUp, rng: &mut Rng) -> u32 {
    let Some(at) = u.pose.hex else { return 0 };
    let Body::Vtol(_, flight) = &u.body else {
        return 0;
    };
    if !flight.airborne || flight.crashed_this_turn || !board.in_bounds(at) {
        return 0;
    }
    let h = board.get(at);
    let roof = i16::from(h.building_height).min(u.pose.elevation).max(0);
    let fall = u.pose.elevation - roof;
    if fall <= 0 {
        return 0;
    }
    let pilot = i32::from(u.piloting.unwrap_or(5));
    if effect == FollowUp::PilotCheck && i32::from(rng.roll_2d6()) >= pilot {
        return 0;
    }
    let crash = match effect {
        FollowUp::Crash => true,
        FollowUp::ForcedLanding => {
            h.woods > 0
                || h.water > 0
                || h.mud
                || h.rubble
                || h.magma > 0
                || i32::from(rng.roll_2d6()) < pilot + 4
        }
        FollowUp::PilotCheck => true,
        _ => return 0,
    };
    u.pose.elevation = roof;
    if let Body::Vtol(_, flight) = &mut u.body {
        flight.airborne = false;
        flight.pending_crash = false;
        flight.crashed_this_turn = crash;
    }
    if !crash {
        return 0;
    }
    if roof == 0 && h.water > 0 && (h.ice.is_none() || rng.d6() > 3) {
        u.doomed = true;
        return 0;
    }
    // CoreRulesCharts.getFacingForFall returns 3 on a one and 0 otherwise.
    let side = if rng.d6() == 1 { 4 } else { 1 };
    let mut left = ((u.mass_kg + 5000) / 10000) * (fall as u32 + 1);
    let mut applied = 0;
    while left > 0 && !u.doomed {
        let n = left.min(5);
        // A rotor-loss crash rerolls rotor hits, without changing the remaining packet.
        let before = *rng;
        let roll = rng.roll_2d6();
        let turrets = u.body.vehicle().unwrap().turret.is_some() as u8;
        let hit = super::vehicle_hit(true, turrets, side, roll, 1, false);
        if hit.index == 5 && effect != FollowUp::PilotCheck {
            continue;
        }
        *rng = before;
        let Some(loc) = u.body.location(hit.index) else {
            break;
        };
        let old = u.body.section(loc).unwrap().internal;
        if let Ok(result) = resolve::group(
            u,
            &Group {
                side,
                points: n,
                physical: true,
                armored_motive: false,
                power: Power::Other,
                cargo: false,
                effective: board
                    .encounter
                    .as_ref()
                    .is_some_and(|c| c.sheets.options.tacops_vehicle_effective),
            },
            rng,
        ) {
            applied += result.points;
            if hit.index <= 4 && u.body.section(loc).unwrap().internal < old {
                u.doomed = true;
            }
        }
        left -= n;
    }
    applied
}

struct Shot {
    gun: crate::mech::WeaponType,
    load: crate::mech::Munition,
    tn: i32,
    gain: f32,
    /// Mean worth of a hit whose effect is no plain damage.
    fire: f32,
}

struct Aim {
    value: f32,
    victim: OtherUnit,
    at: Coord,
    distance: i32,
    shots: Vec<Shot>,
}

/// The Mek's best direct volley at one other unit of side `foe`, where the orders put it, with the torso turned as it may.
fn aim(board: &Board, mechs: &[Mech], actor: &Mech, enc: &Encounter, orders: &Orders, foe: u8) -> Option<Aim> {
    if !actor.alive || actor.shutdown || actor.pilot_unconscious {
        return None;
    }
    let mut best: Option<Aim> = None;
    for (i, u) in enc.sheets.others.iter().enumerate() {
        if u.team != foe || !u.alive || u.doomed || enc.sheets.attachment(u.id).is_some() {
            continue;
        }
        let mut pose = u.pose;
        let mut moved = u.mobility.hexes_moved;
        if let Some(order) = orders.0.iter().find(|o| o.unit == i) {
            match &order.action {
                Action::Shoot(f) => {
                    pose = f.pose;
                    if f.distance > 0 {
                        moved = f.distance;
                    }
                }
                Action::Charge { origin, steps, .. } => {
                    pose.hex = Some(*origin);
                    moved = u16::from(*steps);
                }
                Action::Attach { .. } | Action::Leg { .. } => pose.hex = Some(order.target_hex),
                Action::Swarm { .. } => continue,
            }
        }
        let Some(at) = pose.hex else { continue };
        let sight = los::target_los_from(board, crate::bld6::place(actor), actor.prone, actor.is_superheavy(), pose);
        if !sight.has_los {
            continue;
        }
        let d = actor.pos.distance(at);
        let pair = crate::c3net6::mixed::pair(board, mechs, Some(&enc.sheets), EntityId(actor.id.into()),
            crate::c3net6::mixed::mek_pose(board, actor), pose);
        let leaps = pose.hex != u.pose.hex && forecast::leaps(u);
        let base = i32::from(actor.gunnery)
            + actor.heat_fire_mod()
            + sight.modifier
            + other_motion(u, moved, pose.hex != u.pose.hex, leaps)
            + i32::from(matches!(&u.body, Body::BattleArmor(_)))
            + match actor.move_mode {
                MoveMode::Walk => 1,
                MoveMode::Run => 2,
                MoveMode::Jump => 3,
                _ => 0,
            };
        if !board.in_bounds(at) { continue; }
        let ground = weapons::ground(board, at, pose.elevation, u);
        let capacity = if let Body::Infantry(p) = &u.body { p.men as f32 } else { f32::INFINITY };
        let twists: &[i8] = if actor.prone || actor.is_quad() { &[0] } else { actor.physical_twists() };
        for &twist in twists {
            let mut shots = Vec::new();
            for (i, w) in actor.weapons[..actor.num_weapons as usize].iter().enumerate() {
                if !actor.weapon_ready(i)
                    || !los::weapon_in_arc(actor.pos, actor.facing, twist, w.loc as usize, w.rear_mounted, at)
                {
                    continue;
                }
                let Some(range) = crate::c3net6::range(w.wtype, d, false, false, pair) else {
                    continue;
                };
                let spec = w.wtype.spec();
                let tn = base + range + i32::from(spec.to_hit_mod);
                let (load, mean) = weapons::best(u, actor, i, d, ground);
                let gain = forecast::chance(tn) * mean - 0.12 * f32::from(spec.heat);
                if gain > 0. {
                    shots.push(Shot { gun: w.wtype, load, tn, gain, fire: if load == crate::mech::Munition::Inferno || weapons::emp(u, w.wtype).is_some() { mean } else { 0. } });
                }
            }
            shots.sort_by(|a, b| b.gain.total_cmp(&a.gain));
            let mut heat = (i16::from(actor.sink_cooling()) - actor.heat + 3).max(0);
            shots.retain(|s| {
                let h = i16::from(s.gun.spec().heat);
                if h > heat {
                    return false;
                }
                heat -= h;
                true
            });
            if actor.prone {
                shots.truncate(1)
            }
            let value = shots.iter().map(|s| s.gain).sum::<f32>().min(capacity);
            if value > 0. && best.as_ref().is_none_or(|b| value > b.value) {
                let mut victim = u.clone();
                victim.pose = pose;
                victim.mobility.hexes_moved = moved;
                best = Some(Aim { value, victim, at, distance: d, shots });
            }
        }
    }
    best
}

/// What our Meks forgo by shooting only at Meks: each one's best volley at another unit above its declared one. With `both` less
/// the same of the enemy's Meks.
pub fn other_fire(board: &Board, mechs: &[Mech], orders: &Orders, decls: &[crate::combat::WeaponDeclaration]) -> f32 {
    let Some(enc) = &board.encounter else {
        return 0.;
    };
    // A continuing swarm is committed damage, not a competing gun volley.
    let mut sum: f32 = orders.0.iter().filter(|o| o.elsewhere && matches!(o.action, Action::Swarm { .. }))
        .map(|o| if enc.sheets.others[o.unit].team == 0 { o.value } else { -o.value }).sum();
    for (k, m) in mechs.iter().enumerate() {
        let ours = enc.ours(k, m);
        if !m.alive || !ours && !enc.both || m.charge.is_some() {
            continue;
        }
        let Some(best) = aim(board, mechs, m, enc, orders, u8::from(ours)) else { continue };
        let mut declared = 0.;
        for d in decls.iter().filter(|d| d.attacker_idx == k) {
            for mask in [d.weapon_mask, d.secondary_weapon_mask] {
                for w in (0..m.num_weapons as usize).filter(|w| mask >> w & 1 != 0) {
                    let target = if d.weapon_mask >> w & 1 != 0 { Some(d.target_idx) } else { d.secondary_for(w) };
                    let Some(t) = target.and_then(|t| mechs.get(t)) else { continue };
                    let hit = if board.c3.is_some() && crate::c3net6::linked(m) {
                        crate::combat::weapon_to_hit_full(board, mechs, k, target.unwrap(), w, d.torso_twist, false).map(|x| x.0)
                    } else {
                        crate::combat::weapon_to_hit(board, m, t, w, d.torso_twist, false).map(|x| x.0)
                    };
                    let Some(tn) = hit else { continue };
                    let gun = m.weapons[w].wtype;
                    declared += forecast::chance(tn) * gun.expected_damage_on_hit_with_mod(m.pos.distance(t.pos), 0)
                        - 0.12 * f32::from(gun.spec().heat);
                }
            }
        }
        let more = (best.value - declared.max(0.)).max(0.);
        sum += if ours { more } else { -more };
    }
    sum
}

/// Sample the Mek's best direct volley at a moved full sheet. No firing a
/// second time in the ordinary Mek playout. This is used in the endpoint trials.
pub fn return_volley(board: &Board, actor: &mut Mech, orders: &Orders, rng: &mut Rng) -> f32 {
    return_volley_in(board, std::slice::from_mut(actor), 0, orders, rng)
}

pub fn return_volley_in(board: &Board, mechs: &mut [Mech], k: usize, orders: &Orders, rng: &mut Rng) -> f32 {
    let Some(enc) = &board.encounter else {
        return 0.;
    };
    let Some(Aim { mut victim, at, distance: d, shots, .. }) = aim(board, mechs, &mechs[k], enc, orders, 1) else {
        return 0.;
    };
    let actor = &mut mechs[k];
    let side = los::hit_arc(at, victim.pose.facing, actor.pos) as u8 + 1;
    let ground = weapons::ground(board, at, victim.pose.elevation, &victim);
    let mut dealt = 0.;
    for Shot { gun, load, tn, fire, .. } in shots {
        if victim.doomed {
            break;
        }
        let spec = gun.spec();
        if spec.uses_ammo && !actor.consume_ammo(gun) {
            continue;
        }
        actor.heat += i16::from(spec.heat);
        if i32::from(rng.roll_2d6()) < tn {
            continue;
        }
        if fire > 0. && !matches!(victim.body, Body::Infantry(_)) {
            dealt += fire;
            continue;
        }
        let hits = if spec.cluster_rack == 0 {
            1
        } else {
            crate::mech::cluster_hits(
                spec.cluster_rack,
                i32::from(rng.roll_2d6()) + i32::from(spec.cluster_mod),
            )
        };
        let mut left = u32::from(hits) * u32::from(gun.damage_at_range(d));
        if let Body::Infantry(p) = &mut victim.body {
            let points = weapons::rolled(gun, load, d, p.mechanised, rng).saturating_sub(ground.shield);
            let lost = super::losses(
                p,
                points,
                ground.open && p.dug_in == 0 && load != crate::mech::Munition::Inferno,
            );
            p.men -= lost;
            dealt += f32::from(lost);
            victim.doomed = p.men == 0;
            continue;
        }
        let size = if spec.cluster_rack == 0 {
            left.max(1)
        } else {
            u32::from(spec.cluster_group.max(1))
        };
        while left > 0 && !victim.doomed {
            let points = size.min(left).saturating_sub(ground.shield);
            let hit = resolve::group(
                &mut victim,
                &Group {
                    side,
                    points,
                    physical: false,
                    armored_motive: false,
                    power: Power::Other,
                    cargo: false,
                    effective: enc.sheets.options.tacops_vehicle_effective,
                },
                rng,
            );
            if let Ok(result) = hit {
                dealt += result.points as f32;
                for effect in result.follow_up {
                    dealt += flight_effect(board, &mut victim, effect, rng) as f32;
                }
            }
            left -= size.min(left);
        }
    }
    dealt + if victim.doomed { 10. } else { 0. }
}

#[cfg(test)]
#[path = "motion_checks.rs"]
mod motion_checks;
