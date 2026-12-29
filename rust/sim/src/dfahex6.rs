//! The hex a death from above displaces its target into, where Core p.80 leaves it to the target's side (switch
//! `DFA_MISS_HEX`, off: `combat::displace_cd` asks it and then calls nothing here): any
//! adjacent hex after a miss; after a hit, one of two equally near hexes if the hex straight on is prohibited. The choice falls
//! inside the Physical Attack Phase: a host that records or replays wraps the phase in `play`.
use crate::combat::cd_prohibited;
use crate::hex::Board;
use crate::mech::Mech;
use std::cell::RefCell;
use std::collections::VecDeque;

/// (Target, direction).
pub type Pick = (usize, u8);
/// The answer of the side of a unit: the unit, the open directions, the automatic one.
pub type Chooser = fn(&Board, &[Mech], usize, &[u8], u8) -> u8;

#[derive(Default)]
struct Play {
    told: Option<VecDeque<Pick>>,
    made: Vec<Pick>,
    chooser: [Option<Chooser>; 2],
}

thread_local! {
    static PLAY: RefCell<Option<Play>> = const { RefCell::new(None) };
}

struct Restore(Option<Play>);
impl Drop for Restore {
    fn drop(&mut self) {
        PLAY.with(|p| p.replace(self.0.take()));
    }
}

/// Runs the phase `f`; returns the choices made in it, in order. `told` gives a recorded phase's choices, `chooser` a side's
/// own policy. Forecasts outside `play` use `best` and are not recorded.
pub fn play<R>(told: Option<Vec<Pick>>, chooser: [Option<Chooser>; 2], f: impl FnOnce() -> R) -> (R, Vec<Pick>) {
    let play = Play { told: told.map(VecDeque::from), made: vec![], chooser };
    let _outer = Restore(PLAY.with(|p| p.replace(Some(play))));
    let r = f();
    let done = PLAY.with(|p| p.replace(None)).unwrap_or_default();
    assert!(done.told.is_none_or(|t| t.is_empty()), "a recorded displacement did not happen");
    (r, done.made)
}

/// Directions nearest the attack's first.
const NEAREST: [u8; 6] = [0, 1, 5, 2, 4, 3];

/// After a miss: the adjacent hexes on the map that are not prohibited (p.47), those nearest direction `dir` first. An
/// occupied hex is open; the domino effect of p.113 follows.
pub fn options(board: &Board, mechs: &[Mech], t: usize, dir: u8) -> Vec<u8> {
    let at = mechs[t].pos;
    NEAREST.iter().map(|o| (dir + o) % 6).filter(|&d| board.in_bounds(at.neighbor(d)) && !cd_prohibited(board, &mechs[t], d)).collect()
}

fn fall(m: &Mech, levels: i32) -> f32 {
    f32::from(m.fall_damage()) * (levels + 1) as f32 + if m.prone { 0.0 } else { 2.5 }
}

/// Expected loss of `t`'s side, in points of damage, if `t` is displaced in direction `d`. No dice.
pub fn loss(board: &Board, mechs: &[Mech], t: usize, d: u8) -> f32 {
    let m = &mechs[t];
    let to = m.pos.neighbor(d);
    if !board.in_bounds(to) {
        return crate::displace::remaining_points(m);
    }
    let drop = i32::from(crate::bld6::floor(board, m)) - i32::from(crate::bld6::floor_at(board, to, crate::bldhit6::arrival(board, m, to)));
    let slides = board.switches.on(crate::equipment_switches::AVALANCHE);
    let mut loss = if drop >= 2 {
        fall(m, drop) + if slides { crate::terrain6::slide_loss_in(board, m, to) } else { 0.0 }
    } else if crate::displace::bare_leg_floods_at(board, m, to) {
        fall(m, 0)
    } else {
        0.0
    };
    loss += crate::bldhit6::displaced_loss(board, m, d);
    let there = |v: &&Mech| v.alive && v.id != m.id && !crate::displace::in_air(v)
        && crate::bld6::same_place(board, crate::bld6::place(v), (to, crate::bldhit6::arrival(board, m, to)));
    if let Some(v) = mechs.iter().find(there) {
        let falls = if v.prone { 0.0 } else { 1.0 - crate::combat::prob_2d6(i32::from(v.piloting) + v.psr_forecast_mod()) };
        loss += falls * fall(v, 0) * if v.team == m.team { 1.0 } else { -1.0 };
    }
    // The points `bot::score_move_candidate_with_ctx` gives the ground a unit ends on.
    let h = board.get(to);
    loss - [0.0, 1.0, 1.8][usize::from(h.shelter(m.prone).min(2))] - 0.45 * f32::from(h.elevation)
}

/// The smallest loss; the automatic hex wins ties.
pub fn best(board: &Board, mechs: &[Mech], t: usize, open: &[u8], automatic: u8) -> u8 {
    let mut at = (automatic, loss(board, mechs, t, automatic));
    for &d in open {
        let l = loss(board, mechs, t, d);
        if l < at.1 - 1e-6 {
            at = (d, l);
        }
    }
    at.0
}

/// After a miss. `automatic` is MegaMek's direction, `held_by`: directions in which a wall has held already. `None`: no hex can
/// take the unit.
pub(crate) fn after_miss(board: &Board, mechs: &[Mech], t: usize, dir: u8, automatic: Option<u8>, held_by: &[u8])
    -> Option<u8> {
    let mut open = options(board, mechs, t, dir);
    open.retain(|d| !held_by.contains(d));
    let auto = automatic.or(open.first().copied())?;
    Some(decide(board, mechs, t, &open, auto))
}

/// After a hit: straight on, or else into the nearest hex that is not prohibited.
pub(crate) fn after_hit(board: &Board, mechs: &[Mech], t: usize, dir: u8, held_by: &[u8]) -> Option<u8> {
    let legal = |o: &u8| !held_by.contains(&((dir + o) % 6)) && !cd_prohibited(board, &mechs[t], (dir + o) % 6);
    for near in [&NEAREST[..1], &NEAREST[1..3], &NEAREST[3..5], &NEAREST[5..]] {
        let open: Vec<u8> = near.iter().filter(|o| legal(o)).map(|o| (dir + o) % 6).collect();
        if let Some(&first) = open.first() {
            return Some(decide(board, mechs, t, &open, first));
        }
    }
    None
}

fn decide(board: &Board, mechs: &[Mech], t: usize, open: &[u8], auto: u8) -> u8 {
    if open.len() < 2 {
        return auto;
    }
    let (told, chooser) = PLAY.with(|p| match p.borrow_mut().as_mut() {
        None => (None, None),
        Some(p) => (
            p.told.as_mut().map(|q| q.pop_front().expect("no recorded displacement")),
            p.chooser[usize::from(mechs[t].team & 1)],
        ),
    });
    let d = match (told, chooser) {
        (Some((unit, d)), _) => {
            assert_eq!(unit, t, "the recorded displacement is another unit's");
            d
        }
        (None, Some(f)) => f(board, mechs, t, open, auto),
        (None, None) => best(board, mechs, t, open, auto),
    };
    assert!(open.contains(&d), "unit {t} cannot be displaced in direction {d}");
    PLAY.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            p.made.push((t, d));
        }
    });
    d
}

/// The trace line of one choice.
pub fn line(round: u32, (t, d): Pick) -> String {
    format!("DH {round} {t} {d}")
}

/// The recorded choices of one round, for `play`.
pub fn recorded(trace: &str, round: u32) -> Vec<Pick> {
    let rows = trace.lines().filter_map(|l| Some((l, l.strip_prefix("DH ")?)));
    rows.filter_map(|(l, r)| {
        let f: Vec<u32> = r.split(' ').map(|x| x.parse().unwrap_or_else(|_| panic!("bad line: {l}"))).collect();
        assert!(f.len() == 3 && f[2] < 6, "bad line: {l}");
        (f[0] == round).then_some((f[1] as usize, f[2] as u8))
    }).collect()
}
