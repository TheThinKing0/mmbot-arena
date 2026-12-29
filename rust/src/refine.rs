// One parent per decision. Reuse the quick planner's legal orders and cheap
// ranking, before the reply forecast and the per-Mek quota.
use super::*;
type Order = (usize, MoveCandidate);

#[derive(Default)]
pub(super) struct Ranked(pub(super) Vec<(usize, Vec<MoveCandidate>)>);

impl Ranked {
    pub(super) fn collect(&mut self, actor: usize, legal: &[MoveCandidate]) {
        vote_weighted::RANK_LOG.with(|slot| {
            let mut log = slot.borrow_mut();
            let moves = log.as_ref().unwrap().0.iter().map(|&(_, j)| legal[j]).collect();
            self.0.push((actor, moves));
            if !deep::tracing() { *log = None; }
        });
    }

    fn orders(&self, actor: usize) -> &[MoveCandidate] {
        self.0.iter().find(|x| x.0 == actor).map_or(&[], |x| &x.1)
    }

    // The first cut is in score order except for protected entry zero, which
    // can be restored at the tail. Keep that entry, the leader and the parent.
    // Append to the history so earlier samples keep their exact order IDs.
    // Only the active slots are reused.
    pub(super) fn replace(&self, history: &mut Vec<Order>, alive: &mut [usize], sum: &[f64]) -> bool {
        if alive.len() < 2 || self.0.is_empty() { return false; }
        let leader = alive[0];
        let mut parent = leader;
        let mut best = 0;
        for &i in alive.iter().take(3) {
            let (actor, m) = history[i];
            let Some(rank) = self.orders(actor).iter().position(|x| *x == m) else { continue };
            let ahead = (0..history.len()).filter(|&j| history[j].0 == actor &&
                sum[j].total_cmp(&sum[i]).then(i.cmp(&j)).is_gt()).count();
            let rise = rank.saturating_sub(ahead);
            if rise > best {
                best = rise;
                parent = i;
            }
        }
        let (actor, m) = history[parent];
        let mut slots = alive.iter_mut().rev().filter(|&&mut i| i != 0 && i != leader && i != parent).take(2);
        let before = history.len();
        for &other in self.orders(actor) {
            let near = if other.dest == m.dest {
                other.facing != m.facing || other.mode != m.mode
            } else {
                other.facing == m.facing && other.dest.distance(m.dest) == 1
            };
            if !near || history.contains(&(actor, other)) { continue; }
            let Some(slot) = slots.next() else { break };
            if deep::tracing() { deep::replacement(parent, *slot, history.len()); }
            *slot = history.len();
            history.push((actor, other));
        }
        history.len() > before
    }
}
