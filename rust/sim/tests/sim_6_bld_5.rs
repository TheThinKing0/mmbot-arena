//! U5: structures as targets, the damage ledger, collapse at the end of the phase (Core pp.66, 73, 110, 131, 135-137).
use bot_sim::bld6::{CASTLE_BRIAN, CIVILIAN, GROUND, HEAVY, INSIDE, LIGHT, MEDIUM, ROOF};
use bot_sim::bldcalc6::{self, p_check, p_destroy};
use bot_sim::bldfall6;
use bot_sim::bldfire6::{self, Ledger, AT_BUILDING};
use bot_sim::combat::{resolve_weapon_phase, WeaponDeclaration};
use bot_sim::fire_smoke::HexAttack;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::x6::{Bld, HexAttackX6};
use bot_sim::{alternating_turns, attack_rules, combat, game_rules, los, move_rules};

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
    (m.tonnage, m.pos, m.facing) = (tons, at(row), facing);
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
    (1..2_000_000).map(Rng::new).find(|r| {
        let mut r = *r;
        want.iter().all(|w| r.roll_2d6() == *w)
    }).expect("no such dice")
}

fn next(rng: Rng) -> u8 {
    let mut r = rng;
    r.roll_2d6()
}

fn on<T>(f: impl FnOnce() -> T) -> T {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    f()
}

#[test]
fn target_numbers() {
    on(|| {
        let b = board(&[(2, HEAVY, 2)]);
        let mut a = unit(0, 0, 80, 6, 0, GROUND);
        a.weapons[0].wtype = WeaponType::PPC;
        let at_two = |a: &Mech| bldfire6::to_hit(&b, a, 0, at(2), 0, false);
        assert_eq!(at_two(&a), Some(i32::from(a.gunnery) - 4), "F0.5, pp.64, 135");
        assert_eq!(bldfire6::to_hit(&b, &a, 0, at(4), 0, false), None, "no structure there");
        a.pos = at(3);
        assert!(at_two(&a).unwrap() <= 2, "p.135: from an adjacent hex every attack hits");
        a.facing = 3;
        assert_eq!(at_two(&a), None, "out of arc");
        a.pos = at(2);
        assert_eq!(at_two(&a), None, "C9: its own hex");
    });
}

#[test]
fn f12_5_one_level_is_enough() {
    on(|| {
        for (hill, seen) in [(3, true), (5, true), (6, false)] {
            let mut b = board(&[(2, HEAVY, 6)]);
            b.get_mut(at(3)).elevation = hill;
            let tn = bldfire6::to_hit(&b, &unit(0, 0, 55, 5, 0, GROUND), 0, at(2), 0, false);
            assert_eq!(tn.is_some(), seen, "hill {hill}");
        }
    });
}

#[test]
fn f13_1_largest_cluster() {
    for (w, dist, shots, points) in [(WeaponType::SRM6, 4, 1, 12), (WeaponType::LRM20, 9, 1, 20), (WeaponType::UAC5, 4, 2, 10),
        (WeaponType::UAC5, 4, 1, 5), (WeaponType::MRM30, 4, 1, 30)] {
        assert_eq!(bldfire6::full_damage(&w.spec(), w, dist, shots), points, "{w:?}");
    }
}

/// Marked for collapse, and the dice after the checks.
fn check(class: u8, hits: &[(usize, u32)], rolls: &[u8]) -> (bool, Rng) {
    let mut b = board(&[(2, class, 2)]);
    let mut ledger = Ledger::default();
    hits.iter().for_each(|&(a, points)| ledger.add(a, at(2), points));
    let mut rng = dice(rolls);
    hits.iter().for_each(|&(a, _)| ledger.finish(&mut b, a, &mut rng));
    assert!(hits.iter().all(|h| ledger.points(h.0, at(2)) == 0), "p.135: the damage is gone");
    assert_eq!(b.bld(at(2)).class, class, "it stands until the end of the phase");
    (b.bld(at(2)).doomed != 0, rng)
}

#[test]
fn destroy_checks() {
    // F0.5, F13.3, F1.7
    for (class, points, roll, gone) in [(HEAVY, 20, 10, true), (HEAVY, 20, 9, false), (HEAVY, 15, 9, false), (HEAVY, 21, 9, true),
        (HEAVY, 31, 8, true), (CASTLE_BRIAN, 30, 12, true), (CASTLE_BRIAN, 20, 12, false), (LIGHT, 10, 7, true)] {
        assert_eq!(check(class, &[(0, points)], &[roll]).0, gone, "class {class}, {points} points, roll {roll}");
    }
}

#[test]
fn no_check_without_the_threshold_or_against_a_civilian_hex() {
    let (gone, rng) = check(HEAVY, &[(0, 10), (1, 10)], &[12, 2]);
    assert!(!gone && next(rng) == 12, "F0.6: attackers do not add up");
    let (gone, rng) = check(CIVILIAN, &[(0, 1)], &[12, 2]);
    assert!(gone && next(rng) == 12, "p.135");
}

fn drop_hex(b: &mut Board, units: &mut [Mech], seed: u64) {
    b.bld_mut(at(2)).doomed = 1;
    let gone = on(|| bldfall6::end_attack_phase(b, units, |_| 0, &mut Rng::new(seed)));
    assert_eq!(gone, [at(2)]);
    assert_eq!(b.bld(at(2)), Bld::default());
    assert!(b.get(at(2)).rubble && b.get(at(2)).rough, "p.136");
}

#[test]
fn f7_1_collapse_on_the_occupant() {
    for seed in 1..60 {
        let mut b = board(&[(2, HEAVY, 3)]);
        let mut u = [unit(0, 0, 70, 2, 0, INSIDE)];
        drop_hex(&mut b, &mut u, seed);
        if u[0].gyro_hits > 0 {
            continue; // a critical hit through the armour
        }
        assert_eq!((lost(&u[0]), u[0].prone, u[0].x6().stand), (7, false, GROUND));
        assert_eq!(u[0].armor[ARMOR_CTR..], u[0].max_armor[ARMOR_CTR..], "p.137: from the front");
    }
}

#[test]
fn c4b_one_roll_for_twenty_points() {
    // Atlas in Heavy 5: 21 points
    let falls = |taken: u16| (1..400).filter(|&seed| {
        let mut b = board(&[(2, HEAVY, 5)]);
        let mut u = [unit(0, 0, 100, 2, 0, INSIDE)];
        u[0].damage_taken_this_phase = taken;
        drop_hex(&mut b, &mut u, seed);
        u[0].prone && u[0].gyro_hits == 0
    }).count();
    assert!((60..180).contains(&falls(0)), "a roll at 6 fails 10 times in 36");
    assert_eq!(falls(20), 0, "p.110: the roll for 20 points was made before the collapse");
}

#[test]
fn f7_7_the_roof_falls() {
    let mut b = board(&[(2, HEAVY, 3)]);
    let mut u = [unit(0, 0, 55, 2, 0, ROOF)];
    drop_hex(&mut b, &mut u, 3);
    assert_eq!((lost(&u[0]), u[0].prone, u[0].pos, u[0].x6().stand), (24, true, at(2), GROUND));
}

#[test]
fn f7_2_and_f7_3_one_inside_and_one_on_the_roof() {
    let mut seen = [0; 2];
    for seed in 1..200 {
        let mut b = board(&[(2, HEAVY, 3)]);
        let mut u = [unit(0, 0, 70, 2, 0, INSIDE), unit(1, 1, 55, 2, 0, ROOF)];
        drop_hex(&mut b, &mut u, seed);
        if u[0].gyro_hits > 0 {
            continue;
        }
        assert_eq!(lost(&u[1]), 24, "p.115: 6 x 4, whether it hits or not");
        let hit = u[1].pos == at(2);
        seen[usize::from(hit)] += 1;
        if hit {
            assert_eq!(u[0].pos.distance(at(2)), 1, "p.116: displaced");
            assert_eq!(lost(&u[0]), if u[0].prone { 20 } else { 13 }, "7 + 6, and 7 for a failed roll");
        } else {
            assert_eq!((u[0].pos, lost(&u[0]), u[1].pos.distance(at(2))), (at(2), 7, 1));
        }
    }
    assert!(seen[0] > 40 && seen[1] > 60, "{seen:?}");
}

#[test]
fn c11_a_miss_lands_on_the_next_roof() {
    let mut seen = 0;
    for (levels, points, stand) in [(1, 18, ROOF), (5, 24, INSIDE)] {
        for seed in 1..100 {
            let mut b = board(&[(2, HEAVY, 3)]);
            for dir in 0..6 {
                *b.bld_mut(at(2).neighbor(dir)) = Bld { class: HEAVY, levels, ..Default::default() };
            }
            let mut u = [unit(0, 0, 70, 2, 0, INSIDE), unit(1, 1, 55, 2, 0, ROOF)];
            drop_hex(&mut b, &mut u, seed);
            if u[1].pos != at(2) && !b.get(u[1].pos).rubble {
                assert_eq!((lost(&u[1]), u[1].x6().stand), (points, stand), "a roof above it is no landing place");
                seen += 1;
            }
        }
    }
    assert!(seen > 40);
}

#[test]
fn c4_the_building_comes_down_before_the_roll() {
    let next_to = Bld { class: LIGHT, levels: 5, ..Default::default() };
    let mut seen = 0;
    for seed in 1..400 {
        let mut b = board(&[(2, HEAVY, 3)]);
        for dir in 0..6 {
            *b.bld_mut(at(2).neighbor(dir)) = next_to;
        }
        let mut u = [unit(0, 0, 70, 2, 0, INSIDE), unit(1, 1, 55, 2, 0, ROOF)];
        drop_hex(&mut b, &mut u, seed);
        if u[0].pos != at(2) && b.get(u[0].pos).rubble && u[0].gyro_hits == 0 {
            let more = lost(&u[0]) - 13 - bot_sim::bld6::collapse_damage(next_to, 2);
            assert_eq!(more, if u[0].prone { 7 } else { 0 }, "it stood when the building fell on it");
            seen += 1;
        }
    }
    assert!(seen > 0);
}

#[test]
fn bld_c6_a_start_on_a_roof_is_weighed() {
    on(|| {
        for (roll, falls) in [(12, true), (2, false)] {
            let mut b = board(&[(2, HEAVY, 2)]);
            let mut u = [unit(0, 0, 100, 2, 0, ROOF)];
            bldfall6::weigh_placed(&mut b, &mut u, |_| true, &mut dice(&[roll]));
            assert_eq!((b.bld(at(2)).class == 0, u[0].prone), (falls, falls), "p.134");
            assert_eq!(u[0].damage_taken_this_phase, 0, "no part of the first Movement Phase");
        }
        let mut b = board(&[(2, CIVILIAN, 2)]);
        bldfall6::weigh_placed(&mut b, &mut [unit(0, 0, 55, 2, 0, INSIDE)], |_| true, &mut Rng::new(1));
        assert_eq!(b.bld(at(2)).class, 0, "p.132");
        let mut b = board(&[(2, CIVILIAN, 2)]);
        bldfall6::weigh_placed(&mut b, &mut [unit(0, 0, 55, 2, 0, INSIDE)], |_| false, &mut Rng::new(1));
        assert_eq!(b.bld(at(2)).class, CIVILIAN, "a unit that stood there before");
    });
}

/// Where a unit placed without a word on its level stands, and what the start of a game does to it.
#[test]
fn a_game_begins_with_every_unit_in_its_place() {
    use bot_sim::bld6::{BRIDGE, DECK, HARDENED, MEDIUM, UNDER, WALL};
    let begin = |tons: u8, b: Bld, stand: u8, rng: &mut Rng| {
        let mut board = board(&[]);
        *board.bld_mut(at(2)) = b;
        if b.kind == BRIDGE {
            board.spans_mut().push(bot_sim::x6::Span { original: vec![at(2)], destroyed: vec![] });
        }
        let mut u = [unit(0, 0, tons, 2, 0, stand)];
        bldfall6::begin_game(&mut board, &mut u, rng);
        (u[0].x6().stand, u[0].prone, board.bld(at(2)).class)
    };
    let house = |class: u8, kind: u8| Bld { class, kind, levels: 3, ..Default::default() };
    let bridge = |class: u8, deck: u8| Bld { class, kind: BRIDGE, deck, ..Default::default() };
    on(|| {
        let mut rng = Rng::new(3);
        for (b, stand, what) in [
            (house(HARDENED, 0), INSIDE, "p.132 (rules.md:3400): as by careful entry, in any class"),
            (house(CASTLE_BRIAN, 0), ROOF, "p.132 (:3400): not into a Castle Brian"),
            (house(HARDENED, WALL), ROOF, "p.131 (:3376): not into a wall"),
            (bridge(HARDENED, 2), UNDER, "p.53 (:804): LOS level 2, a deck at Level 2"),
            (bridge(HARDENED, 1), DECK, "p.53 (:804): too low to stand under"),
        ] {
            assert_eq!(begin(55, b, GROUND, &mut rng), (stand, false, b.class), "{what}");
        }
        assert_eq!(begin(55, house(HARDENED, 0), ROOF, &mut rng).0, ROOF, "a place that was given stays");
        assert_eq!(next(rng), next(Rng::new(3)), "no dice so far");
        assert_eq!(begin(55, house(CIVILIAN, 0), GROUND, &mut rng), (GROUND, false, 0), "p.132 (:3400): destroyed");
        // p.134 (:3474): 100 t on a Medium deck, two classes over: 9 with +4.
        assert_eq!(begin(100, bridge(MEDIUM, 1), GROUND, &mut dice(&[4])), (DECK, false, MEDIUM));
        assert_eq!(begin(100, bridge(MEDIUM, 1), GROUND, &mut dice(&[5])), (GROUND, true, 0));
        // A board without structures: no record, no die.
        let (mut b, mut u, mut rng) = (board(&[]), [unit(0, 0, 100, 2, 0, GROUND)], Rng::new(3));
        bldfall6::begin_game(&mut b, &mut u, &mut rng);
        assert!(!b.has_bld() && u[0].x6_empty() && next(rng) == next(Rng::new(3)));
    });
}

/// The crate's own loops begin a game so: p.132 (rules.md:3400), the civilian building is gone, whatever the unit does next.
#[test]
fn the_loops_of_the_crate_begin_the_game() {
    on(|| {
        for queen in [false, true] {
            let b = board(&[(2, CIVILIAN, 2)]);
            let u = vec![unit(0, 0, 55, 2, 3, GROUND), unit(1, 1, 55, 7, 0, GROUND)];
            let mut g = bot_sim::combat::GameState::new(b, u, 1);
            let (mut p, mut buf) = (bot_sim::movement::MoveScratch::default(), vec![]);
            if queen {
                bot_sim::queen_bot::run_versus_turn(&mut g, true, true, &mut Default::default(), &mut p, &mut buf);
            } else {
                bot_sim::bot::run_bot_turn(&mut g, &mut p, &mut buf);
            }
            assert_eq!(g.board.bld(at(2)).class, 0);
        }
    });
}

/// A PPC over a hex with this structure at a unit behind it.
fn shot(class: u8, seed: u64) -> (Mech, Board) {
    let mut b = board(&[(2, class, 1)]);
    let mut u = [unit(0, 0, 80, 1, 3, GROUND), unit(1, 1, 100, 3, 0, GROUND)];
    u[0].gunnery = 0;
    u[0].weapons[0].wtype = WeaponType::PPC;
    u[0].weapons[0].loc = LOC_CT as u8;
    let d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
    on(|| resolve_weapon_phase(&mut b, &mut u, &[d], &mut Rng::new(seed)));
    (u[1], b)
}

#[test]
fn f13_5_leg_hits_strike_the_cover() {
    let mut fallen = 0;
    for seed in 1..400 {
        let (t, b) = shot(LIGHT, seed);
        assert_eq!([LOC_LL, LOC_RL].map(|l| t.armor[l]), [30; 2], "p.135: the building takes it");
        if b.bld(at(2)).class == 0 {
            assert_eq!(lost(&t), 0);
            fallen += 1;
        }
    }
    assert!(fallen > 20, "{fallen}");
}

/// The committed phase of live play. p.135 (rules.md:3510, 3516): damage to a building is counted for each attacker, and its Destroy Check
/// follows that attacker's last attack, before anything the next one rolls. Two large lasers, 8 points each, at a unit in a Level 1
/// building: the dice of every seed are read here in that order.
#[test]
fn two_attackers_in_the_committed_phase() {
    on(|| {
        for (class, checked) in [(LIGHT, true), (MEDIUM, false)] {
            let (mut first, mut fallen) = (0, 0);
            for seed in 1..400 {
                let mut b = board(&[(2, class, 1)]);
                let mut u = [unit(0, 0, 80, 4, 0, GROUND), unit(1, 0, 80, 5, 0, GROUND), unit(2, 1, 100, 2, 3, INSIDE)];
                for a in &mut u[..2] {
                    a.gunnery = 0;
                    a.weapons[0].wtype = WeaponType::LargeLaser;
                    a.weapons[0].loc = LOC_CT as u8;
                }
                let shots = [0, 1].map(|i| WeaponDeclaration { target_idx: 2, weapon_mask: 1, ..WeaponDeclaration::hold(i) });
                assert!((0..2).all(|i| combat::weapon_to_hit(&b, &u[i], &u[2], 0, 0, false).is_some_and(|t| t.0 <= 2)), "both hit");

                // Both attack rolls, then for each attacker its location and its check.
                let mut dice = Rng::new(seed);
                dice.roll_2d6();
                dice.roll_2d6();
                let (mut razed, mut hurt, mut plain) = (false, 0, true);
                for i in 0..2 {
                    let (loc, _, tac) = combat::roll_hit_location(los::Arc::Front, &mut dice);
                    plain &= !tac && loc != LOC_HD;
                    if !matches!(loc, LOC_LL | LOC_RL) {
                        hurt += 8;
                    } else if checked && !razed {
                        razed = dice.roll_2d6() >= 7;
                        first += u32::from(i == 0 && plain);
                    }
                }
                if !plain {
                    continue; // a critical check, or a pilot hit
                }
                alternating_turns::clear();
                shots.iter().for_each(|&d| alternating_turns::declare(d));
                combat::resolve_declared_weapon_phase(&mut b, &mut u, &shots, &mut Rng::new(seed));
                alternating_turns::clear();
                assert_eq!((b.bld(at(2)).class == 0, lost(&u[2])), (razed, hurt), "class {class}, seed {seed}");
                fallen += u32::from(razed);
            }
            if checked {
                assert!(first > 40 && fallen > 40, "{first} checks before the second attacker's dice, {fallen} fallen");
            } else {
                assert_eq!(fallen, 0, "Threshold 10: two attackers with 8 points each do not add up");
            }
        }
    });
}

#[test]
fn f1_4_leg_hits_break_a_civilian_building() {
    let mut legs = 0;
    for seed in 1..400 {
        let (t, b) = shot(CIVILIAN, seed);
        let hit = [LOC_LL, LOC_RL].iter().any(|&l| t.armor[l] < 30);
        assert_eq!(b.bld(at(2)).class == 0, hit, "p.135");
        assert!(!b.get(at(2)).rubble, "p.136: under four levels");
        legs += usize::from(hit);
    }
    assert!(legs > 40, "{legs}");
}

#[test]
fn odds_agree_with_the_resolver() {
    let light = Bld { class: LIGHT, levels: 1, ..Default::default() };
    assert_eq!(p_check(light, 2), 30.0 / 36.0);
    assert!((p_destroy(light, &[(0.5, 10)]) - 0.5 * 21.0 / 36.0).abs() < 1e-6);
    assert_eq!(p_destroy(light, &[(1.0, 7)]), 0.0);
    // Every outcome of three shots at even odds, each against every roll of the resolver.
    let shots = [(0.5, 10), (0.5, 15), (0.5, 5)];
    let mut sum = 0.0;
    for mask in 1..8u32 {
        let points: u32 = shots.iter().enumerate().filter(|s| mask >> s.0 & 1 == 1).map(|s| (s.1).1).sum();
        let ways: f32 = (2..=12u8).filter(|&r| check(HEAVY, &[(0, points)], &[r]).0).map(|r| 6.0 - (f32::from(r) - 7.0).abs()).sum();
        sum += ways / 36.0 / 8.0;
    }
    assert!((p_destroy(Bld { class: HEAVY, levels: 2, ..Default::default() }, &shots) - sum).abs() < 1e-5);
}

#[test]
fn the_menu_and_the_choice() {
    on(|| {
        let b = board(&[(2, LIGHT, 8)]);
        let mut u = vec![unit(0, 0, 80, 4, 0, GROUND), unit(1, 1, 55, 2, 3, INSIDE)];
        for w in 0..u[0].num_weapons as usize {
            u[0].weapons[w].wtype = WeaponType::PPC;
        }
        let rows = bldcalc6::volleys(&b, &u, 0, None);
        assert!(!rows.is_empty() && rows.windows(2).all(|w| w[0].value >= w[1].value));
        assert!(rows.iter().flat_map(|v| &v.attacks).all(|a| a.hex == at(2) && a.x6().kind == AT_BUILDING));
        let decide = |published| bldcalc6::decide(&b, &u, &mut WeaponDeclaration::hold(0), false, published);
        assert_eq!(decide(false), rows[0].attacks);
        for own in [vec![], rows.last().unwrap().attacks.clone()] {
            bldcalc6::choose(0, own.clone());
            assert_eq!(decide(true), own, "a policy may refuse, or take a worse row");
        }
        assert_eq!(decide(true), rows[0].attacks, "a choice counts once");
        let mut friends = u.clone();
        friends[1].team = 0;
        assert!(bldcalc6::volleys(&b, &friends, 0, None).is_empty());
    });
}

#[test]
fn an_attack_spends_what_it_fires() {
    let mut b = board(&[(2, LIGHT, 1)]);
    let mut m = unit(0, 0, 80, 3, 0, GROUND);
    let before = m;
    let start = m.ammo_for(m.weapons[0].wtype);
    let a = HexAttack { attacker: 0, w_idx: 0, hex: at(2), secondary: false, twist: 0, x6: HexAttackX6 { kind: AT_BUILDING, ..Default::default() } };
    let mut ledger = Ledger::default();
    bldfire6::shoot(&mut m, &before, &a, 2, &mut ledger, &mut Rng::new(1));
    assert_eq!((m.weapon_heat_this_turn, ledger.points(0, at(2))), (1, 5), "AC/5");
    assert_eq!(m.ammo_for(m.weapons[0].wtype), start - 1);
    assert!(m.arm_fired_this_turn[1]);
    ledger.add(0, at(2), 5);
    ledger.finish(&mut b, 0, &mut dice(&[7]));
    assert_eq!(b.bld(at(2)).doomed, 1, "10 points in one phase");
}


fn gunner(w: WeaponType) -> Mech {
    let mut m = unit(0, 0, 80, 3, 0, GROUND);
    m.weapons[0].wtype = w;
    m.ammo[0].wtype = w;
    m.ammo[0].shots = 20;
    m
}

fn fire(m: &mut Mech, x6: HexAttackX6, tn: i32, rng: &mut Rng) -> u32 {
    let mut ledger = Ledger::default();
    let a = HexAttack { attacker: 0, w_idx: 0, hex: at(2), secondary: false, twist: 0, x6: HexAttackX6 { kind: AT_BUILDING, ..x6 } };
    let before = *m;
    bldfire6::shoot(m, &before, &a, tn, &mut ledger, rng);
    ledger.points(0, at(2))
}

#[test]
fn a_shot_fires_as_it_names() {
    on(|| {
        for (shots, points, rounds) in [(0, 10, 18), (2, 10, 18), (1, 5, 19)] {
            let mut m = gunner(WeaponType::UAC5);
            assert_eq!(fire(&mut m, HexAttackX6 { shots, ..Default::default() }, 2, &mut Rng::new(1)), points, "p.182");
            assert_eq!(m.ammo[0].shots, rounds);
        }
        let m = gunner(WeaponType::UAC5);
        for x in [HexAttackX6 { shots: 3, ..Default::default() }, HexAttackX6 { bin: 9, ..Default::default() },
            HexAttackX6 { level: 1, ..Default::default() }] {
            assert!(bldfire6::shot_row(&m, 0, &x).is_none(), "{x:?}");
        }
        for (level, points, heat) in [(0, 8, 0), (1, 8, 0), (2, 12, 3), (3, 16, 6)] {
            let mut m = gunner(WeaponType::BombastLaser);
            let cold = i32::from(m.weapons[0].wtype.spec().heat);
            assert_eq!(fire(&mut m, HexAttackX6 { level, ..Default::default() }, 2, &mut Rng::new(1)), points, "level {level}");
            assert_eq!(i32::from(m.weapon_heat_this_turn) - cold, heat);
        }
    });
}

#[test]
fn f13_2_a_rotary_gun_jams_on_an_automatic_hit() {
    on(|| {
        for (roll, jammed) in [(4, true), (5, false)] {
            let mut m = gunner(WeaponType::RAC5);
            assert_eq!(fire(&mut m, HexAttackX6::default(), -40, &mut dice(&[roll])), 30, "p.135: every shot of the full rate");
            assert_eq!((m.mount(0).flags & MOUNT_JAMMED != 0, m.ammo[0].shots), (jammed, 14), "p.183");
        }
    });
}

#[test]
fn weapons_without_heat_damage_a_building_with_hex_shots_on() {
    on(|| {
        let mut b = board(&[(2, CIVILIAN, 1)]);
        b.switches = bot_sim::equipment_switches::EquipmentSwitches::of(bot_sim::equipment_switches::HEX_SHOTS);
        let snapshot = vec![unit(0, 0, 80, 3, 0, GROUND)];
        let mut units = snapshot.clone();
        let a = HexAttack { attacker: 0, w_idx: 0, hex: at(2), secondary: false, twist: 0, x6: HexAttackX6 { kind: AT_BUILDING, ..Default::default() } };
        bot_sim::fire_smoke::resolve(&b, &snapshot, &mut units, &[a], &mut Rng::new(1));
        let paid = snapshot[0].ammo_for(snapshot[0].weapons[0].wtype) - units[0].ammo_for(units[0].weapons[0].wtype);
        assert_eq!((paid, units[0].weapon_heat_this_turn), (1, 1), "one round, once");
    });
}

/// `drop_hex` with shields and special armour in play.
fn drop_on(units: &mut [Mech], levels: u8, seed: u64) {
    let mut b = board(&[(2, HEAVY, levels)]);
    b.bld_mut(at(2)).doomed = 1;
    on(|| {
        bldfall6::end_attack_phase(&mut b, units, |_| 0, &mut Rng::new(seed));
    });
}

#[test]
fn a_shield_takes_a_collapse_and_a_falling_mech() {
    // p.195: external sources. A raised Large shield covers the left side and the centre.
    let (mut hits, mut fallen_on) = (0, 0);
    for seed in 1..200 {
        let mut u = [unit(0, 0, 70, 2, 0, INSIDE), unit(1, 1, 55, 2, 0, ROOF)];
        u[0].piloting = 0; // no fall of its own, which no shield stops
        {
            let mut x = u[0].x6_mut();
            (x.shield_size, x.shield_da, x.shield_dc, x.shield_raised) = ([3, 0], [7, 0], [25, 0], 1);
        }
        drop_on(&mut u, 3, seed);
        if u[0].gyro_hits > 0 {
            continue;
        }
        assert_eq!([LOC_LA, LOC_LT, LOC_LL, LOC_CT].map(|l| u[0].armor[l]), [30; 4], "seed {seed}");
        hits += 25 - u32::from(u[0].x6().shield_dc[0]);
        fallen_on += u32::from(u[0].pos != at(2) && 25 - u[0].x6().shield_dc[0] > 2);
    }
    assert!(hits > 100 && fallen_on > 0, "{hits} {fallen_on}: more groups than the collapse alone has");
}

#[test]
fn impact_resistant_armour_halves_a_collapse() {
    // p.202: 21 points in groups of 5, 5, 5, 5 and 1 become 2, 2, 2, 2 and 1.
    for seed in 1..50 {
        let mut u = [unit(0, 0, 70, 2, 0, INSIDE)];
        u[0].x6_mut().armor_kind = ARMOR_KIND_IMPACT_RESISTANT;
        drop_on(&mut u, 5, seed);
        if u[0].gyro_hits == 0 && !u[0].prone {
            assert_eq!(lost(&u[0]), 9);
        }
    }
}

/// p.135: "If that attack hits the 'Mech's legs, the civilian building is also automatically destroyed", whatever the hit does.
#[test]
fn a_hit_without_damage_breaks_a_civilian_building() {
    let t = unit(1, 1, 55, 3, 0, GROUND);
    let civilian = bot_sim::bldsight6::Cover { building: None, civilian: Some(at(2)) };
    let building = bot_sim::bldsight6::Cover { building: Some(at(2)), civilian: None };
    for (cover, loc, points) in [(civilian, LOC_LL, 1), (civilian, LOC_CT, 0), (building, LOC_LL, 0)] {
        let mut ledger = Ledger::default();
        ledger.strike(0, cover, &t, loc, 0);
        assert_eq!(ledger.points(0, at(2)), points);
    }
}

/// The structure earns no movement modifier from the attacker's own jump, and the attacker's mire does not hold it (p.64).
#[test]
fn the_structure_has_nothing_of_the_attacker() {
    on(|| {
        let b = board(&[(2, HEAVY, 2)]);
        let mut a = unit(0, 0, 80, 6, 0, GROUND);
        a.weapons[0].wtype = WeaponType::PPC;
        let walked = bldfire6::to_hit(&b, &a, 0, at(2), 0, false).unwrap();
        a.stuck = true;
        assert_eq!(bldfire6::to_hit(&b, &a, 0, at(2), 0, false), Some(walked));
        a.stuck = false;
        a.move_mode = MoveMode::Jump;
        assert_eq!(bldfire6::to_hit(&b, &a, 0, at(2), 0, false), Some(walked + 3), "p.63: the attacker's jump alone");
    });
}

/// A capacitor that the phase has emptied already still counts for the shot declared with it (p.188).
#[test]
fn the_unit_as_the_phase_began_fires() {
    let mut before = unit(0, 0, 80, 3, 0, GROUND);
    before.weapons[0].wtype = WeaponType::PPC;
    before.x6_mut().mounts[0] = WeaponX6 { flags: MOUNT_CAPACITOR, charge: 2, group: 0 };
    let mut m = before;
    bot_sim::special6::discharge(&mut m, 0);
    let a = HexAttack { attacker: 0, w_idx: 0, hex: at(2), secondary: false, twist: 0, x6: HexAttackX6 { kind: AT_BUILDING, ..Default::default() } };
    let mut ledger = Ledger::default();
    bldfire6::shoot(&mut m, &before, &a, 2, &mut ledger, &mut Rng::new(1));
    assert_eq!((ledger.points(0, at(2)), m.weapon_heat_this_turn), (15, 15));
}

#[test]
fn building_border_matches_core_round_seed_and_board() {
    use bot_sim::{bldfire6::border_left, hex::Coord};
    let target = Coord::new(2, 1);
    let sides = (1..=8).map(|turn| border_left(turn, 1, 0, target)).collect::<Vec<_>>();
    assert_eq!(sides, [false, false, true, true, false, true, true, false]);
    assert_eq!(border_left(-123456789, 31, 7, target), true);
}

#[test]
fn an_empty_screen_is_worth_only_the_fire_its_removal_opens() {
    on(|| {
        let mut b = board(&[(4, LIGHT, 4)]);
        let mut us = [unit(0, 0, 80, 6, 0, GROUND), unit(1, 1, 55, 2, 3, GROUND)];
        us[1].num_weapons = 0;
        for w in 0..us[0].num_weapons as usize { us[0].weapons[w].wtype = WeaponType::PPC; }
        assert!(!los::unit_los(&b, &us[0], &us[1]).has_los);
        let mut hold = WeaponDeclaration::hold(0);
        let shots = bldcalc6::decide(&b, &us, &mut hold, false, false);
        assert!(!shots.is_empty() && shots.iter().all(|s| s.hex == at(4)));
        b.get_mut(at(3)).elevation = 5;
        assert!(bldcalc6::decide(&b, &us, &mut hold, false, false).is_empty(),
            "a hill still blocks the lane");
    });
}

#[test]
fn a_screen_shields_a_roof_and_an_overhead_unit_adds_risk() {
    on(|| {
        let mut b = board(&[(2, LIGHT, 2)]);
        let mut us = [unit(0, 0, 55, 2, 0, ROOF), unit(1, 1, 80, 6, 0, GROUND), unit(2, 0, 55, 2, 0, INSIDE)];
        for w in 0..us[1].num_weapons as usize { us[1].weapons[w].wtype = WeaponType::PPC; }
        assert!(bldcalc6::stay_risk(&b, &us, &us[0]) > 0.0);
        assert!(bldcalc6::stay_risk(&b, &us, &us[2]) > 0.0);
        b.get_mut(at(4)).elevation = 6;
        assert_eq!(bldcalc6::stay_risk(&b, &us, &us[0]), 0.0);
    });
}

#[test]
fn only_the_m_pod_can_attack_the_building_in_its_own_hex() {
    on(|| {
        let b = board(&[(2, LIGHT, 2)]);
        let mut a = unit(0, 0, 80, 2, 0, INSIDE);
        a.weapons[0].wtype = WeaponType::MPod;
        a.num_weapons = 1;
        assert!(bldfire6::to_hit(&b, &a, 0, at(2), 0, false).is_some());
        assert_eq!(bldfire6::hit_points(&a, 0, &Default::default(), 0), 15);
        a.weapons[0].wtype = WeaponType::PPC;
        assert_eq!(bldfire6::to_hit(&b, &a, 0, at(2), 0, false), None);
    });
}

/// Core pp.62, 70, 135: a launcher without a line of its own fires at a structure that a friend sees; that friend spots nothing else.
#[test]
fn indirect_fire_at_a_structure_needs_and_binds_a_spotter() {
    on(|| {
        let mut b = board(&[(2, LIGHT, 2)]);
        b.get_mut(at(4)).elevation = 6;
        let mut us = [unit(0, 0, 80, 7, 0, GROUND), unit(1, 0, 55, 2, 3, GROUND), unit(2, 1, 55, 2, 3, INSIDE)];
        us[1].pos = Coord::new(4, 1);
        (us[1].num_weapons, us[2].num_weapons, us[0].num_weapons) = (0, 0, 2);
        for w in 0..2 {
            us[0].weapons[w] = us[0].weapons[0];
            us[0].weapons[w].wtype = WeaponType::LRM20;
        }
        us[0].num_ammo = 1;
        us[0].ammo[0].wtype = WeaponType::LRM20;
        us[0].ammo[0].shots = 6;
        let shot = |spotter: u8, spot_mod: i8| HexAttack { attacker: 0, w_idx: 0, hex: at(2), secondary: false, twist: 0,
            x6: HexAttackX6 { kind: AT_BUILDING, spotter, spot_mod, ..Default::default() } };
        assert_eq!(bldfire6::attack_to_hit(&b, &us[0], &shot(0, 0)), None, "the hill is in the way");
        let still = bldfire6::spotter_mod(&b, &us, 0, 1, at(2)).expect("sees the building");
        assert_eq!(still, us[1].spotter_move_mod());
        let tn = bldfire6::attack_to_hit(&b, &us[0], &shot(2, still as i8)).expect("spotted");
        assert_eq!(bldfire6::attack_to_hit(&b, &us[0], &shot(2, still as i8 + 1)), Some(tn + 1));
        // The same shot with a line of its own, p.70: indirect fire is at +1, and nothing else differs.
        let mut open = b.clone();
        open.get_mut(at(4)).elevation = 0;
        assert_eq!(bldfire6::attack_to_hit(&open, &us[0], &shot(0, 0)), Some(tn - still - 1));
        assert_eq!(bldfire6::attack_to_hit(&open, &us[0], &shot(2, 0)), None, "a direct shot names no spotter");

        // The bot finds it, and names the spotter.
        let mut hold = WeaponDeclaration::hold(0);
        let shots = bldcalc6::decide(&b, &us, &mut hold, false, false);
        assert!(!shots.is_empty() && shots.iter().all(|s| s.hex == at(2) && s.x6().spotter == 2), "{shots:?}");
        // Without a friend that sees it: nothing.
        let mut blind = us;
        blind[1].shutdown = true;
        assert!(bldcalc6::decide(&b, &blind, &mut WeaponDeclaration::hold(0), false, false).is_empty());
        // A spotter bound to this structure spots no unit in the same phase, and pays for it with its own fire.
        let plan = bot_sim::spotter_plan::plan_with_hex(&b, &us, &[], &shots, &[]);
        assert_eq!(plan.spots[1], Some(bot_sim::target6::Target::Structure(at(2))));

        // Resolved: rounds and heat are spent and the building can fall.
        let fell = (0..40).any(|seed| {
            let (mut land, mut ms) = (b.clone(), us);
            resolve_weapon_phase(&mut land, &mut ms, &[WeaponDeclaration::hold(0), WeaponDeclaration::hold(1), WeaponDeclaration::hold(2)], &mut Rng::new(seed));
            assert!(ms[0].ammo[0].shots < 6 && ms[0].weapon_heat_this_turn > 0);
            land.bld(at(2)).class == 0
        });
        assert!(fell);
    });
}

/// Found in a game on MegaMek's server: a unit that is off the map stopped the bot program on a board with structures.
#[test]
fn a_unit_off_the_map_is_no_obstacle() {
    on(|| {
        let b = board(&[(4, LIGHT, 2)]);
        let mut us = [unit(0, 0, 55, 6, 0, GROUND), unit(1, 1, 55, 2, 3, GROUND), unit(2, 0, 55, 2, 3, GROUND)];
        for alive in [false] {
            (us[2].alive, us[2].pos) = (alive, Coord::new(8, 17));
            let mut menu = vec![];
            bot_sim::movement::enumerate_moves(&b, &us, 0, &mut bot_sim::movement::MoveScratch::default(), &mut menu);
            assert!(menu.iter().any(|m| m.x6().stand == INSIDE), "still enters the building");
            assert!(bldcalc6::decide(&b, &us, &mut WeaponDeclaration::hold(0), false, false).len() < 20);
            assert!(bldcalc6::stay_risk(&b, &us, &us[1]) >= 0.0);
        }
    });
}
