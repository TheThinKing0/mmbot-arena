// Tests of tree clubs: every one the bots propose passes check_action. TREE_CLUB_MTF names the file of a 'Mech with
// two hands (Quickdraw QKD-4G).
use super::*;
use crate::hex::Coord;
use crate::mech::MeleeWeapon as W;

fn rules() {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
}

fn pair(side: usize) -> (Board, Vec<Mech>) {
    let text = std::fs::read_to_string(std::env::var("TREE_CLUB_MTF").expect("TREE_CLUB_MTF")).unwrap();
    let mut ms: Vec<Mech> = (0..2u8).map(|i| crate::mtf::parse_mtf_str(&text, i + 10, i).unwrap()).collect();
    ms[side].pos = Coord::new(4, 7);
    ms[1 - side].pos = Coord::new(4, 6);
    for m in &mut ms {
        m.piloting = 5;
        m.gunnery = 4;
    }
    (Board::new_flat(12, 12), ms)
}

#[test]
fn every_club_the_chooser_proposes_is_accepted() {
    rules();
    let (mut states, mut narrowed, mut clubs) = (0, 0, 0);
    for side in [0usize, 1] {
        let (flat, base) = pair(side);
        let (a, b) = (side, 1 - side);
        for item in [W::TreeClub, W::Club] {
        for facing in 0..6u8 { for twist in -1..=1i8 { for twisted in [false, true] {
        for level in -2..=2i8 { for water in 0..=1u8 { for building in 0..=1u8 {
        for prone in [false, true] { for fired in [false, true] {
            if twist != 0 && !twisted { continue; }
            let (mut board, mut ms) = (flat.clone(), base.clone());
            let hex = board.get_mut(ms[b].pos);
            hex.elevation = level;
            hex.water = water;
            hex.building_class = building;
            hex.building_height = building;
            ms[a].facing = facing;
            ms[a].torso_twist = twist;
            ms[a].twisted_in_weapon_phase = twisted;
            ms[a].arm_fired_this_turn[0] = fired;
            ms[a].melee_weapon = [W::None, item];
            ms[b].prone = prone;
            let Ok(p) = project_physical(&board, &ms, side as u8, side as u8, &[]) else { continue };
            if !p.is_up(&board, &ms, a) { continue; }
            states += 1;
            // The full club calculator still values what check_action cannot accept.
            let free = crate::bot::best_physical(&board, &ms, a).0;
            if free.kind == Kind::MeleeRight && tree_club_tn(&board, &ms[a], &ms[b], free.physical_twist).is_none() {
                narrowed += 1;
            }
            let d = choose_physical_after(&board, &ms, &p, a)
                .unwrap_or_else(|e| panic!("{e}: {item:?} facing {facing} twist {twist}/{twisted} level {level} \
                    water {water} building {building} prone {prone} fired {fired}"));
            if d.kind == Kind::MeleeRight {
                clubs += 1;
                assert_eq!(item, W::TreeClub);
            }
            // Where the full calculator picks a supported swing, the chooser does too.
            if free.kind == Kind::MeleeRight && tree_club_tn(&board, &ms[a], &ms[b], free.physical_twist).is_some() {
                assert_eq!((d.kind, d.target_idx, d.physical_twist), (free.kind, free.target_idx, free.physical_twist));
            }
        }}}}}}}}
        }
    }
    println!("states {states}, unsupported swings avoided {narrowed}, clubs still swung {clubs}");
    assert!(narrowed > 0 && clubs > 0, "the grid must cover both sides of the limit");
}

#[test]
fn a_built_in_melee_weapon_is_still_refused_not_ignored() {
    rules();
    let (board, mut ms) = pair(0);
    ms[0].melee_weapon = [W::None, W::Hatchet];
    ms[0].facing = 0;
    let p = project_physical(&board, &ms, 0, 0, &[]).unwrap();
    assert_eq!(crate::bot::best_physical(&board, &ms, 0).0.kind, Kind::MeleeRight);
    assert_eq!(choose_physical_after(&board, &ms, &p, 0).err(), Some("illegal physical declaration"));
}
