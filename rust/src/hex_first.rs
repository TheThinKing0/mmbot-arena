// Two independent one-ending screens. Only the next, ordinary comparison
// counts toward the choice. No scores cross a change of menu.
use super::*;
use std::collections::HashMap;
type Order = (usize, MoveCandidate);

fn screen(f: &deep::Field, pool: &[Order], salt: u64, probability: Option<f64>) -> Checked<Vec<Order>> {
    let seed = Rng::new(f.seed ^ salt).next_u64();
    let scores = deep::rolled(f, pool, &[seed], 0, 1, Some(1))?;
    if scores.iter().any(|v| !v[0].is_finite()) { return Err("invalid hex score"); }
    let _ = probability; // Used by the league recorder.
    if deep::tracing() {
        for (&(i, m), v) in pool.iter().zip(&scores) { deep::pilot(i, &m, seed, v[0]); }
    }
    let mut order: Vec<_> = (0..pool.len()).collect();
    order.sort_by(|&a, &b| scores[b][0].total_cmp(&scores[a][0]));
    Ok(order.into_iter().map(|j| pool[j]).collect())
}

pub(super) fn search(f: &deep::Field, ranked: &refine::Ranked, menu: &mut Vec<Order>,
                     [cap, take, parents, each]: [usize; 4]) -> Checked<()> {
    let mut legal = offers::pool(f, ranked, &[]);
    // A sole legal order bypasses the ranking.
    for &order in menu.iter() {
        if !legal.contains(&order) { legal.push(order); }
    }
    if legal.len() <= 1 { return Ok(()); }

    // Stable first-rank order breaks ties. Never iterate a hash table to
    // allocate a place or choose an order.
    let team = f.v.team();
    let mut index = HashMap::new();
    let mut standards = Vec::new();
    for &(i, m) in &legal {
        let (slot, face) = *index.entry((i, m.dest)).or_insert_with(|| {
            let face = f.v.mechs.iter().filter(|e| e.alive && e.team != team)
                .min_by_key(|e| m.dest.distance(e.pos)).map_or(m.facing, |e| m.dest.direction_to(e.pos));
            standards.push((i, m));
            (standards.len() - 1, face)
        });
        let priority = |x: MoveCandidate| {
            let turn = x.facing.abs_diff(face);
            (x.end_prone, turn.min(6 - turn), x.attacker_fire_mod())
        };
        if priority(m) < priority(standards[slot].1) { standards[slot] = (i, m); }
    }
    let n = standards.len();
    if cap > 0 && cap < n {
        let mut rng = Rng::new(f.seed ^ 0x74da_91cf_d37c_b2d0);
        for j in 0..cap {
            let width = (n - j) as u64;
            let mut x = rng.next_u64();
            while x < width.wrapping_neg() % width { x = rng.next_u64(); }
            standards.swap(j, j + (x % width) as usize);
        }
        standards.truncate(cap);
    }
    let first = screen(f, &standards, 0x7820_4d4b_90ae_6571, Some(standards.len() as f64 / n as f64))?;
    let mut meeting = menu.clone();
    for &order in first.iter().take(take) {
        if !meeting.contains(&order) { meeting.push(order); }
    }
    let second = screen(f, &meeting, 0x6d15_b8e3_5741_4ec8, None)?;
    menu.truncate(1);
    for &order in second.iter().take(second.len().div_ceil(3).max(3)) {
        if !menu.contains(&order) { menu.push(order); }
    }
    // Rotate through different facing, different route or mode, adjacent
    // destination. Skip repeats across parents and all orders just compared.
    let mut seen = std::collections::HashSet::new();
    for &(i, m) in &second {
        if !seen.insert((i, m.dest)) { continue; }
        let mut lists = [vec![], vec![], vec![]];
        for &(j, x) in &legal {
            if j != i || meeting.contains(&(j, x)) || menu.contains(&(j, x)) { continue; }
            if x.dest == m.dest {
                let category = usize::from(x.mode != m.mode || x.facing == m.facing);
                lists[category].push((j, x));
            } else if x.dest.distance(m.dest) == 1 {
                lists[2].push((j, x));
            }
        }
        let breadth = lists.iter().map(Vec::len).max().unwrap();
        menu.extend((0..breadth).flat_map(|k| lists.iter().filter_map(move |v| v.get(k))).take(each).copied());
        if seen.len() == parents { break; }
    }
    Ok(())
}

