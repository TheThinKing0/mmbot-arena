//! Answers to the review of the table and special weapons, the hex shots and the point defence, and the bots' use of the Artemis
//! switch. LB-X slugs that are aimed and Artemis V under ECM are main's.
use bot_sim::combat::{self, WeaponDeclaration as Shot};
use bot_sim::equipment_switches::{EquipmentSwitches, ELECTRONICS_OFF, HEX_SHOTS};
use bot_sim::fire_smoke::{self, HexAttack};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::pd6::{self, Flight};
use bot_sim::rng::Rng;
use bot_sim::steps6::{best, questions, Question, Step};
use bot_sim::x6::{DeclarationX6, HexAttackX6};
use bot_sim::{equipment_rules, heat6, phase_history, special6, spotter_plan, table6};
use WeaponType::*;

fn unit(id: u8, team: u8, y: i16, weapons: &[(WeaponType, usize)]) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "review", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(4, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 4;
    for &(w, loc) in weapons {
        m.add_weapon(w, loc, false).unwrap();
        if w.spec().uses_ammo && !table6::is_array(w) {
            m.add_ammo(w, LOC_LT, 1);
        }
    }
    m
}

/// With `HEX_SHOTS` on.
fn pair(weapons: &[(WeaponType, usize)], distance: i16) -> (Board, Vec<Mech>) {
    let mut b = Board::new_flat(12, 34);
    b.switches = EquipmentSwitches::of(HEX_SHOTS);
    (b, vec![unit(10, 0, 30, weapons), unit(21, 1, 30 - distance, &[])])
}

fn shot(mask: u32) -> Shot {
    Shot { target_idx: 1, weapon_mask: mask, ..Shot::hold(0) }
}

fn capacitor() -> (Board, Vec<Mech>) {
    let (b, mut ms) = pair(&[(PPC, LOC_RT)], 5);
    ms[0].push_crit(LOC_RT, CritSlot::Capacitor(0));
    ms[0].x6_mut().mounts[0].flags |= MOUNT_CAPACITOR;
    (b, ms)
}

/// The public record of the first turn, side 0's, as side 1 imports it.
fn read(b: &Board, ms: &[Mech], shots: &[Shot], hex: &[HexAttack]) -> Result<(), &'static str> {
    let mut ms = ms.to_vec();
    let ids: Vec<u32> = ms.iter().map(|m| u32::from(m.id)).collect();
    let phase = phase_history::PublicPhase { session: 1, round: 1, observer: 1, loser: 0, used: [1, 0], dealt: None };
    let h = phase_history::PublicHistory { phase, actor_ids: &ids, shots, hex, finders: &[], standalone: &[] };
    let binding = phase_history::bind_public(b, &ms, h)?;
    phase_history::import_public(b, &mut ms, &binding, h).map(|_| ())
}

/// M1. A named level and a named "do not charge" stand; what is open is decided once.
#[test]
fn a_named_choice_is_kept() {
    let (b, ms) = pair(&[(BombastLaser, LOC_RT)], 3);
    let mut d = shot(1);
    d.x6_mut().level[0] = 1;
    special6::settle(&b, &ms, &mut d);
    assert_eq!(d.x6().level[0], 1, "8 points on purpose");

    let (b, ms) = capacitor();
    let mut held = Shot::hold(0);
    held.x6_mut().charge_named = true;
    special6::settle(&b, &ms, &mut held);
    assert_eq!(held.x6().charge_mask, 0, "no charge on purpose");
    let mut open = Shot::hold(0);
    special6::settle(&b, &ms, &mut open);
    assert!(open.x6().charge_mask == 1 && open.x6().charge_named);
    let mut again = open;
    special6::settle(&b, &ms, &mut again);
    assert!(again == open);
}

/// M1. An aimed Bombast shot gets a level too.
#[test]
fn an_aimed_bombast_shot_has_a_level() {
    let (b, mut ms) = pair(&[(BombastLaser, LOC_RT)], 3);
    ms[1].shutdown = true;
    let mut d = shot(1);
    d.aim[0] = LOC_CT as u8;
    special6::settle(&b, &ms, &mut d);
    assert_ne!(d.x6().level[0], 0);
}

/// M2. The row of an opponent that only charges is public and can be read back.
#[test]
fn a_charge_alone_is_visible() {
    let (b, ms) = capacitor();
    let mut d = Shot::hold(0);
    d.x6_mut().charge_mask = 1;
    d.x6_mut().charge_named = true;
    assert_eq!(read(&b, &ms, &[d], &[]), Ok(()));
    assert_eq!(read(&b, &ms, &[Shot::hold(0)], &[]), Err("invisible opposing hold"));
}

/// The name of a spotter lies in the shot's record (`BOT_MEK_B_WIDE=0`: in bits 24 to 29 of `single_mask`): a volley that names one is no invalid volley.
#[test]
fn a_named_spotter_is_read_back() {
    let (mut b, mut ms) = pair(&[(LRM10, LOC_RT)], 10);
    for x in 0..12 {
        b.get_mut(Coord::new(x, 25)).elevation = 6;
    }
    ms.push(unit(12, 0, 23, &[]));
    ms[2].pos = Coord::new(5, 22);
    let mut d = shot(1);
    spotter_plan::set_named(&mut d, Some(2));
    assert_eq!(spotter_plan::named(&d), Some(2));
    assert_eq!(read(&b, &ms, &[d], &[]), Ok(()));
    d.single_mask |= 1 << 5;
    assert_eq!(read(&b, &ms, &[d], &[]), Err("invalid public firing fields"));
}

fn at_hex(x6: HexAttackX6) -> HexAttack {
    HexAttack { attacker: 0, w_idx: 0, hex: Coord::new(4, 27), secondary: false, twist: 0, x6 }
}

fn fired(b: &Board, ms: &[Mech], a: HexAttack) -> Mech {
    let mut out = ms.to_vec();
    fire_smoke::begin_phase();
    fire_smoke::resolve(b, ms, &mut out, &[a], &mut Rng::new(5));
    out[0]
}

/// M3. Rate, level and bin of a shot at a hex.
#[test]
fn a_hex_shot_names_rate_level_and_bin() {
    let (b, ms) = pair(&[(UAC5, LOC_RT)], 10);
    for (shots, spent, heat) in [(0, 2, 2), (1, 1, 1)] {
        let a = at_hex(HexAttackX6 { shots, ..Default::default() });
        assert!(phase_history::check_volley(&ms[0], &Shot::hold(0), &[a]).is_ok());
        let m = fired(&b, &ms, a);
        assert_eq!((ms[0].ammo[0].shots - m.ammo[0].shots, m.weapon_heat_this_turn), (spent, heat));
    }
    let three = at_hex(HexAttackX6 { shots: 3, ..Default::default() });
    assert!(phase_history::check_volley(&ms[0], &Shot::hold(0), &[three]).is_err());

    let (b, ms) = pair(&[(BombastLaser, LOC_RT)], 10);
    for (level, heat) in [(0, 6), (1, 6), (2, 9), (3, 12)] {
        assert_eq!(fired(&b, &ms, at_hex(HexAttackX6 { level, ..Default::default() })).weapon_heat_this_turn, heat);
    }
    assert!(phase_history::check_volley(&ms[0], &Shot::hold(0), &[at_hex(HexAttackX6 { level: 4, ..Default::default() })]).is_err());

    let (b, mut ms) = pair(&[(SRM6, LOC_RT)], 10);
    ms[0].add_ammo(SRM6, LOC_RT, 1);
    ms[0].ammo[1].munition = Munition::Acid;
    for i in 0..2usize {
        let m = fired(&b, &ms, at_hex(HexAttackX6 { bin: 1 + i as u8, ..Default::default() }));
        assert_eq!(m.ammo[i].shots, ms[0].ammo[i].shots - 1);
        assert_eq!(m.ammo[1 - i].shots, ms[0].ammo[1 - i].shots);
    }
    let none = at_hex(HexAttackX6 { bin: 3, ..Default::default() });
    assert!(phase_history::check_volley(&ms[0], &Shot::hold(0), &[none]).is_err(), "there is no third bin");
}

/// A bot leaves the Artemis systems on (Core pp.180, 197).
#[test]
fn a_bot_leaves_its_guidance_on() {
    let sw = EquipmentSwitches::of(ELECTRONICS_OFF);
    for five in [false, true] {
        let (b, mut ms) = pair(&[(ClanLRM15, LOC_RT)], 14);
        assert!(!questions(Step::End, sw, &ms[0]).contains(&Question::Guidance(0)), "no system");
        (ms[0].weapons[0].has_artemis_iv, ms[0].weapons[0].artemis_v) = (!five, five);
        let q = Question::Guidance(0);
        assert!([Step::Start, Step::End].iter().all(|&s| questions(s, sw, &ms[0]).contains(&q)));
        assert_eq!((q.get(&ms[0]), q.options(&ms[0])), (1, vec![0, 1]));
        assert_eq!(best(Step::End, &b, &ms, 0, q, &[0, 1]), 1);
        q.set(&mut ms[0], 0);
        assert_eq!(q.get(&ms[0]), 0);
        q.set(&mut ms[0], 1);
        assert!(ms[0].x6_empty());
        ms[0].weapons[0].destroyed = true;
        assert!(!questions(Step::End, sw, &ms[0]).contains(&q));
    }
}

/// M6. A torpedo from a leg in Depth 1: at a submerged target, and without a modifier for the water at a standing one.
#[test]
fn a_leg_torpedo_from_depth_one() {
    let (mut b, mut ms) = pair(&[(SRM4, LOC_LL)], 3);
    ms[0].x6_mut().mounts[0].flags = MOUNT_TORPEDO;
    ms[0].x6_mut().torpedo_bins = 1;
    b.hexes.iter_mut().for_each(|h| h.water = 1);
    let tn = |b: &Board, ms: &[Mech]| combat::weapon_to_hit_full(b, ms, 0, 1, 0, 0, false);
    assert_eq!(tn(&b, &ms).map(|t| (t.0, t.1)), Some((4, false)), "short range, no cover");
    b.get_mut(ms[1].pos).water = 2;
    assert!(tn(&b, &ms).is_some(), "submerged target");
    b.get_mut(ms[1].pos).water = 1;
    for s in 0..60 {
        let mut out = ms.clone();
        combat::resolve_weapon_phase(&mut b, &mut out, &[shot(1)], &mut Rng::new(s));
        let dry = [LOC_HD, LOC_CT, LOC_LT, LOC_RT, LOC_LA, LOC_RA];
        // A breached leg can bring the target down, and the fall strikes anywhere.
        assert!(out[1].prone || dry.iter().all(|&l| out[1].armor[l] == ms[1].armor[l]), "only the legs are under water");
    }
}

/// M8. The armour that a rifle hit meets behind a lost arm counts.
#[test]
fn a_rifle_hit_moves_inward_first() {
    let mut t = unit(1, 1, 1, &[]);
    t.internal[LOC_LA] = 0;
    t.armor[LOC_LA] = 0;
    let s = HeavyRifle.spec();
    assert_eq!(special6::rifle_damage(&s, &t, LOC_LA, false, 9), 6);
    t.armor[LOC_LT] = 0;
    assert_eq!(special6::rifle_damage(&s, &t, LOC_LA, false, 9), 9);
}

/// S1, S2. A unit with sinks to spare holds its charge; a poor shot gives way to charging.
#[test]
fn charging_is_weighed() {
    let (_, mut ms) = capacitor();
    ms[0].heat = 5;
    assert!(special6::charge_value(&ms, 0, 0, 2) < 0.0, "its fire takes all its sinks");
    ms[0].active_heat_sinks = 15;
    assert!(special6::charge_value(&ms, 0, 0, 2) > 0.0);
    assert!(table6::keep(&ms[0], 0, 12, 5) && !table6::keep(&ms[0], 0, 6, 5));
}

/// S3. The charge stays when the last shot is withdrawn.
#[test]
fn a_withdrawn_shot_leaves_the_charge() {
    let kept = DeclarationX6 { charge_mask: 2, charge_named: true, ..Default::default() };
    let mut x6 = kept;
    x6.level[0] = 3;
    assert!(x6.without_shots() == kept);
}

/// S5 (F3-R1). One roll for a single missile that both systems engage.
#[test]
fn one_roll_against_a_single_missile() {
    let stopped = |ams, apds| (0..6000).filter(|&s| table6::missile_stopped(Thunderbolt15, ams, apds, &mut Rng::new(s))).count();
    for (ams, apds, share) in [(true, Some(0), 0.5), (false, Some(1), 1.0 / 3.0), (false, Some(3), 0.0), (false, None, 0.0)] {
        let got = stopped(ams, apds) as f32 / 6000.0;
        assert!((got - share).abs() < 0.03, "{ams} {apds:?}: {got}");
    }
}

/// S6 (F3-R2). An ordinary AMS is silent under water, a laser one is not (Core pp.127, 206).
#[test]
fn an_ams_under_water() {
    let mut b = Board::new_flat(12, 34);
    let from = Coord::new(4, 12);
    let mut ordinary = unit(1, 1, 4, &[]);
    assert!(ordinary.add_ams(LOC_CT, false));
    ordinary.ams_ammo = 12;
    let mut laser = unit(2, 1, 4, &[]);
    {
        let mut x = laser.x6_mut();
        x.pd[0] = PointDefence { kind: 2, loc: LOC_CT as u8, destroyed: 0, used: 0 };
        (x.sys_fitted, x.sys_on) = (SYS_POINT_DEFENCE, SYS_POINT_DEFENCE);
    }
    let covers = |b: &Board| [&ordinary, &laser].map(|m| special6::ams_covering(b, m, from));
    // The laser systems follow the four places of the ordinary ones.
    assert_eq!(covers(&b), [1, 1 << MAX_AMS]);
    b.get_mut(ordinary.pos).water = 2;
    assert_eq!(covers(&b), [0, 1 << MAX_AMS]);
}

/// p.206: every system engages two attacks a turn, a laser one beside an ordinary one too, and one attack meets one system.
#[test]
fn an_ams_and_a_laser_ams_engage_two_attacks_each() {
    // Rounds, laser system on, kind of the laser system, launchers: rounds spent, heat, attacks engaged.
    for (rounds, on, kind, flights, want) in [(12, true, 2, 5, (2, 2 + 14, 4)), (12, true, 3, 5, (2, 2 + 10, 4)), (12, true, 2, 2, (2, 2, 2)),
        (12, false, 2, 5, (2, 2, 2)), (1, true, 2, 5, (1, 1 + 14, 3)), (0, true, 2, 5, (0, 14, 2))] {
        let mut a = unit(1, 0, 10, &[]);
        a.gunnery = 0;
        for k in 0..flights {
            a.add_weapon(StreakSRM2, [LOC_RT, LOC_LT, LOC_CT][k % 3], false).unwrap();
        }
        a.add_ammo(StreakSRM2, LOC_LT, 1);
        let mut t = unit(2, 1, 8, &[]);
        (t.pos, t.facing) = (Coord::new(a.pos.x, a.pos.y - 2), 3);
        a.facing = 0;
        assert!(t.add_ams(LOC_CT, false));
        t.add_ammo(ISAMSAmmo, LOC_RL, 1);
        (t.ammo[0].shots, t.ams_ammo) = (rounds, rounds);
        {
            let mut x = t.x6_mut();
            x.pd[0] = PointDefence { kind, loc: LOC_CT as u8, destroyed: 0, used: 0 };
            x.sys_fitted = SYS_POINT_DEFENCE;
            x.sys_on = if on { SYS_POINT_DEFENCE } else { 0 };
        }
        let mut ms = vec![a, t];
        combat::resolve_weapon_phase(&mut Board::new_flat(12, 34), &mut ms, &[shot((1 << flights) - 1)], &mut Rng::new(1));
        assert_eq!((rounds - ms[1].ams_ammo, ms[1].weapon_heat_this_turn, ms[1].ams_shots_this_turn), want, "{rounds} rounds, laser {on} {kind}, {flights} flights");
        if want.2 > 2 {
            special6::begin_round(&mut ms[1]);
            assert_eq!(ms[1].x6().pd[0].used, 0, "two more next turn");
        }
    }
}

/// S7. The heavier flight is engaged first, by its load.
#[test]
fn an_apds_ranks_by_the_load() {
    let mut guard = unit(2, 1, 14, &[]);
    {
        let mut x = guard.x6_mut();
        x.pd[0] = PointDefence { kind: 1, loc: LOC_CT as u8, destroyed: 0, used: 1 };
        (x.sys_fitted, x.sys_on) = (SYS_POINT_DEFENCE, SYS_POINT_DEFENCE);
    }
    guard.add_ammo(APDSAmmo, LOC_LT, 1);
    let mut ms = [unit(1, 0, 20, &[]), guard];
    let f = |worth| Flight { from: Coord::new(4, 20), target: 1, weapon: MML9, worth: Some(worth) };
    assert_eq!(pd6::allot(&bot_sim::hex::Board::new_flat(32, 32), &mut ms, &[f(5.0), f(10.0)]), [None, Some(0)], "one engagement left");
}

/// S8. The bins of a machine gun array are those of its guns.
#[test]
fn an_array_names_its_bin() {
    let mut m = unit(1, 0, 1, &[(MGArray, LOC_RT), (MachineGun, LOC_RT), (MachineGun, LOC_RT)]);
    m.x6_mut().mounts[..3].iter_mut().for_each(|w| w.group = 1);
    assert!(!equipment_rules::bin_options(&m, 0).is_empty());
    assert_eq!(equipment_rules::bin_options(&m, 0), equipment_rules::bin_options(&m, 1));
}

/// S11, M3. The planner offers a hex shot beside a charge, and never the charging weapon.
#[test]
fn the_hex_planner_leaves_charging_weapons() {
    let (b, mut ms) = capacitor();
    ms[0].has_tsm = true;
    ms[0].add_weapon(BombastLaser, LOC_LT, false).unwrap();
    ms[1].pos = Coord::new(4, 27);
    let mut d = Shot::hold(0);
    d.x6_mut().charge_mask = 1;
    let shots = heat6::choose(&b, &ms, &d, false);
    assert!(shots.iter().all(|a| a.w_idx == 1) && phase_history::check_volley(&ms[0], &d, &shots).is_ok());
}

/// S12. A capacitor that fires at a hex is empty while the phase's hits land.
#[test]
fn a_hex_shot_empties_the_capacitor_with_its_heat() {
    let (b, mut ms) = capacitor();
    ms[0].x6_mut().mounts[0].charge = 2;
    let m = fired(&b, &ms, at_hex(Default::default()));
    assert_eq!((m.mount(0).charge, m.weapon_heat_this_turn), (0, 15));
}

/// S9. Several hexes, and a hex beside two 'Mechs: every target but the primary one is at +1 (Core p.64). Without the switch the
/// record is refused, as release 0.1.3 does.
#[test]
fn a_volley_at_several_hexes() {
    let (b, ms) = pair(&[(MediumLaser, LOC_RT), (MediumLaser, LOC_LT), (MediumLaser, LOC_CT)], 9);
    let at = |w_idx, y, secondary| HexAttack { attacker: 0, w_idx, hex: Coord::new(4, y), secondary, twist: 0, x6: Default::default() };
    let tn = |secondary| fire_smoke::hex_to_hit(&b, &ms[0], 0, Coord::new(4, 28), 0, secondary).unwrap();
    assert_eq!(tn(true), tn(false) + 1);
    let hold = [Shot::hold(0)];
    assert_eq!(read(&b, &ms, &hold, &[at(0, 28, false), at(1, 27, true), at(2, 28, false)]), Ok(()));
    assert!(read(&b, &ms, &hold, &[at(0, 28, false), at(1, 27, false)]).is_err(), "two primary targets");
    let behind = HexAttack { hex: Coord::new(4, 32), secondary: false, ..at(0, 28, false) };
    assert!(read(&b, &ms, &hold, &[behind, at(1, 27, true)]).is_err(), "the primary target must be in front");
    let mut three = ms.clone();
    three.push(unit(22, 1, 23, &[]));
    let split = Shot { target_idx: 1, weapon_mask: 1, secondary_target_idx: Some(2), secondary_weapon_mask: 2, ..Shot::hold(0) };
    assert_eq!(read(&b, &three, &[split], &[at(2, 28, true)]), Ok(()));

    let (mut b, ms) = pair(&[(Flamer, LOC_RT), (Flamer, LOC_LT)], 9);
    b.switches = EquipmentSwitches::NONE;
    assert_eq!(read(&b, &ms, &hold, &[at(0, 28, false), at(1, 28, false)]), Ok(()));
    assert!(read(&b, &ms, &hold, &[at(0, 28, false), at(1, 27, true)]).is_err());
}

/// S9. A submerged unit can fire at a hex under water, not at dry land; one above it at both.
#[test]
fn a_hex_under_water() {
    let (mut b, ms) = pair(&[(MediumLaser, LOC_RT)], 9);
    let hex = Coord::new(4, 28);
    let tn = |b: &Board| fire_smoke::hex_to_hit(b, &ms[0], 0, hex, 0, false);
    b.get_mut(hex).water = 2;
    assert!(tn(&b).is_some());
    b.get_mut(Coord::new(4, 29)).water = 2;
    b.get_mut(ms[0].pos).water = 2;
    assert!(tn(&b).is_some());
    b.get_mut(hex).water = 0;
    assert_eq!(tn(&b), None, "across the water line");
}

/// S13. A unit about to lose its center torso does not save its rockets.
#[test]
fn a_dying_unit_keeps_nothing() {
    let (_, mut ms) = pair(&[(RocketLauncher10, LOC_RT)], 9);
    let far = RocketLauncher10.spec().long_range;
    let kept = |m: &Mech| (4..=12).filter(|&tn| table6::keep(m, 0, tn, far)).count();
    let whole = kept(&ms[0]);
    ms[0].armor[LOC_CT] = 0;
    ms[0].internal[LOC_CT] = 1;
    assert!(whole > 0 && kept(&ms[0]) == 0, "{whole}");
}

/// Core pp.79, 127, 206. The same ordinary AMS over the same water, before and during a DFA.
#[test]
fn airborne_ams_over_deep_water() {
    let mut board = Board::new_flat(12, 16);
    let mut ms = [unit(1, 1, 4, &[]), unit(2, 0, 5, &[])];
    let from = Coord::new(4, 12);
    assert!(ms[0].add_ams(LOC_CT, false));
    ms[0].ams_ammo = 12;
    board.get_mut(ms[0].pos).water = 2;
    assert_eq!(special6::ams_covering(&board, &ms[0], from), 0);
    bot_sim::charge_dfa::live_charge_order(&mut ms, 0, 1, true, 3);
    assert!(bot_sim::charge_dfa::airborne(&ms[0]));
    assert_eq!(special6::ams_covering(&board, &ms[0], from), 1);
}

/// A named public action that lost its projected weapons still owns a
/// firing slot. A private hold, even by the same actor, has no such proof.
#[test]
fn public_action_spends_a_turn_without_inventing_fire() {
    let (b, mut ms) = pair(&[(LRM10, LOC_RT)], 6);
    let mut action = Shot::hold(0);
    action.x6_mut().public_action = true;
    let phase = phase_history::PublicPhase { session: 7, round: 1, observer: 1, loser: 0, used: [1, 0], dealt: None };
    let rows = [action];
    let history = phase_history::PublicHistory { phase, actor_ids: &[10,21], shots: &rows, hex: &[], finders: &[], standalone: &[] };
    let binding = phase_history::bind_public(&b, &ms, history).unwrap();
    let stale = phase_history::PublicHistory { shots: &[Shot::hold(0)], ..history };
    assert!(phase_history::import_public(&b, &mut ms, &binding, stale).is_err());
    let prefix = phase_history::import_public(&b, &mut ms, &binding, history).unwrap().into_prefix();
    assert!(prefix.declared() == rows);
    assert_eq!(prefix.turns_used(), [1,0]);
    assert!(bot_sim::alternating_turns::fire_pool(&ms, 0, prefix.declared()).is_empty());
    assert_eq!(bot_sim::alternating_turns::incoming_declared(&b, &ms, prefix.declared(), 1).shots, 0);
    assert!(read(&b, &ms, &[], &[]).is_ok());
}

#[test]
fn public_indirect_fire_needs_no_surrogate_mek_spotter() {
    let (mut b, ms) = pair(&[(LRM10, LOC_RT)], 10);
    for x in 0..12 { b.get_mut(Coord::new(x, 25)).elevation = 6; }
    let mut d = shot(1);
    assert!(read(&b, &ms, &[d], &[]).is_err());
    d.x6_mut().outside_target = 2;
    d.x6_mut().outside_mod = 1;
    assert_eq!(read(&b, &ms, &[d], &[]), Ok(()));
    let p = spotter_plan::plan(&b, &ms, &[d]);
    assert_eq!(p.indirect_mod(0,1), Some(1));
    assert!(p.spots.iter().all(Option::is_none));
    assert!(combat::weapon_to_hit_planned(&b, &ms, 0, 1, 0, 0, false, &p).unwrap().2);
    assert!(bot_sim::alternating_turns::incoming_declared(&b, &ms, &[d], 1).damage > 0.);
    d.x6_mut().outside_target = 1;
    assert!(read(&b, &ms, &[d], &[]).is_err());
}

#[test]
fn an_accepted_hex_miss_still_spends_the_weapon() {
    let (b, mut ms) = pair(&[(AC10, LOC_RT)], 10);
    ms[0].gunnery = 10;
    ms[0].heat = 24;
    let mut h = at_hex(Default::default());
    h.hex = Coord::new(4, 16);
    let tn = bot_sim::attack_rules::uncapped(|| fire_smoke::planned_hex(&b, &ms[0], &h, None));
    assert!(tn.is_some_and(|n| n > 12), "{tn:?}");
    assert_eq!(read(&b, &ms, &[Shot::hold(0)], &[h]), Ok(()));
    let after = fired(&b, &ms, h);
    assert_eq!(ms[0].ammo_for(AC10) - after.ammo_for(AC10), 1);
    assert_eq!(after.weapon_heat_this_turn, 3);
    h.hex = ms[0].pos;
    assert!(read(&b, &ms, &[Shot::hold(0)], &[h]).is_err());
}
