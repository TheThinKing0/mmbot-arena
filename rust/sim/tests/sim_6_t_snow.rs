//! T_SNOW: a 'Mech in snow cools 1 point more for each leg it still has, 4 if it is prone (Core pp.103, 125); on a roof too,
//! not inside a building (p.121).
use bot_sim::bld6::{BRIDGE, DECK, GROUND, INSIDE, LIGHT, ROOF, UNDER};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch};
use bot_sim::rng::Rng;
use bot_sim::x6::Bld;
use bot_sim::{combat, ground, move_paths, terrain6};

const HERE: Coord = Coord { x: 2, y: 2 };

fn board(terrain: &str) -> Board {
    Board::from_megamek_board_str(&format!("size 5 5\nhex 0303 0 \"{terrain}\" \"\"\nend\n")).unwrap()
}

fn unit() -> Mech {
    let mut m = Mech::from_template(0, 0, 3);
    (m.pos, m.facing, m.heat, m.has_tsm) = (HERE, 0, 60, false);
    m
}

/// What the Heat Phase cools more in this place than on clear ground.
fn more(b: &Board, m: &Mech) -> i16 {
    let after = |b: &Board| {
        let mut u = [*m];
        combat::resolve_heat_phase(b, &mut u, &mut Rng::new(5));
        u[0].heat
    };
    let mut clear = b.clone();
    clear.hexes.iter_mut().for_each(|h| (h.snow, h.mud, h.swamp, h.sand) = (false, false, false, false));
    after(&clear) - after(b)
}

fn both(b: &Board, m: &Mech) -> i16 {
    assert_eq!(i16::from(terrain6::snow_cooling(b, m)), more(b, m), "the calculator and the Heat Phase");
    more(b, m)
}

#[test]
fn a_point_for_each_leg() {
    let b = board("snow:1");
    assert_eq!(both(&b, &unit()), 2, "p.125");
    assert_eq!(both(&board("snow:2"), &unit()), 2, "TER-R3");
    let mut m = unit();
    m.internal[LOC_LL] = 0;
    assert_eq!(both(&b, &m), 1, "each leg it still has");
    m.prone = true;
    assert_eq!(both(&b, &m), 4, "prone: whatever its legs");
    let mut quad = unit();
    quad.x6_mut().entity_kind = bot_sim::x6::QUAD;
    assert_eq!(terrain6::snow_cooling(&b, &quad), 4);
    for t in ["", "mud:1", "swamp:1", "sand:1"] {
        assert_eq!(both(&board(t), &unit()), 0, "{t}");
    }
}

#[test]
fn neither_power_nor_heat_sinks_matter() {
    let b = board("snow:1");
    let mut m = unit();
    m.shutdown = true;
    assert_eq!(both(&b, &m), 2);
    (m.active_heat_sinks, m.leg_heat_sinks) = (0, 0);
    assert_eq!(both(&b, &m), 2, "p.103");
    let mut cold = unit();
    cold.heat = 1;
    cold.active_heat_sinks = 0;
    cold.leg_heat_sinks = 0;
    let mut u = [cold];
    combat::resolve_heat_phase(&b, &mut u, &mut Rng::new(5));
    assert_eq!(u[0].heat, 0, "never below 0");
}

#[test]
fn on_a_roof_and_inside_a_building() {
    let mut b = board("snow:1");
    let at = |b: &Board, stand: u8| terrain6::snow_cooling(b, &{
        let mut m = unit();
        m.x6_mut().stand = stand;
        m
    });
    *b.bld_mut(HERE) = Bld { class: LIGHT, levels: 2, ..Default::default() };
    assert_eq!((at(&b, ROOF), at(&b, INSIDE)), (2, 0), "p.121: inside no benefit, but on a roof");
    *b.bld_mut(HERE) = Bld { class: LIGHT, kind: BRIDGE, deck: 3, ..Default::default() };
    assert_eq!((at(&b, DECK), at(&b, UNDER)), (2, 2), "Core names no deck; as MegaMek, fix 0331");
    *b.bld_mut(HERE) = Bld::default();
    assert_eq!(at(&b, GROUND), 2);
}

#[test]
fn without_structures_it_is_mains_answer() {
    for t in ["", "snow:1", "snow:1;woods:2", "mud:1"] {
        let b = board(t);
        for prone in [false, true] {
            let mut m = unit();
            m.prone = prone;
            assert_eq!(terrain6::snow_cooling(&b, &m), ground::snow_cooling(b.get(HERE), &m), "{t}");
        }
    }
}

#[test]
fn the_heat_phase_knows_the_roof() {
    let mut b = board("snow:1");
    *b.bld_mut(HERE) = Bld { class: LIGHT, levels: 2, ..Default::default() };
    for (stand, points) in [(ROOF, 2), (INSIDE, 0)] {
        let mut m = unit();
        m.x6_mut().stand = stand;
        assert_eq!(both(&b, &m), points, "p.121");
    }
}

#[test]
fn it_costs_no_mp_and_no_roll() {
    let mut b = board("snow:1");
    let mut m = unit();
    (m.heat, m.base_walk) = (0, 4);
    m.pos = HERE.neighbor(3);
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(&b, &[m], 0, s, &mut out));
    let mv = out.into_iter().find(|c| (c.dest, c.facing, c.mode, c.mp_spent) == (HERE, 0, MoveMode::Walk, 1)).expect("1 MP");
    assert_eq!(move_paths::path_psrs(&b, &m, &mv), 0);
    let (mut u, mut rng) = ([m], Rng::new(5));
    combat::apply_move_recorded(&mut b, &mut u, 0, mv, &mut rng, &mut 0);
    assert_eq!((u[0].pos, rng.roll_2d6()), (HERE, Rng::new(5).roll_2d6()));
}
