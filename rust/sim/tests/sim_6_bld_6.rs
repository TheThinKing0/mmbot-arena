//! U6 and U8: physical attacks at structures and occupants; charges, deaths from above, pushes, domino effects and falls into
//! buildings, castles and walls (Core pp.76-83, 113-116, 131-137). Fixture rows of BUILDINGS_SPEC section 5 by their number.
use bot_sim::bld6::{BRIDGE, CASTLE_BRIAN, CIVILIAN, DECK, GROUND, HARDENED, HEAVY, INSIDE, LIGHT, MEDIUM, ROOF, UNDER, WALL};
use bot_sim::bldhit6::{self, points, target_mod};
use bot_sim::bot;
use bot_sim::charge_dfa;
use bot_sim::combat::{self, PhysTable, PhysicalDeclaration, PhysicalKind};
use bot_sim::displace::{displace, push_to_hit};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::x6::{Bld, PhysicalX6};
use bot_sim::{alternating_turns, move_rules, phase_history};

fn at(row: i16) -> Coord {
    Coord::new(2, row - 1)
}

fn bld(class: u8, kind: u8, levels: u8) -> Bld {
    Bld { class, kind, levels, ..Default::default() }
}

/// One column, north up, the structure in row 2.
fn board(b: Bld) -> Board {
    let mut board = Board::new_flat(5, 8);
    *board.bld_mut(at(2)) = b;
    board
}

fn unit(id: u8, tons: u8, row: i16, facing: u8, stand: u8) -> Mech {
    let mut m = Mech::from_template(id, id, 3);
    (m.tonnage, m.pos, m.facing) = (tons, at(row), facing);
    m.x6_mut().stand = stand;
    m.armor = [100; 11];
    m.max_armor = m.armor;
    m.piloting = 5;
    m
}

fn lost(m: &Mech) -> u32 {
    let of = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(x, y)| u32::from(x - y)).sum::<u32>();
    of(&m.max_armor, &m.armor) + of(&m.max_internal, &m.internal)
}

fn attack(kind: PhysicalKind) -> PhysicalDeclaration {
    PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind, physical_twist: 0, table: PhysTable::Full, x6: PhysicalX6::default() }
}

/// The structure in row 2, straight ahead of a unit in row 3 that faces north.
fn at_structure(kind: PhysicalKind, x6: PhysicalX6) -> PhysicalDeclaration {
    PhysicalDeclaration { target_idx: 0, x6: PhysicalX6 { toward: 1, ..x6 }, ..attack(kind) }
}

/// Every outcome over many dice: (board, units, piloting rolls).
fn games(b: &Board, m: &[Mech], d: &[PhysicalDeclaration]) -> Vec<(Board, Vec<Mech>, Vec<(u8, i32)>)> {
    (0..400).map(|seed| {
        let (mut b, mut m) = (b.clone(), m.to_vec());
        move_rules::roll_log_start();
        combat::resolve_physical_phase(&mut b, &mut m, d, &mut Rng::new(seed));
        let rolls = move_rules::roll_log_take().into_iter().filter(|r| r.0 == b'P').map(|r| (r.1, r.2)).collect();
        assert!((0..b.hexes.len()).all(|i| b.bld_at(i).doomed == 0), "nothing stays marked after a phase");
        for (i, x) in m.iter().enumerate() {
            assert!(m[i + 1..].iter().all(|y| !x.alive || !y.alive || !bot_sim::bld6::same_place(&b, bot_sim::bld6::place(x), bot_sim::bld6::place(y))));
            assert!(x.x6().stand == GROUND || b.bld(x.pos).class != 0, "seed {seed}: unit {i} stands on nothing");
        }
        (b, m, rolls)
    }).collect()
}

#[test]
fn modifiers_of_a_target_in_a_building() {
    for (levels, prone, stand, blow, charge) in [(1, false, INSIDE, 1, 0), (2, false, INSIDE, 2, 2), (1, true, INSIDE, 2, 2), (2, false, ROOF, 0, 0)] {
        let b = board(bld(HEAVY, 0, levels));
        let mut t = unit(1, 100, 2, 3, stand);
        t.prone = prone;
        assert_eq!((target_mod(&b, &t, false), target_mod(&b, &t, true)), (blow, charge), "{levels} levels, prone {prone}, stand {stand}");
    }
    let (a, t) = (unit(0, 70, 3, 0, GROUND), unit(1, 100, 2, 3, INSIDE));
    let tn = |levels| push_to_hit(&board(bld(HEAVY, 0, levels)), &a, &t).unwrap();
    assert_eq!((tn(2) - 4, tn(1) - 4), (2, 1), "p.83: a push too");
}

#[test]
fn f11_7_a_kick_strikes_the_building() {
    let b = board(bld(LIGHT, 0, 1));
    let m = [unit(0, 55, 3, 0, GROUND), unit(1, 100, 2, 3, INSIDE)];
    assert_eq!(combat::kick_to_hit(&b, &m[0], &m[1]), Some(5));
    let all = games(&b, &m, &[attack(PhysicalKind::Kick)]);
    assert!(all.iter().all(|g| lost(&g.1[1]) == 0 && g.2.iter().all(|r| r.0 == 0)), "p.136: neither damage nor a roll for the target");
    let razed = all.iter().filter(|g| g.0.bld(at(2)).class == 0).count();
    // 30/36 to hit, 21/36 to destroy.
    assert!((140..=250).contains(&razed), "{razed}");
    assert!(all.iter().all(|g| (g.0.bld(at(2)).class == 0) == g.0.get(at(2)).rubble));
}

#[test]
fn attacks_on_a_structure() {
    let b = board(bld(LIGHT, 0, 2));
    let mut m = vec![unit(0, 100, 3, 0, GROUND), unit(1, 100, 7, 3, GROUND)];
    let punch = at_structure(PhysicalKind::PunchRight, PhysicalX6::default());
    assert_eq!(points(&b, &m[0], &punch), Some(10), "F13.4");
    assert_eq!(points(&b, &m[0], &at_structure(PhysicalKind::PunchBoth, PhysicalX6::default())), Some(20));
    assert_eq!(points(&b, &m[0], &at_structure(PhysicalKind::Kick, PhysicalX6::default())), Some(20));
    assert_eq!(points(&b, &m[0], &PhysicalDeclaration { table: PhysTable::Punch, ..punch }), None);
    assert_eq!(points(&b, &m[0], &at_structure(PhysicalKind::Push, PhysicalX6::default())), None);
    let razed = games(&b, &m, &[punch]).iter().filter(|g| g.0.bld(at(2)).class == 0).count();
    assert!((190..=280).contains(&razed), "p.135: always hits, 21/36 to destroy: {razed}");
    assert!(alternating_turns::physical_turn_eligible(&b, &m, 0) && !alternating_turns::physical_turn_eligible(&b, &m, 1));
    for d in bldhit6::options(&b, &m[0], 0) {
        assert_eq!(bldhit6::check(&b, 0, &m[0], &d), Ok(()), "{d:?}");
        assert_eq!((d.x6().structure(m[0].pos), d.x6().toward), (Some(at(2)), 1));
    }
    m[0].arm_fired_this_turn[1] = true;
    assert_eq!(points(&b, &m[0], &punch), None, "p.82");
    let below = [unit(0, 20, 3, 0, GROUND)];
    assert!(games(&b, &below, &[punch]).iter().all(|g| g.0.bld(at(2)).class == LIGHT), "2 points are below the Threshold");
}

/// Reading BLD-N3, MegaMek's rule. Ground level of the structure over the attacker's feet, its levels; kick, punch, club.
#[test]
fn bld_n3_what_reaches_a_structure() {
    let mut a = unit(0, 100, 3, 0, GROUND);
    a.melee_weapon[1] = MeleeWeapon::Hatchet;
    let reach = |b: &Board| [PhysicalKind::Kick, PhysicalKind::PunchRight, PhysicalKind::MeleeRight]
        .map(|kind| points(b, &a, &at_structure(kind, PhysicalX6::default())).is_some());
    for (ground, levels, want) in [(0, 1, [true, false, true]), (0, 2, [true, true, true]), (1, 1, [false, true, true]), (2, 1, [false; 3]),
        (-1, 1, [false; 3]), (-1, 2, [true, false, true]), (-1, 3, [true, true, true])] {
        let mut b = board(bld(LIGHT, 0, levels));
        b.get_mut(at(2)).elevation = ground;
        assert_eq!(reach(&b), want, "ground {ground}, {levels} levels");
    }
    for (deck, want) in [(1, [false, true, true]), (2, [false; 3])] {
        assert_eq!(reach(&board(Bld { class: LIGHT, kind: BRIDGE, deck, ..Default::default() })), want, "a deck at Level {deck}");
    }
}

fn entries(b: &Board, m: &[Mech], kind: u8) -> Vec<MoveCandidate> {
    let mut m = m.to_vec();
    m[1].moved_this_turn = true;
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(b, &m, 0, s, &mut out));
    out.retain(|c| c.run_path.attack() == Some((kind, 1)));
    out
}

#[test]
fn who_may_charge_an_occupant() {
    let may = |b: Bld, tons, from: u8, to: u8| {
        let mut board = board(b);
        if from == ROOF {
            *board.bld_mut(at(3)) = bld(HEAVY, 0, b.levels);
        }
        !entries(&board, &[unit(0, tons, 3, 0, from), unit(1, 100, 2, 3, to)], charge_dfa::CHARGE).is_empty()
    };
    assert!(may(bld(HEAVY, 0, 3), 70, GROUND, INSIDE), "F11.1");
    assert!(!may(bld(HEAVY, 0, 3), 55, GROUND, INSIDE), "F11.3");
    assert!(may(bld(MEDIUM, 0, 3), 55, GROUND, INSIDE));
    assert!(!may(bld(CASTLE_BRIAN, 0, 3), 100, GROUND, INSIDE), "p.133");
    assert!(!may(bld(HEAVY, 0, 1), 70, GROUND, ROOF), "p.134: not onto a roof");
    assert!(!may(bld(HEAVY, 0, 1), 70, ROOF, INSIDE), "p.134: not from a roof to the inside");
    assert!(may(bld(HEAVY, 0, 2), 70, ROOF, ROOF));
}

/// The units after their charge or death from above has been declared.
fn declared(b: &Board, m: &[Mech], kind: u8) -> (Board, Vec<Mech>) {
    let c = entries(b, m, kind).into_iter().next().expect("an entry");
    let (mut b, mut m) = (b.clone(), m.to_vec());
    m[1].moved_this_turn = true;
    combat::apply_move(&mut b, &mut m, 0, c, &mut Rng::new(1));
    (b, m)
}

#[test]
fn f11_1_the_charger_brings_the_building_down() {
    let (b, m) = declared(&board(bld(HEAVY, 0, 3)), &[unit(0, 70, 3, 0, GROUND), unit(1, 100, 2, 3, INSIDE)], charge_dfa::CHARGE);
    let (mut fell, mut stood) = (0, 0);
    for (b, m, rolls) in games(&b, &m, &[]) {
        if m[1].pos != at(1) {
            assert!(m[0].pos == at(3) && b.bld(at(2)).class == HEAVY);
            continue;
        }
        assert_eq!(m[0].pos, at(2));
        assert!(rolls.iter().all(|r| r.0 != 0 || r.1 >= 7), "p.133: the entry roll fails without dice: {rolls:?}");
        let razed = b.bld(at(2)).class == 0;
        assert_eq!(m[0].x6().stand, if razed { GROUND } else { INSIDE });
        // 10 for the Atlas, 7 for one level, 7 for a fall.
        let want = 10 + if razed { 7 } else { 0 } + if m[0].prone { 7 } else { 0 };
        assert_eq!(lost(&m[0]), want, "C4c: the building falls on a standing 'Mech");
        if razed { fell += 1 } else { stood += 1 }
    }
    assert!(fell > 20 && stood > fell);
}

#[test]
fn a_death_from_above_measures_the_target_where_it_stands() {
    for (jump, legal) in [(1, false), (2, true)] {
        let mut m = [unit(0, 55, 3, 0, GROUND), unit(1, 100, 2, 3, INSIDE)];
        (m[0].base_jump, m[0].active_jump_jets) = (jump, jump);
        let b = board(bld(LIGHT, 0, 1));
        assert_eq!(!entries(&b, &m, charge_dfa::DFA).is_empty(), legal, "p.79: LOS level 2, {jump} Jumping MP");
        m[1].x6_mut().stand = ROOF;
        assert!(entries(&b, &m, charge_dfa::DFA).is_empty(), "on the roof its LOS level is 3");
    }
}

#[test]
fn an_airborne_dfa_occupies_neither_floor_of_the_approach() {
    for (stand, legal) in [(INSIDE, true), (ROOF, true)] {
        let mut m = [unit(0, 55, 4, 0, GROUND), unit(1, 100, 2, 3, GROUND), unit(2, 100, 3, 3, stand)];
        (m[0].base_jump, m[0].active_jump_jets, m[2].team) = (5, 5, 1);
        let mut b = board(Bld::default());
        *b.bld_mut(at(3)) = bld(LIGHT, 0, 2);
        assert_eq!(!entries(&b, &m, charge_dfa::DFA).is_empty(), legal, "p.132: a unit at {stand}");
    }
}

#[test]
fn deaths_from_above_at_units_in_buildings() {
    let case = |levels, prone, stand| {
        let mut m = [unit(0, 55, 4, 0, GROUND), unit(1, 100, 2, 3, stand)];
        (m[0].base_jump, m[0].active_jump_jets, m[1].prone) = (5, 5, prone);
        (board(bld(LIGHT, 0, levels)), m)
    };
    for (levels, prone, stand, legal) in [(1, false, INSIDE, true), (2, false, INSIDE, false), (1, true, INSIDE, false), (2, false, ROOF, true)] {
        let (b, m) = case(levels, prone, stand);
        assert_eq!(!entries(&b, &m, charge_dfa::DFA).is_empty(), legal, "F11.6: {levels} levels, prone {prone}, stand {stand}");
    }
    let (b, m) = case(1, false, INSIDE);
    let (b, m) = declared(&b, &m, charge_dfa::DFA);
    let (mut razed, mut missed) = (0, 0);
    let all = games(&b, &m, &[]);
    for (b, m, _) in all.iter().filter(|g| g.1[0].alive) {
        assert_eq!(m[0].pos, at(2), "F11.5, F11.5b: it lands inside, hit or miss");
        assert_ne!(m[1].pos, at(2));
        let gone = b.bld(at(2)).class == 0;
        assert_eq!(m[0].x6().stand, if gone { GROUND } else { INSIDE });
        razed += u32::from(gone);
        missed += u32::from(gone && lost(&m[1]) == 0);
    }
    assert!((150..=290).contains(&razed) && missed > 0, "{razed} destroyed, {missed} of them after a miss");
}

/// Publisher 92102. Piloting 5, gravity 6, then the successful attack's own 7.
#[test]
fn a_successful_dfa_adds_two_to_its_separate_gravity_roll() {
    let mut pair = [unit(0, 55, 4, 0, GROUND), unit(1, 55, 2, 3, GROUND)];
    (pair[0].base_jump, pair[0].active_jump_jets) = (5, 5);
    pair[0].weather.gravity = -4;
    let (b, m) = declared(&Board::new_flat(5, 8), &pair, charge_dfa::DFA);
    let mut both = false;
    for (_, after, rolls) in games(&b, &m, &[]) {
        if after[0].total_damage_dealt == 0 { continue; }
        let checks: Vec<_> = rolls.into_iter().filter(|r| r.0 == 0).map(|r| r.1).collect();
        assert_eq!(checks.first(), Some(&6));
        both |= checks == [6, 7];
    }
    assert!(both);
}

#[test]
fn a_deck_blocks_a_dfa_only_below_it() {
    let b = board(Bld { class: HEAVY, kind: BRIDGE, deck: 2, ..Default::default() });
    for (stand, legal) in [(UNDER, false), (DECK, true)] {
        let mut m = [unit(0, 55, 4, 0, GROUND), unit(1, 55, 2, 3, stand)];
        (m[0].base_jump, m[0].active_jump_jets) = (6, 6);
        assert_eq!(bldhit6::dfa_target(&b, &m[1]), legal);
        assert_eq!(!entries(&b, &m, charge_dfa::DFA).is_empty(), legal);
    }
}

/// Ruling of 28 December 2026: a death from above fails if its target was moved. The attacker falls onto the roof it aimed at; no
/// attack is made on the building or on who is inside now.
#[test]
fn a_death_from_above_at_a_moved_target_falls_onto_the_roof() {
    for occupied in [false, true] {
        let mut pair = [unit(0, 55, 4, 0, GROUND), unit(1, 100, 2, 3, INSIDE)];
        (pair[0].base_jump, pair[0].active_jump_jets) = (5, 5);
        let (mut b, mut m) = declared(&board(bld(LIGHT, 0, 1)), &pair, charge_dfa::DFA);
        let wait = m[0].charge.unwrap().from;
        assert_ne!(wait, at(2));
        bldhit6::put(&mut m[1], (at(1), GROUND));
        if occupied {
            let mut other = unit(2, 50, 2, 3, INSIDE);
            other.team = 1;
            m.push(other);
        }
        charge_dfa::settle_before_physical(&mut b, &mut m, &mut Rng::new(1));
        assert_eq!((m[0].pos, m[0].x6().stand), (wait, GROUND));
        assert_eq!(phase_history::public_cd(&b, &m).unwrap().len(), 1);
        assert!(charge_dfa::airborne(&m[0]) && charge_dfa::live_attack(&b, &m, 0).is_some());
        bot_sim::combat::resolve_physical_phase(&mut b, &mut m, &[], &mut Rng::new(1));
        assert!(m[0].pos == at(2) && m[0].prone && lost(&m[0]) > 0);
        assert_eq!((m[1].pos, lost(&m[1])), (at(1), 0));
    }
}

/// p.136: a target that something moved earlier in the phase leaves its place to the attacker all the same.
#[test]
fn a_death_from_above_takes_the_place_its_target_left() {
    use bot_sim::bldhit6::taken_place;
    let there = unit(1, 100, 2, 3, INSIDE);
    let gone = unit(1, 100, 1, 3, GROUND);
    let low = board(bld(LIGHT, 0, 1));
    assert_eq!([taken_place(&low, &there, at(2), INSIDE), taken_place(&low, &gone, at(2), INSIDE)], [INSIDE; 2], "inside, with its Destroy Check");
    assert_eq!(taken_place(&board(bld(LIGHT, 0, 2)), &gone, at(2), ROOF), ROOF);
    let mut fallen = low.clone();
    *fallen.bld_mut(at(2)) = Default::default();
    assert_eq!(taken_place(&fallen, &gone, at(2), INSIDE), GROUND, "nothing stands there any more");
}

#[test]
fn pushes_into_buildings_and_walls() {
    let m = [unit(0, 100, 4, 0, GROUND), unit(1, 100, 3, 3, GROUND)];
    // Class, kind, levels: damage of a collapse on a standing 'Mech, damage of a fall where it is held.
    for (b, collapse, held_fall) in [(bld(HEAVY, 0, 3), 7, None), (bld(HEAVY, WALL, 4), 14, Some(20)), (bld(CASTLE_BRIAN, 0, 2), 0, Some(20))] {
        let (mut came_in, mut held) = (0, 0);
        for (after, m, rolls) in games(&board(b), &m, &[attack(PhysicalKind::Push)]) {
            let Some(&(_, tn)) = rolls.iter().find(|r| r.0 == 1) else { continue };
            if m[1].gyro_hits > 0 {
                continue; // from the collapse, through the armour
            }
            assert_eq!(tn, 5, "p.111: a push roll has no modifier");
            let n = lost(&m[1]);
            if m[1].pos == at(3) {
                held += 1;
                assert_eq!(m[0].pos, at(4), "nobody moves");
                assert_eq!(after.bld(at(2)), b, "F2.4: the wall is unhurt");
                assert_eq!(Some(n), if m[1].prone { held_fall } else { Some(0) }, "F2.4, F2.5: one level more");
                continue;
            }
            came_in += 1;
            assert_eq!((m[1].pos, m[0].pos), (at(2), at(3)));
            let razed = after.bld(at(2)).class == 0;
            assert!(razed || b.kind != WALL, "p.131: into a wall only through it");
            let collapse = if razed { collapse } else { 0 };
            assert_eq!(n, collapse + if m[1].prone { 10 } else { 0 }, "F2.2, F2.3, C4: the collapse first, then the roll");
        }
        assert_eq!(held > 0, held_fall.is_some());
        assert_eq!(came_in > 0, b.class != CASTLE_BRIAN);
    }
}

#[test]
fn c4b_the_roll_for_a_collapse_of_20_points() {
    let m = [unit(0, 100, 4, 0, GROUND), unit(1, 100, 3, 3, GROUND)];
    let all = games(&board(bld(HEAVY, WALL, 6)), &m, &[attack(PhysicalKind::Push)]);
    let rolled: Vec<Vec<i32>> = all.iter().filter(|g| g.0.bld(at(2)).class == 0 && g.2.iter().filter(|r| r.0 == 1).count() >= 2)
        .map(|g| g.2.iter().filter(|r| r.0 == 1).map(|r| r.1).take(2).collect()).collect();
    assert!(rolled.iter().any(|r| r[..] == [6, 6]), "C4: 28 points before both rolls: {rolled:?}");
}

/// A 'Mech displaced from a hill of Level 4 onto another: outcomes by whether it hit.
#[test]
fn falls_from_above_among_buildings() {
    let start = [unit(0, 50, 3, 0, GROUND), unit(1, 100, 2, 3, GROUND)];
    let (mut on_roof, mut away) = (0, 0);
    for seed in 0..400 {
        // Every hex around the target: a roof below the hill, then some walls that may hold.
        for wall in [false, true] {
            let mut b = Board::new_flat(5, 8);
            b.get_mut(at(3)).elevation = 4;
            for d in [0, 1, 2, 4, 5] {
                let x6 = if !wall { bld(HEAVY, 0, 2) } else if d == 0 || d == 1 { bld(HEAVY, WALL, 4) } else { Bld::default() };
                let n = at(2).neighbor(d);
                if b.in_bounds(n) {
                    *b.bld_mut(n) = x6;
                }
            }
            let mut m = start.to_vec();
            displace(&mut b, &mut m, 0, 0, None, false, false, &mut Rng::new(seed));
            if !m[0].alive || !m[1].alive {
                continue;
            }
            if !wall && m[0].pos != at(2) {
                on_roof += 1;
                assert_eq!((m[0].x6().stand, lost(&m[0])), (ROOF, 15), "C11: two levels down onto the roof");
            }
            if wall && m[0].pos == at(2) && m[1].pos != at(3) && b.bld(m[1].pos).class == 0 && !b.get(m[1].pos).rubble && m[1].prone {
                away += 1;
                let hit = 5 * 2;
                assert_eq!(lost(&m[1]), hit + 10, "BLD-C2: a wall that held adds no level to a fall in another hex");
            }
        }
    }
    assert!(on_roof > 0 && away > 0, "{on_roof} on a roof, {away} displaced");
}

#[test]
fn superheavy_pusher_checks_the_building_without_an_entry_roll() {
    let mut b = board(bld(LIGHT, 0, 2));
    let mut m = [unit(0, 150, 3, 0, GROUND), unit(1, 100, 2, 3, INSIDE)];
    m[0].x6_mut().big_version = 1;
    let mut dice = (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 12 && r.roll_2d6() == 12
    }).unwrap();
    move_rules::roll_log_start();
    combat::resolve_physical_phase(&mut b, &mut m, &[attack(PhysicalKind::Push)], &mut dice);
    let rolls = move_rules::roll_log_take();
    assert_eq!(m[0].pos, at(2));
    assert!(!rolls.iter().any(|r| r.0 == b'P' && r.1 == 0 && r.2 == 6));
    assert_eq!(b.bld(at(2)).class, 0);
}

#[test]
fn prone_superheavy_inside_level_one_is_not_a_dfa_target() {
    let b = board(bld(LIGHT, 0, 1));
    let mut t = unit(1, 150, 2, 3, INSIDE);
    t.x6_mut().big_version = 1;
    assert!(bldhit6::dfa_target(&b, &t));
    t.prone = true;
    assert!(!bldhit6::dfa_target(&b, &t));
}

#[test]
fn bld_c5_the_pusher_follows_only_where_it_may() {
    for (tons, follows) in [(70, true), (55, false)] {
        let m = [unit(0, tons, 3, 0, GROUND), unit(1, 100, 2, 3, INSIDE)];
        let moved: Vec<_> = games(&board(bld(HEAVY, 0, 3)), &m, &[attack(PhysicalKind::Push)]).into_iter().filter(|g| g.1[1].pos == at(1)).collect();
        assert!(!moved.is_empty() && moved.iter().all(|g| (g.1[0].pos == at(2)) == follows), "{tons} tons");
        assert_eq!(moved.iter().any(|g| g.2.contains(&(0, 6))), follows, "p.133: the entry roll");
    }
}

#[test]
fn decks_and_wall_tops() {
    // BLD-N7: a unit pushed along a bridge stays on the deck; one from below comes under it if it fits.
    for (level, below) in [(1, DECK), (2, UNDER)] {
        let deck = Bld { class: HEAVY, kind: BRIDGE, deck: level, ..Default::default() };
        let mut b = board(deck);
        assert_eq!(bldhit6::arrival(&b, &unit(1, 70, 3, 3, GROUND), at(2)), below, "deck at Level {level}");
        *b.bld_mut(at(3)) = deck;
        assert_eq!(bldhit6::arrival(&b, &unit(1, 70, 3, 3, DECK), at(2)), DECK);
    }
    // BLD-C3: from above its top onto a wall; from the ground into it.
    let mut b = board(bld(HEAVY, WALL, 1));
    *b.bld_mut(at(3)) = bld(HEAVY, 0, 2);
    assert_eq!(bldhit6::arrival(&b, &unit(1, 70, 3, 3, ROOF), at(2)), ROOF);
    assert_eq!(bldhit6::arrival(&b, &unit(1, 70, 3, 3, INSIDE), at(2)), INSIDE);
    // p.133: onto a building only at its ground level.
    *b.bld_mut(at(2)) = bld(HEAVY, 0, 1);
    assert_eq!(bldhit6::arrival(&b, &unit(1, 70, 3, 3, ROOF), at(2)), INSIDE);
}

#[test]
fn civilian_buildings_break_without_a_roll() {
    let m = [unit(0, 100, 4, 0, GROUND), unit(1, 100, 3, 3, GROUND)];
    for (after, m, _) in games(&board(bld(CIVILIAN, 0, 2)), &m, &[attack(PhysicalKind::Push)]).into_iter().filter(|g| g.1[1].pos == at(2)) {
        assert_eq!(after.bld(at(2)).class, 0);
        assert_eq!(lost(&m[1]), if m[1].prone { 10 } else { 0 }, "p.136: no collapse damage");
    }
}

/// p.136 (rules.md:3616): the collapse does 16 points to the unit inside, and 20 points at the building make a Destroy Check at 7; the
/// unit itself, which moved 18 hexes, is hit at 11.
#[test]
fn bots_strike_a_building_to_bury_its_occupant() {
    let mut b = board(bld(LIGHT, 0, 6));
    let mut m = vec![unit(0, 100, 3, 0, GROUND), unit(1, 100, 2, 3, INSIDE)];
    m[0].leg_hip_hit[0] = true;
    m[1].hexes_moved = 18;
    let (d, v) = bot::best_physical(&b, &m, 0);
    assert!(v > 0.0);
    assert_eq!((d.x6().structure(m[0].pos), d.kind), (Some(at(2)), PhysicalKind::PunchBoth), "the building, not the unit: {d:?}");
    let played = phase_history::physical_continuation(&mut b, &mut m, 0, &mut Rng::new(2)).expect("accepted");
    let own = played.iter().find(|d| d.attacker_idx == 0).expect("a turn");
    assert_eq!(own.x6().structure(at(3)), Some(at(2)), "{own:?}");
    // A friend inside: never.
    let mut friend = [unit(0, 100, 3, 0, GROUND), unit(1, 100, 2, 3, INSIDE)];
    friend[1].team = 0;
    assert_eq!(bot::best_physical(&board(bld(LIGHT, 0, 6)), &friend, 0).0.kind, PhysicalKind::None);
}

/// The code of structures, on a board that has a table of them and none beside the units, plays as main's.
#[test]
fn an_empty_table_changes_nothing() {
    let m = [unit(0, 70, 3, 0, GROUND), unit(1, 100, 2, 3, GROUND)];
    let flat = Board::new_flat(5, 8);
    let mut table = flat.clone();
    *table.bld_mut(at(7)) = Bld::default();
    assert!(table.has_bld() && !flat.has_bld());
    for kind in [PhysicalKind::Kick, PhysicalKind::PunchBoth, PhysicalKind::Push] {
        for seed in 0..60 {
            let play = |b: &Board| {
                let (mut b, mut u) = (b.clone(), m.to_vec());
                let mut rng = Rng::new(seed);
                combat::resolve_physical_phase(&mut b, &mut u, &[attack(kind)], &mut rng);
                (format!("{u:?}"), rng.next_u64())
            };
            assert_eq!(play(&flat), play(&table), "{kind:?} seed {seed}");
        }
    }
}

/// The modifiers of p.136 reach every kind of attack, a found club too. The +1 of a Level 1 building is partial cover, which p.66
/// (rules.md:1187) says "never applies to attacks that use a hit location table with no possibility of leg hits (for example, an attack
/// using the Punch Location Table against a biped 'Mech)": reading PUNCH-COVER. The +2 of a taller one is not (rules.md:3542).
#[test]
fn every_attack_counts_the_building_around_its_target() {
    let mut a = unit(0, 70, 3, 0, GROUND);
    a.melee_weapon = [MeleeWeapon::None, MeleeWeapon::Hatchet, MeleeWeapon::Club];
    (a.arm_has_hand, a.arm_has_lower) = ([true; 2], [true; 2]);
    let hatchet = |b: &Board, t: &Mech, table| combat::melee_to_hit_on(b, &a, t, 1, 0, table);
    let numbers = |b: &Board, t: &Mech| [
        combat::kick_to_hit(b, &a, t), combat::punch_to_hit(b, &a, t, 0),
        hatchet(b, t, PhysTable::Full), hatchet(b, t, PhysTable::Punch), hatchet(b, t, PhysTable::Kick),
        combat::melee_to_hit(b, &a, t, HELD, 0), phase_history::found_club_tn(b, &a, t, 0),
    ];
    const NOT: i32 = i32::MIN; // no such attack at that level (p.77)
    // Levels of the attacker's and the target's hex, a quad as target, what a Level 1 building adds.
    for (from, to, quad, low) in [
        (0, 0, false, [1, 0, 1, 0, 1, 1, 1]),
        (1, 0, false, [0, NOT, 0, NOT, NOT, 0, 0]), // the Punch Location Table (p.77)
        (0, 1, false, [NOT, 1, 1, NOT, NOT, 1, 1]), // the Kick Location Table
        (0, 0, true, [1, 1, 1, 1, 1, 1, 1]), // p.239: a quad's Punch Location Table has legs
        (1, 0, true, [1, NOT, 1, NOT, NOT, 1, 1]),
    ] {
        let at_levels = |mut b: Board, stand: u8| {
            (b.get_mut(at(3)).elevation, b.get_mut(at(2)).elevation) = (from, to);
            let mut t = unit(1, 100, 2, 3, stand);
            if quad {
                t.x6_mut().entity_kind = QUAD;
            }
            numbers(&b, &t)
        };
        let open = at_levels(Board::new_flat(5, 8), GROUND);
        assert_eq!(open.map(|n| n.is_some()), low.map(|n| n != NOT), "from Level {from} at Level {to}: {open:?}");
        for (levels, more) in [(1, low), (2, [2; 7])] {
            let want: Vec<_> = open.iter().zip(more).map(|(n, more)| n.map(|n| n + more)).collect();
            assert_eq!(at_levels(board(bld(HEAVY, 0, levels)), INSIDE)[..], want[..], "from Level {from} at Level {to}, quad {quad}, {levels} levels");
        }
    }
}

/// p.238 (rules.md:8287): "For a standing quad 'Mech, Depth 1 water always provides partial cover against physical attacks". On the deck
/// of a bridge over that water it does not stand in it: every group counts, in the attack and in its forecast.
#[test]
fn a_death_from_above_at_a_quad_on_a_deck_over_water() {
    let case = |depth, deck: bool| {
        let mut b = board(if deck { Bld { class: HARDENED, kind: BRIDGE, deck: 1, ..Default::default() } } else { Bld::default() });
        b.get_mut(at(2)).water = depth;
        let mut m = [unit(0, 55, 4, 0, GROUND), unit(1, 55, 2, 3, if deck { DECK } else { GROUND })];
        (m[0].base_jump, m[0].active_jump_jets) = (5, 5);
        m[1].x6_mut().entity_kind = QUAD;
        (b, m)
    };
    // Points of every hit after which the target stands.
    let hits = |depth, deck| {
        let (b, m) = case(depth, deck);
        let (b, m) = declared(&b, &m, charge_dfa::DFA);
        games(&b, &m, &[]).iter().filter(|g| !g.1[1].prone && lost(&g.1[1]) > 0).map(|g| lost(&g.1[1])).collect::<Vec<_>>()
    };
    let dry = hits(1, true);
    assert!(dry.len() > 40 && dry.iter().all(|&n| n == 17), "p.80: 3 for each 10 tons: {dry:?}");
    assert!(hits(1, false).iter().any(|&n| n < 17), "in the water leg hits do nothing");
    // Spikes on the target send the forecast through `melee6::groups_worth`.
    for spikes in [0, 255] {
        let dealt = |depth| {
            let (b, mut m) = case(depth, true);
            m[1].x6_mut().spikes = spikes;
            let c = entries(&b, &m, charge_dfa::DFA)[0];
            charge_dfa::forecast(&b, &m, 0, &c).expect("a forecast").dealt
        };
        assert_eq!(dealt(0), dealt(1), "spikes {spikes}");
    }
}

/// p.80 (rules.md:1708): a cancelled death from above lands "as if the DFA were a normal jump to that hex". The roof gives way (p.134),
/// 21 points fall on the unit inside, and p.110 (rules.md:2721) with the table of p.111 (tables.md:395) asks it for one roll at +1; none
/// if it has rolled for 20 points in this phase.
#[test]
fn a_landing_that_breaks_the_roof_calls_for_the_roll_of_the_unit_inside() {
    for (taken, want) in [(0, vec![6]), (20, vec![])] {
        let mut m = [unit(0, 100, 4, 0, GROUND), unit(1, 100, 2, 3, ROOF), unit(2, 100, 2, 3, INSIDE)];
        (m[0].base_jump, m[0].active_jump_jets, m[2].team) = (8, 8, 1);
        let (b, mut m) = declared(&board(bld(HEAVY, 0, 5)), &m, charge_dfa::DFA);
        m[1].alive = false; // by fire
        m[2].damage_taken_this_phase = taken;
        let (mut fell, mut stood) = (0, 0);
        for seed in 0..600 {
            let (mut b, mut m) = (b.clone(), m.clone());
            move_rules::roll_log_start();
            charge_dfa::settle_before_physical(&mut b, &mut m, &mut Rng::new(seed));
            let rolls: Vec<i32> = move_rules::roll_log_take().into_iter().filter(|r| r.0 == b'P' && r.1 == 2).map(|r| r.2).collect();
            if b.bld(at(2)).class != 0 {
                assert_eq!((m[0].pos, m[0].x6().stand, lost(&m[2]), rolls.len()), (at(2), ROOF, 0, 0));
                stood += 1;
            } else if m[2].pos == at(2) && m[2].gyro_hits == 0 {
                // The attacker fell beside it.
                assert_eq!(rolls, want, "seed {seed}, {taken} points before");
                assert_eq!(lost(&m[2]), 21 + if m[2].prone { 10 } else { 0 });
                fell += 1;
            }
        }
        assert!(fell > 40 && stood > 200, "{fell} fell, {stood} stood");
    }
}

/// p.114: levels count from where the unit stands. From a roof of Level 3 a hill of Level 5 is two levels up.
#[test]
fn a_roof_counts_in_a_displacement() {
    for (hill, legal) in [(5, true), (6, false)] {
        let mut b = board(bld(HEAVY, 0, 3));
        b.get_mut(at(1)).elevation = hill;
        let m = [unit(0, 50, 2, 0, ROOF)];
        assert_eq!(bot_sim::bldfall6::legal_ways(&b, &m, 0, at(2)).contains(&0), legal, "hill of Level {hill}");
    }
}

/// p.79: in the air over the level of the higher hex, which a building raises (p.130).
#[test]
fn in_the_air_beside_a_roof() {
    let mut m = [unit(0, 55, 4, 0, GROUND), unit(1, 100, 2, 3, ROOF)];
    (m[0].base_jump, m[0].active_jump_jets) = (5, 5);
    let (b, m) = declared(&board(bld(LIGHT, 0, 2)), &m, charge_dfa::DFA);
    assert_eq!(charge_dfa::air_level(&b, &m[0]), Some(4));
}

#[test]
fn a_dfa_lands_in_the_water_when_displacement_breaks_the_span() {
    let mut b = board(Bld { class: HARDENED, kind: BRIDGE, deck: 1, ..Default::default() });
    *b.bld_mut(at(1)) = Bld { class: LIGHT, kind: BRIDGE, deck: 1, ..Default::default() };
    b.spans_mut().push(bot_sim::x6::Span { original: vec![at(1), at(2), at(3)], destroyed: vec![at(3)] });
    b.get_mut(at(2)).water = 1;
    let mut m = [unit(0, 55, 4, 0, GROUND), unit(1, 100, 2, 3, DECK)];
    (m[0].base_jump, m[0].active_jump_jets) = (5, 5);
    let (b, m) = declared(&b, &m, charge_dfa::DFA);
    let mut seen = false;
    for (b, m, _) in games(&b, &m, &[]) {
        if b.bld(at(2)).class == 0 && m[0].pos == at(2) && m[0].alive {
            assert_eq!(m[0].x6().stand, GROUND);
            assert!(b.get(at(2)).rubble && b.get(at(2)).water == 1);
            assert_eq!(bot_sim::bldsight6::water(&b, &m[0]), 1);
            seen = true;
        }
    }
    assert!(seen);
}

#[test]
fn earlier_phase_modifiers_apply_to_the_fallen_on_roll() {
    let mut seen = [false; 2];
    for seed in 0..500 {
        let mut b = board(Bld { doomed: 1, ..bld(HEAVY, 0, 3) });
        let mut m = [unit(0, 55, 2, 0, ROOF), unit(1, 55, 2, 0, INSIDE)];
        m[1].damage_taken_this_phase = 20;
        move_rules::roll_log_start();
        bot_sim::bldfall6::end_attack_phase(&mut b, &mut m, |_| 0, &mut Rng::new(seed));
        let log = move_rules::roll_log_take();
        if m[1].pos != at(2) && m[1].alive && m[1].gyro_hits == 0 {
            if let Some(&(_, _, tn, pass)) = log.iter().find(|r| r.0 == b'P' && r.1 == 1) {
                assert_eq!(tn, 8, "pp.110–111, 116: +1 earlier, +2 fallen on, seed {seed}");
                seen[usize::from(pass)] = true;
            }
        }
    }
    assert_eq!(seen, [true; 2]);
}

#[test]
fn scheduled_wall_still_checks_an_involuntary_entry() {
    let mut results = [false; 2];
    for seed in 0..100 {
        let mut b = board(Bld { doomed: 1, ..bld(HEAVY, WALL, 4) });
        let mut m = [unit(0, 55, 3, 0, GROUND)];
        displace(&mut b, &mut m, 0, 0, Some(0), false, false, &mut Rng::new(seed));
        if m[0].pos == at(3) {
            assert_eq!(b.bld(at(2)).doomed, 1);
            results[0] = true;
        } else {
            assert_eq!(b.bld(at(2)).class, 0);
            results[1] = true;
        }
    }
    assert_eq!(results, [true; 2]);
}

#[test]
fn a_domino_dodge_can_force_a_legal_ground_entry() {
    let m = [unit(0, 75, 3, 0, GROUND)];
    let options = |class| bot_sim::displace::dodge_options(&board(bld(class, 0, 3)), &m, 0, at(4));
    assert_eq!(options(LIGHT), [at(2)]);
    assert!(options(CASTLE_BRIAN).is_empty() && options(HARDENED).is_empty());
}

#[test]
fn a_dfa_on_a_sheltered_quad_redirects_leg_groups_even_with_spikes() {
    for spikes in [0, 255] {
        let b = board(bld(HARDENED, 0, 1));
        let mut m = [unit(0, 55, 4, 0, GROUND), unit(1, 55, 2, 3, INSIDE)];
        (m[0].base_jump, m[0].active_jump_jets) = (5, 5);
        m[1].x6_mut().entity_kind = QUAD;
        m[1].x6_mut().spikes = spikes;
        let (b, m) = declared(&b, &m, charge_dfa::DFA);
        let hits = games(&b, &m, &[]);
        let upright = hits.iter().filter(|(_, ms, _)| !ms[1].prone && lost(&ms[1]) > 0).collect::<Vec<_>>();
        assert!(upright.iter().any(|g| lost(&g.1[1]) < 17));
        for (_, ms, _) in upright {
            for loc in [LOC_LL, LOC_RL, LOC_LA, LOC_RA] {
                assert_eq!(ms[1].armor[loc], m[1].armor[loc], "p.136: leg group goes to the building");
            }
        }
    }
}
