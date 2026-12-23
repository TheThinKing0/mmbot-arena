// Tests of fit_ammo: a trimmed volley passes check_volley and is otherwise unchanged. BOT_TEST_MEKS names the
// mekfiles/meks folder.
use super::*;
use crate::hex::Coord;
use crate::mech::MAX_WEAPONS;

fn load(rel: &str, id: u8, team: u8) -> Mech {
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    let mut m = crate::mtf::parse_mtf_str(&std::fs::read_to_string(root.join(rel)).unwrap(), id, team).unwrap();
    m.piloting = 5;
    m.gunnery = 4;
    m
}

fn requested(a: &Mech, d: &Shot, w: usize) -> u32 {
    (0..a.num_weapons as usize)
        .filter(|&k| (d.weapon_mask | d.secondary_weapon_mask) >> k & 1 == 1 && a.weapons[k].wtype == a.weapons[w].wtype)
        .map(|k| u32::from(combat::rapid_fire_shots(a, k, d.single_mask >> k & 1 == 1))).sum()
}

fn sweep(rel: &str) -> (usize, usize) {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    let board = Board::new_flat(16, 17);
    let mut ms = vec![load(rel, 10, 0), load("3039u/Quickdraw QKD-4G.mtf", 11, 1), load("3039u/Quickdraw QKD-4G.mtf", 12, 1)];
    ms[0].pos = Coord::new(7, 12);
    ms[1].pos = Coord::new(7, 5);
    ms[2].pos = Coord::new(9, 6);
    let n = ms[0].num_weapons as usize;
    let (mut same, mut trimmed) = (0, 0);
    for rounds in 1..=5u16 {
        // `rounds` left in the first bin of each weapon type, the rest empty.
        let mut seen = vec![];
        for k in 0..ms[0].num_ammo as usize {
            let first = !seen.contains(&ms[0].ammo[k].wtype);
            seen.push(ms[0].ammo[k].wtype);
            ms[0].ammo[k].shots = if first { rounds } else { 0 };
        }
        let rapid: u32 = (0..n).filter(|&w| combat::is_rapid_fire(&ms[0].weapons[w].wtype.spec())).map(|w| 1 << w).sum();
        for mask in 1u32..1 << n { for split in [0u32, 0b0101_0101, 0b1100_1100] { for single in [0, rapid & mask] {
            let mut d = Shot { target_idx: 1, weapon_mask: mask & !split, secondary_weapon_mask: mask & split,
                               single_mask: single, ..Shot::hold(0) };
            if d.weapon_mask == 0 { continue; }
            if d.secondary_weapon_mask != 0 { d.secondary_target_idx = Some(2); }
            let before = check_volley(&ms[0], &d, &[]);
            let fit = fit_ammo(&board, &ms, d);
            if before != Err(OVERCOMMITTED) {
                assert_eq!(fit, d);
                same += 1;
                continue;
            }
            trimmed += 1;
            assert_eq!(check_volley(&ms[0], &fit, &[]), Ok(()), "{rel} rounds {rounds} {d:?}");
            let kept = fit.weapon_mask | fit.secondary_weapon_mask;
            assert_eq!(kept & !mask, 0);
            for w in (0..n).filter(|&w| mask >> w & 1 == 1) {
                let target = |x: &Shot| if x.weapon_mask >> w & 1 == 1 { Some(x.target_idx) } else { x.secondary_target_idx };
                if kept >> w & 1 == 1 {
                    assert_eq!(target(&fit), target(&d));
                } else {
                    // Only a weapon of a short type is withdrawn, and only when no round is left for it.
                    assert!(ms[0].weapons[w].wtype.spec().uses_ammo);
                    assert!(requested(&ms[0], &d, w) > u32::from(ms[0].ammo_for(ms[0].weapons[w].wtype)));
                    assert_eq!(requested(&ms[0], &fit, w), u32::from(ms[0].ammo_for(ms[0].weapons[w].wtype)));
                    assert_eq!((fit.aim[w], fit.bin[w], fit.single_mask >> w & 1), (combat::AIM_NONE, combat::BIN_AUTO, 0));
                }
            }
        }}}
    }
    assert!(MAX_WEAPONS >= n && same > 0 && trimmed > 0, "{rel}: same {same}, trimmed {trimmed}");
    (same, trimmed)
}

#[test]
fn trimmed_volleys_fit_the_rounds_left() {
    // Four LRM 5 on one bin, six LRM 15, and four Ultra autocannons (rate of fire counts too).
    for rel in ["3075/BattleAxe BKX-7NC.mtf", "3060u/Nova Cat B.mtf", "3067/Vanquisher VQR-2B.mtf"] {
        let (same, trimmed) = sweep(rel);
        println!("{rel}: unchanged {same}, trimmed {trimmed}");
    }
}
