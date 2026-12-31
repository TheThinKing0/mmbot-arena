//! `TAG_STEP`: the step after movement, the designation, spotting by TAG (erratum E05), the posture (Core pp.53, 70, 200).
use bot_sim::combat::{self, WeaponDeclaration, ARMS_REVERSED};
use bot_sim::equipment_switches::{EquipmentSwitches, TAG_STEP};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{self, Policy, Shared};
use bot_sim::tag6::{self, TagShot};
use bot_sim::spotter_plan;

fn board() -> Board {
    let mut b = Board::new_flat(16, 30);
    b.switches = EquipmentSwitches::of(TAG_STEP);
    b
}

fn unit(id: u8, team: u8, x: i16, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "TAG", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [20; 11],
        [true; 2], [true; 2]);
    m.pos = Coord::new(x, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m
}

/// TAG is weapon 0, in the right arm; a medium laser weapon 1, in the left.
fn tagger(id: u8, team: u8, x: i16, y: i16) -> Mech {
    let mut m = unit(id, team, x, y);
    m.has_tag = true;
    m.add_weapon(WeaponType::TAG, LOC_RA, false).unwrap();
    m.add_weapon(WeaponType::MediumLaser, LOC_LA, false).unwrap();
    m
}

fn shot(unit: usize, posture: i8, target: usize) -> TagShot {
    TagShot { unit, posture, weapons: 1, target }
}

/// Always the given shot for its unit, else a pass.
struct Fixed(TagShot);
impl Policy for Fixed {
    fn tag(&mut self, _: &Board, _: &[Mech], _: &[TagShot], pool: &[usize]) -> TagShot {
        if pool.contains(&self.0.unit) { self.0 } else { TagShot::pass(pool[0]) }
    }
}

/// The step repeated over seeds until the shot hits, or misses.
fn until(b: &Board, ms: &[Mech], d: TagShot, hit: bool) -> Vec<Mech> {
    for seed in 0..500 {
        let mut after = ms.to_vec();
        steps6::after_movement(b, &mut after, 0, &mut Fixed(d), &mut Rng::new(seed));
        if after[d.unit].tagged.is_some() == hit {
            return after;
        }
    }
    panic!("no such roll in 500 seeds");
}

#[test]
fn two_designators_share_a_target_and_hold_the_twist_without_artillery() {
    let b = board();
    let mut a = tagger(0, 0, 8, 20);
    a.add_weapon(WeaponType::TAG, LOC_RT, false).unwrap();
    let ms = [a, unit(1, 1, 8, 15)];
    let d = TagShot { weapons: 5, ..shot(0, 1, 1) };
    assert!(tag6::menu(&b, &ms, 0).contains(&d));
    let after = until(&b, &ms, d, true);
    assert_eq!(tag6::posture(&after[0]), 1);
    assert!(after[0].x6().tag_posture);
    assert!(!tag6::barred(b.switches, WeaponType::MediumLaser));
}

#[test]
fn ranges_of_the_book() {
    let b = board();
    for (d, want) in [(1, Some(4)), (5, Some(4)), (6, Some(6)), (9, Some(6)), (10, Some(8)), (15, Some(8)), (16, None)] {
        let ms = [tagger(0, 0, 8, 20), unit(1, 1, 8, 20 - d)];
        assert_eq!(tag6::to_hit(&b, &ms, 0, 1, 0, 0), want, "{d} hexes");
        assert_eq!(combat::weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false), None, "never in a volley");
    }
    let mut ms = [tagger(0, 0, 8, 20), unit(1, 1, 8, 15)];
    ms[0].has_targeting_computer = true;
    assert_eq!(tag6::to_hit(&b, &ms, 0, 1, 0, 0), Some(4), "no targeting computer");
    ms[1].has_ecm = true;
    assert_eq!(tag6::to_hit(&b, &ms, 0, 1, 0, 0), Some(4), "hostile ECM does nothing to TAG");
}

#[test]
fn who_acts_and_in_which_order() {
    let mut ms = vec![tagger(0, 0, 8, 20), tagger(1, 1, 8, 15), tagger(2, 0, 9, 20), tagger(3, 1, 9, 15), unit(4, 0, 10, 20)];
    assert_eq!(tag6::turns(&ms, 1), [1, 0, 1, 0]);
    assert_eq!(tag6::turns(&ms, 0), [0, 1, 0, 1]);
    assert_eq!(tag6::pool(&ms, 0, &[]), [0, 2], "either unit may act first");
    assert_eq!(tag6::pool(&ms, 0, &[TagShot::pass(2)]), [0]);
    ms[0].shutdown = true;
    ms[1].pilot_unconscious = true;
    ms[2].weapons[0].destroyed = true;
    assert_eq!(tag6::turns(&ms, 0), [1]);
}

#[test]
fn a_hit_designates_for_one_turn_and_does_no_damage() {
    let b = board();
    let ms = vec![tagger(0, 0, 8, 20), unit(1, 1, 8, 15)];
    let mut after = until(&b, &ms, shot(0, 0, 1), true);
    assert!(tag6::tagged(&after, 0, 1) && !tag6::tagged(&after, 1, 1));
    assert_eq!((after[1].armor, after[0].weapon_heat_this_turn, after[0].arm_fired_this_turn), (ms[1].armor, 0, [false; 2]));
    combat::resolve_end_phase(&b, &mut after, &mut Rng::new(1));
    combat::begin_round(&mut after);
    assert!(after.iter().all(|m| m.x6_empty() && m.tagged.is_none()));
    assert!(!tag6::tagged(&until(&b, &ms, shot(0, 0, 1), false), 0, 1));
}

/// Unit 0 has an LRM behind a ridge, unit 1 is 8 hexes from it, unit 2 carries TAG 3 hexes from unit 1, unit 3 is an enemy.
fn ridge() -> (Board, Vec<Mech>) {
    let mut b = board();
    for x in 0..16 {
        b.get_mut(Coord::new(x, 18)).elevation = 6;
    }
    let mut ms = vec![unit(0, 0, 8, 20), unit(1, 1, 8, 12), tagger(2, 0, 8, 15), unit(3, 1, 9, 12)];
    ms[0].add_weapon(WeaponType::LRM10, LOC_LT, false).unwrap();
    ms[0].add_ammo(WeaponType::LRM10, LOC_LT, 1);
    (b, ms)
}

fn volley(target: usize, laser: bool) -> Vec<WeaponDeclaration> {
    let mut lrm = WeaponDeclaration { target_idx: target, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
    spotter_plan::set_named(&mut lrm, Some(2));
    let mut out = vec![lrm];
    if laser {
        out.push(WeaponDeclaration { target_idx: 1, weapon_mask: 2, ..WeaponDeclaration::hold(2) });
    }
    out
}

/// Target numbers of the LRM and of the spotter's laser.
fn tns(b: &Board, ms: &[Mech], target: usize, laser: bool) -> (Option<i32>, Option<i32>) {
    let d = volley(target, laser);
    let p = spotter_plan::plan(b, ms, &d);
    let tn = |i, t, w| combat::weapon_to_hit_planned(b, ms, i, t, w, 0, false, &p).map(|x| x.0);
    (tn(0, target, 0), tn(2, 1, 1))
}

#[test]
fn spotting_by_tag() {
    let (mut b, ms) = ridge();
    assert_eq!(tns(&b, &ms, 1, true), (Some(8), Some(5)), "ordinary spotting: +1 on both");
    let hit = until(&b, &ms, shot(2, 0, 1), true);
    assert_eq!(tns(&b, &hit, 1, true), (Some(7), Some(4)), "E05: no Spotter Attacking modifier");
    let mut walked = hit.clone();
    walked[2].move_mode = MoveMode::Walk;
    assert_eq!(tns(&b, &walked, 1, true), (Some(8), Some(5)), "the spotter's movement still counts");
    assert!(!spotter_plan::eligible(&b, &hit, 0, 2, 3), "no other target after a hit");
    assert_eq!(tns(&b, &hit, 3, false).0, None);
    let miss = until(&b, &ms, shot(2, 0, 1), false);
    assert!(spotter_plan::eligible(&b, &miss, 0, 2, 3), "free after a miss");
    assert_eq!(tns(&b, &miss, 1, false).0, Some(7), "a missed TAG is no attack of the phase");
    // the planners' forecast knows both
    assert_eq!(combat::find_indirect_spotter_mod(&b, &hit, 0, 1), Some(0));
    assert_eq!(combat::find_indirect_spotter_mod(&b, &ms, 0, 1), Some(1));
    assert_eq!(combat::find_indirect_spotter_mod(&b, &hit, 0, 3), None);
    let mut after = hit.clone();
    combat::resolve_weapon_phase(&mut b, &mut after, &volley(1, true), &mut Rng::new(1));
    assert!(!after[2].spotting && after[0].ammo[0].shots < hit[0].ammo[0].shots);
}

/// Without the switch, a unit whose client was told of a TAG hit is a candidate for every target, as in release 0.1.3; the
/// plan binds it to the tagged one.
#[test]
fn without_the_switch_the_spotters_are_those_of_the_release() {
    let (b, mut ms) = ridge();
    let mut off = b.clone();
    off.switches = EquipmentSwitches::NONE;
    ms[2].tagged = Some(1);
    assert!(!spotter_plan::eligible(&b, &ms, 0, 2, 3));
    assert!(spotter_plan::eligible(&off, &ms, 0, 2, 3) && spotter_plan::eligible(&off, &ms, 0, 2, 1));
    let bound = |target| spotter_plan::plan(&off, &ms, &volley(target, false)).indirect_mod(0, target).is_some();
    assert!(bound(1) && !bound(3));
    // The release's search leaves the volley at the other target as it stands.
    let mut d = [WeaponDeclaration { target_idx: 3, weapon_mask: 1, torso_twist: 1, ..WeaponDeclaration::hold(0) }];
    spotter_plan::assign(&off, &ms, &mut d);
    assert_eq!((d[0].weapon_mask, d[0].torso_twist, spotter_plan::named(&d[0])), (1, 1, Some(2)));
}

#[test]
fn the_posture_stands_for_the_turn() {
    let mut b = board();
    let ms = vec![tagger(0, 0, 8, 20), unit(1, 1, 8, 19)];
    let postures: Vec<i8> = tag6::menu(&b, &ms, 0).iter().map(|d| d.posture).collect();
    assert_eq!(postures, [0, 0, -1, 1], "the pass, then each posture that keeps the target in arc");
    let after = until(&b, &ms, shot(0, 1, 1), true);
    assert!(after[0].x6().tag_posture && after[0].torso_twist == 1 && after[0].twisted_in_weapon_phase);
    for t in [0, -1, ARMS_REVERSED] {
        assert!(tag6::check(&after[0], 2, t).is_err(), "{t}");
    }
    assert!(tag6::check(&after[0], 2, 1).is_ok() && tag6::check(&after[0], 0, 0).is_ok());
    assert_eq!(tag6::twists(&after[0], &[0, -1, 1]), [1]);
    // A forecast with another twist is turned back and holds no TAG; the twist lasts into the Physical Attack Phase.
    let mut fired = after.clone();
    let d = WeaponDeclaration { target_idx: 1, weapon_mask: 3, torso_twist: -1, ..WeaponDeclaration::hold(0) };
    combat::resolve_weapon_phase(&mut b, &mut fired, &[d], &mut Rng::new(1));
    assert!(fired[0].torso_twist == 1 && fired[0].twisted_in_weapon_phase);
    assert_eq!(fired[0].arm_fired_this_turn, [true, false], "the laser alone");
    // without a posture the later twist is free
    let after = until(&b, &ms, shot(0, 0, 1), true);
    assert!([0, -1, 1].iter().all(|&t| tag6::check(&after[0], 2, t).is_ok()));
}

#[test]
fn physical_attacks_stay_open() {
    let mut b = board();
    let mut ms = vec![tagger(0, 0, 8, 20), unit(1, 1, 8, 19)];
    ms[0].melee_weapon[1] = MeleeWeapon::Hatchet;
    let mut after = until(&b, &ms, shot(0, 0, 1), true);
    combat::resolve_weapon_phase(&mut b, &mut after, &[WeaponDeclaration::hold(0)], &mut Rng::new(1));
    assert!(combat::punch_to_hit(&b, &after[0], &after[1], 1).is_some());
    assert!(combat::melee_to_hit(&b, &after[0], &after[1], 1, 0).is_some());
}

#[test]
fn no_twist_for_quads_and_prone_units() {
    let b = board();
    let mut ms = vec![tagger(0, 0, 8, 20), unit(1, 1, 8, 17)];
    assert!(tag6::menu(&b, &ms, 0).iter().any(|d| d.posture != 0));
    let mut quad = ms.clone();
    quad[0].x6_mut().entity_kind = QUAD;
    assert!(tag6::menu(&b, &quad, 0).iter().all(|d| d.posture == 0));
    ms[0].prone = true;
    assert_eq!(tag6::menu(&b, &ms, 0), [TagShot::pass(0), shot(0, 0, 1)]);
    assert_eq!(tag6::to_hit(&b, &ms, 0, 1, 0, 0), Some(6), "+2 for a prone attacker");
}

#[test]
fn bots_tag_only_for_a_friend_who_needs_it() {
    let (b, ms) = ridge();
    let d = tag6::choose(&b, &ms, &[2]);
    assert!(d.weapons == 1 && tag6::tag_value(&b, &ms, &d) > 0.0);
    let mut alone = ms.clone();
    alone[0].weapons[0].destroyed = true;
    assert_eq!(tag6::choose(&b, &alone, &[2]), TagShot::pass(2));
    assert_eq!(tag6::choose(&board(), &ms, &[2]), TagShot::pass(2), "the friend sees the enemy itself");
}

#[test]
fn bots_tag_for_semi_guided_missiles_in_sight() {
    let b = board();
    let mut ms = vec![unit(0, 0, 8, 20), unit(1, 1, 8, 10), tagger(2, 0, 9, 13)];
    ms[0].add_weapon(WeaponType::LRM20, LOC_LT, false).unwrap();
    ms[0].add_ammo(WeaponType::LRM20, LOC_LT, 1);
    assert_eq!(tag6::choose(&b, &ms, &[2]), TagShot::pass(2), "ordinary missiles gain nothing");
    ms[0].ammo[0].munition = Munition::SemiGuided;
    let d = tag6::choose(&b, &ms, &[2]);
    assert!(d.target == 1 && d.weapons != 0 && tag6::tag_value(&b, &ms, &d) > 0.0);
}

#[test]
fn off_or_without_tag_nothing_happens() {
    let mut rng = Rng::new(3);
    let mut ms = vec![unit(0, 0, 8, 20), unit(1, 1, 8, 15)];
    steps6::after_movement(&board(), &mut ms, 0, &mut Shared, &mut rng);
    let off = Board::new_flat(16, 30);
    let mut ms = vec![tagger(0, 0, 8, 20), unit(1, 1, 8, 15)];
    steps6::after_movement(&off, &mut ms, 0, &mut Shared, &mut rng);
    assert!(ms[0].tagged.is_none() && ms[0].x6_empty());
    assert!(combat::weapon_to_hit_full(&off, &ms, 0, 1, 0, 0, false).is_some(), "the volley keeps it");
    assert_eq!(rng.next_u64(), Rng::new(3).next_u64(), "no dice");
}

/// A policy's answer that is no legal turn is a pass, never a panic.
#[test]
fn a_wrong_answer_is_a_pass() {
    let mut b = board();
    let ms = vec![tagger(0, 0, 8, 20), unit(1, 1, 8, 15)];
    for d in [shot(0, 9, 1), shot(0, 0, 0), shot(1, 0, 0), shot(77, 0, 1), TagShot { weapons: 2, ..shot(0, 0, 1) }] {
        struct Always(TagShot);
        impl Policy for Always {
            fn tag(&mut self, _: &Board, _: &[Mech], _: &[TagShot], _: &[usize]) -> TagShot {
                self.0
            }
        }
        let (mut after, mut rng) = (ms.clone(), Rng::new(3));
        steps6::before_fire(&mut b, &mut after, 0, &mut Always(d), &mut rng);
        assert!(after == ms, "{d:?}");
        assert_eq!(rng.next_u64(), Rng::new(3).next_u64(), "no dice");
    }
}

/// The live game: one turn at a time, after those already made.
#[test]
fn the_next_turn_for_a_host() {
    let (b, ms) = ridge();
    let first = tag6::next_turn(&b, &ms, &[], &[0, 2]).unwrap();
    assert_eq!(first, tag6::choose(&b, &ms, &[2]), "unit 0 has no TAG");
    assert_eq!(tag6::next_turn(&b, &ms, &[first], &[0, 2]), None);
    let mut off = b.clone();
    off.switches = EquipmentSwitches::NONE;
    assert_eq!(tag6::next_turn(&off, &ms, &[], &[2]), None);
}

/// Thunderbolts alone get a spotter without a named one too (`SPOTTER_CHOICE` off).
#[test]
fn thunderbolts_are_spotted_for() {
    let (b, mut ms) = ridge();
    ms[0].num_weapons = 0;
    ms[0].add_weapon(WeaponType::Thunderbolt10, LOC_LT, false).unwrap();
    ms[0].add_ammo(WeaponType::Thunderbolt10, LOC_LT, 1);
    let d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
    assert_eq!(combat::plan_spotters(&b, &ms, &[d]).spots[2], Some(bot_sim::target6::Target::Unit(1)));
}

/// The live TAG row can twist or flip, but cannot turn a quad turret (Core pp.53,200,205).
/// Keep the simulator's full choice and prefer the legal designator that the host can send.
#[test]
fn fix25_live_tagger_with_a_turnable_turret() {
    let b = board();
    let mut ms = [unit(0, 0, 8, 20), unit(1, 1, 8, 10), unit(2, 0, 8, 7), tagger(3, 0, 9, 13)];
    ms[0].add_weapon(WeaponType::LRM20, LOC_LT, false).unwrap();
    ms[0].add_ammo(WeaponType::LRM20, LOC_LT, 1);
    ms[0].ammo[0].munition = Munition::SemiGuided;
    ms[2].has_tag = true;
    ms[2].gunnery = 0;
    ms[2].add_weapon(WeaponType::TAG, LOC_RT, false).unwrap();
    ms[2].x6_mut().entity_kind = QUAD;
    ms[2].x6_mut().mounts[0].flags = MOUNT_QUAD_TURRET;
    let free = tag6::choose(&b, &ms, &[2, 3]);
    assert!(free.unit == 2 && free.posture > bot_sim::quad6::TURRET);
    let live = tag6::next_turn(&b, &ms, &[], &[2,3]).unwrap();
    assert_eq!((live.unit, live.target, live.weapons), (3, 1, 1));
    assert_eq!(tag6::next_turn(&b, &ms, &[], &[2]), Some(TagShot::pass(2)));
    ms[2].x6_mut().turret_locked = 1;
    ms[2].x6_mut().turret_facing = 3;
    assert_eq!(tag6::next_turn(&b, &ms, &[], &[2]), Some(shot(2, 0, 1)));
}
