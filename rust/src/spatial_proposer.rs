// Proposes moves scored directly from geometry and rules, for the spatial vote.
use move_planner::PublicState;
use bot_sim::{
    boosters,
    combat::{kick_to_hit, leg_hit_frac, prob_2d6, weapon_to_hit_precomputed},
    hex::{facing_diff, Board, Coord},
    los::{compute_los, hit_arc, weapon_in_arc, Arc},
    mech::Mech,
    movement::{enumerate_moves, step_mp_on, with_scratch, MoveCandidate},
};
use std::collections::{HashMap, HashSet};

pub const GOALS: [&str; 7] = [
    "concentration",
    "isolation",
    "denial",
    "escape",
    "cooling",
    "contact",
    "access",
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    NotNominated,
    Equivalent,
    CoverageCut,
    Finalist,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub id: usize,
    pub exchange: f32,
    pub goals: [f32; 7],
    pub nominated_by: Vec<usize>,
    pub loss: Loss,
    pub incoming: f32,
    pub outgoing: f32,
    pub visible_threats: usize,
    pub no_fire_heat: i16,
    pub exits: u8,
    // A facing matters if it changes exposed arcs, weapon coverage or next steps.
    signatures: Vec<(Arc, u64)>,
}
#[derive(Debug)]
pub struct Menu {
    pub legal: Vec<MoveCandidate>,
    pub rows: Vec<Facts>,
    pub finalists: Vec<usize>,
}

fn moved(mut m: Mech, c: MoveCandidate) -> Mech {
    bot_sim::bldhit6::put(&mut m, (c.dest, c.x6().stand));
    m.facing = c.facing;
    m.prone = c.end_prone;
    m.move_mode = c.mode;
    m.hexes_moved = c.hexes_moved;
    m.movement_heat = c.heat;
    m.moved_this_turn = true;
    m.torso_twist = 0;
    m.arm_fired_this_turn = [false; 2];
    m
}

// Direct-fire range envelope only.
fn envelope(board: &Board, units: &[Mech], a: &Mech, t: &Mech) -> f32 {
    let los = bot_sim::los::fire_los(board, a, t);
    if !los.has_los {
        return 0.;
    }
    let dist = a.pos.distance(t.pos);
    let pair = bot_sim::c3net6::forecast(board, units, a, t, false);
    let a = &*bot_sim::loads::at_range(a, dist, pair);
    let covered = if los.partial_cover {
        leg_hit_frac(zone(t.pos, t.facing, a.pos))
    } else {
        0.
    };
    let mut best = 0.0f32;
    for twist in [-1, 0, 1] {
        let mut x = 0.;
        let mut heats = bot_sim::heat_worth::Heats::on(board, t);
        for i in 0..a.num_weapons as usize {
            if let Some((tn, _, _)) =
                weapon_to_hit_precomputed(board, a, t, i, twist, false, los, None, pair)
            {
                let weapon = a.weapons[i].wtype;
                let hit = prob_2d6(tn) * (1. - covered);
                x += hit * weapon
                        .expected_damage_on_hit_with_mod(bot_sim::combat::damage_distance(board, a, i, t), a.weapons[i].clear_cluster_mod())
                    + heats.add(weapon, hit);
            }
        }
        best = best.max(x)
    }
    best
}

fn cooling(b: &Board, m: &Mech) -> i16 {
    let hex = bot_sim::bldbridge6::underfoot(b, m);
    let water = hex.water;
    let bonus = if water >= 2 || (water == 1 && m.prone) {
        m.deep_water_cooling()
    } else if water == 1 {
        bot_sim::direct::leg_sinks_in_water(m)
    } else {
        bot_sim::ground::snow_cooling(hex, m)
    };
    // Core p.104: engine hits make no heat while shut down.
    (m.heat
        + m.movement_heat as i16
        + if m.shutdown { 0 } else { i16::from(m.engine_heat()) }
        + if m.stealth_active { 10 } else { 0 }
        - m.base_cooling() as i16
        - bonus as i16)
        .max(0)
}

fn exits(s: &PublicState, m: &Mech, heat: i16) -> u8 {
    if m.prone || m.is_immobile() {
        return 0;
    }
    let mut next = *m;
    next.heat = heat;
    let budget = next.effective_walk_mp();
    let mut mask = 0;
    for dir in 0..6 {
        let to = m.pos.neighbor(dir);
        if !s.board.in_bounds(to)
            || s.mechs
                .iter()
                .enumerate()
                .any(|(i, o)| i != s.actor() && o.alive && o.pos == to)
        {
            continue;
        }
        if let Some(mp) = step_mp_on(
            &s.board,
            m.pos,
            to,
            if m.has_hip_or_leg_level_restriction() {
                1
            } else {
                2
            },
        ) {
            if mp.saturating_add(facing_diff(m.facing, dir)) <= budget {
                mask |= 1 << dir
            }
        }
    }
    mask
}

struct Enemy {
    unit: Mech,
    support: usize,
    allied_fire: f32,
    reach: Vec<Coord>,
    range: i32,
    // Still moves this turn, after us.
    unmoved: bool,
}
fn enemies(s: &PublicState) -> Vec<Enemy> {
    let mut vacant = s.mechs.clone();
    vacant[s.actor()].alive = false;
    let mut out = vec![];
    for (id, e) in s.mechs.iter().enumerate() {
        if !e.alive || e.team == s.team() {
            continue;
        }
        let mut reach = vec![e.pos];
        if s.order[1..].contains(&id) {
            let mut moves = vec![];
            with_scratch(|sc| enumerate_moves(&s.board, &vacant, id, sc, &mut moves));
            let mut seen = HashSet::from([e.pos]);
            for c in moves {
                if seen.insert(c.dest) {
                    reach.push(c.dest)
                }
            }
        }
        let support = s
            .mechs
            .iter()
            .enumerate()
            .filter(|(i, m)| {
                *i != id
                    && m.team == e.team
                    && m.alive
                    && m.pos.distance(e.pos) <= 5
                    && bot_sim::los::unit_los(&s.board, m, e).has_los
            })
            .count();
        let allied_fire = vacant
            .iter()
            .filter(|m| m.alive && m.team == s.team())
            .map(|m| envelope(&s.board, &s.mechs, m, e))
            .sum();
        let range = (0..e.num_weapons as usize)
            .filter(|&i| e.weapon_ready(i))
            .map(|i| e.reach(i))
            .max()
            .unwrap_or(0);
        out.push(Enemy {
            unit: *e,
            support,
            allied_fire,
            reach,
            range,
            // Has not moved yet this turn.
            unmoved: !e.moved_this_turn && !e.is_immobile(),
        });
    }
    out
}

#[derive(Default, Copy, Clone)]
struct Space {
    visible_threats: usize,
    min_distance: i32,
    projection: f32,
}
fn space(b: &Board, m: &Mech, enemies: &[Enemy]) -> Space {
    let mut out = Space {
        min_distance: i32::MAX,
        ..Space::default()
    };
    for e in enemies {
        let mut clear = 0;
        for &c in &e.reach {
            if c == m.pos {
                continue;
            }
            let d = c.distance(m.pos);
            out.min_distance = out.min_distance.min(d);
            if d <= e.range && compute_los(b, c, e.unit.prone, m.pos, m.prone).has_los {
                clear += 1
            }
        }
        out.visible_threats += usize::from(clear > 0);
        out.projection += clear as f32 / e.reach.len() as f32;
    }
    out
}

fn facts(s: &PublicState, id: usize, m: &Mech, opponents: &[Enemy], sight: Space) -> Facts {
    let heat = cooling(&s.board, m);
    let exits = exits(s, m, heat);
    let mut goals = [0.0f32; 7];
    let mut incoming = 0.0f32;
    let mut outgoing = 0.0f32;
    let mut signatures = vec![];
    let mut access = 0.0f32;
    for e in opponents {
        let foe = &e.unit;
        // Fire at, and contact with, an enemy that still moves counts BOT_SPATIAL_UNMOVED of its value.
        let f = if e.unmoved { cfg().unmoved } else { 1. };
        let direct = envelope(&s.board, &s.mechs, m, foe) * f;
        outgoing = outgoing.max(direct);
        incoming += envelope(&s.board, &s.mechs, foe, m);
        goals[0] = goals[0].max(direct.min(e.allied_fire * f));
        goals[1] = goals[1].max(direct / (1 + e.support) as f32);
        let mut mask = 0u64;
        for i in 0..m.num_weapons as usize {
            let w = m.weapons[i];
            if m.weapon_ready(i)
                && weapon_in_arc(m.pos, m.facing, 0, w.loc as usize, w.rear_mounted, foe.pos)
            {
                mask |= 1u64 << i;
            }
        }
        signatures.push((zone(m.pos, m.facing, foe.pos), mask));
        if m.pos.distance(foe.pos) == 1 {
            if let Some(tn) = kick_to_hit(&s.board, m, foe) {
                goals[5] = goals[5].max(prob_2d6(tn) * m.kick_damage() as f32 * f)
            }
        }
        for dir in 0..6 {
            if exits & (1 << dir) == 0 {
                continue;
            }
            let next = m.pos.neighbor(dir);
            if !compute_los(&s.board, next, false, foe.pos, foe.prone).has_los {
                continue;
            }
            let dist = next.distance(foe.pos);
            let pair = if bot_sim::c3net6::linked(m) {
                let mut hyp = *m;
                hyp.pos = next;
                bot_sim::ecm6::pair(&s.board, &s.mechs, &hyp, foe)
            } else { bot_sim::ecm6::EcmFlags::NONE };
            let loaded = bot_sim::loads::at_range(m, dist, pair);
            let ready = (0..m.num_weapons as usize)
                .filter(|&i| {
                    let w = loaded.weapons[i];
                    m.weapon_ready(i)
                        && weapon_in_arc(next, dir, 0, w.loc as usize, w.rear_mounted, foe.pos)
                        && w.wtype.range_modifier(dist).is_some()
                })
                .count();
            access += ready as f32 / (m.num_weapons.max(1) as f32)
        }
    }
    goals[2] = -sight.projection;
    goals[3] = sight.min_distance.min(20) as f32;
    // The cooling goal counts Core heat thresholds reached; heat breaks ties.
    goals[4] = if cfg().heat_goal {
        const STEPS: [i16; 17] = [5, 8, 10, 13, 14, 15, 17, 18, 19, 20, 22, 23, 24, 25, 26, 28, 30];
        -(STEPS.iter().filter(|&&x| heat >= x).count() as f32) - 0.01 * f32::from(heat)
    } else {
        -f32::from(heat)
    };
    goals[6] = access;
    Facts {
        id,
        exchange: outgoing - incoming,
        goals,
        nominated_by: vec![],
        loss: Loss::NotNominated,
        incoming,
        outgoing,
        visible_threats: sight.visible_threats,
        no_fire_heat: heat,
        exits,
        signatures,
    }
}
fn equivalent(a: &Facts, b: &Facts, legal: &[MoveCandidate]) -> bool {
    let x = legal[a.id];
    let y = legal[b.id];
    x.dest == y.dest
        && (x.boost != 0) == (y.boost != 0)
        && x.end_prone == y.end_prone
        && x.tmm() == y.tmm()
        && x.heat == y.heat
        && x.entered_water == y.entered_water
        && a.exits == b.exits
        && a.signatures == b.signatures
        && a.exchange.to_bits() == b.exchange.to_bits()
        && a.goals == b.goals
}

fn best(
    ids: impl IntoIterator<Item = usize>,
    rows: &[Facts],
    score: impl Fn(usize) -> f32,
) -> Option<usize> {
    ids.into_iter().max_by(|&a, &b| {
        score(a)
            .total_cmp(&score(b))
            .then(rows[a].exchange.total_cmp(&rows[b].exchange))
            .then(b.cmp(&a))
    })
}

/// A boosted move is worth its facts if the roll succeeds, else those of the best run without a booster (Core p.204).
fn weigh_boosted(s: &PublicState, legal: &[MoveCandidate], rows: &mut [Facts]) {
    if legal.iter().all(|c| c.boost == 0) {
        return;
    }
    let m = &s.mechs[s.actor()];
    let column = |rows: &mut [Facts], point: f64, field: fn(&mut Facts) -> &mut f32| {
        let mut v: Vec<(f32, usize)> = rows.iter_mut().enumerate().map(|(i, r)| (*field(r), i)).collect();
        boosters::weigh(m, legal, &mut v, None, point, |x| x as f32);
        v.into_iter().for_each(|(x, i)| *field(&mut rows[i]) = x);
    };
    column(rows, 1., |r| &mut r.exchange);
    column(rows, 0., |r| &mut r.goals[0]);
    column(rows, 0., |r| &mut r.goals[1]);
    column(rows, 0., |r| &mut r.goals[2]);
    column(rows, 0., |r| &mut r.goals[3]);
    column(rows, 0., |r| &mut r.goals[4]);
    column(rows, 0., |r| &mut r.goals[5]);
    column(rows, 0., |r| &mut r.goals[6]);
}

/// Reserve a nomination per active goal, then select the largest gain in represented goals.
pub fn propose(s: &PublicState) -> Menu {
    s.validate().unwrap();
    let legal = s.legal();
    if legal.is_empty() {
        return Menu {
            legal,
            rows: vec![],
            finalists: vec![],
        };
    }
    let opponents = enemies(s);
    let mut cache = HashMap::new();
    let mut rows = vec![];
    for (id, &c) in legal.iter().enumerate() {
        let m = moved(s.mechs[s.actor()], c);
        let sight = *cache
            .entry((m.pos, m.prone))
            .or_insert_with(|| space(&s.board, &m, &opponents));
        rows.push(facts(s, id, &m, &opponents, sight))
    }
    weigh_boosted(s, &legal, &mut rows);
    let n = rows.len();
    let anchor = best(0..n, &rows, |i| rows[i].exchange).unwrap();
    let mut normalized = vec![[0.0f32; 7]; n];
    for j in 0..7 {
        let winner = best(0..n, &rows, |i| rows[i].goals[j]).unwrap();
        let max = rows[winner].goals[j];
        let min = rows
            .iter()
            .map(|r| r.goals[j])
            .fold(f32::INFINITY, f32::min);
        if max > min {
            rows[winner].nominated_by.push(j);
            for i in 0..n {
                normalized[i][j] = (rows[i].goals[j] - min) / (max - min)
            }
        }
    }
    let mut finalists = vec![anchor];
    let mut covered = normalized[anchor];
    while finalists.len() < cfg().fin.min(n) {
        let distinct = |i: &usize| {
            !finalists
                .iter()
                .any(|&f| equivalent(&rows[f], &rows[*i], &legal))
        };
        let gain = |i: usize| {
            (0..7)
                .map(|j| (normalized[i][j] - covered[j]).max(0.))
                .sum::<f32>()
        };
        let choice = best(
            (0..n)
                .filter(distinct)
                .filter(|&i| !rows[i].nominated_by.is_empty()),
            &rows,
            gain,
        )
        .or_else(|| best((0..n).filter(distinct), &rows, gain))
        .or_else(|| best((0..n).filter(|i| !finalists.contains(i)), &rows, gain))
        .unwrap();
        finalists.push(choice);
        for j in 0..7 {
            covered[j] = covered[j].max(normalized[choice][j])
        }
    }
    // The best charge or DFA with a positive net value joins the finalists.
    if bot_sim::attack_rules::on(bot_sim::attack_rules::BOTS_WEIGH_CHARGES) {
        let best_cd = (0..n)
            .filter(|&i| legal[i].run_path.attack().is_some())
            .map(|i| (i, bot_sim::charge_dfa::attack_value(&s.board, &s.mechs, s.actor(), &legal[i]).map_or(f32::MIN, |(g, l)| g - l)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, v)) = best_cd {
            if v > 0.0 && !finalists.contains(&i) {
                finalists.push(i);
            }
        }
    }
    for i in 0..n {
        rows[i].loss = if finalists.contains(&i) {
            Loss::Finalist
        } else if finalists
            .iter()
            .any(|&j| equivalent(&rows[i], &rows[j], &legal))
        {
            Loss::Equivalent
        } else if !rows[i].nominated_by.is_empty() {
            Loss::CoverageCut
        } else {
            Loss::NotNominated
        };
    }
    Menu {
        legal,
        rows,
        finalists,
    }
}

/// Settings, read once. BOT_SPATIAL_UNMOVED: weight of enemies that still move (default 0.6). BOT_SPATIAL_HEAT_GOAL=1:
/// cooling goal on Core thresholds. BOT_SPATIAL_FINALISTS: finalists (default 3).
pub struct Cfg { pub unmoved: f32, pub heat_goal: bool, pub fin: usize }
pub fn cfg() -> &'static Cfg {
    static C: std::sync::OnceLock<Cfg> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let f = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        Cfg { unmoved: f("BOT_SPATIAL_UNMOVED", 0.6), heat_goal: f("BOT_SPATIAL_HEAT_GOAL", 1.) == 1., fin: f("BOT_SPATIAL_FINALISTS", 3.) as usize }
    })
}
fn zone(target: Coord, facing: u8, attacker: Coord) -> Arc {
    hit_arc(target, facing, attacker)
}
