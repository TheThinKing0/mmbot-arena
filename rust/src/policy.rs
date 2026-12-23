use super::*;
use bot_sim::movement::MoveCandidate;
pub const SCHEDULE_ID: &str = "three-way-vote";
pub struct Policy {
    arm: u8,
    pub ballot: Option<Ballot>,
}
pub struct Ballot {
    pub stage: usize,
    pub picks: [usize; 3],
    pub ids: Vec<usize>,
    pub scores: Vec<Vec<f64>>,
    pub winner: usize,
}
impl Ballot {
    pub fn json(&self) -> String {
        format!(
            "[{},{:?},{:?},{:?},{}]",
            self.stage, self.picks, self.ids, self.scores, self.winner
        )
    }
}

// All scores point upward. A win gives two votes and a tie one, so midranks are exact.
pub fn decide(ids: &[usize], scores: &[Vec<f64>]) -> usize {
    assert!(!ids.is_empty() && (3..=4).contains(&scores.len()));
    let mut votes = vec![0; ids.len()];
    for row in scores {
        assert!(row.len() == ids.len() && row.iter().all(|x| x.is_finite()));
        for (j, &q) in row.iter().enumerate() {
            votes[j] += row
                .iter()
                .map(|&other| {
                    if q > other {
                        2
                    } else if q == other {
                        1
                    } else {
                        0
                    }
                })
                .sum::<usize>();
        }
    }
    let best = (0..ids.len())
        .max_by(|&a, &b| {
            votes[a]
                .cmp(&votes[b])
                .then_with(|| scores[1][a].partial_cmp(&scores[1][b]).unwrap())
                .then_with(|| ids[b].cmp(&ids[a]))
        })
        .unwrap();
    ids[best]
}

// For reports only; it never enters a decision.
fn stage(s: &PublicState) -> usize {
    let active = s.actor();
    let mut friends = 0;
    let mut foes = 0;
    let mut allied_shot = false;
    let mut opposing_shot = false;
    for (i, m) in s.mechs.iter().enumerate().filter(|(_, m)| m.alive) {
        if m.team == s.team() {
            friends += 1;
            allied_shot |= i != active && eligible(s, i) != 0;
        } else {
            foes += 1;
            opposing_shot |= eligible(s, i) != 0;
        }
    }
    if friends == 1 && foes == 1 {
        3
    } else if eligible(s, active) != 0 {
        2
    } else if allied_shot || opposing_shot {
        1
    } else {
        0
    }
}
impl Policy {
    pub fn new(arm: u8) -> Self {
        assert!(arm <= 10);
        Self { arm, ballot: None }
    }
    pub fn choose(&mut self, s: &PublicState, seed: u64) -> (MoveCandidate, bool, bool) {
        self.ballot = None;
        let (anchor, old_scores) = queen::corrected(s);
        if old_scores.is_empty() {
            return (anchor, false, false);
        }
        if self.arm == 0 {
            return (anchor, true, false);
        }
        let legal = s.legal();
        let proposed = [pretender::choose(s), anchor, queen::choose(s, 2, seed)];
        let picks = proposed.map(|m| {
            legal
                .iter()
                .position(|&x| x == m)
                .expect("proposal missing")
        });
        let mut ids = picks.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let moves = ids.iter().map(|&id| legal[id]).collect::<Vec<_>>();
        let p = moves
            .iter()
            .map(|m| {
                bot_sim::bot::score_move_candidate(&s.board, &s.mechs, s.actor(), m) as f64
            })
            .collect();
        let q1 = ids
            .iter()
            .map(|&id| {
                old_scores
                    .iter()
                    .find(|x| x.0 == id)
                    .map_or_else(|| queen::rescore(s, id), |v| v.1 as f64)
            })
            .collect();
        let q2 = queen::spatial_marks(s, &moves, seed);
        let scores = vec![p, q1, q2];
        // Arm 1 repeats the three-way ranking. Arm 2 lets only Queen's score decide.
        let winner = if self.arm == 1 {
            decide(&ids, &scores)
        } else if self.arm >= 3 {
            decide_variant(self.arm-2, picks, &ids, &scores)
        } else {
            let max = scores[1].iter().copied().reduce(f64::max).unwrap();
            if scores[1][ids.binary_search(&picks[1]).unwrap()] == max {
                picks[1] // A tied alternative alone cannot displace the original.
            } else {
                ids[scores[1].iter().position(|&x| x == max).unwrap()]
            }
        };
        self.ballot = Some(Ballot {
            stage: stage(s),
            picks,
            ids,
            scores,
            winner,
        });
        (legal[winner], true, legal[winner] != anchor)
    }
    pub fn fire(
        &self,
        s: &PublicState,
        team: u8,
        _: u64,
    ) -> (Vec<WeaponDeclaration>, Vec<WeaponDeclaration>, usize, usize) {
        let shots = queen::fire(s, team);
        (shots.clone(), shots, 1, 0)
    }
}

include!("vote_variants.rs");
