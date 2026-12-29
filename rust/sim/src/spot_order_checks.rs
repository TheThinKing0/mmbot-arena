// Tests of units that spot by an order of their own (Core pp.62, 70), and of shots that need more than 12.
use super::*;
use crate::hex::Coord;
use crate::mech::{EngineType, WeaponType, LOC_LT, LOC_RT};

const IDS: [u32; 4] = [11, 12, 21, 22];

// Unit 0 has two LRMs behind a ridge; unit 1 beyond it sees enemies 2 and 3 and has a machine gun and a laser.
fn setup() -> (Board, Vec<Mech>) {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    let mut board = Board::new_flat(16, 16);
    for x in 0..16 {
        board.get_mut(Coord::new(x, 7)).elevation = 4;
    }
    let mut ms: Vec<Mech> = [(0, 8, 12), (0, 8, 5), (1, 8, 2), (1, 7, 2)].into_iter().enumerate().map(|(i, (team, x, y))| {
        let mut m = Mech::new_empty(i as u8, team, 0, "Test", 55, 1000, false,
            EngineType::Standard, false, 5, 0, 10, [12; 11], [true; 2], [true; 2]);
        m.pos = Coord::new(x, y);
        m.moved_this_turn = true;
        m
    }).collect();
    for loc in [LOC_LT, LOC_RT] {
        ms[0].add_weapon(WeaponType::LRM10, loc, false).unwrap();
    }
    ms[0].add_ammo(WeaponType::LRM10, LOC_LT, 2);
    ms[1].add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap();
    (board, ms)
}

fn shot(actor: usize, target: usize, mask: u32, spotter: Option<usize>) -> Shot {
    let mut d = Shot { target_idx: target, weapon_mask: mask, ..Shot::hold(actor) };
    spotter_plan::set_named(&mut d, spotter);
    d
}

/// Team 0 has declared `shots`; it is team 1's turn after `used` turns, team 0 losing the initiative.
fn import(shots: &[Shot], standalone: &[crate::target6::SpotOrder], observer: u8, used: [usize; 2]) -> Result<Prefix, &'static str> {
    let (board, mut ms) = setup();
    let phase = PublicPhase { session: 1, round: 1, observer, loser: 0, used, dealt: None };
    let h = PublicHistory { phase, actor_ids: &IDS, shots, hex: &[], finders: &[], standalone };
    let expected = bind_public(&board, &ms, h)?;
    import_public(&board, &mut ms, &expected, h).map(Imported::into_prefix)
}

#[test]
fn an_order_marks_the_spotter_and_serves_its_own_target_only() {
    let (board, ms) = setup();
    let plan = |decls: &[Shot], orders: &[crate::target6::SpotOrder]| spotter_plan::plan_with_hex(&board, &ms, decls, &[], orders);
    // Without a volley the unit still spots, so its own attacks take +1.
    let p = plan(&[], &[(1, crate::target6::Target::Unit(2))]);
    assert_eq!((p.spots[1], p.pairs.len()), (Some(crate::target6::Target::Unit(2)), 0));
    let tn = |p: &combat::SpotPlan| combat::weapon_to_hit_planned(&board, &ms, 1, 2, 0, 0, false, p).unwrap().0;
    assert_eq!(tn(&p), tn(&plan(&[], &[])) + 1);
    // A spotter that does not attack adds no +1 to the volley.
    let spotted = plan(&[shot(0, 2, 3, Some(1))], &[(1, crate::target6::Target::Unit(2))]).indirect_mod(0, 2);
    let attacking = plan(&[shot(1, 2, 1, None), shot(0, 2, 3, Some(1))], &[]).indirect_mod(0, 2);
    assert_eq!(spotted.unwrap() + 1, attacking.unwrap());
    assert_eq!(plan(&[shot(0, 3, 3, Some(1))], &[(1, crate::target6::Target::Unit(2))]).indirect_mod(0, 3), None);
}

#[test]
fn a_proposal_uses_the_standing_spotter_or_holds() {
    let (board, ms) = setup();
    for (target, fires) in [(2, true), (3, false)] {
        let _guard = alternating_turns::scoped(&[Shot::hold(1)], &[], &[], &[(1, crate::target6::Target::Unit(2))]);
        let mut side = [Shot::hold(1), shot(0, target, 3, None)];
        spotter_plan::assign_fixed(&board, &ms, &mut side, 1);
        assert_eq!(side[1].weapon_mask, if fires { 3 } else { 0 });
        assert_eq!(spotter_plan::named(&side[1]), fires.then_some(1));
    }
}

#[test]
fn a_spot_only_turn_is_part_of_the_history() {
    let order = [(1, crate::target6::Target::Unit(2))];
    let hold = Shot::hold(1);
    let p = import(&[hold], &order, 1, [1, 0]).unwrap();
    assert_eq!((p.standalone_spotters(), p.declared()), (&order[..], &[hold][..]));
    // Its own side sees it too, and it may twist.
    import(&[hold], &order, 0, [1, 1]).unwrap();
    import(&[Shot { torso_twist: 1, ..hold }], &order, 1, [1, 0]).unwrap();
    // A later indirect volley at the spotted target is legal, at another one not.
    let both = |t| import(&[hold, Shot::hold(2), shot(0, t, 3, Some(1))], &order, 1, [2, 1]);
    both(2).unwrap();
    assert_eq!(both(3).unwrap_err(), "invalid or conflicting named spotter");
    // An order for something that is not a unit binds the spotter as well.
    import(&[hold], &[(1, spotter_plan::NO_UNIT)], 1, [1, 0]).unwrap();
    let hex = [(1, spotter_plan::NO_UNIT)];
    assert!(import(&[hold, Shot::hold(2), shot(0, 2, 3, Some(1))], &hex, 1, [2, 1]).is_err());
}

#[test]
fn a_named_spotter_may_only_repeat_its_target() {
    let shots = [shot(0, 2, 3, Some(1)), Shot::hold(2), Shot::hold(1)];
    import(&shots, &[(1, crate::target6::Target::Unit(2))], 1, [2, 1]).unwrap();
    assert_eq!(import(&shots, &[(1, crate::target6::Target::Unit(3))], 1, [2, 1]).unwrap_err(), "spotter already has another target");
}

#[test]
fn a_spot_order_after_a_direct_volley_is_not_that_volleys_spotter() {
    let (board, mut ms) = setup();
    ms[0].pos = Coord::new(7, 5); // in sight of unit 2
    let phase = PublicPhase { session: 1, round: 1, observer: 1, loser: 0, used: [2, 1], dealt: None };
    let read = |named: Option<usize>, standalone: &[crate::target6::SpotOrder]| {
        let shots = [shot(0, 2, 3, named), Shot::hold(2), Shot::hold(1)];
        let h = PublicHistory { phase, actor_ids: &IDS, shots: &shots, hex: &[], finders: &[], standalone };
        let expected = bind_public(&board, &ms, h)?;
        import_public(&board, &mut ms.clone(), &expected, h).map(Imported::into_prefix)
    };
    assert_eq!(read(Some(1), &[(1, crate::target6::Target::Unit(2))]).unwrap_err(), "invalid or conflicting named spotter");
    read(None, &[(1, crate::target6::Target::Unit(2))]).unwrap();
}

#[test]
fn a_modelled_phase_resolves_after_a_spot_only_turn() {
    let (mut board, mut ms) = setup();
    let prefix = import(&[Shot::hold(1)], &[(1, crate::target6::Target::Unit(2))], 1, [1, 0]).unwrap();
    let rest = [Shot::hold(2), shot(0, 2, 3, None), Shot::hold(3)];
    let done = resolve_first_phase(&mut board, &mut ms, &prefix, &rest,
        [equipment_rules::BinPolicy::Drain; 2], &mut Rng::new(5));
    assert_eq!((done.shots[2].weapon_mask, spotter_plan::named(&done.shots[2])), (3, Some(1)));
    assert!(ms[0].weapon_heat_this_turn == 8 && alternating_turns::spot_orders().is_empty());
}

/// Unit 1's laser at unit 2 and the gunnery that makes it need `tn` without the +1 for spotting.
fn needing(tn: i32) -> (Board, Vec<Mech>) {
    let (board, mut ms) = setup();
    let now = combat::weapon_to_hit(&board, &ms[1], &ms[2], 0, 0, false).unwrap().0;
    ms[1].gunnery = (i32::from(ms[1].gunnery) + tn - now) as _;
    assert_eq!(combat::weapon_to_hit(&board, &ms[1], &ms[2], 0, 0, false).unwrap().0, tn);
    (board, ms)
}

fn published(board: &Board, ms: &mut [Mech], d: Shot, orders: &[crate::target6::SpotOrder]) -> Shot {
    let _guard = alternating_turns::scoped(&[Shot::hold(0), Shot::hold(2)], &[], &[], orders);
    publish(board, ms, d, &[d], equipment_rules::BinPolicy::Drain)
}

#[test]
fn a_spotter_withdraws_the_shots_that_its_spotting_makes_impossible() {
    for (tn, orders, fires) in [(12, &[][..], true), (12, &[(1, crate::target6::Target::Unit(2))][..], false), (11, &[(1, crate::target6::Target::Unit(2))][..], true)] {
        let (board, mut ms) = needing(tn);
        let d = published(&board, &mut ms, shot(1, 2, 1, None), orders);
        assert_eq!(d, if fires { shot(1, 2, 1, None) } else { Shot::hold(1) }, "{tn} {orders:?}");
    }
    // Only the impossible shot goes: a small laser two hexes nearer to its limit.
    let (board, mut ms) = needing(11);
    ms[1].add_weapon(WeaponType::SmallLaser, LOC_LT, false).unwrap();
    let far = combat::weapon_to_hit(&board, &ms[1], &ms[2], 1, 0, false).map(|x| x.0);
    let d = published(&board, &mut ms, shot(1, 2, 3, None), &[(1, crate::target6::Target::Unit(2))]);
    assert_eq!((far.is_none_or(|n| n == 12), d), (true, shot(1, 2, 1, None)), "{far:?}");
}

#[test]
fn an_accepted_shot_above_twelve_is_a_miss() {
    let (board, mut ms) = needing(12);
    let phase = PublicPhase { session: 1, round: 1, observer: 1, loser: 0, used: [1, 0], dealt: None };
    let shots = [shot(1, 2, 1, None)];
    let mut read = |gunnery: u8| {
        ms[1].gunnery = gunnery;
        let h = PublicHistory { phase, actor_ids: &IDS, shots: &shots, hex: &[], finders: &[], standalone: &[(1, crate::target6::Target::Unit(3))] };
        let expected = bind_public(&board, &ms, h)?;
        import_public(&board, &mut ms.clone(), &expected, h).map(Imported::into_prefix)
    };
    let limit = needing(12).1[1].gunnery;
    // 13 for its spotting alone, 14 with one more.
    for g in [limit, limit + 1] {
        let p = read(g).unwrap();
        assert_eq!((p.declared()[0].weapon_mask, p.standalone_spotters()), (1, &[(1, crate::target6::Target::Unit(3))][..]));
    }
    // It costs heat and does nothing.
    let prefix = read(limit).unwrap();
    let (mut board, mut ms) = needing(12);
    let before = ms[2].armor;
    let rest = [Shot::hold(2), Shot::hold(0), Shot::hold(3)];
    let _ = resolve_first_phase(&mut board, &mut ms, &prefix, &rest, [equipment_rules::BinPolicy::Drain; 2], &mut Rng::new(5));
    assert_eq!((ms[2].armor, ms[1].weapon_heat_this_turn), (before, 3));
    // Out of the laser's range it is still no shot.
    let (board, mut ms) = needing(12);
    ms[2].pos = Coord::new(8, 15);
    let h = PublicHistory { phase, actor_ids: &IDS, shots: &shots, hex: &[], finders: &[], standalone: &[] };
    let expected = bind_public(&board, &ms, h).unwrap();
    assert_eq!(import_public(&board, &mut ms, &expected, h).err(), Some("illegal target at declaration"));
}

#[test]
fn a_unit_may_spot_and_fire_in_one_turn() {
    // It fires at unit 3 and spots unit 2: its own shot takes +1, and so does the volley that uses it.
    let order = [(1, crate::target6::Target::Unit(2))];
    let shots = [shot(1, 3, 1, None), Shot::hold(2), shot(0, 2, 3, Some(1))];
    let p = import(&shots, &order, 1, [2, 1]).unwrap();
    assert_eq!((p.declared()[0].weapon_mask, p.standalone_spotters()), (1, &order[..]));
    let (board, ms) = setup();
    let with = |orders: &[crate::target6::SpotOrder]| spotter_plan::plan_with_hex(&board, &ms, &shots[..1], &[], orders);
    let tn = |p: &combat::SpotPlan| combat::weapon_to_hit_planned(&board, &ms, 1, 3, 0, 0, false, p).unwrap().0;
    assert_eq!(tn(&with(&order)), tn(&with(&[])) + 1);
    // Not for a volley at another target.
    assert!(import(&[shot(1, 3, 1, None), Shot::hold(2), shot(0, 3, 3, Some(1))], &order, 1, [2, 1]).is_err());
}

#[test]
fn of_two_targets_the_one_in_the_forward_arc_is_primary() {
    // Unit 1 faces unit 2; unit 3 is moved to its side arc and named first.
    let (board, mut ms) = needing(12);
    ms[3].pos = Coord::new(10, 6);
    ms[1].weapons[0].loc = crate::mech::LOC_RA as _;
    ms[1].add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap();
    let d = Shot { target_idx: 3, weapon_mask: 1, secondary_target_idx: Some(2), secondary_weapon_mask: 2, ..Shot::hold(1) };
    assert!(second_is_primary(&ms[1], &ms, &d));
    let near = combat::weapon_to_hit(&board, &ms[1], &ms[3], 0, 0, false).unwrap().0;
    let d = published(&board, &mut ms, d, &[]);
    // The side target pays the +1.
    assert_eq!(d.weapon_mask | d.secondary_weapon_mask, if near + 1 > 12 { 2 } else { 3 });
}

// Core p.64: "If any declared targets are in the attacker's forward arc ..., one of these must be the primary target." Another
// player's unit burns a wood in front of it and fires at a unit beside it. The bots refused every later turn of that phase:
// "unsupported hex-primary ordering".
#[test]
fn a_hex_in_the_forward_arc_is_primary_before_a_unit_beside_it() {
    let (mut board, mut ms) = needing(11);
    let wood = Coord::new(8, 3);
    board.get_mut(wood).woods = 1;
    ms[3].pos = Coord::new(10, 6); // unit 1 stands on (8, 5) and faces north
    ms[1].weapons[0].loc = crate::mech::LOC_RA as _;
    ms[1].add_weapon(WeaponType::Flamer, LOC_RT, false).unwrap();
    let alone = combat::weapon_to_hit(&board, &ms[1], &ms[3], 0, 0, false).unwrap().0;
    ms[1].gunnery = (i32::from(ms[1].gunnery) + 9 - alone) as _;
    let d = shot(1, 3, 1, None);
    let hex = |secondary| [fire_smoke::HexAttack { attacker: 1, w_idx: 1, hex: wood, secondary, twist: 0, x6: Default::default() }];
    let phase = PublicPhase { session: 1, round: 1, observer: 1, loser: 0, used: [1, 0], dealt: None };
    let read = |ms: &[Mech], secondary| {
        let (shots, hex) = ([d], hex(secondary));
        let h = PublicHistory { phase, actor_ids: &IDS, shots: &shots, hex: &hex, finders: &[], standalone: &[] };
        let expected = bind_public(&board, ms, h)?;
        import_public(&board, &mut ms.to_vec(), &expected, h).map(Imported::into_prefix)
    };
    assert!(roles(&board, &ms[1], &ms, &d, &hex(false)).unwrap().unit_secondary(false));
    assert_eq!(read(&ms, true).unwrap_err(), "invalid hex role or target");
    let prefix = read(&ms, false).unwrap();
    // The laser needs 9 and takes +1 beside the hex: 6 of 36, not 10.
    let rest = [Shot::hold(2), Shot::hold(0), Shot::hold(3)];
    let hits = (0..3600).filter(|&seed| {
        let (mut b, mut u) = (board.clone(), ms.clone());
        let _ = resolve_first_phase(&mut b, &mut u, &prefix, &rest, [equipment_rules::BinPolicy::Drain; 2], &mut Rng::new(seed));
        u[1].total_damage_dealt > 0
    }).count();
    assert!((500..700).contains(&hits), "{hits} of 3600");
    // A unit in front stays the primary target, the hex a secondary one.
    ms[3].pos = Coord::new(7, 2);
    assert!(!roles(&board, &ms[1], &ms, &d, &hex(true)).unwrap().unit_secondary(false));
    assert!(read(&ms, true).is_ok() && read(&ms, false).is_err());
}

#[test]
fn a_unit_with_no_shot_can_offer_its_los_to_a_hidden_launcher() {
    let (board, mut ms) = setup();
    let pick = |ms: &[Mech]| crate::standalone_spot::choose(&board, ms, 1, &[], &[]);
    assert_eq!(pick(&ms), None, "the laser has a shot");
    ms[1].weapons[0].destroyed = true;
    ms[3].alive = false;
    assert_eq!(pick(&ms), Some(2));
    assert_eq!(crate::standalone_spot::choose(&board, &ms, 1, &[], &[(1, crate::target6::Target::Unit(3))]), None);
    assert_eq!(crate::standalone_spot::choose(&board, &ms, 1, &[Shot::hold(0)], &[]), None);
    for bin in &mut ms[0].ammo { bin.shots = 0; }
    assert_eq!(pick(&ms), None, "no useful indirect fire");
}