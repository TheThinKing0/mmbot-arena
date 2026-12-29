//! A unit on a deck is not in the water under it: ECM and anti-missile systems ask for the unit's own depth (Core pp.127, 196).
//! The quad under a death from above is in `sim_6_bld_6`.
use bot_sim::bld6::{BRIDGE, DECK, GROUND, HEAVY, UNDER};
use bot_sim::combat::is_under_enemy_ecm;
use bot_sim::ecm6;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::special6::ams_covering;
use bot_sim::x6::Bld;

const BRIDGE_HEX: Coord = Coord { x: 8, y: 16 };

/// A bridge, its deck at Level 1, over water of this depth.
fn bridge(depth: u8) -> Board {
    let mut b = Board::new_flat(17, 30);
    b.get_mut(BRIDGE_HEX).water = depth;
    *b.bld_mut(BRIDGE_HEX) = Bld { class: HEAVY, kind: BRIDGE, deck: 1, ..Default::default() };
    b
}

fn unit(id: u8, team: u8, at: Coord, facing: u8, stand: u8) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "Water", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
    (m.pos, m.facing) = (at, facing);
    if stand != GROUND {
        m.x6_mut().stand = stand;
    }
    m
}

fn fit_ecm(m: &mut Mech) {
    m.has_ecm = true;
    m.push_crit(LOC_RT, CritSlot::ECM);
}

/// p.196 (rules.md:6455): "If an Electronics component is in a location on a 'Mech that is above the surface of a water hex, it cannot
/// transmit information to or otherwise affect submerged 'Mechs", and one in a submerged location cannot affect "'Mechs above the
/// water line". A unit on a deck is above it, whatever lies below.
#[test]
fn an_ecm_field_reaches_the_deck_and_not_the_water_below() {
    let lake = Coord::new(8, 13);
    // Depth under the bridge, the unit's place: reached by a suite on dry land, by one on the bottom of Depth 2.
    for (depth, stand, dry, wet) in [(1, DECK, true, false), (2, DECK, true, false), (1, UNDER, true, true), (2, UNDER, false, true)] {
        for sunk in [false, true] {
            let mut b = bridge(depth);
            b.get_mut(lake).water = if sunk { 2 } else { 0 };
            let mut ms = vec![unit(0, 0, BRIDGE_HEX, 0, stand), unit(1, 1, lake, 3, GROUND)];
            fit_ecm(&mut ms[1]);
            let want = if sunk { wet } else { dry };
            let why = format!("Depth {depth}, place {stand}, suite under water {sunk}");
            assert_eq!(ecm6::around(&b, &ms, &ms[0]).attacker(), want, "{why}");
            assert_eq!(ecm6::pair(&b, &ms, &ms[0], &ms[1]).attacker(), want, "{why}");
            assert_eq!(is_under_enemy_ecm(&b, &ms, 0, ms[0].pos), want, "{why}");
        }
    }
}

/// The review's case: the carrier on the deck covers itself against an attack with a guided weapon.
#[test]
fn a_carrier_on_a_deck_covers_itself() {
    for depth in [0, 1, 2] {
        let b = bridge(depth);
        let mut ms = vec![unit(0, 0, Coord::new(8, 26), 0, GROUND), unit(1, 1, BRIDGE_HEX, 3, DECK)];
        fit_ecm(&mut ms[1]);
        let f = ecm6::pair(&b, &ms, &ms[0], &ms[1]);
        assert!(f.target() && !f.attacker(), "Depth {depth}, 10 hexes away");
        assert!(ecm6::lone(&b, &ms[0], &ms[1]).target(), "Depth {depth}");
        // A forecast copy counts where it stands, not where the roster has the unit.
        let mut below = ms[1];
        below.x6_mut().stand = UNDER;
        ms.push(unit(2, 1, Coord::new(8, 14), 3, GROUND));
        ms[1].has_ecm = false;
        below.has_ecm = false;
        fit_ecm(&mut ms[2]);
        assert_eq!([&ms[1], &below].map(|t| ecm6::pair(&b, &ms, &ms[0], t).target()), [true, depth < 2], "Depth {depth}");
    }
}

/// p.127 (rules.md:3268): "To be considered underwater (i.e., fully submerged), a 'Mech must be standing in a Depth 2 or deeper water
/// hex, or lying prone in a Depth 1 or deeper water hex." On the deck it is in neither, and its anti-missile system engages.
#[test]
fn an_ams_on_a_deck_is_dry() {
    for (depth, prone, stand, works) in [(2, false, DECK, true), (1, true, DECK, true), (2, false, UNDER, false), (1, true, UNDER, false), (1, false, UNDER, true)] {
        let mut m = unit(1, 1, BRIDGE_HEX, 3, stand);
        m.prone = prone;
        assert!(m.add_ams(LOC_LT, false));
        m.push_crit(LOC_LT, CritSlot::AMS);
        m.ams_ammo = 12;
        let covers = ams_covering(&bridge(depth), &m, Coord::new(8, 22));
        assert_eq!(covers != 0, works, "Depth {depth}, prone {prone}, place {stand}");
    }
}
