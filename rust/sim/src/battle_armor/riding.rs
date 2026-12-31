//! Ground carriers. Slot indices are local to the host. A bay never shields
//! a carrier, even when the same host also has external transporters.
use super::{
    resolve::{hit, Impact, Packet},
    survivors,
};
use crate::{
    hex::Coord,
    mech::{LOC_CT, LOC_LT, LOC_RT},
    unit::*,
};
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Mek,
    Tank,
}

pub fn exposure(host: Host, live: u8) -> Vec<(Location, u8)> {
    let mut result = Vec::new();
    let mut push = |loc, mask| {
        if mask & live != 0 {
            result.push((loc, mask & live))
        }
    };
    match host {
        Host::Mek => {
            for (i, (internal, rear)) in [
                (LOC_RT, false),
                (LOC_LT, false),
                (LOC_RT, true),
                (LOC_LT, true),
                (LOC_CT, true),
                (LOC_CT, false),
            ]
            .into_iter()
            .enumerate()
            {
                push(
                    Location::Mek {
                        internal: internal as u8,
                        rear,
                    },
                    1 << i,
                );
            }
        }
        Host::Tank => {
            push(Location::Right, 3);
            push(Location::Left, 12);
            push(Location::Rear, 48);
        }
    }
    result
}

pub fn refresh(link: &mut Attachment, s: &Squad, host: Host, guns: &[(EquipmentId, Location)]) {
    link.exposure = match link.connection {
        Connection::Grips(_) | Connection::Clamps(_) => exposure(host, survivors(s)),
        _ => vec![],
    };
    link.blocked = guns
        .iter()
        .filter_map(|&(id, loc)| link.exposure.iter().any(|(l, _)| *l == loc).then_some(id))
        .collect();
}

/// Apply a server-legal carrier LOAD after capacity, elevation and slot checks.
/// Eligibility and MP cost belong to the actual compiled path, not the sheet.
pub fn load(
    state: &mut MixedState,
    rider: EntityId,
    host: Unit<'_>,
    slot: Connection,
    round: u32,
    guns: &[(EquipmentId, Location)],
) -> bool {
    let kind = match host.kind() {
        UnitKind::Mek => Host::Mek,
        UnitKind::Ground => Host::Tank,
        _ => return false,
    };
    if matches!(slot, Connection::Swarm)
        || rider == host.id()
        || !host.alive()
        || host.hex().is_none()
        || matches!(host,Unit::Other(h) if h.doomed)
        || state.links.iter().any(|a| {
            a.rider == rider
                || a.rider == host.id()
                || (a.host == host.id()
                    && matches!(slot, Connection::Grips(_) | Connection::Clamps(_))
                    && matches!(a.connection, Connection::Grips(_) | Connection::Clamps(_)))
        })
    {
        return false;
    }
    let Some(u) = state.others.iter_mut().find(|u| u.id == rider) else {
        return false;
    };
    let Body::BattleArmor(s) = &u.body else {
        return false;
    };
    if u.team != host.team()
        || !u.alive
        || u.doomed
        || u.pose.hex != host.hex()
        || u.mobility.hexes_moved != 0
        || survivors(s) == 0
    {
        return false;
    }
    let mut link = Attachment {
        rider,
        host: host.id(),
        connection: slot,
        since_round: round,
        since_phase: "MOVEMENT".into(),
        blocked: vec![],
        exposure: vec![],
    };
    refresh(&mut link, s, kind, guns);
    u.pose.hex = None;
    u.mobility.moved = true;
    state.links.push(link);
    true
}

/// damageExternalPassenger. Roll for avoidance, then use the already selected
/// one of the two live tank riders. Return the remainder to the host.
pub fn intercept(
    state: &mut MixedState,
    host: EntityId,
    kind: Host,
    loc: Location,
    roll: u8,
    second: bool,
    points: u32,
    guns: &[(EquipmentId, Location)],
) -> Option<u32> {
    if !(1..=6).contains(&roll) {
        return None;
    }
    let Some(link) = state.links.iter_mut().find(|l| {
        l.host == host && matches!(l.connection, Connection::Grips(_) | Connection::Clamps(_))
    }) else {
        return Some(points);
    };
    let u = state.others.iter_mut().find(|u| u.id == link.rider)?;
    let Body::BattleArmor(s) = &u.body else {
        return None;
    };
    refresh(link, s, kind, guns);
    let Some(&(_, mask)) = link.exposure.iter().find(|(l, _)| *l == loc) else {
        return Some(points);
    };
    if roll < 5 || u.doomed || !u.alive {
        return Some(points);
    }
    let n = if second {
        8 - mask.leading_zeros() as u8
    } else {
        1 + mask.trailing_zeros() as u8
    };
    // Only ordinary BA armour has this damage budget. Decline unmodelled protection.
    if s.suits[n as usize - 1].section.armor_type != 28 {
        return None;
    }
    let absorbed = hit(u, Impact::Direct(n), Packet::Normal, points)?;
    if let Body::BattleArmor(after) = &u.body {
        refresh(link, after, kind, guns)
    }
    Some(points - absorbed)
}

pub fn unload(state: &mut MixedState, rider: EntityId, host: EntityId, landing: Pose) -> bool {
    if landing.hex.is_none() {
        return false;
    }
    let Some(i) = state
        .links
        .iter()
        .position(|l| l.rider == rider && l.host == host && l.connection != Connection::Swarm)
    else {
        return false;
    };
    let Some(u) = state
        .others
        .iter_mut()
        .find(|u| u.id == rider && u.alive && !u.doomed)
    else {
        return false;
    };
    state.links.remove(i);
    u.pose = landing;
    u.mobility.moved = true;
    true
}

/// TWGameManager.destroyEntity. Legal escape is supplied by the board resolver.
/// For a Mek only external squads can survive. Full ground tanks use 1..4.
pub fn wreck(
    state: &mut MixedState,
    rider: EntityId,
    host: EntityId,
    kind: Host,
    survivable: bool,
    die: u8,
    escape: Option<Pose>,
) -> Option<bool> {
    let link = state.attachment(rider)?;
    if link.host != host || link.connection == Connection::Swarm || !(1..=6).contains(&die) {
        return None;
    }
    let lives = survivable
        && match kind {
            Host::Mek => !matches!(link.connection, Connection::Bay(_)) && die <= 2,
            Host::Tank => die <= 4,
        };
    if lives && escape.is_some_and(|pose| unload(state, rider, host, pose)) {
        return Some(true);
    }
    let u = state.others.iter_mut().find(|u| u.id == rider)?;
    u.alive = false;
    u.pose.hex = None;
    state.links.retain(|a| a.rider != rider);
    Some(false)
}

type Result<T> = std::result::Result<T, &'static str>;
fn num<T: FromStr>(v: &str) -> Result<T> {
    v.parse().map_err(|_| "bad transport field")
}

/// Ground carrier route menu. Java validates the terrain, cargo and turn.
/// One frame per candidate pair, with the opportunity cost of leaving the
/// squad on foot or retaining it for another turn.
fn score_pair(frame: &str, role: u8) -> Result<Pair> {
    let mut rows = frame.strip_suffix("\nEND\n").ok_or("ride end")?.lines();
    let fields: Vec<_> = rows.next().ok_or("ride header")?.split('\t').collect();
    let ["RIDE1", policy, carrier, rider, body, kind, slot, aboard, live, strength, anti, foot, range, start, blocked, speed] =
        fields.as_slice()
    else {
        return Err("ride header");
    };
    let host: i32 = num(carrier)?;
    let passenger: i32 = num(rider)?;
    let mask: u8 = num(live)?;
    let suits: u8 = num(strength)?;
    let _: u32 = num(slot)?;
    let distance: u16 = num(start)?;
    let cruise: u16 = num(speed)?;
    let mobility: u16 = num(foot)?;
    let reach: u16 = num(range)?;
    let loss = u32::from(num::<u16>(blocked)?) as f64 / 100.;
    if !matches!((*policy, role), ("queen", 12) | ("council", 17))
        || host < 0
        || passenger < 0
        || host == passenger
        || !matches!(*body, "mek" | "tank")
        || !matches!(*kind, "grips" | "clamps" | "bay")
        || !matches!(*aboard, "0" | "1")
        || !matches!(*anti, "0" | "1")
        || mask == 0
        || mask > 63
        || suits > 6
        || suits == 0
        || *kind == "bay" && loss != 0.
    {
        return Err("ride state");
    }
    let loaded = *aboard == "1";
    let risk = if role == 17 { 1.2 } else { 1. };
    let mut best = None;
    let mut foot = None;
    for (i, row) in rows.enumerate() {
        let r: Vec<_> = row.split('\t').collect();
        let [version, action, x, y, z, mp, remaining, cover, path, extra @ ..] = r.as_slice() else {
            return Err("ride option");
        };
        // R2 carries position-specific expected losses in hundredths of a point.
        // Old R1 menus keep exactly their original replay semantics.
        let adjust = match (*version, extra) {
            ("R1", []) => 0.,
            ("R2", [threat, shield, useful]) => {
                let loss = f64::from(num::<u32>(threat)?) / 100.;
                let absorbed = f64::from(num::<u32>(shield)?) / 100.;
                let reach_value = f64::from(num::<u32>(useful)?) / 100.;
                if absorbed > loss || (*kind == "bay" && absorbed != 0.) { return Err("passenger cover"); }
                reach_value - risk * (loss - absorbed)
            }
            _ => return Err("ride forecast"),
        };
        let pos = Coord::new(num(x)?, num(y)?);
        let _: i16 = num(z)?;
        let mp: u16 = num(mp)?;
        let d: u16 = num(remaining)?;
        let cover: u8 = num(cover)?;
        if i >= 4096
            || pos.x < 0
            || pos.y < 0
            || path.is_empty()
            || !matches!(
                (loaded, *action),
                (true, "STAY" | "UNLOAD") | (false, "FOOT" | "LOAD")
            )
        {
            return Err("ride action");
        }
        let advance = f64::from(distance) - f64::from(d);
        let in_range = d <= reach;
        let exposure = if *kind == "bay" {
            0.
        } else {
            risk * (loss * 0.12 + 0.18 * f64::from(mask.count_ones()))
        };
        let opportunity = if distance <= reach {
            f64::from(suits) * 1.5
        } else {
            0.
        };
        let value = match *action {
            // LOAD ends movement. Compare the next carried leg with two foot turns.
            "FOOT" => f64::from(mobility.saturating_mul(2).min(distance)) + opportunity,
            "LOAD" => advance + f64::from(cruise.saturating_sub(1).min(d)) - exposure - 0.25,
            "STAY" => advance - exposure + if d > reach { 1.5 } else { 0. },
            "UNLOAD" => {
                advance
                    + if in_range {
                        f64::from(suits) + f64::from(cover)
                    } else {
                        -f64::from(d - reach)
                    }
                    + if *anti == "1" && d == 0 { 3. } else { 0. }
            }
            _ => return Err("ride action"),
        } - 0.03 * f64::from(mp) + adjust;
        if *action == "FOOT" {
            if foot.replace(value).is_some() {
                return Err("duplicate outside option");
            }
        }
        if best.is_none_or(|(_, v)| value > v) {
            best = Some((i, value))
        }
    }
    let (index, value) = best.ok_or("no transport order")?;
    let gain = if loaded {
        if foot.is_some() {
            return Err("loaded foot option");
        }
        value
    } else {
        value - foot.ok_or("no foot option")?
    };
    Ok(Pair {
        host,
        passenger,
        index,
        gain,
        loaded,
    })
}

#[derive(Clone, Copy)]
struct Pair {
    host: i32,
    passenger: i32,
    index: usize,
    gain: f64,
    loaded: bool,
}

pub fn choose(frame: &str, role: u8) -> Result<String> {
    let p = score_pair(frame, role)?;
    Ok(format!("RIDE1\t{}\t{}\t{}", p.host, p.passenger, p.index))
}

// Maximum-weight matching. Give each empty carrier its own zero-cost
// alternative to loading. A carrier with a passenger must choose a route.
fn assign(edges: &[Pair]) -> Result<Vec<usize>> {
    let mut hosts = Vec::new();
    let mut riders = Vec::new();
    for e in edges {
        if !hosts.contains(&e.host) { hosts.push(e.host); }
        if !riders.contains(&e.passenger) { riders.push(e.passenger); }
    }
    if hosts.len() + riders.len() > crate::mech::MOST_UNITS
        || riders.iter().any(|r| hosts.contains(r))
    {
        return Err("carrier roster");
    }

    // Hungarian algorithm. Row and column zero are reserved for the
    // start of an augmenting path. Unavailable pairings cost infinity.
    let rows = hosts.len();
    let cols = riders.len() + rows;
    let mut cost = vec![vec![f64::INFINITY; cols + 1]; rows + 1];
    let mut offers = vec![vec![None; riders.len() + 1]; rows + 1];
    for (row, &host) in hosts.iter().enumerate() {
        let i = row + 1;
        let loaded = edges.iter().any(|e| e.host == host && e.loaded);
        if !loaded { cost[i][riders.len() + i] = 0.; }
        for (index, e) in edges.iter().enumerate().filter(|(_, e)| e.host == host) {
            if e.loaded != loaded { return Err("inconsistent host load"); }
            if !loaded && e.gain <= 0. { continue; }
            let j = 1 + riders.iter().position(|&id| id == e.passenger).unwrap();
            cost[i][j] = -e.gain;
            offers[i][j] = Some(index);
        }
    }
    let owner = minimum_assignment(&cost)?;
    let mut chosen: Vec<_> = (1..=riders.len()).filter_map(|j| offers[owner[j]][j]).collect();
    chosen.sort_by(|&a, &b| edges[b].gain.total_cmp(&edges[a].gain).then(a.cmp(&b)));
    Ok(chosen)
}

// Add one row at a time. The cheapest path to a free column may
// reassign earlier rows, so two carriers can compete for one squad.
fn minimum_assignment(cost: &[Vec<f64>]) -> Result<Vec<usize>> {
    let (rows, cols) = (cost.len(), cost[0].len());
    let mut row_price = vec![0.; rows];
    let mut col_price = vec![0.; cols];
    let mut owner = vec![0; cols];
    for row in 1..rows {
        owner[0] = row;
        let mut col = 0;
        let mut used = vec![false; cols];
        let mut slack = vec![f64::INFINITY; cols];
        let mut previous = vec![0; cols];
        while owner[col] != 0 {
            used[col] = true;
            let i = owner[col];
            let (mut delta, mut next) = (f64::INFINITY, 0);
            for j in 1..cols {
                if used[j] { continue; }
                let reduced = cost[i][j] - row_price[i] - col_price[j];
                if reduced < slack[j] {
                    slack[j] = reduced;
                    previous[j] = col;
                }
                if slack[j] < delta {
                    delta = slack[j];
                    next = j;
                }
            }
            if !delta.is_finite() { return Err("no consistent assignment"); }
            for j in 0..cols {
                if used[j] {
                    row_price[owner[j]] += delta;
                    col_price[j] -= delta;
                } else {
                    slack[j] -= delta;
                }
            }
            col = next;
        }
        while col != 0 {
            owner[col] = owner[previous[col]];
            col = previous[col];
        }
    }
    Ok(owner)
}

pub fn fleet(frame: &str, role: u8) -> Result<String> {
    let (head, body) = frame.split_once('\n').ok_or("fleet header")?;
    if !matches!(
        (head, role),
        ("FLEET2\tqueen", 12) | ("FLEET2\tcouncil", 17)
    ) {
        return Err("fleet policy");
    }
    let mut edges = Vec::new();
    for menu in body.split_inclusive("\nEND\n") {
        if edges.len() >= crate::mech::MOST_UNITS.pow(2) / 4 {
            return Err("too many ride pairs");
        }
        let p = score_pair(menu, role)?;
        if edges
            .iter()
            .any(|e: &Pair| e.host == p.host && e.passenger == p.passenger)
        {
            return Err("duplicate ride edge");
        }
        edges.push(p);
    }
    if edges.is_empty() {
        return Err("empty fleet");
    }
    let choices = assign(&edges)?;
    let mut result = String::from("FLEET2");
    for i in choices {
        let e = edges[i];
        result.push_str(&format!("\t{}:{}:{}", e.host, e.passenger, e.index));
    }
    if result == "FLEET2" {
        result.push_str("\tFOOT");
    }
    Ok(result)
}

#[test]
fn a_loaded_carrier_still_gets_an_order_after_256_possible_pickups() {
    let mut request = String::from("FLEET2\tqueen\n");
    for host in 1..=16 {
        for rider in 20..=35 {
            request.push_str(&format!("RIDE1\tqueen\t{host}\t{rider}\ttank\tbay\t0\t0\t15\t4\t1\t3\t3\t8\t0\t5\n"));
            request.push_str("R1\tFOOT\t3\t3\t0\t0\t8\t0\tHOLD\nEND\n");
        }
    }
    request.push_str("RIDE1\tqueen\t17\t36\ttank\tbay\t0\t1\t15\t4\t1\t3\t3\t8\t0\t5\n");
    request.push_str("R1\tSTAY\t3\t3\t0\t0\t8\t0\tHOLD\nEND\n");
    assert_eq!(fleet(&request, 12).unwrap(), "FLEET2\t17:36:0");
}

#[test]
fn two_carriers_compete_for_the_same_squad() {
    let edge = |host, passenger, gain| Pair {
        host,
        passenger,
        index: 1,
        gain,
        loaded: false,
    };
    let choices = assign(&[
        edge(1, 3, 9.),
        edge(1, 4, 8.),
        edge(2, 3, 7.),
        edge(2, 4, 1.),
    ])
    .unwrap();
    assert_eq!(choices, [1, 2]);
    assert!(assign(&[edge(1, 3, -1.)]).unwrap().is_empty());
}
