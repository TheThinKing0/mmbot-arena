use super::*;

type Pick = (usize, MoveCandidate);

fn put(m: &mut Mech, c: MoveCandidate) {
    bot_sim::bldhit6::put(m, (c.dest, c.x6().stand));
    m.facing = c.facing;
    m.prone = c.end_prone;
    m.move_mode = c.mode;
    m.hexes_moved = c.hexes_moved;
    m.movement_heat = c.heat;
    m.torso_twist = 0;
    m.moved_this_turn = true;
    m.walk_on = 0;
}

// Best direct shot at each target from this Mek's proposed ends. Keep the hex
// too, so two Meks do not have to stand on one another for the shot to exist.
struct Support {
    actor: usize,
    fire: Vec<(f32, Coord)>,
}

fn support(s: &PublicState, moves: &[Pick], foes: &[usize]) -> Vec<Support> {
    let mut units = s.mechs.clone();
    let mut rows = vec![];
    for (i, m) in s.mechs.iter().enumerate() {
        if m.team != s.team() || !m.alive || m.shutdown || m.pilot_unconscious || m.charge.is_some()
        {
            continue;
        }
        let mut fire = vec![(0.0, m.pos); foes.len()];
        let mut note = |units: &[Mech]| {
            for (slot, &j) in fire.iter_mut().zip(foes) {
                if !los::combat_los(&s.board, &units[i], &units[j]).has_los {
                    continue;
                }
                let damage = volley(&s.board, units, i, j).0;
                if damage > slot.0 {
                    *slot = (damage, units[i].pos);
                }
            }
        };
        if m.moved_this_turn && m.walk_on == 0 {
            note(&units);
        }
        for &(_, c) in moves
            .iter()
            .filter(|x| x.0 == i && x.1.run_path.attack().is_none())
        {
            put(&mut units[i], c);
            note(&units);
        }
        units[i] = *m;
        rows.push(Support { actor: i, fire });
    }
    rows
}

fn ordinary(c: &MoveCandidate) -> bool {
    !c.end_prone && c.run_path.attack().is_none() && c.boost == 0
}

// A bounded look through the ridge. Freeze enemies, damage and heat. Check a
// real next movement menu from at most two hidden hexes per Mek, then check
// weapon arcs, range and to-hit. Only the current move enters the search.
fn stage(s: &PublicState, i: usize, foes: &[usize], rows: &[Support]) -> Option<MoveCandidate> {
    let me = s.mechs[i];
    if me.mid_move() || me.is_immobile() || me.walk_on != 0 {
        return None;
    }
    let targets: Vec<_> = foes
        .iter()
        .enumerate()
        .filter(|&(n, _)| rows.iter().any(|r| r.actor != i && r.fire[n].0 > 0.))
        .collect();
    if targets.is_empty() {
        return None;
    }
    let mut v = s.clone();
    v.set_actor(i);
    let mut hidden = vec![];
    let mut seen = std::collections::HashMap::new();
    for c in v.legal().into_iter().filter(ordinary) {
        let safe = *seen.entry(c.dest).or_insert_with(|| {
            let mut end = me;
            put(&mut end, c);
            foes.iter()
                .all(|&j| !los::combat_los(&s.board, &s.mechs[j], &end).has_los)
        });
        if !safe {
            continue;
        }
        let distance = targets
            .iter()
            .map(|&(_, &j)| {
                let to = s.mechs[j].pos;
                c.dest.distance(to) + i32::from(c.facing != c.dest.direction_to(to))
            })
            .min()?;
        hidden.push(((distance, -c.tmm(), c.heat, c.mp_spent), c));
    }
    hidden.sort_by_key(|x| x.0);
    let mut best = None;
    let mut tried = vec![];
    for (_, c) in hidden {
        if tried.contains(&c.dest) {
            continue;
        }
        tried.push(c.dest);
        v.mechs[i] = me;
        put(&mut v.mechs[i], c);
        v.mechs[i].moved_this_turn = false;
        for next in v.legal().into_iter().filter(ordinary) {
            put(&mut v.mechs[i], next);
            for &(n, &j) in &targets {
                if !los::combat_los(&s.board, &v.mechs[i], &v.mechs[j]).has_los {
                    continue;
                }
                let help: f32 = rows
                    .iter()
                    .filter(|r| r.actor != i && r.fire[n].1 != next.dest && r.fire[n].1 != c.dest)
                    .map(|r| r.fire[n].0)
                    .sum();
                if help <= 0. {
                    continue;
                }
                let shot = volley(&s.board, &v.mechs, i, j).0;
                if shot <= 0. {
                    continue;
                }
                let value = shot + shot.min(help);
                if best.is_none_or(|(old, _)| value > old) {
                    best = Some((value, c));
                }
            }
        }
        if tried.len() == 2 || ponder::cancelled() {
            break;
        }
    }
    best.map(|x| x.1)
}

fn foes(s: &PublicState) -> Vec<usize> {
    s.mechs
        .iter()
        .enumerate()
        .filter_map(|(i, m)| (m.alive && m.team != s.team() && m.walk_on == 0).then_some(i))
        .collect()
}

pub(super) fn offer(s: &PublicState, moves: &mut Vec<Pick>) {
    let foes = foes(s);
    let mut rows = support(s, moves, &foes);
    // A friend without a direct shot may also arrive next turn. Start
    // from its leading ordinary proposal (or its already committed end).
    // Probe just the nearest visible, forward-facing end for each enemy.
    for r in &mut rows {
        let i = r.actor;
        if r.fire.iter().any(|x| x.0 > 0.) || s.mechs[i].mid_move() {
            continue;
        }
        let mut v = s.clone();
        if !v.mechs[i].moved_this_turn {
            let Some(&(_, c)) = moves.iter().find(|x| x.0 == i && ordinary(&x.1)) else {
                continue;
            };
            put(&mut v.mechs[i], c);
        }
        if v.mechs[i].walk_on != 0 {
            continue;
        }
        v.order = vec![i];
        v.mechs[i].moved_this_turn = false;
        let legal = v.legal();
        for (slot, &j) in r.fire.iter_mut().zip(&foes) {
            let to = v.mechs[j].pos;
            let best = legal
                .iter()
                .filter(|c| ordinary(c) && c.facing == c.dest.direction_to(to))
                .filter(|c| {
                    let mut m = v.mechs[i];
                    put(&mut m, **c);
                    los::combat_los(&v.board, &m, &v.mechs[j]).has_los
                })
                .min_by_key(|c| (c.dest.distance(to), c.heat));
            if let Some(&c) = best {
                put(&mut v.mechs[i], c);
                *slot = (volley(&v.board, &v.mechs, i, j).0, c.dest);
            }
        }
    }
    for i in s.own() {
        if !moves.iter().any(|x| x.0 == i) || ponder::cancelled() {
            continue;
        }
        if let Some(c) = stage(s, i, &foes, &rows) {
            audit::offer(i, &c, audit::STAGE, 0);
            if !moves.iter().any(|x| x.0 == i && x.1.same_end(&c)) {
                moves.push((i, c));
            }
        }
    }
}

// Prefer two Meks that can both bring damage to bear on one target.
// When there is no such target, prefer nearby partners. Leave the more
// mobile of the two free to react to the enemy's reply.
fn partners(s: &PublicState, moves: &[Pick], rows: &[Support]) -> Option<(usize, usize)> {
    let own = s.own();
    let mut best = None;
    for a in rows {
        let i = a.actor;
        if !own.contains(&i) || !moves.iter().any(|c| c.0 == i) {
            continue;
        }
        for b in rows {
            let j = b.actor;
            if i == j || !own.contains(&j) || !moves.iter().any(|c| c.0 == j) {
                continue;
            }
            let common = a
                .fire
                .iter()
                .zip(&b.fire)
                .filter(|(x, y)| x.1 != y.1)
                .map(|(x, y)| x.0.min(y.0))
                .fold(0f32, f32::max);
            let distance = s.mechs[i].pos.distance(s.mechs[j].pos);
            let speed = s.mechs[i]
                .effective_run_mp()
                .max(s.mechs[i].effective_jump_mp());
            let score = (common, -distance, std::cmp::Reverse(speed));
            if best.is_none_or(|(old, _)| score > old) {
                best = Some((score, (i, j)));
            }
        }
    }
    best.map(|x| x.1)
}

pub(super) struct Grid {
    pub first: Vec<Pick>,
    pub friend: Vec<Pick>,
    pub batches: Vec<(usize, usize)>,
}

// What the unmodified search would actually spend, including its minimum
// one sample per candidate in each cut (Queen can exceed nominal 16).
fn allowance(n: usize, plan: search_plan::Plan, budget: u32) -> usize {
    let mut spent = 0;
    if let Some(shape) = plan.moves {
        let sizes = shape.sizes(n);
        for (r, &width) in sizes.iter().enumerate() {
            spent += width * shape.batch(&sizes, r, shape.budget as usize, spent);
        }
    } else {
        let rounds = (usize::BITS - (n - 1).leading_zeros()).max(1);
        let mut width = n;
        for _ in 0..rounds {
            spent += width * (budget as usize / rounds as usize / width).max(1);
            if width <= 2 {
                break;
            }
            width = width.div_ceil(2);
        }
    }
    spent
}

// Spend one matched roll across the grid, then narrow. Do not start a
// round that cannot fit. A last unmatched roll can stay unspent.
fn schedule(mut width: usize, mut left: usize) -> Vec<(usize, usize)> {
    let mut rounds = vec![];
    while width >= 2 && width <= left {
        let batch = if width == 2 { left / width } else { 1 };
        rounds.push((width, batch));
        left -= width * batch;
        width = width.div_ceil(2).min(left);
    }
    rounds
}

pub(super) fn filter_moves(s: &PublicState, plan: search_plan::Plan, moves: &mut Vec<Pick>) {
    if plan.nodrop {
        let stands = |c: &Pick| !c.1.end_prone || s.mechs[c.0].prone;
        if moves.iter().any(stands) { moves.retain(stands); }
    }
    if plan.hole { contact::no_holes(s, s.team(), moves); }
}

pub(super) fn grid(s: &PublicState, seed: u64, moves: &[Pick], budget: u32) -> Option<Grid> {
    let plan = search_plan::plan();
    let k = plan.pair;
    if k < 2 || moves.len() < 2 || plan.deep != 0 {
        return None;
    }
    let limit = allowance(moves.len(), plan, budget);
    if k > limit / k {
        return None;
    }
    let rows = support(s, moves, &foes(s));
    let (i, j) = partners(s, moves, &rows)?;
    let top = |actor: usize| {
        let mut list: Vec<_> = moves
            .iter()
            .copied()
            .filter(|c| c.0 == actor)
            .take(k)
            .collect();
        if list.len() < k {
            let mut v = s.clone();
            v.set_actor(actor);
            let legal = v.legal();
            let mut extra: Vec<_> = cheap_candidates(&v, seed, &legal, k).into_iter().map(|m| (actor, m)).collect();
            // The ordinary list was filtered before the pair grid. Include
            // those survivors when deciding whether a filter has a fallback.
            if plan.nodrop || plan.hole {
                extra.extend_from_slice(moves);
                filter_moves(s, plan, &mut extra);
            }
            for (_, m) in extra.into_iter().filter(|x| x.0 == actor) {
                if list.len() >= k {
                    break;
                }
                if !list.iter().any(|x| x.1.same_end(&m)) {
                    list.push((actor, m));
                }
            }
        }
        list
    };
    let (a, b) = (top(i), top(j));
    if a.len() < 2 || b.len() < 2 {
        return None;
    }
    let mut first = vec![];
    let mut friend = vec![];
    for x in a {
        for &y in &b {
            first.push(x);
            friend.push(y);
        }
    }
    let batches = schedule(first.len(), limit);
    Some(Grid {
        first,
        friend,
        batches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field() -> PublicState {
        let mut s = PublicState {
            board: Board::new_flat(10, 10),
            mechs: vec![
                Mech::from_template(0, 0, 0),
                Mech::from_template(1, 1, 0),
                Mech::from_template(2, 0, 0),
                Mech::from_template(3, 1, 0),
            ],
            order: vec![0, 1, 2, 3],
            focus: [Some(1), Some(0)],
        };
        for (m, (x, y)) in s.mechs.iter_mut().zip([(2, 6), (4, 2), (6, 5), (5, 1)]) {
            m.pos = Coord::new(x, y);
            m.facing = if m.team == 0 { 0 } else { 3 };
        }
        s
    }

    #[test]
    fn pair_fill_cannot_restore_filtered_drops() {
        let s = field();
        let mut m = s.legal()[0];
        m.end_prone = false;
        let mut picks = vec![(0, m)];
        m.end_prone = true;
        picks.push((2, m));
        filter_moves(&s, search_plan::parse("pair=4;nodrop=1"), &mut picks);
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].0, 0);
    }

    #[test]
    fn stage_needs_cover_and_a_friend_with_a_shot() {
        let mut s = field();
        let foes = foes(&s);
        let mut f = s.clone();
        f.set_actor(2);
        let moves = vec![(0, s.legal()[0]), (2, f.legal()[0])];
        let rows = support(&s, &moves, &foes);
        assert!(stage(&s, 0, &foes, &rows).is_none());
        for x in 0..5 {
            s.board.get_mut(Coord::new(x, 4)).elevation = 3;
        }
        let rows = support(&s, &moves, &foes);
        assert!(stage(&s, 0, &foes, &[]).is_none());
        let end = stage(&s, 0, &foes, &rows).expect("can come around the hill");
        assert!(s.legal().contains(&end));
        put(&mut s.mechs[0], end);
        assert!(foes
            .iter()
            .all(|&j| !los::combat_los(&s.board, &s.mechs[j], &s.mechs[0]).has_los));
        assert!(s.legal().iter().any(|&c| {
            let mut units = s.mechs.clone();
            put(&mut units[0], c);
            foes.iter().any(|&j| {
                volley(&s.board, &units, 0, j).0 > 0. && volley(&s.board, &units, 2, j).0 > 0.
            })
        }));
    }

    #[test]
    fn choose_the_friend_that_can_hit_the_same_target() {
        let mut s = field();
        s.mechs[3].team = 0;
        let moves: Vec<_> = [0, 2, 3].into_iter().map(|i| (i, s.legal()[0])).collect();
        let rows: Vec<_> = [(0, 4.), (2, 0.), (3, 3.)]
            .into_iter()
            .map(|(actor, damage)| Support {
                actor,
                fire: vec![(damage, s.mechs[actor].pos)],
            })
            .collect();
        assert_eq!(partners(&s, &moves, &rows), Some((0, 3)));
    }

    #[test]
    fn sixteen_pairs_share_one_search_and_leave_no_order() {
        let s = field();
        let mut moves = vec![];
        for i in s.own() {
            let mut v = s.clone();
            v.set_actor(i);
            moves.extend(
                v.legal()
                    .into_iter()
                    .filter(ordinary)
                    .take(6)
                    .map(|m| (i, m)),
            );
        }
        for base in [queen_plan::BUNDLE, search_plan::OWN] {
            let off = queen_plan::parse(base);
            assert!(!off.search.stage && off.search.pair == 0);
            let on = queen_plan::parse(&format!("{base};pair=4;stage=1"));
            let _guard = on.enter();
            assert!(search_plan::plan().stage);
            let g = grid(&s, 7, &moves, 48).unwrap();
            assert_eq!(g.first.len(), 16);
            for n in 0..16 {
                assert_eq!(g.first[n], moves[n / 4]);
                assert_eq!(g.friend[n], moves[6 + n % 4]);
            }
            let used: usize = g.batches.iter().map(|(w, n)| w * n).sum();
            assert_eq!(used, allowance(moves.len(), off.search, 48));
            assert_eq!(used, if off.search.quick > 0 { 19 } else { 48 });
            assert_eq!(s.order, [0, 1, 2, 3]);
        }
    }
}
