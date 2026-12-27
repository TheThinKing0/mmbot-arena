// Build the ordinary ranked menu first. Record possible replacements by
// original slot, so neither a contact offer nor a different Mek can lose a turn.
use super::*;

#[derive(Default)]
pub(super) struct Offers {
    swaps: Vec<(usize, MoveCandidate, Vec<MoveCandidate>)>,
    extras: Vec<(usize, MoveCandidate)>,
}

impl Offers {
    pub(super) fn collect(
        &mut self,
        s: &PublicState,
        seed: u64,
        legal: &[MoveCandidate],
        ranked: &[MoveCandidate],
        per: usize,
    ) {
        let actor = s.actor();
        let lap = audit::lap();
        let mut pool = vec![];
        if per < 12 {
            if let Some((place, &i)) = vote_weighted::ranked(s, seed, 12)
                .iter()
                .enumerate()
                .find(|&(_, &i)| ranked.iter().all(|m| m.dest.distance(legal[i].dest) >= 2))
            {
                audit::offer(actor, &legal[i], audit::RANK, place);
                pool.push(legal[i]);
            }
        }
        audit::add(4, lap);
        let lap = audit::lap();
        for (i, tag) in wide_extras(s, legal) {
            audit::offer(actor, &legal[i], audit::extra_bit(tag), 0);
            pool.push(legal[i]);
            self.extras.push((actor, legal[i]));
        }
        audit::add(5, lap);
        // Keep the highest ranking facing of each hex. Do not count a
        // different posture, attack, booster or movement mode as a mere turn.
        for (j, m) in ranked.iter().enumerate().rev() {
            if ranked[..j].iter().any(|a| {
                a.dest == m.dest
                    && a.facing != m.facing
                    && a.end_prone == m.end_prone
                    && a.mode == m.mode
                    && a.boost == m.boost
                    && a.run_path.attack() == m.run_path.attack()
            }) {
                self.swaps.push((actor, *m, pool.clone()));
            }
        }
    }

    pub(super) fn replace(self, choices: &mut [(usize, MoveCandidate)]) -> usize {
        // Count the union before exchanges, exactly as extra=1 would,
        // including any overlap with the contact move.
        let mut wide = choices.len();
        for (j, (a, m)) in self.extras.iter().enumerate() {
            if !choices
                .iter()
                .chain(&self.extras[..j])
                .any(|(b, x)| a == b && m.same_end(x))
            {
                wide += 1;
            }
        }
        for (actor, old, pool) in self.swaps {
            if let Some(new) = pool
                .into_iter()
                .find(|m| !choices.iter().any(|(a, x)| *a == actor && x.dest == m.dest))
            {
                if let Some(slot) = choices.iter_mut().find(|c| **c == (actor, old)) {
                    slot.1 = new;
                }
            }
        }
        wide
    }
}

// One entry per matched roll. Spend the wide menu's actual sample count,
// including the mandatory one roll per survivor. Keep the normal early cuts,
// then spend the surplus on the finalists. Never sample one side of a pair.
pub(super) fn schedule(shape: search_plan::Shape, n: usize, wide: usize) -> Vec<usize> {
    let sizes = shape.sizes(wide);
    let mut left = 0;
    for (r, &size) in sizes.iter().enumerate() {
        left += size * shape.batch(&sizes, r, shape.budget as usize, left);
    }
    let mut out = vec![];
    for size in shape.sizes(n) {
        if size <= 3 || left < size + 2 {
            break;
        }
        out.push(size);
        left -= size;
    }
    while left >= 2 {
        let size = if n == 2 || left == 4 { 2 } else { left.min(3) };
        out.push(size);
        left -= size;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wider_work_is_counted_after_rounding() {
        let shape = queen_plan::parse(queen_plan::BUNDLE).search.moves.unwrap();
        for n in 3..=48 {
            for wide in n + 1..=n + 24 {
                let cuts = schedule(shape, n, wide);
                assert_eq!(cuts[0], n);
                assert!(cuts.windows(2).all(|w| w[0] >= w[1] && w[1] >= 2));
                let sizes = shape.sizes(wide);
                let expected = sizes.iter().enumerate().fold(0, |used, (r, &count)| {
                    used + count * shape.batch(&sizes, r, 16, used)
                });
                assert_eq!(cuts.iter().sum::<usize>(), expected);
            }
        }
    }
}
