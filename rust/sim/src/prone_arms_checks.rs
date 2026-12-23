// Tests of volleys from both arms of a prone unit. BOT_TEST_MEKS names the mekfiles/meks folder.
use super::*;
use crate::hex::Coord;
use crate::mech::{LOC_LA, LOC_RA};

fn load(rel: &str, id: u8, team: u8) -> Mech {
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    let mut m = crate::mtf::parse_mtf_str(&std::fs::read_to_string(root.join(rel)).unwrap(), id, team).unwrap();
    m.piloting = 5;
    m.gunnery = 4;
    m
}

fn bits(ws: &[usize]) -> u32 {
    ws.iter().map(|w| 1 << w).sum()
}

#[test]
fn prone_volley_keeps_the_shots_megamek_resolves() {
    // Three LRM 15 in each arm.
    let mut a = load("3060u/Nova Cat B.mtf", 10, 1);
    let mut b = load("3050U/Annihilator ANH-1A.mtf", 11, 0);
    a.pos = Coord::new(3, 8);
    b.pos = Coord::new(11, 8);
    let at = |loc: usize| -> Vec<usize> {
        (0..a.num_weapons as usize).filter(|&w| a.weapons[w].loc as usize == loc).collect()
    };
    let (la, ra) = (at(LOC_LA), at(LOC_RA));
    let body: Vec<usize> = (0..a.num_weapons as usize).filter(|w| !la.contains(w) && !ra.contains(w)).collect();
    assert!(la.len() > 1 && ra.len() > 1 && !body.is_empty());
    let all: Vec<usize> = body.iter().chain(&la).chain(&ra).copied().collect();
    let board = Board::new_flat(16, 17);
    let volley = Shot { target_idx: 1, weapon_mask: bits(&all), ..Shot::hold(0) };

    assert_eq!(prone_arm_losses(&a, &all), 0);
    a.prone = true;
    assert_eq!(check_volley(&a, &volley, &[]), Err("prone volley needs a free supporting arm"));
    for arm in [&la, &ra] {
        let one: Vec<usize> = body.iter().chain(arm).copied().collect();
        assert_eq!(prone_arm_losses(&a, &one), 0);
    }
    assert_eq!(prone_arm_losses(&a, &all), bits(&ra));
    let other: Vec<usize> = ra.iter().chain(&la).chain(&body).copied().collect();
    assert_eq!(prone_arm_losses(&a, &other), bits(&la));
    // Left, right, left: the last left shot is lost too, although the right one never fires.
    assert_eq!(prone_arm_losses(&a, &[la[0], ra[0], la[1], body[0]]), bits(&[ra[0], la[1]]));

    let ms = [a, b];
    for (order, kept) in [(&all, &la), (&other, &ra)] {
        let d = without_losses(&board, &ms, volley, prone_arm_losses(&a, order)).unwrap();
        assert_eq!(d, Shot { weapon_mask: bits(&body) | bits(kept), ..volley });
        assert_eq!(check_volley(&a, &d, &[]), Ok(()));
    }
}
