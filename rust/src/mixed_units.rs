// Public non-Mek contacts and legal attack offers from MegaMek. They do not enter the Mek simulator.

#[derive(Clone)]
struct MixedContact {
    enemy: bool,
    position: Option<Coord>,
    blocks: bool,
    // Public design envelope. No private ammo, selected mode or hidden weapon orders.
    guns: Vec<[i32; 4]>,
    /// Armor and structure left, 0 if not told.
    points: u32,
}

fn mixed_contact(board: &Board, fields: &[&str]) -> R<MixedContact> {
    let (enemy, x, y, blocks, guns, points) = match fields {
        [_, "1", side, x, y, blocks] => (*side, *x, *y, *blocks, "-", 0),
        [_, "2", side, x, y, blocks, guns] => (*side, *x, *y, *blocks, *guns, 0),
        [_, "3", side, x, y, blocks, guns, points] => (*side, *x, *y, *blocks, *guns, number(points)?),
        _ => return Err("CONTACT fields".into()),
    };
    let pos = Coord::new(number(x)?, number(y)?);
    let position = if pos == Coord::new(-1, -1) { None } else if board.in_bounds(pos) { Some(pos) }
        else { return Err("contact outside board".into()); };
    let blocks = flag(blocks)?;
    if blocks && position.is_none() { return Err("unlocated blocker".into()); }
    let mut battery = Vec::new();
    if guns != "-" {
        for gun in guns.split(',') {
            let parts: Vec<_> = gun.split(':').map(number::<u16>).collect::<R<_>>()?;
            let [damage, short, medium, long] = parts[..] else { return Err("contact gun".into()); };
            if short > medium || medium > long || damage == 0 { return Err("contact ranges".into()); }
            battery.push([damage, short, medium, long].map(i32::from));
        }
    }
    Ok(MixedContact { enemy: flag(enemy)?, position, blocks, guns: battery, points })
}

fn mek_enemy(s: &Snap) -> bool {
    s.units.iter().any(|unit| unit.alive && unit.team == 1)
}

/// What a point lost by our side weighs against a point lost by the enemy's: each side by the share of what it has left, all its units
/// together. Two sound Meks need not hide from one crippled fighter whose guns say more than either one's. Never above 1, where the plain
/// comparison of points stands, as it does if a contact's strength is not told.
fn loss_weight(s: &Snap) -> f64 {
    let foes = || s.contacts.iter().filter(|c| c.enemy && c.position.is_some());
    if foes().any(|c| c.points == 0) { return 1.0; }
    let side = |team: u8| s.units.iter().filter(|m| m.alive && m.team == team)
        .map(|m| f64::from(m.total_armor()) + f64::from(m.total_internal())).sum::<f64>();
    ((side(1) + foes().map(|c| f64::from(c.points)).sum::<f64>()) / side(0).max(1.0)).min(1.0)
}

// Keep the normal search's position as an anchor, then compare what each endpoint
// can shoot and what can shoot back. The short-range bands are public design data.
fn contact_score(s: &Snap, mv: &MoveCandidate, original: Option<MoveCandidate>, weight: f64) -> (i32, bool, u8) {
    let actor = &s.units[s.actor];
    let mut exposure = 0;
    let mut best = None;
    for c in s.contacts.iter().filter(|c| c.enemy) {
        let Some(at) = c.position else { continue };
        let d = mv.dest.distance(at);
        let turn = mv.facing.abs_diff(mv.dest.direction_to(at));
        let arc = i32::from(turn.min(6 - turn));
        let los = bot_sim::los::compute_los(&s.b, mv.dest, mv.end_prone, at, false);
        let mut fire = 0;
        if los.has_los {
            for &[damage, short, medium, long] in &c.guns {
                if d > long { continue; }
                let range = if d <= short { 0 } else if d <= medium { 2 } else { 4 };
                exposure += damage * (8 - range - mv.tmm() - los.modifier).max(0);
            }
            for (i, gun) in actor.weapons[..actor.num_weapons as usize].iter().enumerate() {
                if !actor.weapon_ready(i) { continue; }
                if let Some(range) = gun.wtype.range_modifier(d) {
                    let points = gun.wtype.expected_damage_on_hit_with_mod(d, 0);
                    fire += (points * (9 - range - los.modifier - arc * 2).max(0) as f32).round() as i32;
                }
            }
        }
        let value = fire - d * 3 - arc * 10;
        best = Some(best.unwrap_or(i32::MIN).max(value));
    }
    let anchor = original.map_or(0, |old| {
        let turn = mv.facing.abs_diff(old.facing);
        mv.dest.distance(old.dest) * 75 + i32::from(turn.min(6 - turn)) * 20
    });
    let exposure = (f64::from(exposure) * weight).round() as i32;
    (anchor + exposure + i32::from(mv.heat) * 3 - best.unwrap_or(0), !mv.attempt_stand, mv.mp_spent)
}

// The best ends by the sheets join the search's own menu, which plays the enemy's Meks too.
fn sheet_offers(s: &Snap, state: &mut PublicState, actors: &[usize]) -> R<()> {
    let Some(sheets) = &s.targets else { return Ok(()) };
    let mut encounter = (**s.b.encounter.as_ref().ok_or("missing return profiles")?).clone();
    encounter.blocked = s.contacts.iter().filter(|c| c.blocks).filter_map(|c| Some((c.position?, c.enemy))).collect();
    if mek_enemy(s) && sheets.others.iter().any(|u| u.team == 1 && u.alive) {
        for &i in actors {
            if state.mechs[i].mid_move() { continue; }
            let mut own = state.clone();
            own.order = vec![i];
            let mut legal: Vec<_> = own.legal().into_iter()
                .filter(|m| m.run_path.attack().is_none() && encounter.clear_on(&s.b, &s.units[i], m))
                .map(|m| (target_policy::position(s, i, &m, None, sheets, &encounter.guns), m)).collect();
            legal.sort_by_key(|(v, _)| std::cmp::Reverse(*v));
            let mut ends = Vec::new();
            for (_, m) in legal {
                if ends.contains(&m.dest) { continue; }
                ends.push(m.dest);
                encounter.offers.push((i, m));
                if ends.len() == 3 { break; }
            }
        }
    }
    state.board.encounter = Some(std::sync::Arc::new(encounter));
    Ok(())
}

/// WAITS id next last: a unit of ours that is no Mek could take this turn. The sides (0 ours) of the Meks' turns after that, with our Meks
/// as early as they can be and as late as they can be.
/// Before them the position as it is, with a Mek to move. In all three the enemy's Meks may shoot at our other units too.
fn others_first(s: &Snap, state: &PublicState, row: &[String]) -> R<[PublicState; 3]> {
    let [_, id, next, last] = row else { return Err("WAITS fields".into()) };
    if s.kind != "ACT" || s.targets.is_none() { return Err("unexpected WAITS".into()); }
    let id: i32 = number(id)?;
    let mut state = state.clone();
    let mut encounter = (**state.board.encounter.as_ref().ok_or("missing return profiles")?).clone();
    encounter.both = true;
    state.board.encounter = Some(std::sync::Arc::new(encounter.clone()));
    let arm = |sides: &str, all: bool| -> R<PublicState> {
        let mut left = [Vec::new(), Vec::new()];
        for (i, m) in s.units.iter().enumerate() {
            if m.alive && !m.moved_this_turn && !m.is_immobile() { left[m.team as usize].push(i); }
        }
        let mut left = left.map(|v| v.into_iter());
        let mut order = vec![];
        for c in sides.bytes() {
            let side = match c { b'0' => 0, b'1' => 1, _ => return Err("invalid WAITS side".into()) };
            order.push(left[side].next().ok_or("extra WAITS slot")?);
        }
        if order.is_empty() || left.iter_mut().any(|v| v.next().is_some()) { return Err("missing WAITS slot".into()); }
        let mut one = state.clone();
        one.order = order;
        one.board.encounter = Some(std::sync::Arc::new(encounter.committed(&state.board, &state.mechs, |u| u.0 == id || all)));
        Ok(one)
    };
    Ok([state.clone(), arm(next, false)?, arm(last, true)?])
}

fn contact_move(s: &Snap, state: &PublicState, original: Option<MoveCandidate>) -> R<MoveCandidate> {
    let actor = &s.units[s.actor];
    let mut bridge = None;
    if !s.b.spans().is_empty() && bot_sim::bldbridge6::enabled() {
        bridge = s.b.encounter.as_deref().cloned();
        if let Some(enc) = &mut bridge {
            enc.blocked = s.contacts.iter().filter(|c| c.blocks).filter_map(|c| Some((c.position?, c.enemy))).collect();
        }
    }
    let clear = |m: &MoveCandidate| {
        if let Some(enc) = &bridge { return enc.clear_on(&s.b, actor, m); }
        let endpoint = m.dest == actor.pos || !s.contacts.iter().any(|c| c.blocks && c.position == Some(m.dest));
        endpoint && (m.mode == MoveMode::Jump || m.run_path.entries(actor.pos, actor.facing, m.attempt_stand)
            .all(|(at, _)| !s.contacts.iter().any(|c| c.enemy && c.blocks && c.position == Some(at))))
    };
    if let Some(m) = original.filter(|m| clear(m) && (m.run_path.attack().is_some()
        || !s.contacts.iter().any(|c| c.enemy && !c.guns.is_empty()))) {
        return Ok(m);
    }
    if let Some(sheets) = &s.targets {
        let guns = &s.b.encounter.as_ref().ok_or("missing return profiles")?.guns;
        let mut own = state.clone();
        own.order = vec![s.actor];
        let legal = own.legal().into_iter().filter(|m| clear(m) && m.run_path.attack().is_none())
            .map(|m| (target_policy::position(s, s.actor, &m, original, sheets, guns), m));
        return target_policy::simulated_choice(s, legal, original);
    }
    let mut own = state.clone();
    own.order = vec![s.actor];
    let weight = loss_weight(s);
    own.legal().into_iter().filter(|m| clear(m) && m.run_path.attack().is_none())
        .min_by_key(|m| contact_score(s, m, original, weight)).ok_or("no unoccupied endpoint".into())
}

// The Java rules engine supplies individually legal offers. Rank each actor's best single-target
// volley by expected damage, spending that actor's heat budget and the available shots in its bins.
fn mixed_attack(raw: &str) -> R<String> {
    use std::collections::{BTreeMap, HashMap};

    struct Offer {
        id: usize,
        value: u64,
        heat: u16,
        ammo: i32,
        used: u16,
        stock: u16,
    }

    let mut lines = raw.lines();
    let head: Vec<_> = lines.next().ok_or("missing menu")?.split('\t').collect();
    let ["MIXED", "1", policy, phase] = head[..] else { return Err("attack menu header".into()); };
    role(policy)?;
    let physical = match phase { "PHYS" => true, "FIRE" => false, _ => return Err("attack phase".into()) };
    let mut targets = BTreeMap::new();
    let mut actors = Vec::new();
    let mut current = None;
    let mut index = 0;
    for line in lines {
        let fields: Vec<_> = line.split('\t').collect();
        if let ["ACTOR", id, budget] = fields[..] {
            let actor: i32 = number(id)?;
            if actors.contains(&actor) { return Err("repeated actor".into()); }
            actors.push(actor);
            current = Some((actor, number::<u16>(budget)?));
            index = 0;
            continue;
        }
        let (actor, budget) = current.ok_or("attack without actor")?;
        let parsed = (|| -> R<(i32, Offer)> {
            let [target, damage, tn, heat, ammo, used, stock] = fields[..] else { return Err("attack option".into()); };
            let (target, damage, tn): (i32, u32, usize) = (number(target)?, number(damage)?, number(tn)?);
            if target == actor || !(2..=12).contains(&tn) { return Err("invalid attack".into()); }
            // These are combinations out of 36, so comparisons do not depend on floating-point rounding.
            let hits = [36u64, 35, 33, 30, 26, 21, 15, 10, 6, 3, 1][tn - 2];
            let offer = Offer { id: index, value: hits * u64::from(damage), heat: number(heat)?,
                ammo: number(ammo)?, used: number(used)?, stock: number(stock)? };
            if offer.used > offer.stock || offer.ammo < 0 && offer.used != 0 {
                return Err("invalid ammo offer".into());
            }
            Ok((target, offer))
        })();
        match parsed {
            Ok((target, offer)) => targets.entry(((actor, budget), target)).or_insert_with(Vec::new).push(offer),
            Err(reason) => eprintln!("skipped offer {index} for Mek {actor}: {reason}"),
        }
        index += 1;
    }
    let mut best = (0u64, *actors.first().ok_or("no attack actor")?, Vec::new());
    for (((actor, budget), _), options) in targets.iter_mut() {
        options.sort_by_key(|o| std::cmp::Reverse(if physical { o.value }
            else { o.value * 100 / (1 + u64::from(o.heat)) }));
        let mut left = *budget;
        let mut used = HashMap::<i32, u16>::new();
        let mut plan = (0, *actor, Vec::new());
        for o in options {
            if o.value == 0 || o.heat > left { continue; }
            if o.used > 0 {
                let already = used.entry(o.ammo).or_default();
                if o.stock.saturating_sub(*already) < o.used { continue; }
                *already += o.used;
            }
            left -= o.heat;
            plan.0 += o.value;
            plan.2.push(o.id.to_string());
            if physical { break; }
        }
        if plan.0 > best.0 { best = plan; }
    }
    Ok(format!("PICK\t{}\t{}", best.1, if best.2.is_empty() { "-".into() } else { best.2.join(",") }))
}

#[test]
fn mixed_menu() {
    assert_eq!(mixed_attack("MIXED\t1\tqueen\tFIRE\nACTOR\t1\t4\n2\t600\t4\t3\t2\t1\t1\n2\t100\t2\t0\t-1\t0\t0\n2\t200\t5\t1\t2\t1\t1\n").unwrap(), "PICK\t1\t0,1");
    assert_eq!(mixed_attack("MIXED\t1\tqueen\tPHYS\nACTOR\t1\t0\n2\t500\t5\t0\t-1\t0\t0\nACTOR\t3\t0\n2\t1000\t6\t0\t-1\t0\t0\n").unwrap(), "PICK\t3\t0");
    assert_eq!(mixed_attack("MIXED\t1\tqueen\tFIRE\nACTOR\t1\t0\n").unwrap(), "PICK\t1\t-");
    assert_eq!(mixed_attack("MIXED\t1\tqueen\tFIRE\nACTOR\t1\t3\n1\t500\t5\t0\t-1\t0\t0\n2\t500\t5\t0\t-1\t0\t0\n").unwrap(), "PICK\t1\t1");
}

fn mixed_flip_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("BOT_MIXED_FLIP").as_deref() == Ok("1"))
}

// Version two keeps the legal identities in Java. Compare the marginal value of a
// shot against saving its ammunition and keeping heat for the next turn. The two
// support-arm choices for a prone Mek are evaluated separately.
fn mixed_volley(raw: &str) -> R<String> {
    use std::collections::{BTreeMap, HashMap};
    struct Shot {
        index: usize,
        chance: f64,
        damage: f64,
        heat: u16,
        bin: i32,
        used: u16,
        stock: u16,
        arm: u8,
        capacity: f64,
        threat: f64,
    }
    let mut rows = raw.lines();
    let head = rows.next().ok_or("missing volley")?.split('\t').collect::<Vec<_>>();
    let ["MIXED", "2", policy, "FIRE"] = head[..] else { return Err("volley header".into()); };
    role(policy)?;
    let mut actors = Vec::new();
    let mut groups = BTreeMap::new();
    let mut index = 0;
    for row in rows {
        let fields = row.split('\t').collect::<Vec<_>>();
        if let ["ACTOR", actor, budget] = fields[..] {
            let actor = number::<i32>(actor)?;
            if actors.iter().any(|&(id, _)| id == actor) { return Err("duplicate shooter".into()); }
            actors.push((actor, number::<u16>(budget)?));
            index = 0;
            continue;
        }
        let &(actor, budget) = actors.last().ok_or("missing shooter")?;
        // The short menu has no torso turns. Keep flipped and ordinary
        // shots in separate volleys even for the same actor and target.
        let (fields, posture) = match fields.as_slice() {
            [row @ .., "4"] if row.len() == 10 && mixed_flip_enabled() => (row, 4),
            row => (row, 0),
        };
        let parsed = (|| -> R<(i32, Shot)> {
            let [target, points, tn, heat, bin, used, stock, arm, hp, threat] = fields[..]
                else { return Err("volley option".into()); };
            let target = number::<i32>(target)?;
            let tn = number::<usize>(tn)?;
            if target == actor || !(2..=12).contains(&tn) { return Err("illegal shot".into()); }
            let shot = Shot {
                index, chance: [36.,35.,33.,30.,26.,21.,15.,10.,6.,3.,1.][tn-2] / 36.,
                damage: f64::from(number::<u32>(points)?) / 100., heat: number(heat)?,
                bin: number(bin)?, used: number(used)?, stock: number(stock)?, arm: number(arm)?,
                capacity: f64::from(number::<u32>(hp)?), threat: f64::from(number::<u32>(threat)?),
            };
            if shot.arm > 2 || shot.bin < -1 || (shot.bin == -1) != (shot.used == 0) || shot.used > shot.stock {
                return Err("illegal volley resource".into());
            }
            Ok((target, shot))
        })();
        match parsed {
            Ok((target, shot)) => groups.entry((actor, budget, target, posture)).or_insert_with(Vec::new).push(shot),
            Err(reason) => eprintln!("skipped offer {index} for Mek {actor}: {reason}"),
        }
        index += 1;
    }
    let mut best = (0., actors.first().ok_or("empty shooters")?.0, Vec::new());
    for ((actor, budget, _, _), shots) in groups {
        for arm in [1, 2] {
            let mut left = budget;
            let mut remaining = shots[0].capacity;
            let mut ammo = HashMap::<i32, u16>::new();
            let mut picked = Vec::new();
            let mut value = 0.;
            loop {
                let mut choice = None;
                for shot in &shots {
                    if shot.heat > left || picked.contains(&shot.index) || (shot.arm != 0 && shot.arm != arm) {
                        continue;
                    }
                    let stock = shot.stock.saturating_sub(*ammo.get(&shot.bin).unwrap_or(&0));
                    if shot.used > stock { continue; }
                    let damage = shot.chance * shot.damage.min(remaining);
                    let benefit = damage * (1. + shot.threat / (40. + shot.threat));
                    let ammo_cost = shot.damage * f64::from(shot.used) / (2. + f64::from(stock));
                    let hot = 4u16.saturating_sub(left - shot.heat) - 4u16.saturating_sub(left);
                    let gain = benefit - ammo_cost - 0.12 * f64::from(shot.heat) - 0.6 * f64::from(hot);
                    if gain > 0. && choice.is_none_or(|(prior, _, _)| gain > prior) {
                        choice = Some((gain, shot, damage));
                    }
                }
                let Some((gain, shot, damage)) = choice else { break };
                picked.push(shot.index);
                value += gain;
                remaining -= damage;
                left -= shot.heat;
                *ammo.entry(shot.bin).or_default() += shot.used;
            }
            if value > best.0 { best = (value, actor, picked); }
        }
    }
    let picks = best.2.iter().map(usize::to_string).collect::<Vec<_>>();
    Ok(format!("PICK\t{}\t{}", best.1, if picks.is_empty() { "-".into() } else { picks.join(",") }))
}

#[test]
fn mixed_weighs_targets_costs_and_support_arm() {
    let head = "MIXED\t2\tqueen\tFIRE\nACTOR\t101\t15\n";
    let poor = "201\t2000\t12\t7\t2\t1\t2\t0\t100\t30\n";
    let arms = "203\t500\t4\t3\t-1\t0\t0\t1\t30\t20\n203\t500\t5\t3\t-1\t0\t0\t2\t30\t20\n";
    assert_eq!(mixed_volley(&format!("{head}{poor}")).unwrap(), "PICK\t101\t-");
    assert_eq!(mixed_volley(&format!("{head}{poor}{arms}")).unwrap(), "PICK\t101\t1");
    let bad = poor.replace("\t2\t1\t2\t", "\t2\t3\t2\t");
    assert_eq!(mixed_volley(&format!("{head}{bad}{arms}")).unwrap(), "PICK\t101\t1");
    let spent = "203\t500\t2\t3\t-1\t0\t0\t0\t2\t0\n".repeat(2);
    assert_eq!(mixed_volley(&format!("{head}{spent}")).unwrap(), "PICK\t101\t0");
}
