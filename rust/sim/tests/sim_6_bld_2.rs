//! U2: ground entry, Destroy Check, collapse around the mover, rubble (Core pp.46, 110, 122, 131-133, 136-137, 224).
use bot_sim::bld6::{BRIDGE, CASTLE_BRIAN, CIVILIAN, DECK, GROUND, HARDENED, HEAVY, INSIDE, LIGHT, ROOF, UNDER, WALL};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::x6::{Bld, Span};
use bot_sim::{bldmove6, boosters, combat};

/// Hex 03rr; the units face north, to row - 1.
fn at(row: i16) -> Coord {
    Coord::new(2, row - 1)
}

fn put(b: &mut Board, row: i16, class: u8, levels: u8) {
    *b.bld_mut(at(row)) = Bld { class, levels, ..Default::default() };
}

fn board(buildings: &[(i16, u8, u8)]) -> Board {
    let mut b = Board::new_flat(5, 8);
    buildings.iter().for_each(|&(row, class, levels)| put(&mut b, row, class, levels));
    b
}

fn unit(tons: u8, walk: u8, row: i16, facing: u8, stand: u8) -> Mech {
    let mut m = Mech::from_template(0, 0, 3);
    (m.tonnage, m.base_walk, m.piloting, m.active_jump_jets) = (tons, walk, 5, 0);
    m.has_tsm = false;
    m.boosters = Default::default();
    (m.pos, m.facing) = (at(row), facing);
    m.x6_mut().stand = stand;
    m.armor = [30; 11];
    m.armor[LOC_HD] = 9;
    m.max_armor = m.armor;
    m
}

fn lost(m: &Mech) -> u32 {
    let of = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(x, y)| u32::from(x - y)).sum::<u32>();
    of(&m.max_armor, &m.armor) + of(&m.max_internal, &m.internal)
}

/// Dice whose first totals are these.
fn dice(want: &[u8]) -> Rng {
    (1..9_000_000).map(Rng::new).find(|r| {
        let mut r = *r;
        want.iter().all(|w| r.roll_2d6() == *w)
    }).expect("no such dice")
}

fn next(rng: &Rng) -> u8 {
    let mut r = *rng;
    r.roll_2d6()
}

fn menu(b: &Board, mechs: &[Mech]) -> Vec<MoveCandidate> {
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(b, mechs, 0, s, &mut out));
    out
}

/// The cheapest standing ground move of unit 0 to this row that ends with `facing` and `stand`, no roll failed on purpose.
fn to(b: &Board, mechs: &[Mech], row: i16, facing: u8, stand: u8) -> Option<MoveCandidate> {
    menu(b, mechs).into_iter()
        .filter(|c| (c.dest, c.facing, c.x6().stand) == (at(row), facing, stand) && c.mode != MoveMode::Jump && !c.end_prone
            && !c.run_path.careful() && c.run_path.fails() == 0)
        .min_by_key(|c| c.mp_spent)
}

fn go(b: &mut Board, mechs: &mut [Mech], mv: MoveCandidate, rng: &mut Rng) -> u8 {
    let mut paid = 0;
    combat::apply_move_recorded(b, mechs, 0, mv, rng, &mut paid);
    paid
}

/// The Archer of F0.1 to F0.3: from row 3 into a Heavy building at row 2.
fn archer(levels: u8, rolls: &[u8]) -> (Board, Mech, u8, Rng) {
    let mut b = board(&[(2, HEAVY, levels)]);
    let mut u = [unit(70, 4, 3, 0, GROUND)];
    let mv = to(&b, &u, 2, 0, INSIDE).expect("p.132");
    assert_eq!((mv.mp_spent, mv.hexes_moved), (2, 1));
    let mut rng = dice(rolls);
    let paid = go(&mut b, &mut u, mv, &mut rng);
    (b, u[0], paid, rng)
}

#[test]
fn f0_1_to_f0_3_the_entry_roll() {
    let (b, m, paid, rng) = archer(2, &[6, 11]);
    assert_eq!((m.pos, m.x6().stand, paid, next(&rng)), (at(2), INSIDE, 2, 11), "6 against 5 + 1, no Destroy Check");
    assert_eq!(b.bld(at(2)).class, HEAVY);
    let (b, m, _, rng) = archer(2, &[5, 9, 3]);
    assert_eq!((m.pos, m.prone, lost(&m), next(&rng)), (at(2), false, 0, 3), "p.133: a failure is no fall");
    assert_eq!(b.bld(at(2)).class, HEAVY, "9 against 10");
    let (b, m, paid, _) = archer(3, &[5, 10, 6, 8]);
    assert_eq!((m.pos, m.prone, m.x6().stand, lost(&m), paid), (at(2), false, GROUND, 7, 2));
    assert_eq!((m.armor[LOC_RT], m.armor[LOC_LT]), (25, 28), "p.137: groups of 5 and 2 from the front");
    assert!(b.get(at(2)).rubble && b.bld(at(2)).class == 0);
}

#[test]
fn bld_n1_a_new_path_after_the_collapse() {
    let (b, m, paid, _) = archer(3, &[5, 10, 6, 8]);
    let w = m.mwin.expect("reading BLD-N1");
    assert_eq!((w.paid, m.effective_walk_mp() - w.paid), (paid, 2));
    let all = menu(&b, &[m]);
    assert!(all.iter().all(|c| c.mode == MoveMode::Walk && c.mp_spent <= 4 && !c.attempt_stand));
    assert!(all.iter().any(|c| c.dest == at(2) && c.mp_spent == 2 && !c.end_prone), "stop");
    let mut b = b;
    let mut u = [m];
    let on_ward = to(&b, &u, 1, 0, GROUND).expect("one hex on");
    assert_eq!((on_ward.mp_spent, on_ward.hexes_moved), (3, 2));
    assert_eq!(go(&mut b, &mut u, on_ward, &mut Rng::new(1)), 3);
    assert_eq!((u[0].pos, u[0].hexes_moved, u[0].mwin.is_none()), (at(1), 2, true));
}

/// Core pp.49, 133. The interrupted run is still passing through a friend's hex.
/// MegaMek checks stacking on the last step, including a turn or a voluntary drop.
#[test]
fn occupied_rubble_after_a_collapse() {
    let mut b = board(&[(4, LIGHT, 2)]);
    b.get_mut(at(3)).rough = true;
    let mut u = [unit(70, 4, 5, 0, GROUND), unit(55, 5, 4, 0, INSIDE)];
    u[0].prone = true;
    u[1].id = 1;
    let through = to(&b, &u, 3, 0, GROUND).unwrap();
    assert_eq!((through.mode, through.mp_spent), (MoveMode::Run, 6));
    // Stand, miss the entry roll, destroy the building.
    assert_eq!(go(&mut b, &mut u, through, &mut dice(&[10, 4, 8])), 4);
    let m = u[0];
    assert_eq!((m.pos, m.facing, m.prone, m.mwin.unwrap().paid), (at(4), 0, false, 4));
    assert!(b.get(at(4)).rubble && u[1].pos == m.pos);
    let alone = menu(&b, &[m]);
    assert!(alone.iter().any(|c| c.dest == m.pos && c.facing == 5 && c.end_prone && c.mp_spent == 6));
    let choices = menu(&b, &u);
    assert!(choices.iter().all(|c| c.dest != m.pos), "cannot end the run on the resident");
    let onward = to(&b, &u, 3, 0, GROUND).unwrap();
    assert_eq!(onward.mp_spent, 6);
    let mut blocked = b.clone();
    for dir in 0..6 { blocked.get_mut(m.pos.neighbor(dir)).impassable = true; }
    let trapped = menu(&blocked, &u);
    assert_eq!(trapped.len(), 1);
    assert_eq!((trapped[0].dest, trapped[0].mp_spent, trapped[0].end_prone), (m.pos, 4, false));
    assert_eq!(go(&mut b, &mut u, onward, &mut Rng::new(1)), 6);
    assert_eq!((u[0].pos, u[1].pos, u[0].mwin), (at(3), at(4), None));
}

#[test]
fn f0_4_who_may_enter() {
    let enters = |tons: u8, class: u8, tsm: bool| {
        let mut m = unit(tons, 4, 3, 0, GROUND);
        (m.has_tsm, m.heat) = (tsm, if tsm { 9 } else { 0 });
        to(&board(&[(2, class, 2)]), &[m], 2, 0, INSIDE).is_some()
    };
    for (tons, weight) in [(20, 1), (35, 1), (40, 2), (55, 2), (60, 3), (75, 3), (80, 4), (100, 4)] {
        for (need, class) in [(1, LIGHT), (2, bot_sim::bld6::MEDIUM), (3, HEAVY), (4, HARDENED)] {
            assert_eq!(enters(tons, class, false), weight >= need, "p.131, {tons} t, class {class}");
            assert_eq!(enters(tons, class, true), weight + 1 >= need, "p.133, {tons} t, class {class}, myomer active");
        }
        assert!(!enters(tons, CASTLE_BRIAN, true), "p.133");
        assert!(enters(tons, CIVILIAN, false), "p.132");
    }
    let mut b = board(&[(2, HEAVY, 1)]);
    b.bld_mut(at(2)).kind = WALL;
    assert!(!menu(&b, &[unit(100, 4, 3, 0, GROUND)]).iter().any(|c| c.dest == at(2)), "p.131: no way into or onto a wall");
}

fn careful(b: &Board, m: Mech) -> Vec<MoveCandidate> {
    menu(b, &[m]).into_iter().filter(|c| c.run_path.careful()).collect()
}

#[test]
fn f5_1_to_f5_4_careful_entry() {
    let b = board(&[(2, HARDENED, 2)]);
    let all = careful(&b, unit(55, 5, 3, 0, GROUND));
    assert_eq!(all.len(), 1);
    let c = all[0];
    assert_eq!((c.mode, c.mp_spent, c.hexes_moved, c.heat, c.run_path.fails()), (MoveMode::Run, 8, 1, 2, 0));
    let (mut b2, mut u, mut rng) = (b.clone(), [unit(55, 5, 3, 0, GROUND)], dice(&[2, 12]));
    go(&mut b2, &mut u, c, &mut rng);
    assert_eq!((u[0].pos, u[0].x6().stand, u[0].hexes_moved, next(&rng)), (at(2), INSIDE, 1, 2), "no dice");
    assert!(u[0].mwin.is_none());
    assert!(careful(&b, unit(55, 5, 3, 1, GROUND)).is_empty(), "F5.2: not faced");
    let mut prone = unit(55, 5, 3, 0, GROUND);
    prone.prone = true;
    assert!(careful(&b, prone).is_empty(), "F5.2");
    let mut step = b.clone();
    step.get_mut(at(2)).elevation = 1;
    assert!(careful(&step, unit(55, 1, 3, 0, GROUND)).is_empty(), "F5.3: 3 MP against Running 2, no minimum movement (p.133)");
    assert_eq!(careful(&b, unit(55, 1, 3, 0, GROUND)).len(), 1);
    for class in [CASTLE_BRIAN, CIVILIAN] {
        assert!(careful(&board(&[(2, class, 2)]), unit(100, 5, 3, 0, GROUND)).is_empty());
    }
    let mut high = b.clone();
    high.get_mut(at(2)).elevation = 2;
    assert_eq!(careful(&high, unit(55, 2, 3, 0, GROUND)).len(), 0, "4 MP against Running 3");
    assert_eq!(careful(&high, unit(55, 3, 3, 0, GROUND)).len(), 1);
}

/// p.133 (rules.md:3438): any 'Mech "facing that hex and adjacent to it"; reading BLD-M2 bars only the deck from which a step reaches
/// the roof (level with it or one above).
#[test]
fn careful_entry_from_a_deck() {
    let from = |deck: u8, levels: u8| {
        let mut b = board(&[(2, HARDENED, levels)]);
        b.get_mut(at(3)).water = 1;
        *b.bld_mut(at(3)) = Bld { class: HARDENED, kind: BRIDGE, deck, ..Default::default() };
        *b.spans_mut() = vec![Span { original: vec![at(3)], destroyed: vec![] }];
        b
    };
    let m = unit(55, 5, 3, 0, DECK);
    let b = from(0, 3);
    let all = careful(&b, m);
    assert_eq!(all.iter().map(|c| (c.dest, c.x6().stand, c.mp_spent)).collect::<Vec<_>>(), [(at(2), INSIDE, 8)]);
    let (mut b2, mut u, mut rng) = (b, [m], dice(&[2, 12]));
    go(&mut b2, &mut u, all[0], &mut rng);
    assert_eq!((u[0].pos, u[0].x6().stand, b2.bld(at(2)).class, next(&rng)), (at(2), INSIDE, HARDENED, 2), "no dice");
    for (deck, levels, open) in [(1, 1, false), (2, 1, false), (1, 2, true)] {
        assert_eq!(!careful(&from(deck, levels), m).is_empty(), open, "deck {deck}, roof {levels}");
    }
    let roof = unit(55, 5, 3, 0, ROOF);
    assert!(careful(&board(&[(3, HARDENED, 1), (2, HARDENED, 3)]), roof).is_empty(), "p.134 (:3462): never from a roof");
}

#[test]
fn careful_entry_with_a_booster_that_pays_for_it() {
    let mut b = board(&[(2, HARDENED, 2)]);
    b.get_mut(at(2)).elevation = 2;
    let mut m = unit(55, 2, 3, 0, GROUND);
    m.boosters[0].works = true;
    let all = careful(&b, m);
    assert_eq!(all.iter().map(|c| (c.mp_spent, c.boost)).collect::<Vec<_>>(), [(4, boosters::MASC)]);
}

#[test]
fn bld_m1_a_careful_entry_passes_after_another_failed_roll() {
    let mut b = board(&[(2, HARDENED, 2)]);
    let mut u = [unit(55, 5, 3, 0, GROUND)];
    u[0].gyro_hits = 1;
    let c = careful(&b, u[0])[0];
    go(&mut b, &mut u, c, &mut dice(&[2]));
    assert_eq!((u[0].pos, u[0].prone, u[0].x6().stand), (at(2), true, INSIDE), "p.113: the roll for the run, after the move");
    assert_eq!(b.bld(at(2)).class, HARDENED, "reading BLD-M1: no Destroy Check");
}

#[test]
fn f5_5_failing_on_purpose_building_by_building() {
    let mut b = board(&[(2, LIGHT, 3)]);
    let mut u = [unit(100, 3, 3, 0, GROUND)];
    let row = |c: &MoveCandidate, r: i16| c.dest == at(r) && c.facing == 0 && c.mode == MoveMode::Walk && !c.end_prone;
    let c = menu(&b, &u).into_iter().find(|c| row(c, 2) && c.run_path.fails() != 0).expect("p.133");
    let paid = go(&mut b, &mut u, c, &mut dice(&[7, 6]));
    assert_eq!((paid, lost(&u[0]), u[0].pos), (2, 4, at(2)), "a Destroy Check of 7 at once, 4 points");
    assert!(b.get(at(2)).rubble && u[0].mwin.is_some_and(|w| w.paid == 2));
    // Two buildings on the way: four orders.
    let b = board(&[(2, LIGHT, 3), (1, LIGHT, 3)]);
    let masks: std::collections::BTreeSet<u16> = menu(&b, &[unit(100, 4, 3, 0, GROUND)]).iter()
        .filter(|c| row(c, 1) && c.mp_spent == 4 && c.hexes_moved == 2).map(|c| c.run_path.fails()).collect();
    assert_eq!(masks.len(), 4);
    assert_eq!(masks.iter().fold(0, |a, m| a | m).count_ones(), 2);
}

/// A backward step from row 3 into the building in row 2, `rise` levels up.
fn backing(class: u8, levels: u8, rise: i8, rolls: &[u8]) -> (Board, Mech, Rng) {
    let mut b = board(&[(2, class, levels)]);
    b.get_mut(at(2)).elevation = rise;
    let mut u = [unit(55, 5, 3, 3, GROUND)];
    let mv = to(&b, &u, 2, 3, INSIDE).unwrap();
    assert_eq!(mv.mp_spent, 3);
    let mut rng = dice(rolls);
    assert_eq!(go(&mut b, &mut u, mv, &mut rng), 3);
    (b, u[0], rng)
}

#[test]
fn bld_q1_a_failed_climb_leaves_the_building_alone() {
    // Owner, 22 Dec: it falls in the lower hex (p.46) and has never entered the upper one.
    for class in [CIVILIAN, LIGHT] {
        let (b, m, _) = backing(class, 2, 1, &[4]);
        assert_eq!((m.pos, m.prone, m.x6().stand, lost(&m)), (at(3), true, GROUND, 6), "the fall alone, class {class}");
        assert_eq!((b.bld(at(2)).class, b.get(at(2)).rubble), (class, false));
    }
    let (_, m, rng) = backing(LIGHT, 2, 1, &[5, 6, 9]);
    assert_eq!((m.pos, m.prone, m.x6().stand, next(&rng)), (at(2), false, INSIDE, 9), "up, then the entry roll");
}

#[test]
fn bld_q1_a_failed_step_down_has_entered() {
    let (b, m, _) = backing(CIVILIAN, 2, -1, &[4]);
    assert_eq!((m.pos, m.prone, m.x6().stand, b.bld(at(2)).class), (at(2), true, GROUND, 0), "p.132: a civilian one comes down");
    let mut gone = [0; 2];
    for seed in (1..400).filter(|&s| Rng::new(s).roll_2d6() < 5) {
        let mut b = board(&[(2, LIGHT, 1)]);
        b.get_mut(at(2)).elevation = -1;
        let mut u = [unit(55, 5, 3, 3, GROUND)];
        let mv = to(&b, &u, 2, 3, INSIDE).unwrap();
        go(&mut b, &mut u, mv, &mut Rng::new(seed));
        assert_eq!((u[0].pos, u[0].prone, lost(&u[0])), (at(2), true, 6), "p.46: no level more; Level 1 does not fall on it");
        gone[usize::from(b.get(at(2)).rubble)] += 1;
    }
    assert!(gone[0] > 5 && gone[1] > 10, "p.133: the entry roll has failed, a Destroy Check at 7: {gone:?}");
}

/// p.46 (rules.md:598): it falls in the lower hex, the deck. p.134 (:3474): it has moved onto it, so the deck is weighed; the fall comes
/// first (p.137, :3630).
#[test]
fn a_fall_onto_a_deck_is_weighed() {
    let mut gone = [0; 2];
    for seed in (1..600).filter(|&s| Rng::new(s).roll_2d6() < 5) {
        let mut b = board(&[]);
        (b.get_mut(at(3)).elevation, b.get_mut(at(2)).water) = (1, 1);
        *b.bld_mut(at(2)) = Bld { class: bot_sim::bld6::MEDIUM, kind: BRIDGE, deck: 0, ..Default::default() };
        *b.spans_mut() = vec![Span { original: vec![at(2)], destroyed: vec![] }];
        let mut u = [unit(100, 5, 3, 3, GROUND)];
        let mv = to(&b, &u, 2, 3, DECK).expect("p.46: one level down, backward");
        assert_eq!(mv.mode, MoveMode::Walk);
        go(&mut b, &mut u, mv, &mut Rng::new(seed));
        let fell = b.bld(at(2)).class == 0;
        assert_eq!((u[0].pos, u[0].prone, u[0].x6().stand), (at(2), true, if fell { GROUND } else { DECK }));
        // 10 on the deck; then one level into Depth 1, 20 halved (p.115).
        // Or a critical hit through the armour has ended it with its third engine hit: the rest is not dealt.
        assert!(lost(&u[0]) >= if fell { 20 } else { 10 } || !u[0].alive && u[0].engine_hits >= 3,
            "seed {seed}: lost {}, deck fell {fell}, armour {:?}, alive {}, engine {}, pilot {}", lost(&u[0]), u[0].armor, u[0].alive, u[0].engine_hits, u[0].pilot_hits);
        gone[usize::from(fell)] += 1;
    }
    assert!(gone[0] > 3 && gone[1] > 2 * gone[0], "two classes over: 9 with +4, 30 of 36: {gone:?}");
}

/// p.99 (rules.md:2420, see p.110): one roll for a leg, however many of its actuators are hit. The unit on the roof falls on the one that
/// broke the building and pushes it into the next, which breaks too: its injuries there are rolled for once, not once for each collapse.
#[test]
fn one_roll_for_a_leg_in_two_collapses() {
    let mut town = board(&[(3, LIGHT, 3)]);
    for dir in 0..6 {
        *town.bld_mut(at(3).neighbor(dir)) = Bld { class: LIGHT, levels: 7, ..Default::default() };
    }
    *town.bld_mut(at(4)) = Bld::default();
    let mut above = unit(55, 4, 3, 0, ROOF);
    (above.id, above.team) = (1, 1);
    let mut start = [unit(100, 4, 4, 0, GROUND), above];
    (start[0].armor[LOC_LL], start[0].armor[LOC_RL]) = (0, 0);
    let mv = menu(&town, &start).into_iter().find(|c| (c.dest, c.facing, c.mode, c.end_prone) == (at(3), 0, MoveMode::Walk, false)
        && c.x6().stand == INSIDE && c.run_path.fails() != 0).expect("p.133");
    let mut seen = 0;
    for seed in 1..6000 {
        let (mut b, mut u) = (town.clone(), start);
        bot_sim::move_rules::roll_log_start();
        go(&mut b, &mut u, mv, &mut Rng::new(seed));
        let rolls = bot_sim::move_rules::roll_log_take().into_iter().filter(|r| r.0 == b'P' && r.1 == 0).count();
        let m = &u[0];
        let hits = m.gyro_hits + m.leg_hip_hit.iter().map(|&h| u8::from(h)).sum::<u8>() + m.leg_upper_lower_hits.iter().sum::<u8>();
        // The entry fails on purpose, without a roll; the push has one, at +2 (p.116).
        assert!(rolls <= 1 + usize::from(hits), "seed {seed}: {rolls} rolls for {hits} injuries");
        seen += usize::from(hits > 0 && rolls > 1 && m.pos != at(3) && b.get(m.pos).rubble);
    }
    assert!(seen > 10, "{seen}");
}

#[test]
fn ter_r5_what_stands_beside_the_building_adds_up() {
    // p.47, owner 22 Dec: "all modifiers (including Piloting Skill Rolls required) are cumulative".
    let mp = |woods: u8, rough: bool, rubble: bool| {
        let mut b = board(&[(2, LIGHT, 2)]);
        let h = b.get_mut(at(2));
        (h.woods, h.rough, h.rubble) = (woods, rough, rubble);
        to(&b, &[unit(55, 5, 3, 0, GROUND)], 2, 0, INSIDE).unwrap().mp_spent
    };
    assert_eq!([mp(0, false, false), mp(1, false, false), mp(2, false, false), mp(0, true, false), mp(1, true, true)], [2, 3, 4, 3, 4]);
    let enter = |rolls: &[u8]| {
        let mut b = board(&[(2, LIGHT, 1)]);
        (b.get_mut(at(2)).rubble, b.get_mut(at(2)).rough) = (true, true);
        let mut u = [unit(55, 5, 3, 0, GROUND)];
        let mv = to(&b, &u, 2, 0, INSIDE).unwrap();
        let mut rng = dice(rolls);
        go(&mut b, &mut u, mv, &mut rng);
        (u[0].prone, b.bld(at(2)).class, next(&rng))
    };
    assert_eq!(enter(&[5, 6, 11]), (false, LIGHT, 11), "the rubble at 5, then the entry at 6");
    assert_eq!(enter(&[5, 5, 7, 11]), (false, 0, 11), "the entry fails, a Destroy Check at 7; no roll for the rubble it makes (p.136)");
    assert!(enter(&[4]).0, "p.113: a fall in the hex");
    let b = {
        let mut b = board(&[(2, LIGHT, 1)]);
        (b.get_mut(at(2)).rubble, b.get_mut(at(2)).rough) = (true, true);
        b
    };
    let u = [unit(55, 5, 3, 0, GROUND)];
    let r = bldmove6::risk(&b, &u, &u[0], &to(&b, &u, 2, 0, INSIDE).unwrap());
    let holds = 30.0 / 36.0 * 26.0 / 36.0;
    assert!((r.collapse - (1.0 - holds) * 21.0 / 36.0).abs() < 1e-5, "p.133: either roll fails the entry: {}", r.collapse);
}

#[test]
fn a_civilian_building_falls_without_dice_and_does_not_stop_the_move() {
    let mut b = board(&[(2, CIVILIAN, 4)]);
    let mut u = [unit(55, 5, 3, 0, GROUND)];
    let mv = to(&b, &u, 1, 0, GROUND).unwrap();
    assert_eq!(mv.mp_spent, 3, "p.132");
    let mut rng = dice(&[2, 3]);
    go(&mut b, &mut u, mv, &mut rng);
    assert_eq!((u[0].pos, u[0].mwin.is_none(), lost(&u[0]), next(&rng)), (at(1), true, 0, 2));
    assert!(b.get(at(2)).rubble, "p.136: four levels");
}

#[test]
fn the_wreck_of_a_building_falls_on_everyone_in_it() {
    let mut gone = 0;
    for seed in 1..200 {
        let mut b = board(&[(2, LIGHT, 3)]);
        let mut above = unit(55, 4, 2, 0, ROOF);
        (above.id, above.team) = (1, 1);
        let mut u = [unit(70, 4, 3, 0, GROUND), above];
        let mv = to(&b, &u, 2, 0, INSIDE).expect("p.132: one inside, one on the roof");
        go(&mut b, &mut u, mv, &mut Rng::new(seed));
        if b.get(at(2)).rubble {
            gone += 1;
            assert!(u[1].prone && u[1].x6().stand == GROUND && lost(&u[1]) >= 24, "p.137: it falls three levels");
            assert_ne!(u[0].pos, u[1].pos);
            assert!(lost(&u[0]) >= 4, "p.137: the collapse first");
        } else {
            assert_eq!((u[1].x6().stand, u[1].pos), (ROOF, at(2)));
        }
    }
    assert!(gone > 10, "{gone}");
}

#[test]
fn rubble_asks_for_a_roll() {
    for with_building in [false, true] {
        let mut b = if with_building { board(&[(8, HEAVY, 2)]) } else { board(&[]) };
        (b.get_mut(at(2)).rubble, b.get_mut(at(2)).rough) = (true, true);
        for (roll, falls) in [(4, true), (5, false)] {
            let mut u = [unit(55, 5, 3, 0, GROUND)];
            let mv = to(&b, &u, 1, 0, GROUND).filter(|c| c.mp_spent == 3).expect("through the rubble");
            go(&mut b.clone(), &mut u, mv, &mut dice(&[roll]));
            assert_eq!((u[0].pos, u[0].prone), if falls { (at(2), true) } else { (at(1), false) }, "p.122, roll {roll}");
        }
    }
}

#[test]
fn c4b_the_roll_for_twenty_points_waits_for_the_end_of_the_phase() {
    let b = board(&[(2, HEAVY, 5)]);
    let u = [unit(100, 3, 3, 0, GROUND), unit(55, 5, 7, 0, GROUND)];
    let mv = to(&b, &u, 2, 0, INSIDE).unwrap();
    let end = |roll: u8, last: bool| {
        let mut v = u;
        v[1].moved_this_turn = last;
        // 21 points: groups of 5, 5, 5, 5 and 1
        let mut b = b.clone();
        go(&mut b, &mut v, mv, &mut dice(&[5, 10, 6, 8, 6, 8, 6]));
        assert_eq!((lost(&v[0]), v[0].prone, v[0].damage_taken_this_phase, v[0].mid_move()), (21, false, 21, true), "it may go on");
        let stop = menu(&b, &v).into_iter().filter(|c| (c.dest, c.facing) == (v[0].pos, v[0].facing) && !c.end_prone).min_by_key(|c| c.mp_spent).unwrap();
        go(&mut b, &mut v, stop, &mut dice(&[roll]));
        assert!(v[0].prone || (lost(&v[0]), v[0].damage_taken_this_phase) == (21, if last { 0 } else { 21 }));
        v[0].prone
    };
    assert_eq!([end(5, true), end(6, true), end(5, false)], [true, false, false], "p.110: 5 + 1, after the last move");
}

#[test]
fn quads_shift_into_a_building() {
    let mut m = unit(70, 5, 3, 0, GROUND);
    m.x6_mut().entity_kind = bot_sim::x6::QUAD;
    let side = m.pos.neighbor(1);
    let mut b = board(&[(8, HEAVY, 2)]);
    *b.bld_mut(side) = Bld { class: HEAVY, levels: 2, ..Default::default() };
    let c = menu(&b, &[m]).into_iter()
        .find(|c| c.dest == side && c.facing == 0 && c.hexes_moved == 1 && c.mode == MoveMode::Walk && c.run_path.fails() != 0 && c.mp_spent == 3)
        .expect("p.238: a shift costs 1 MP more, and forces an entry");
    let mut u = [m];
    let mut rng = dice(&[9, 12]);
    go(&mut b, &mut u, c, &mut rng);
    assert_eq!((u[0].pos, u[0].facing, u[0].x6().stand, next(&rng)), (side, 0, INSIDE, 12), "one Destroy Check, 9 against 10");
}

#[test]
fn walking_onto_the_map_into_a_building() {
    let mut b = Board::new_flat(5, 8);
    for x in 0..5 {
        *b.bld_mut(Coord::new(x, 7)) = Bld { class: HEAVY, levels: 3, ..Default::default() };
    }
    let mut light = unit(55, 5, 8, 0, GROUND);
    light.walk_on = 3;
    assert!(menu(&b, &[light]).iter().all(|c| c.mode == MoveMode::Stationary), "fix 0160: no way in");
    let mut u = [unit(70, 5, 8, 0, GROUND)];
    u[0].walk_on = 3;
    let mv = menu(&b, &u).into_iter().find(|c| c.dest == at(8) && c.hexes_moved == 1 && c.mp_spent == 2 && c.run_path.fails() == 1)
        .expect("p.224");
    go(&mut b, &mut u, mv, &mut dice(&[10, 6, 8]));
    assert_eq!((u[0].pos, u[0].walk_on, lost(&u[0])), (at(8), 0, 7));
    assert!(b.get(at(8)).rubble && u[0].mwin.is_some());
}

#[test]
fn the_values_agree_with_the_resolver() {
    let b = board(&[(2, HEAVY, 3)]);
    let u = [unit(70, 4, 3, 0, GROUND)];
    let mv = to(&b, &u, 2, 0, INSIDE).unwrap();
    let r = bldmove6::risk(&b, &u, &u[0], &mv);
    let hits = (1..=3000).filter(|&seed| {
        let (mut b, mut u) = (b.clone(), u);
        go(&mut b, &mut u, mv, &mut Rng::new(seed));
        b.get(at(2)).rubble
    }).count() as f32 / 3000.0;
    assert!((r.collapse - 10.0 / 36.0 * 6.0 / 36.0).abs() < 1e-5, "5 + 1 failed, then 10 or more");
    assert!((r.collapse - hits).abs() < 0.02, "{hits}");
    assert!(r.cost > 0.0);
    let on_purpose = MoveCandidate { run_path: mv.run_path.with_fails(1), ..mv };
    assert!(bldmove6::quick(&b, &u, &u[0], &on_purpose) > r.cost);
    let mut enemy = unit(100, 4, 2, 0, ROOF);
    (enemy.id, enemy.team) = (1, 1);
    assert!(bldmove6::quick(&b, &[u[0], enemy], &u[0], &on_purpose) < 0.0, "worth it with an enemy on the roof");
}

#[test]
fn over_and_under_a_bridge() {
    let mut b = board(&[(8, HEAVY, 2)]);
    *b.bld_mut(at(2)) = Bld { class: HEAVY, kind: BRIDGE, deck: 2, ..Default::default() };
    *b.spans_mut() = vec![Span { original: vec![at(2)], destroyed: vec![] }];
    let u = [unit(55, 5, 3, 0, GROUND)];
    let (deck, under) = (to(&b, &u, 2, 0, DECK).unwrap(), to(&b, &u, 2, 0, UNDER).unwrap());
    assert_eq!((deck.mp_spent, under.mp_spent), (3, 1), "p.53");
    assert_eq!((deck.run_path.under(), under.run_path.under()), (0, 1));
    for (c, stand) in [(deck, DECK), (under, UNDER)] {
        let mut v = u;
        go(&mut b.clone(), &mut v, c, &mut Rng::new(1));
        assert_eq!((v[0].pos, v[0].x6().stand), (at(2), stand));
    }
    b.bld_mut(at(2)).deck = 1;
    assert!(to(&b, &u, 2, 0, UNDER).is_none() && to(&b, &u, 2, 0, DECK).is_some(), "p.53: too low to pass under");
    // BLD-M2: from the deck onto the roof beside it, not into the building.
    b.get_mut(at(2)).water = 1;
    put(&mut b, 1, HEAVY, 1);
    let on_deck = [unit(70, 5, 2, 0, DECK)];
    assert_eq!(to(&b, &on_deck, 1, 0, ROOF).map(|c| c.mp_spent), Some(1));
    assert!(to(&b, &on_deck, 1, 0, INSIDE).is_none_or(|c| c.mp_spent > 2), "only by way of the bank");
}

/// p.77 (rules.md:1578), p.78 (:1600): a charge asks for the MP to enter the target's hex; p.53 (:804): that hex may be entered under the
/// deck. The choice of the way over or under it is told by the target's own hex alone. (The bridge's case of `who_may_charge_an_occupant`.)
#[test]
fn a_charge_at_a_unit_under_a_bridge() {
    let charges = |deck: u8, stand: u8| {
        let mut b = board(&[]);
        *b.bld_mut(at(2)) = Bld { class: HEAVY, kind: BRIDGE, deck, ..Default::default() };
        *b.spans_mut() = vec![Span { original: vec![at(2)], destroyed: vec![] }];
        let mut foe = unit(70, 4, 2, 3, stand);
        (foe.id, foe.team, foe.moved_this_turn) = (1, 1, true);
        let u = [unit(70, 5, 5, 0, GROUND), foe];
        let all: Vec<MoveCandidate> = menu(&b, &u).into_iter().filter(|c| c.run_path.attack() == Some((bot_sim::charge_dfa::CHARGE, 1))).collect();
        let mut keys = std::collections::HashSet::new();
        assert!(all.iter().all(|c| keys.insert(c.key())), "none twice");
        all
    };
    let all = charges(2, UNDER);
    assert!(all.iter().any(|c| (c.dest, c.facing, c.hexes_moved, c.mp_spent) == (at(3), 0, 3, 3)), "straight ahead, three hexes: {}", all.len());
    assert!(charges(2, DECK).is_empty(), "p.77: two levels up");
    assert!(!charges(1, DECK).is_empty(), "one level up");
}

#[test]
fn wind_is_removed_only_indoors_and_only_from_the_roll_that_is_there() {
    let mut b = board(&[(2, LIGHT, 2)]);
    let mut m = unit(55, 5, 3, 0, GROUND);
    m.weather.balance = 2;
    m.weather.wind_psr = 1;
    let mv = to(&b, &[m], 2, 0, INSIDE).unwrap();
    let mut ms = [m];
    go(&mut b, &mut ms, mv, &mut dice(&[7, 12]));
    assert_eq!(b.bld(at(2)).class, LIGHT, "5 + 1 entry + 1 non-wind weather");
    assert_eq!(ms[0].psr_forecast_mod(), 1);
    ms[0].x6_mut().stand = ROOF;
    assert_eq!(ms[0].psr_forecast_mod(), 2);
}
