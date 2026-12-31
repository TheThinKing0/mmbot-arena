// Extra legal ends for the quick menu. These ranks never enter the simulated score.
use super::{reach_damage, search_plan::Plan, Coord, MoveCandidate, PublicState};
use bot_sim::los::{relative_arc, Arc};
use std::collections::HashSet;

struct Reach {
    hexes: HashSet<Coord>,
    // Adjacent hexes in front of an upright end, independent of our facing.
    kicks: HashSet<(Coord, Coord)>,
    weight: i32,
}

impl Reach {
    fn flank(&self, dest: Coord, facing: u8) -> bool {
        (2..=4).any(|d| self.kicks.contains(&(dest.neighbor(facing + d), dest)))
    }

    fn covered(&self, dest: Coord, facing: u8) -> bool {
        // A different twist can be chosen after seeing where the target went.
        self.hexes
            .iter()
            .all(|&c| !matches!(relative_arc(dest, facing, c), Arc::Rear))
    }
}

fn premium(close: f32, here: f32, distance: i32) -> f32 {
    if !(1..12).contains(&distance) {
        return 0.0;
    }
    (close - here).max(0.0) * (12 - distance) as f32 / 11.0
}

pub(super) fn offers(
    s: &PublicState,
    legal: &[MoveCandidate],
    ok: &[usize],
    score: &[f32],
    nearest: &dyn Fn(usize) -> i32,
    plan: Plan,
) -> Vec<(usize, &'static str)> {
    let mut out = Vec::new();
    let actor = s.actor();
    let me = &s.mechs[actor];
    let best = |rank: &dyn Fn(usize) -> f32| {
        ok.iter()
            .map(|&i| (rank(i), i))
            .max_by(|&(a, i), &(b, j)| a.total_cmp(&b).then_with(|| score[i].total_cmp(&score[j])))
    };
    if plan.brawl {
        let damage = std::array::from_fn::<_, 12, _>(|d| reach_damage(me, d.max(1) as i32, 0, Default::default()));
        let kick = if me.effective_walk_mp() > 0 {
            me.tonnage / 5
        } else {
            0
        };
        let close = damage[1] + f32::from(kick);
        if let Some((gain, i)) = best(&|i| {
            let d = nearest(i);
            premium(close, damage[d.clamp(1, 11) as usize], d)
        }) {
            if gain > 0.0 {
                out.push((i, "brawl"));
            }
        }
    }
    if !plan.flank && !plan.arcguard {
        return out;
    }
    // Like reach_move, vacate the actor once. This is an envelope: a route
    // through our eventual hex may be blocked when the enemy actually moves.
    let mut vacant = s.mechs.clone();
    vacant[actor].alive = false;
    let mut foes = Vec::new();
    for (k, e) in s.mechs.iter().enumerate() {
        if !e.alive || e.team == me.team || !s.order[1..].contains(&k) {
            continue;
        }
        let mut moves = Vec::new();
        bot_sim::movement::with_scratch(|sc| {
            bot_sim::movement::enumerate_moves(&s.board, &vacant, k, sc, &mut moves)
        });
        let mut reach = Reach {
            hexes: HashSet::from([e.pos]),
            kicks: HashSet::new(),
            weight: i32::from(e.tonnage.div_ceil(5)),
        };
        for m in moves {
            if plan.arcguard {
                reach.hexes.insert(m.dest);
            }
            if plan.flank && !m.end_prone && m.run_path.attack().is_none() {
                for d in [0, 1, 5] {
                    reach.kicks.insert((m.dest, m.dest.neighbor(m.facing + d)));
                }
            }
        }
        foes.push(reach);
    }
    if foes.is_empty() {
        return out;
    }
    if plan.flank {
        let risk = |i: usize| {
            foes.iter()
                .filter(|e| e.flank(legal[i].dest, legal[i].facing))
                .map(|e| e.weight)
                .sum::<i32>()
        };
        if ok.iter().any(|&i| risk(i) > 0) {
            if let Some((_, i)) = best(&|i| -risk(i) as f32) {
                out.push((i, "flank"));
            }
        }
    }
    if plan.arcguard {
        if let Some((count, i)) = best(&|i| {
            foes.iter()
                .filter(|e| e.covered(legal[i].dest, legal[i].facing))
                .count() as f32
        }) {
            if count > 0.0 {
                out.push((i, "arcguard"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flank_needs_a_kick_into_our_hex_and_coverage_needs_every_end() {
        let c = Coord::new(6, 6);
        let back = c.neighbor(3);
        let mut e = Reach {
            hexes: HashSet::from([c.neighbor(1)]),
            kicks: HashSet::new(),
            weight: 10,
        };
        assert!(e.covered(c, 0));
        e.hexes.insert(back);
        assert!(!e.covered(c, 0));
        e.kicks.insert((back, back.neighbor(3)));
        assert!(!e.flank(c, 0));
        e.kicks.insert((back, c));
        assert!(e.flank(c, 0));
        assert!(!e.flank(c, 3));
    }

    #[test]
    fn only_a_positive_short_range_advantage_pulls() {
        assert_eq!(premium(20., 9., 1), 11.);
        assert_eq!(premium(20., 9., 11), 1.);
        assert_eq!(premium(20., 9., 12), 0.);
        assert_eq!(premium(20., 21., 2), 0.);
    }
}
