// Tests of found clubs, trees and limbs: every one the bots propose passes check_action. TREE_CLUB_MTF names the file of a 'Mech with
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
            ms[a].melee_weapon = [W::None, W::None, item];
            ms[b].prone = prone;
            let Ok(p) = project_physical(&board, &ms, side as u8, side as u8, &[]) else { continue };
            if !p.is_up(&board, &ms, a) { continue; }
            states += 1;
            // The full club calculator still values what check_action cannot accept.
            let free = crate::bot::best_physical(&board, &ms, a).0;
            if free.kind == Kind::Club && found_club_tn(&board, &ms[a], &ms[b], free.physical_twist).is_none() {
                narrowed += 1;
            }
            let d = choose_physical_after(&board, &ms, &p, a)
                .unwrap_or_else(|e| panic!("{e}: {item:?} facing {facing} twist {twist}/{twisted} level {level} \
                    water {water} building {building} prone {prone} fired {fired}"));
            if d.kind == Kind::Club {
                clubs += 1;
            }
            // Where the full calculator picks a supported swing, the chooser does too.
            if free.kind == Kind::Club && found_club_tn(&board, &ms[a], &ms[b], free.physical_twist).is_some() {
                assert_eq!((d.kind, d.target_idx, d.physical_twist), (free.kind, free.target_idx, free.physical_twist));
            }
        }}}}}}}}
        }
    }
    println!("states {states}, unsupported swings avoided {narrowed}, clubs still swung {clubs}");
    assert!(narrowed > 0 && clubs > 0, "the grid must cover both sides of the limit");
}

#[test]
fn a_built_in_melee_weapon_is_swung() {
    rules();
    let (board, mut ms) = pair(0);
    ms[0].melee_weapon = [W::None, W::Hatchet, W::None];
    ms[0].facing = 0;
    ms[0].leg_upper_lower_hits[0] = 1; // a poor kick, and one arm for a punch
    ms[0].arm_fired_this_turn[0] = true;
    let p = project_physical(&board, &ms, 0, 0, &[]).unwrap();
    assert_eq!(choose_physical_after(&board, &ms, &p, 0).unwrap().kind, Kind::MeleeRight);
}

// Core p.77. The target's hex is `level` higher; Depth 1 water puts a 'Mech one level lower.
#[test]
fn the_levels_and_water_of_a_swing() {
    rules();
    for item in [W::TreeClub, W::Club] {
        for (level, from_water, to_water, prone, allowed) in [
            (0, 0, 0, false, true), (1, 0, 0, false, true), (-1, 0, 0, false, true), (2, 0, 0, false, false), (-2, 0, 0, false, false),
            (0, 0, 0, true, true), (1, 0, 0, true, true), (-1, 0, 0, true, false),
            (0, 1, 0, false, true), (0, 0, 1, false, true), (1, 1, 1, false, true), (0, 1, 1, true, false),
        ] {
            let (mut board, mut ms) = pair(0);
            ms[0].facing = 0;
            ms[0].melee_weapon = [W::None, W::None, item];
            ms[1].prone = prone;
            board.get_mut(ms[0].pos).water = from_water;
            board.get_mut(ms[1].pos).water = to_water;
            board.get_mut(ms[1].pos).elevation = level;
            assert_eq!(found_club_tn(&board, &ms[0], &ms[1], 0).is_some(), allowed,
                       "{item:?} level {level} water {from_water}/{to_water} prone {prone}");
        }
    }
}

/// Whether any of 400 swings hit a leg, and the head.
fn struck(level: i8) -> (bool, bool) {
    let (mut legs, mut head) = (false, false);
    for seed in 0..400 {
        let (mut board, mut ms) = pair(0);
        ms[0].facing = 0;
        ms[0].piloting = 0;
        ms[0].melee_weapon = [W::None, W::None, W::Club];
        board.get_mut(ms[1].pos).elevation = level;
        let before = ms[1].armor;
        let d = Phys { attacker_idx: 0, target_idx: 1, kind: Kind::Club, physical_twist: 0, table: crate::combat::PhysTable::Full, x6: Default::default() };
        let schedule = physical_turns(&board, &ms, 0, 1);
        let acts: Vec<Phys> = schedule.iter().map(|&t| if t == 0 { d } else { Phys { attacker_idx: 1, target_idx: 1, kind: Kind::None, physical_twist: 0, table: crate::combat::PhysTable::Full, x6: Default::default() } }).collect();
        resolve_physical_accepted(&mut board, &mut ms, 0, &acts, &mut Rng::new(seed)).unwrap();
        if ms[1].prone { continue; } // a fall adds hits of its own
        legs |= before[6] != ms[1].armor[6] || before[7] != ms[1].armor[7];
        head |= before[0] != ms[1].armor[0];
        assert_eq!(ms[0].melee_weapon[crate::mech::HELD], W::Club, "only a tree breaks");
    }
    (legs, head)
}

#[test]
fn a_club_uses_the_table_of_its_level() {
    rules();
    // Core p.77: upwards the Kick Location Table, downwards the Punch Location Table, else the Hit Location Table.
    assert_eq!(struck(1), (true, false));
    assert_eq!(struck(-1), (false, true));
    assert_eq!(struck(0), (true, true));
}

#[test]
fn a_twist_and_a_swing_are_one_turn() {
    rules();
    let (board, mut ms) = pair(0);
    ms[0].facing = 1; // the target is one hexside to the left of its front
    ms[0].pos = Coord::new(4, 7);
    ms[1].pos = ms[0].pos.neighbor(5);
    ms[0].melee_weapon = [W::None, W::None, W::TreeClub];
    let swing = |twist: i8| Phys { attacker_idx: 0, target_idx: 1, kind: Kind::Club, physical_twist: twist, table: crate::combat::PhysTable::Full, x6: Default::default() };
    let read = |d: Phys, postures: &[usize]| project_physical_with_postures(&board, &ms, 1, 0, &[d], postures).map(|_| ());
    assert_eq!(read(swing(0), &[]), Err("illegal physical declaration"));
    read(swing(-1), &[0]).unwrap();
    assert_eq!(read(swing(-1), &[]), Err("missing or spurious posture marker"));
}

#[test]
fn a_limb_is_picked_up_and_leaves_the_hex() {
    rules();
    let (mut board, mut ms) = pair(0);
    let ids = [10u32, 11];
    for m in &mut ms { m.moved_this_turn = true; }
    let phase = PublicPhase { session: 1, round: 1, observer: 1, loser: 0, used: [1, 0], dealt: None };
    let hold = [Shot::hold(0)];
    let read = |board: &Board, ms: &[Mech], source: Finder| {
        let h = PublicHistory { phase, actor_ids: &ids, shots: &hold, hex: &[], finders: &[source], standalone: &[] };
        let expected = bind_public(board, ms, h)?;
        let mut after = ms.to_vec();
        import_public(board, &mut after, &expected, h).map(|p| (p.into_prefix(), after))
    };
    let refused = "no such club in the hex";
    assert_eq!(read(&board, &ms, Finder::Limb(0)).err(), Some(refused));
    ms[1].limbs_left[2] = Some(ms[0].pos);
    let (prefix, after) = read(&board, &ms, Finder::Limb(0)).unwrap();
    assert_eq!((after[0].melee_weapon, after[1].limbs_left, prefix.club_finders()), ([W::None, W::None, W::Club], [None; 4], &[0][..]));
    // With a tree beside it the limb goes first.
    board.get_mut(ms[0].pos).woods = 1;
    assert_eq!(read(&board, &ms, Finder::Tree(0)).err(), Some(refused));
    read(&board, &ms, Finder::Limb(0)).unwrap();
    ms[1].limbs_left = [None; 4];
    read(&board, &ms, Finder::Tree(0)).unwrap();
    // A girder from rubble goes before the tree and after the limb.
    board.get_mut(ms[0].pos).rubble = true;
    assert_eq!(read(&board, &ms, Finder::Tree(0)).err(), Some(refused));
    let (_, after) = read(&board, &ms, Finder::Girder(0)).unwrap();
    assert_eq!(after[0].melee_weapon, [W::None, W::None, W::Club]);
    ms[1].limbs_left[0] = Some(ms[0].pos);
    assert_eq!(read(&board, &ms, Finder::Girder(0)).err(), Some(refused));
    ms[1].limbs_left = [None; 4];
    board.get_mut(ms[0].pos).rubble = false;
    // Also with the torso turned, after TAG in the phase before.
    let turned = [Shot { torso_twist: 1, ..Shot::hold(0) }];
    let h = PublicHistory { phase, actor_ids: &ids, shots: &turned, hex: &[], finders: &[Finder::Tree(0)], standalone: &[] };
    let expected = bind_public(&board, &ms, h).unwrap();
    let mut after = ms.clone();
    import_public(&board, &mut after, &expected, h).unwrap();
    assert_eq!(after[0].melee_weapon[crate::mech::HELD], W::TreeClub);
    // Taken without one hand, a club cannot be swung.
    ms[0].arm_has_hand[0] = false;
    let (_, after) = read(&board, &ms, Finder::Tree(0)).unwrap();
    assert_eq!((after[0].melee_weapon[crate::mech::HELD], found_club_tn(&board, &after[0], &after[1], 0)), (W::TreeClub, None));
    ms[0].melee_weapon = [W::None, W::None, W::Club];
    assert_eq!(read(&board, &ms, Finder::Tree(0)).err(), Some("the unit already has a club"));
}

#[test]
fn a_breached_arm_takes_no_club() {
    rules();
    let (mut b, ms) = pair(0);
    b.get_mut(ms[0].pos).woods = 1;
    assert_eq!(crate::equipment_rules::findable_club(&b, &ms[0]), Some(W::TreeClub));
    for (arm, loc) in [crate::mech::LOC_LA, crate::mech::LOC_RA].into_iter().enumerate() {
        let mut wet = ms[0];
        crate::combat::live_flood_hull(&mut wet, loc);
        assert!(!wet.shoulder_works(arm) && wet.shoulder_works(1 - arm) && !wet.arm_shoulder_hit[arm]);
        assert_eq!(crate::equipment_rules::findable_club(&b, &wet), None);
    }
}
