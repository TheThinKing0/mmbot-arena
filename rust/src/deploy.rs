// Deployment on the map: "Any", the center and zones drawn by the players (Core pp.37, 218; the sides take turns). Edges and
// corners are walked on instead (`bot_sim::map_entry`). Each turn a side chooses a unit, its hex and its facing.
//
// `rule` is the fixed placement the kit used before. `choose` compares its place with others by playing on: the units still
// to come are placed by a mix of styles, then a few rounds are simulated and the position is scored.
use super::*;
use bot_sim::{bldbridge6, bldfall6, bldhit6, map_entry, mech::Mech};

/// Units with `alive` are in the game. Those on the map have `placed`, those that will walk on have `walk_on`, the others
/// a zone each.
#[derive(Clone)]
pub struct Table {
    pub board: Board,
    pub mechs: Vec<Mech>,
    pub placed: Vec<bool>,
    /// Hexes in which the unit may be placed; empty for a unit that has none.
    pub zones: Vec<Vec<Coord>>,
    /// The kind of zone, for `rule`.
    pub kinds: Vec<Zone>,
    /// The sides of this and the later deployment turns.
    pub turns: Vec<u8>,
    /// The units that may take the first of these turns, if not all of the side.
    pub may: Option<Vec<usize>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// The whole map: nothing is known of where the unit will stand.
    Any,
    /// "Any" with a frame of its own.
    Frame,
    /// The center or a drawn zone.
    Other,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place { pub unit: usize, pub hex: Coord, pub facing: u8 }

/// How a side likes to stand. `PLAIN` is the rule.
#[derive(Clone, Copy)]
struct Style {
    /// Hexes from the nearest enemy, in place of just out of its longest range.
    apart: Option<i32>,
    /// Weights: near the edge of the map, close to friends, in cover, close to the center.
    edge: f64, friends: f64, cover: f64, center: f64,
    /// Random part of the cost.
    noise: f64,
}
const PLAIN: Style = Style { apart: None, edge: 1.0, friends: 1.0, cover: 1.0, center: 0.0, noise: 0.0 };
/// The styles that propose places, after the rule.
const STYLES: [Style; 7] = [
    Style { apart: Some(6), edge: 0.0, friends: 0.3, cover: 1.5, center: 0.0, noise: 0.0 },
    Style { apart: Some(10), edge: 0.0, friends: 0.5, cover: 1.5, center: 0.0, noise: 0.0 },
    Style { apart: Some(14), edge: 0.0, friends: 0.5, cover: 2.0, center: 0.0, noise: 0.0 },
    Style { apart: Some(19), edge: 0.3, friends: 0.5, cover: 2.0, center: 0.0, noise: 0.0 },
    Style { apart: None, edge: 1.0, friends: 0.0, cover: 2.0, center: 0.0, noise: 3.0 },
    Style { apart: Some(12), edge: 0.0, friends: 0.0, cover: 4.0, center: 0.5, noise: 3.0 },
    Style { apart: Some(16), edge: 0.0, friends: 1.5, cover: 1.0, center: 0.0, noise: 3.0 },
];

const DEEPEST: i32 = 6;
const FARTHEST_RANGE: i32 = 25;

/// What stays the same for every hex a unit could stand on.
struct Plan { threats: Vec<Coord>, range: i32, home: usize, friends: Vec<Coord>, forward: i32, center: Coord, target: Coord }

fn center(b: &Board) -> Coord { Coord::new(b.width / 2, b.height / 2) }
fn nearest(places: &[Coord], c: Coord) -> i32 { places.iter().map(|p| p.distance(c)).min().unwrap_or(0) }
fn edge_distance(b: &Board, c: Coord, edge: usize) -> i32 {
    i32::from(match edge { 0 => c.y, 1 => b.height - 1 - c.y, 2 => c.x, _ => b.width - 1 - c.x })
}
fn edge_middle(b: &Board, edge: usize) -> Coord {
    match edge {
        0 => Coord::new(b.width / 2, 0),
        1 => Coord::new(b.width / 2, b.height - 1),
        2 => Coord::new(0, b.height / 2),
        _ => Coord::new(b.width - 1, b.height / 2),
    }
}

impl Table {
    fn standing(&self, i: usize) -> bool { self.mechs[i].alive && self.placed[i] }
    fn to_place(&self, i: usize) -> bool { self.mechs[i].alive && !self.placed[i] && self.mechs[i].walk_on == 0 && !self.zones[i].is_empty() }
    pub fn pool(&self, side: u8) -> Vec<usize> {
        (0..self.mechs.len()).filter(|&i| self.mechs[i].team == side && self.to_place(i) && self.may.as_ref().is_none_or(|m| m.contains(&i))).collect()
    }

    fn plan(&self, i: usize) -> Plan {
        let (b, me) = (&self.board, &self.mechs[i]);
        let (mut threats, mut range) = (vec![], 0);
        for (j, e) in self.mechs.iter().enumerate().filter(|(_, e)| e.alive && e.team != me.team) {
            if self.placed[j] {
                threats.push(e.pos);
            } else if e.walk_on != 0 {
                threats.extend(map_entry::edge_hexes(b, e.walk_on - 1));
            } else if self.kinds[j] != Zone::Any && !self.zones[j].is_empty() {
                threats.extend(&self.zones[j]);
            } else {
                continue; // it could come from any side
            }
            range = (0..e.num_weapons as usize).filter(|&w| !e.weapons[w].destroyed).map(|w| e.weapons[w].wtype.spec().long_range).fold(range, i32::max);
        }
        threats.sort_unstable_by_key(|c| (c.x, c.y));
        threats.dedup();
        let friends = (0..self.mechs.len()).filter(|&j| j != i && self.standing(j) && self.mechs[j].team == me.team).map(|j| self.mechs[j].pos).collect();
        let (mut weight, mut reach) = (0f64, 0f64);
        for w in (0..me.num_weapons as usize).filter(|&w| !me.weapons[w].destroyed) {
            let s = me.weapons[w].wtype.spec();
            let tons = f64::from(s.crit_slots.max(1));
            weight += tons;
            reach += tons * f64::from(s.long_range);
        }
        let mean = if weight > 0.0 { reach / weight } else { 0.0 };
        let forward = if me.effective_walk_mp() <= 3 || mean >= 15.0 { 1 } else if mean <= 10.0 { 3 } else { 2 };
        let home = usize::from(me.team) + if i32::from(b.width) > i32::from(b.height) * 5 / 4 { 2 } else { 0 };
        let mid = center(b);
        let target = if threats.is_empty() { mid } else {
            let n = threats.len() as i64;
            let (x, y) = threats.iter().fold((0i64, 0i64), |a, c| (a.0 + i64::from(c.x), a.1 + i64::from(c.y)));
            Coord::new((x / n) as i16, (y / n) as i16)
        };
        Plan { threats, range: range.min(FARTHEST_RANGE), home, friends, forward, center: mid, target }
    }

    /// No building in the hex, and no bridge too low to stand under (Core p.53).
    fn unbuilt(&self, i: usize, c: Coord) -> bool {
        let b = &self.board;
        b.get(c).building_class == 0
            && (!b.has_bld() || !bldbridge6::is_bridge(b.site(c)) || bldbridge6::clears(b.site(c), self.mechs[i].prone))
    }

    /// The hexes of the zone, without other units, fire, magma, a bridge too low to stand under (Core p.53) and small parts of the map
    /// that the unit could not walk out of.
    fn sites(&self, i: usize) -> Vec<Coord> {
        let (b, m) = (&self.board, &self.mechs[i]);
        let taken: Vec<Coord> = (0..self.mechs.len()).filter(|&j| self.standing(j)).map(|j| self.mechs[j].pos).collect();
        let good = |c: &Coord| { let h = b.get(*c); h.fire == 0 && h.magma == 0 && !h.pit && !h.impassable && !h.acid && h.water < 2 && self.unbuilt(i, *c) };
        let mut out: Vec<Coord> = self.zones[i].iter().copied().filter(|c| b.in_bounds(*c) && !taken.contains(c) && good(c)).collect();
        let step = if m.has_hip_or_leg_level_restriction() { 1 } else { 2 };
        let mut part = vec![0u16; b.hexes.len()];
        let mut sizes = vec![0usize];
        for &c in &out {
            if part[b.index(c)] != 0 { continue; }
            sizes.push(0);
            let k = sizes.len() - 1;
            let mut queue = vec![c];
            part[b.index(c)] = k as u16;
            while let Some(from) = queue.pop() {
                sizes[k] += 1;
                for d in 0..6 {
                    let to = from.neighbor(d);
                    if !b.in_bounds(to) || part[b.index(to)] != 0 { continue; }
                    let (h, t) = (b.get(from), b.get(to));
                    if t.water < 2 && !t.pit && !t.impassable && (i32::from(t.floor_elevation()) - i32::from(h.floor_elevation())).abs() <= step {
                        part[b.index(to)] = k as u16;
                        queue.push(to);
                    }
                }
            }
        }
        let largest = sizes.iter().copied().max().unwrap_or(0);
        out.retain(|c| sizes[part[b.index(*c)] as usize] * 2 >= largest);
        out
    }

    fn cover(&self, c: Coord, target: Coord) -> f64 {
        let h = self.board.get(c);
        let front = c.neighbor(c.direction_to(target));
        1.25 * f64::from(h.woods.min(2))
            + if c != target && self.board.in_bounds(front) && self.board.get(front).elevation == h.elevation + 1 { 2.0 } else { 0.0 }
    }

    fn cost(&self, p: &Plan, c: Coord, reach: i32, s: &Style) -> f64 {
        let b = &self.board;
        let depth = (0..4).map(|e| edge_distance(b, c, e)).min().unwrap();
        let deepest = p.forward.max(DEEPEST.min(i32::from(b.width.min(b.height)) / 4));
        let mut cost = s.edge * (4.0 * f64::from((depth - deepest).max(0)) + if depth == 0 { 1.0 } else { 0.0 });
        if p.threats.is_empty() {
            cost += match s.apart {
                None => 3.0 * f64::from((edge_distance(b, c, p.home) - p.forward).abs()) + 0.6 * f64::from(c.distance(edge_middle(b, p.home))),
                // nothing is known: this far from the other edge
                Some(n) => 1.5 * f64::from((edge_distance(b, c, p.home ^ 1) - n.min(edge_distance(b, edge_middle(b, p.home), p.home ^ 1))).abs())
                    + 0.3 * f64::from(c.distance(p.center)),
            };
        } else {
            let wanted = s.apart.map_or(reach.min(p.range + 4) - p.forward, |n| n.min(reach));
            let d = nearest(&p.threats, c);
            cost += if d < wanted { 3.0 * f64::from(wanted - d) } else { (if s.apart.is_some() { 1.5 } else { 0.5 }) * f64::from(d - wanted) };
            cost += 0.25 * f64::from(c.distance(p.center));
        }
        if !p.friends.is_empty() && s.friends > 0.0 {
            let gap = nearest(&p.friends, c);
            let mean = p.friends.iter().map(|f| f64::from(f.distance(c))).sum::<f64>() / p.friends.len() as f64;
            cost += s.friends * (if gap <= 1 { 1.5 } else { 5.0 * f64::from(gap - 2) } + 1.5 * (mean - 2.0).max(0.0));
        }
        cost + s.center * f64::from(c.distance(p.center)) - s.cover * self.cover(c, p.target)
    }

    fn by_style(&self, i: usize, sites: &[Coord], s: &Style, rng: &mut Rng) -> Option<Place> {
        let p = self.plan(i);
        let b = &self.board;
        let near = i32::from(b.width.min(b.height)) / 4;
        let corner = |c: Coord| edge_distance(b, c, 0).min(edge_distance(b, c, 1)) < near && edge_distance(b, c, 2).min(edge_distance(b, c, 3)) < near;
        let free: Vec<Coord> = sites.iter().copied().filter(|&c| (0..self.mechs.len()).all(|j| !self.standing(j) || self.mechs[j].pos != c)).collect();
        // The distance from the enemy that this map allows, without its corners, where a force would be penned in.
        let open = free.iter().filter(|&&c| !corner(c)).map(|&c| nearest(&p.threats, c)).max();
        let reach = open.or_else(|| free.iter().map(|&c| nearest(&p.threats, c)).max())?;
        let hex = free.iter().map(|&c| (self.cost(&p, c, reach, s) + if s.noise > 0.0 { s.noise * f64::from(rng.next_f32()) } else { 0.0 }, c))
            .fold(None, |a: Option<(f64, Coord)>, x| if a.is_none_or(|a| x.0 < a.0) { Some(x) } else { a })?.1;
        Some(Place { unit: i, hex, facing: if hex == p.target { self.mechs[i].facing } else { hex.direction_to(p.target) } })
    }

    fn put(&mut self, p: Place) {
        let m = &mut self.mechs[p.unit];
        let stand = bldfall6::start_stand(&self.board, p.hex, m.prone);
        bldhit6::put(m, (p.hex, stand));
        m.facing = p.facing;
        self.placed[p.unit] = true;
    }
    pub fn put_turn(&mut self, p: Place) {
        self.put(p);
        self.turns.remove(0);
        self.may = None;
    }
}

/// The placement of the kit before 0.1.3, for the first unit of the side to place: with "Any" a formation near an edge, in
/// other zones the dry hex nearest the center of the map.
pub fn rule(t: &Table) -> Option<Place> {
    let i = *t.pool(*t.turns.first()?).first()?;
    rule_of(t, i)
}
fn rule_of(t: &Table, i: usize) -> Option<Place> {
    let dry: Vec<Coord> = t.zones[i].iter().copied().filter(|&c| t.board.get(c).water == 0).collect();
    if t.kinds[i] == Zone::Other {
        let mid = center(&t.board);
        // On a board without structures a building of release 0.1.3 is no bar here, as there.
        let free = dry.into_iter().filter(|&c| !t.board.has_bld() || t.unbuilt(i, c)).filter(|&c| (0..t.mechs.len()).all(|j| !t.standing(j) || t.mechs[j].pos != c));
        let hex = free.min_by_key(|c| c.distance(mid))?;
        return Some(Place { unit: i, hex, facing: if hex == mid { t.mechs[i].facing } else { hex.direction_to(mid) } });
    }
    let sites: Vec<Coord> = t.sites(i).into_iter().filter(|&c| t.board.get(c).water == 0).collect();
    t.by_style(i, &sites, &PLAIN, &mut Rng::new(0))
}

/// Rounds simulated after the deployment, all simulations of one decision with six Meks, and by how many standard errors of the
/// difference another place must beat the rule's.
struct Budget { rounds: u32, playouts: usize, doubt: f64 }
fn budget() -> &'static Budget {
    static C: std::sync::OnceLock<Budget> = std::sync::OnceLock::new();
    C.get_or_init(|| Budget {
        rounds: env_u32("BOT_DEPLOY_ROUNDS", 3),
        playouts: env_u32("BOT_DEPLOY_PLAYOUTS", 160) as usize,
        doubt: f64::from(env_u32("BOT_DEPLOY_DOUBT", 10)) / 10.0,
    })
}
/// With more Meks than this in the game the rule places them. MegaMek asks once for each Mek, so what counts is the wait for a whole
/// side: with one thread about a minute at 4 to 12 a side, but 3 minutes at 16 and 7 to 8 at 24 (25 December 2026, provisional).
const MOST_MEKS: usize = 24;
/// The simulations for a decision with `n` Meks: one costs about the square of their number, and MegaMek waits 60 seconds.
fn playouts(n: usize) -> usize { (budget().playouts * 36 / (n * n).max(1)).min(budget().playouts) }
// Deployment simulates whole rounds. On built maps a single move
// enumerates alternative surfaces, including both sides of a bridge.
// Bound the number of playouts before building the first comparison,
// but only beyond two sheets or with several bridges. Ordinary cities
// keep every playout.
fn deployment_work(board: &Board, meks: usize) -> usize {
    let full = playouts(meks);
    let large = i32::from(board.width) * i32::from(board.height) > 2 * 16 * 34;
    if !bot_sim::stability() || !board.has_bld() || !large && board.spans().len() < 2 { return full; }
    let layers = 1 << board.spans().len().min(3);
    full.min((48 / layers).max(16))
}

fn model() -> u8 {
    static C: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *C.get_or_init(|| env_u32("BOT_DEPLOY_MODEL", 1) as u8)
}

/// Places for this turn: the rule's first, then others for up to four units.
fn candidates(t: &Table, sites: &[Vec<Coord>], seed: u64) -> Vec<Place> {
    let side = t.turns[0];
    let mut rng = Rng::new(seed ^ 0x6158_DE91_0F00_0001);
    let pool = t.pool(side);
    let mut out: Vec<Place> = vec![];
    let mut add = |p: Option<Place>| if let Some(p) = p { if !out.iter().any(|q: &Place| q.unit == p.unit && q.hex.distance(p.hex) < 2) { out.push(p); } };
    add(rule(t));
    for (n, &i) in pool.iter().take(4).enumerate() {
        if n > 0 { add(rule_of(t, i)); }
        for s in &STYLES { add(t.by_style(i, &sites[i], s, &mut rng)); }
    }
    out
}

/// The later turns: each side places its units in turn, by the rule half of the time, else by another style.
fn fill(t: &mut Table, sites: &[Vec<Coord>], rng: &mut Rng) {
    let habits: [Style; 2] = [0, 1].map(|_| if rng.d6() <= 3 { PLAIN } else { STYLES[rng.gen_range(STYLES.len())] });
    while let Some(side) = (!t.turns.is_empty()).then(|| t.turns.remove(0)) {
        let pool = t.pool(side);
        if pool.is_empty() { continue; }
        let i = pool[rng.gen_range(pool.len())];
        let style = Style { noise: habits[side as usize].noise.max(2.0), ..habits[side as usize] };
        match t.by_style(i, &sites[i], &style, rng) {
            Some(p) => t.put(p),
            None => t.mechs[i].alive = false,
        }
    }
}

/// One simulation: the rest of the deployment and a few rounds, then the score of the position for `side`.
fn playout(t: &Table, sites: &[Vec<Coord>], first: Place, side: u8, seed: u64, rounds: u32) -> Option<f64> {
    let now = t;
    let mut t = now.clone();
    // Orders draw from their own stream, so that every candidate meets the same dice.
    let (mut place, mut dice, mut orders) = (Rng::new(seed ^ 0xDE91_0F11), Rng::new(seed), Rng::new(seed ^ 0x6158_8C0C_A11C_E5ED));
    t.put_turn(first);
    fill(&mut t, sites, &mut place);
    for i in 0..t.mechs.len() { if !t.placed[i] && t.mechs[i].walk_on == 0 { t.mechs[i].alive = false; } }
    let mut s = PublicState { board: t.board, mechs: t.mechs, order: vec![], focus: [None; 2] };
    if s.board.has_bld() {
        // MegaMek has weighed the units that stood there before this turn.
        bldfall6::weigh_placed(&mut s.board, &mut s.mechs, |i| !now.placed[i], &mut dice);
    }
    let own = model();
    let cfg = playout_cfg();
    for round in 0..rounds {
        if result(&s) != "truncated" { break; }
        bot_sim::combat::begin_round(&mut s.mechs);
        s.focus = std::array::from_fn(|t| select_lance_focus_target_los(&s.board, &s.mechs, t as u8));
        let (l, w) = s.board.initiative.roll(&mut dice);
        s.order = compute_movement_order(&s.mechs, l, w);
        steps6::before_movement(round == 0, &s.board, &mut s.mechs, l, &mut steps6::Shared);
        while !s.order.is_empty() && result(&s) == "truncated" && !overlap(&s) {
            if ponder::cancelled() { return None; }
            playout_activate(&mut s, side, own, own, cfg);
            let a = s.actor();
            let m = playout_move(&s, &mut orders, side, own, own, cfg);
            apply_move(&mut s.board, &mut s.mechs, a, m, &mut dice);
            if !s.mechs[a].mid_move() { s.order.remove(0); }
            drop_dead(&mut s);
        }
        if result(&s) != "truncated" || overlap(&s) { break; }
        steps6::before_fire(&mut s.board, &mut s.mechs, l, &mut steps6::Shared, &mut dice);
        let mut shots = vec![];
        for t in 0..2u8 { shots.extend(playout_volley(&s, t, side, own, own, cfg)); }
        shots.sort_by_key(|d| d.attacker_idx);
        resolve_weapon_phase(&mut s.board, &mut s.mechs, &shots, &mut dice);
        bot_sim::combat::end_attack_phase(&mut s.mechs);
        steps6::before_physical(&s.board, &mut s.mechs, l, &mut steps6::Shared);
        let attacks: Vec<_> = (0..s.mechs.len()).filter(|&i| s.mechs[i].alive).map(|i| choose_physical_declaration(&s.board, &s.mechs, i)).collect();
        resolve_physical_phase(&mut s.board, &mut s.mechs, &attacks, &mut dice);
        steps6::end_round(&mut s.board, &mut s.mechs, l, &mut steps6::Shared, &mut dice);
    }
    let v = match result(&s) { "north" => 1.0, "south" => -1.0, "draw" => 0.0, _ => return Some(position_score::score(&s, side)) };
    Some(if side == 0 { v } else { -v })
}

fn mean_of(v: &[f64]) -> f64 { v.iter().sum::<f64>() / v.len().max(1) as f64 }

pub struct Choice { pub place: Place, pub tried: Vec<(Place, usize, f64)> }

/// The unit, hex and facing for this deployment turn. Successive halving; the rule's place stays to the end.
pub fn choose(t: &Table, seed: u64) -> std::result::Result<Choice, &'static str> {
    let side = *t.turns.first().ok_or("no deployment turn")?;
    if t.pool(side).is_empty() { return Err("no unit to place"); }
    let meks = t.mechs.iter().filter(|m| m.alive).count();
    if meks > MOST_MEKS {
        if let Some(place) = rule(t) { return Ok(Choice { place, tried: vec![] }); }
    }
    bot_sim::los::set_model_board(Some(&t.board));
    let sites: Vec<Vec<Coord>> = (0..t.mechs.len()).map(|i| if t.to_place(i) { t.sites(i) } else { vec![] }).collect();
    let mut places = candidates(t, &sites, seed);
    if places.is_empty() { return Err("no hex to place the unit in"); }
    let b = budget();
    let mut left = deployment_work(&t.board, meks);
    places.truncate((left / 8).max(3));
    let mut scores_of: Vec<Vec<f64>> = vec![vec![]; places.len()];
    let mut alive: Vec<usize> = (0..places.len()).collect();
    let mut stream = Rng::new(seed ^ 0x6157_DE91);
    let until = ponder::safety_deadline();
    let _clock = ponder::Deadline::set(until);
    let mut rounds_left = (places.len() as f64).log2().ceil().max(1.0) as usize;
    while alive.len() > 1 && rounds_left > 0 {
        let each = (left / rounds_left / alive.len()).max(2);
        let seeds: Vec<u64> = (0..each).map(|_| stream.next_u64()).collect();
        let jobs: Vec<(usize, u64)> = alive.iter().flat_map(|&k| seeds.iter().map(move |&q| (k, q))).collect();
        let scores = parallel_until(jobs.len(), &t.board, until, |n|
            playout(t, &sites, places[jobs[n].0], side, jobs[n].1, b.rounds));
        // Keep only complete comparisons on matched dice. Before the first
        // one, candidate zero is the legal placement from the ordinary rule.
        if scores.len() != jobs.len() || scores.iter().any(Option::is_none) {
            ponder::stopped(if scores_of[0].is_empty() { "placement" } else { "deployment rung" });
            break;
        }
        let scores: Vec<_> = scores.into_iter().flatten().collect();
        for (&(k, _), &v) in jobs.iter().zip(&scores) { scores_of[k].push(v); }
        left = left.saturating_sub(jobs.len());
        rounds_left -= 1;
        let mean = |k: usize| mean_of(&scores_of[k]);
        alive.sort_by(|&x, &y| mean(y).total_cmp(&mean(x)).then(x.cmp(&y)));
        let keep = if rounds_left == 0 { alive.len() } else { alive.len().div_ceil(2).max(2) };
        alive.truncate(keep);
        if !alive.contains(&0) { alive.pop(); alive.push(0); }
    }
    // Places left at the end met the same dice as the rule's place.
    let lead = |k: usize| {
        let d: Vec<f64> = scores_of[k].iter().zip(&scores_of[0]).map(|(x, y)| x - y).collect();
        let (n, m) = (d.len() as f64, mean_of(&d));
        let error = (d.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (n * (n - 1.0)).max(1.0)).sqrt();
        if k == 0 { 0.0 } else { m - b.doubt * error }
    };
    let best = alive.iter().copied().fold(0, |a, k| if lead(k) > lead(a) { k } else { a });
    Ok(Choice { place: places[best], tried: places.iter().zip(&scores_of).map(|(p, s)| (*p, s.len(), mean_of(s))).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meks(n: usize) -> Vec<Mech> {
        let text = fs::read_to_string(env::var("TREE_CLUB_MTF").expect("TREE_CLUB_MTF")).unwrap();
        (0..n).map(|i| bot_sim::mtf::parse_mtf_str(&text, i as u8 + 10, (i % 2) as u8).unwrap()).map(|mut m| { m.bv = 1500; m }).collect()
    }
    fn table(n: usize, kind: Zone) -> Table {
        let board = Board::new_flat(16, 17);
        let all: Vec<Coord> = (0..16).flat_map(|x| (0..17).map(move |y| Coord::new(x, y))).collect();
        Table { mechs: meks(n), placed: vec![false; n], zones: vec![all; n], kinds: vec![kind; n], turns: (0..n).map(|i| (i % 2) as u8).collect(), may: None, board }
    }

    #[test]
    fn ordinary_cities_keep_every_playout() {
        if !bot_sim::stability() {
            assert!(std::process::Command::new(env::current_exe().unwrap())
                .env("BOT_STABILITY", "1").arg("ordinary_cities_keep_every_playout").status().unwrap().success());
            return;
        }
        let city = |w, h, bridges: i16| {
            let mut board = Board::new_flat(w, h);
            board.bld_mut(Coord::new(5, 5)).class = bot_sim::bld6::HEAVY;
            for x in 0..bridges {
                board.spans_mut().push(bot_sim::x6::Span { original: vec![Coord::new(x, 0)], destroyed: vec![] });
            }
            assert!(board.has_bld());
            board
        };
        for n in [4, 8] {
            for (w, h, bridges) in [(16, 17, 0), (16, 17, 1), (32, 34, 1)] {
                assert_eq!(deployment_work(&city(w, h, bridges), n), playouts(n));
            }
            assert_eq!(deployment_work(&city(48, 34, 0), n), 48);
            assert_eq!(deployment_work(&city(16, 17, 2), n), 16);
        }
    }

    #[test]
    fn the_rule_stands_near_the_edge_with_any_and_in_the_middle_of_other_zones() {
        let mut t = table(4, Zone::Any);
        let p = rule(&t).unwrap();
        assert!(p.unit == 0 && p.hex.y <= 3 && p.facing == 3, "{p:?}");
        t.put_turn(p);
        let q = rule(&t).unwrap();
        assert!(q.unit == 1 && q.hex.distance(p.hex) >= 10 && (q.facing + 1) % 6 <= 2, "{q:?}");
        let p = rule(&table(2, Zone::Other)).unwrap();
        assert_eq!(p.hex, Coord::new(8, 8));
    }

    #[test]
    fn an_expired_first_ballot_keeps_the_legal_deployment() {
        let t = table(4, Zone::Any);
        let _clock = ponder::Deadline::set(Some(std::time::Instant::now()));
        let c = choose(&t, 7).unwrap();
        assert_eq!(c.place, rule(&t).unwrap());
        assert!(c.tried.iter().all(|(_, samples, _)| *samples == 0));
    }

    #[test]
    fn a_choice_is_a_free_hex_of_the_zone_and_the_same_every_time() {
        let mut t = table(4, Zone::Frame);
        t.zones[0].retain(|c| c.y < 4);
        t.zones[2] = t.zones[0].clone();
        t.board.get_mut(Coord::new(8, 2)).fire = 2;
        let mut places = vec![];
        while !t.turns.is_empty() {
            let c = choose(&t, 7).unwrap();
            let p = c.place;
            assert_eq!(p, choose(&t, 7).unwrap().place);
            assert!(t.zones[p.unit].contains(&p.hex) && p.facing < 6 && t.mechs[p.unit].team == t.turns[0] && !places.contains(&p.hex));
            assert!(c.tried.len() > 1 && t.board.get(p.hex).fire == 0);
            places.push(p.hex);
            t.put_turn(p);
        }
        assert_eq!(places.len(), 4);
    }

    /// Core p.53 (`rules.md:804`), p.132 (:3400): under a bridge only where it fits, inside a building, on top of a Castle Brian.
    #[test]
    fn a_unit_is_placed_where_it_fits() {
        use bot_sim::{bld6::{BRIDGE, CASTLE_BRIAN, DECK, GROUND, HARDENED, HEAVY, INSIDE, ROOF, UNDER}, x6::{Bld, Span}};
        let mut t = table(2, Zone::Frame);
        let [low, high, house, castle] = [(4, 4), (8, 4), (4, 8), (8, 8)].map(|(x, y)| Coord::new(x, y));
        for (k, (c, deck)) in [(low, 1), (high, 2)].into_iter().enumerate() {
            *t.board.bld_mut(c) = Bld { class: HEAVY, kind: BRIDGE, deck, span: k as u8, ..Default::default() };
            t.board.spans_mut().push(Span { original: vec![c], destroyed: vec![] });
        }
        *t.board.bld_mut(house) = Bld { class: HARDENED, levels: 3, ..Default::default() };
        *t.board.bld_mut(castle) = Bld { class: CASTLE_BRIAN, levels: 3, ..Default::default() };
        let sites = t.sites(0);
        assert!(!sites.contains(&low) && sites.contains(&high));
        for (hex, stand) in [(low, DECK), (high, UNDER), (house, INSIDE), (castle, ROOF), (Coord::new(1, 1), GROUND)] {
            t.put(Place { unit: 0, hex, facing: 0 });
            assert_eq!((t.mechs[0].pos, t.mechs[0].x6().stand), (hex, stand));
        }
    }

    /// The rule in a drawn zone passes over a building and a deck too low to stand under, on a board with structures only.
    #[test]
    fn the_rule_of_a_drawn_zone_keeps_off_structures() {
        use bot_sim::{bld6::{BRIDGE, HEAVY}, x6::{Bld, Span}};
        let mid = Coord::new(8, 8);
        let mut t = table(2, Zone::Other);
        t.board.get_mut(mid).building_class = 3;
        assert_eq!(rule(&t).unwrap().hex, mid, "as release 0.1.3");
        *t.board.bld_mut(mid) = Bld { class: HEAVY, levels: 2, ..Default::default() };
        let next = rule(&t).unwrap().hex;
        assert_eq!(next.distance(mid), 1);
        t.board.spans_mut().push(Span { original: vec![next], destroyed: vec![] });
        for (deck, stands) in [(1, false), (2, true)] {
            *t.board.bld_mut(next) = Bld { class: HEAVY, kind: BRIDGE, deck, ..Default::default() };
            assert_eq!(rule(&t).unwrap().hex == next, stands, "deck {deck}");
        }
    }

    #[test]
    fn the_rule_places_the_meks_of_a_large_game() {
        let mut t = table(MOST_MEKS + 2, Zone::Any);
        let c = choose(&t, 3).unwrap();
        assert!(c.tried.is_empty() && Some(c.place) == rule(&t));
        // The dead do not count.
        for i in [20, 21] { t.mechs[i].alive = false; }
        assert!(!choose(&t, 3).unwrap().tried.is_empty());
    }

    #[test]
    fn a_unit_that_may_not_take_this_turn_is_left_alone() {
        let mut t = table(4, Zone::Any);
        t.may = Some(vec![2]);
        assert_eq!(choose(&t, 1).unwrap().place.unit, 2);
        assert!(t.sites(0).len() == 16 * 17);
        // a hollow that nobody walks out of
        for c in [Coord::new(4, 4), Coord::new(4, 5)] { t.board.get_mut(c).elevation = -4; }
        assert!(t.sites(0).len() == 16 * 17 - 2);
    }
}
