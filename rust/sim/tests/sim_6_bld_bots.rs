//! What structures ask of a bot: always an answer, and only one that the rules take (Core pp.131-137).
use bot_sim::bld6::{self, BRIDGE, CIVILIAN, GROUND, HEAVY, INSIDE, LIGHT, MEDIUM, ROOF};
use bot_sim::bldcalc6;
use bot_sim::bot::{self, LosCache};
use bot_sim::combat::{GameState, WeaponDeclaration};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, MoveScratch};
use bot_sim::queen_bot::{self, QueenScratch};
use bot_sim::queen_planner::{choose_planned_move, PlannerConfig, PlannerScratch};
use bot_sim::x6::{Bld, Span};
use bot_sim::{attack_rules, game_rules, los, move_rules};

fn on<T>(f: impl FnOnce() -> T) -> T {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    f()
}

/// A town: a row of buildings of three classes, a civilian one, and a bridge over water.
fn town() -> Board {
    let mut b = Board::new_flat(10, 12);
    for (x, y, class, levels) in [(2, 5, LIGHT, 1), (3, 5, MEDIUM, 2), (4, 5, HEAVY, 3), (6, 6, CIVILIAN, 1), (7, 4, HEAVY, 1), (3, 7, HEAVY, 2)] {
        *b.bld_mut(Coord::new(x, y)) = Bld { class, levels, ..Default::default() };
    }
    let deck: Vec<Coord> = (1..4).map(|y| Coord::new(5, y)).collect();
    for &c in &deck {
        b.get_mut(c).water = 2;
        *b.bld_mut(c) = Bld { class: HEAVY, kind: BRIDGE, deck: 1, ..Default::default() };
    }
    b.spans_mut().push(Span { original: deck, destroyed: vec![] });
    b
}

fn unit(id: u8, team: u8, x: i16, y: i16, facing: u8, stand: u8) -> Mech {
    let mut m = Mech::from_template(id, team, id % 4);
    (m.pos, m.facing) = (Coord::new(x, y), facing);
    if stand != GROUND {
        m.x6_mut().stand = stand;
    }
    m
}

fn sides() -> Vec<Mech> {
    vec![unit(0, 0, 3, 5, 0, INSIDE), unit(1, 0, 4, 8, 0, GROUND), unit(2, 1, 3, 3, 3, GROUND), unit(3, 1, 7, 4, 3, INSIDE)]
}

#[test]
fn every_bot_answers_with_a_move_of_the_menu() {
    on(|| {
        let (b, u) = (town(), sides());
        for i in 0..u.len() {
            let (mut scratch, mut menu, mut own) = (MoveScratch::default(), vec![], vec![]);
            enumerate_moves(&b, &u, i, &mut scratch, &mut menu);
            assert!(!menu.is_empty());
            let pretender = bot::choose_move(&b, &u, i, &mut scratch, &mut own);
            let queen = queen_bot::choose_queen_move(&b, &u, i, &mut QueenScratch::default());
            let planner = choose_planned_move(&PlannerConfig::default(), &b, &u, i, None, &mut PlannerScratch::default());
            for (who, mv) in [("Pretender", pretender), ("Queen", queen), ("planner", planner)] {
                assert!(menu.contains(&mv), "{who}, unit {i}: {}", mv.key());
            }
        }
    });
}

/// Rounds to the end by both bots: each choice is resolved, nothing is refused.
#[test]
fn rounds_in_a_town_are_played() {
    on(|| {
        for seed in 1..=20 {
            let mut g = GameState::new(town(), sides(), seed);
            let (mut q, mut p, mut buf) = (QueenScratch::default(), MoveScratch::default(), vec![]);
            for _ in 0..8 {
                if g.winner().is_some() {
                    break;
                }
                queen_bot::run_versus_turn(&mut g, seed % 2 == 0, seed % 2 == 1, &mut q, &mut p, &mut buf);
                for m in g.mechs.iter().filter(|m| m.alive) {
                    let (class, stand) = (g.board.bld(m.pos).class, m.x6().stand);
                    assert_eq!(class == 0, stand == GROUND, "seed {seed}: a place without its structure, or none in one");
                }
            }
        }
    });
}

/// The two places of a hex are two lines; nothing of the one is found under the other.
#[test]
fn the_cache_of_lines_tells_the_roof_from_the_inside() {
    on(|| {
        let (b, u) = (town(), sides());
        let mut cache = LosCache::default();
        cache.reset(&b, u.len());
        let mut at = u[0];
        for stand in [INSIDE, ROOF, INSIDE, ROOF] {
            at.x6_mut().stand = stand;
            for (k, e) in u.iter().enumerate().skip(1) {
                assert_eq!(cache.unit_out(&b, &at, k, e), los::unit_los(&b, &at, e));
                assert_eq!(cache.unit_in(&b, &at, k, e), los::unit_los(&b, e, &at));
            }
        }
    });
}

/// A policy's choice that cannot be made leaves the shared one. It is no refusal of the turn.
#[test]
fn a_wrong_choice_at_a_structure_is_the_shared_one() {
    on(|| {
        let mut b = Board::new_flat(5, 8);
        *b.bld_mut(Coord::new(2, 1)) = Bld { class: LIGHT, levels: 8, ..Default::default() };
        let mut u = vec![unit(0, 0, 2, 3, 0, GROUND), unit(1, 1, 2, 1, 3, INSIDE)];
        for w in 0..u[0].num_weapons as usize {
            u[0].weapons[w].wtype = WeaponType::PPC;
        }
        let decide = || bldcalc6::decide(&b, &u, &mut WeaponDeclaration::hold(0), false, true);
        let shared = decide();
        assert!(!shared.is_empty());
        let mut elsewhere = shared.clone();
        elsewhere[0].hex = Coord::new(0, 7);
        let mut twice = shared.clone();
        twice.push(shared[0]);
        let mut anothers = shared.clone();
        anothers[0].attacker = 1;
        for wrong in [elsewhere, twice, anothers] {
            bldcalc6::choose(0, wrong);
            assert_eq!(decide(), shared);
        }
    });
}

/// An empty table of structures and none at all give the same scores and the same fire.
#[test]
fn without_structures_the_bots_are_mains() {
    on(|| {
        let bare = Board::new_flat(10, 12);
        let mut empty = bare.clone();
        empty.bld_mut(Coord::new(0, 0));
        assert!(!bare.has_bld() && empty.has_bld());
        let mut u = sides();
        u.iter_mut().for_each(|m| m.x6_mut().stand = GROUND);
        assert!(u.iter().all(Mech::x6_empty));
        for i in 0..u.len() {
            let mut menu = vec![];
            enumerate_moves(&bare, &u, i, &mut MoveScratch::default(), &mut menu);
            for c in &menu {
                assert_eq!(bot::score_move_candidate(&bare, &u, i, c), bot::score_move_candidate(&empty, &u, i, c), "unit {i}: {}", c.key());
            }
            let ask = |b: &Board| (bot::choose_weapon_declaration(b, &u, i), queen_bot::choose_queen_weapon_declaration(b, &u, i), bot::best_physical(b, &u, i).1);
            assert!(ask(&bare) == ask(&empty), "unit {i}");
        }
        assert_eq!(bld6::place(&u[0]).1, GROUND);
    });
}

/// A controlled game position. The shelter is one step off the line of fire. Require a strictly better score than every outdoor end.
#[test]
fn scored_game_enters_for_cover() {
    on(|| {
        use bot_sim::combat;
        let shelter = Coord::new(3, 5);
        let mut b = Board::new_flat(5, 12);
        *b.bld_mut(shelter) = Bld { class: LIGHT, levels: 2, ..Default::default() };
        let mut actor = unit(0, 0, 2, 6, 1, GROUND);
        actor.base_walk = 2;
        actor.base_jump = 0;
        actor.active_jump_jets = 0;
        actor.boosters = Default::default();
        let mut enemy = unit(1, 1, 2, 0, 3, GROUND);
        enemy.moved_this_turn = true;
        for m in [&mut actor, &mut enemy] {
            m.num_weapons = 1;
            m.weapons[0].wtype = WeaponType::PPC;
            m.weapons[0].loc = LOC_CT as u8;
        }
        let mut g = GameState::new(b, vec![actor, enemy], 17);
        let mut menu = vec![];
        let chosen = bot::choose_move(&g.board, &g.mechs, 0, &mut MoveScratch::default(), &mut menu);
        let score = |c| bot::score_move_candidate(&g.board, &g.mechs, 0, c);
        let best_outside = menu.iter().filter(|c| c.x6().stand == GROUND && c.run_path.attack().is_none())
            .map(score).fold(f32::NEG_INFINITY, f32::max);
        println!("shelter {} {:.3}, best outside {:.3}", chosen.key(), score(&chosen), best_outside);
        assert_eq!((chosen.dest, chosen.x6().stand), (shelter, INSIDE));
        assert!(best_outside.is_finite() && score(&chosen) > best_outside);
        let plain = Board::new_flat(5, 12);
        let control = bot::choose_move(&plain, &g.mechs, 0, &mut MoveScratch::default(), &mut vec![]);
        assert_ne!(control.dest, shelter, "remove the shelter, and another move wins");
        let mut exposed = actor;
        exposed.pos = shelter;
        let mut inside = exposed;
        inside.x6_mut().stand = INSIDE;
        assert!(los::unit_los(&g.board, &enemy, &inside).modifier > los::unit_los(&g.board, &enemy, &exposed).modifier);
        combat::apply_move(&mut g.board, &mut g.mechs, 0, chosen, &mut g.rng);
        assert_eq!(g.mechs[0].x6().stand, INSIDE);
    });
}

/// Use the ordinary fire chooser and phase resolver. Record the opportunity
/// cost before the roll. The seed can change the outcome but never the choice.
#[test]
fn scored_game_shoots_a_support_and_opens_a_screen() {
    on(|| {
        use bot_sim::{alternating_turns, combat, fire_smoke};
        for occupied in [true, false] {
            let mut b = Board::new_flat(5, 10);
            let site = Coord::new(2, 3);
            *b.bld_mut(site) = Bld { class: LIGHT, levels: 8, ..Default::default() };
            let mut actor = unit(0, 0, 2, 6, 0, GROUND);
            let mut enemy = unit(1, 1, 2, if occupied { 3 } else { 1 }, 3, if occupied { INSIDE } else { GROUND });
            enemy.num_weapons = 0;
            actor.num_weapons = 1;
            actor.weapons[0].wtype = WeaponType::PPC;
            let mut game = GameState::new(b, vec![actor, enemy], 23);
            let direct = queen_bot::choose_queen_weapon_declaration(&game.board, &game.mechs, 0);
            let alternative = alternating_turns::declaration_value(&game.board, &game.mechs, &direct);
            let rows = bldcalc6::volleys(&game.board, &game.mechs, 0, None);
            let best = &rows[0];
            assert!(best.value > alternative && best.value > 0.0);
            println!("occupied={occupied} structure {:.3}, direct {:.3}, collapse {:.3}", best.value, alternative, best.p_destroyed);
            combat::resolve_weapon_phase(&mut game.board, &mut game.mechs, &[direct, WeaponDeclaration::hold(1)], &mut game.rng);
            let actual = fire_smoke::last_attacks();
            assert_eq!(actual, best.attacks);
            assert_eq!(actual[0].hex, site);
            assert!(game.mechs[0].weapon_heat_this_turn > 0);
        }
    });
}
