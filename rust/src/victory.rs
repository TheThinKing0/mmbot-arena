//! Two public sides, in the request's order. FIRE can reverse both team bits.
//! No clock is inferred from the harness. Only explicit lobby rows activate this scorer.
use super::{round_limit, Coord, Mech, MoveCandidate, PublicState};
type R<T> = Result<T, String>;
use std::{cell::RefCell, sync::Arc};

#[derive(Default, Clone, Debug)]
struct Unit {
    bv: i64,
    commander: bool,
    present: bool,
    excluded: bool,
}

#[derive(Clone, Debug)]
struct Zone {
    center: Coord,
    radius: i32,
    kind: i32,  // 0 paired, 1 every End Phase, 2 at game end, 3 hold
    owner: i32, // 2 neutral
    value: i32,
    target: i32,
    held: [i32; 2],
}

#[derive(Default, Debug)]
struct Objectives {
    points: [i32; 2],
    threshold: i32,
    sudden: bool,
    zones: Vec<Zone>,
}

#[derive(Default, Debug)]
pub(super) struct Goals {
    check: bool,
    needed: i32,
    destroyed: i64,
    ratio: i64,
    count: i32,
    commander: bool,
    initial: [i64; 2],
    credited: [i32; 2],
    first: usize,
    after: Option<u32>,
    reference: u8,
    units: Vec<Unit>,
    objectives: Option<Objectives>,
}

type State = Option<Arc<Goals>>;
thread_local! { static CURRENT: RefCell<State> = const { RefCell::new(None) }; }
pub(super) fn current() -> State {
    CURRENT.with_borrow(Clone::clone)
}
pub(super) fn set(g: State) {
    CURRENT.replace(g);
}
pub(super) fn active() -> bool {
    CURRENT.with_borrow(Option::is_some)
}

fn numbers<const N: usize>(row: &[String]) -> R<[i32; N]> {
    if row.len() != N + 1 {
        return Err("victory fields".into());
    }
    let mut out = [0; N];
    for (v, word) in out.iter_mut().zip(&row[1..]) {
        *v = word.parse().map_err(|_| "victory number")?;
    }
    Ok(out)
}
fn bit(v: i32) -> R<bool> {
    match v {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("victory bit".into()),
    }
}
pub(super) fn parse(
    meta: &[Vec<String>],
    ids: &[i32],
    units: &[Mech],
    clock: Option<round_limit::Clock>,
) -> R<State> {
    let mut rows = meta.iter();
    let Some(head) = rows.next() else {
        return Ok(None);
    };
    if head[0] != "VICTORY1" || units.is_empty() {
        return Err("missing VICTORY1".into());
    }
    let [check, needed, destroyed, ratio, count, commander, a, b, ka, kb, first] = numbers(head)?;
    if !(0..=2).contains(&first)
        || [a, b, ka, kb]
            .iter()
            .any(|&n| !(0..=100_000_000).contains(&n))
    {
        return Err("victory totals".into());
    }
    let mut g = Goals {
        check: bit(check)?,
        needed,
        destroyed: destroyed.into(),
        ratio: ratio.into(),
        count,
        commander: bit(commander)?,
        initial: [a.into(), b.into()],
        credited: [ka, kb],
        first: first as usize,
        after: clock.map(|c| c.after),
        reference: units[0].team,
        ..Default::default()
    };
    for &id in ids {
        let row = rows.next().ok_or("missing VUNIT1")?;
        let [who, bv, cmd, present, excluded] = numbers(row)?;
        if row[0] != "VUNIT1" || who != id || bv < 0 {
            return Err("victory roster".into());
        }
        g.units.push(Unit {
            bv: bv.into(),
            commander: bit(cmd)?,
            present: bit(present)?,
            excluded: bit(excluded)?,
        });
    }
    if let Some(row) = rows.next() {
        let [p, q, threshold, sudden] = numbers(row)?;
        if row[0] != "ZONES1" || [p, q].iter().any(|&n| n.unsigned_abs() > 100_000_000) {
            return Err("victory points".into());
        }
        let mut objectives = Objectives {
            points: [p, q],
            threshold,
            sudden: bit(sudden)?,
            zones: vec![],
        };
        for z in rows {
            let [x, y, radius, kind, owner, value, target, h, k] = numbers(z)?;
            if z[0] != "ZONE1"
                || objectives.zones.len() >= 128
                || !(0..=3).contains(&kind)
                || !(0..=2).contains(&owner)
                || [x, y, radius, value, target, h, k]
                    .iter()
                    .any(|&n| !(0..=32767).contains(&n))
                || kind == 3 && target == 0
            {
                return Err("objective fields".into());
            }
            objectives.zones.push(Zone {
                center: Coord::new(x as i16, y as i16),
                radius,
                kind,
                owner,
                value,
                target,
                held: [h, k],
            });
        }
        // A HOLD can advance at most once per End Phase. Keep a point if either
        // side can still decide it, including a possible sudden-death win.
        // Validate the full wire list before filtering. Keep the tally even with no zones.
        if let Some(after) = g.after {
            objectives.zones.retain(|z| z.kind != 3 ||
                (z.target - z.held[0].max(z.held[1])) as i64 <= i64::from(after) + 1);
        }
        g.objectives = Some(objectives);
    }
    Ok(Some(Arc::new(g)))
}

#[derive(Default)]
struct Tally {
    bv: [i64; 2],
    live: [i32; 2],
    commanders: [i32; 2],
    kills: [i32; 2],
}

impl Goals {
    fn tally(&self, units: &[Mech], flip: u8) -> Tally {
        let mut t = Tally {
            kills: self.credited,
            ..Default::default()
        };
        for (m, u) in units.iter().zip(&self.units) {
            let side = (m.team ^ flip) as usize;
            if !u.present {
                continue;
            }
            if m.alive {
                t.live[side] += 1;
                t.commanders[side] += i32::from(u.commander);
                // MegaMek recalculates BV. Keep the latest public value until the next
                // request, removing a forecast casualty's entire contribution.
                t.bv[side] += u.bv;
            } else if self.first < 2 {
                // A forecast casualty has no killer id. Existing kills come only from
                // credited wrecks and carcasses. Independent players get no team kill.
                t.kills[1 - side] += 1;
            }
        }
        t
    }
    fn conditions(&self, t: &Tally) -> [i32; 2] {
        std::array::from_fn(|i| {
            let e = 1 - i;
            let won = [
                self.destroyed >= 0
                    && self.initial[e] != 0
                    && t.bv[e] * 100 / self.initial[e] <= 100 - self.destroyed,
                self.ratio >= 0 && (t.bv[e] == 0 || t.bv[i] * 100 / t.bv[e] >= self.ratio),
                self.count >= 0
                    && t.kills[i] > 0
                    && t.kills[i] >= self.count
                    && (t.kills[i] > t.kills[e] || t.kills[i] == t.kills[e] && self.first == i),
                self.commander && t.commanders[e] == 0,
            ];
            won.into_iter().filter(|&b| b).count() as i32
        })
    }

    // VictoryHelper checks VP, combined conditions, timer draw, then battlefield control.
    fn terminal(&self, t: &Tally, vp: &Tick) -> Option<i32> {
        let expired = self.after == Some(0);
        let lead = vp.points[0] - vp.points[1];
        if let Some(o) = &self.objectives {
            if expired
                || o.sudden && vp.decided
                || o.threshold > 0 && lead != 0 && *vp.points.iter().max().unwrap() >= o.threshold
            {
                return Some((lead + vp.end).signum());
            }
        }
        if !self.check {
            return None;
        }
        let [a, b] = self.conditions(t);
        if a.max(b) >= self.needed.max(1) {
            return Some((a - b).signum());
        }
        if expired {
            return Some(0);
        }
        if t.live.contains(&0) {
            if lead != 0 && lead + vp.end != 0 {
                return Some((lead + vp.end).signum());
            }
            return Some((t.live[0] - t.live[1]).signum());
        }
        None
    }

    fn progress(&self, t: &Tally, side: usize) -> f64 {
        let e = 1 - side;
        let mut p = 0.;
        if self.destroyed > 0 && self.initial[e] > 0 {
            p += ((1. - t.bv[e] as f64 / self.initial[e] as f64) * 100. / self.destroyed as f64)
                .clamp(0., 1.);
        }
        if self.ratio > 0 {
            p += (t.bv[side] as f64 * 100. / (t.bv[e].max(1) as f64 * self.ratio as f64)).min(1.);
        }
        if self.count > 0 {
            p += (t.kills[side] as f64 / self.count as f64).min(1.);
        }
        if self.commander {
            p += 1. / (1. + f64::from(t.commanders[e]));
        }
        p / f64::from(self.needed.max(1))
    }
}

#[derive(Default)]
struct Tick {
    points: [i32; 2],
    end: i32,
    decided: bool,
    pressure: f64,
}

impl Objectives {
    fn tick(&self, units: &[Mech], flags: &[Unit], flip: u8) -> Tick {
        let mut tick = Tick {
            points: self.points,
            ..Default::default()
        };
        let mut standard = 0;
        let mut pairs = [[0; 2]; 2];
        for z in &self.zones {
            if z.kind == 0 {
                standard += 1;
            }
            let mut presence = [0; 2];
            let mut reach = [0.; 2];
            for (m, u) in units.iter().zip(flags) {
                if !m.alive || !u.present || u.excluded || m.is_immobile() {
                    continue;
                }
                let i = (m.team ^ flip) as usize;
                let distance = (m.pos.distance(z.center) - z.radius).max(0);
                if distance == 0 && !m.prone {
                    presence[i] += 1;
                }
                let speed = m.effective_run_mp().max(m.active_jump_jets).max(1);
                let travel = distance as f64 / speed as f64 + if m.prone { 0.6 } else { 0. };
                reach[i] += (-travel).exp();
            }
            tick.pressure += (reach[0] - reach[1]).tanh() * f64::from(z.value.max(1));
            if presence[0] == presence[1] {
                continue;
            }
            let i = usize::from(presence[1] > presence[0]);
            let sign = if i == 0 { 1 } else { -1 };
            match z.kind {
                0 => pairs[i][usize::from(z.owner != i as i32)] += 1,
                1 => tick.points[i] += z.value,
                2 => tick.end += sign * z.value,
                _ if z.held[i] + 1 >= z.target => {
                    tick.points[i] += z.value;
                    tick.decided = true;
                }
                _ => tick.pressure += f64::from(sign * z.value) / f64::from(z.target - z.held[i]),
            }
        }
        for (i, [home, away]) in pairs.into_iter().enumerate() {
            tick.points[i] += if standard > 1 && home + away == standard {
                2
            } else {
                i32::from(home > 0 && away > 0)
            };
        }
        tick
    }
}

// A bounded win estimate is concave while ahead and convex while behind.
// Increase the weight of the public tally as opportunities run out.
fn forecast(base: f64, progress: f64, after: Option<u32>) -> f64 {
    let urgency = 1. / (1. + f64::from(after.unwrap_or(8)));
    (base.clamp(-0.999, 0.999).atanh() * (1. - 0.55 * urgency) + (0.65 + 2.5 * urgency) * progress)
        .tanh()
}

pub(super) fn score(s: &PublicState, team: u8) -> Option<f64> {
    CURRENT.with_borrow(|state| {
        let g = state.as_ref()?;
        let flip = g.reference ^ s.mechs.first()?.team;
        let sign = if team == flip { 1. } else { -1. };
        let t = g.tally(&s.mechs, flip);
        let tick = g
            .objectives
            .as_ref()
            .map_or_else(Tick::default, |o| o.tick(&s.mechs, &g.units, flip));
        if let Some(v) = g.terminal(&t, &tick) {
            return Some(sign * f64::from(v));
        }
        let mut lead = if g.check {
            g.progress(&t, 0) - g.progress(&t, 1)
        } else {
            0.
        };
        if g.objectives.is_some() {
            lead += 0.65 * f64::from(tick.points[0] - tick.points[1])
                + 0.45 * f64::from(tick.end)
                + 0.4 * tick.pressure;
        }
        let base = super::wide_leaf(s, team, super::wide_cfg());
        Some(forecast(base, sign * lead, g.after))
    })
}

pub(super) fn offers(s: &PublicState, joint: bool, out: &mut Vec<(usize, MoveCandidate)>) {
    let Some(g) = current() else { return };
    let Some(o) = &g.objectives else { return };
    for i in super::council_move::offer_actors(s, joint) {
        let mut v = s.clone();
        if joint {
            v.set_actor(i);
        }
        let legal = v.legal();
        for z in &o.zones {
            let best = legal.iter().filter(|m| !m.end_prone).min_by_key(|m| {
                (
                    (m.dest.distance(z.center) - z.radius).max(0),
                    m.dest.distance(z.center),
                    m.mp_spent,
                )
            });
            if let Some(m) = best {
                if !out.iter().any(|(a, p)| *a == i && p.same_end(m)) {
                    out.push((i, *m));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Goals {
        Goals {
            check: true,
            needed: 1,
            initial: [1000, 1000],
            destroyed: -1,
            ratio: -1,
            count: -1,
            ..Default::default()
        }
    }
    #[test]
    fn hold_needs_enough_end_phases_for_at_least_one_side() {
        let rows: Vec<Vec<String>> = [
            "VICTORY1 1 1 -1 -1 -1 0 1000 1000 0 0 0",
            "VUNIT1 1 0 0 1 0",
            "ZONES1 0 3 0 1",
            "ZONE1 7 10 0 3 2 10 3 0 0",
            "ZONE1 7 11 0 3 2 10 3 0 1",
            "ZONE1 7 12 0 3 2 10 3 1 0",
            "ZONE1 1 11 0 1 2 2 3 0 0",
        ].iter().map(|s| s.split_whitespace().map(String::from).collect()).collect();
        for (round,n) in [(8,4),(9,3),(10,1)] {
            let clock = round_limit::Clock::parse(&["LIMIT","10","draw"],round,1).unwrap();
            let goal = parse(&rows,&[1],&[Mech::from_template(0,0,0)],Some(clock)).unwrap().unwrap();
            assert_eq!(goal.objectives.as_ref().unwrap().zones.len(),n);
        }
    }
    #[test]
    fn integer_bv_and_multiple_conditions() {
        let mut g = game();
        g.destroyed = 50;
        g.ratio = 200;
        g.needed = 2;
        let mut t = Tally {
            bv: [1000, 509],
            live: [1, 1],
            ..Default::default()
        };
        assert_eq!(g.conditions(&t), [1, 0]);
        assert_eq!(g.terminal(&t, &Tick::default()), None);
        t.bv[1] = 500;
        assert_eq!(g.terminal(&t, &Tick::default()), Some(1));
        t.bv = [0, 0];
        assert_eq!(g.terminal(&t, &Tick::default()), Some(0));
    }
    #[test]
    fn timer_draw_precedes_last_standing_but_follows_thresholds() {
        let mut g = game();
        let t = Tally {
            live: [0, 2],
            commanders: [0, 1],
            kills: [1, 1],
            ..Default::default()
        };
        let vp = Tick::default();
        assert_eq!(g.terminal(&t, &vp), Some(-1));
        g.after = Some(0);
        assert_eq!(g.terminal(&t, &vp), Some(0));
        g.commander = true;
        assert_eq!(g.terminal(&t, &vp), Some(-1));
        g.count = 1;
        assert_eq!(g.terminal(&t, &vp), Some(0));
        g.first = 1;
        assert_eq!(g.conditions(&t), [0, 2]);
        g.objectives = Some(Objectives::default());
        assert_eq!(
            g.terminal(
                &t,
                &Tick {
                    points: [3, 1],
                    ..Default::default()
                }
            ),
            Some(1)
        );
        g.check = false;
        g.objectives = None;
        assert_eq!(g.terminal(&t, &vp), None);
    }
    #[test]
    fn no_row_and_reversed_fire_view() {
        let mut units = vec![Mech::from_template(1, 0, 0), Mech::from_template(2, 1, 0)];
        assert!(parse(&[], &[], &units, None).unwrap().is_none());
        let rows: Vec<Vec<String>> = [
            "VICTORY1 1 1 -1 -1 1 0 1000 1000 0 0 0",
            "VUNIT1 1 900 0 1 0",
            "VUNIT1 2 1000 0 1 0",
        ]
        .iter()
        .map(|s| s.split_whitespace().map(String::from).collect())
        .collect();
        assert!(parse(&rows, &[2, 1], &units, None).is_err());
        let g = parse(&rows, &[1, 2], &units, None).unwrap().unwrap();
        units[1].alive = false;
        for m in &mut units {
            m.team ^= 1;
        }
        let t = g.tally(&units, g.reference ^ units[0].team);
        assert_eq!(t.kills, [1, 0]);
        assert_eq!(t.bv, [900, 0]);
    }
    #[test]
    fn late_lead_rewards_safety_and_deficit_rewards_variance() {
        let value = |p| forecast(0., p, Some(1));
        assert!(value(0.5) > forecast(0., 0.5, Some(9)));
        assert!(value(0.5) > (value(0.) + value(1.)) / 2.);
        assert!(value(-0.5) < (value(0.) + value(-1.)) / 2.);
    }
    #[test]
    fn public_timer_keeps_reachable_holds_and_the_score() {
        let units = [Mech::from_template(1, 0, 0), Mech::from_template(2, 1, 0)];
        let rows: Vec<Vec<String>> = [
            "VICTORY1 1 1 0 0 0 0 900 1000 0 0 0",
            "VUNIT1 1 900 0 1 0", "VUNIT1 2 1000 0 1 0", "ZONES1 0 3 10 0",
            "ZONE1 7 10 0 3 0 50 3 0 0", "ZONE1 1 11 0 3 0 2 3 0 1",
        ].iter().map(|s| s.split_whitespace().map(String::from).collect()).collect();
        let clock = round_limit::Clock::parse(&["LIMIT", "8", "draw"], 7, 2).unwrap();
        let goals = parse(&rows, &[1, 2], &units, Some(clock)).unwrap().unwrap();
        let zones = goals.objectives.as_ref().unwrap();
        assert_eq!(zones.points, [0, 3]);
        assert_eq!(zones.zones.len(), 1);
        assert_eq!(zones.zones[0].center, Coord::new(1, 11));
    }
    #[test]
    fn fixed_zones_pairing_hold_and_raid() {
        let mut a = Mech::from_template(1, 0, 0);
        a.pos = Coord::new(4, 5);
        let flags = [Unit {
            present: true,
            ..Default::default()
        }];
        let z = Zone {
            center: Coord::new(4, 4),
            radius: 1,
            kind: 0,
            owner: 0,
            value: 3,
            target: 2,
            held: [1, 0],
        };
        let mut o = Objectives {
            zones: vec![
                z.clone(),
                Zone {
                    owner: 1,
                    ..z.clone()
                },
                Zone {
                    kind: 1,
                    ..z.clone()
                },
                Zone {
                    kind: 2,
                    ..z.clone()
                },
                Zone { kind: 3, ..z },
            ],
            ..Default::default()
        };
        let tick = o.tick(std::slice::from_ref(&a), &flags, 0);
        assert_eq!((tick.points, tick.end, tick.decided), ([8, 0], 3, true));
        o.zones[0].radius = 0;
        assert_eq!(o.tick(std::slice::from_ref(&a), &flags, 0).points, [6, 0]);
        a.prone = true;
        assert_eq!(o.tick(&[a], &flags, 0).points, [0, 0]);
    }
}
