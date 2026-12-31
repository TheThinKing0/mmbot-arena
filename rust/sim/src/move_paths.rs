//! Alternative paths to the same end state. A longer path can earn a higher movement modifier (Core p.63); a drier or
//! more level one can save piloting rolls (pp.45-46, 51, 113). The menu keeps every path not dominated on mode,
//! modifier band and rolls.
use crate::hex::{opposite_facing, rotate_facing, Board, Coord};
use crate::mech::{Mech, MoveMode, LOC_CT, LOC_HD, LOC_RA, LOC_RT};
use crate::movement::{ordinary_step, reverse_allowed, MoveCandidate, RunPath};
use crate::move_window::Seed;
use std::cell::RefCell;

/// A fall without a roll counts as this many rolls.
pub const CERTAIN_FALL: u8 = 8;
const HAZ_CAP: u8 = 15;

/// An unbreached location above the legs without armour, which floods when the whole 'Mech is submerged (Core p.127).
pub fn bare_upper(m: &Mech) -> bool {
    (LOC_HD..=LOC_RA).any(|l| m.internal[l] > 0 && !m.hull_breached(l) && !m.is_leg(l)
        && (m.armor[l] == 0 || ((LOC_CT..=LOC_RT).contains(&l) && m.armor[l + 7] == 0)))
}

/// True if `m`, standing in water of `depth`, has a submerged location without armour (Core p.127; Depth 1: legs,
/// Depth 2+: any).
pub fn floods_standing(m: &Mech, depth: u8) -> bool {
    depth > 0 && (crate::quad6::bare_leg(m)
        || (depth >= 2 + u8::from(m.is_superheavy()) && bare_upper(m)))
}

/// `path_psrs` and the harm of magma and hazardous liquid on the way: what the menu weighs paths by.
pub fn path_cost(board: &Board, mech: &Mech, mv: &MoveCandidate) -> u8 {
    let (rolls, hurts) = path_look(board, mech, mv);
    rolls.saturating_add(if hurts { crate::ground::harm(board, mech, mv) } else { 0 }).saturating_add(crate::mines6::path_price(board, mech, mv)).min(HAZ_CAP)
}

/// Piloting rolls the path of `mv` requires, without the stand attempt; a certain fall counts `CERTAIN_FALL`. `mech`
/// is the unit before the move. A drop walks its path standing first.
pub fn path_psrs(board: &Board, mech: &Mech, mv: &MoveCandidate) -> u8 {
    path_look(board, mech, mv).0
}

/// `path_psrs`, and false if no hex on the way has magma or hazardous liquid: then `ground::harm` is 0. One walk for both.
pub(crate) fn path_look(board: &Board, mech: &Mech, mv: &MoveCandidate) -> (u8, bool) {
    if let Some(n) = crate::bldmove6::along(board, mech, mv, |b, u| path_look(b, u, mv)) {
        return n;
    }
    // A walk-on path starts in its entry hex
    if let Some((u, e)) = crate::map_entry::at_origin(board, mech, mv) {
        let h = board.get(e);
        let entry = match mv.mode {
            MoveMode::Run => u8::from(h.water > 0) + u8::from(h.rubble),
            MoveMode::Walk => u8::from(h.rubble),
            _ => 0,
        };
        if mv.mode != MoveMode::Jump && floods_standing(&u, h.water) {
            return (entry.saturating_add(CERTAIN_FALL).min(HAZ_CAP), true);
        }
        return (path_psrs(board, &u, mv).saturating_add(entry).min(HAZ_CAP), true);
    }
    let deep = crate::game_rules::on(crate::game_rules::ENTRY_FLOODS);
    if deep && mv.mode == MoveMode::Jump && !mech.prone && floods_standing(mech, board.get(mv.dest).water) {
        return (CERTAIN_FALL, true);
    }
    if mv.mode == MoveMode::Jump && !mech.prone {
        return (crate::ground::count(board, mech, mv), true);
    }
    if (mv.end_prone && mech.prone) || !matches!(mv.mode, MoveMode::Walk | MoveMode::Run) {
        return (0, true);
    }
    let stripped = crate::quad6::bare_leg(mech);
    let upper = deep && bare_upper(mech);
    let mut n = 0u8;
    let (mut mud, mut hurts) = (board.in_bounds(mech.pos) && crate::ground::muddy(board.get(mech.pos)), false);
    let mut prior = mech.pos;
    for (next, _f, back, _) in mv.run_path.steps(mech.pos, mech.facing, mv.attempt_stand) {
        let (a, b) = (board.get(prior), board.get(next));
        mud |= crate::ground::muddy(b);
        hurts |= b.magma != 0 || b.acid;
        n = n.saturating_add(crate::bldmove6::rolls(board, next));
        if upper && b.water >= 2 + u8::from(mech.is_superheavy()) {
            n = n.saturating_add(CERTAIN_FALL); // the whole 'Mech is submerged
        }
        n = n.saturating_add(crate::ground::step_rolls_on(board, prior, next));
        if mv.mode == MoveMode::Walk {
            if back && a.floor_elevation() != b.floor_elevation() {
                n = n.saturating_add(1);
            }
            if b.water > 0 && stripped {
                return (n.saturating_add(CERTAIN_FALL).min(HAZ_CAP), true);
            }
        } else if b.water > 0 {
            n = n.saturating_add(1);
            // a run floods a bare leg too, after its entry roll
            if stripped && crate::game_rules::on(crate::game_rules::RUN_FLOODS_LEG) {
                return (n.saturating_add(CERTAIN_FALL).min(HAZ_CAP), true);
            }
        }
        prior = next;
    }
    (n.saturating_add(if mud { crate::ground::mud_turns(board, mech, mv) } else { 0 }).min(HAZ_CAP), hurts)
}

/// The modifier band doubled, plus one where one more hex (a charge's entry step) would reach the next band.
#[inline]
pub fn rank(mode: MoveMode, hexes: u8) -> u8 {
    let b = MoveCandidate::tmm_for(mode, hexes) as u8;
    let n = MoveCandidate::tmm_for(mode, hexes.saturating_add(1)) as u8;
    2 * b + u8::from(n > b)
}

/// A plain run, one that needs one device, one that needs both.
#[inline]
fn run_rank(boost: u8) -> u8 {
    1 + boost.count_ones() as u8
}

#[inline]
pub(crate) fn mode_rank(c: &MoveCandidate) -> u8 {
    match c.mode {
        MoveMode::Walk => 0,
        MoveMode::Run => run_rank(c.boost),
        MoveMode::Stationary | MoveMode::Jump => 2,
    }
}

#[derive(Clone, Copy, Debug)]
struct Label {
    mp: u8,
    hexes: u8,
    haz: u8,
    /// burning hexes entered
    fire: u8,
    water: bool,
    /// the last action is a turn in mud whose roll is counted: turning on needs no other
    turned: bool,
    path: RunPath,
}

/// Dominance key of a move: (mode rank, band rank, rolls, stand attempt, burning hexes).
type Key = (u8, u8, u8, bool, u8);

/// Dominance key of a drop, lower is better: (mode rank, minus the movement band, rolls, burning hexes).
type DropKey = (u8, i8, u8, u8);

#[inline]
fn drop_beats(q: DropKey, k: DropKey) -> bool {
    q.0 <= k.0 && q.1 <= k.1 && q.2 <= k.2 && q.3 <= k.3
}

/// Standing paths the menu does not offer that still serve as the source of a drop (MP left where every better path
/// has none) or a charge (more hexes since the last direction change).
#[derive(Default)]
pub struct Sources {
    pub drops: Vec<MoveCandidate>,
    pub charges: Vec<MoveCandidate>,
}

impl Sources {
    pub fn clear(&mut self) {
        self.drops.clear();
        self.charges.clear();
    }
}

#[derive(Default)]
struct Scratch {
    labels: Vec<Vec<Label>>,
    buckets: Vec<Vec<(u32, Label)>>,
    // Buffers kept between calls. `have[st]` is empty for every end state not in `touched`.
    have: Vec<Vec<Key>>,
    /// drop keys of the menu's entries with MP left, per end state
    have_drop: Vec<Vec<DropKey>>,
    touched: Vec<usize>,
    best: Vec<(Key, Label)>,
    /// (end state, key, entry, beaten by a menu entry, drop key if the path has MP left for a drop)
    fresh: Vec<(usize, Key, MoveCandidate, bool, Option<DropKey>)>,
    order: Vec<usize>,
    keep: Vec<bool>,
    /// The states of `labels` that hold a label: every other list is empty. A search empties these and notes its own,
    /// and `append` reads only these, so neither goes over the whole board.
    reached: Vec<u32>,
    ends: Vec<u32>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::default());
}

/// What the first hex of a walk onto the map has cost before the search starts there (`map_entry::ways_round`); nothing for a unit on
/// the map.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Entry {
    pub rolls: u8,
    pub fires: u8,
    pub water: bool,
}

/// Search over (hex, facing, direction of the last step) that keeps every label not dominated on MP, hexes since the
/// last reversal and rolls. Turns cost 1 MP; enemy hexes are closed, friendly ones passable.
fn search(board: &Board, mech: &Mech, occupied_enemy: &[bool], seed: &Seed, entry: Entry, walking: bool, s: &mut Scratch) {
    let n_states = board.width as usize * board.height as usize * 12;
    let budget = seed.budget.min(RunPath::MAX_MP);
    if s.labels.len() < n_states {
        s.labels.resize(n_states, Vec::new());
    }
    for &k in &s.reached {
        s.labels[k as usize].clear();
    }
    s.reached.clear();
    if s.buckets.len() < budget as usize + 1 {
        s.buckets.resize(budget as usize + 1, Vec::new());
    }
    for b in s.buckets.iter_mut() {
        b.clear();
    }
    if seed.start_mp > budget {
        return;
    }
    let shifts = crate::quad6::shifts(mech);
    let trips = !walking && !mech.is_quad() && !mech.is_tripod(); // in mud (Core pp.124, 239)
    let stripped = crate::quad6::bare_leg(mech);
    let breach_run = crate::game_rules::on(crate::game_rules::RUN_FLOODS_LEG);
    let upper = crate::game_rules::on(crate::game_rules::ENTRY_FLOODS) && bare_upper(mech);
    let width = board.width as usize;
    fn insert(s: &mut Scratch, k: usize, l: Label) {
        let v = &mut s.labels[k];
        if v.iter().any(|e| e.mp <= l.mp && e.hexes >= l.hexes && e.haz <= l.haz && e.fire <= l.fire && e.turned >= l.turned) {
            return;
        }
        v.retain(|e| !(e.mp >= l.mp && e.hexes <= l.hexes && e.haz >= l.haz && e.fire >= l.fire && e.turned <= l.turned));
        if v.is_empty() {
            s.reached.push(k as u32);
        }
        v.push(l);
        s.buckets[l.mp as usize].push((k as u32, l));
    }
    for facing in 0..6u8 {
        if seed.facings & (1 << facing) != 0 {
            let k = (seed.start_idx * 6 + facing as usize) * 2 + usize::from(seed.back);
            insert(s, k, Label { mp: seed.start_mp, hexes: seed.hexes, haz: entry.rolls, fire: entry.fires, water: entry.water, turned: false,
                path: RunPath::start(seed.standing_up, facing) });
        }
    }
    for mp in seed.start_mp as usize..=budget as usize {
        let mut cursor = 0;
        while cursor < s.buckets[mp].len() {
            let (k32, l) = s.buckets[mp][cursor];
            cursor += 1;
            let k = k32 as usize;
            if !s.labels[k].iter().any(|e| e.mp == l.mp && e.hexes == l.hexes && e.haz == l.haz && e.fire == l.fire && e.turned == l.turned) {
                continue; // dominated after it was queued
            }
            let back = k & 1 == 1;
            let fac = ((k / 2) % 6) as u8;
            let h = k / 12;
            let here = Coord::new((h % width) as i16, (h / width) as i16);
            let cur = board.hexes[h];
            if mp < budget as usize {
                let turned = trips && crate::ground::muddy(cur);
                let haz = if turned && !l.turned { l.haz.saturating_add(1).min(HAZ_CAP) } else { l.haz };
                for &df in mech.turns_available(mp) {
                    let nf = rotate_facing(fac, df);
                    insert(s, (h * 6 + nf as usize) * 2 + usize::from(back),
                        Label { mp: l.mp + 1, path: l.path.turn(mp, df), haz, turned, ..l });
                }
            }
            // Ahead, behind, then the lateral shifts of a quad.
            for way in 0..2 + shifts.len() {
                let shift = way.checked_sub(2).map(|k| shifts[k]);
                let step_back = shift.map_or(way == 1, |s| s.back);
                if step_back && !walking {
                    continue;
                }
                let next = match shift {
                    None => here.neighbor(if step_back { opposite_facing(fac) } else { fac }),
                    Some(s) => s.to(here, fac),
                };
                if !board.in_bounds(next) {
                    continue;
                }
                let ni = board.index(next);
                if occupied_enemy[ni] {
                    continue;
                }
                let to = board.hexes[ni];
                if step_back && !reverse_allowed(board, (here, cur), (next, to), seed.restricted) {
                    continue;
                }
                let Some(cost) = ordinary_step(board, (here, cur), (next, to), seed.max_elev, mech) else { continue };
                let nmp = l.mp.saturating_add(cost + if shift.is_some() { crate::quad6::Shift::EXTRA } else { 0 });
                if nmp > budget {
                    continue;
                }
                let nh = if l.hexes == 0 || back != step_back { 1 } else { l.hexes + 1 };
                let mut haz = l.haz.saturating_add(crate::bldmove6::rolls(board, next));
                if walking {
                    if step_back && cur.floor_elevation() != to.floor_elevation() {
                        haz = haz.saturating_add(1);
                    }
                    if to.water > 0 && stripped {
                        haz = haz.saturating_add(CERTAIN_FALL);
                    }
                } else if to.water > 0 {
                    haz = haz.saturating_add(1);
                    if stripped && breach_run {
                        haz = haz.saturating_add(CERTAIN_FALL);
                    }
                }
                haz = haz.saturating_add(crate::ground::step_rolls_on(board, here, next)).saturating_add(crate::ground::step_harm(to, false)).saturating_add(crate::mines6::price(board, mech, next));
                if upper && to.water >= 2 + u8::from(mech.is_superheavy()) {
                    haz = haz.saturating_add(CERTAIN_FALL);
                }
                let np = match shift {
                    None if step_back => l.path.backward(mp),
                    None => l.path.forward(mp),
                    Some(s) => s.extend(l.path, mp),
                };
                let fire = l.fire.saturating_add(u8::from(to.fire != 0));
                insert(s, (ni * 6 + fac as usize) * 2 + usize::from(step_back),
                    Label { mp: nmp, hexes: nh, haz: haz.min(HAZ_CAP), fire, water: l.water || to.water > 0, turned: false, path: np });
            }
        }
    }
}

/// One search per entry of `seeds` (mode, seed, MP already paid, heat, boosters), then append
/// to `out` every alternative that no entry of `out[from..]` and no other alternative dominates. With `sources`, also
/// collect drop and charge sources.
pub(crate) fn append(board: &Board, mech: &Mech, occupied_enemy: &[bool], occupied_any: &[bool],
    seeds: &[(MoveMode, Seed, u8, u8, u8)], from: usize, out: &mut Vec<MoveCandidate>, sources: Option<&mut Sources>) {
    append_from(board, mech, occupied_enemy, occupied_any, seeds, &[], from, out, sources);
}

/// `append` with the entry hex of each seed, in the order of `seeds`; none for a unit on the map.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_from(board: &Board, mech: &Mech, occupied_enemy: &[bool], occupied_any: &[bool], seeds: &[(MoveMode, Seed, u8, u8, u8)],
    entries: &[Entry], from: usize, out: &mut Vec<MoveCandidate>, mut sources: Option<&mut Sources>) {
    let n_hexes = board.width as usize * board.height as usize;
    let fire_on = crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) && crate::fire_smoke::any_fire(board);
    if let Some(x) = sources.as_deref_mut() {
        x.clear();
    }
    let pathmp = sources.is_some() && crate::game_rules::on(crate::game_rules::HIDDEN_PATHS);
    // drops need a standing unit; the MP of each seed's mode bounds them
    let want_drop = pathmp && crate::game_rules::on(crate::game_rules::DROP_PRONE) && !mech.prone;
    let drop_key = |mode: MoveMode, boost: u8, mp: u8, hexes: u8, haz: u8, fire: u8| -> Option<DropKey> {
        let lim = seeds.iter().find(|s| s.0 == mode && s.4 == boost).map(|s| s.1.budget.saturating_add(s.2))?;
        (want_drop && mp < lim).then(|| (if mode == MoveMode::Walk { 0 } else { run_rank(boost) },
            -(MoveCandidate::tmm_for(mode, hexes) as i8), haz, fire))
    };
    // end states that face an enemy's hex: a charge's approach
    let want_charge = pathmp && crate::attack_rules::on(crate::attack_rules::CHARGES);
    let dominated = |v: &[Key], key: Key| {
        v.iter().any(|e| e.3 == key.3 && e.0 <= key.0 && e.1 >= key.1 && e.2 <= key.2 && e.4 <= key.4)
    };
    SCRATCH.with(|cell| {
        let s = &mut *cell.borrow_mut();
        // dominance keys of the entries already in the menu, per end state
        if s.have.len() < n_hexes * 6 {
            s.have.resize(n_hexes * 6, Vec::new());
        }
        if s.have_drop.len() < n_hexes * 6 {
            s.have_drop.resize(n_hexes * 6, Vec::new());
        }
        for &st in &s.touched {
            s.have[st].clear();
            s.have_drop[st].clear();
        }
        s.touched.clear();
        for c in &out[from..] {
            if matches!(c.mode, MoveMode::Walk | MoveMode::Run) && !c.end_prone && c.run_path.attack().is_none() {
                let st = board.index(c.dest) * 6 + c.facing as usize;
                let f = if fire_on { crate::fire_smoke::entered(board, mech, c) } else { 0 };
                if s.have[st].is_empty() {
                    s.touched.push(st);
                }
                let psrs = path_cost(board, mech, c);
                s.have[st].push((mode_rank(c), rank(c.mode, c.hexes_moved), psrs, c.attempt_stand, f));
                if let Some(dk) = drop_key(c.mode, c.boost, c.mp_spent, c.hexes_moved, psrs, f) {
                    s.have_drop[st].push(dk);
                }
            }
        }
        s.fresh.clear();
        for (i, &(mode, seed, base, heat, boost)) in seeds.iter().enumerate() {
            search(board, mech, occupied_enemy, &seed, entries.get(i).copied().unwrap_or_default(), mode == MoveMode::Walk, s);
            // The end states (hex and facing) that the search reached, in the order of the board. No other has a label.
            s.ends.clear();
            s.ends.extend(s.reached.iter().map(|&k| k / 2));
            s.ends.sort_unstable();
            s.ends.dedup();
            for at in 0..s.ends.len() {
                let st = s.ends[at] as usize;
                let h = st / 6;
                if occupied_any[h] && !(h == seed.start_idx && seed.standing_up && mech.mwin.is_some()) {
                    continue;
                }
                let dest = Coord::new((h % board.width as usize) as i16, (h / board.width as usize) as i16);
                {
                    let facing = (st % 6) as u8;
                    // best label per key (least MP, then most hexes)
                    s.best.clear();
                    for k in [st * 2, st * 2 + 1] {
                        for l in &s.labels[k] {
                            if h == seed.start_idx && l.hexes == 0 && !seed.standing_up && facing == mech.facing {
                                continue; // standing still is the menu's own entry
                            }
                            let mr = if mode == MoveMode::Walk { 0 } else { run_rank(boost) };
                            let key = (mr, rank(mode, l.hexes), l.haz, seed.standing_up, l.fire);
                            match s.best.iter_mut().find(|(kk, _)| *kk == key) {
                                Some((_, b)) => {
                                    if l.mp < b.mp || (l.mp == b.mp && l.hexes > b.hexes) {
                                        *b = *l;
                                    }
                                }
                                None => s.best.push((key, *l)),
                            }
                        }
                    }
                    for &(key, l) in &s.best {
                        let beaten = dominated(&s.have[st], key);
                        let dk = if want_drop { drop_key(mode, boost, base + l.mp, l.hexes, l.haz, l.fire) } else { None };
                        if beaten && dk.is_none() {
                            continue;
                        }
                        let c = MoveCandidate {
                            dest, facing, mode, hexes_moved: l.hexes, mp_spent: base + l.mp, heat,
                            attempt_stand: seed.standing_up, end_prone: false, entered_water: l.water,
                            run_path: l.path, boost, x6: Default::default(),
                        };
                        s.fresh.push((st, key, c, beaten, dk));
                    }
                    // Core p.78: an approach that faces an enemy keeps every path of the frontier as a charge source
                    if want_charge {
                        let ahead = dest.neighbor(facing);
                        if board.in_bounds(ahead) && occupied_enemy[board.index(ahead)] {
                            if let Some(x) = sources.as_deref_mut() {
                                for k in [st * 2, st * 2 + 1] {
                                    for l in &s.labels[k] {
                                        if h == seed.start_idx && l.hexes == 0 && !seed.standing_up && facing == mech.facing {
                                            continue;
                                        }
                                        x.charges.push(MoveCandidate {
                                            dest, facing, mode, hexes_moved: l.hexes, mp_spent: base + l.mp, heat,
                                            attempt_stand: seed.standing_up, end_prone: false, entered_water: l.water,
                                            run_path: l.path, boost, x6: Default::default(),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // keep the alternatives no other of the same end state dominates; of equals, the earlier
        let (fresh, order, keep) = (&s.fresh, &mut s.order, &mut s.keep);
        order.clear();
        order.extend(0..fresh.len());
        order.sort_by_key(|&i| (fresh[i].0, i));
        keep.clear();
        keep.resize(fresh.len(), false);
        let mut g = 0;
        while g < order.len() {
            let mut e = g;
            while e < order.len() && fresh[order[e]].0 == fresh[order[g]].0 {
                e += 1;
            }
            for a in g..e {
                let (i, key) = (order[a], fresh[order[a]].1);
                keep[i] = !fresh[i].3 && !(g..e).any(|b| {
                    let (j, k2) = (order[b], fresh[order[b]].1);
                    j != i && !fresh[j].3 && k2.3 == key.3 && k2.0 <= key.0 && k2.1 >= key.1 && k2.2 <= key.2 && k2.4 <= key.4
                        && (k2.0 < key.0 || k2.1 > key.1 || k2.2 < key.2 || k2.4 < key.4 || j < i)
                });
            }
            // Core p.51: a path not offered whose drop no other drop equals or beats is a drop source
            if want_drop {
                let st = fresh[order[g]].0;
                for a in g..e {
                    let i = order[a];
                    let (Some(dk), false) = (fresh[i].4, keep[i]) else { continue };
                    let stand = fresh[i].1 .3;
                    let beaten = s.have_drop[st].iter().any(|&q| drop_beats(q, dk))
                        || (g..e).any(|b| {
                            let j = order[b];
                            j != i && fresh[j].1 .3 == stand
                                && fresh[j].4.is_some_and(|q| drop_beats(q, dk) && (q != dk || j < i))
                        });
                    if !beaten {
                        if let Some(x) = sources.as_deref_mut() {
                            x.drops.push(fresh[i].2);
                        }
                    }
                }
            }
            g = e;
        }
        for (i, &(_, _, c, _, _)) in fresh.iter().enumerate() {
            if keep[i] {
                out.push(c);
            }
        }
    });
}
