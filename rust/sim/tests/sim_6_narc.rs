//! E10: Narc and iNarc pods, Narc-equipped missiles, Nemesis pods, the bots' choice of pod (Core pp.62, 70, 188, 193-194, 206). The
//! fixture host answers the E10 cases; here stand the rules without a case and the bots.
use bot_sim::combat::{self, WeaponDeclaration, BIN_AUTO};
use bot_sim::ecm6::{self, EcmFlags};
use bot_sim::fire6;
use bot_sim::hex::{Board, Coord};
use bot_sim::los::Arc;
use bot_sim::mech::*;
use bot_sim::narc6::{self, ECM, HAYWIRE, HOMING, NEMESIS};
use bot_sim::rng::Rng;
use bot_sim::{bot, quad6, spotter_plan};

fn unit(id: u8, team: u8, x: i16, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "Narc", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(x, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m
}

fn arm(m: &mut Mech, w: WeaponType, loc: usize, bins: &[Munition]) -> usize {
    for &munition in bins {
        let i = m.num_ammo as usize;
        m.add_ammo(w, LOC_LT, 1);
        (m.ammo[i].munition, m.ammo[i].shots) = (munition, 6);
    }
    m.add_weapon(w, loc, false).unwrap().into()
}

/// Unit 0 fires weapon `w` with the seeds until `done`.
fn until(ms: &[Mech], d: WeaponDeclaration, done: impl Fn(&[Mech]) -> bool) -> Vec<Mech> {
    (0..2000).find_map(|seed| {
        let mut after = ms.to_vec();
        combat::resolve_weapon_phase(&mut Board::new_flat(16, 24), &mut after, &[d], &mut Rng::new(seed));
        done(&after).then_some(after)
    }).expect("no such roll in 2000 seeds")
}

fn at(target: usize, w: usize) -> WeaponDeclaration {
    WeaponDeclaration { target_idx: target, weapon_mask: 1 << w, ..WeaponDeclaration::hold(0) }
}

#[test]
fn pods_attach_work_from_the_next_phase_and_fall_with_their_location() {
    for (munition, kind) in [(Munition::Standard, HOMING), (Munition::NarcEcm, ECM), (Munition::NarcHaywire, HAYWIRE), (Munition::NarcNemesis, NEMESIS)] {
        let mut a = unit(0, 0, 5, 10);
        let w = arm(&mut a, WeaponType::INarcBeacon, LOC_RA, &[munition]);
        let ms = until(&[a, unit(1, 1, 5, 7)], at(1, w), |m| m[1].x6().pods != [0; 8]);
        assert!(narc6::carries(&ms[1], kind) && ms[1].x6().pods_new == [0; 8], "the phase is over");
        assert_eq!((ms[1].total_armor(), ms[0].weapon_heat_this_turn, ms[0].ammo[0].shots), (220, 0, 5));
    }
    // An ECM pod jams the probe of its carrier as soon as it works.
    let mut a = unit(0, 0, 5, 10);
    let w = arm(&mut a, WeaponType::INarcBeacon, LOC_RA, &[Munition::NarcEcm]);
    let mut seer = unit(1, 1, 5, 7);
    (seer.has_bap, seer.probe_range) = (true, 4);
    assert!(until(&[a, seer], at(1, w), |m| m[1].x6().pods != [0; 8])[1].probe_jammed);
    let mut m = [unit(1, 1, 5, 7)];
    m[0].x6_mut().pods_new[LOC_LA] = HOMING;
    assert!(!narc6::carries(&m[0], HOMING), "struck in this phase");
    narc6::end_phase(&mut m);
    assert!(narc6::carries(&m[0], HOMING));
    combat::destroy_location(&mut m[0], LOC_LT);
    assert!(narc6::carries(&m[0], HOMING), "to the end of the phase");
    narc6::end_phase(&mut m);
    assert!(!narc6::carries(&m[0], HOMING));
}

#[test]
fn homing_asks_for_ecm_at_the_target_only() {
    let mut a = unit(0, 0, 5, 12);
    let w = arm(&mut a, WeaponType::LRM10, LOC_RA, &[Munition::NarcEquipped]);
    let mut t = unit(1, 1, 5, 5);
    t.x6_mut().pods[LOC_CT] = HOMING;
    let s = fire6::altered(&a, w, BIN_AUTO).unwrap();
    // Bits: 1 at the attacker, 4 at the target.
    let mods = |flags: u8| (narc6::to_hit_mod(&a, &t, Some(&s), false, EcmFlags(flags.into())), s.cluster_mod(&t, false, EcmFlags(flags.into())));
    assert_eq!((mods(0), mods(1), mods(4), mods(5)), ((-1, 2), (-1, 2), (0, 0), (0, 0)));
    assert_eq!(s.cluster_mod(&t, true, EcmFlags::NONE), 0);
    t.x6_mut().pods = [0; 8];
    t.x6_mut().pods[LOC_CT] = ECM;
    assert_eq!(s.cluster_mod(&t, false, EcmFlags::NONE), 0, "another pod");
}

#[test]
fn a_volley_that_homes_asks_for_no_spotter() {
    let mut b = Board::new_flat(16, 24);
    b.get_mut(Coord::new(5, 10)).elevation = 6;
    let mut a = unit(0, 0, 5, 14);
    let homing = arm(&mut a, WeaponType::LRM10, LOC_RA, &[Munition::NarcEquipped]);
    let plain = arm(&mut a, WeaponType::LRM5, LOC_LA, &[Munition::Standard]);
    let mut ms = vec![a, unit(1, 1, 5, 6)];
    let both = WeaponDeclaration { weapon_mask: 1 << homing | 1 << plain, ..at(1, homing) };
    assert_eq!(spotter_plan::indirect_volleys(&b, &ms, &both), [(1, 0b11)]);
    assert_eq!(bot::best_salvo_vs_target_full(&b, &ms, 0, None, 1, None, 13, None).1, 0);
    ms[1].x6_mut().pods[LOC_LT] = HOMING;
    assert_eq!(spotter_plan::indirect_volleys(&b, &ms, &both), [(1, 1 << plain)], "the other missiles still need one");
    assert!(spotter_plan::indirect_volleys(&b, &ms, &at(1, homing)).is_empty());
    assert_eq!(bot::best_salvo_vs_target_full(&b, &ms, 0, None, 1, None, 13, None).1, 1 << homing, "the salvo search finds it");
}

/// p.70: only the types AE, C and F may not be aimed; p.188 gives Narc M and S.
#[test]
fn pods_may_be_aimed() {
    let b = Board::new_flat(16, 24);
    let mut t = unit(1, 1, 5, 7);
    t.shutdown = true;
    for w in [WeaponType::NarcBeacon, WeaponType::ClanNarcBeacon, WeaponType::INarcBeacon] {
        let mut a = unit(0, 0, 5, 10);
        let i = arm(&mut a, w, LOC_RA, &[Munition::NarcExplosive]);
        assert!(combat::aim_legal(&b, &a, &t, i, LOC_CT, 1, false, false), "{w:?}");
        let mobile = unit(1, 1, 5, 7);
        assert!(!combat::aim_legal(&b, &a, &mobile, i, LOC_CT, 1, false, false));
    }
}

#[test]
fn an_aimed_pod_sits_where_it_was_aimed() {
    let mut on_ct = 0;
    for seed in 0..400 {
        let mut t = unit(1, 1, 5, 7);
        assert!(narc6::attach(&Board::new_flat(1, 1), &mut t, Munition::Standard, Arc::Front, Some(LOC_CT), true, &mut Rng::new(seed)));
        assert_eq!((t.x6().pods_new[LOC_LL], t.x6().pods_new[LOC_RL]), (0, 0), "legs behind cover are rolled again");
        assert_eq!(t.x6().pods_new.iter().filter(|&&p| p != 0).count(), 1);
        on_ct += i32::from(t.x6().pods_new[LOC_CT] != 0);
    }
    assert!((200..320).contains(&on_ct), "half and the table's share: {on_ct}");
    // The bots aim at an immobile target.
    let mut a = unit(0, 0, 5, 12);
    let w = arm(&mut a, WeaponType::INarcBeacon, LOC_RA, &[Munition::NarcHaywire]);
    let mut gunner = unit(1, 1, 5, 6);
    gunner.add_weapon(WeaponType::PPC, LOC_LA, false).unwrap();
    for legs in [true, false] {
        let mut ms = [a, gunner];
        if !legs {
            combat::destroy_location(&mut ms[1], LOC_LL);
            combat::destroy_location(&mut ms[1], LOC_RL);
        }
        let mut d = WeaponDeclaration::hold(0);
        narc6::plan(&Board::new_flat(16, 24), &ms, &mut d);
        assert_eq!(d.weapon_mask, 1 << w);
        assert_eq!(d.aim[w], if ms[1].is_immobile() { LOC_CT as u8 } else { combat::AIM_NONE });
    }
}

/// p.194, and p.180 for a system that is switched off.
#[test]
fn nemesis_draws_no_missile_of_a_system_switched_off() {
    for off in [false, true] {
        let mut a = unit(0, 0, 5, 12);
        let w = arm(&mut a, WeaponType::LRM10, LOC_RA, &[Munition::ArtemisIv]);
        a.weapons[w].has_artemis_iv = true;
        a.x6_mut().mounts[w].flags |= if off { MOUNT_FCS_OFF } else { 0 };
        let mut friend = unit(2, 0, 5, 9);
        friend.x6_mut().pods[LOC_CT] = NEMESIS;
        let ms = [a, unit(1, 1, 5, 5), friend];
        let struck = (0..200).any(|seed| {
            let mut after = ms;
            combat::resolve_weapon_phase(&mut Board::new_flat(16, 24), &mut after, &[at(1, w)], &mut Rng::new(seed));
            after[2].total_armor() < 220
        });
        assert_eq!(struck, !off);
    }
}

/// A quad fires pods from its turret, and the turned turret's arc makes its target the first one (p.64).
#[test]
fn a_turned_turret_carries_the_launcher() {
    let b = Board::new_flat(16, 24);
    let gunner = |id: u8, y: i16| {
        let mut m = unit(id, 1, 5, y);
        m.add_weapon(WeaponType::PPC, LOC_LA, false).unwrap();
        m
    };
    let quad = |turret: bool| {
        let mut a = unit(0, 0, 5, 12);
        a.x6_mut().entity_kind = QUAD;
        let laser = usize::from(a.add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap());
        a.x6_mut().mounts[laser].flags |= MOUNT_QUAD_TURRET;
        let narc = arm(&mut a, WeaponType::INarcBeacon, LOC_RT, &[Munition::NarcHaywire]);
        a.x6_mut().mounts[narc].flags |= if turret { MOUNT_QUAD_TURRET } else { 0 };
        (a, laser, narc)
    };
    let back = quad6::TURRET + 3;
    let behind = |laser: usize| {
        let mut d = at(1, laser);
        d.set_posture(back);
        d
    };
    // Alone: the turret turns for the pod.
    let (a, laser, narc) = quad(true);
    let ms = [a, gunner(1, 16)];
    let mut d = WeaponDeclaration::hold(0);
    narc6::plan(&b, &ms, &mut d);
    assert_eq!((d.weapon_mask, d.target_idx), (1 << narc, 1));
    assert!(d.posture() > quad6::TURRET && quad6::in_forward_arc(&ms[0], d.posture(), ms[1].pos), "posture {}", d.posture());
    // Beside a laser that has turned it already.
    let mut d = behind(laser);
    narc6::plan(&b, &ms, &mut d);
    assert_eq!((d.weapon_mask, d.posture()), (1 << laser | 1 << narc, back));
    // A launcher fixed forward: the laser's target behind is the first, the one in front the second.
    let (a, laser, narc) = quad(false);
    let mut d = behind(laser);
    narc6::plan(&b, &[a, gunner(1, 16), gunner(2, 8)], &mut d);
    assert_eq!((d.weapon_mask, d.secondary_target_idx, d.secondary_weapon_mask), (1 << laser, Some(2), 1 << narc));
}

/// Dice whose first totals are these.
fn dice(want: &[u8]) -> Rng {
    (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        want.iter().all(|&w| r.roll_2d6() == w)
    }).unwrap()
}

/// Core p.194, Xotl 91891. The attack after the miss belongs to the laser.
#[test]
fn fix25_only_the_laser_can_still_hit_the_enemy() {
    let mut a = unit(0, 0, 5, 12);
    // The LRM's five-point groups resolve before the three-point laser.
    let lrm = arm(&mut a, WeaponType::LRM10, LOC_RA, &[Munition::ArtemisIv]);
    let laser = usize::from(a.add_weapon(WeaponType::ERSmallLaser, LOC_LA, false).unwrap());
    let mut friend = unit(2, 0, 5, 10);
    friend.x6_mut().pods[LOC_CT] = NEMESIS;
    let ms = [a, unit(1, 1, 5, 7), friend];
    let d = WeaponDeclaration { weapon_mask: 1 << lrm | 1 << laser, ..at(1, lrm) };
    let lost = |want: &[u8]| {
        let mut after = ms;
        // These scripts name the diversion roll first, then the laser. The
        // current largest-group order resolves a medium laser before an SRM.
        let mut b = Board::new_flat(16, 24);
        let mut rolls = want.to_vec();
        if bot_sim::shot_order::of(&b, &a, &after[1], &d, d.weapon_mask).next() == Some(laser) {
            rolls.swap(0, 1);
        }
        combat::resolve_weapon_phase(&mut b, &mut after, &[d], &mut dice(&rolls));
        assert_eq!((after[2].total_armor(), after[0].ammo[0].shots), (220, 5));
        220 - after[1].total_armor()
    };
    assert_eq!(lost(&[3, 12, 2]), 3, "friend, laser");
    assert_eq!(lost(&[3, 2, 12, 7]), 0);
}

/// E10-R5. Only a hit on the friend can engage its system.
#[test]
fn fix25_anti_missile_systems_follow_the_diversion() {
    let mut a = unit(0, 0, 5, 12);
    let w = arm(&mut a, WeaponType::LRM10, LOC_RA, &[Munition::ArtemisIv]);
    let b = Board::new_flat(16, 24);
    // Extra dice after a miss are sentinels for a forbidden retry.
    let play = |moved: u8, rolls: &[u8]| {
        let mut friend = unit(2, 0, 5, 9);
        friend.x6_mut().pods[LOC_CT] = NEMESIS;
        friend.hexes_moved = moved;
        let mut ms = [a, unit(1, 1, 5, 5), friend];
        for m in &mut ms[1..] {
            assert!(m.add_ams(LOC_CT, false));
            m.ams_ammo = 12;
        }
        ms[2].facing = 3;
        combat::resolve_weapon_phase(&mut Board::new_flat(16, 24), &mut ms, &[at(1, w)], &mut dice(rolls));
        ([2, 1].map(|i| 220 - ms[i].total_armor()), [2, 1].map(|i| ms[i].ams_ammo), ms[1].weapon_heat_this_turn)
    };
    let tn = |moved: u8, y: i16| {
        let mut t = unit(1, 1, 5, y);
        t.hexes_moved = moved;
        combat::weapon_to_hit(&b, &a, &t, w, 0, false).unwrap().0 as u8
    };
    let (enemy, still, quick) = (tn(0, 5), tn(0, 9), tn(8, 9));
    assert!(quick - 1 >= enemy && enemy > 2 && still <= 12, "{enemy} {still} {quick}");
    for rolls in [[quick - 1, 12, 12], [quick - 1, 2, 12], [enemy - 1, 12, 12]] {
        assert_eq!(play(8, &rolls), ([0, 0], [12, 12], 0));
    }
    assert_eq!(play(0, &[12, 12]), ([6, 0], [11, 12], 0), "the friend defends itself");
}

/// p.193: +1 on every ranged attack of the carrier, and no spotting; hostile ECM on the carrier alone.
#[test]
fn haywire_and_ecm_pods() {
    let b = Board::new_flat(16, 24);
    let mut a = unit(0, 0, 5, 12);
    a.add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap();
    let tn = |a: &Mech| combat::weapon_to_hit(&b, a, &unit(1, 1, 5, 9), 0, 0, false).unwrap().0;
    let plain = tn(&a);
    a.x6_mut().pods[LOC_LT] = HAYWIRE;
    assert_eq!(tn(&a) - plain, 1);
    a.x6_mut().pods[LOC_LT] = ECM;
    assert_eq!(tn(&a), plain);
    let near = unit(2, 0, 6, 12);
    let ms = [a, unit(1, 1, 5, 9), near];
    assert_eq!((ecm6::pair(&b, &ms, &ms[0], &ms[1]).0, ecm6::pair(&b, &ms, &near, &ms[1]).0), (1, 0));
}

/// A second pod does not draw a second attack.
#[test]
fn fix25_no_roll_on_the_far_friend() {
    let mut a = unit(0, 0, 5, 14);
    let lrm = arm(&mut a, WeaponType::LRM10, LOC_RA, &[Munition::NarcEquipped]);
    let laser = usize::from(a.add_weapon(WeaponType::ERSmallLaser, LOC_LA, false).unwrap());
    let (mut near, mut far) = (unit(2, 0, 5, 12), unit(3, 0, 5, 11));
    near.x6_mut().pods[LOC_CT] = NEMESIS;
    far.x6_mut().pods[LOC_CT] = NEMESIS;
    let d = WeaponDeclaration { weapon_mask: 1 << lrm | 1 << laser, ..at(1, lrm) };
    let lost = |want: &[u8]| {
        let mut after = [a, unit(1, 1, 5, 9), near, far];
        // These scripts name the diversion roll first, then the laser. The
        // current largest-group order resolves a medium laser before an SRM.
        let mut b = Board::new_flat(16, 24);
        let mut rolls = want.to_vec();
        if bot_sim::shot_order::of(&b, &a, &after[1], &d, d.weapon_mask).next() == Some(laser) {
            rolls.swap(0, 1);
        }
        combat::resolve_weapon_phase(&mut b, &mut after, &[d], &mut dice(&rolls));
        [1, 2, 3].map(|i| 220 - after[i].total_armor())
    };
    assert_eq!(lost(&[2, 2, 12, 7]), [0, 0, 0], "near, laser");
    assert_eq!(lost(&[2, 12, 2, 2]), [3, 0, 0], "near, laser");
}

#[test]
fn explosive_pods_and_bins() {
    for (w, munition, hit, each) in [
        (WeaponType::NarcBeacon, Munition::Standard, 0, 2), (WeaponType::NarcBeacon, Munition::NarcExplosive, 4, 4),
        (WeaponType::INarcBeacon, Munition::Standard, 0, 3), (WeaponType::INarcBeacon, Munition::NarcExplosive, 6, 6),
    ] {
        let mut a = unit(0, 0, 5, 10);
        let i = arm(&mut a, w, LOC_RA, &[munition]);
        let s = fire6::altered(&a, i, BIN_AUTO).unwrap();
        assert_eq!((u32::from(s.spec.damage), s.spec.class), (hit, WeaponClass::Missile));
        assert_eq!(fire6::explosion_per_shot(&a.ammo[0]), each);
        assert!(a.has_live_ammo(), "heat can set it off");
    }
}

#[test]
fn fix25_nemesis_draws_guided_missiles_to_the_nearest_friend() {
    let mut a = unit(0, 0, 5, 14);
    let w = arm(&mut a, WeaponType::SRM6, LOC_RA, &[Munition::NarcEquipped, Munition::Standard]);
    let (guided, plain) = (0u8, 1u8);
    let (near, far) = (unit(2, 0, 5, 12), unit(3, 0, 5, 11));
    let mut ms = vec![a, unit(1, 1, 5, 9), near, far];
    for i in [2, 3] {
        ms[i].x6_mut().pods[LOC_CT] = NEMESIS;
    }
    let mut d = at(1, w);
    d.bin[w] = guided;
    let whole = |m: &[Mech], i: usize| m[i].total_armor() == 220;
    let after = until(&ms, d, |m| !whole(m, 2));
    assert!(whole(&after, 1) && whole(&after, 3));
    assert_eq!((after[0].ammo[0].shots, after[0].weapon_heat_this_turn), (5, 4));
    assert_eq!(after[0].total_damage_dealt, 0, "harm to a friend is no credit");
    ms[2].x6_mut().pods[LOC_CT] |= HOMING;
    for seed in 0..100 {
        let (mut diverted, mut control) = (ms.clone(), ms.clone());
        control[2].x6_mut().pods[LOC_CT] = NEMESIS;
        for m in [&mut diverted, &mut control] {
            combat::resolve_weapon_phase(&mut Board::new_flat(16, 24), m, &[d], &mut Rng::new(seed));
        }
        assert_eq!(diverted[2].total_armor(), control[2].total_armor(), "no homing bonus on diversion");
    }
    d.bin[w] = plain;
    for seed in 0..100 {
        let mut after = ms.clone();
        combat::resolve_weapon_phase(&mut Board::new_flat(16, 24), &mut after, &[d], &mut Rng::new(seed));
        assert!(whole(&after, 2) && whole(&after, 3));
    }
    // The bots take the other missiles.
    d.bin[w] = guided;
    narc6::plan(&Board::new_flat(16, 24), &ms, &mut d);
    assert_eq!((d.weapon_mask, fire6::munition(&ms[0], w, d.bin[w])), (1 << w, Munition::Standard));
}

#[test]
fn the_bots_add_the_pod_that_helps() {
    let b = Board::new_flat(16, 24);
    let mut a = unit(0, 0, 5, 12);
    let narc = arm(&mut a, WeaponType::INarcBeacon, LOC_RA, &[Munition::Standard, Munition::NarcHaywire]);
    let mut gunner = unit(1, 1, 5, 6);
    gunner.add_weapon(WeaponType::PPC, LOC_LA, false).unwrap();
    let mut ms = vec![a, gunner];
    let pick = |ms: &[Mech]| {
        let mut d = WeaponDeclaration::hold(0);
        narc6::plan(&b, ms, &mut d);
        (d.weapon_mask, fire6::munition(&ms[0], narc, d.bin[narc]))
    };
    // Nobody has Narc-equipped missiles: haywire.
    assert_eq!(pick(&ms), (1 << narc, Munition::NarcHaywire));
    ms[1].x6_mut().pods[LOC_CT] = HAYWIRE;
    assert_eq!(pick(&ms).0, 0, "a second pod of a kind is worth nothing");
    let mut friend = unit(2, 0, 7, 12);
    arm(&mut friend, WeaponType::LRM20, LOC_RT, &[Munition::NarcEquipped]);
    ms.push(friend);
    assert_eq!(pick(&ms), (1 << narc, Munition::Standard));
}

/// Release 0.1.3 counts every hit; only what a Nemesis pod draws to a friend is no credit.
#[test]
fn a_volley_at_a_friend_counts_as_before() {
    let mut a = unit(0, 0, 5, 12);
    let laser = usize::from(a.add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap());
    let ms = [a, unit(1, 0, 5, 9), unit(2, 1, 5, 3)];
    let after = until(&ms, at(1, laser), |m| m[1].total_armor() < ms[1].total_armor());
    assert_eq!(after[0].total_damage_dealt, 5);
}

/// The salvo searches read the pods, not `Mech::narc_attached`, which nothing sets any more.
#[test]
fn the_searches_read_the_pods() {
    let b = Board::new_flat(16, 24);
    let mut a = unit(0, 0, 5, 14);
    let w = arm(&mut a, WeaponType::LRM20, LOC_RT, &[Munition::NarcEquipped]);
    let mut t = unit(1, 1, 5, 5);
    let value = |a: &Mech, t: &Mech| bot::best_salvo_vs_target_full(&b, &[*a, *t], 0, None, 1, None, 30, None).0;
    let plain = value(&a, &t);
    assert!(!narc6::guides(&a, w, &t, false));
    t.narc_attached = true;
    assert_eq!(value(&a, &t), plain);
    t.x6_mut().pods[LOC_LT] = HOMING;
    assert!(narc6::guides(&a, w, &t, false) && !narc6::guides(&a, w, &t, true) && value(&a, &t) > plain);
    a.ammo[0].munition = Munition::Standard;
    assert!(!narc6::guides(&a, w, &t, false), "ordinary missiles do not home");
}

/// Core p.194, publisher thread 91891. A miss ends the attack, even when
/// the following dice would hit a second podded friend or the original enemy.
#[test]
fn fix25_nemesis_spends_one_roll_only() {
    let b = Board::new_flat(16, 24);
    let mut ms = [unit(0,0,5,14), unit(1,1,5,9), unit(2,0,5,11), unit(3,0,5,12)];
    let w = arm(&mut ms[0], WeaponType::SRM6, LOC_RA, &[Munition::NarcEquipped]);
    for m in &mut ms[2..] { m.x6_mut().pods[LOC_CT] = NEMESIS; }
    let mut rng = dice(&[2, 12, 7]);
    let mut expected = rng;
    expected.roll_2d6();
    combat::resolve_weapon_phase(&mut b.clone(), &mut ms, &[at(1, w)], &mut rng);
    assert_eq!(ms[1..].iter().map(Mech::total_armor).collect::<Vec<_>>(), [220; 3]);
    assert_eq!((ms[0].ammo[0].shots, ms[0].weapon_heat_this_turn), (5, 4));
    assert_eq!(rng.next_u64(), expected.next_u64());
}

#[test]
fn explosive_pods_damage_the_target_building() {
    use bot_sim::{bld6, bldfire6, fire_smoke::HexAttack, x6::{Bld, HexAttackX6}};
    for (weapon, expected) in [(WeaponType::NarcBeacon, 4), (WeaponType::INarcBeacon, 6)] {
        let mut m = unit(0, 0, 3, 3);
        let w = arm(&mut m, weapon, LOC_RA, &[Munition::NarcExplosive]);
        let mut b = Board::new_flat(8, 8);
        let hex = Coord::new(3, 2);
        *b.bld_mut(hex) = Bld { class: bld6::LIGHT, levels: 2, ..Default::default() };
        let attack = HexAttack { attacker: 0, w_idx: w, hex, secondary: false, twist: 0,
            x6: HexAttackX6 { kind: bldfire6::AT_BUILDING, ..Default::default() } };
        let tn = bldfire6::attack_to_hit(&b, &m, &attack).unwrap();
        let before = m;
        let mut ledger = bldfire6::Ledger::default();
        bldfire6::shoot(&mut m, &before, &attack, tn, &mut ledger, &mut Rng::new(1));
        assert_eq!(ledger.points(0, hex), expected);
        assert_eq!(m.ammo[0].shots, 5);
    }
}
