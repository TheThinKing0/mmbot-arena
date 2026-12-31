//! What the piloting rolls of a move cost on average (Core pp.45-51, 113-117), for the planners' ranking of moves. Switched on by the
//! bots' own search plans; without it they charge the same for every roll, whatever its odds.
//!
//! The move is carried out on a copy of the unit by the code of the game itself, with every roll noted instead of thrown: once with
//! all rolls passed, then once for each roll with that one failed. So the rolls, their target numbers, their order and the fall
//! that each failure brings are those of the game, and nothing here lists them again. A failed roll ends the move, so later rolls
//! count by the chance of getting that far.
use crate::combat::prob_2d6;
use crate::hex::Board;
use crate::mech::{Mech, MoveMode};
use crate::movement::MoveCandidate;
use crate::rng::Rng;
use std::cell::RefCell;

crate::thread_number! {
    static ON: u8 = 0;
    /// The rolls of this thread are noted, not thrown.
    static WATCHING: bool = false;
}

/// Sets this thread's price: 0 off, 1 the rolls of a move, 2 also the roll for standing up next turn of a unit that ends its move prone.
/// Returns the one it had. The search plan sets it (`search_plan::swap`).
pub fn swap(v: u8) -> u8 { ON.replace(v) }
/// The price in force. BOT_FALLS=0 keeps it off whatever the plans say: the same charge for every roll, as before 0.1.3.
pub fn on() -> u8 {
    static KEPT_OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    match ON.get() { 0 => 0, v => if *KEPT_OFF.get_or_init(|| std::env::var("BOT_FALLS").as_deref() == Ok("0")) { 0 } else { v } }
}

/// A roll of a move: its chance to fail, and the damage and the levels of the fall if it does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Roll { pub fails: f32, pub damage: f32, pub levels: u8 }

#[derive(Default)]
struct Watch { seen: usize, failing: usize, chances: Vec<f32>, fall: Option<(u32, u8)> }
thread_local! { static WATCH: RefCell<Watch> = RefCell::default(); }

#[inline]
pub(crate) fn watching() -> bool { WATCHING.get() }

/// A roll with this target number (`None`: it fails for sure) while the thread is watched: the answer it gets.
pub(crate) fn note_roll(tn: Option<i32>) -> bool {
    WATCH.with(|w| {
        let w = &mut *w.borrow_mut();
        let k = w.seen;
        w.seen += 1;
        if k == w.chances.len() { w.chances.push(tn.map_or(1.0, |n| 1.0 - prob_2d6(n))); }
        k != w.failing
    })
}
/// The first fall while the thread is watched.
pub(crate) fn note_fall(damage: u32, levels: u8) {
    WATCH.with(|w| { w.borrow_mut().fall.get_or_insert((damage, levels)); });
}

fn play(board: &mut Board, mechs: &[Mech], idx: usize, mv: MoveCandidate, failing: usize) {
    WATCH.with(|w| { let w = &mut *w.borrow_mut(); (w.seen, w.failing, w.fall) = (0, failing, None); });
    // The others matter for a hex to walk on from, a target, a pod's line of sight and the hex where a move ends.
    let mut all = mechs.to_vec();
    let mut paid = 0;
    crate::combat::apply_move_recorded(board, &mut all, idx, mv, &mut Rng::new(0), &mut paid);
}

/// The rolls of `mv` in order. What a structure on the way does is not among them (`bldmove6::price`), nor are those that MASC and
/// the supercharger make (`boosters::weigh`).
pub fn rolls(board: &Board, mechs: &[Mech], idx: usize, mv: &MoveCandidate, out: &mut Vec<Roll>) {
    out.clear();
    if has_rolls(board, &mechs[idx], mv, None) { note_rolls(board, mechs, idx, mv, out); }
}

/// Most moves have none. `known`: `path_psrs` of the move, which does not depend on its boosters, if the caller has it.
fn has_rolls(board: &Board, m: &Mech, mv: &MoveCandidate, known: Option<u8>) -> bool {
    m.alive && mv.mode != MoveMode::Stationary && (mv.attempt_stand || mv.entered_water
        || known.unwrap_or_else(|| crate::move_paths::path_psrs(board, m, mv)) != 0
        || mv.mode != MoveMode::Walk && (m.gyro_hits > 0 || m.legs_forcing_running_psr() > 0 || m.legs_forcing_landing_psr() > 0))
}

fn note_rolls(board: &Board, mechs: &[Mech], idx: usize, mv: &MoveCandidate, out: &mut Vec<Roll>) {
    let mv = MoveCandidate { boost: 0, ..*mv };
    struct Off(bool);
    impl Drop for Off { fn drop(&mut self) { WATCHING.set(self.0); } }
    let _off = Off(WATCHING.replace(true));
    WATCH.with(|w| w.borrow_mut().chances.clear());
    // Share plain terrain once for the whole forecast. Plain movement
    // never writes the board. Start afresh only where a rule can change it.
    let mut trial = board.clone();
    play(&mut trial, mechs, idx, mv, usize::MAX);
    let chances = WATCH.with(|w| std::mem::take(&mut w.borrow_mut().chances));
    for (k, &fails) in chances.iter().enumerate() {
        if board.has_bld() || board.switches.on(crate::equipment_switches::AVALANCHE) {
            trial = board.clone();
        }
        play(&mut trial, mechs, idx, mv, k);
        let (damage, levels) = WATCH.with(|w| w.borrow().fall).unwrap_or_default();
        out.push(Roll { fails, damage: damage as f32, levels });
    }
}

/// The first failed check ends the selected route. A later check can
/// contribute only after all earlier checks succeeded.
pub fn first_failure(reach: &mut f32, fails: f32) -> f32 {
    let probability = *reach * fails;
    *reach *= 1.0 - fails;
    probability
}

/// Expected loss from the rolls of `mv`, in points of damage.
pub fn price(board: &Board, mechs: &[Mech], idx: usize, mv: &MoveCandidate) -> f32 {
    price_known(board, mechs, idx, mv, None)
}

fn price_known(board: &Board, mechs: &[Mech], idx: usize, mv: &MoveCandidate, known: Option<u8>) -> f32 {
    if !has_rolls(board, &mechs[idx], mv, known) { return 0.0; }
    thread_local! { static ROLLS: RefCell<Vec<Roll>> = const { RefCell::new(Vec::new()) }; }
    ROLLS.with(|r| {
        let r = &mut *r.borrow_mut();
        r.clear();
        note_rolls(board, mechs, idx, mv, r);
        if r.is_empty() { return 0.0; }
        let m = &mechs[idx];
        let worth = crate::displace::remaining_points(m);
        let mut there = 1.0;
        r.iter().map(|x| { let p = first_failure(&mut there, x.fails); p * (x.damage + crate::boosters::fall_loss_from(m, worth, x.levels)) }).sum()
    })
}

/// What a planner takes off the score of `mv` for its rolls and for the ground on its way, or `None` if the price is off. `point`:
/// the planner's price of a point of damage; `flat`: what it charges for one roll with the price off. That charge stays for the
/// harm of magma and hazardous liquid, and for a fall without a roll, in which a leg floods as well.
pub fn charge(board: &Board, mechs: &[Mech], idx: usize, mv: &MoveCandidate, point: f32, flat: f32) -> Option<f32> {
    if on() == 0 { return None; }
    let m = &mechs[idx];
    let (certain, hurts) = crate::move_paths::path_look(board, m, mv);
    let rolls = if certain >= crate::move_paths::CERTAIN_FALL { flat * f32::from(certain) } else { point * price_known(board, mechs, idx, mv, Some(certain)) };
    let later = if on() > 1 && mv.end_prone { point * standing_up(board, m, mv) } else { 0.0 };
    Some(rolls + later + flat * f32::from(crate::ground::price_known(board, m, mv, hurts)))
}

/// Expected loss from the roll for standing up next turn, where `mv` leaves the unit prone: the roll of `attempt_stand` in that hex.
/// Lying there meanwhile has its own price. The 2 MP of standing up, and that a failed attempt can be repeated, are not counted.
fn standing_up(board: &Board, m: &Mech, mv: &MoveCandidate) -> f32 {
    let mut down = *m;
    (down.pos, down.facing, down.prone, down.mwin, down.walk_on) = (mv.dest, mv.facing, true, None, 0);
    let stand = MoveCandidate { mode: MoveMode::Walk, hexes_moved: 0, mp_spent: 2, attempt_stand: true, end_prone: false, entered_water: false,
        run_path: Default::default(), boost: 0, heat: 1, x6: crate::x6::MoveX6 { stand: mv.x6().stand, ..Default::default() }, ..*mv };
    crate::bldhit6::put(&mut down, (mv.dest, mv.x6().stand));
    price(board, std::slice::from_ref(&down), 0, &stand)
}

#[test]
fn trial_terrain_is_shared_until_written() {
    use crate::hex::Coord;
    let b = Board::new_flat(16, 17);
    let mut trial = b.clone();
    assert_eq!(b.hexes.as_ptr(), trial.hexes.as_ptr());
    trial.get_mut(Coord::new(0, 0)).elevation = 1;
    assert_ne!(b.hexes.as_ptr(), trial.hexes.as_ptr());
    assert_eq!(b.get(Coord::new(0, 0)).elevation, 0);
}

#[cfg(test)]
#[path = "fall_risk_checks.rs"]
mod fall_risk_checks;
