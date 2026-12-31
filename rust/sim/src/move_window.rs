//! Ground search with the direction of the last step, and the continued move after a fall or failed stand (Core p.51)
//! in the mode declared before the move (p.44).
use crate::rng::Rng;
use crate::hex::{opposite_facing, rotate_facing, Board, Coord};
use crate::mech::{Mech, MoveMode, LOC_LA, LOC_LL, LOC_RA, LOC_RL};
use crate::movement::{ordinary_step, prepare_occupancy, reverse_allowed, MoveCandidate, MoveScratch, RunPath};

/// The unit has not entered a hex this turn.
pub const NO_DIR: u8 = 6;

crate::thread_number! {
    static END_FALL: bool = false;
}

crate::thread_number! {
    static DROPPED: bool = false;
}

crate::thread_number! {
    static ENTERING: bool = false;
}

/// `map_entry::commit` continues a walk-on move from its entry hex (Core p.37); its MP indices count that hex.
pub(crate) fn set_entering(on: bool) {
    ENTERING.with(|c| c.set(on));
}

/// The segment ended with a voluntary drop: no fall, no window.
pub(crate) fn mark_drop() {
    DROPPED.with(|c| c.set(true));
}

/// The unit fell on the roll at the end of its move (Core p.113), which opens no window.
pub(crate) fn mark_end_of_move_fall() {
    END_FALL.with(|c| c.set(true));
}

/// The open move window of a unit (Core p.51). Mode, hexes and heat are the unit's `move_mode`, `hexes_moved` and
/// `movement_heat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveWindow {
    /// MP spent so far this turn, stand attempts included.
    pub paid: u8,
    /// The last hex was entered moving backward (Core p.63: a reversal restarts the count).
    pub backward: bool,
    /// Direction of travel into the current hex, or `NO_DIR`.
    pub entered: u8,
}

/// Seed of a ground search.
#[derive(Clone, Copy, Debug)]
pub struct Seed {
    pub start_idx: usize,
    /// Bit mask of starting facings.
    pub facings: u8,
    /// MP index of the seeds (2 after a stand, else 0); paths store actions from this index.
    pub start_mp: u8,
    /// Largest MP index a path may reach.
    pub budget: u8,
    /// Hexes moved before the search starts, and whether the last step was backward.
    pub hexes: u8,
    pub back: bool,
    pub standing_up: bool,
    /// Walking may step backward; running may not (Core p.45).
    pub backward_ok: bool,
    pub max_elev: i8,
    pub restricted: bool,
}

/// One state per hex, facing and direction of the last step.
#[derive(Clone, Debug, Default)]
pub struct SearchScratch {
    mp: Vec<u8>,
    hexes: Vec<u8>,
    water: Vec<bool>,
    path: Vec<RunPath>,
    buckets: Vec<Vec<(u16, u8, u8, bool)>>,
}

impl SearchScratch {
    fn reset(&mut self, n_states: usize, budget: u8) {
        self.mp.clear();
        self.mp.resize(n_states * 2, u8::MAX);
        self.hexes.clear();
        self.hexes.resize(n_states * 2, 0);
        self.water.clear();
        self.water.resize(n_states * 2, false);
        self.path.clear();
        self.path.resize(n_states * 2, RunPath::default());
        if self.buckets.len() < budget as usize + 1 {
            self.buckets.resize(budget as usize + 1, Vec::new());
        }
        for b in self.buckets.iter_mut() {
            b.clear();
        }
    }

    /// Best path to state `st` (hex * 6 + facing): least MP, then most hexes, then a last step forward. Returns (mp,
    /// hexes, water entered, path); mp `u8::MAX` = unreachable.
    pub fn best(&self, st: usize) -> (u8, u8, bool, RunPath) {
        let (f, b) = (st * 2, st * 2 + 1);
        let pick = if self.mp[b] < self.mp[f] || (self.mp[b] == self.mp[f] && self.mp[b] != u8::MAX && self.hexes[b] > self.hexes[f]) {
            b
        } else {
            f
        };
        (self.mp[pick], self.hexes[pick], self.water[pick], self.path[pick])
    }
}

/// Least MP, ties to more hexes since the last reversal (Core p.63). Enemy hexes cannot be entered; friendly ones can
/// be passed through, and the caller drops occupied end hexes.
pub fn ground_search(board: &Board, mech: &Mech, occupied_enemy: &[bool], seed: &Seed, s: &mut SearchScratch) {
    ground_search_from(board, mech, occupied_enemy, seed, &[(seed.start_idx, seed.start_mp, false)], s);
}

/// `ground_search` from several start hexes at once, each `(hex index, MP already spent, water entered)`;
/// `seed.start_idx` and `start_mp` are unused.
pub fn ground_search_from(board: &Board, mech: &Mech, occupied_enemy: &[bool], seed: &Seed, starts: &[(usize, u8, bool)],
    s: &mut SearchScratch) {
    let n_hexes = board.width as usize * board.height as usize;
    let budget = seed.budget.min(RunPath::MAX_MP);
    s.reset(n_hexes * 6, budget);
    let lo = starts.iter().map(|x| x.1).min().unwrap_or(u8::MAX);
    if lo > budget {
        return;
    }
    let width = board.width as usize;
    let shifts = crate::quad6::shifts(mech);
    for &(start_idx, start_mp, water0) in starts {
        if start_mp > budget {
            continue;
        }
        for facing in 0..6u8 {
            if seed.facings & (1 << facing) == 0 {
                continue;
            }
            let k = (start_idx * 6 + facing as usize) * 2 + usize::from(seed.back);
            if start_mp >= s.mp[k] {
                continue;
            }
            s.mp[k] = start_mp;
            s.hexes[k] = seed.hexes;
            s.water[k] = water0;
            s.path[k] = RunPath::start(seed.standing_up, facing);
            s.buckets[start_mp as usize].push((start_idx as u16, facing | (u8::from(seed.back) << 3), seed.hexes, water0));
        }
    }
    for mp in lo as usize..=budget as usize {
        let mut cursor = 0;
        while cursor < s.buckets[mp].len() {
            let (h16, code, hexes, water) = s.buckets[mp][cursor];
            cursor += 1;
            let h = h16 as usize;
            let fac = code & 7;
            let back = code & 8 != 0;
            let k = (h * 6 + fac as usize) * 2 + usize::from(back);
            if (mp as u8) > s.mp[k] || ((mp as u8) == s.mp[k] && hexes < s.hexes[k]) {
                continue;
            }
            let path = s.path[k];
            let here = Coord::new((h % width) as i16, (h / width) as i16);
            let cur_hex = board.hexes[h];
            let relax = |s: &mut SearchScratch, idx: usize, f: u8, bk: bool, nmp: u8, nh: u8, nw: bool, np: RunPath| {
                let nk = (idx * 6 + f as usize) * 2 + usize::from(bk);
                if nmp < s.mp[nk] || (nmp == s.mp[nk] && nh > s.hexes[nk]) {
                    s.mp[nk] = nmp;
                    s.hexes[nk] = nh;
                    s.water[nk] = nw;
                    s.path[nk] = np;
                    s.buckets[nmp as usize].push((idx as u16, f | (u8::from(bk) << 3), nh, nw));
                }
            };
            if mp < budget as usize {
                for &df in mech.turns_available(mp) {
                    let nf = rotate_facing(fac, df);
                    relax(s, h, nf, back, mp as u8 + 1, hexes, water, path.turn(mp, df));
                }
            }
            // Ahead, behind, then the lateral shifts of a quad.
            for way in 0..2 + shifts.len() {
                let shift = way.checked_sub(2).map(|k| shifts[k]);
                let step_back = shift.map_or(way == 1, |s| s.back);
                if step_back && !seed.backward_ok {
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
                if step_back && !reverse_allowed(board, (here, cur_hex), (next, to), seed.restricted) {
                    continue;
                }
                let Some(cost) = ordinary_step(board, (here, cur_hex), (next, to), seed.max_elev, mech) else { continue };
                let nmp = (mp as u8).saturating_add(cost + if shift.is_some() { crate::quad6::Shift::EXTRA } else { 0 });
                if nmp > budget {
                    continue;
                }
                let nh = if hexes == 0 || back != step_back { 1 } else { hexes + 1 };
                let np = match shift {
                    None if step_back => path.backward(mp),
                    None => path.forward(mp),
                    Some(s) => s.extend(path, mp),
                };
                relax(s, ni, fac, step_back, nmp, nh, water || to.water > 0, np);
            }
        }
    }
}

/// MP limit of the declared mode (Core pp.44-45). Boosters engaged before the move keep working (p.204).
#[inline]
pub fn mode_limit(m: &Mech) -> u8 {
    match m.move_mode {
        MoveMode::Walk => m.effective_walk_mp(),
        MoveMode::Run => crate::boosters::run_limit(m),
        _ => 0,
    }
}

/// Core p.51: two destroyed legs, or one leg and both arms, prevent standing; so does a destroyed gyro (p.98).
#[inline]
pub fn can_attempt_stand(m: &Mech) -> bool {
    if m.is_quad() { return crate::quad6::can_stand(m); }
    if m.is_tripod() && m.all_legs_lost() {return false;}
    let no_limbs = m.internal[LOC_LA] == 0 && m.internal[LOC_RA] == 0 && (m.leg_unusable(LOC_LL) || m.leg_unusable(LOC_RL) || m.is_tripod() && m.leg_unusable(crate::big_meks::CL));
    !no_limbs && !m.has_destroyed_gyro()
}

/// Another living unit stands in `mechs[idx]`'s hex.
#[inline]
pub fn stacked_with(board: &Board, mechs: &[Mech], idx: usize) -> Option<usize> {
    let p = crate::bld6::place(&mechs[idx]);
    // Core p.79: a DFA attacker in the air occupies no hex
    let air = |j: usize| crate::game_rules::on(crate::game_rules::NO_DOMINO_UNDER_DFA) && crate::displace::in_air(&mechs[j]);
    // a unit waiting to walk on is not on the map
    (0..mechs.len()).find(|&j| j != idx && mechs[j].alive && crate::bld6::same_place(board, crate::bld6::place(&mechs[j]), p) && !air(j) && mechs[j].walk_on == 0)
}

/// The menu of an open window: stop, turn in place (1 MP per hexside), or stand (2 MP) and move with the MP left.
/// Entries carry cumulative MP, hexes and heat. Ending in another unit's hex starts a domino effect.
pub fn window_menu(board: &Board, mechs: &[Mech], idx: usize, scratch: &mut MoveScratch, out: &mut Vec<MoveCandidate>) {
    out.clear();
    let m = &mechs[idx];
    let w = m.mwin.expect("window_menu without an open window");
    if crate::bldmove6::walks_on(board, m) {
        crate::bldmove6::window_menu(board, mechs, idx, scratch, out);
        return;
    }
    let left = mode_limit(m).saturating_sub(w.paid);
    let stop = MoveCandidate {
        dest: m.pos,
        facing: m.facing,
        mode: m.move_mode,
        hexes_moved: m.hexes_moved,
        mp_spent: w.paid,
        heat: m.movement_heat,
        attempt_stand: false,
        end_prone: m.prone,
        entered_water: false,
        run_path: RunPath::default(),
        boost: 0, x6: Default::default(),
    };
    out.push(stop);
    if m.is_immobile() || m.stuck {
        return;
    }
    for df in [-1i8, 1, -2, 2, 3] {
        let cost = m.turn_cost(df);
        if cost <= left && (!m.has_destroyed_gyro() || cost == 1) {
            out.push(MoveCandidate { facing: rotate_facing(m.facing, df), mp_spent: w.paid + cost, ..stop });
        }
    }
    if !m.prone || left >= 2 && can_attempt_stand(m) {
        prepare_occupancy(board, mechs, idx, scratch);
        let restricted = m.has_hip_or_leg_level_restriction();
        let start_idx = board.index(m.pos);
        let seed = Seed {
            start_idx,
            facings: if m.prone { 0x3F } else { 1 << m.facing },
            start_mp: if m.prone { 2 } else { 0 },
            budget: left,
            hexes: m.hexes_moved,
            back: w.backward,
            standing_up: m.prone,
            backward_ok: m.move_mode == MoveMode::Walk,
            max_elev: if restricted { 1 } else { 2 },
            restricted,
        };
        ground_search(board, m, &scratch.occupied_enemy, &seed, &mut scratch.ground_paths);
        let n_hexes = board.width as usize * board.height as usize;
        for h in 0..n_hexes {
            if scratch.occupied_any[h] && h != start_idx {
                continue;
            }
            let dest = Coord::new((h % board.width as usize) as i16, (h / board.width as usize) as i16);
            for facing in 0..6u8 {
                let (mp, hexes, water, path) = scratch.ground_paths.best(h * 6 + facing as usize);
                if mp == u8::MAX {
                    continue;
                }
                out.push(MoveCandidate {
                    dest,
                    facing,
                    mode: m.move_mode,
                    hexes_moved: hexes,
                    mp_spent: w.paid + mp,
                    heat: m.movement_heat,
                    attempt_stand: m.prone,
                    end_prone: false,
                    entered_water: water,
                    run_path: path,
                    boost: 0, x6: Default::default(),
                });
            }
        }
        // alternative paths, as in an ordinary move
        if crate::game_rules::on(crate::game_rules::PATHS) {
            let seeds = [(m.move_mode, seed, w.paid, m.movement_heat, 0)];
            crate::move_paths::append(board, m, &scratch.occupied_enemy, &scratch.occupied_any, &seeds, 1, out, None);
        }
    }
    // a unit that fell in another unit's hex must leave it while it can
    if crate::game_rules::on(crate::game_rules::DISPLACEMENT_ORDER) && stacked_with(board, mechs, idx).is_some() && out.iter().any(|c| c.dest != m.pos) {
        let here = m.pos;
        out.retain(|c| c.dest != here);
    }
}

/// Entered hexes in order: (hex, travel direction, backward, MP index of the step).
fn entries(mv: &MoveCandidate, pos: Coord, facing: u8) -> impl Iterator<Item = (Coord, u8, bool, u8)> {
    let mut prev = pos;
    mv.run_path.steps(pos, facing, mv.attempt_stand).map(move |(to, _f, back, slot)| {
        let dir = prev.direction_to(to);
        prev = to;
        (to, dir, back, slot)
    })
}

/// Execute `mv`, a window decision or an ordinary move, then open a window if the unit fell or failed to stand with
/// MP left, else end its move. `paid` = MP spent this turn.
pub fn apply(board: &mut Board, mechs: &mut [Mech], idx: usize, mv: MoveCandidate, rng: &mut Rng, paid: &mut u8) {
    let before = mechs[idx];
    let win = before.mwin;
    let mut seg = mv;
    if let Some(w) = win {
        let entering = ENTERING.with(|c| c.get()); // a walk-on move is no stop
        if !mv.attempt_stand && !entering && !crate::bldmove6::walks_on(board, &before) && (before.prone || mv.dest == before.pos && mv.mp_spent == w.paid) {
            // A stop or a paid prone turn: no terrain checks (Core p.51).
            crate::move_rules::count(crate::move_rules::C_STOP);
            let m = &mut mechs[idx];
            m.facing = mv.facing;
            m.mwin = None;
            *paid = mv.mp_spent;
            end_move(board, mechs, idx, w.entered, rng);
            return;
        }
        if !entering {
            crate::move_rules::count(crate::move_rules::C_CONTINUE);
        }
        seg.mp_spent = mv.mp_spent.saturating_sub(w.paid);
    }
    if win.is_none() && before.prone && seg.mode == MoveMode::Run && seg.dest == before.pos {
        if seg.attempt_stand && seg.mp_spent == 2 && before.effective_walk_mp() >= 2 {
            crate::move_rules::count(crate::move_rules::C_STAND_RUN);
        } else if !seg.attempt_stand && seg.mp_spent > before.effective_walk_mp() {
            crate::move_rules::count(crate::move_rules::C_PRONE_RUN_TURN);
        }
    }
    if !before.alive || before.charge.is_some() {
        crate::combat::apply_move_segment(board, mechs, idx, seg, rng, paid);
        mechs[idx].mwin = None;
        return;
    }
    let mut spent = 0;
    END_FALL.with(|c| c.set(false));
    DROPPED.with(|c| c.set(false));
    let built = board.has_bld();
    if built {
        crate::bldmove6::take_stopped();
    }
    crate::combat::apply_move_segment(board, mechs, idx, seg, rng, &mut spent);
    let end_of_move_fall = END_FALL.with(|c| c.replace(false)) | DROPPED.with(|c| c.replace(false));
    let prior = win.map_or(0, |w| w.paid);
    let total = prior + spent;
    *paid = total;
    let (mut backward, mut entered) = win.map_or((false, NO_DIR), |w| (w.backward, w.entered));
    let after = mechs[idx];
    for (to, dir, back, slot) in entries(&seg, before.pos, before.facing) {
        if slot >= spent {
            break;
        }
        if to == after.pos {
            backward = back;
            entered = dir;
        }
    }
    let m = &mut mechs[idx];
    m.mwin = None;
    if seg.mode == MoveMode::Jump || seg.mode == MoveMode::Stationary {
        end_move(board, mechs, idx, entered, rng);
        return;
    }
    let fell = (after.prone && (!before.prone || mv.attempt_stand)) || built && crate::bldmove6::take_stopped();
    let lost_leg = crate::quad6::legs_lost(&after) > crate::quad6::legs_lost(&before);
    let shortened = board.mines.active() && !after.prone && total < mv.mp_spent && {
        // Before the first step the unit still carries last turn's movement mode.
        let mut initial = before;
        initial.move_mode = seg.mode;
        mode_limit(&after) < mode_limit(&initial) && mode_limit(&after) < mv.mp_spent
    };
    if after.alive
        && (fell || shortened)
        && !end_of_move_fall
        && !lost_leg
        && !after.is_immobile()
        && matches!(after.move_mode, MoveMode::Walk | MoveMode::Run)
        && total < mode_limit(&after)
    {
        m.mwin = Some(MoveWindow { paid: total, backward, entered });
        crate::move_rules::count(crate::move_rules::C_WINDOW);
        return;
    }
    end_move(board, mechs, idx, entered, rng);
}

/// The move is over. A unit still in another unit's hex starts a domino effect in the direction it entered (Core
/// pp.49, 114).
pub fn end_move(board: &mut Board, mechs: &mut [Mech], idx: usize, entered: u8, rng: &mut Rng) {
    let Some(resident) = stacked_with(board, mechs, idx) else { return };
    if !mechs[idx].alive {
        return;
    }
    crate::move_rules::count(crate::move_rules::C_STACK_FALL);
    let dir = if entered < 6 { entered } else { mechs[idx].facing };
    crate::displace::domino(board, mechs, idx, resident, dir, true, rng);
}
