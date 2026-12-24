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
