//! Paired ordinary Mek cases. See docs/core-rulebook/coverage/CORE_GAPS.md.
use bot_sim::combat::*;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::{charge_dfa, game_rules, los, move_rules};

fn unit(id: u8, y: i16) -> Mech {
    let mut m = Mech::new_empty(
        id,
        id,
        0,
        "Test",
        55,
        1000,
        false,
        EngineType::Standard,
        false,
        5,
        0,
        10,
        [30; 11],
        [true; 2],
        [true; 2],
    );
    m.pos = Coord::new(0, y);
    m.facing = 0;
    m
}

#[test]
fn charge_from_ice_or_water_uses_the_standing_attackers_height() {
    use bot_sim::movement::{enumerate_moves, with_scratch};
    let mut board = Board::from_megamek_board_str(
        "size 1 3\nhex 0101 1 \"water:3\" \"\"\nhex 0102 0 \"water:2;ice:1\" \"\"\nhex 0103 0 \"\" \"\"\nend",
    ).unwrap();
    let mut ms = [unit(0, 2), unit(1, 0)];
    ms[1].tonnage = 125;
    ms[1].x6_mut().big_version = 1;
    ms[1].moved_this_turn = true;
    let offered = |b: &Board, units: &[Mech]| {
        let mut moves = vec![];
        with_scratch(|s| enumerate_moves(b, units, 0, s, &mut moves));
        moves.iter().any(|c| c.run_path.attack() == Some((charge_dfa::CHARGE, 1)))
    };
    assert!(!offered(&board, &ms));
    let approach = board.get_mut(Coord::new(0, 1));
    approach.water = approach.ice.take().unwrap();
    ms[0].base_walk = 8;
    assert!(offered(&board, &ms));
    ms[0].tonnage = 125;
    ms[0].x6_mut().big_version = 1;
    assert!(!offered(&board, &ms), "a standing superheavy is still above water at depth two");
}

#[test]
fn superheavy_in_depth_two_has_cover_against_a_hatchet_and_push() {
    let mut board = Board::new_flat(1, 3);
    let mut a = unit(0, 2);
    let mut t = unit(1, 1);
    t.tonnage = 150;
    t.x6_mut().big_version = 1;
    board.get_mut(a.pos).elevation = -1;
    board.get_mut(t.pos).elevation = 1;
    board.get_mut(t.pos).water = 2;
    a.melee_weapon[0] = MeleeWeapon::Hatchet;
    assert_eq!(melee_to_hit(&board, &a, &t, 0, 0), Some(4));
    assert_eq!(bot_sim::displace::push_to_hit(&board, &a, &t), Some(4));
}

#[test]
fn superheavy_quad_in_depth_two_is_covered_against_dfa() {
    let mut board = Board::new_flat(1, 3);
    let mut t = unit(1, 0);
    t.tonnage = 150;
    t.x6_mut().big_version = 1;
    t.x6_mut().entity_kind = QUAD;
    board.get_mut(t.pos).water = 2;
    assert!(bot_sim::quad6::water_cover(&board, &t));
    board.get_mut(t.pos).water = 1;
    assert!(!bot_sim::quad6::water_cover(&board, &t));
}

#[test]
fn submerged_laser_hits_only_the_legs_of_a_superheavy_in_depth_two() {
    let mut b = Board::new_flat(1, 3);
    b.hexes.iter_mut().for_each(|h| h.water = 2);
    let mut ms = [unit(0, 2), unit(1, 0)];
    ms[0].add_weapon(WeaponType::ERMediumLaser, LOC_CT, false);
    ms[1].tonnage = 150;
    ms[1].x6_mut().big_version = 1;
    ms[1].shutdown = true;
    ms[1].facing = 3;
    let (_, cover, indirect) = weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap();
    let aim = |loc| aim_legal(&b, &ms[0], &ms[1], 0, loc, 1, cover, indirect);
    assert!(!cover && !aim(LOC_LT) && aim(LOC_LL));
    // A torpedo rerolls a dry torso (7) to the right leg (5). A laser uses one kick die.
    let dice = |faces: &[u8]| (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        faces.iter().all(|&n| r.d6() == n)
    }).unwrap();
    let hit = bot_sim::table6::cluster_location(&b, &ms[1], true, los::Arc::Front, false, &mut dice(&[3, 4, 2, 3]));
    assert_eq!(hit.0, LOC_RL);
    let d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
    resolve_weapon_phase(&mut b, &mut ms, &[d], &mut dice(&[6, 6, 3, 4]));
    assert_eq!(ms[1].armor[LOC_RL], 25);
}

#[test]
fn transfer_only_loses_a_split_weapon_in_the_destroyed_location() {
    // Core pp.88-89, 184. One point through either side into CT armour, no critical hit.
    let board = Board::new_flat(1, 3);
    // Match both ones in Java. A real critical on the lost half can explode the rifle.
    let seed = (0..1000).find(|&s| Rng::new(s).roll_2d6() == 2).unwrap();
    for side in [LOC_LT, LOC_RT] {
        let mut m = unit(0, 1);
        m.add_weapon(WeaponType::HeavyGaussRifle, LOC_CT, false)
            .unwrap();
        m.weapons[0].loc2 = std::num::NonZeroU8::new(LOC_RT as u8);
        for loc in [LOC_CT, LOC_RT] {
            m.crits[loc][0] = CritSlot::Weapon(0);
            m.crit_counts[loc] = 1;
        }
        m.armor[side] = 0;
        m.internal[side] = 1;
        let ct = m.armor[LOC_CT];
        apply_damage(
            &board,
            &mut m,
            side,
            false,
            2,
            false,
            false,
            false,
            &mut Rng::new(seed),
        );
        assert_eq!(m.armor[LOC_CT], ct - 1);
        assert_eq!(m.weapons[0].destroyed, side == LOC_RT);
    }
}

#[test]
fn disarmed_and_temporarily_immobile_at_phase_end() {
    // Core pp.49, 99. A spent weapon still exists. Heat alone does not immobilise.
    for state in 0..4 {
        for armed in [false, true] {
            let mut m = unit(0, 0);
            if armed {
                m.add_weapon(WeaponType::AC10, LOC_RT, false).unwrap();
            }
            match state {
                0 => m.shutdown = true,
                1 => m.pilot_unconscious = true,
                2 => {
                    destroy_location(&mut m, LOC_LL);
                    destroy_location(&mut m, LOC_RL);
                }
                _ => m.heat = 28,
            }
            remove_disarmed_immobile(std::slice::from_mut(&mut m));
            assert_eq!(m.alive, armed || state == 3, "state {state}, armed {armed}");
        }
    }
}

#[test]
fn impossible_kick_is_withheld_but_still_counts_for_turn_eligibility() {
    // Core p.76. Stand still on flat ground. Change the TN by one across the limit.
    let b = Board::new_flat(1, 3);
    let (mut a, target) = (unit(0, 1), unit(1, 0));
    a.piloting = 5;
    let base = kick_to_hit(&b, &a, &target).unwrap();
    a.piloting += (12 - base) as u8;
    assert_eq!(kick_to_hit(&b, &a, &target), Some(12));
    a.piloting += 1;
    assert_eq!(
        game_rules::physical_uncapped(|| kick_to_hit(&b, &a, &target)),
        Some(13)
    );
    assert_eq!(kick_to_hit(&b, &a, &target), None);
}

/// Core pp.80, 117, 121: a landing whose target is gone shares the one Consciousness Roll of the Ranged Attack Phase, whether a
/// damaged gyro or the wind brought the Mek down.
#[test]
fn a_failed_landing_adds_no_second_consciousness_roll() {
    for wind in [false, true] {
        let mut fell = 0;
        for seed in 0..200 {
            let mut ms = [unit(0, 3), unit(1, 2)];
            ms[0].add_weapon(WeaponType::AC10, LOC_RT, false).unwrap();
            ms[0].gyro_hits = u8::from(!wind);
            (ms[0].weather.core_wind, ms[0].weather.balance) = (wind, i8::from(wind));
            ms[0].piloting = 7;
            ms[0].move_mode = MoveMode::Jump;
            ms[0].pilot_hits = 1;
            ms[0].pending_con_roll = true;
            charge_dfa::live_charge_order(&mut ms, 0, 1, true, 3);
            ms[0].charge.as_mut().unwrap().seq = 1;
            ms[1].alive = false;
            move_rules::roll_log_start();
            resolve_weapon_phase(&mut Board::new_flat(3, 5), &mut ms, &[], &mut Rng::new(seed));
            let rolls: Vec<_> = move_rules::roll_log_take().into_iter().filter(|r| r.0 == b'C' && r.1 == 0).collect();
            if !ms[0].alive { continue; }
            assert_eq!((rolls.len(), ms[0].pending_con_roll, ms[0].pos), (1, false, Coord::new(0, 2)));
            if ms[0].pilot_hits == 2 {
                fell += 1;
                assert_eq!(rolls[0].2, 5, "the hit of the fall counts");
            }
        }
        assert!(fell > 0);
    }
}

#[test]
fn two_small_pulse_weapons_at_each_range_boundary() {
    // Core pp.185, 248-254. No published design needed to test the mounted weapon.
    let board = Board::new_flat(1, 9);
    for (weapon, step, heat, damage) in [
        (WeaponType::SmallReengineeredLaser, 1, 4, 4),
        (WeaponType::ClanERSmallPulseLaser, 2, 3, 5),
    ] {
        let mut a = unit(0, 8);
        a.gunnery = 4;
        a.add_weapon(weapon, LOC_RT, false).unwrap();
        let s = weapon.spec();
        assert_eq!(
            (s.heat, s.damage, s.crit_slots, s.to_hit_mod),
            (heat, damage, 1, -1)
        );
        for distance in 1..=3 * step + 1 {
            let target = unit(1, 8 - distance);
            let tn = weapon_to_hit(&board, &a, &target, 0, 0, false).map(|x| x.0);
            let band = (distance - 1) / step;
            assert_eq!(
                tn,
                (band < 3).then_some(3 + 2 * i32::from(band)),
                "{weapon:?} at {distance}"
            );
        }
    }
}

#[test]
fn smoke_does_not_raise_low_foliage() {
    // Core pp.57, 122, 124. Only smoke reaches standing units. Both affect prone units.
    for prone in [false, true] {
        for smoke in 0..=2 {
            let mut board = Board::new_flat(1, 3);
            let mid = board.get_mut(Coord::new(0, 1));
            mid.woods = 1;
            mid.low = true;
            mid.haze = smoke;
            let sight = los::compute_los(&board, Coord::new(0, 2), prone, Coord::new(0, 0), prone);
            assert!(sight.has_los);
            assert_eq!(sight.modifier, i32::from((smoke + u8::from(prone)).min(2)));
        }
    }
}

/// Core p.53, by the board's own exits (PAVED rows): both hexes must lead to each other, in odd and even columns.
#[test]
fn exits_must_meet_in_both_directions_on_odd_and_even_columns() {
    use bot_sim::{ground, movement};
    for x in [1, 2] {
        let a = Coord::new(x, 2);
        for d in 0..6 {
            let b = a.neighbor(d);
            for mask in [1 << d, 1 << ((d + 3) % 6), 63] {
                let mut board = Board::new_flat(5, 5);
                for c in [a, b] { (board.get_mut(c).road, board.get_mut(c).woods) = (true, 1); }
                board.get_mut(b).rubble = true;
                board.get_mut(b).rough = true;
                board.set_exits(a, 1 << d);
                board.set_exits(b, mask);
                let linked = mask != 1 << d;
                assert_eq!(movement::step_mp_on(&board, a, b, 2), Some(if linked { 1 } else { 3 }));
                assert_eq!(ground::step_rolls_on(&board, a, b), u8::from(!linked));
            }
        }
    }
}

#[test]
fn four_groups_share_a_posture_and_lose_no_weapons() {
    use bot_sim::{alternating_turns, multi_fire, spotter_plan};
    let board = Board::new_flat(9, 15);
    let mut a = unit(0, 13);
    a.pos.x = 4;
    a.gunnery = 1;
    for _ in 0..4 {
        a.add_weapon(WeaponType::MediumLaser, LOC_RT, false)
            .unwrap();
    }
    let mut ms = vec![a];
    for (x, y) in [(4, 5), (3, 5), (4, 12), (5, 11), (4, 11)] {
        let mut t = unit(ms.len() as u8, y);
        t.team = 1;
        t.pos.x = x;
        ms.push(t);
    }
    let mut d = WeaponDeclaration {
        target_idx: 1,
        weapon_mask: 3,
        secondary_target_idx: Some(2),
        secondary_weapon_mask: 12,
        ..WeaponDeclaration::hold(0)
    };
    let plan = spotter_plan::plan(&board, &ms, &[d]);
    multi_fire::refine(&board, &ms, &mut d, &plan);
    assert!(d.valid_groups(ms.len()));
    let groups = d.groups(&ms);
    assert_eq!(groups.len(), 4);
    assert_eq!(groups.iter().filter(|g| !g.2).count(), 1);
    let mut used = 0;
    for &(t, mask, secondary) in &groups {
        assert_eq!(used & mask, 0);
        used |= mask;
        assert_eq!(secondary, t != 1);
        assert_eq!(
            bot_sim::fire6::aimed_at(&ms, &d, mask.trailing_zeros() as usize),
            (t, secondary)
        );
        assert_eq!(
            alternating_turns::incoming_declared(&board, &ms, &[d], t).shots,
            1
        );
    }
    assert_eq!(used, 15);
    resolve_weapon_phase(&mut board.clone(), &mut ms, &[d], &mut Rng::new(9));
    assert_eq!(ms[0].weapon_heat_this_turn, 12);
    let mut bad = d;
    bad.set_extra(0, 2, 63);
    assert!(!bad.valid_groups(ms.len()));
}

#[test]
fn wind_adds_one_level_to_a_missed_dfa_but_no_second_landing_check() {
    use bot_sim::mech::MoveMode;
    let b = Board::new_flat(7, 7);
    // Missed for another cause, or because the target was moved (Core p.80).
    for (wind, moved) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut ms = [unit(0, 4), unit(1, 3)];
        for m in &mut ms {
            m.pos.x = 3;
            m.weather.core_wind = wind;
            m.weather.balance = i8::from(wind);
            m.add_weapon(WeaponType::MediumLaser, LOC_RT, false)
                .unwrap();
        }
        ms[0].move_mode = MoveMode::Jump;
        charge_dfa::live_charge_order(&mut ms, 0, 1, true, 2);
        ms[0].charge.as_mut().unwrap().forced_miss = !moved;
        if moved { ms[1].pos.x = 5; }
        let decl = PhysicalDeclaration {
            attacker_idx: 0,
            target_idx: 1,
            kind: PhysicalKind::DFA,
            physical_twist: 0,
            table: PhysTable::Full,
            x6: Default::default(),
        };
        let before = ms[0].total_armor();
        resolve_physical_phase(&mut b.clone(), &mut ms, &[decl], &mut Rng::new(12));
        assert!(ms[0].prone);
        assert_eq!(before - ms[0].total_armor(), if wind { 24 } else { 18 });
    }
}

/// Rules of the lanes that joined together for 0.2: the weather with structures, coolant and artillery (Core pp.79, 120-125).
mod joined {
    use super::*;
    use bot_sim::bld6::{INSIDE, LIGHT, ROOF};
    use bot_sim::x6::Bld;
    use bot_sim::{core_weather, fire_smoke, terrain6};

    fn with(b: &mut Board, wind: bool, level: i8) -> Weather {
        let mut w = Weather { balance: u8::from(wind) as i8, wind_psr: u8::from(wind), cooling: -2 * level, ..Default::default() };
        core_weather::read(&mut w, b, &["C1".into(), u8::from(wind).to_string(), level.to_string()]).unwrap();
        w
    }

    fn city() -> Board {
        let mut b = Board::new_flat(7, 7);
        *b.bld_mut(Coord::new(3, 3)) = Bld { class: LIGHT, levels: 2, ..Bld::default() };
        b
    }

    #[test]
    fn wind_blows_on_the_roof_and_not_inside() {
        let mut b = city();
        let mut m = unit(0, 0);
        m.pos = Coord::new(3, 3);
        m.weather = with(&mut b, true, 0);
        for (stand, blows) in [(ROOF, true), (INSIDE, false)] {
            m.x6_mut().stand = stand;
            assert_eq!((m.in_wind(), m.weather_psr()), (blows, i32::from(blows)));
        }
    }

    #[test]
    fn a_burning_building_does_not_smoke_in_wind() {
        for wind in [false, true] {
            let mut b = city();
            with(&mut b, wind, 0);
            let h = b.get_mut(Coord::new(3, 3));
            h.fire = bot_sim::hex::FIRE_NEW;
            fire_smoke::set_haze(h);
            let (mut a, mut t) = (unit(0, 0), unit(1, 0));
            (a.pos, t.pos) = (Coord::new(3, 0), Coord::new(3, 3));
            t.x6_mut().stand = ROOF;
            assert_eq!(los::unit_los(&b, &a, &t).target_woods, u8::from(!wind));
        }
    }

    #[test]
    fn snow_cools_on_the_roof_and_cold_beside_it() {
        let mut b = city();
        b.hexes.iter_mut().for_each(|h| h.snow = true);
        let mut m = unit(0, 0);
        (m.pos, m.heat) = (Coord::new(3, 3), 30);
        m.weather = with(&mut b, false, -2);
        let after = |m: &Mech| {
            let mut ms = [*m];
            resolve_heat_phase(&b, &mut ms, &mut Rng::new(4));
            ms[0].heat
        };
        m.x6_mut().stand = INSIDE;
        assert_eq!(terrain6::snow_cooling(&b, &m), 0);
        let inside = after(&m);
        m.x6_mut().stand = ROOF;
        assert_eq!(terrain6::snow_cooling(&b, &m), 2);
        assert_eq!(after(&m), inside - 2);
        m.weather = Weather::default();
        assert_eq!(after(&m), inside + 2, "4 more in cold 2");
    }

    #[test]
    fn the_price_of_heat_knows_the_temperature() {
        use bot_sim::heat_worth::{explosion_for, shutdown_for};
        let mut m = unit(0, 0);
        let normal = (shutdown_for(&m, 18), explosion_for(&m, 23));
        m.weather.extreme = 2;
        assert_eq!((shutdown_for(&m, 18), explosion_for(&m, 23)), (1.0 - prob_2d6(8), 1.0 - prob_2d6(8)));
        m.weather.extreme = -2;
        assert_eq!((shutdown_for(&m, 14), explosion_for(&m, 19)), (0.0, 0.0));
        assert_eq!(normal, (1.0 - prob_2d6(6), 1.0 - prob_2d6(6)));
        assert_eq!(shutdown_for(&m, 30), 1.0);
    }

    #[test]
    fn a_menu_is_not_kept_across_a_change_of_weather() {
        use bot_sim::movement::{enumerate_moves, with_scratch};
        let b = Board::new_flat(9, 9);
        let mut m = unit(0, 0);
        m.pos = Coord::new(4, 4);
        (m.base_jump, m.active_jump_jets) = (5, 5);
        let rolls = |b: &Board, m: &Mech| {
            let mut out = vec![];
            with_scratch(|s| enumerate_moves(b, &[*m], 0, s, &mut out));
            out.iter().map(|mv| bot_sim::ground::count(b, m, mv) as usize).sum::<usize>()
        };
        let calm = rolls(&b, &m);
        let mut windy = b.clone();
        m.weather = with(&mut windy, true, 0);
        assert!(rolls(&windy, &m) > calm);
        m.weather = Weather::default();
        assert_eq!(rolls(&b, &m), calm);
    }
}

// Core pp.39–41. The native forecast has two sides and no modifiers. Replay a tie
// from the same stream and make sure it consumes precisely the tied pair and reroll.
#[test]
fn plain_initiative_and_equal_activation_groups() {
    let seed = (0..1000).find(|&s| {
        let mut r = Rng::new(s);
        r.roll_2d6() == r.roll_2d6() && r.roll_2d6() > r.roll_2d6()
    }).unwrap();
    let mut actual = Rng::new(seed);
    assert_eq!(roll_initiative(&mut actual), (1, 0));
    let mut expected = Rng::new(seed);
    for _ in 0..4 { expected.roll_2d6(); }
    assert_eq!(actual.next_u64(), expected.next_u64());
    let mut ms: Vec<_> = (0..4).map(|i| unit(i, i as i16)).collect();
    for m in &mut ms { m.team = m.id / 2; }
    assert_eq!(compute_movement_slots(&ms, 1, 0), [1, 0, 1, 0]);
    assert_eq!(compute_fire_order(&ms, 1, 0), [2, 0, 3, 1]);
    ms[3].shutdown = true;
    assert_eq!(compute_fire_order(&ms, 1, 0), [2, 0, 1]);
}

// Core p.41. Zero survivors is a draw, independently of which side was removed first.
#[test]
fn victory_counts_survivors_after_the_phase() {
    let mut game = GameState::new(Board::new_flat(1, 2), vec![unit(0, 0), unit(1, 1)], 4);
    for (a, b, result) in [(true,true,None), (true,false,Some(0)), (false,true,Some(1)), (false,false,Some(2))] {
        game.mechs[0].alive = a;
        game.mechs[1].alive = b;
        assert_eq!(game.winner(), result);
    }
}

// Same eligibility matrix as UnconsciousCrewSwitchTest. Core pp.103, 117, 180.
#[test]
fn shutdown_allows_sinks_only_and_waking_allows_no_switch() {
    use bot_sim::steps6::{eligible, Question};
    let mut m = unit(0, 0);
    for shutdown in [false, true] {
        for asleep in [false, true] {
            for woke in [false, true] {
                m.shutdown = shutdown;
                m.pilot_unconscious = asleep;
                m.x6_mut().woke = woke;
                for q in [Question::Sinks, Question::Weapon(0), Question::System(1), Question::Guidance(0)] {
                    assert_eq!(eligible(&m, q), !asleep && !woke && (!shutdown || q == Question::Sinks));
                }
            }
        }
    }
}

// Core p.203. Distinguish a forced transfer from the still open voluntary End Phase choice.
#[test]
fn console_takes_over_for_an_inactive_pilot() {
    use bot_sim::equipment_rules::{crew_hits, Warrior};
    for all in [false, true] {
        let mut m = unit(0, 0);
        m.cockpit = COCKPIT_CONSOLE;
        m.crew2 = Warrior::default();
        assert!(crew_hits(&mut m, 6, false, &mut Rng::new(1), all));
        assert_eq!(m.alive, !all);
        if !all {
            assert_eq!((m.pilot_hits, m.crew2.hits), (0, 6));
        }
    }
}
