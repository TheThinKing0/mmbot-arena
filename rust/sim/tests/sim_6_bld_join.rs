//! What joined the simulator after buildings were written: tripods, superheavies, combustion engines, special armor, simultaneous fire and
//! armor-piercing shells, each at a building (Core pp.99, 135-137, 192, 236, 240-241).
use bot_sim::bld6::{Place, CIVILIAN, GROUND, HEAVY, INSIDE, LIGHT, MEDIUM, ROOF};
use bot_sim::bldfire6::{self, AT_BUILDING};
use bot_sim::combat::{self, WeaponDeclaration};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::x6::{Bld, HexAttackX6};
use bot_sim::{alternating_turns, attack_rules, big_meks, bldfall6, bldhit6, bldsight6, game_rules, los, move_rules};

fn at(row: i16) -> Coord {
    Coord::new(2, row - 1)
}

fn board(buildings: &[(i16, u8, u8)]) -> Board {
    let mut b = Board::new_flat(5, 8);
    for &(row, class, levels) in buildings {
        *b.bld_mut(at(row)) = Bld { class, levels, ..Default::default() };
    }
    b
}

fn unit(id: u8, team: u8, tons: u8, row: i16, facing: u8, stand: u8) -> Mech {
    let mut m = Mech::from_template(id, team, 3);
    (m.tonnage, m.pos, m.facing, m.base_walk) = (tons, at(row), facing, 4);
    m.x6_mut().stand = stand;
    m.armor = [30; 11];
    m.armor[LOC_HD] = 9;
    m.max_armor = m.armor;
    if tons > 100 {
        m.x6_mut().big_version = 1;
    }
    m
}

fn tripod(mut m: Mech) -> Mech {
    m.x6_mut().big_version = 1;
    m.x6_mut().entity_kind = big_meks::TRIPOD;
    m.x6_mut().center_leg = [30, 14, 30, 0, 0, 0, 63];
    m
}

fn on<T>(f: impl FnOnce() -> T) -> T {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    f()
}

fn menu(b: &Board, mechs: &[Mech]) -> Vec<MoveCandidate> {
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(b, mechs, 0, s, &mut out));
    out
}

fn into(b: &Board, mechs: &[Mech], row: i16, stand: u8) -> Vec<MoveCandidate> {
    menu(b, mechs).into_iter().filter(|c| c.dest == at(row) && c.x6().stand == stand && !c.end_prone).collect()
}

fn dice(want: &[u8]) -> Rng {
    (1..2_000_000).map(Rng::new).find(|r| {
        let mut r = *r;
        want.iter().all(|w| r.roll_2d6() == *w)
    }).expect("no such dice")
}

/// p.241: no MP for the building, no careful entry, and the entry roll fails without dice.
#[test]
fn a_superheavy_breaks_in() {
    on(|| {
        let b = board(&[(3, MEDIUM, 2)]);
        for (tons, mp, careful) in [(100, 2, true), (150, 1, false)] {
            let ways = into(&b, &[unit(0, 0, tons, 4, 0, GROUND)], 3, INSIDE);
            assert_eq!(ways.iter().filter(|c| c.facing == 0 && !c.run_path.careful()).map(|c| c.mp_spent).min(), Some(mp), "{tons} t");
            assert_eq!(ways.iter().any(|c| c.run_path.careful()), careful, "{tons} t, p.241");
            assert_eq!(ways.iter().any(|c| c.run_path.fails() != 0), careful, "{tons} t: no roll to fail on purpose");
        }
        // The first dice are the Destroy Check's: 9 brings a Medium building down, 8 does not.
        for (total, falls) in [(9, true), (8, false)] {
            let mut b = board(&[(3, MEDIUM, 2)]);
            let mut ms = [unit(0, 0, 150, 4, 0, GROUND)];
            let mv = into(&b, &ms, 3, INSIDE).into_iter().find(|c| c.facing == 0).unwrap();
            combat::apply_move_recorded(&mut b, &mut ms, 0, mv, &mut dice(&[total]), &mut 0);
            assert_eq!(b.bld(at(3)).class == 0, falls, "Destroy Check {total}");
            assert_eq!(ms[0].pos, at(3));
        }
    });
}

/// pp.136, 241: how many levels hide it, what a Level 2 building covers, and who may stand on its roof.
#[test]
fn a_superheavy_needs_three_levels() {
    on(|| {
        for levels in 1..=3 {
            for (tons, tall) in [(100, 2), (150, 3)] {
                let b = board(&[(3, HEAVY, levels)]);
                let mut t = unit(1, 1, tons, 3, 3, INSIDE);
                let a = unit(0, 0, 55, 7, 0, GROUND);
                let what = format!("{tons} t in {levels} levels");
                assert_eq!((bldsight6::hides(&b, &t), bldsight6::half_hidden_unit(&b, &t)), (levels >= tall, levels + 1 == tall), "{what}");
                let sight = los::combat_los(&b, &a, &t);
                assert_eq!((sight.has_los, sight.partial_cover), (true, levels + 1 == tall), "{what}");
                assert_eq!(bldhit6::dfa_target(&b, &t), levels < tall, "{what}: p.136");
                // A jumper one hex away and the roof above.
                let mut jumper = unit(0, 0, 40, 5, 0, GROUND);
                jumper.active_jump_jets = 6;
                let roof = !into(&b, &[jumper, t], 3, ROOF).is_empty();
                assert_eq!(roof, levels >= tall, "{what}: nobody stands on a roof that it reaches through");
                t.prone = true;
                assert_eq!((bldsight6::hides(&b, &t), bldsight6::half_hidden_unit(&b, &t)), (levels >= tall - 1, false), "{what}, prone");
            }
        }
    });
}

fn collapse(levels: u8, units: &mut [Mech], seed: u64) {
    let mut b = board(&[(2, HEAVY, levels)]);
    b.bld_mut(at(2)).doomed = 1;
    on(|| bldfall6::end_attack_phase(&mut b, units, |_| 0, &mut Rng::new(seed)));
}

/// p.137: half the Threshold for each level above its own height; a tripod's center leg is on the table (p.236).
#[test]
fn a_collapse_on_a_superheavy_and_on_a_tripod() {
    for (tons, levels, points) in [(100, 3, 7), (150, 3, 0), (150, 4, 7)] {
        let mut m = unit(0, 0, tons, 2, 0, INSIDE);
        (m.piloting, m.pilot_hits) = (0, 0);
        let before = m.total_armor();
        let mut hurt = 0;
        for seed in 1..60 {
            let mut u = [m];
            collapse(levels, &mut u, seed);
            hurt = before - u[0].total_armor();
            if !u[0].prone {
                break;
            }
        }
        assert_eq!(u32::from(hurt), points, "{tons} t under {levels} levels");
    }
    let mut center = 0;
    for seed in 1..300 {
        let mut u = [tripod(unit(0, 0, 75, 2, 0, INSIDE))];
        collapse(6, &mut u, seed);
        center += u32::from(u[0].x6().center_leg[0] < 30);
    }
    assert!(center > 20, "{center} of 299 collapses struck the center leg");
}

/// p.202: reflective armor takes a fall double, on the locations that have it.
#[test]
fn patchwork_armor_under_a_collapse() {
    let mut lost = [0u32; 2];
    for seed in 1..200 {
        for (k, mask) in [(0, 0), (1, 1 << LOC_CT)] {
            let mut m = unit(0, 0, 80, 2, 0, INSIDE);
            m.piloting = 0;
            m.x6_mut().armor_kind = ARMOR_KIND_IMPACT_RESISTANT;
            m.x6_mut().patchwork = mask;
            let mut u = [m];
            collapse(5, &mut u, seed);
            lost[k] += u32::from(m.total_armor()) - u32::from(u[0].total_armor());
        }
    }
    assert!(lost[0] < lost[1], "{lost:?}: armor against impacts everywhere loses less than in one location");
}

/// p.99: an engine that burns fuel may stall after a failed roll, the one for a forced entry too.
#[test]
fn a_combustion_engine_stalls_in_the_doorway() {
    on(|| {
        let mut stalled = 0;
        for seed in 1..400 {
            let mut b = board(&[(3, HEAVY, 2)]);
            let mut m = unit(0, 0, 70, 4, 0, GROUND);
            m.x6_mut().set_drive(bot_sim::industrial::ICE);
            let mut ms = [m];
            let mv = into(&b, &ms, 3, INSIDE).into_iter().find(|c| c.facing == 0 && c.run_path.fails() == 0 && !c.run_path.careful()).unwrap();
            combat::apply_move_recorded(&mut b, &mut ms, 0, mv, &mut Rng::new(seed), &mut 0);
            stalled += u32::from(ms[0].x6().stalled());
        }
        assert!(stalled > 5, "{stalled} of 399");
    });
}

/// p.192: an armor-piercing shell hits and damages a building as any other; nothing there takes a critical hit.
#[test]
fn armor_piercing_shells_at_a_building() {
    on(|| {
        let b = board(&[(2, HEAVY, 2)]);
        let mut m = unit(0, 0, 80, 7, 0, GROUND);
        (m.num_weapons, m.num_ammo) = (0, 0);
        m.add_weapon(WeaponType::AC10, LOC_CT, false).unwrap();
        m.add_ammo(WeaponType::AC10, LOC_LT, 1);
        m.add_ammo(WeaponType::AC10, LOC_RT, 1);
        m.ammo[1].munition = Munition::ArmorPiercing;
        let shot = |bin| HexAttackX6 { bin, kind: AT_BUILDING, ..Default::default() };
        let tn = |bin| bldfire6::to_hit_shot(&b, &m, 0, at(2), 0, false, &shot(bin)).unwrap();
        assert_eq!(tn(2), tn(1));
        assert_eq!([1, 2].map(|bin| bldfire6::hit_points(&m, 0, &shot(bin), 5)), [10, 10]);
    });
}

/// Simultaneous fire: both sides have declared before anything falls. A leg hit of the first volley breaks the Level 1 building (p.136); the
/// Mek inside still fires as it stood, and what is aimed at it after the collapse is resolved.
#[test]
fn shots_out_of_and_into_a_building_that_falls_first() {
    on(|| {
        alternating_turns::blind::enable();
        let gun = |mut m: Mech, w| {
            (m.gunnery, m.num_weapons, m.num_ammo) = (0, 0, 0);
            m.add_weapon(w, LOC_CT, false).unwrap();
            m
        };
        let (mut fell, mut answered, mut late) = (0, 0, 0);
        for seed in 1..200 {
            let mut b = board(&[(3, LIGHT, 1)]);
            let start = [gun(unit(0, 0, 80, 4, 0, GROUND), WeaponType::PPC), gun(unit(1, 0, 80, 7, 0, GROUND), WeaponType::PPC),
                gun(unit(2, 1, 80, 3, 3, INSIDE), WeaponType::PPC)];
            let mut u = start;
            let orders = [(0, 2), (1, 2), (2, 1)].map(|(i, t)| WeaponDeclaration { target_idx: t, weapon_mask: 1, ..WeaponDeclaration::hold(i) });
            alternating_turns::clear();
            orders.iter().for_each(|&d| alternating_turns::declare(d));
            combat::resolve_declared_weapon_phase(&mut b, &mut u, &orders, &mut Rng::new(seed));
            alternating_turns::clear();
            let gone = b.bld(at(3)).class == 0;
            fell += u32::from(gone);
            answered += u32::from(gone && u[1].total_armor() < start[1].total_armor());
            late += u32::from(gone && u[2].total_armor() < start[2].total_armor());
        }
        assert!(fell > 20 && answered > 15 && late > 10, "{fell} fell, {answered} still fired, {late} were hit");
    });
}

#[test]
fn a_civilian_building_does_not_stop_a_superheavy() {
    on(|| {
        let mut b = board(&[(3, CIVILIAN, 2)]);
        let mut ms = [unit(0, 0, 150, 4, 0, GROUND)];
        let mv = into(&b, &ms, 3, INSIDE).into_iter().find(|c| c.facing == 0).unwrap_or_else(|| into(&b, &ms, 3, GROUND)[0]);
        combat::apply_move_recorded(&mut b, &mut ms, 0, mv, &mut Rng::new(3), &mut 0);
        let here: Place = (ms[0].pos, ms[0].x6().stand);
        assert_eq!((b.bld(at(3)).class, here), (0, (at(3), GROUND)), "p.132");
    });
}

/// p.236: a tripod kicks where its torso faces. Its turn in the Physical Attack Phase is one hexside of twist wide, as MegaMek deals it.
#[test]
fn a_tripod_strikes_where_its_torso_faces() {
    on(|| {
        let b = board(&[(3, HEAVY, 1)]);
        let kicks = |m: &Mech| bldhit6::options(&b, m, 0).iter().any(|d| d.kind == combat::PhysicalKind::Kick);
        for (facing, twist, fired, kick, turn) in [(0, 0, false, true, true), (0, 2, true, false, false), (3, 3, true, true, true), (3, 0, false, false, false)] {
            let mut m = tripod(unit(0, 0, 75, 4, facing, GROUND));
            (m.torso_twist, m.twisted_in_weapon_phase) = (twist, fired);
            m.arm_has_hand = [true; 2];
            assert_eq!(kicks(&m), kick, "facing {facing}, torso {twist}");
            assert_eq!(bldhit6::reaches_structure(&b, &m), turn, "facing {facing}, torso {twist}");
        }
        // An enemy right behind it gives an untwisted tripod no turn either.
        let flat = Board::new_flat(5, 8);
        let mut m = tripod(unit(0, 0, 75, 4, 3, GROUND));
        let foe = unit(1, 1, 75, 3, 3, GROUND);
        assert!(!alternating_turns::physical_turn_eligible(&flat, &[m, foe], 0));
        m.facing = 0;
        assert!(alternating_turns::physical_turn_eligible(&flat, &[m, foe], 0));
    });
}

/// p.133: an entry fails on purpose where bringing the building down gains something, an enemy on its roof, and not to be spared the next
/// building of the path.
#[test]
fn an_entry_fails_on_purpose_only_for_a_gain() {
    on(|| {
        let b = board(&[(4, MEDIUM, 2), (3, MEDIUM, 2)]);
        let me = unit(0, 0, 70, 5, 0, GROUND);
        let mut above = unit(1, 1, 55, 4, 3, ROOF);
        for (ms, gains) in [(vec![me], false), (vec![me, { above.team = 1; above }], true), (vec![me, { above.team = 0; above }], false)] {
            let mut all = menu(&b, &ms);
            let through = |c: &&MoveCandidate| c.dest == at(3) && c.run_path.fails() & 1 != 0;
            assert!(all.iter().any(|c| through(&c)), "both ways are open to a player");
            let one = *all.iter().find(|c| through(c) && c.run_path.fails() == 1).unwrap();
            assert_eq!(bot_sim::bldmove6::honest(&b, &ms, 0, one).run_path.fails(), u16::from(gains));
            bot_sim::bldmove6::settle_failures(&b, &ms, 0, &mut all);
            assert_eq!(all.iter().any(|c| c.run_path.fails() != 0), gains);
        }
    });
}
