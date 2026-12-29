//! Menus of moves made on this thread, for the next position that differs only out of the unit's reach. The simulated rounds of a
//! decision ask for the menu of the same unit again and again, while one other unit stands somewhere else.
//!
//! A menu before its charges and deaths from above (`movement::own_moves`) depends on the unit, the board, the rules in force and the
//! hexes that others hold where the unit could come. All four are compared in full: a hit is the menu that would be made.
use crate::hex::{Board, Coord};
use crate::mech::Mech;
use crate::movement::MoveCandidate;

pub(crate) type Rules = (u16, u32, u32, crate::game_rules::RulesOptions, bool);
/// Where another unit is, whether a move may end there, and whether the way through it is closed.
type Held = (Coord, bool, bool);

struct Menu {
    /// Its hexes are shared with the board in play: the comparison is as a rule one of two addresses.
    board: Board,
    rules: Rules,
    unit: Mech,
    held: Vec<Held>,
    moves: Vec<MoveCandidate>,
    charges: Vec<MoveCandidate>,
}

#[derive(Default)]
struct Memo {
    menus: Vec<Menu>,
    /// The next one to be replaced once there are `MOST`.
    next: usize,
    held: Vec<Held>,
}
/// About 30 KiB each.
const MOST: usize = 64;

thread_local! { static MEMO: std::cell::RefCell<Memo> = std::cell::RefCell::default(); }

pub(crate) fn rules() -> Rules {
    (crate::move_rules::current_mask(), crate::attack_rules::current_mask(), crate::game_rules::mask(), crate::game_rules::options(), crate::attack_rules::no_cap())
}

/// Every field is named: a new one of `Board` must be compared here too. All count for every answer kept by it, also those that no
/// answer reads today (missiles in flight, the sheets of other units: only scores ask for them). The sheets are compared by their
/// address: a copy of a board shares them.
pub(crate) fn same_board(a: &Board, b: &Board) -> bool {
    let Board { width, height, hexes, switches, x6, sight_round, incoming, hex_lines, floating_crits, encounter, bystanders } = a;
    let same = |x: &Option<Sheets>, y: &Option<Sheets>| match (x, y) {
        (None, None) => true,
        (Some(x), Some(y)) => std::sync::Arc::ptr_eq(x, y),
        _ => false,
    };
    *width == b.width && *height == b.height && *switches == b.switches && *floating_crits == b.floating_crits && *sight_round == b.sight_round
        && *hexes == b.hexes && *x6 == b.x6 && *incoming == b.incoming && *hex_lines == b.hex_lines
        && same(encounter, &b.encounter) && same(bystanders, &b.bystanders)
}
type Sheets = std::sync::Arc<crate::other_targets::round::Encounter>;

/// Fills `moves` and `charges` with a menu that was kept, or returns false. `reach` is the most MP the unit has in any mode;
/// `taken` and `closed`: hexes where its move may not end, and those that it may not pass through.
pub(crate) fn menu(board: &Board, mechs: &[Mech], idx: usize, reach: u8, (taken, closed): (&[bool], &[bool]), moves: &mut Vec<MoveCandidate>,
    charges: &mut Vec<MoveCandidate>) -> bool {
    let m = &mechs[idx];
    MEMO.with(|memo| {
        let memo = &mut *memo.borrow_mut();
        // A charge looks one hex further than the unit walks.
        memo.held.clear();
        memo.held.extend(mechs.iter().enumerate().filter(|&(i, o)| i != idx && crate::displace::occupies_ground(o)
            && o.pos.distance(m.pos) <= i32::from(reach) + 1).map(|(_, o)| { let at = board.index(o.pos); (o.pos, taken[at], closed[at]) }));
        let rules = rules();
        let Some(kept) = memo.menus.iter().find(|k| k.unit.pos == m.pos && k.unit.facing == m.facing && k.held == memo.held && k.unit == *m
            && k.rules == rules && same_board(&k.board, board)) else { return false };
        moves.clone_from(&kept.moves);
        charges.clone_from(&kept.charges);
        true
    })
}

/// Keeps what was made after `menu` found nothing.
pub(crate) fn keep(board: &Board, m: &Mech, moves: &[MoveCandidate], charges: &[MoveCandidate]) {
    MEMO.with(|memo| {
        let memo = &mut *memo.borrow_mut();
        if memo.menus.len() < MOST {
            memo.menus.push(Menu { board: board.clone(), rules: rules(), unit: *m, held: memo.held.clone(), moves: moves.to_vec(), charges: charges.to_vec() });
            return;
        }
        let old = &mut memo.menus[memo.next];
        memo.next = (memo.next + 1) % MOST;
        (old.board, old.rules, old.unit) = (board.clone(), rules(), *m);
        old.held.clone_from(&memo.held);
        for (to, from) in [(&mut old.moves, moves), (&mut old.charges, charges)] {
            to.clear();
            to.extend_from_slice(from);
        }
    });
}
