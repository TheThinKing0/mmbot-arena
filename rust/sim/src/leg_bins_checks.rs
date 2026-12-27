// Core p.127: ammunition in a flooded location cannot be fired and can still explode. BOT_TEST_MEKS names the
// mekfiles/meks folder.
use crate::combat::{destroy_location, live_flood_hull, live_spent_crit};
use crate::hex::{Board, Coord};
use crate::mech::{Mech, WeaponType, LOC_LL, LOC_LT, LOC_RL, LOC_RT};
use crate::{attack_rules, equipment_rules, game_rules, move_rules};

/// A Quickdraw with an SRM 6 in the left torso and one ton of ammunition in each of `bins`.
fn mek(ammo: WeaponType, bins: &[usize]) -> Mech {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    let text = std::fs::read_to_string(root.join("3039u/Quickdraw QKD-4G.mtf")).unwrap();
    let mut m = crate::mtf::parse_mtf_str(&text, 10, 0).unwrap();
    m.pos = Coord::new(5, 5);
    for b in &mut m.ammo[..m.num_ammo as usize] {
        b.shots = 0;
        b.destroyed = true;
    }
    m.weapons[0].wtype = WeaponType::SRM6;
    for &loc in bins {
        m.add_ammo(ammo, loc, 1);
    }
    m.count_ams_ammo();
    m
}

fn last(m: &Mech) -> usize {
    m.num_ammo as usize - 1
}

#[test]
fn a_flooded_leg_feeds_no_weapon_and_its_ammunition_still_explodes() {
    for leg in [LOC_LL, LOC_RL] {
        let mut m = mek(WeaponType::SRM6, &[leg]);
        let full = m.ammo_for(WeaponType::SRM6);
        assert!(full > 0 && m.weapon_ready(0) && equipment_rules::bin_usable(&m, WeaponType::SRM6, last(&m)));
        live_flood_hull(&mut m, leg);
        assert_eq!((m.ammo_for(WeaponType::SRM6), m.weapon_ready(0)), (0, false));
        assert_eq!(m.megamek_ammo_bin(WeaponType::SRM6), None);
        assert!(!equipment_rules::bin_usable(&m, WeaponType::SRM6, last(&m)));
        assert!(equipment_rules::bin_options(&m, 0).is_empty());
        assert!(!m.consume_ammo(WeaponType::SRM6) && !m.consume_ammo_from(WeaponType::SRM6, last(&m) as u8));
        assert_eq!(m.ammo[last(&m)].shots, full);
        assert!(m.has_live_ammo());
        let hurt = |m: &Mech| {
            let slot = m.crits[leg].iter().position(|c| *c == crate::mech::CritSlot::Ammo(last(m) as u8)).unwrap();
            let mut after = *m;
            live_spent_crit(&Board::new_flat(8, 8), &mut after, leg, slot);
            after.internal[leg] < m.internal[leg]
        };
        assert!(hurt(&m), "a critical hit sets it off");
    }
}

#[test]
fn a_shot_comes_from_the_dry_bin() {
    let mut m = mek(WeaponType::SRM6, &[LOC_LL, LOC_RT]);
    live_flood_hull(&mut m, LOC_LL);
    let (wet, dry) = (last(&m) - 1, last(&m));
    let before = (m.ammo[wet].shots, m.ammo[dry].shots);
    assert_eq!(equipment_rules::bin_options(&m, 0), vec![dry as u8]);
    assert!(m.consume_ammo_from(WeaponType::SRM6, wet as u8) && m.consume_ammo(WeaponType::SRM6));
    assert_eq!((m.ammo[wet].shots, m.ammo[dry].shots), (before.0, before.1 - 2));
}

#[test]
fn a_flooded_leg_that_is_lost_takes_its_ammunition_with_it() {
    let mut m = mek(WeaponType::SRM6, &[LOC_LL]);
    live_flood_hull(&mut m, LOC_LL);
    let cooling = (m.active_heat_sinks, m.leg_heat_sinks, m.active_jump_jets);
    destroy_location(&mut m, LOC_LL);
    assert!(!m.has_live_ammo());
    assert_eq!((m.active_heat_sinks, m.leg_heat_sinks, m.active_jump_jets), cooling, "lost once, when it flooded");
}

#[test]
fn anti_missile_rounds_in_a_flooded_location_are_not_fired() {
    for wet in [LOC_LL, LOC_LT] {
        let mut m = mek(WeaponType::ISAMSAmmo, &[wet, LOC_RT]);
        let ton = m.ammo[last(&m)].shots;
        assert_eq!(m.ams_ammo, 2 * ton);
        live_flood_hull(&mut m, wet);
        assert_eq!(m.ams_ammo, ton);
        m.consume_ams_round();
        assert_eq!((m.ammo[last(&m) - 1].shots, m.ammo[last(&m)].shots, m.ams_ammo), (ton, ton - 1, ton - 1));
        // Its explosion takes no round from the dry bin.
        let slot = m.crits[wet].iter().position(|c| *c == crate::mech::CritSlot::Ammo(last(&m) as u8 - 1)).unwrap();
        live_spent_crit(&Board::new_flat(8, 8), &mut m, wet, slot);
        assert_eq!(m.ams_ammo, ton - 1);
        m.count_ams_ammo();
        assert_eq!(m.ams_ammo, ton - 1);
    }
}

// Core p.127: "All components in a breached location that can take critical hits become nonfunctional". Hitman HM-1 has its MASC in the
// right leg, Perseus P1 D an ECM suite in the left one and a probe in the right one. A leg that is not flooded keeps its own.
#[test]
fn a_flooded_leg_stops_its_booster_computer_ecm_and_probe() {
    mek(WeaponType::SRM6, &[]); // the rules
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    fn find(dir: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
        std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).find_map(|p| {
            if p.is_dir() { find(&p, name) } else { p.file_name().is_some_and(|n| n == name).then_some(p) }
        })
    }
    let load = |name: &str| crate::mtf::parse_mtf_file(&find(&root, name).expect(name), 1, 0).unwrap();
    let state = |m: &Mech| (m.boosters[0].works, m.has_targeting_computer, m.has_ecm, m.has_bap);
    let flooded = |m: &Mech, leg: usize| {
        let mut m = *m;
        live_flood_hull(&mut m, leg);
        assert!(m.crit_hit[leg].iter().all(|h| !h), "a breach is no critical hit");
        state(&m)
    };
    let hitman = load("Hitman HM-1.mtf");
    let (_, computer, ecm, probe) = state(&hitman);
    assert!(hitman.boosters[0].works);
    assert_eq!((flooded(&hitman, LOC_LL), flooded(&hitman, LOC_RL)), (state(&hitman), (false, computer, ecm, probe)));
    let perseus = load("Perseus P1 D.mtf");
    let (masc, computer, ..) = state(&perseus);
    assert!(perseus.has_ecm && perseus.has_bap);
    assert_eq!((flooded(&perseus, LOC_LL), flooded(&perseus, LOC_RL)), ((masc, computer, false, true), (masc, computer, true, false)));
    // No design we play has the computer in a leg.
    let mut m = mek(WeaponType::SRM6, &[]);
    let slot = m.crit_counts[LOC_RL] as usize - 1;
    (m.has_targeting_computer, m.crits[LOC_RL][slot]) = (true, crate::mech::CritSlot::TargetingComputer);
    assert_eq!((flooded(&m, LOC_LL).1, flooded(&m, LOC_RL).1), (true, false));
}

// Core pp.81, 204; Core patch 0263: the critical hits of a failed MASC go to the leg that the front column of the Kick Location Table
// names, 1-3 right, 4-6 left. The simulator read the die the other way round, so a replay of MegaMek's dice hit the other leg.
#[test]
fn a_failed_masc_hits_the_leg_the_kick_table_names() {
    let board = Board::new_flat(12, 12);
    let mut seen = [0; 2];
    for seed in 0..400 {
        let mut m = mek(WeaponType::SRM6, &[]);
        m.boosters[0].owed = true;
        let mut dice = crate::rng::Rng::new(seed);
        let (hits, leg) = (dice.roll_2d6() >= 8, dice.d6());
        crate::boosters::settle(&board, &mut m, &mut crate::rng::Rng::new(seed));
        let hit = [LOC_RL, LOC_LL].map(|l| m.crit_hit[l].iter().any(|&h| h));
        assert_eq!(hit, if hits { [leg <= 3, leg > 3] } else { [false; 2] }, "seed {seed}, die {leg}");
        seen[usize::from(leg > 3)] += i32::from(hits);
    }
    assert!(seen[0] > 40 && seen[1] > 40, "{seen:?}");
}

// Core p.81: "Weapons mounted in that leg cannot have fired that turn." A flamer fired at a hex counts too.
#[test]
fn a_leg_flamer_fired_at_a_hex_bars_that_leg_from_a_kick() {
    let board = Board::new_flat(12, 12);
    for (side, leg) in [LOC_LL, LOC_RL].into_iter().enumerate() {
        let mut m = mek(WeaponType::SRM6, &[]);
        m.weapons[0].wtype = WeaponType::Flamer;
        m.weapons[0].loc = leg as u8;
        let mut foe = m;
        (foe.id, foe.team, foe.pos) = (11, 1, Coord::new(5, 4));
        let start = [m, foe];
        let mut ms = start;
        let kick = |ms: &[Mech; 2], leg| crate::combat::kick_to_hit_with_leg(&board, &ms[0], &ms[1], leg).is_some();
        assert!(kick(&ms, 0) && kick(&ms, 1));
        let shot = crate::fire_smoke::HexAttack { attacker: 0, w_idx: 0, hex: Coord::new(5, 3), secondary: false, twist: 0, x6: Default::default() };
        crate::fire_smoke::resolve(&board, &start, &mut ms, &[shot], &mut crate::rng::Rng::new(1));
        assert!(ms[0].weapon_heat_this_turn > 0, "it fired");
        assert_eq!([kick(&ms, 0), kick(&ms, 1)], [side != 0, side != 1]);
    }
}

// Core p.127: "All components in a breached location that can take critical hits become nonfunctional", whatever the location. No
// stock design has a supercharger or an anti-missile system in a leg.
#[test]
fn a_breach_stops_every_component_of_any_location() {
    use crate::{boosters::Booster, mech::{CritSlot, LOC_LA, LOC_RA}};
    for loc in [LOC_LT, LOC_RT, LOC_LA, LOC_RA, LOC_LL, LOC_RL] {
        let start = |slot: CritSlot| {
            let mut m = mek(WeaponType::SRM6, &[]);
            m.boosters = [Booster { works: true, ..Default::default() }; 2];
            (m.has_targeting_computer, m.has_ecm, m.has_bap, m.probe_in_suite) = (true, true, true, false);
            assert!(m.add_ams(loc, false));
            m.crit_hit[loc] = Default::default();
            m.crits[loc][0] = slot;
            m.crit_counts[loc] = m.crit_counts[loc].max(1);
            m
        };
        // What works: MASC, supercharger, computer, ECM suite, probe. The anti-missile system asks for the breach itself.
        let works = |m: &Mech| [m.boosters[0].works, m.boosters[1].works, m.has_targeting_computer, m.has_ecm, m.has_bap];
        for (k, slot) in [CritSlot::MASC, CritSlot::Supercharger, CritSlot::TargetingComputer, CritSlot::ECM, CritSlot::BAP].into_iter().enumerate() {
            let mut m = start(slot);
            assert!(works(&m) == [true; 5] && m.has_ams());
            live_flood_hull(&mut m, loc);
            assert_eq!(works(&m), std::array::from_fn(|i| i != k), "{slot:?} in {loc}");
            assert!(!m.has_ams() && !m.crit_hit[loc][0] && m.alive, "{loc}");
            // Of another location it stops nothing.
            let mut m = start(slot);
            live_flood_hull(&mut m, if loc == LOC_LL { LOC_RL } else { LOC_LL });
            assert!(works(&m) == [true; 5] && m.has_ams());
        }
    }
}

// Core pp.90, 127, 203: the life support of a torso-mounted cockpit is in the side torsos. It is lost with either of them, breached or
// destroyed. MegaMek counts the slots of both too (`HeatResolver`).
#[test]
fn a_lost_side_torso_takes_the_life_support_of_a_torso_cockpit() {
    mek(WeaponType::SRM6, &[]); // the rules
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    fn find(dir: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
        std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).find_map(|p| {
            if p.is_dir() { find(&p, name) } else { p.file_name().is_some_and(|n| n == name).then_some(p) }
        })
    }
    let start = crate::mtf::parse_mtf_file(&find(&root, "Grasshopper GHR-7P.mtf").unwrap(), 1, 0).unwrap();
    assert!(start.torso_cockpit() && !start.life_support_hit);
    for (lose, lost) in [(LOC_LT, true), (LOC_RT, true), (LOC_LL, false)] {
        let (mut wet, mut gone) = (start, start);
        live_flood_hull(&mut wet, lose);
        destroy_location(&mut gone, lose);
        assert_eq!((wet.life_support_hit, gone.life_support_hit), (lost, lost), "{lose}");
    }
}
