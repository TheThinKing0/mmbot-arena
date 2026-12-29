//! U3: roofs, wall tops, jumps, support (Core pp.50-51, 131-132, 134-135, 137, 239).
use bot_sim::bld6::{CASTLE_BRIAN, CIVILIAN, GROUND, HEAVY, INSIDE, LIGHT, MEDIUM, ROOF, WALL};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::x6::{Bld, Span};
use bot_sim::{bldmove6, combat};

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

fn roof_step(levels: [u8; 2], ground: [i8; 2], facing: u8) -> Option<u8> {
    let mut b = board(&[(3, HEAVY, levels[0]), (2, HEAVY, levels[1])]);
    b.get_mut(at(3)).elevation = ground[0];
    b.get_mut(at(2)).elevation = ground[1];
    to(&b, &[unit(55, 5, 3, facing, ROOF)], 2, facing, ROOF).map(|c| c.mp_spent)
}

#[test]
fn f6_1_to_f6_4_steps_between_roofs() {
    assert_eq!(roof_step([2, 2], [0, 0], 0), Some(1), "F6.1");
    assert_eq!(roof_step([2, 1], [0, 0], 0), Some(2), "F6.2, reading C1");
    assert_eq!(roof_step([3, 1], [0, 0], 0), None, "F6.3");
    assert_eq!(roof_step([2, 3], [0, 0], 0), None, "F6.3: never up");
    assert_eq!(roof_step([2, 3], [1, 0], 0), Some(1), "F6.4: by total level");
    // Facing south, row 2 is behind the unit: level is allowed, down is not.
    assert_eq!(roof_step([2, 2], [0, 0], 3), Some(1));
    assert_eq!(roof_step([2, 1], [0, 0], 3), Some(8), "F6.3: only by turning round and back");
}

#[test]
fn f6_3_no_way_off_a_roof_on_foot() {
    let mut b = board(&[(3, HEAVY, 1), (2, MEDIUM, 2)]);
    let all = menu(&b, &[unit(55, 5, 3, 0, ROOF)]);
    assert!(all.iter().all(|c| c.dest == at(3) && c.x6().stand == ROOF));
    put(&mut b, 2, CIVILIAN, 1);
    assert!(menu(&b, &[unit(55, 5, 3, 0, ROOF)]).iter().all(|c| c.dest == at(3)), "p.134: no civilian roof");
    put(&mut b, 2, HEAVY, 1);
    let inside = menu(&b, &[unit(70, 5, 3, 0, INSIDE)]);
    assert!(inside.iter().all(|c| c.x6().stand != ROOF), "p.132: no way up");
    assert!(inside.iter().any(|c| c.dest == at(2) && c.x6().stand == INSIDE));
    assert!(!menu(&b, &[unit(55, 5, 3, 0, ROOF)]).iter().any(|c| c.run_path.careful()));
}

#[test]
fn a_roof_is_bare_pavement() {
    let mut b = board(&[(3, HEAVY, 2), (2, HEAVY, 2)]);
    let h = b.get_mut(at(2));
    (h.woods, h.rough, h.rubble) = (2, true, true);
    let u = [unit(55, 5, 3, 0, ROOF)];
    let mv = to(&b, &u, 2, 0, ROOF).unwrap();
    assert_eq!(mv.mp_spent, 1);
    let mut rng = dice(&[2]);
    go(&mut b, &mut u.clone(), mv, &mut rng);
    assert_eq!(next(&rng), 2, "no roll");
}

fn onto_light(roll: &[u8], tons: u8) -> (Board, Mech, Rng) {
    let mut b = board(&[(3, MEDIUM, 2), (2, LIGHT, 2)]);
    let mut u = [unit(tons, 5, 3, 0, ROOF)];
    let mv = to(&b, &u, 2, 0, ROOF).expect("p.134: a roof too weak is open");
    let mut rng = dice(roll);
    go(&mut b, &mut u, mv, &mut rng);
    (b, u[0], rng)
}

#[test]
fn f6_5_the_support_of_a_roof() {
    let (b, m, rng) = onto_light(&[4, 3], 55);
    assert_eq!((m.x6().stand, m.prone, lost(&m), next(&rng)), (ROOF, false, 0, 3), "4 + 2 against 7");
    assert_eq!(b.bld(at(2)).class, LIGHT);
    let (b, m, _) = onto_light(&[5], 55);
    assert_eq!((m.pos, m.x6().stand, m.prone, lost(&m)), (at(2), GROUND, true, 18), "6 x 3");
    assert!(b.get(at(2)).rubble);
    assert!(m.mwin.is_some(), "p.51: it may stand and go on");
    let (_, m, rng) = onto_light(&[2, 11], 35);
    assert_eq!((m.x6().stand, next(&rng)), (ROOF, 2), "p.131: carried, no check");
}

#[test]
fn a_quad_counts_as_one_class_lighter() {
    let light = Bld { class: LIGHT, levels: 2, ..Default::default() };
    for (tons, biped, quad) in [(35, 0, 0), (55, 1, 0), (75, 2, 1), (100, 3, 2)] {
        let mut m = unit(tons, 5, 3, 0, ROOF);
        assert_eq!(bot_sim::bldfall6::overload(light, &m), biped, "{tons} t");
        m.x6_mut().entity_kind = bot_sim::x6::QUAD;
        assert_eq!(bot_sim::bldfall6::overload(light, &m), quad, "p.239, {tons} t");
    }
}

fn jumps(b: &Board, m: Mech) -> Vec<MoveCandidate> {
    menu(b, &[m]).into_iter().filter(|c| c.mode == MoveMode::Jump && c.facing == 0).collect()
}

fn jumper(row: i16, stand: u8, jets: u8) -> Mech {
    let mut m = unit(55, 5, row, 0, stand);
    m.active_jump_jets = jets;
    m
}

#[test]
fn jumps_land_on_roofs() {
    for (levels, jets, reached) in [(3, 3, true), (4, 3, false), (4, 4, true)] {
        let b = board(&[(2, HEAVY, levels)]);
        let there: Vec<u8> = jumps(&b, jumper(4, GROUND, jets)).iter().filter(|c| c.dest == at(2)).map(|c| c.x6().stand).collect();
        assert_eq!(there, if reached { vec![ROOF] } else { vec![] }, "p.50: {levels} levels, {jets} MP");
        assert_eq!(jumps(&b, jumper(3, GROUND, jets)).iter().any(|c| c.dest == at(1)), reached, "over it");
    }
    let mut wall = board(&[(2, HEAVY, 3)]);
    wall.bld_mut(at(2)).kind = WALL;
    assert!(jumps(&wall, jumper(4, GROUND, 3)).iter().any(|c| c.dest == at(2) && c.x6().stand == ROOF), "p.131");
    let mut b = board(&[(2, LIGHT, 2)]);
    let mut u = [jumper(4, GROUND, 3)];
    let mv = jumps(&b, u[0]).into_iter().find(|c| c.dest == at(2)).unwrap();
    go(&mut b, &mut u, mv, &mut dice(&[5]));
    assert_eq!((u[0].pos, lost(&u[0]), u[0].prone), (at(2), 18, true), "p.134: the roof is too weak");
}

#[test]
fn jumps_and_civilian_buildings() {
    let mut b = board(&[(2, CIVILIAN, 9)]);
    let mut u = [jumper(4, GROUND, 3)];
    let all = jumps(&b, u[0]);
    assert!(all.iter().any(|c| c.dest == at(1)), "p.132: its level does not count");
    let mv = *all.iter().find(|c| c.dest == at(2)).unwrap();
    assert_eq!(mv.x6().stand, INSIDE);
    let mut rng = dice(&[2]);
    go(&mut b, &mut u, mv, &mut rng);
    assert_eq!((u[0].pos, u[0].x6().stand, u[0].prone, next(&rng)), (at(2), GROUND, false, 2));
    assert!(b.bld(at(2)).class == 0);
    let mut b = board(&[(3, CIVILIAN, 9), (8, HEAVY, 1)]);
    let mut u = [jumper(4, GROUND, 3)];
    let mv = jumps(&b, u[0]).into_iter().find(|c| c.dest == at(2)).unwrap();
    go(&mut b, &mut u, mv, &mut Rng::new(1));
    assert_eq!((u[0].pos, b.bld(at(3)).class), (at(2), 0), "p.132: broken on the way");
}

#[test]
fn jumping_out_of_a_building() {
    // No building, wall or civilian hex as the first of the path, none to land inside of (p.132, BLD-M3).
    let b = board(&[(4, HEAVY, 2), (3, LIGHT, 1), (2, CIVILIAN, 1), (6, HEAVY, 3)]);
    let all = jumps(&b, jumper(4, INSIDE, 3));
    let reaches = |r: i16| all.iter().find(|c| c.dest == at(r)).map(|c| c.x6().stand);
    assert_eq!([reaches(3), reaches(2), reaches(5), reaches(6)], [None, None, Some(GROUND), Some(ROOF)]);
    assert_eq!(reaches(4), Some(INSIDE), "p.132 speaks of another building: a jump in place stays inside");
    assert!(jumps(&b, jumper(4, ROOF, 3)).iter().any(|c| c.dest == at(3) && c.x6().stand == ROOF), "from the roof any way");
    assert!(jumps(&b, jumper(4, ROOF, 3)).iter().any(|c| c.dest == at(4) && c.x6().stand == ROOF));
}

#[test]
fn two_floors_two_places() {
    let b = board(&[(3, HEAVY, 2), (2, HEAVY, 2), (1, HEAVY, 1)]);
    let mut other = unit(70, 4, 2, 0, INSIDE);
    (other.id, other.team) = (1, 1);
    let above = |o: Mech| to(&b, &[unit(55, 5, 3, 0, ROOF), o], 2, 0, ROOF).is_some();
    let below = |o: Mech| to(&b, &[unit(70, 5, 3, 0, INSIDE), o], 2, 0, INSIDE).is_some();
    assert_eq!((above(other), below(other)), (true, false), "p.132");
    other.x6_mut().stand = ROOF;
    assert_eq!((above(other), below(other)), (false, true));
    // A Level 1 building is one place: nobody lands on it over a 'Mech inside.
    other.pos = at(1);
    other.x6_mut().stand = INSIDE;
    assert!(!menu(&b, &[jumper(3, ROOF, 4), other]).iter().any(|c| c.dest == at(1)));
}

#[test]
fn every_entry_walks_as_it_reads() {
    let mut rng = Rng::new(5);
    for seed in 0..60u64 {
        let mut b = Board::new_flat(8, 8);
        for i in 0..b.hexes.len() {
            if rng.d6() <= 3 {
                let kind = if rng.d6() == 1 { WALL } else { 0 };
                let class = if kind == WALL { HEAVY } else { [CIVILIAN, LIGHT, MEDIUM, HEAVY, 5, CASTLE_BRIAN][rng.d6() as usize - 1] };
                *b.bld_mut(Coord::new((i % 8) as i16, (i / 8) as i16)) = Bld { class, kind, levels: rng.d6().min(3), ..Default::default() };
            }
            b.hexes[i].elevation = i8::from(rng.d6() == 1);
        }
        let mut m = jumper(4, GROUND, 4);
        m.x6_mut().stand = match b.bld(m.pos) {
            h if h.class == 0 => GROUND,
            h if h.kind == WALL || seed % 2 == 0 => ROOF,
            _ => INSIDE,
        };
        let all = menu(&b, &[m]);
        let mut keys = std::collections::HashSet::new();
        for c in &all {
            assert!(keys.insert(c.key()), "twice: {}", c.key());
            let h = b.bld(c.dest);
            assert_eq!(h.class == 0, c.x6().stand == GROUND, "{}", c.key());
            if matches!(c.mode, MoveMode::Walk | MoveMode::Run) {
                let last = bldmove6::stages(&b, &m, c).last().map_or((m.pos, m.x6().stand), |s| (s.hex, s.stand));
                assert_eq!(last, (c.dest, c.x6().stand), "{}", c.key());
            }
            let (mut b2, mut u) = (b.clone(), [m]);
            go(&mut b2, &mut u, *c, &mut Rng::new(seed + 1));
            let there = b2.bld(u[0].pos);
            assert!(!u[0].alive || (there.class == 0) == (u[0].x6().stand == GROUND), "{}", c.key());
        }
    }
}

#[test]
fn a_jump_may_end_under_a_bridge() {
    let bridge = |deck: u8, water: u8| {
        let mut b = board(&[(8, HEAVY, 1)]);
        b.get_mut(at(2)).water = water;
        *b.bld_mut(at(2)) = Bld { class: HEAVY, kind: bot_sim::bld6::BRIDGE, deck, ..Default::default() };
        *b.spans_mut() = vec![Span { original: vec![at(2)], destroyed: vec![] }];
        b
    };
    let there = |b: &Board, jets| {
        let mut s: Vec<u8> = jumps(b, jumper(4, GROUND, jets)).iter().filter(|c| c.dest == at(2)).map(|c| c.x6().stand).collect();
        s.sort();
        s
    };
    use bot_sim::bld6::{DECK, UNDER};
    assert_eq!(there(&bridge(2, 0), 3), [DECK, UNDER], "p.53 is silent: as MegaMek");
    assert_eq!(there(&bridge(1, 0), 3), [DECK], "too low");
    assert_eq!(there(&bridge(1, 1), 3), [DECK, UNDER], "it stands one level deeper");
    assert_eq!(there(&bridge(3, 0), 2), [UNDER], "the deck is out of reach");
    // One unit under the bridge bars that place alone.
    let b = bridge(2, 0);
    let mut other = unit(55, 4, 2, 0, UNDER);
    (other.id, other.team) = (1, 1);
    let free: Vec<u8> = menu(&b, &[jumper(4, GROUND, 3), other]).iter()
        .filter(|c| c.dest == at(2) && c.facing == 0 && c.mode == MoveMode::Jump && c.run_path.attack().is_none()).map(|c| c.x6().stand).collect();
    assert_eq!(free, [DECK]);
    // Landing in the water below takes its roll.
    for (roll, prone) in [(4, true), (5, false)] {
        let mut u = [jumper(4, GROUND, 3)];
        let b = bridge(1, 1);
        let mv = jumps(&b, u[0]).into_iter().find(|c| c.dest == at(2) && c.x6().stand == UNDER).unwrap();
        go(&mut b.clone(), &mut u, mv, &mut dice(&[roll]));
        assert_eq!((u[0].pos, u[0].x6().stand, u[0].prone), (at(2), UNDER, prone), "p.50, roll {roll}");
    }
}
