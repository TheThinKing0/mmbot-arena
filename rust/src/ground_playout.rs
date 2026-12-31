// Mixed branches are private to one candidate. A roster index is stable through
// movement, simultaneous fire, the charge step and end-of-round damage.
fn forecast(board: &Board, b: &Branch, i: usize, j: usize, a: &Fighter, t: &Fighter) -> Vec<Fire> {
    if !b.can_fire(i) || a.charging || a.at == t.at {
        return vec![];
    }
    // The bridge deck, the floor and an airborne endpoint can all have
    // different elevations in the same hex. Use both endpoints of the route.
    let pose = |unit: &Fighter| {
        let mut p = match unit.sheet {
            Sheet::Tank(k) => b.units.others[k].pose,
            Sheet::Mek(k) => Pose {
                height: if unit.prone { 0 } else { b.meks[k].height_levels().saturating_sub(1) },
                ..Pose::default()
            },
        };
        p.hex = Some(unit.at);
        p.elevation = unit.elev;
        p.facing = unit.face;
        p
    };
    let sight = if b.vehicle(i).is_some() || b.vehicle(j).is_some() ||
        board.has_bld() && (board.bld(a.at).class != 0 || board.bld(t.at).class != 0) {
        los::flight_los(board, pose(a), pose(t))
    } else {
        los::compute_los(board, a.at, a.prone, t.at, t.prone)
    };
    if !sight.has_los {
        return vec![];
    }
    let range = a.at.distance(t.at);
    let pair = bot_sim::c3net6::mixed::pair(board, &b.meks, Some(&b.units), EntityId(a.id), pose(a), pose(t));
    let mut shots = vec![];
    for gun in &a.guns {
        if range > gun.long || gun.long == 0 {
            continue;
        }
        let mut bin = None;
        let mut stab = false;
        let bears = match a.sheet {
            Sheet::Tank(k) => {
                let u = &b.units.others[k];
                let Some(m) = u.mounts.iter().find(|m| m.id.0 == gun.key) else {
                    continue;
                };
                if m.fired || m.spent || m.state.jammed || m.state.disabled || m.state.destroyed {
                    continue;
                }
                bin = m.bin;
                if bin.is_some_and(|id| {
                    !u.bins
                        .iter()
                        .any(|s| s.id == id && s.rounds > 0 && !s.state.destroyed)
                }) {
                    continue;
                }
                let v = u.body.vehicle().unwrap();
                stab = u.body.section(m.location).is_some_and(|s| s.stabiliser_hit);
                let turret = match m.location {
                    Location::Turret => v.turret.as_ref(),
                    Location::Turret2 => v.turret2.as_ref(),
                    _ => None,
                };
                if gun.sponson {
                    rules::sponson(m.location, a.at, a.face, t.at)
                } else if let Some(r) = turret {
                    !r.section.destroyed
                        && (!(r.locked || r.jammed)
                            || rules::in_arc(
                                m.location,
                                a.at,
                                (r.facing + 6 + a.face - u.pose.facing) % 6,
                                t.at,
                            ))
                } else {
                    rules::in_arc(m.location, a.at, a.face, t.at)
                }
            }
            Sheet::Mek(_) => {
                let angle = a.at.relative_angle_deg(a.face, t.at).abs();
                if gun.rear {
                    angle >= 120.
                } else {
                    angle <= 120.
                }
            }
        };
        if !bears {
            continue;
        }
        let heat = if b.vehicle(i).is_none() { gun.heat } else { 0 };
        let tn = a.gun
            + a.mov * (1 + i32::from(stab))
            + t.tmm
            + sight.modifier
            + if let Some([min, short, medium]) = gun.brackets {
                let band = |d| i32::from(d > short) + i32::from(d > medium);
                2 * band(range) + (min - range + 1).max(0) - bot_sim::c3net6::saving(range, pair, band)
            } else if range * 3 <= gun.long {
                0
            } else if range * 3 <= 2 * gun.long {
                2
            } else {
                4
            }
            + if b.vehicle(j).is_some_and(|v| v.hull_down) {
                2
            } else {
                0
            }
            + if let Sheet::Mek(k) = a.sheet {
                b.meks[k].heat_fire_mod()
            } else {
                0
            };
        if tn <= 12 {
            shots.push(Fire {
                target: j,
                key: gun.key,
                damage: gun.damage,
                tn,
                heat,
                bin,
                spend: u32::from(bin.is_some()),
            });
        }
    }
    shots.sort_by(|x, y| {
        (y.damage * prob(y.tn) / (1. + y.heat as f64))
            .total_cmp(&(x.damage * prob(x.tn) / (1. + x.heat as f64)))
    });
    let mut heat = a.heat;
    shots.retain(|s| {
        if s.heat > 0 && heat + s.heat > a.cooling + 8 {
            return false;
        }
        heat += s.heat;
        true
    });
    shots
}
fn expected(shots: &[Fire]) -> f64 {
    shots.iter().map(|s| s.damage * prob(s.tn)).sum()
}
fn sign(side: u8) -> f64 {
    if side == 0 {
        1.
    } else {
        -1.
    }
}
fn price(b: &Branch, i: usize) -> f64 {
    let a = &b.roster[i];
    if !b.alive(i) {
        return 0.;
    }
    if let Sheet::Tank(k) = a.sheet {
        return sideslip::value(&b.units.others[k], a.guns.iter().map(|g| (g.key, g.damage)));
    }
    let mut value = b.hp(i) * 0.24 + f64::from(a.kg) / 3000.;
    if let Sheet::Mek(k) = a.sheet {
        let m = &b.meks[k];
        value +=
            f64::from(m.bv) / 60. - f64::from(m.heat.max(0)) * 0.5 - 4. * f64::from(m.prone as u8);
        if m.shutdown || m.pilot_unconscious {
            value *= 0.6;
        }
    }
    value.max(0.)
}
fn opportunity(
    b: &Branch,
    at: &Fighter,
    i: usize,
    j: usize,
    shots: &[Fire],
    committed: f64,
) -> f64 {
    let hp = b.hp(j);
    let expected = expected(shots);
    let mut result = expected.min((hp - committed).max(0.));
    if let Some(v) = b.vehicle(j) {
        let t = &b.roster[j];
        let side = rules::presented_side(t.at, t.face, at.at);
        let sect = match side {
            1 => &v.front,
            2 => &v.right,
            3 => &v.left,
            _ => &v.rear,
        };
        let points = f64::from(sect.armor) + f64::from(sect.internal);
        result += expected * (expected + committed).min(points) / points.max(1.) * 0.7;
    }
    if committed > 0. && committed < hp {
        result += 0.2 * expected;
    }
    if b.vehicle(i).is_none() {
        let cost = shots.iter().map(|s| s.heat).sum::<i32>();
        result -= f64::from((at.heat + cost - at.cooling).max(0)) * 0.32;
    }
    result
}
impl Search {
    fn rank_move(&self, b: &Branch, i: usize, p: Route) -> f64 {
        let mut a = b.roster[i].clone();
        a.at = p.at;
        a.elev = p.elev;
        a.face = p.face;
        if a.flight.is_some(){a.flight=Some(p.elev);}
        a.tmm = rules::tmm(p.dist) as i32+i32::from(a.flight.is_some() && (p.elev>0 || p.mp>0));
        a.mov = p.mov;
        a.charging = p.charge.is_some();
        if p.up {
            a.prone = false;
        }
        let mut best = 0f64;
        let mut risk = 0.;
        let mut near = 1000;
        let mut support = 0.;
        for (j, t) in b.roster.iter().enumerate() {
            if i == j || !b.alive(j) {
                continue;
            }
            let r = a.at.distance(t.at);
            if a.side == t.side {
                if r == 0 {
                    return -1e5;
                }
                if r <= 5 {
                    support += 0.15;
                }
                continue;
            }
            near = near.min(r);
            let out = forecast(&self.board, b, i, j, &a, t);
            let incoming = expected(&forecast(&self.board, b, j, i, t, &a));
            let weak = if let Some(v) = b.vehicle(i) {
                let side = rules::presented_side(a.at, a.face, t.at);
                let face = match side {
                    1 => &v.front,
                    2 => &v.right,
                    3 => &v.left,
                    _ => &v.rear,
                };
                1. + 0.65 * incoming.min(30.)
                    / (f64::from(face.armor) + f64::from(face.internal)).max(1.)
                    + if side != 1 && !b.units.options.tacops_vehicle_effective {
                        0.15
                    } else {
                        0.
                    }
            } else {
                1.
            };
            risk += incoming * weak;
            best = best.max(opportunity(b, &a, i, j, &out, 0.));
        }
        if let Some((j, tn)) = p.charge {
            let (dealt, taken) = rules::impact(a.kg, b.roster[j].kg, p.dist, false);
            best = prob(tn) * (dealt as f64 - taken as f64);
        }
        let slip = match a.sheet {
            Sheet::Tank(k) if p.drift.is_some() => {
                let drift = p.drift.unwrap();
                drift.loss(&b.units.others[k], price(b, i)) + drift.interrupted * best.max(0.)
            }
            Sheet::Tank(k) => {
                let u = &b.units.others[k];
                let v = u.body.vehicle().unwrap();
                let skill = flight::piloting(u).unwrap_or_else(|| {
                    i32::from(u.piloting.unwrap_or(5)) + i32::from(v.motive.check_modifier)
                        + i32::from(v.crew.commander_hit) + 2 * i32::from(v.crew.driver_hit)
                });
                (1. - prob(skill).powi(i32::from(p.slips))) * (best.max(0.) + 6.)
            }
            _ => 0.,
        };
        best - risk * if p.hull { 0.6 } else { 0.78 } + support
            - slip
            - 0.35 * f64::from(near)
            - 0.01 * f64::from(p.mp)
    }
    fn rank(&self, i: usize, action: &Action) -> f64 {
        let b = &self.initial;
        match action {
            Action::Move(p) => self.rank_move(b, i, *p),
            Action::Clear => 3.5,
            Action::Shoot(_, shots) => {
                let mut v = expected(shots);
                let mut heat = 0;
                for s in shots {
                    heat += s.heat;
                    if s.bin.is_some() {
                        v -= 0.025;
                    }
                }
                if b.vehicle(i).is_none() {
                    v -= 0.32 * f64::from((heat + b.roster[i].heat - b.roster[i].cooling).max(0));
                }
                v
            }
        }
    }
    // Every enemy uses the same public response model. No supplied enemy
    // program, private hold or selected ammunition enters the branch.
    fn reply(&self, b: &Branch, i: usize) -> Option<Route> {
        let a = &b.roster[i];
        if a.speed == 0 || a.prone || a.flight==Some(0) {
            return None;
        }
        let mut best = None;
        for delta in [0u8, 1, 5] {
            let face = (a.face + delta) % 6;
            let mut at = a.at;
            let mut mp = u16::from(delta != 0);
            for n in 0..=a.speed.min(18) {
                if n > 0 {
                    let next = at.neighbor(face);
                    if !self.board.in_bounds(next) || b.roster.iter().any(|r| r.at == next) {
                        break;
                    }
                    let h = self.board.get(next);
                    let src = self.board.get(at);
                    if h.building_class != 0
                        || h.ice.is_some()
                        || h.pit
                        || h.magma > 0
                        || h.swamp
                        || h.fire > 0
                    {
                        break;
                    }
                    let slope = i16::from(h.elevation) - i16::from(src.elevation);
                    let cost = match a.sheet {
                        Sheet::Tank(_) if a.flight.is_some()=>{
                            let alt=a.flight.unwrap()+i16::from(self.board.get(a.at).elevation);
                            let z=alt-i16::from(h.elevation);
                            ((1..=50).contains(&z) && (h.woods==0 || alt>i16::from(h.woods_top()))).then_some(1)
                        }
                        Sheet::Tank(k) => {
                            let Body::Ground(d, _) = b.units.others[k].body else {
                                unreachable!()
                            };
                            rules::cost(
                                d,
                                rules::Crossing {
                                    slope,
                                    water: h.water,
                                    woods: h.woods,
                                    rough: u8::from(h.rough),
                                    rubble: u8::from(h.rubble),
                                    road: h.road,
                                    road_from: src.road,
                                    ..Default::default()
                                },
                            )
                        }
                        Sheet::Mek(_) => (h.water == 0 && slope.abs() <= 2).then_some(
                            1 + slope.unsigned_abs() + u16::from(h.woods) + u16::from(h.rough),
                        ),
                    };
                    let Some(cost) = cost else { break };
                    mp += cost;
                    at = next;
                }
                if mp > a.speed {
                    break;
                }
                let p = Route {
                    at,
                    face,
                    elev:a.flight.map_or(if at == a.at { a.elev } else { 0 },|z|z+i16::from(self.board.get(a.at).elevation)-i16::from(self.board.get(at).elevation)),
                    mp,
                    dist: n,
                    mov: i32::from(mp > 0),
                    slips: 0,
                    drift: None,
                    hull: n == 0 && b.vehicle(i).is_some_and(|v| v.hull_down),
                    up: false,
                    charge: None,
                };
                let rank = self.rank_move(b, i, p);
                if best.is_none_or(|(v, _)| rank > v) {
                    best = Some((rank, p));
                }
            }
        }
        best.map(|(_, p)| p)
    }
    fn playout(&self, root: usize, short: &[Vec<usize>], seed: u64) -> R<f64> {
        let mut b = self.initial.clone();
        let mut board = self.board.clone();
        let mut rng = Rng::new(seed);
        let order = &self.options[root];
        let first = order.actor;
        let mut charges = Vec::new();
        let mut fire = Vec::new();
        let mut committed = vec![0.; b.roster.len()];
        let mut slots = self.slots.iter().skip(1);
        if let Action::Move(p) = order.action {
            b.advance(&board, first, p)?;
            if let Some((j, tn)) = p.charge {
                charges.push((first, j, tn, p.dist));
            }
            // Actual public slots decide the side. Within a slot a mobile unit
            // can wait, and a teammate can take a lane the root left open.
            for _ in 0..b.roster.len() {
                let side = slots.next().copied().unwrap_or(1);
                let i = (0..b.roster.len())
                    .filter(|&i| !b.roster[i].done && b.alive(i))
                    .min_by_key(|&i| (b.roster[i].side != side, b.roster[i].speed, i));
                let Some(i) = i else { break };
                let a = &b.roster[i];
                let next = if a.side == 0 && !short[i].is_empty() {
                    short[i]
                        .iter()
                        .filter_map(|&n| {
                            if let Action::Move(p) = self.options[n].action {
                                if b.roster
                                    .iter()
                                    .enumerate()
                                    .any(|(j, u)| i != j && u.at == p.at)
                                {
                                    return None;
                                }
                                Some((self.rank_move(&b, i, p), p))
                            } else {
                                None
                            }
                        })
                        .max_by(|x, y| x.0.total_cmp(&y.0))
                        .map(|x| x.1)
                } else {
                    self.reply(&b, i)
                };
                if let Some(p) = next {
                    if b.advance(&board, i, p).is_ok() {
                        if let Some((j, tn)) = p.charge {
                            charges.push((i, j, tn, p.dist));
                        }
                    }
                }
                b.roster[i].done = true;
            }
            for a in &mut b.roster {
                a.done = false;
            }
            bot_sim::steps6::before_fire(
                &mut board,
                &mut b.meks,
                0,
                &mut bot_sim::steps6::Shared,
                &mut rng,
            );
        } else {
            b.roster[first].done = true;
            match &order.action {
                Action::Clear => {
                    if let Sheet::Tank(k) = b.roster[first].sheet {
                        if let Body::Ground(_, v) = &mut b.units.others[k].body {
                            for t in [&mut v.turret, &mut v.turret2].into_iter().flatten() {
                                if t.jammed {
                                    t.jammed = false;
                                    t.locked = false;
                                }
                            }
                        }
                    }
                }
                Action::Shoot(faces, shots) => {
                    if let Sheet::Tank(k) = b.roster[first].sheet {
                        if !shots.is_empty() {
                            let packet: Vec<_> = shots
                                .iter()
                                .map(|s| round::Shot {
                                    weapon: EquipmentId(s.key),
                                    bin: s.bin,
                                    rounds: s.spend,
                                })
                                .collect();
                            b.units.others[k] = round::fire(&b.units.others[k], *faces, &packet)?;
                        }
                    }
                    for &shot in shots {
                        committed[shot.target] += shot.damage * prob(shot.tn);
                        fire.push((first, shot));
                    }
                }
                _ => unreachable!(),
            }
        }
        for &(i, j, key) in &self.declared {
            if i == first || b.roster[i].side == b.roster[j].side {
                continue;
            }
            if let Some(g) = b.roster[i].guns.iter().find(|g| g.key == key) {
                let s = Fire {
                    target: j,
                    key,
                    tn: b.roster[i].gun + b.roster[j].tmm,
                    damage: g.damage,
                    heat: 0,
                    bin: None,
                    spend: 0,
                };
                committed[j] += s.damage * prob(s.tn);
                fire.push((i, s));
            }
        }
        // Reserve projected damage, not actual rolls. Every unit declares
        // before damage is applied, including a shooter killed in this volley.
        for (i, a) in b.roster.iter().enumerate() {
            if a.done || !b.can_fire(i) {
                continue;
            }
            let mut best = 0.;
            let mut selected = vec![];
            for (j, t) in b.roster.iter().enumerate() {
                if t.side == a.side || !b.alive(j) {
                    continue;
                }
                let shots = forecast(&board, &b, i, j, a, t);
                let score = opportunity(&b, a, i, j, &shots, committed[j]);
                if score > best {
                    best = score;
                    selected = shots;
                }
            }
            for s in selected {
                committed[s.target] += s.damage * prob(s.tn);
                fire.push((i, s));
            }
        }
        let mut expectation = 0.;
        for (i, shot) in fire {
            let a = &b.roster[i];
            if let Sheet::Mek(k) = a.sheet {
                b.meks[k].weapon_heat_this_turn = b.meks[k]
                    .weapon_heat_this_turn
                    .saturating_add(shot.heat.min(255) as u8);
            } else if (self.moving || i != first) && shot.bin.is_some() {
                let Sheet::Tank(k) = a.sheet else {
                    unreachable!()
                };
                let Some(bin) = b.units.others[k]
                    .bins
                    .iter_mut()
                    .find(|s| Some(s.id) == shot.bin && s.rounds > 0)
                else {
                    continue;
                };
                bin.rounds -= 1;
            }
            expectation += sign(a.side) * shot.damage * prob(shot.tn);
            let mut dice = Rng::new(bot_sim::keyed_dice::mix(
                seed,
                ((i as u64) << 32) | u64::from(shot.key),
            ));
            if i32::from(dice.roll_2d6()) >= shot.tn {
                b.strike(
                    &board,
                    i,
                    shot.target,
                    shot.damage.round() as u32,
                    false,
                    &mut dice,
                );
            }
        }
        combat::end_attack_phase(&mut b.meks);
        bot_sim::steps6::before_physical(&board, &mut b.meks, 0, &mut bot_sim::steps6::Shared);
        for (i, j, tn, dist) in charges {
            if !b.alive(i) || !b.alive(j) || i32::from(rng.roll_2d6()) < tn {
                continue;
            }
            let (hit, back) = rules::impact(b.roster[i].kg, b.roster[j].kg, dist, false);
            for (src, dest, mut points) in [(i, j, hit), (j, i, back)] {
                while points > 0 && b.alive(dest) {
                    b.strike(&board, src, dest, points.min(5), true, &mut rng);
                    points = points.saturating_sub(5);
                }
            }
        }
        let physical = b
            .meks
            .iter()
            .enumerate()
            .filter(|(k, m)| {
                m.alive
                    && !b
                        .roster
                        .iter()
                        .any(|a| a.charging && matches!(a.sheet,Sheet::Mek(n) if n==*k))
            })
            .map(|(i, _)| bot_sim::bot::choose_physical_declaration(&board, &b.meks, i))
            .collect::<Vec<_>>();
        combat::resolve_physical_phase(&mut board, &mut b.meks, &physical, &mut rng);
        bot_sim::steps6::end_round(
            &mut board,
            &mut b.meks,
            0,
            &mut bot_sim::steps6::Shared,
            &mut rng,
        );
        for u in &mut b.units.others {
            if matches!(u.body,Body::Vtol(..)){flight::apply_pending(u)?;}else{round::apply_pending(u)?;}
        }
        let mut result = 0.;
        for (i, a) in b.roster.iter().enumerate() {
            result += sign(a.side) * (price(&b, i) - price(&self.initial, i));
        }
        if b.meks.iter().any(|m| m.team == 0 && m.alive)
            && b.meks.iter().any(|m| m.team == 1 && m.alive)
        {
            let s = PublicState {
                board: board.clone(),
                mechs: b.meks,
                order: vec![],
                focus: [None; 2],
            };
            result += 8. * position_score::score(&s, 0);
        }
        // The deterministic branch reached its intended hex. Price expected
        // vehicle loss once, not just at the prior's weight and not twice.
        let loss = match (&order.action, self.initial.roster[first].sheet) {
            (Action::Move(Route { drift: Some(p), .. }), Sheet::Tank(k)) =>
                p.loss(&self.initial.units.others[k], price(&self.initial, first)),
            _ => 0.,
        };
        Ok(result + 0.24 * expectation + 0.18 * (order.prior + loss) - loss)
    }

    fn choose(&mut self, role: u8) -> R<usize> {
        let plan = if role == 12 {
            queen_plan::plan().search
        } else {
            search_plan::plan()
        };
        let shape =
            if self.moving { plan.moves } else { plan.shots }.unwrap_or(search_plan::Shape {
                budget: 32,
                first: 2,
                cut: 2,
                last: 3,
            });
        let mut short = vec![Vec::new(); self.initial.roster.len()];
        for k in 0..self.options.len() {
            let r = &self.options[k];
            let prior = self.rank(r.actor, &r.action);
            short[r.actor].push(k);
            self.options[k].prior = prior;
        }
        let mut candidates = vec![];
        for list in &mut short {
            list.sort_by(|&x, &y| {
                self.options[y]
                    .prior
                    .total_cmp(&self.options[x].prior)
                    .then(x.cmp(&y))
            });
            // Preserve distinct targets, charge, clearing and a protected hull.
            let mut seen = HashSet::new();
            let mut diverse = vec![];
            for &k in list.iter() {
                let key = match &self.options[k].action {
                    Action::Clear => (0, 0, 0),
                    Action::Move(p) => (
                        1 + usize::from(p.hull),
                        p.charge.map_or(0, |x| x.0 + 1),
                        p.mov,
                    ),
                    Action::Shoot(_, s) => (
                        3,
                        s.first().map_or(0, |x| x.target + 1),
                        s.last().map_or(0, |x| x.target as i32 + 1),
                    ),
                };
                if seen.insert(key) {
                    diverse.push(k);
                }
            }
            let width = if plan.quick > 0 {
                plan.quick as usize
            } else {
                8
            };
            for &k in list.iter().take(width) {
                if !diverse.contains(&k) {
                    diverse.push(k);
                }
            }
            diverse.truncate(width.max(5));
            *list = diverse;
            candidates.extend(list.iter().copied());
        }
        if candidates.is_empty() {
            return Err("no joint option".into());
        }
        if candidates.len() == 1 {
            return Ok(candidates[0]);
        }
        candidates.sort_by(|&x, &y| {
            self.options[y]
                .prior
                .total_cmp(&self.options[x].prior)
                .then(x.cmp(&y))
        });
        let sizes = shape.sizes(candidates.len());
        let mut alive = (0..candidates.len()).collect::<Vec<_>>();
        let mut sums = vec![0.; alive.len()];
        let mut used = 0;
        let mut samples = 0;
        let budget = shape.budget as usize;
        let mut stream = Rng::new(self.seed);
        for (stage, _) in sizes.iter().enumerate() {
            let n = shape.batch(&sizes, stage, budget, used).min(16);
            for _ in 0..n {
                let seed = stream.next_u64();
                for &index in &alive {
                    sums[index] += self.playout(candidates[index], &short, seed)?;
                }
                used += alive.len();
                samples += 1;
            }
            if let Some(&keep) = sizes.get(stage + 1) {
                search_plan::drop_worst(&mut alive, &sums, keep);
            }
        }
        let best = alive
            .into_iter()
            .max_by(|&x, &y| sums[x].total_cmp(&sums[y]).then(y.cmp(&x)))
            .unwrap();
        if !self.moving && (sums[best] - sums[0]) / (samples as f64) < plan.margin.unwrap_or(0.) {
            return Ok(candidates[0]);
        }
        Ok(candidates[best])
    }
}

pub(super) fn answer(raw: &str, role: u8) -> R<String> {
    let mut search = read(raw)?;
    let index = search.choose(role)?;
    Ok(format!(
        "GROUND\t2\t{}\t{}",
        search.initial.roster[search.options[index].actor].id, index
    ))
}
