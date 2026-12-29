// Fixed quick search. Both proposers replace slots in the original list.
// The comparison gets its usual dice and budget, regardless of the draw.
use super::*;
use bot_sim::los::{compute_los, hit_arc, Arc};
use std::collections::{HashMap, HashSet};
type Order = (usize, MoveCandidate);

fn slots(menu: &[Order], ranked: &refine::Ranked) -> Vec<usize> {
    let mut actors = HashSet::new();
    let mut hexes = HashSet::new();
    let mut free = vec![];
    for (j, &(i, m)) in menu.iter().enumerate() {
        let repeat = !hexes.insert((i, m.dest));
        if actors.insert(i) { continue; }
        let rank = ranked.0.iter().find(|x| x.0 == i)
            .and_then(|x| x.1.iter().position(|&a| a == m)).map_or(0, |p| p + 1);
        free.push((j, std::cmp::Reverse((repeat, rank))));
    }
    free.sort_by_key(|x| x.1);
    free.into_iter().map(|x| x.0).collect()
}

// Interleave first ranks, breaking ties by the textual trace key. At any
// one rank the actors differ, so the actor prefix settles that comparison.
pub(super) fn pool(f: &deep::Field, ranked: &refine::Ranked, menu: &[Order]) -> Vec<Order> {
    let mut actors = ranked.0.iter().map(|(i, v)| (*i, v.as_slice())).collect::<Vec<_>>();
    // Above 32 living units the quick list itself only covers six movers.
    // Include the rest of this seat in the pool without widening that list.
    let mut other = vec![];
    for i in offer_actors(f.v, f.joint) {
        if actors.iter().any(|x| x.0 == i) { continue; }
        let mut v = f.v.clone();
        v.set_actor(i);
        let legal = v.legal();
        let mut moves = legal.clone();
        if search_plan::plan().kinds && legal.len() > 1 {
            let first = forecast::with_orders(f.s, || vote_weighted::info(&v, f.seed, &[]).0);
            moves = first.iter().map(|&(_, j)| legal[j]).collect();
        }
        other.push((i, moves));
    }
    actors.extend(other.iter().map(|(i, v)| (*i, v.as_slice())));
    actors.sort_by_cached_key(|x| format!("{}:", x.0));
    let mut seen = HashMap::<_, Vec<MoveCandidate>>::new();
    for &(i, m) in menu { seen.entry((i, m.dest, m.facing)).or_default().push(m); }
    let mut out = vec![];
    for rank in 0..actors.iter().map(|x| x.1.len()).max().unwrap_or(0) {
        for &(i, list) in &actors {
            if let Some(&m) = list.get(rank) {
                // A boosted stand can appear twice. Count each exact path once.
                let bucket = seen.entry((i, m.dest, m.facing)).or_default();
                if !bucket.contains(&m) {
                    bucket.push(m);
                    out.push((i, m));
                }
            }
        }
    }
    out
}

fn mix(s: &PublicState, pool: &[Order], n: usize) -> Vec<Order> {
    let team = s.team();
    let foes: Vec<_> = s.mechs.iter().filter(|e| e.alive && e.team != team).collect();
    let sight = |a: &Mech| foes.iter().filter(|e|
        compute_los(&s.board, e.pos, e.prone, a.pos, a.prone).has_los).count();
    let shot = |a: &Mech, e: &Mech| {
        let los = compute_los(&s.board, a.pos, a.prone, e.pos, e.prone);
        if !los.has_los { return 0.; }
        bot_sim::bot::best_salvo_vs_target_precomputed(&s.board, a, e, 13, los, None,
            bot_sim::ecm6::pair(&s.board, &s.mechs, a, e)).0
    };
    let mut before = HashMap::new();
    let mut help = HashMap::new();
    let mut lists = [vec![], vec![], vec![], vec![]];
    for &(i, m) in pool {
        let mut a = s.mechs[i];
        bot_sim::bldhit6::put(&mut a, (m.dest, m.x6().stand));
        a.facing = m.facing;
        a.move_mode = m.mode;
        a.hexes_moved = m.hexes_moved;
        a.movement_heat = m.heat;
        a.prone = m.end_prone;
        a.moved_this_turn = true;
        let mut flags = [m.tmm() >= 3, false, false, false];
        if lists[2].len() < n {
            flags[2] = sight(&a) < *before.entry(i).or_insert_with(|| sight(&s.mechs[i]));
        }
        if lists[1].len() < n || lists[3].len() < n {
            let mut best = 0.;
            for (j, e) in foes.iter().enumerate() {
                // The study compared printed three-decimal damage, first foe wins ties.
                let value = (f64::from(shot(&a, e)) * 1000.).round_ties_even();
                if value > best {
                    best = value;
                    flags[1] = matches!(hit_arc(e.pos, e.facing, a.pos), Arc::Rear);
                    flags[3] = *help.entry((i, j)).or_insert_with(|| s.mechs.iter().enumerate()
                        .any(|(k, b)| k != i && b.alive && b.team == team && shot(b, e) > 0.));
                }
            }
        }
        for (list, yes) in lists.iter_mut().zip(flags) {
            if yes && list.len() < n { list.push((i, m)); }
        }
        if lists.iter().all(|v| v.len() == n) { break; }
    }
    let mut out = vec![];
    for &order in (0..n).flat_map(|j| lists.iter().filter_map(move |v| v.get(j))).chain(pool) {
        if !out.contains(&order) { out.push(order); }
        if out.len() == n { break; }
    }
    out
}

fn scan(f: &deep::Field, pool: &mut Vec<Order>, count: usize, slots: usize) -> Checked<()> {
    let mut rng = Rng::new(f.seed ^ 0x3cb9_650d_8f06_f51c);
    for j in 0..count.min(pool.len()) {
        let range = (pool.len() - j) as u64;
        // Reject the incomplete residue cycle before taking the remainder.
        let mut x = rng.next_u64();
        while x < range.wrapping_neg() % range { x = rng.next_u64(); }
        pool.swap(j, j + (x % range) as usize);
    }
    pool.truncate(count);
    let seed = Rng::new(f.seed ^ 0xb5b6_4510_383f_9af1).next_u64();
    let scores = deep::rolled(f, pool, &[seed], 0, 1, Some(1))?;
    if deep::tracing() {
        for (&(i, m), v) in pool.iter().zip(&scores) { deep::pilot(i, &m, seed, v[0]); }
    }
    let mut by_score: Vec<_> = (0..pool.len()).collect();
    by_score.sort_by(|&a, &b| scores[b][0].total_cmp(&scores[a][0]));
    *pool = by_score.into_iter().take(slots).map(|j| pool[j]).collect();
    Ok(())
}

// Draw from all distinct orders, including the ordinary list. Always
// advance that list too, even when a capped draw misses it entirely.
pub(super) fn sweep(f: &deep::Field, ranked: &refine::Ranked, menu: &mut Vec<Order>, keep: usize) -> Checked<()> {
    let mut all = pool(f, ranked, &[]);
    let cap = search_plan::plan().sweepmax as usize;
    let count = if cap == 0 { all.len() } else { cap };
    scan(f, &mut all, count, keep)?;
    for order in all {
        if !menu.contains(&order) { menu.push(order); }
    }
    Ok(())
}

pub(super) fn replace(f: &deep::Field, ranked: &refine::Ranked, menu: &mut Vec<Order>) -> Checked<()> {
    let free = slots(menu, ranked);
    if free.is_empty() { return Ok(()); }
    let plan = search_plan::plan();
    let mut left = pool(f, ranked, menu);
    if left.is_empty() { return Ok(()); }
    let mut add = vec![];
    if plan.kinds {
        add = mix(f.v, &left, 4.min(free.len()).min(left.len()));
        left.retain(|m| !add.contains(m));
    }
    if plan.scan > 0 && free.len() > add.len() && !left.is_empty() {
        scan(f, &mut left, plan.scan as usize, (free.len() - add.len()).min(4))?;
        add.extend(left);
    }
    let removed = &free[..add.len()];
    let mut j = 0;
    menu.retain(|_| { j += 1; !removed.contains(&(j - 1)) });
    menu.extend(add);
    Ok(())
}
