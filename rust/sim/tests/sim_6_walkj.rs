//! A jump onto the map starts in the water of its entry hex (Core pp.50, 224; reading WALKON-J1), and Minimum
//! Movement enters a hex that costs more than the Running MP (p.49; reading WALKON-M1).
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{launch_mp, MoveCandidate, MoveScratch};
use bot_sim::rng::Rng;
use bot_sim::equipment_switches::{EquipmentSwitches, BOOSTED_WALK_ON};
use bot_sim::{boosters, combat, map_entry, movement};

const SOUTH: i16 = 11;

/// Waits south of a flat 12 x 12 board with four jets, one in each side torso and leg.
fn waiting() -> Mech {
    let mut m = Mech::from_template(0, 0, 1);
    for loc in 0..8 {
        for s in m.crits[loc].iter_mut().filter(|s| **s == CritSlot::JumpJet) {
            *s = CritSlot::Inert;
        }
    }
    for loc in [LOC_LT, LOC_RT, LOC_LL, LOC_RL] {
        // The actuators keep their four slots of a leg; what followed them makes room.
        if m.is_leg(loc) {
            m.crit_counts[loc] = 4;
        }
        m.push_crit(loc, CritSlot::JumpJet);
    }
    m.active_jump_jets = 4;
    (m.walk_on, m.pos, m.facing) = (3, Coord::new(6, SOUTH), 0);
    m
}

/// `depth(x)`: the water of the edge hex in column x.
fn board(depth: impl Fn(i16) -> u8) -> Board {
    let mut b = Board::new_flat(12, SOUTH + 1);
    for e in map_entry::edge_hexes(&b, 2) {
        b.get_mut(e).water = depth(e.x);
    }
    b
}

fn menu(b: &Board, mechs: &[Mech]) -> Vec<MoveCandidate> {
    let (mut scratch, mut out) = (MoveScratch::default(), vec![]);
    map_entry::menu(b, mechs, 0, &mut scratch, &mut out);
    out
}

fn jumps(b: &Board, m: &Mech) -> Vec<MoveCandidate> {
    menu(b, &[*m]).into_iter().filter(|c| c.mode == MoveMode::Jump).collect()
}

fn farthest(depth: u8) -> Option<u8> {
    jumps(&board(|_| depth), &waiting()).iter().map(|c| c.mp_spent).max()
}

#[test]
fn legs_in_depth_1_give_no_jump() {
    assert_eq!([0, 1].map(|d| farthest(d)), [Some(4), Some(2)]);
}

#[test]
fn no_jump_out_of_depth_2() {
    assert_eq!([2, 3].map(|d| farthest(d)), [None, None]);
}

#[test]
fn the_entry_hex_is_one_the_jump_can_start_from() {
    let m = waiting();
    // Only column 8 is dry: longer jumps start there, though wet hexes at the same distance come first.
    for depth in [1, 2] {
        let b = board(|x| if x == 8 { 0 } else { depth });
        let menu = jumps(&b, &m);
        let mut long = 0;
        for c in &menu {
            let (e, facing) = map_entry::origin(&b, &m, c).expect("every entry has its hex");
            assert_eq!((e.distance(c.dest) + 1, facing), (i32::from(c.mp_spent), c.facing));
            assert!(launch_mp(&m, b.get(e)) >= c.mp_spent, "{e:?} is too deep for {} MP", c.mp_spent);
            if c.mp_spent > 2 {
                assert_eq!(e.x, 8);
                long += 1;
            }
        }
        assert!(long > 0);
        // The case itself: a landing hex three hexes from the dry hex and from a wet one.
        let shared = menu.iter().find(|c| {
            c.mp_spent == 4 && map_entry::edge_hexes(&b, 2).iter().any(|e| e.x < 8 && e.distance(c.dest) == 3)
        });
        assert!(shared.is_some(), "depth {depth}");
    }
}

/// Without jets, with `walk` Walking MP.
fn slow(walk: u8) -> Mech {
    let mut m = waiting();
    for loc in 0..8 {
        for s in m.crits[loc].iter_mut().filter(|s| **s == CritSlot::JumpJet) {
            *s = CritSlot::Inert;
        }
    }
    (m.active_jump_jets, m.base_walk) = (0, walk);
    m
}

fn edge(change: impl Fn(&mut bot_sim::hex::Hex)) -> Board {
    let mut b = Board::new_flat(12, SOUTH + 1);
    for e in map_entry::edge_hexes(&b, 2) {
        change(b.get_mut(e));
    }
    b
}

fn play(b: &mut Board, m: Mech, mv: MoveCandidate, rng: &mut Rng) -> (Mech, u8) {
    let (mut mechs, mut paid) = (vec![m], 0);
    combat::apply_move_recorded(b, &mut mechs, 0, mv, rng, &mut paid);
    (mechs[0], paid)
}

fn no_entry(menu: &[MoveCandidate]) -> bool {
    menu.len() == 1 && menu[0].mode == MoveMode::Stationary
}

#[test]
fn walking_1_enters_heavy_woods() {
    let (mut b, m) = (edge(|h| h.woods = 2), slow(1));
    let mut other = slow(4);
    (other.id, other.walk_on, other.pos) = (1, 0, Coord::new(3, SOUTH));
    let menu = menu(&b, &[m, other]);
    assert_eq!(menu.len(), 11 * 6, "each free edge hex, each facing");
    for (i, c) in menu.iter().enumerate() {
        assert!(!menu[..i].contains(c) && c.dest != other.pos && c.dest.y == SOUTH);
        assert_eq!((c.mode, c.hexes_moved, c.mp_spent, c.heat), (MoveMode::Run, 1, 3, 2));
        let (now, paid) = play(&mut b, m, *c, &mut Rng::new(1));
        assert_eq!((now.walk_on, now.pos, now.facing, paid), (0, c.dest, c.facing, 3));
        assert_eq!((now.move_mode, now.hexes_moved, now.movement_heat), (MoveMode::Run, 1, 2));
        assert!(now.alive && !now.prone && now.used_minimum_movement && now.mwin.is_none());
    }
}

#[test]
fn a_hex_within_the_running_mp_gets_no_second_entry() {
    let b = edge(|h| h.woods = 1);
    for walk in 1..5 {
        let m = slow(walk);
        let menu = menu(&b, &[m]);
        assert!(!no_entry(&menu) && menu.iter().all(|c| c.mp_spent <= m.effective_run_mp()), "Walking {walk}");
    }
}

#[test]
fn a_fall_in_the_water_ends_a_minimum_entry() {
    let (mut b, m) = (edge(|h| h.water = 2), slow(1)); // 1 + 2 MP: the step is from a hex of the same depth (Core p.224)
    let menu = menu(&b, &[m]);
    assert!(menu.len() == 12 * 6 && menu.iter().all(|c| c.mp_spent == 3 && c.entered_water));
    let (mut stood, mut fell) = (0, 0);
    for seed in 1..200 {
        let (now, paid) = play(&mut b, m, menu[0], &mut Rng::new(seed));
        assert_eq!((now.walk_on, now.pos, paid), (0, menu[0].dest, 3));
        assert!(now.mwin.is_none(), "no MP are left after the fall");
        *(if now.prone { &mut fell } else { &mut stood }) += 1;
    }
    assert!(stood > 0 && fell > 0);
}

#[test]
fn a_failed_booster_leaves_the_minimum_entry() {
    // Walking 2, Running 3, with MASC 4; every edge hex costs 4.
    let mut b = edge(|h| (h.woods, h.rough) = (2, true));
    let mut m = slow(2);
    m.boosters[0].works = true;
    assert!(menu(&b, &[m]).iter().all(|c| c.boost == 0), "no booster on entry without the switch");
    b.switches = EquipmentSwitches::of(BOOSTED_WALK_ON);
    let plot = menu(&b, &[m]);
    let of = |boost: u8| plot.iter().filter(|c| c.boost == boost).count();
    assert_eq!((of(boosters::MASC), of(0)), (12 * 6, 12 * 6), "with MASC, or all plain MP without its roll");
    let boosted = *plot.iter().find(|c| c.boost == boosters::MASC).unwrap();
    let mut rng = (1..200_000).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 2 && r.roll_2d6() < 8
    }).expect("no such dice");
    let (failed, _) = play(&mut b, m, boosted, &mut rng);
    assert!(failed.walk_on != 0 && failed.run_only);
    let again = menu(&b, &[failed]);
    assert!(again.len() == 12 * 6 && again.iter().all(|c| c.boost == 0 && c.mp_spent == 4));
    let (now, paid) = play(&mut b, failed, again[0], &mut rng);
    assert_eq!((now.walk_on, now.pos, paid), (0, again[0].dest, 4));
    assert!(now.alive && now.used_minimum_movement && now.mwin.is_none() && !now.mid_move());
}

/// `run_only` of a unit that still waits outside, without the switch: main's menu made into runs, as in release 0.1.3.
#[test]
fn a_declared_run_onto_the_map_is_mains() {
    let mut b = board(|_| 0);
    let m = waiting();
    let mut again = m;
    again.run_only = true;
    assert_eq!(menu(&b, &[again]), menu(&b, &[m]), "the entry menu does not ask for it");
    let all = |b: &Board, m: Mech| {
        let (mut scratch, mut out) = (MoveScratch::default(), vec![]);
        movement::enumerate_moves(b, &[m], 0, &mut scratch, &mut out);
        out
    };
    let runs: Vec<MoveCandidate> = all(&b, m).into_iter().filter(|c| c.mode != MoveMode::Jump && !c.run_path.has_backward())
        .map(|c| MoveCandidate { mode: MoveMode::Run, heat: 2, ..c }).collect();
    assert_eq!(all(&b, again), runs);
    // With the switch it is the second choice after a failed booster: runs only, and none that a walk makes better.
    b.switches = EquipmentSwitches::of(BOOSTED_WALK_ON);
    assert!(menu(&b, &[again]).iter().all(|c| c.mode == MoveMode::Run));
}
