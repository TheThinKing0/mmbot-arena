//! Core pp.121, 124, 182, 190–191, E27. The impact and the forecast use the same footprint.
use crate::{
    area6::Launch,
    combat, fire_smoke,
    hex::{Board, Coord, FIRE_NEW},
    mech::{Mech, Munition},
};
use std::rc::Rc;

#[cfg(test)]
thread_local! { static TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

#[cfg(test)]
pub(crate) fn test_payloads(run: impl FnOnce()) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST.set(false);
        }
    }
    let _reset = Reset;
    TEST.set(true);
    run();
}

pub fn enabled() -> bool {
    #[cfg(test)]
    if TEST.get() {
        return true;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BOT_ARROW_SMOKE").as_deref() == Ok("1"))
}

pub(crate) fn place(b: &mut Board, kind: Munition, center: Coord) {
    if !b.in_bounds(center) {
        return;
    }
    for c in std::iter::once(center).chain((0..6).map(|d| center.neighbor(d))) {
        if !b.in_bounds(c) {
            continue;
        }
        let building = crate::bldburn6::owns_hex(b, c);
        let h = b.get_mut(c);
        if kind == Munition::SmokeIv {
            if h.wind || crate::game_rules::options().wind || h.haze == 2 {
                continue;
            }
            h.smoke_iv = 3;
        } else if kind == Munition::InfernoIv {
            if h.rain || crate::game_rules::options().rain || h.fire != 0 {
                continue;
            }
            if !building && !fire_smoke::flammable(*h) {
                h.inferno_iv = 3;
            }
            if h.fire == 0 {
                h.fire = FIRE_NEW;
            }
        }
        fire_smoke::set_haze(h);
    }
}

pub(crate) fn age(b: &mut Board) {
    let Some(first) = b.hexes.iter().position(|h| h.smoke_iv | h.inferno_iv != 0) else {
        return;
    };
    for h in &mut b.hexes[first..] {
        if h.smoke_iv | h.inferno_iv == 0 {
            continue;
        }
        h.smoke_iv = h.smoke_iv.saturating_sub(1);
        if h.inferno_iv > 0 {
            h.inferno_iv -= 1;
            if h.inferno_iv == 0 {
                h.fire = 0;
            }
        }
        fire_smoke::set_haze(h);
    }
}

// A small simultaneous firing game for each pair. Sample legal hold, approach and flank
// destinations. Each side sees the other side's first move only when it moves second.
struct KeptPoses {
    board: Board,
    rules: crate::menu_memo::Rules,
    plain: bool,
    unit: Mech,
    nearest: Option<Coord>,
    occupants: Vec<(usize, Mech)>,
    result: Vec<Mech>,
}
thread_local! {
    static POSES: std::cell::RefCell<std::collections::VecDeque<KeptPoses>> = const {std::cell::RefCell::new(std::collections::VecDeque::new())};
}

fn poses(
    b: &Board,
    ms: &[Mech],
    i: usize,
    scratch: &mut crate::movement::MoveScratch,
    moves: &mut Vec<crate::movement::MoveCandidate>,
) -> Vec<Mech> {
    let m = &ms[i];
    if m.shutdown || m.pilot_unconscious || m.prone {
        return vec![*m];
    }
    let nearest = ms
        .iter()
        .filter(|t| t.alive && t.team != m.team && b.in_bounds(t.pos))
        .min_by_key(|t| t.pos.distance(m.pos))
        .map(|t| t.pos);
    // Include every occupied destination out to the furthest legal jump, run
    // or charge. The enemy selected for facing may lie outside this radius.
    let reach = m
        .effective_walk_mp()
        .max(m.effective_run_mp())
        .max(m.effective_jump_mp())
        .max(crate::boosters::run_mp(m, 2));
    let occupants = ms
        .iter()
        .enumerate()
        .filter(|(k, u)| *k != i && u.alive && m.pos.distance(u.pos) <= i32::from(reach) + 1)
        .map(|(k, u)| (k, *u))
        .collect::<Vec<_>>();
    let rules = crate::menu_memo::rules();
    let plain = crate::bldcalc6::plain();
    if let Some(hit) = POSES.with(|q| {
        q.borrow()
            .iter()
            .rev()
            .find(|p| {
                p.unit.id == m.id
                    && p.unit.pos == m.pos
                    && p.nearest == nearest
                    && p.occupants == occupants
                    && p.unit == *m
                    && p.rules == rules
                    && p.plain == plain
                    && crate::menu_memo::same_board(b, &p.board)
            })
            .map(|p| p.result.clone())
    }) {
        #[cfg(feature = "check_hits")]
        assert!(
            hit == make_poses(b, ms, i, scratch, moves),
            "stale smoke movement"
        );
        return hit;
    }
    let result = make_poses(b, ms, i, scratch, moves);
    POSES.with(|q| {
        let mut q = q.borrow_mut();
        if q.len() == 96 {
            q.pop_front();
        }
        q.push_back(KeptPoses {
            board: b.clone(),
            rules,
            plain,
            unit: *m,
            nearest,
            occupants,
            result: result.clone(),
        });
    });
    result
}

fn make_poses(
    b: &Board,
    ms: &[Mech],
    i: usize,
    scratch: &mut crate::movement::MoveScratch,
    moves: &mut Vec<crate::movement::MoveCandidate>,
) -> Vec<Mech> {
    let m = ms[i];
    let mut out = vec![m];
    if m.shutdown || m.pilot_unconscious || m.prone {
        return out;
    }
    let Some(enemy) = ms
        .iter()
        .filter(|t| t.alive && t.team != m.team && b.in_bounds(t.pos))
        .min_by_key(|t| t.pos.distance(m.pos))
    else {
        return out;
    };
    moves.clear();
    crate::movement::enumerate_moves(b, ms, i, scratch, moves);
    let dir = m.pos.direction_to(enemy.pos);
    for d in [dir, (dir + 2) % 6, (dir + 4) % 6] {
        let goal = (0..4).fold(m.pos, |p, _| p.neighbor(d));
        let Some(c) = moves
            .iter()
            .filter(|c| b.in_bounds(c.dest) && !c.end_prone && c.dest != m.pos)
            .min_by_key(|c| {
                (
                    c.dest.distance(goal),
                    {
                        let angle = c.facing.abs_diff(c.dest.direction_to(enemy.pos));
                        angle.min(6 - angle)
                    },
                    c.heat,
                )
            })
        else {
            continue;
        };
        if out.iter().any(|p| p.pos == c.dest) {
            continue;
        }
        let mut p = m;
        crate::bldhit6::put(&mut p, (c.dest, c.x6().stand));
        p.facing = c.facing;
        p.move_mode = c.mode;
        p.hexes_moved = c.hexes_moved;
        p.movement_heat = c.heat;
        out.push(p);
    }
    out
}

// Precompute damage by added terrain modifier. Recheck actual LOS on each trial board
// so split lines, elevations, water, woods and burning buildings follow combat.
struct Line {
    before: i32,
    damage: [f32; 13],
}
impl Line {
    fn new(b: &Board, ms: &[Mech], a: &Mech, t: &Mech) -> Self {
        let mut damage = [0.; 13];
        if a.pos == t.pos {
            return Self { before: 0, damage };
        }
        let sight = crate::los::combat_los(b, a, t);
        if !sight.has_los || a.shutdown || a.pilot_unconscious || a.sensors_blind() {
            return Self {
                before: sight.modifier,
                damage,
            };
        }
        let ecm = crate::ecm6::lone(b, a, t);
        for &twist in crate::quad6::twists(a) {
            let mut volley = [0.; 13];
            for w in 0..a.num_weapons as usize {
                let gun = a.weapons[w].wtype;
                if crate::arrow6::launcher(gun) || crate::area6::cannon(gun) || !a.weapon_ready(w) {
                    continue;
                }
                if let Some((tn, _, _)) =
                    combat::weapon_to_hit_precomputed(b, a, t, w, twist, false, sight, None, ecm)
                {
                    let value = crate::fire6::expected(b, ms, a, t, w, 1, false);
                    for (k, v) in volley.iter_mut().enumerate() {
                        *v += combat::prob_2d6(tn + k as i32) * value;
                    }
                }
            }
            for (v, g) in damage.iter_mut().zip(volley) {
                *v = f32::max(*v, g);
            }
        }
        Self {
            before: sight.modifier,
            damage,
        }
    }
    fn on(&self, b: &Board, a: &Mech, t: &Mech) -> f32 {
        if self.damage[0] == 0. {
            return 0.;
        }
        let sight = crate::los::combat_los(b, a, t);
        if !sight.has_los {
            0.
        } else {
            self.damage[(sight.modifier - self.before).clamp(0, 12) as usize]
        }
    }
}

struct Duel {
    ours: usize,
    theirs: usize,
    lines: Vec<(Line, Line)>,
    // A bit per pair of endpoints (at most four poses each). Recompute LOS
    // only where an impact's seven cells intersect the line or either endpoint.
    touched: Vec<u16>,
    base: f32,
}
impl Duel {
    fn score(&self, b: &Board, poses: &[Vec<Mech>], mut mask: u16) -> f32 {
        if mask == 0 {
            return self.base;
        }
        let mut first = f32::NEG_INFINITY;
        let mut last = [f32::NEG_INFINITY; 4];
        let mut lines = self.lines.iter();
        for a in &poses[self.ours] {
            let mut reply = f32::INFINITY;
            for (k, t) in poses[self.theirs].iter().enumerate() {
                let (us, them) = lines.next().unwrap();
                let changed = mask & 1 != 0;
                mask >>= 1;
                if a.pos == t.pos {
                    continue;
                }
                let value = if changed {
                    us.on(b, a, t) - them.on(b, t, a)
                } else {
                    us.damage[0] - them.damage[0]
                };
                reply = reply.min(value);
                last[k] = last[k].max(value);
            }
            if reply.is_finite() {
                first = first.max(reply);
            }
        }
        let second = last
            .into_iter()
            .filter(|v| v.is_finite())
            .fold(f32::INFINITY, f32::min);
        if first.is_finite() && second.is_finite() {
            (first + second) * 0.5
        } else {
            0.
        }
    }
}

// For the first ten heat, then whatever a second packet can still add
// under the outside cap. All later packets in that phase are free.
struct Heat {
    at: Coord,
    first: f32,
    second: f32,
}

#[derive(Default)]
struct Impact {
    value: f32,
    heat: Vec<usize>,
    lines: Vec<(usize, f32)>,
}

/// Keep the exposure of each unit and each firing pair, including misses.
/// A second cloud across a lane cannot deny the same guns twice. For
/// independent landings use the stronger denial where both affect a pair.
/// This approximates two different screens by their conditional means.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct Exposure {
    late: bool,
    heat: Vec<(usize, f32, f32)>,
    lines: Vec<(usize, f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Price {
    pub value: f32,
    pub exposure: Option<Rc<Exposure>>,
}

impl Price {
    pub fn plain(value: f32) -> Self {
        Self {
            value,
            exposure: None,
        }
    }
    pub fn beside(&self, prior: &[&Exposure]) -> f32 {
        self.value + self.exposure.as_ref().map_or(0., |e| e.change(prior))
    }
}

impl Exposure {
    fn change(&self, prior: &[&Exposure]) -> f32 {
        if prior.is_empty() {
            return 0.;
        }
        let mut delta = 0.;
        for &(id, p, extra) in &self.heat {
            let mut none = 1.;
            for x in prior.iter().filter(|x| x.late == self.late) {
                if let Some(&(_, q, _)) = x.heat.iter().find(|h| h.0 == id) {
                    none *= 1. - q;
                }
            }
            delta += p * (1. - none) * extra;
        }
        for &(lane, p, loss) in &self.lines {
            let mut rest = loss;
            for x in prior.iter().filter(|x| x.late == self.late) {
                if let Some(&(_, q, already)) = x.lines.iter().find(|l| l.0 == lane) {
                    rest -= q * rest.signum() * rest.abs().min(already.abs());
                }
            }
            delta += p * (rest - loss);
        }
        if self.late {
            delta * 0.55
        } else {
            delta
        }
    }
}

pub(crate) struct Forecast {
    board: Board,
    after: Option<u32>,
    poses: Vec<Vec<Mech>>,
    duels: Vec<Duel>,
    base: f32,
    heat: Vec<Heat>,
    cache: [Vec<Option<Impact>>; 2],
    incoming: Vec<Rc<Exposure>>,
}
impl Forecast {
    pub fn new(b: &Board, ms: &[Mech], team: u8, smoke: bool, aims: &mut Vec<Coord>) -> Self {
        let mut board = b.clone();
        fire_smoke::end_turn(&mut board);
        let mut next = ms.to_vec();
        let mut heat = vec![];
        for m in &mut next {
            if !m.alive || !b.in_bounds(m.pos) {
                continue;
            }
            let value = crate::heat_worth::fixed(b, m, 10);
            let sign = if m.team == team { -1.5 } else { 1. };
            heat.push(Heat {
                at: m.pos,
                first: sign * value,
                second: sign * (crate::heat_worth::fixed(b, m, 20) - value),
            });
            m.moved_this_turn = false;
            m.hexes_moved = 0;
            m.movement_heat = 0;
            m.move_mode = crate::mech::MoveMode::Stationary;
            m.torso_twist = 0;
            m.tagged = None;
        }
        for e in b.bystanders.iter() {
            let side = e.beside(ms, team);
            for u in e.sheets.others.iter().filter(|u| u.alive && !u.doomed) {
                if let Some(at) = u.pose.hex {
                    let value = crate::other_targets::weapons::inferno_iv(u);
                    let value = if u.team == side { -1.5 * value } else { value };
                    heat.push(Heat {
                        at,
                        first: value,
                        second: value,
                    });
                }
            }
        }
        let mut poses = vec![vec![]; ms.len()];
        let mut duels = vec![];
        if smoke && b.arrow_after != Some(0) && !crate::game_rules::options().wind {
            let mut scratch = crate::movement::MoveScratch::new(b.hexes.len());
            let mut moves = Vec::new();
            for (i, m) in next
                .iter()
                .enumerate()
                .filter(|(_, m)| m.alive && b.in_bounds(m.pos))
            {
                poses[i] = self::poses(&board, &next, i, &mut scratch, &mut moves);
                if m.team == team {
                    aims.push(m.pos);
                }
            }
            for (i, a) in next
                .iter()
                .enumerate()
                .filter(|(i, a)| a.team == team && !poses[*i].is_empty())
            {
                for (j, t) in next
                    .iter()
                    .enumerate()
                    .filter(|(j, t)| t.team != team && !poses[*j].is_empty())
                {
                    crate::hex::sight_line(a.pos, t.pos, |s| {
                        // At the top edge one half of a split line can lie outside the map.
                        // Only actual board hexes may become anonymous LOS endpoints.
                        aims.extend(
                            std::iter::once(s.primary)
                                .chain(s.alt)
                                .filter(|&p| b.in_bounds(p)),
                        );
                        true
                    });
                    let mut lines = vec![];
                    for x in &poses[i] {
                        for y in &poses[j] {
                            lines.push((
                                Line::new(&board, &next, x, y),
                                Line::new(&board, &next, y, x),
                            ));
                        }
                    }
                    let mut touched = vec![0u16; b.hexes.len()];
                    for (n, (us, them)) in lines.iter().enumerate() {
                        if us.damage[0] == 0. && them.damage[0] == 0. {
                            continue;
                        }
                        let x = poses[i][n / poses[j].len()].pos;
                        let y = poses[j][n % poses[j].len()].pos;
                        let mut mark = |c: Coord| {
                            if !b.in_bounds(c) {
                                return;
                            }
                            touched[b.index(c)] |= 1 << n;
                            for d in 0..6 {
                                let p = c.neighbor(d);
                                if b.in_bounds(p) {
                                    touched[b.index(p)] |= 1 << n;
                                }
                            }
                        };
                        mark(x);
                        mark(y);
                        crate::hex::sight_line(x, y, |s| {
                            mark(s.primary);
                            if let Some(c) = s.alt {
                                mark(c)
                            }
                            true
                        });
                    }
                    let mut duel = Duel {
                        ours: i,
                        theirs: j,
                        lines,
                        touched,
                        base: 0.,
                    };
                    // Without a cloud every line uses its unmodified damage.
                    duel.base = duel.score(&board, &poses, u16::MAX);
                    duels.push(duel);
                }
            }
        }
        let base = duels.iter().map(|d| d.base).sum();
        let mut out = Self {
            after: b.arrow_after,
            board,
            poses,
            duels,
            base,
            heat,
            cache: std::array::from_fn(|_| (0..b.hexes.len()).map(|_| None).collect()),
            incoming: Vec::new(),
        };
        // Only solutions visible to the acting side. A distant missile already
        // in flight is due now, whereas a new distant declaration is due later.
        use crate::arrow6::Announcement::{Launching, Own};
        for row in &b.incoming {
            if let Own(f) | Launching(f) = *row {
                if f.team == team && matches!(f.kind, Munition::InfernoIv | Munition::SmokeIv) {
                    let due = matches!(row, Launching(_)) && f.distant();
                    let price = out.evaluate(f.kind, f.launch, f.aim, f.tn, due);
                    if let Some(x) = price.exposure {
                        out.incoming.push(x)
                    }
                }
            }
        }
        out
    }

    fn impact(&mut self, kind: Munition, center: Coord) -> &Impact {
        let idx = self.board.index(center);
        let smoke = kind == Munition::SmokeIv;
        self.cache[smoke as usize][idx].get_or_insert_with(|| {
            let mut effect = Impact::default();
            if !smoke {
                for (id, h) in self
                    .heat
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| h.at.distance(center) <= 1)
                {
                    effect.heat.push(id);
                    effect.value += h.first;
                }
            }
            if self.duels.iter().all(|d| d.touched[idx] == 0) {
                return effect;
            }
            let mut trial = self.board.clone();
            place(&mut trial, kind, center);
            let scale = (self.duels.len() as f32).sqrt();
            let mut score = 0.;
            for (k, d) in self.duels.iter().enumerate() {
                let now = d.score(&trial, &self.poses, d.touched[idx]);
                #[cfg(feature = "check_hits")]
                assert_eq!(
                    now,
                    d.score(&trial, &self.poses, u16::MAX),
                    "stale line outside the footprint"
                );
                score += now;
                let change = (now - d.base) / scale;
                if change != 0. {
                    effect
                        .lines
                        .push((2 * k + usize::from(change < 0.), change));
                }
            }
            effect.value += (score - self.base) / scale;
            effect
        })
    }

    pub fn price(&mut self, kind: Munition, shot: Launch, aim: Coord, tn: i32) -> Price {
        self.evaluate(kind, shot, aim, tn, shot.origin.distance(aim) >= 18)
    }
    #[cfg(test)]
    pub fn worth(&mut self, kind: Munition, shot: Launch, aim: Coord, tn: i32) -> f32 {
        self.price(kind, shot, aim, tn).value
    }

    fn evaluate(&mut self, kind: Munition, shot: Launch, aim: Coord, tn: i32, late: bool) -> Price {
        let screen = self.after.is_none_or(|left| left > u32::from(late));
        if self.after.is_some_and(|left| left < u32::from(late))
            || kind == Munition::SmokeIv && !screen
        {
            return Price::plain(0.);
        }
        let distant = shot.origin.distance(aim) >= 18;
        let mut heat = vec![0f32; self.heat.len()];
        let mut lines = vec![(0f32, 0f32); self.duels.len() * 2];
        let mut impact = |c, p: f32| {
            if !self.board.in_bounds(c) {
                return 0.;
            }
            if !screen {
                let mut value = 0.;
                for (id, h) in self
                    .heat
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| h.at.distance(c) <= 1)
                {
                    heat[id] += p;
                    value += h.first;
                }
                return value;
            }
            let e = self.impact(kind, c);
            for &id in &e.heat {
                heat[id] += p;
            }
            for &(k, change) in &e.lines {
                lines[k].0 += p;
                lines[k].1 += p * change;
            }
            e.value
        };
        let mut sum = 0.;
        for roll in 2..=12i32 {
            let chance = (6 - (roll - 7).abs()) as f32 / 36.;
            sum += chance
                * if roll >= tn {
                    impact(aim, chance)
                } else {
                    (0..6)
                        .map(|dir| impact(shot.scatter(aim, tn - roll, dir, distant), chance / 6.))
                        .sum::<f32>()
                        / 6.
                };
        }
        let mut e = Exposure {
            late,
            ..Default::default()
        };
        for (i, p) in heat.into_iter().enumerate().filter(|(_, p)| *p > 0.) {
            let h = &self.heat[i];
            e.heat.push((i, p.min(1.), h.second - h.first));
        }
        for (k, (p, total)) in lines.into_iter().enumerate().filter(|(_, v)| v.0 > 0.) {
            e.lines.push((k, p.min(1.), total / p));
        }
        let due: Vec<_> = self.incoming.iter().map(Rc::as_ref).collect();
        let value = sum * (if late { 0.55 } else { 1. }) + e.change(&due);
        // A third packet changes only the portion not already covered by the known flights.
        for (id, _, extra) in &mut e.heat {
            for x in due.iter().filter(|x| x.late == late) {
                if let Some((_, q, _)) = x.heat.iter().find(|h| h.0 == *id) {
                    *extra *= 1. - q;
                }
            }
        }
        Price {
            value,
            exposure: Some(Rc::new(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn smoke_iv_ends_on_schedule_without_refreshing_heavy_or_erasing_mission_smoke() {
        let mut b = Board::new_flat(7, 7);
        let at = Coord::new(3, 3);
        b.get_mut(at.neighbor(0)).woods = 1;
        b.get_mut(at.neighbor(1)).water = 2;
        b.get_mut(at.neighbor(2)).wind = true;
        b.get_mut(at.neighbor(3)).smoke = 1;
        place(&mut b, Munition::SmokeIv, at);
        assert_eq!(b.hexes.iter().filter(|h| h.haze == 2).count(), 6);
        assert_eq!(b.get(at.neighbor(1)).haze, 2);
        assert_eq!(b.get(at.neighbor(0)).cover(), 2);
        fire_smoke::end_turn(&mut b);
        place(&mut b, Munition::SmokeIv, at);
        assert_eq!(b.get(at).smoke_iv, 2);
        fire_smoke::end_turn(&mut b);
        assert_eq!(b.get(at).haze, 1);
        assert_eq!(b.get(at.neighbor(3)).haze, 1);
        fire_smoke::end_turn(&mut b);
        assert_eq!(b.get(at).haze, 0);
        assert_eq!(b.get(at.neighbor(3)).haze, 1);
    }

    #[test]
    fn a_repeated_screen_charges_only_for_the_lines_still_available() {
        let paid = Exposure {
            lines: vec![(0, 1., 12.), (3, 1., -3.)],
            ..Default::default()
        };
        let second = Exposure {
            lines: vec![(0, 1., 10.), (3, 1., -5.)],
            ..Default::default()
        };
        assert_eq!(second.change(&[&paid]), -7.);
        let later = Exposure { late: true, ..paid };
        assert_eq!(second.change(&[&later]), 0.);
    }

    #[test]
    fn inferno_iv_keeps_woods_and_expires_over_water() {
        let mut b = Board::new_flat(6, 6);
        let at = Coord::new(2, 2);
        b.get_mut(at).water = 2;
        b.get_mut(at.neighbor(0)).woods = 1;
        b.get_mut(at.neighbor(1)).rain = true;
        place(&mut b, Munition::InfernoIv, at);
        assert_eq!(b.get(at.neighbor(1)).fire, 0);
        for _ in 0..3 {
            assert_ne!(b.get(at).fire, 0);
            fire_smoke::end_turn(&mut b);
        }
        assert_eq!((b.get(at).haze, b.get(at).fire), (0, 0));
        assert_ne!(b.get(at.neighbor(0)).fire, 0);
    }
}
