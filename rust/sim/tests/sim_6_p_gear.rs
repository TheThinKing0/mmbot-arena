//! Spikes, shields, the lance and anti-missile systems: rules without a test of their own until 22 Dec, and what a charge is
//! forecast to do. Units are built by hand: no design with these items is admitted yet.
use bot_sim::charge_dfa::{self, CHARGE, DFA};
use bot_sim::combat::{self, PhysTable, PhysicalDeclaration, PhysicalKind, WeaponDeclaration};
use bot_sim::displace;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::melee6::{self, CHARGE_LANCE, CHARGE_SPIKES};
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::steps6::Step;
use bot_sim::{munition6, pd6, special6, struct6};

const TORSO: u8 = 1 << LOC_CT | 1 << LOC_LT | 1 << LOC_RT;

/// 50 tons, no slot that can explode; piloting 0 passes every roll these attacks cause.
fn unit(id: u8, row: i16, facing: u8) -> Mech {
    let mut m = Mech::new_empty(id, id, 255, "Test", 50, 1000, false, EngineType::Standard, false, 5, 5, 10, [100; 11], [true; 2], [true; 2]);
    (m.pos, m.facing, m.piloting, m.moved_this_turn) = (Coord::new(8, row), facing, 0, id == 1);
    m.active_jump_jets = 5;
    m
}

/// Attacker `apart` hexes south of the target, facing it; the target faces back.
fn pair(apart: i16) -> (Board, Vec<Mech>) {
    (Board::new_flat(17, 17), vec![unit(0, 11 + apart, 0), unit(1, 11, 3)])
}

fn lost(before: &Mech, after: &Mech) -> f32 {
    let sum = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(x, y)| f32::from(x - y)).sum::<f32>();
    let halves = |m: &Mech| 0.5 * m.x6().armor_half.count_ones() as f32;
    sum(&before.armor, &after.armor) + sum(&before.internal, &after.internal) + halves(after) - halves(before)
}

fn hurt(before: &Mech, after: &Mech) -> Vec<usize> {
    (0..11).filter(|&l| after.armor[l] < before.armor[l]).collect()
}

fn entries(b: &Board, m: &[Mech], kind: u8, weapon: u8) -> Vec<MoveCandidate> {
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(b, m, 0, s, &mut out));
    out.retain(|c| c.run_path.attack() == Some((kind, 1)) && c.x6().charge_weapon == weapon);
    out.sort_by_key(|c| std::cmp::Reverse(c.hexes_moved));
    out
}

/// Every hit of the first such attack over many dice, and its forecast.
fn hits(b: &mut Board, m: &[Mech], kind: u8, weapon: u8) -> (charge_dfa::Forecast, Vec<Vec<Mech>>) {
    let c = entries(b, m, kind, weapon).into_iter().next().expect("an entry");
    let f = charge_dfa::forecast(b, m, 0, &c).expect("a forecast");
    let all = (0..1500).filter_map(|seed| {
        let (mut u, mut rng) = (m.to_vec(), Rng::new(seed));
        combat::apply_move(b, &mut u, 0, c, &mut rng);
        combat::resolve_physical_phase(b, &mut u, &[], &mut rng);
        (u[1].pos != m[1].pos && !u[0].prone && !u[1].prone).then_some(u)
    }).collect();
    (f, all)
}

fn mean(all: &[Vec<Mech>], before: &[Mech], i: usize) -> f32 {
    all.iter().map(|u| lost(&before[i], &u[i])).sum::<f32>() / all.len() as f32
}

fn shielded(m: &mut Mech, da: u8) {
    m.x6_mut().shield_size = [1, 0];
    m.x6_mut().shield_da = [da, 0];
    m.x6_mut().shield_dc = [100, 0];
}

/// The forecast is the mean of what the attack does.
#[test]
fn a_charge_is_forecast_as_it_is_played() {
    type Mark = fn(&mut [Mech]);
    let cases: [(&str, u8, u8, Mark); 10] = [
        ("plain", CHARGE, 0, |_| {}),
        ("spiked target", CHARGE, 0, |m| m[1].x6_mut().spikes = 255),
        ("target with a shield", CHARGE, 0, |m| shielded(&mut m[1], 3)),
        ("spikes used", CHARGE, CHARGE_SPIKES, |m| m[0].x6_mut().spikes = TORSO),
        ("spikes used on hardened armour", CHARGE, CHARGE_SPIKES, |m| {
            m[0].x6_mut().spikes = TORSO;
            m[1].x6_mut().armor_kind = ARMOR_KIND_HARDENED;
        }),
        ("spiked target, reflective armour", CHARGE, 0, |m| {
            m[1].x6_mut().spikes = 255;
            m[1].x6_mut().armor_kind = ARMOR_KIND_REFLECTIVE;
        }),
        ("spiked target, ferro-lamellor armour", CHARGE, 0, |m| {
            m[1].x6_mut().spikes = 255;
            m[1].x6_mut().armor_kind = ARMOR_KIND_FERRO_LAMELLOR;
        }),
        ("shield under impact-resistant armour", CHARGE, 0, |m| {
            shielded(&mut m[1], 3);
            m[1].x6_mut().armor_kind = ARMOR_KIND_IMPACT_RESISTANT;
        }),
        ("from above on spikes", DFA, 0, |m| m[1].x6_mut().spikes = 255),
        ("from above on a shield", DFA, 0, |m| shielded(&mut m[1], 5)),
    ];
    for (name, kind, weapon, mark) in cases {
        let (mut b, mut m) = pair(4);
        mark(&mut m);
        let (f, all) = hits(&mut b, &m, kind, weapon);
        assert!(all.len() > 200, "{name}: {}", all.len());
        let (dealt, taken) = (mean(&all, &m, 1), mean(&all, &m, 0));
        assert!((f.dealt - dealt).abs() < 0.04 * dealt + 0.1, "{name}: forecast {}, played {dealt}", f.dealt);
        if weapon != CHARGE_SPIKES && kind == CHARGE {
            assert!((f.taken_hit - taken).abs() < 0.04 * taken + 0.1, "{name}: own damage {}, played {taken}", f.taken_hit);
        }
    }
}

/// The weapon that does more is worth more: the lance through armour, not on ablative armour nor at a shield.
#[test]
fn the_weapon_of_a_charge_is_ranked_by_its_target() {
    let dealt = |mark: fn(&mut Mech), weapon: u8| {
        let (b, mut m) = pair(4);
        m[0].melee_weapon[1] = MeleeWeapon::Lance;
        m[0].x6_mut().spikes = TORSO;
        mark(&mut m[1]);
        let c = entries(&b, &m, CHARGE, weapon)[0];
        charge_dfa::forecast(&b, &m, 0, &c).unwrap().dealt
    };
    for w in [CHARGE_LANCE, CHARGE_SPIKES] {
        assert!(dealt(|_| {}, w) > dealt(|_| {}, 0) + 0.5, "weapon {w}");
    }
    let ablative: fn(&mut Mech) = |t| t.x6_mut().armor_kind = ARMOR_KIND_ABA;
    assert_eq!(dealt(ablative, CHARGE_LANCE), dealt(ablative, 0), "p.201");
    let behind: fn(&mut Mech) = |t| {
        shielded(t, 3);
        t.x6_mut().shield_raised = 1;
    };
    let gain = |mark| dealt(mark, CHARGE_LANCE) - dealt(mark, 0);
    assert!(gain(behind) < 0.8 * gain(|_| {}), "p.196: no check where the shield stands");
}

/// An enemy that could charge with spikes is a greater danger, and spikes of one's own a smaller one.
#[test]
fn the_danger_of_a_charge_counts_the_weapon_and_the_spikes() {
    let danger = |mark: fn(&mut [Mech])| {
        let (b, mut m) = pair(4);
        (m[0].moved_this_turn, m[0].base_jump, m[0].active_jump_jets) = (false, 0, 0);
        mark(&mut m);
        charge_dfa::charged_danger(&b, &m, 1, &m[1])
    };
    let plain = danger(|_| {});
    assert!(plain > 0.0);
    assert!(danger(|m| m[0].x6_mut().spikes = TORSO) > plain);
    assert!(danger(|m| m[1].x6_mut().spikes = 255) < plain);
}

/// p.196: 5 points become 1, and 2 come back for each group, to the centre torso.
#[test]
fn a_charge_into_spikes() {
    let (mut b, mut m) = pair(4);
    m[1].x6_mut().spikes = 255;
    let c = entries(&b, &m, CHARGE, 0)[0];
    let points = charge_dfa::charge_damage(50, c.hexes_moved);
    let groups = f32::from(points.div_ceil(5) as u8);
    let blunted = (0..points.div_ceil(5)).map(|n| (points - 5 * n).min(5).saturating_sub(4).max(1)).sum::<u32>() as f32;
    for u in hits(&mut b, &m, CHARGE, 0).1 {
        assert_eq!(lost(&m[1], &u[1]), blunted);
        assert_eq!(lost(&m[0], &u[0]), 5.0 + 2.0 * groups);
        assert!(m[0].armor[LOC_CT] - u[0].armor[LOC_CT] >= 2 * groups as u8);
    }
}

/// p.196: each group that strikes a cluster used in the charge breaks it on a 1.
#[test]
fn used_spikes_break_one_time_in_six() {
    let (mut b, mut m) = pair(4);
    m[0].x6_mut().spikes = 255;
    let all = hits(&mut b, &m, CHARGE, CHARGE_SPIKES).1;
    let broken = all.iter().filter(|u| u[0].x6().spikes != 255).count() as f32 / all.len() as f32;
    assert!((0.11..0.23).contains(&broken), "{broken}");
    assert!(hits(&mut b, &m, CHARGE, 0).1.iter().all(|u| u[0].x6().spikes == 255), "not used, not broken");
    // S5, p.202: a group that ferro-lamellor armour takes away strikes no spikes.
    m[0].x6_mut().armor_kind = ARMOR_KIND_FERRO_LAMELLOR;
    assert!(hits(&mut b, &m, CHARGE, CHARGE_SPIKES).1.iter().all(|u| u[0].x6().spikes == 255));
}

/// p.196: the 2 points come "in addition": armour or water that leaves nothing of the hit does not spare the attacker.
#[test]
fn spikes_hurt_an_attacker_whose_hit_does_nothing() {
    let (mut b, mut m) = pair(4);
    let own = lost(&m[0], &hits(&mut b, &m, DFA, 0).1[0][0]);
    m[1].x6_mut().spikes = 255;
    m[1].x6_mut().armor_kind = ARMOR_KIND_FERRO_LAMELLOR;
    let groups = charge_dfa::charge_damage(50, entries(&b, &m, CHARGE, 0)[0].hexes_moved).div_ceil(5) as f32;
    for u in hits(&mut b, &m, CHARGE, 0).1 {
        assert_eq!((lost(&m[1], &u[1]), lost(&m[0], &u[0])), (0.0, 5.0 + 2.0 * groups), "a charge");
    }
    for u in hits(&mut b, &m, DFA, 0).1 {
        assert_eq!((lost(&m[1], &u[1]), lost(&m[0], &u[0])), (0.0, own + 6.0), "a death from above");
    }
    // A punch of 5 points, 1 after the spikes: nothing is left on this armour, nor in Depth 2 on standard armour.
    let punch = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::PunchRight, physical_twist: 0, table: PhysTable::Full, x6: PhysicalX6::NONE };
    for (armor, depth) in [(ARMOR_KIND_FERRO_LAMELLOR, 0), (0, 2)] {
        let (mut b, mut m) = pair(1);
        b.hexes.iter_mut().for_each(|h| h.water = depth);
        m[1].x6_mut().spikes = 255;
        m[1].x6_mut().armor_kind = armor;
        let mut pricked = 0;
        for seed in 0..100 {
            let mut u = m.clone();
            combat::resolve_physical_phase(&mut b, &mut u, &[punch], &mut Rng::new(seed));
            assert_eq!(lost(&m[1], &u[1]), 0.0, "armour {armor}, Depth {depth}");
            if lost(&m[0], &u[0]) > 0.0 {
                pricked += 1;
                assert_eq!((hurt(&m[0], &u[0]), lost(&m[0], &u[0])), (vec![LOC_RA], 2.0));
            }
        }
        assert!(pricked > 50, "armour {armor}, Depth {depth}: {pricked}");
    }
}

/// pp.80, 196: 15 points in three groups; the legs that struck share the 2 points of each.
#[test]
fn deaths_from_above_on_spikes_and_shields() {
    let (mut b, plain) = pair(4);
    let own = lost(&plain[0], &hits(&mut b, &plain, DFA, 0).1[0][0]);
    let mut m = plain.clone();
    m[1].x6_mut().spikes = 255;
    for u in hits(&mut b, &m, DFA, 0).1 {
        assert_eq!((lost(&m[1], &u[1]), lost(&m[0], &u[0])), (3.0, own + 6.0));
        assert!(hurt(&m[0], &u[0]).iter().all(|l| matches!(*l, LOC_LL | LOC_RL)));
    }
    let mut m = plain.clone();
    shielded(&mut m[1], 5);
    let all = hits(&mut b, &m, DFA, 0).1;
    assert!(all.iter().all(|u| u[1].armor[LOC_LA] == 100 && lost(&m[1], &u[1]) == 15.0 - 5.0 * f32::from(100 - u[1].x6().shield_dc[0])));
    assert!(all.iter().any(|u| u[1].x6().shield_dc[0] < 100));
}

/// p.83, p.196: a push touches the Punch Location Table; spikes there cost each arm 1.
#[test]
fn a_push_on_spikes() {
    let (mut b, mut m) = pair(1);
    m[1].x6_mut().spikes = TORSO;
    let push = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::Push, physical_twist: 0, table: PhysTable::Full, x6: PhysicalX6::NONE };
    let (mut pushed, mut pricked) = (0, 0);
    for seed in 0..600 {
        let mut u = m.clone();
        combat::resolve_physical_phase(&mut b, &mut u, &[push], &mut Rng::new(seed));
        pushed += u32::from(u[1].pos != m[1].pos);
        if lost(&m[0], &u[0]) > 0.0 {
            pricked += 1;
            assert_eq!((hurt(&m[0], &u[0]), lost(&m[0], &u[0])), (vec![LOC_LA, LOC_RA], 2.0));
        }
    }
    let share = pricked as f32 / pushed as f32;
    assert!((0.4..0.6).contains(&share), "three faces of six: {share}");
}

/// S3, p.195: a 'Mech that falls on the unit is an external source.
#[test]
fn a_shield_stops_a_fall_from_above() {
    let mut worn = 0;
    for seed in 0..300 {
        let (mut b, mut m) = pair(1);
        b.get_mut(m[0].pos).elevation = 4;
        shielded(&mut m[1], 5);
        let before = m.clone();
        displace::displace(&mut b, &mut m, 0, 0, None, false, false, &mut Rng::new(seed));
        assert_eq!(m[1].armor[LOC_LA], before[1].armor[LOC_LA], "seed {seed}: groups of 5 against 5 points");
        worn += u32::from(m[1].x6().shield_dc[0] < 100);
    }
    assert!(worn > 20, "{worn}");
}

/// M7, p.205: the lance's one point in composite and in reinforced structure.
#[test]
fn the_point_of_a_lance_in_other_structure() {
    for (kind, pips) in [(0, 1), (struct6::COMPOSITE, 2), (struct6::REINFORCED, 0)] {
        let (mut b, mut m) = pair(1);
        m[0].melee_weapon[1] = MeleeWeapon::Lance;
        m[1].x6_mut().structure_kind = kind;
        let thrust = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::MeleeRight, physical_twist: 0, table: PhysTable::Full, x6: PhysicalX6::NONE };
        let (mut most, mut halves) = (0, 0);
        for seed in 0..400 {
            let mut u = m.clone();
            combat::resolve_physical_phase(&mut b, &mut u, &[thrust], &mut Rng::new(seed));
            // The check that follows can take a limb off: not the lance's own point.
            most = (0..8).filter(|&l| u[1].internal[l] > 0).map(|l| m[1].internal[l] - u[1].internal[l]).fold(most, u8::max);
            halves += u32::from(u[1].x6().structure_half != 0);
        }
        assert_eq!((most, halves > 0), (pips, kind == struct6::REINFORCED), "structure {kind}");
    }
}

/// p.205: the lance's point on the last pip of a composite arm takes one pip there and one of the bare side torso behind it.
#[test]
fn the_point_of_a_lance_is_shared_between_two_composite_locations() {
    for (armor, shared) in [(0, 1), (100, 0)] {
        let (mut b, mut m) = pair(1);
        m[0].melee_weapon[1] = MeleeWeapon::Lance;
        m[1].x6_mut().structure_kind = struct6::COMPOSITE;
        for (arm, torso) in [(LOC_LA, LOC_LT), (LOC_RA, LOC_RT)] {
            (m[1].internal[arm], m[1].internal[torso], m[1].armor[torso]) = (1, 100, armor);
        }
        let thrust = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::MeleeRight, physical_twist: 0, table: PhysTable::Full, x6: PhysicalX6::NONE };
        let mut lost_arms = 0;
        for seed in 0..600 {
            let mut u = m.clone();
            combat::resolve_physical_phase(&mut b, &mut u, &[thrust], &mut Rng::new(seed));
            for (arm, torso) in [(LOC_LA, LOC_LT), (LOC_RA, LOC_RT)] {
                // 100 points of armour stop the thrust itself: only its check reaches the arm's structure.
                if u[1].internal[arm] == 0 {
                    lost_arms += 1;
                    assert_eq!((100 - u[1].internal[torso], u[1].x6().structure_half), (shared, 0), "seed {seed}, armour {armor}");
                }
            }
        }
        assert!(lost_arms > 10, "{lost_arms}");
    }
}

fn with_ams(m: &mut Mech, loc: usize, rear: bool) {
    assert!(m.add_ams(loc, rear));
    m.push_crit(loc, CritSlot::AMS);
    m.ams_ammo = 12;
}

/// p.206: an AMS covers the arc of its location, in the rear if it is mounted there; p.195: a raised shield bars it, but
/// not one that faces the rear.
#[test]
fn an_ams_works_where_it_is_mounted() {
    // The unit stands at (8, 11) and faces south; ahead, behind, at its left and at its right.
    let from = [(8, 14), (8, 8), (13, 11), (3, 11)].map(|(x, y)| Coord::new(x, y));
    for (loc, rear, open, raised) in [
        (LOC_LT, false, [true, false, false, false], [false; 4]),
        (LOC_LT, true, [false, true, false, false], [false, true, false, false]),
        (LOC_LA, false, [true, false, true, false], [false; 4]),
        (LOC_RA, false, [true, false, false, true], [true, false, false, true]),
        (LOC_HD, false, [true, false, false, false], [true, false, false, false]),
    ] {
        let mut m = unit(1, 11, 3);
        with_ams(&mut m, loc, rear);
        shielded(&mut m, 3);
        assert_eq!(from.map(|c| melee6::ams_covers(&m, c)), open, "location {loc}, rear {rear}");
        m.x6_mut().shield_raised = 1;
        assert_eq!(from.map(|c| melee6::ams_covers(&m, c)), raised, "behind the left shield: location {loc}, rear {rear}");
        assert_eq!(melee6::ams_barred(&m), raised == [false; 4]);
    }
}

#[test]
fn an_ams_in_the_rear_stops_missiles_from_behind() {
    for (south, rear, engages) in [(true, false, true), (true, true, false), (false, false, false), (false, true, true)] {
        let (mut b, mut m) = pair(3);
        if !south {
            (m[0].pos, m[0].facing) = (Coord::new(8, 8), 3);
        }
        m[0].add_weapon(WeaponType::StreakSRM2, LOC_RT, false);
        m[0].ammo[0] = AmmoBin { wtype: WeaponType::StreakSRM2, loc: LOC_RT as u8, shots: 50, destroyed: false, munition: Munition::Standard };
        m[0].num_ammo = 1;
        with_ams(&mut m[1], LOC_LT, rear);
        let shot = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
        let used = (0..60).any(|seed| {
            let mut u = m.clone();
            combat::resolve_weapon_phase(&mut b, &mut u, &[shot], &mut Rng::new(seed));
            u[1].ams_shots_this_turn > 0
        });
        assert_eq!(used, engages, "from the {}, rear mount {rear}", if south { "front" } else { "rear" });
    }
}

/// p.206: the loss of one AMS does not end the other.
#[test]
fn the_second_ams_outlives_the_first() {
    let mut m = unit(1, 11, 3);
    with_ams(&mut m, LOC_LT, false);
    with_ams(&mut m, LOC_RT, true);
    for (loc, left) in [(LOC_LT, true), (LOC_RT, false)] {
        combat::destroy_location(&mut m, loc);
        assert_eq!(m.has_ams(), left);
    }
}

/// p.195: "any AMS type": laser systems and the APDS too.
#[test]
fn a_raised_shield_silences_every_kind_of_ams() {
    for (kind, loc) in [(2, LOC_LT), (1, LOC_LT), (2, LOC_RT), (1, LOC_RT)] {
        let mut m = unit(1, 11, 3);
        m.x6_mut().pd[0] = PointDefence { kind, loc: loc as u8, destroyed: 0, used: 0 };
        m.x6_mut().sys_fitted |= SYS_POINT_DEFENCE;
        m.x6_mut().sys_on |= SYS_POINT_DEFENCE;
        m.ammo[0] = AmmoBin { wtype: WeaponType::APDSAmmo, loc: LOC_CT as u8, shots: 10, destroyed: false, munition: Munition::Standard };
        m.num_ammo = 1;
        shielded(&mut m, 3);
        let works = |m: &Mech| if kind == 1 {
            let f = pd6::Flight { from: Coord::new(8, 14), target: 0, weapon: WeaponType::SRM6, worth: None };
            pd6::allot(&bot_sim::hex::Board::new_flat(32, 32), &mut [*m], &[f])[0].is_some()
        } else {
            special6::ams_ready(m) && melee6::ams_covers(m, Coord::new(8, 14))
        };
        assert!(works(&m), "kind {kind}");
        m.x6_mut().shield_raised = 1;
        assert_eq!(works(&m), loc == LOC_RT, "kind {kind}, location {loc}");
    }
}

/// p.196: armour-piercing shells do nothing more than their damage where a shield stands.
#[test]
fn armour_piercing_shells_stop_at_a_shield() {
    let check = |raised: u8, whole: bool, loc: usize, rear: bool| {
        let mut before = unit(1, 11, 3);
        shielded(&mut before, 3);
        before.x6_mut().shield_raised = raised;
        before.x6_mut().shield_dc[0] = if whole { 100 } else { 0 };
        let mut m = before;
        m.armor[loc + if rear { 7 } else { 0 }] -= 7;
        let (mut rng, start) = (Rng::new(5), Rng::new(5));
        munition6::ap_check(&Board::new_flat(17, 17), &mut m, &before, loc, rear, -1, &mut rng);
        rng.next_u64() != start.clone().next_u64()
    };
    assert!(!check(0, true, LOC_LA, false), "the arm that carries it");
    assert!(check(0, false, LOC_LA, false), "a spent shield stops nothing");
    assert!(check(0, true, LOC_LT, false) && !check(1, true, LOC_LT, false), "raised, it covers the side");
    assert!(check(1, true, LOC_LT, true), "p.195: never the rear");
    assert!(check(1, true, LOC_RT, false));
}

/// S6: raising a shield is worth less if it silences an AMS.
#[test]
fn raising_a_shield_counts_the_ams_it_silences() {
    let worth = |rear: bool| {
        let (b, mut m) = pair(5);
        m[0].add_weapon(WeaponType::LRM20, LOC_RT, false);
        m[0].ammo[0] = AmmoBin { wtype: WeaponType::LRM20, loc: LOC_RT as u8, shots: 6, destroyed: false, munition: Munition::Standard };
        m[0].num_ammo = 1;
        shielded(&mut m[1], 3);
        with_ams(&mut m[1], LOC_LT, rear);
        melee6::raise_ev(Step::Ranged, &b, &m, 1, 1)
    };
    assert!(worth(false) < worth(true) - 0.1, "{} {}", worth(false), worth(true));
}
