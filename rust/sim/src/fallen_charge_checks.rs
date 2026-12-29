// Tests of a charge whose attacker fell before the Physical Attack Phase (Core p.78): it stands and misses.
use super::*;
use crate::hex::Coord;
use crate::mech::{EngineType, MoveMode};

// Unit 0 charged unit 2 to its north and fell; unit 1 stands behind unit 2, unit 3 beside unit 1.
fn setup() -> (Board, Vec<Mech>) {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    let ms: Vec<Mech> = [(0, 6, 7, 0), (0, 6, 5, 3), (1, 6, 6, 0), (1, 7, 4, 4)].into_iter().enumerate().map(|(i, (team, x, y, facing))| {
        let mut m = Mech::new_empty(i as u8, team, 0, "Test", 55, 1000, false,
            EngineType::Standard, false, 5, 0, 10, [12; 11], [true; 2], [true; 2]);
        m.pos = Coord::new(x, y);
        m.facing = facing;
        m.moved_this_turn = true;
        m.move_mode = MoveMode::Run;
        m
    }).collect();
    (Board::new_flat(16, 16), ms)
}

fn order(ms: &mut [Mech], fell: bool) {
    crate::charge_dfa::live_charge_order(ms, 0, 2, false, 6);
    let o = ms[0].charge.as_mut().unwrap();
    o.seq = 1;
    o.forced_miss = fell;
    ms[0].prone = fell;
}

#[test]
fn a_fallen_chargers_charge_is_accepted_and_its_target_cannot_be_pushed() {
    let (board, mut ms) = setup();
    let push = |ms: &[Mech]| {
        let p = project_physical(&board, ms, 0, 0, &[]).unwrap();
        (push_to_hit_after(&board, ms, &p, 1, 2).is_some(), p.pool(&board, ms))
    };
    assert_eq!(push(&ms), (true, vec![0, 1]));
    order(&mut ms, true);
    ms[0].facing = 2; // the fall turned it
    assert_eq!(push(&ms), (false, vec![1]));
    // Its target may still attack; the view that the bots plan with keeps the charge.
    assert!(physical_turn_eligible(&board, &ms, 2));
    let view = attack_view(&ms).unwrap();
    check_settled_cd(&board, &view).unwrap();
    choose_physical_after(&board, &ms, &project_physical(&board, &ms, 0, 0, &[]).unwrap(), 1).unwrap();
}

// Core pp.76, 78-80. Run the actual ranged checks and settlement. A failed
// gyro makes the charger fall, or forces an airborne attacker to miss.
#[test]
fn ranged_settlement_keeps_the_target_of_an_automatic_miss() {
    for (dfa, unconscious) in [(false, false), (false, true), (true, false)] {
        let (board, mut ms) = setup();
        crate::charge_dfa::live_charge_order(&mut ms, 0, 2, dfa, 6);
        ms[0].charge.as_mut().unwrap().seq = 1;
        if dfa { ms[0].move_mode = MoveMode::Jump; }
        ms[0].add_weapon(crate::mech::WeaponType::MediumLaser, crate::mech::LOC_CT, false).unwrap();
        if unconscious { ms[0].pilot_unconscious = true; } else { ms[0].gyro_hits = 2; }
        combat::resolve_weapon_phase(&mut board.clone(), &mut ms, &[], &mut Rng::new(5));
        assert!(ms[0].alive && ms[0].prone == (!dfa && !unconscious));
        let p = project_physical(&board, &ms, 0, 0, &[]).unwrap();
        assert_eq!(push_to_hit_after(&board, &ms, &p, 1, 2), None, "dfa={dfa}, unconscious={unconscious}");
        let push = Phys { attacker_idx: 1, target_idx: 2, kind: Kind::Push, physical_twist: 0,
            table: combat::PhysTable::Full, x6: Default::default() };
        assert_eq!(check_action(&board, &ms, &[], push, false), Err("illegal physical declaration"));
        let o = ms[0].charge.unwrap();
        assert!(o.forced_miss && !o.cancelled && !o.resolved);
        assert_eq!(public_cd(&board, &ms).unwrap().len(), 1);
        assert!(!physical_turn_eligible(&board, &ms, 0) && physical_turn_eligible(&board, &ms, 2));
        let view = attack_view(&ms).unwrap();
        assert!(!allows_push(&view, 1, 2));
        if !dfa {
            // Even the direct resolver must not apply an illegal push.
            let mut direct = ms.clone();
            let mut die = (0..).map(Rng::new).find(|r| r.clone().roll_2d6() == 12).unwrap();
            combat::resolve_physical_phase(&mut board.clone(), &mut direct, &[push], &mut die);
            assert_eq!(direct[2].pos, ms[2].pos);
            let before = ms[2].armor;
            let mut rng = (0..).map(Rng::new).find(|r| r.clone().roll_2d6() == 12).unwrap();
            let mut expected = rng;
            if !unconscious { expected.roll_2d6(); }
            combat::resolve_physical_committed(&mut board.clone(), &mut ms, &[], &mut rng);
            assert_eq!((ms[2].pos, ms[2].armor), (Coord::new(6, 6), before));
            assert_eq!(rng.next_u64(), expected.next_u64(), "preparation dice");
            assert!(ms[0].charge.unwrap().resolved && allows_push(&ms, 1, 2));
        }
    }
}

// Core p.78, ruling of 28 December 2026: the charge at a moved target stands and misses, also when the charger is down.
#[test]
fn a_moved_target_stays_the_target_even_if_the_charger_fell() {
    let (board, mut ms) = setup();
    order(&mut ms, false);
    ms[0].prone = true;
    ms[2].pos = Coord::new(5, 6);
    ms[1].pos = Coord::new(5, 5);
    combat::resolve_weapon_phase(&mut board.clone(), &mut ms, &[], &mut Rng::new(5));
    let o = ms[0].charge.unwrap();
    assert!(!o.cancelled && o.forced_miss);
    assert!(crate::charge_dfa::targeted(&ms, 2));
    let p = project_physical(&board, &ms, 0, 0, &[]).unwrap();
    assert!(push_to_hit_after(&board, &ms, &p, 1, 2).is_none());
    assert_eq!(public_cd(&board, &ms).unwrap().len(), 1);
}

// Core pp.79-80, 114, ruling of 28 December 2026: a death from above whose target was moved fails. It comes down in the hex it aimed
// at with the two-level fall of a miss; whoever is there now suffers a domino effect; the target stays where it is.
#[test]
fn a_death_from_above_at_a_moved_target_falls_into_the_empty_hex() {
    for occupied in [false, true] {
        for seed in 0..40 {
            let (mut board, mut ms) = setup();
            crate::charge_dfa::live_charge_order(&mut ms, 0, 2, true, 3);
            ms[0].charge.as_mut().unwrap().seq = 1;
            ms[0].move_mode = MoveMode::Jump;
            ms[2].pos = Coord::new(5, 7);
            ms[3].pos = if occupied { Coord::new(6, 6) } else { Coord::new(12, 12) };
            ms[1].pos = Coord::new(12, 2);
            combat::resolve_weapon_phase(&mut board, &mut ms, &[], &mut Rng::new(seed));
            assert!(ms[0].pos == Coord::new(6, 7) && crate::charge_dfa::airborne(&ms[0]), "it waits in the air");
            check_settled_cd(&board, &ms).unwrap();
            let view = attack_view(&ms).unwrap();
            assert!(crate::charge_dfa::live_attack(&board, &view, 0).is_some());
            assert!(!physical_turn_eligible(&board, &ms, 0), "no other physical attack");
            let whole = |m: &Mech| (m.total_armor() + m.total_internal()) as i32;
            let (own, target) = (whole(&ms[0]), whole(&ms[2]));
            combat::resolve_physical_committed(&mut board, &mut ms, &[], &mut Rng::new(seed));
            assert_eq!((ms[0].pos, ms[0].prone, ms[2].pos), (Coord::new(6, 6), true, Coord::new(5, 7)));
            assert_eq!((own - whole(&ms[0]), target - whole(&ms[2])), (3 * i32::from(ms[0].fall_damage()), 0), "a fall of two levels");
            assert_eq!(ms[3].pos != Coord::new(6, 6), true);
        }
    }
}

// Core p.117: one Consciousness Roll a phase, for all its hits. A MechWarrior hurt by the shots and again on the landing of a death
// from above whose target is gone rolls once, at the end (ruling of 28 December 2026).
#[test]
fn a_landing_without_a_target_shares_the_one_consciousness_roll_of_the_phase() {
    let (board, base) = setup();
    let mut both = 0;
    for seed in 0..300 {
        let (mut board, mut ms) = (board.clone(), base.clone());
        (ms[0].piloting, ms[0].gyro_hits, ms[0].move_mode) = (7, 1, MoveMode::Jump);
        crate::charge_dfa::live_charge_order(&mut ms, 0, 2, true, 3);
        ms[0].charge.as_mut().unwrap().seq = 1;
        ms[2].alive = false;
        (ms[0].pilot_hits, ms[0].pending_con_roll) = (1, true); // hit in the head in this phase
        crate::move_rules::roll_log_start();
        combat::resolve_weapon_phase(&mut board, &mut ms, &[], &mut Rng::new(seed));
        let rolls: Vec<_> = crate::move_rules::roll_log_take().into_iter().filter(|r| r.0 == b'C' && r.1 == 0).map(|r| r.2).collect();
        assert_eq!(rolls, [i32::from(combat::consciousness_tn(ms[0].pilot_hits))], "seed {seed}");
        both += u32::from(ms[0].pilot_hits > 1);
    }
    assert!(both > 20, "the case was not met: {both}");
}

#[test]
fn only_an_attacker_that_is_down_misses() {
    let (board, mut ms) = setup();
    order(&mut ms, true);
    ms[0].prone = false;
    assert_eq!(check_cd_state(&board, &ms), Err("invalid displacement order"));
    order(&mut ms, false);
    ms[0].prone = true;
    assert_eq!(check_settled_cd(&board, &ms), Err("unsettled movement displacement"));
    // The target of a charge that was not cancelled still has to stand.
    order(&mut ms, false);
    ms[2].prone = true;
    assert_eq!(check_settled_cd(&board, &ms), Err("unsettled movement displacement"));
}

// A friend fell in the hex of a unit that had declared a charge, and the domino effect (Core p.114) moved the charger. Every later
// view of the round was refused: "a charge or DFA no longer matches the movement". The charge is cancelled before the Physical
// Attack Phase; until then the unit is a charger: it does not fire.
#[test]
fn a_charge_whose_attacker_or_target_was_displaced_is_carried_to_its_cancellation() {
    for mover in [0, 2] {
        let (mut moved, mut stood) = (0, 0);
        for seed in 0..60 {
            let (mut board, mut ms) = setup();
            order(&mut ms, false);
            ms[mover].piloting = 7;
            check_settled_cd(&board, &ms).unwrap();
            crate::displace::domino(&mut board, &mut ms, 1, mover, 2, true, &mut Rng::new(seed));
            assert_ne!(ms[mover].pos, Coord::new(6, if mover == 0 { 7 } else { 6 }));
            check_cd_state(&board, &ms).unwrap();
            movement_view(&ms).unwrap();
            let seen = fire_view(&ms).unwrap();
            assert!(seen[0].charge.is_some() && !alternating_turns::fire_pool(&seen, 0, &[]).contains(&0));
            // A charge at a moved target stands, and misses (ruling of 28 December 2026); at one that fell it is cancelled (Core p.78).
            let stands = mover == 2 && !ms[2].prone;
            assert_eq!(check_settled_cd(&board, &ms).is_ok(), stands);
            combat::resolve_weapon_phase(&mut board, &mut ms, &[], &mut Rng::new(seed));
            assert_eq!(ms[0].charge.unwrap().cancelled, !stands);
            assert_eq!(physical_turn_eligible(&board, &ms, 0) && stands, false);
            check_settled_cd(&board, &ms).unwrap();
            let before = (ms[0].pos, ms[2].pos);
            let done = physical_continuation(&mut board, &mut ms, 0, &mut Rng::new(seed)).unwrap();
            assert!(done.iter().all(|d| d.kind != combat::PhysicalKind::Charge));
            assert!(!stands || ms[0].pos == before.0 && ms[0].charge.unwrap().resolved, "the charger stays");
            if !done.iter().any(|d| d.kind == combat::PhysicalKind::Push) { assert_eq!((ms[0].pos, ms[2].pos), before); }
            if ms[mover].prone { moved += 1 } else { stood += 1 }
        }
        assert!(moved > 0 && stood > 0, "{moved} fell, {stood} stood");
    }
    // A charger still in its hex that no longer faces its target is an error, as before.
    let (board, mut ms) = setup();
    order(&mut ms, false);
    ms[0].facing = 2;
    assert_eq!(check_cd_state(&board, &ms), Err("a charge or DFA no longer matches the movement"));
}

#[test]
fn a_modelled_phase_after_a_fallen_charge_resolves_without_it() {
    let (mut board, mut ms) = setup();
    order(&mut ms, true);
    let before = ms[2].armor;
    let done = physical_continuation(&mut board, &mut ms, 0, &mut Rng::new(5)).unwrap();
    assert!(done.iter().all(|d| d.attacker_idx != 0));
    assert_eq!((ms[0].pos, before[1] >= ms[2].armor[1]), (Coord::new(6, 7), true));
}

#[test]
fn an_attacker_in_the_air_is_seen_at_its_height() {
    // Core p.79: the higher of both hexes, plus the target's height, plus its own.
    let (mut board, mut ms) = setup();
    ms[0].pos = Coord::new(6, 7);
    ms[3].pos = Coord::new(6, 13);
    let hill = Coord::new(6, 10);
    let seen = |board: &Board, ms: &[Mech]| crate::los::combat_los(board, &ms[3], &ms[0]);
    let mut dfa = ms.clone();
    crate::charge_dfa::live_charge_order(&mut dfa, 0, 2, true, 1);
    for (level, target_level, prone, ground, air) in [(1, 0, false, true, true), (2, 0, false, false, true), (3, 0, false, false, true),
                                                      (4, 0, false, false, false), (3, 0, true, false, false), (4, 1, false, false, true)] {
        board.get_mut(hill).elevation = level;
        board.get_mut(ms[2].pos).elevation = target_level;
        dfa[0].charge.as_mut().unwrap().target_prone = prone;
        assert_eq!((seen(&board, &ms).has_los, seen(&board, &dfa).has_los), (ground, air), "hill {level}, target on {target_level}, prone {prone}");
    }
    // Woods and water of the hex below do not cover it.
    board.get_mut(hill).elevation = 0;
    for (woods, water, modifier) in [(1, 0, 1), (0, 1, 1)] {
        board.get_mut(ms[0].pos).woods = woods;
        board.get_mut(ms[0].pos).water = water;
        assert_eq!((seen(&board, &ms).modifier, seen(&board, &dfa).modifier), (modifier, 0));
    }
}

#[test]
fn a_pilot_hurt_on_a_cancelled_dfas_landing_rolls_before_the_physical_phase() {
    let (mut board, base) = setup();
    let mut hurt = 0;
    for seed in 0..200 {
        let mut ms = base.clone();
        ms[0].pos = Coord::new(6, 7);
        ms[0].piloting = 7;
        ms[0].gyro_hits = 1;
        ms[0].move_mode = MoveMode::Jump;
        crate::charge_dfa::live_charge_order(&mut ms, 0, 2, true, 3);
        ms[0].charge.as_mut().unwrap().seq = 1;
        ms[2].alive = false; // destroyed before the Physical Attack Phase (Core p.80)
        combat::resolve_weapon_phase(&mut board, &mut ms, &[], &mut Rng::new(seed));
        assert_eq!(ms[0].pos, Coord::new(6, 6));
        hurt += usize::from(ms[0].pilot_hits > 0);
        check_boundary(&ms).unwrap();
    }
    assert!(hurt > 0, "no landing hurt the pilot");
}

/// The order of a charger or DFA attacker that was destroyed ends with its round. It stood in the list for good, and a later one declared as the
/// same unit in the order of movement was refused.
#[test]
fn a_destroyed_chargers_order_ends_with_the_round() {
    for dfa in [false, true] {
        let (board, mut ms) = setup();
        crate::charge_dfa::live_charge_order(&mut ms, 0, 2, dfa, 6);
        ms[0].charge.as_mut().unwrap().seq = 2;
        if dfa { ms[0].move_mode = MoveMode::Jump; }
        ms[0].alive = false;
        check_cd_state(&board, &ms).unwrap();
        combat::resolve_end_phase(&board, &mut ms, &mut Rng::new(1));
        combat::begin_round(&mut ms);
        assert!(ms.iter().all(|m| m.charge.is_none()));
        // The next round: another unit's charge gets the same place.
        for m in &mut ms[1..] { (m.moved_this_turn, m.move_mode) = (true, MoveMode::Run); }
        (ms[1].pos, ms[1].facing) = (Coord::new(6, 7), 0);
        crate::charge_dfa::live_charge_order(&mut ms, 1, 2, false, 5);
        ms[1].charge.as_mut().unwrap().seq = 2;
        check_cd_state(&board, &ms).unwrap();
    }
}

// A unit destroyed while it charged kept its order on the wreck. In a later round another unit's order got the same place in the
// Movement Phase, and every view of the state was refused ("duplicate movement sequence").
#[test]
fn the_order_of_a_destroyed_charger_ends_with_the_round() {
    let (board, mut ms) = setup();
    order(&mut ms, false);
    ms[0].alive = false; // destroyed in the Ranged Attack Phase, before its charge
    combat::resolve_end_phase(&board, &mut ms, &mut Rng::new(1));
    combat::begin_round(&mut ms);
    assert!(ms.iter().all(|m| m.charge.is_none()), "an order outlived its round");
    // The next round: unit 1 moves, then unit 3 charges it, first of the units that still live.
    (ms[1].moved_this_turn, ms[1].move_mode) = (true, MoveMode::Walk);
    (ms[3].moved_this_turn, ms[3].move_mode, ms[3].pos, ms[3].facing) = (true, MoveMode::Run, Coord::new(6, 4), 3);
    crate::charge_dfa::live_charge_order(&mut ms, 3, 1, false, 6);
    ms[3].charge.as_mut().unwrap().seq = 1;
    check_cd_state(&board, &ms).unwrap();
    movement_view(&ms).unwrap();
}

// Round 4 of league game s15 (0.1.2, 23 Dec 2026), as the bot was asked. The Legionnaire's charge was cancelled: its target was
// destroyed in the Ranged Attack Phase (Core p.78), so it "can declare a different physical attack": a punch after a torso twist
// reaches the Men Shen behind it. Its side has two turns. MegaMek 0.1.2 gave it none (Core patch 0183), and Queen refused the
// turn of the Fire Moth beside it: "changed or inactive physical pool". TREE_CLUB_MTF names a file two folders below mekfiles/meks.
#[test]
fn a_mek_whose_charge_was_cancelled_takes_a_physical_turn() {
    setup();
    let meks = std::path::PathBuf::from(std::env::var("TREE_CLUB_MTF").expect("TREE_CLUB_MTF"));
    let meks = meks.parent().unwrap().parent().unwrap();
    let ms: Vec<Mech> = [("3145/NTNU RS/Legionnaire LGN-2K.mtf", 0, 10, 8, 1), ("3050U/Dasher (Fire Moth) B.mtf", 0, 8, 8, 2),
        ("3060u/Men Shen MS1-OC.mtf", 1, 9, 8, 2)].into_iter().enumerate().map(|(i, (file, team, x, y, facing))| {
        let mut m = crate::mtf::parse_mtf_file(&meks.join(file), i as u8 + 1, team).unwrap();
        (m.pos, m.facing, m.moved_this_turn, m.move_mode) = (Coord::new(x, y), facing, true, MoveMode::Run);
        m
    }).collect();
    let board = Board::new_flat(16, 17);
    assert_eq!(ms[0].pos.neighbor((ms[0].facing + 3) % 6), ms[2].pos, "the Men Shen stands behind the Legionnaire");
    assert_eq!(physical_pool(&board, &ms, 0, &[]), vec![0, 1]);
    assert_eq!(physical_turns(&board, &ms, 1, 0), vec![1, 0, 0], "MegaMek's turns were 1, 0");
}

// The same wreck with another message: the MechWarrior of a charging unit was knocked out, so its charge missed (Core p.78),
// and was killed later in the round. The End Phase takes the mark "unconscious" off a dead MechWarrior, and the order left
// on the wreck was then one that missed without cause: "invalid displacement order".
#[test]
fn the_order_of_a_charger_whose_mechwarrior_died_ends_with_the_round() {
    let (board, mut ms) = setup();
    order(&mut ms, true);
    (ms[0].prone, ms[0].pilot_unconscious) = (false, true);
    check_cd_state(&board, &ms).unwrap();
    (ms[0].pilot_hits, ms[0].alive) = (6, false);
    combat::resolve_end_phase(&board, &mut ms, &mut Rng::new(1));
    combat::begin_round(&mut ms);
    movement_view(&ms).unwrap();
}

// A game of 28 Dec 2026 on MegaMek's server: an enemy declared both punches and the right one needed 13. The declaration was refused,
// and with it the bot's own turn.
#[test]
fn an_enemys_second_punch_may_need_more_than_twelve() {
    let (board, mut ms) = setup();
    let both = |i, t| Phys { attacker_idx: i, target_idx: t, kind: Kind::PunchBoth, physical_twist: 0,
        table: combat::PhysTable::Full, x6: Default::default() };
    for i in [1, 2] {
        ms[i].arm_has_hand[1] = false;
        ms[i].piloting = 11;
    }
    let tn = |ms: &[Mech], a: usize, b: usize, arm| combat::punch_to_hit_with_twist(&board, &ms[a], &ms[b], arm, 0);
    for (a, b) in [(1, 2), (2, 1)] {
        assert_eq!((tn(&ms, a, b, 0), tn(&ms, a, b, 1)), (Some(12), None));
    }
    let p = import_physical(&board, &ms, 0, 1, [0, 1], &[both(2, 1)]).unwrap();
    choose_physical_after(&board, &ms, &p, 1).unwrap();
    // The bot's own order is held to what can hit, and an enemy's to what the arms can reach.
    assert_eq!(import_physical(&board, &ms, 0, 0, [1, 0], &[both(1, 2)]).err(), Some("illegal physical declaration"));
    ms[2].facing = 3;
    assert!(import_physical(&board, &ms, 0, 1, [0, 1], &[both(2, 1)]).is_err());
}
