//! Optional fixed-budget movement experiments. The caller still owns all
//! playouts, failure weights, dice streams, timing and contact decisions.
use crate::{council_move::offer_actors, search_plan::Shape, MoveCandidate, PublicState, Rng};

#[derive(Clone, Copy)]
pub(crate) struct Trial {
    mode: u32,
    pub budget: usize,
}

impl Trial {
    pub fn new([mode, percent]: [u32; 2], shape: Shape, n: usize) -> Self {
        // Each stage has a minimum batch. The nominal 16 is often exceeded.
        let sizes = shape.sizes(n);
        let mut work = 0;
        for (stage, &width) in sizes.iter().enumerate() {
            work += width * shape.batch(&sizes, stage, shape.budget as usize, work);
        }
        let budget = (work as f64 * percent as f64 / 100.).round_ties_even() as usize;
        Self {
            mode,
            budget: budget.max(n),
        }
    }

    /// Mode 2 spends some of the ordinary budget on a score-free sample.
    /// Prefer an uncovered destination for this actor, then an alternate route.
    pub fn expand(
        self,
        view: &PublicState,
        joint: bool,
        seed: u64,
        offers: &mut Vec<(usize, MoveCandidate)>,
    ) {
        let count = offers.len();
        if self.mode != 2 || count < 2 || self.budget <= count + 3 {
            return;
        }
        let limit = (count + 8).min(self.budget - 3);
        let mut pool = vec![];
        for i in offer_actors(view, joint) {
            let mut u = view.clone();
            if joint {
                u.set_actor(i);
            }
            pool.extend(u.legal().into_iter().map(|m| (i, m)));
        }
        let mut shuffle = Rng::new(seed ^ 0x2dce_9145);
        for i in (1..pool.len()).rev() {
            let j = (shuffle.next_u64() % (i as u64 + 1)) as usize;
            pool.swap(i, j);
        }
        for fresh in [true, false] {
            for &(i, m) in &pool {
                if offers.len() >= limit {
                    return;
                }
                if fresh && offers.iter().any(|(j, v)| *j == i && v.dest == m.dest) {
                    continue;
                }
                if !offers.contains(&(i, m)) {
                    offers.push((i, m));
                }
            }
        }
    }

    pub fn batch(self, width: usize, used: usize) -> usize {
        if width <= 2 {
            (self.budget - used) / width
        } else {
            1
        }
    }

    pub fn advance(self, alive: &mut Vec<usize>, sum: &[f64], used: usize) -> bool {
        let score = |i: usize| {
            // A single, decaying bonus in signed score units for the earlier offers.
            sum[i]
                + if self.mode == 3 {
                    0.026 / (1 + i) as f64
                } else {
                    0.
                }
        };
        alive.sort_by(|&i, &j| score(j).total_cmp(&score(i)).then(i.cmp(&j)));
        let left = self.budget - used;
        if left < 2 {
            return true;
        }
        let k = alive.len();
        let keep = if self.mode == 2 {
            3
        } else {
            k.div_ceil(3).max(3)
        };
        alive.truncate(keep.min(left));
        if self.mode != 1 && !alive.contains(&0) {
            *alive.last_mut().unwrap() = 0;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queen_plan::{parse, BUNDLE};

    #[test]
    fn old_menu_keeps_its_default_budget() {
        let q = parse(BUNDLE);
        assert!(q.search.cut.is_none());
        assert_eq!(parse(&format!("{BUNDLE};cut=0")), q);
        assert_eq!(
            parse(&format!("{BUNDLE};cut=2,150")).search.cut,
            Some([2, 150])
        );
        assert_eq!(Trial::new([1, 100], q.search.moves.unwrap(), 16).budget, 25);
    }

    #[test]
    fn every_live_order_gets_the_same_stream_within_the_allowance() {
        let shape = parse(BUNDLE).search.moves.unwrap();
        for mode in 1..=3 {
            for percent in [60, 100, 150, 300] {
                for n in 2..65 {
                    let trial = Trial::new([mode, percent], shape, n);
                    let mut alive: Vec<_> = (0..n).collect();
                    let mut trace = vec![];
                    let mut sum = vec![0.; n];
                    let mut nseed = 0;
                    loop {
                        let batch = trial.batch(alive.len(), trace.len());
                        assert!(batch > 0);
                        for &i in &alive {
                            for j in nseed..nseed + batch {
                                let x = i as f64 / n as f64;
                                trace.push((i, j as u64, x.to_bits()));
                                sum[i] += x;
                            }
                        }
                        nseed += batch;
                        assert!(trace.len() <= trial.budget);
                        if trial.advance(&mut alive, &sum, trace.len()) {
                            break;
                        }
                        if mode != 1 {
                            assert!(alive.contains(&0));
                        }
                    }
                    assert_eq!(alive[0], n - 1);
                    assert!(trial.budget - trace.len() < 2);
                }
            }
        }
    }
}
