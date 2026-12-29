// The audit's line for a decision of Council's movement search, and its close look: the candidates, and moves that Council does not
// offer, played on other dice than the search's. Nothing here is called unless BOT_COUNCIL_AUDIT is set, and all of it runs after the
// pick is final. Settings and reader: `audit.rs`.
use super::*;

pub(super) struct Field<'a> {
    /// The state the search plays from, and the planners' view of it.
    pub s: &'a PublicState,
    pub v: &'a PublicState,
    pub ctx: &'a phase_history::Prefix,
    pub w: &'a SearchConfig,
    pub menus: &'a std::sync::Mutex<Menus>,
    pub joint: bool,
    pub seed: u64,
}

/// Each move's value on each of the dice `seeds[from..to]`, a booster's failures by their chance as in the search. `ends`: endings of a
/// simulated round, in place of the plan's.
pub(super) fn rolled(f: &Field, moves: &[(usize, MoveCandidate)], seeds: &[u64], from: usize, to: usize, ends: Option<u32>) -> Checked<Vec<Vec<f64>>> {
    let plan = search_plan::plan();
    let batch = to - from;
    let mut jobs = vec![];
    let mut weights = vec![];
    let mut failures = std::collections::HashMap::new();
    for (k, &(actor, m)) in moves.iter().enumerate() {
        for (failed, chance) in bot_sim::boosters::outcomes(&f.s.mechs[actor], m.boost) {
            // As in the main race, a failed booster leaves the same state
            // for every order using those devices on that Mek.
            let j = if failed != 0 && plan.sweep.is_some() {
                *failures.entry((actor, m.boost, failed)).or_insert(jobs.len())
            } else { jobs.len() };
            if j == jobs.len() {
                jobs.push((k, if failed == 0 { (m.boost != 0).then_some(0u8) } else { Some(failed) }));
            }
            weights.push((k, j, chance));
        }
    }
    let flat = parallel_map(jobs.len() * batch, &f.s.board, |x| {
        let (k, failing) = jobs[x / batch];
        let (actor, m) = moves[k];
        leaf(f.s, f.ctx, actor, m, failing, plan.dice(seeds, from + x % batch), f.w, (ends.unwrap_or(plan.ends), plan.luck, false), Told::No, f.menus, None, None)
    });
    let flat = without_failures(flat, batch)?;
    let mut out = vec![vec![0.; batch]; moves.len()];
    for (k, j, chance) in weights {
        for d in 0..batch { out[k][d] += chance * flat[j * batch + d]; }
    }
    Ok(out)
}

/// Mean of each move on the dice `seeds[from..to]`.
fn played(f: &Field, moves: &[(usize, MoveCandidate)], seeds: &[u64], from: usize, to: usize) -> Checked<Vec<f64>> {
    Ok(rolled(f, moves, seeds, from, to, None)?.into_iter().map(|v| v.iter().sum::<f64>() / v.len() as f64).collect())
}

/// The moves of a close look that are played on to the end, at most `most`: the search's pick, its first candidate (the vote's winner), its
/// two best others by the look, then the best new move of each kind that is not among its candidates, then the best of the rest.
fn chosen(field: &[(usize, MoveCandidate, u32, u8, bool)], mean: &[f64], pick: usize, most: usize) -> Vec<usize> {
    let mut out = vec![pick];
    let mut add = |out: &mut Vec<usize>, k: Option<usize>| if let Some(k) = k { if out.len() < most && !out.contains(&k) { out.push(k); } };
    let best = |out: &Vec<usize>, test: &dyn Fn(usize) -> bool| (0..field.len()).filter(|&k| test(k) && !out.contains(&k)).max_by(|&x, &y| mean[x].total_cmp(&mean[y]).then(y.cmp(&x)));
    add(&mut out, Some(0));
    for _ in 0..2 { let k = best(&out, &|k| field[k].4); add(&mut out, k); }
    for bit in [audit::HERD, audit::REACH, audit::SCOUT, audit::LEGAL, audit::RANK, audit::FINAL, audit::BAND * 15, audit::STAY] {
        let k = best(&out, &|k| !field[k].4 && field[k].2 & bit != 0);
        add(&mut out, k);
    }
    while out.len() < most { match best(&out, &|_| true) { Some(k) => out.push(k), None => break } }
    out
}

/// For each chosen move what a judge of siblings can be made of: every die's value with the plan's endings and with one, the mean by the
/// hand-set score, the vote's three judges, and the mean terms of the fitted score over the scored ends.
fn judged(f: &Field, field: &[(usize, MoveCandidate, u32, u8, bool)], picked: &[usize], dice: &[Vec<f64>], seeds: &[u64]) -> Checked<String> {
    let mut rows = vec![];
    for &k in picked {
        let (unit, m) = (field[k].0, field[k].1);
        let one = rolled(f, &[(unit, m)], seeds, 0, seeds.len(), Some(1))?.remove(0);
        let was = position_score::swap(Some(0));
        let plan = search_plan::swap(Some(search_plan::Plan { network: search_plan::Network::Off, ..search_plan::plan() }));
        let hand = played(f, &[(unit, m)], seeds, 0, seeds.len());
        search_plan::swap(plan);
        position_score::swap(was);
        position_score::keep_terms();
        let again = rolled(f, &[(unit, m)], seeds, 0, seeds.len(), None);
        let (scored, terms) = position_score::kept_terms();
        again?;
        let mut u = f.v.clone();
        if f.joint { u.set_actor(unit); }
        let votes = u.legal().iter().position(|x| *x == m).and_then(|id| forecast::with_orders(f.s, || vote_weighted::info(&u, f.seed, &[id])).1.pop());
        let list = |v: &[f64]| v.iter().map(|x| format!("{x:.4}")).collect::<Vec<_>>().join(",");
        rows.push(format!("{{\"k\":{k},\"dice\":[{}],\"one\":[{}],\"hand\":{:.5},\"votes\":{:?},\"scored\":{scored},\"terms\":[{}]}}",
            list(&dice[k]), list(&one), hand?[0], votes.map_or(vec![], |v| v.to_vec()), list(&terms.map(|x| x / f64::from(scored.max(1))))));
    }
    Ok(format!(",\"truth\":[{}]", rows.join(",")))
}

fn units(f: &Field) -> Vec<(usize, PublicState, Vec<MoveCandidate>)> {
    let ids = if f.joint { f.v.eligible() } else { vec![f.v.actor()] };
    ids.into_iter().map(|i| {
        let mut u = f.v.clone();
        if f.joint { u.set_actor(i); }
        let legal = u.legal();
        (i, u, legal)
    }).filter(|x| !x.2.is_empty()).collect()
}

/// Moves by who would offer them, whether Council asks them here or not: for every unit that may move the whole vote, all finalists of the
/// spatial proposer, twelve of the ranking, no move at all and every kind of `added_moves`.
fn offers(f: &Field, candidates: &[(usize, MoveCandidate)]) -> Vec<(usize, MoveCandidate, u32, u8)> {
    let sights = contact::Sights::new(f.v, f.v.team());
    let mut out = vec![];
    for (i, u, legal) in units(f) {
        if legal[0].dest == u.mechs[i].pos && legal[0].facing == u.mechs[i].facing { out.push((i, legal[0], audit::STAY, 255)); }
        if let Some(b) = vote_weighted::choose(&u, f.seed, true).ballot {
            out.push((i, legal[b.winner], audit::WIN, 255));
            for (k, bit) in [audit::PRET, audit::HELD, audit::SPAT].into_iter().enumerate() { out.push((i, legal[b.picks[k]], bit, 255)); }
        }
        for &k in &proposer::propose(&u).finalists { out.push((i, legal[k], audit::FINAL, 255)); }
        for (place, k) in vote_weighted::ranked(&u, f.seed, 12).into_iter().enumerate() { out.push((i, legal[k], audit::RANK, place as u8)); }
        let first = candidates.iter().find(|c| c.0 == i).map(|c| c.1);
        let kinds = u32::MAX & !(search_plan::ADD_PRETENDER | search_plan::ADD_SPATIAL | search_plan::ADD_STAY);
        for (m, bit) in added_moves(&u, f.seed, &legal, kinds, first, Some(&sights)) { out.push((i, m, bit, 255)); }
    }
    out
}

/// Every legal move, one for each end of each unit (hex, facing, prone or not, jumped or not, boosted or not): the one over most hexes, then
/// the coolest.
fn every(f: &Field) -> Vec<(usize, MoveCandidate)> {
    let mut out = vec![];
    for (i, _, legal) in units(f) {
        let mut ends: std::collections::HashMap<_, MoveCandidate> = std::collections::HashMap::new();
        for m in legal {
            let key = (m.dest, m.facing, m.end_prone, matches!(m.mode, MoveMode::Jump), m.boost != 0, m.run_path.attack().is_some());
            let better = ends.get(&key).map_or(true, |o| (m.tmm(), -i32::from(m.heat)) > (o.tmm(), -i32::from(o.heat)));
            if better { ends.insert(key, m); }
        }
        let mut ends: Vec<_> = ends.into_values().collect();
        ends.sort_by_key(|m| (m.dest.x, m.dest.y, m.facing, m.mode as u8, m.end_prone, m.boost, m.hexes_moved, m.mp_spent, m.heat));
        out.extend(ends.into_iter().map(|m| (i, m)));
    }
    out
}

/// The best `keep` of the legal moves: all of them on `first` dice, the best `4 * keep` on three times as many more. A move's first simulated
/// round costs a planning of every later mover, so of more than BOT_COUNCIL_AUDIT_ENDS (300) ends that many are drawn.
fn widest(f: &Field, first: usize, keep: usize) -> Checked<(usize, Vec<(usize, MoveCandidate)>)> {
    let mut all = every(f);
    let count = all.len();
    let most = audit::setting("BOT_COUNCIL_AUDIT_ENDS", 300.0) as usize;
    let mut rng = Rng::new(f.seed ^ 0x0a0d_17_1e6a1);
    if count > most {
        for k in 0..most {
            let other = k + (rng.next_u64() % (count - k) as u64) as usize;
            all.swap(k, other);
        }
        all.truncate(most);
    }
    let seeds: Vec<u64> = (0..4 * first).map(|_| rng.next_u64()).collect();
    let one = played(f, &all, &seeds, 0, first)?;
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|&a, &b| one[b].total_cmp(&one[a]).then(a.cmp(&b)));
    order.truncate(4 * keep);
    let some: Vec<_> = order.iter().map(|&i| all[i]).collect();
    let more = played(f, &some, &seeds, first, 4 * first)?;
    let mut rows: Vec<(f64, (usize, MoveCandidate))> = order.iter().zip(&more).map(|(&i, &v)| ((one[i] + 3. * v) / 4., all[i])).collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    rows.truncate(keep);
    Ok((count, rows.into_iter().map(|r| r.1).collect()))
}

/// The pick turned by one hexside, or moved to a neighbouring hex with the same facing.
fn nearby(f: &Field, pick: (usize, MoveCandidate)) -> Vec<(usize, MoveCandidate)> {
    let mut out: Vec<(usize, MoveCandidate)> = vec![];
    for (i, _, legal) in units(f) {
        if i != pick.0 { continue; }
        for m in legal {
            let turned = m.dest == pick.1.dest && bot_sim::hex::facing_diff(m.facing, pick.1.facing) == 1;
            let shifted = m.dest.distance(pick.1.dest) == 1 && m.facing == pick.1.facing;
            if (turned || shifted) && m.end_prone == pick.1.end_prone && m.boost == 0 && m.run_path.attack().is_none()
                && !out.iter().any(|o| o.1.same_end(&m)) { out.push((i, m)); }
        }
    }
    out
}

fn close(f: &Field, candidates: &[(usize, MoveCandidate)], pick: usize, queens: Option<(usize, MoveCandidate)>) -> Checked<String> {
    let n = audit::setting("BOT_COUNCIL_AUDIT_SEEDS", 64.0) as usize / 2 * 2;
    let wide = audit::setting("BOT_COUNCIL_AUDIT_WIDE", 0.0) as usize;
    // Each row: unit, move, who offers it, place in the ranking, whether the search had it.
    let mut field: Vec<(usize, MoveCandidate, u32, u8, bool)> = candidates.iter().map(|&(i, m)| {
        let (bits, place) = audit::offered(i, &m);
        (i, m, bits, place, true)
    }).collect();
    let mut join = |field: &mut Vec<(usize, MoveCandidate, u32, u8, bool)>, i: usize, m: MoveCandidate, bits: u32, place: u8| {
        match field.iter_mut().find(|r| r.0 == i && r.1.same_end(&m)) {
            Some(r) => { r.2 |= bits; r.3 = r.3.min(place); }
            None => field.push((i, m, bits, place, false)),
        }
    };
    for (i, m, bits, place) in forecast::with_orders(f.s, || offers(f, candidates)) { join(&mut field, i, m, bits, place); }
    if let Some((i, m)) = queens { join(&mut field, i, m, audit::VOICE, 255); }
    if search_plan::plan().scout == 0 {
        for (k, (i, m)) in scout(f.s, f.v, f.ctx, f.w, f.menus, f.joint, f.seed, candidates, 8).unwrap_or_default().into_iter().enumerate() {
            join(&mut field, i, m, if k < 4 { audit::SCOUT } else { audit::SCOUT_MORE }, 255);
        }
    }
    for (i, m) in nearby(f, candidates[pick]) { join(&mut field, i, m, audit::NEAR, 255); }
    let mut legal = 0;
    if wide > 0 {
        let (count, best) = widest(f, wide, 12)?;
        legal = count;
        for (i, m) in best { join(&mut field, i, m, audit::LEGAL, 255); }
    }
    let moves: Vec<_> = field.iter().map(|r| (r.0, r.1)).collect();
    for &(i, m) in &moves {
        if m.run_path.attack().is_some() {
            let mut positioned = f.v.clone();
            if f.joint { positioned.set_actor(i); }
            check_path(&positioned, i, m)?;
        }
    }
    let mut rng = Rng::new(f.seed ^ 0x0a0d_17_5eed);
    let seeds: Vec<u64> = (0..n).map(|_| rng.next_u64()).collect();
    let dice = rolled(f, &moves, &seeds, 0, n, None)?;
    let half = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (a, b): (Vec<f64>, Vec<f64>) = dice.iter().map(|v| (half(&v[..n / 2]), half(&v[n / 2..]))).unzip();
    let most = audit::setting("BOT_COUNCIL_AUDIT_TRUTH", 0.0) as usize;
    let mut truth = String::new();
    if most > 0 && search_threads() == 1 && position_score::kind() == 1 {
        let mean: Vec<f64> = a.iter().zip(&b).map(|(a, b)| (a + b) / 2.).collect();
        let picked = chosen(&field, &mean, pick, most);
        truth = judged(f, &field, &picked, &dice, &seeds)?;
        audit::ask_truth(picked.iter().map(|&k| (k, field[k].0, field[k].1)).collect());
    }
    let rows: Vec<String> = field.iter().zip(a.iter().zip(&b)).map(|(r, (a, b))| {
        // `had`: who offered a candidate of the search; `src` also says who else would have.
        let had = if r.4 { audit::offered(r.0, &r.1).0 } else { 0 };
        format!("{{\"u\":{},\"src\":{},\"had\":{had},\"place\":{},\"in\":{},\"a\":{a:.5},\"b\":{b:.5},\"m\":{}}}", r.0, r.2, r.3, u8::from(r.4), audit::describe(f.v, r.0, &r.1))
    }).collect();
    Ok(format!(",\"close\":{{\"seeds\":{n},\"wide\":{wide},\"legal\":{legal},\"field\":[{}]}}{truth}", rows.join(",")))
}

/// The line of one decision.
pub(super) fn note(f: &Field, candidates: &[(usize, MoveCandidate)], pick: usize, trace: &[(usize, u64, u64)], look: bool, queens: Option<(usize, MoveCandidate)>, extra: Option<&proposals::Notes>) {
    let us = audit::times();
    let _aside = audit::aside();
    let plan = search_plan::plan();
    let mut sums = vec![(0u32, 0f64); candidates.len()];
    for &(i, _, bits) in trace { sums[i].0 += 1; sums[i].1 += f64::from_bits(bits); }
    let rows: Vec<String> = candidates.iter().zip(&sums).map(|(&(i, m), &(n, v))| {
        let (bits, place) = audit::offered(i, &m);
        format!("{{\"u\":{i},\"src\":{bits},\"place\":{place},\"n\":{n},\"mean\":{:.5},\"m\":{}}}", v / f64::from(n.max(1)), audit::describe(f.v, i, &m))
    }).collect();
    let first = if f.joint { f.v.pick(move_planner::activation_rule(10)) } else { f.v.actor() };
    let living = |t: u8| f.v.mechs.iter().filter(|m| m.alive && m.team == t).count();
    let team = f.v.team();
    let mut line = format!("{{\"kind\":\"move\",\"at\":\"{}\",\"team\":{team},\"seed\":{},\"joint\":{},\"may\":{},\"own\":{},\"foes\":{},\"first\":{first},\"quick\":{},\"score\":{},\"pick\":{pick},\"us\":{us:?},\"cand\":[{}]",
        audit::place(), f.seed, u8::from(f.joint), f.v.eligible().len(), living(team), living(1 - team), plan.quick, position_score::kind(), rows.join(","));
    if let Some(x) = extra { line.push_str(&x.json(candidates, pick)); }
    if look && candidates.len() > 1 {
        match close(f, candidates, pick, queens) {
            Ok(text) => line.push_str(&text),
            Err(why) => line.push_str(&format!(",\"close_failed\":\"{why}\"")),
        }
    }
    line.push('}');
    audit::write(&line);
}
