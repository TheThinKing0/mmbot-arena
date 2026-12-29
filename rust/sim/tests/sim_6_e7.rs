//! Talons, lances, vibroblades, spikes, shields and the blade in a punch (Core pp.76-82, 194-196). The fixture groups E7a, E7b
//! and E7c hold the numbers of the page; these tests hold what a fixture cannot ask: menus, resolution over many dice, the bots.
//! Units are built by hand: no design with these items is admitted yet.
use bot_sim::bot;
use bot_sim::charge_dfa;
use bot_sim::combat::{self, PhysTable, PhysicalDeclaration, PhysicalKind, WeaponDeclaration};
use bot_sim::equipment_switches::{EquipmentSwitches, BLADE_IN_PUNCH};
use bot_sim::hex::{Board, Coord};
use bot_sim::los::Arc;
use bot_sim::mech::*;
use bot_sim::melee6::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::steps6::{self, Shared, Step};
use bot_sim::{alternating_turns, equipment_rules, phase_history};

#[derive(Clone, Copy, Debug)]
enum Part {
    Melee(MeleeWeapon),
    Claw,
    Talons,
    Spikes,
    /// 1 small, 2 medium, 3 large.
    Shield(u8),
    Gun(WeaponType),
}
use Part::*;

/// 55 tons, 5/8, with the parts as `unit_file` mounts them.
fn unit(parts: &[(usize, Part)], team: u8) -> Mech {
    let armor = [9, 25, 20, 20, 18, 18, 20, 20, 8, 6, 6];
    let mut m = Mech::new_empty(team, team, 255, "Test", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, armor, [true; 2], [true; 2]);
    for &(loc, part) in parts {
        let side = usize::from(matches!(loc, LOC_RA | LOC_RL));
        match part {
            Melee(w) => {
                m.melee_weapon[side] = w;
                m.push_crit(loc, CritSlot::Melee(side as u8));
                m.push_crit(loc, CritSlot::Melee(side as u8));
            }
            Claw => {
                m.claw[side] = true;
                m.push_crit(loc, CritSlot::Claw(side as u8));
            }
            Talons => {
                m.x6_mut().talon[side] |= 1;
                m.push_crit(loc, CritSlot::Talon(side as u8));
            }
            Spikes => {
                m.x6_mut().spikes |= 1 << loc;
                m.push_crit(loc, CritSlot::Spikes(loc as u8));
            }
            Shield(size) => {
                let (da, dc) = [(3, 11), (5, 18), (7, 25)][usize::from(size) - 1];
                {
                    let mut x = m.x6_mut();
                    x.shield_size[side] = size;
                    x.shield_da[side] = da;
                    x.shield_dc[side] = dc;
                }
                m.push_crit(loc, CritSlot::Shield(side as u8));
            }
            Gun(w) => {
                m.add_weapon(w, loc, false).expect("room for a weapon");
            }
        }
    }
    m
}

/// Attacker south of the target, facing it; the target faces back.
fn pair(a: &[(usize, Part)], t: &[(usize, Part)], apart: i16) -> (Board, Vec<Mech>) {
    let mut mechs = vec![unit(a, 0), unit(t, 1)];
    (mechs[0].pos, mechs[0].facing) = (Coord::new(8, 12), 0);
    (mechs[1].pos, mechs[1].facing) = (Coord::new(8, 12 - apart), 3);
    (Board::new_flat(17, 17), mechs)
}

fn attack(kind: PhysicalKind, x6: PhysicalX6) -> PhysicalDeclaration {
    PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind, physical_twist: 0, table: PhysTable::Full, x6 }
}

fn play(board: &mut Board, mechs: &[Mech], d: PhysicalDeclaration, seed: u64) -> Vec<Mech> {
    let mut m = mechs.to_vec();
    combat::resolve_physical_phase(board, &mut m, &[d], &mut Rng::new(seed));
    m
}

fn points(m: &Mech) -> u32 {
    m.armor.iter().chain(&m.internal).map(|&n| u32::from(n)).sum()
}

const NONE: PhysicalX6 = PhysicalX6::NONE;

/// What release 0.1.3 plays is left to main's code: the module is concerned with its own items only, and with the blade in a
/// punch only under its switch.
#[test]
fn released_items_are_not_taken_over() {
    for item in [Melee(MeleeWeapon::Hatchet), Melee(MeleeWeapon::Sword), Melee(MeleeWeapon::Mace), Melee(MeleeWeapon::RetractableBlade), Claw] {
        let (mut b, mut m) = pair(&[(LOC_RA, item)], &[], 1);
        assert!(m[0].x6_empty() && !armed(&m[0], 1) && !concerns(&b, &m, 0), "{item:?}");
        m[0].melee_weapon[HELD] = MeleeWeapon::Club;
        assert!(!concerns(&b, &m, 0));
        b.switches = EquipmentSwitches::of(BLADE_IN_PUNCH);
        assert_eq!(concerns(&b, &m, 0), m[0].melee_weapon[1] == MeleeWeapon::RetractableBlade);
    }
    for item in [(LOC_RA, Melee(MeleeWeapon::Lance)), (LOC_RA, Melee(MeleeWeapon::VibroSmall)), (LOC_LL, Talons), (LOC_LA, Shield(1))] {
        let (b, m) = pair(&[item], &[], 1);
        assert!(concerns(&b, &m, 0), "{item:?}");
    }
}

#[test]
fn damage_of_the_table() {
    let mut m = unit(&[], 0);
    for (w, by_tons) in [
        (MeleeWeapon::Hatchet, [4, 11, 14, 20]), (MeleeWeapon::Sword, [3, 7, 8, 11]), (MeleeWeapon::Mace, [5, 14, 18, 25]),
        (MeleeWeapon::Lance, [4, 11, 14, 20]), (MeleeWeapon::RetractableBlade, [2, 6, 7, 10]), (MeleeWeapon::VibroSmall, [3, 7, 7, 7]),
        (MeleeWeapon::VibroMedium, [3, 7, 8, 10]), (MeleeWeapon::VibroLarge, [3, 7, 8, 11]),
    ] {
        m.melee_weapon[1] = w;
        for (tons, n) in [20, 55, 70, 100].into_iter().zip(by_tons) {
            m.tonnage = tons;
            (m.has_tsm, m.heat) = (false, 9);
            assert_eq!(m.melee_damage(1), n, "{w:?} {tons}");
            m.has_tsm = true;
            assert_eq!(m.melee_damage(1), 2 * n, "{w:?} {tons} with myomer");
        }
    }
    for (w, n) in [(MeleeWeapon::VibroSmall, 7), (MeleeWeapon::VibroMedium, 10), (MeleeWeapon::VibroLarge, 14)] {
        assert_eq!(weapon_damage(&m, w, true), n);
    }
}

#[test]
fn talons_reading_e7_r6() {
    let mut m = unit(&[(LOC_LL, Talons), (LOC_RL, Talons)], 0);
    assert_eq!((kick_damage(&m, 0), dfa_damage(&m)), (17, 26));
    (m.has_tsm, m.heat) = (true, 9);
    assert_eq!((kick_damage(&m, 0), dfa_damage(&m)), (34, 26), "E7-R6: 33 if the myomer came first");
    m.leg_upper_lower_hits[1] = 1;
    assert_eq!(kick_damage(&m, 0), 17);
    m.leg_upper_lower_hits[1] = 0;
    m.leg_foot_hit[0] = true;
    assert_eq!((kick_damage(&m, 0), kick_damage(&m, 1), m.kick_damage(), dfa_damage(&m)), (22, 34, 34, 17));
}

#[test]
fn front_talons_of_a_quad_do_not_panic() {
    let mut m = unit(&[(LOC_LL, Talons), (LOC_RL, Talons)], 0);
    m.x6_mut().talon = [3, 3];
    assert_eq!(dfa_damage(&m), 26);
    assert!(crit(&mut m, LOC_LA, CritSlot::Talon(2)) && crit(&mut m, LOC_RL, CritSlot::Talon(1)));
    assert_eq!(m.x6().talon, [1, 2]);
    assert_eq!([0, 1, 2, 3].map(|leg| talon(&m, leg)), [true, false, false, true]);
    m.x6_mut().front_leg[1].foot = 1;
    assert_eq!(dfa_damage(&m), 17);
}

/// Core p.81: lance +1, vibroblade -2, a called table +4; no table can be called with a lance.
#[test]
fn target_numbers_of_the_new_weapons() {
    for (w, plain, called) in [(MeleeWeapon::Lance, 6, None), (MeleeWeapon::VibroSmall, 3, Some(7)), (MeleeWeapon::VibroLarge, 3, Some(7))] {
        let (b, m) = pair(&[(LOC_RA, Melee(w))], &[], 1);
        let tn = |table| combat::melee_to_hit_on(&b, &m[0], &m[1], 1, 0, table);
        assert_eq!([PhysTable::Full, PhysTable::Punch, PhysTable::Kick].map(tn), [Some(plain), called, called], "{w:?}");
    }
}

#[test]
fn menu_offers_every_choice() {
    let menu = |a: &[(usize, Part)], t: &[(usize, Part)]| {
        let (mut b, m) = pair(a, t, 1);
        b.switches = EquipmentSwitches::of(BLADE_IN_PUNCH);
        let menu = options(&b, &m[0], &m[1], 0, 1);
        for d in &menu {
            assert_eq!(check(&b, &m[0], &m[1], d), Ok(()), "{d:?}");
            assert!(value(&b, &m[0], &m[1], d).is_finite());
        }
        menu.into_iter().filter(|d| d.physical_twist == 0).collect::<Vec<_>>()
    };
    let swings = |m: &[PhysicalDeclaration]| m.iter().filter(|d| d.kind == PhysicalKind::MeleeRight).map(|d| (d.table, d.x6().active)).collect::<Vec<_>>();
    let all = [PhysTable::Full, PhysTable::Punch, PhysTable::Kick];
    assert_eq!(swings(&menu(&[(LOC_RA, Melee(MeleeWeapon::Hatchet))], &[])), all.map(|t| (t, false)));
    assert_eq!(swings(&menu(&[(LOC_RA, Melee(MeleeWeapon::Lance))], &[])), [(PhysTable::Full, false)]);
    assert_eq!(swings(&menu(&[(LOC_RA, Melee(MeleeWeapon::VibroSmall))], &[])).len(), 6);
    let kicks = |m: &[PhysicalDeclaration]| m.iter().filter(|d| d.kind == PhysicalKind::Kick).map(|d| d.x6().leg).collect::<Vec<_>>();
    assert_eq!(kicks(&menu(&[(LOC_LL, Talons), (LOC_RL, Talons)], &[])), [0]);
    assert_eq!(kicks(&menu(&[(LOC_LL, Talons)], &[])), [1, 2]);
    assert_eq!(kicks(&menu(&[], &[(LOC_LL, Spikes)])), [1, 2]);
    // A location worth the check: the target's guns.
    let blade = menu(&[(LOC_RA, Melee(MeleeWeapon::RetractableBlade))], &[(LOC_RT, Gun(WeaponType::PPC)), (LOC_LT, Gun(WeaponType::PPC))]);
    assert!(blade.iter().any(|d| d.kind == PhysicalKind::PunchRight && *d.x6() == NONE));
    assert!(blade.iter().any(|d| d.kind == PhysicalKind::PunchRight && d.x6().extend[1] != 0 && d.x6().extend[0] == 0));
}

#[test]
fn foreign_choices_are_refused() {
    let (mut b, m) = pair(&[(LOC_RA, Melee(MeleeWeapon::Hatchet)), (LOC_LA, Melee(MeleeWeapon::Lance))], &[], 1);
    b.switches = EquipmentSwitches::of(BLADE_IN_PUNCH);
    for d in [
        attack(PhysicalKind::MeleeRight, PhysicalX6 { active: true, ..NONE }),
        attack(PhysicalKind::MeleeLeft, PhysicalX6 { active: true, ..NONE }),
        attack(PhysicalKind::Club, PhysicalX6 { active: true, ..NONE }),
        attack(PhysicalKind::PunchRight, PhysicalX6 { extend: [0, 1], ..NONE }),
        attack(PhysicalKind::Kick, PhysicalX6 { leg: 3, ..NONE }),
        attack(PhysicalKind::Push, PhysicalX6 { leg: 1, ..NONE }),
    ] {
        assert!(check(&b, &m[0], &m[1], &d).is_err(), "{d:?}");
    }
    assert_eq!(declared_to_hit(&b, &m[0], &m[1], &attack(PhysicalKind::Club, NONE)), None, "no club in hand");
    // The blade in a punch is a choice of its switch.
    let (mut b, m) = pair(&[(LOC_RA, Melee(MeleeWeapon::RetractableBlade))], &[], 1);
    let punch = attack(PhysicalKind::PunchRight, PhysicalX6 { extend: [0, 1], ..NONE });
    assert!(check(&b, &m[0], &m[1], &punch).is_err());
    b.switches = EquipmentSwitches::of(BLADE_IN_PUNCH);
    assert_eq!(check(&b, &m[0], &m[1], &punch), Ok(()));
}

/// Core pp.79, 196: a weapon's hit forces no roll; an activated vibroblade does its own damage and heats, on a miss too.
#[test]
fn a_vibroblade_forces_no_roll_and_takes_its_points() {
    let (mut b, m) = pair(&[(LOC_RA, Melee(MeleeWeapon::VibroMedium))], &[], 1);
    for (active, damage, heat) in [(false, 7, 0), (true, 10, 5)] {
        let (mut hits, mut fell) = (0, 0);
        for seed in 0..300 {
            let after = play(&mut b, &m, attack(PhysicalKind::MeleeRight, PhysicalX6 { active, ..NONE }), seed);
            let lost = points(&m[1]) - points(&after[1]);
            // A critical hit through the armour can take the head off.
            assert!(lost == 0 || lost == damage || after[1].prone || after[1].internal[LOC_HD] == 0, "seed {seed}: {lost}");
            hits += u32::from(lost > 0);
            fell += u32::from(after[1].prone || after[0].prone);
            assert_eq!((points(&after[0]), after[0].weapon_heat_this_turn), (points(&m[0]), heat));
        }
        // Target number 3: 35 of 36.
        assert!(hits >= 280 && fell < 8, "{hits} hits, {fell} falls");
    }
}

#[test]
fn blade_breaks_one_time_in_six() {
    let (mut b, m) = pair(&[(LOC_RA, Melee(MeleeWeapon::RetractableBlade))], &[], 1);
    b.switches = EquipmentSwitches::of(BLADE_IN_PUNCH);
    let punch = attack(PhysicalKind::PunchRight, PhysicalX6 { extend: [0, 255], ..NONE });
    let (mut hits, mut broken) = (0, 0);
    for seed in 0..1200 {
        let after = play(&mut b, &m, punch, seed);
        hits += u32::from(points(&after[1]) < points(&m[1]));
        if after[0].melee_weapon[1] == MeleeWeapon::None {
            broken += 1;
            assert_eq!(after[0].crit_hit[LOC_RA].iter().filter(|&&h| h).count(), 1);
        }
    }
    assert!((hits / 10..=hits / 4).contains(&broken), "{broken} of {hits}");
    let plain = attack(PhysicalKind::PunchRight, NONE);
    assert!((0..300).all(|s| play(&mut b, &m, plain, s)[0].melee_weapon[1] == MeleeWeapon::RetractableBlade));
}

#[test]
fn location_shares_match_the_rolled_tables() {
    let (_, m) = pair(&[], &[], 1);
    for table in [PhysTable::Full, PhysTable::FullRear, PhysTable::Punch, PhysTable::Kick] {
        for arc in [Arc::Front, Arc::Left, Arc::Right, Arc::Rear] {
            let mut want = [0.0f32; 8];
            each_location(&m[0], table, arc, |loc, _, p, _| want[loc] += p);
            assert!((want.iter().sum::<f32>() - 1.0).abs() < 1e-5);
            let (mut rng, mut seen) = (Rng::new(7), [0.0f32; 8]);
            for _ in 0..20_000 {
                seen[combat::roll_physical_location(table, arc, &mut rng).0] += 1.0 / 20_000.0;
            }
            for l in 0..8 {
                assert!((want[l] - seen[l]).abs() < 0.02, "{table:?} {arc:?} {l}: {} {}", want[l], seen[l]);
            }
        }
    }
}

fn charges(b: &Board, m: &[Mech]) -> Vec<MoveCandidate> {
    let mut m = m.to_vec();
    m[1].moved_this_turn = true;
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(b, &m, 0, s, &mut out));
    out.retain(|c| c.run_path.attack() == Some((charge_dfa::CHARGE, 1)));
    out
}

#[test]
fn a_charge_names_one_weapon() {
    let (mut b, m) = pair(&[(LOC_RA, Melee(MeleeWeapon::Lance)), (LOC_CT, Spikes)], &[], 3);
    let menu = charges(&b, &m);
    let of = |w: u8| menu.iter().filter(|c| c.x6().charge_weapon == w).count();
    assert!(of(0) > 0 && of(0) == of(CHARGE_LANCE) && of(0) == of(CHARGE_SPIKES) && menu.len() == 3 * of(0));
    let dealt = |w: u8| {
        let c = menu.iter().find(|c| c.x6().charge_weapon == w).unwrap();
        charge_dfa::forecast(&b, &m, 0, c).unwrap().dealt
    };
    assert!(dealt(CHARGE_LANCE) > dealt(0));
    assert!((dealt(CHARGE_SPIKES) - dealt(0) - 2.0).abs() < 1e-3);
    let mut m2 = m.clone();
    m2[1].moved_this_turn = true;
    let c = *menu.iter().find(|c| c.x6().charge_weapon == CHARGE_SPIKES).unwrap();
    let mut rng = Rng::new(1);
    combat::apply_move(&mut b, &mut m2, 0, c, &mut rng);
    assert!(m2[0].charge.is_some() && m2[0].x6().charge_weapon == CHARGE_SPIKES);
    combat::resolve_physical_phase(&mut b, &mut m2, &[], &mut rng);
    assert_eq!(m2[0].x6().charge_weapon, 0, "the weapon goes with the charge");
    let (b, m) = pair(&[], &[], 3);
    assert!(charges(&b, &m).iter().all(|c| c.x6().charge_weapon == 0));
}

#[test]
fn clubs_beside_a_built_in_weapon_reading_e7_r4() {
    let (mut b, mut m) = pair(&[(LOC_RA, Melee(MeleeWeapon::Lance))], &[], 1);
    b.get_mut(m[0].pos).woods = 1;
    assert_eq!(equipment_rules::findable_club(&b, &m[0]), Some(MeleeWeapon::TreeClub));
    m[0].melee_weapon[HELD] = MeleeWeapon::TreeClub;
    assert_eq!(equipment_rules::findable_club(&b, &m[0]), None);
    let swing = attack(PhysicalKind::Club, NONE);
    assert!(options(&b, &m[0], &m[1], 0, 1).iter().any(|d| d.kind == PhysicalKind::Club));
    let after = (0..50).map(|s| play(&mut b, &m, swing, s)).find(|a| points(&a[1]) < points(&m[1])).expect("a hit");
    assert_eq!(after[0].melee_weapon, [MeleeWeapon::None, MeleeWeapon::Lance, MeleeWeapon::None], "the tree is gone, the lance stays");
}

#[test]
fn spikes_blunt_and_prick() {
    let (mut b, m) = pair(&[], &[(LOC_LL, Spikes), (LOC_RL, Spikes)], 1);
    for (leg, own) in [(1, LOC_LL), (2, LOC_RL)] {
        let kick = attack(PhysicalKind::Kick, PhysicalX6 { leg, ..NONE });
        let after = (0..200).map(|s| play(&mut b, &m, kick, s)).find(|a| points(&a[1]) < points(&m[1]) && !a[1].prone).expect("a hit");
        assert_eq!(points(&m[1]) - points(&after[1]), 7);
        assert_eq!((points(&m[0]) - points(&after[0]), m[0].armor[own] - after[0].armor[own]), (2, 2));
    }
}

/// Core pp.127, 195-196: spikes and a lowered shield work in a breached location, and slots there still take critical hits.
#[test]
fn critical_hits_on_spikes_and_shields_in_a_breached_location() {
    let b = Board::new_flat(17, 17);
    let struck = |m: &Mech, loc: usize, seed: u64| {
        let mut m = *m;
        // A blast of 1 point makes a critical check there and touches neither armour nor shield.
        combat::apply_internal_explosion(&b, &mut m, loc, 1, false, &mut Rng::new(seed));
        m
    };
    for breached in [false, true] {
        let mut m = unit(&[(LOC_LT, Spikes)], 0);
        m.hull_breaches = u8::from(breached) << LOC_LT;
        assert!(spiked(&m, LOC_LT), "p.196");
        let after: Vec<_> = (0..200).map(|s| struck(&m, LOC_LT, s)).filter(|a| a.crit_hit[LOC_LT][0]).collect();
        assert!(!after.is_empty() && after.iter().all(|a| !spiked(a, LOC_LT)), "breached {breached}");

        let mut m = unit(&[(LOC_LA, Shield(2))], 0);
        for slot in [CritSlot::Shoulder, CritSlot::UpperArm, CritSlot::LowerArm, CritSlot::Hand] {
            m.push_crit(LOC_LA, slot);
        }
        m.hull_breaches = u8::from(breached) << LOC_LA;
        let mut seen = [false; 12];
        for a in (0..400).map(|s| struck(&m, LOC_LA, s)).filter(|a| a.internal[LOC_LA] > 0) {
            let (mut da, mut dc) = (5u8, 18u8);
            for k in (0..usize::from(a.crit_counts[LOC_LA])).filter(|&k| a.crit_hit[LOC_LA][k]) {
                seen[k] = true;
                let (x, y) = match a.crits[LOC_LA][k] {
                    CritSlot::Shield(_) => (1, 5),
                    CritSlot::Shoulder => (2, 2),
                    _ => (1, 1),
                };
                (da, dc) = (da - x, dc - y);
            }
            assert_eq!((a.x6().shield_da[0], a.x6().shield_dc[0]), (da, dc), "breached {breached}: {:?}", a.crit_hit[LOC_LA]);
        }
        assert_eq!(seen.iter().filter(|&&s| s).count(), 5, "every slot was struck");
    }
}

/// The items of release 0.1.3 meet spikes and shields through this module too.
#[test]
fn a_hatchet_on_spikes_and_on_a_shield() {
    let none: [(usize, Part); 0] = [];
    let hatchet = [(LOC_RA, Melee(MeleeWeapon::Hatchet))];
    let everywhere: Vec<_> = (0..8).map(|l| (l, Spikes)).collect();
    for (target, taken) in [(&none[..], 11), (&everywhere[..], 7)] {
        let (mut b, m) = pair(&hatchet, target, 1);
        let swing = attack(PhysicalKind::MeleeRight, NONE);
        let hits: Vec<_> = (0..200).map(|s| play(&mut b, &m, swing, s))
            .filter(|a| points(&a[1]) < points(&m[1]) && a[1].internal == m[1].internal && !a[1].prone).collect();
        assert!(hits.len() > 100 && hits.iter().all(|a| points(&m[1]) - points(&a[1]) == taken));
        assert!(hits.iter().all(|a| points(&a[0]) == points(&m[0])), "p.196: nothing back to a weapon");
    }
}

#[test]
fn shields_take_their_share() {
    let (mut b, mut m) = pair(&[(LOC_RT, Gun(WeaponType::PPC))], &[(LOC_LA, Shield(1))], 4);
    let shot = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
    for raised in [0, 1] {
        m[1].x6_mut().shield_raised = raised;
        for seed in 0..200 {
            let mut after = m.clone();
            combat::resolve_weapon_phase(&mut b, &mut after, &[shot], &mut Rng::new(seed));
            let lost: Vec<u32> = (0..11).map(|l| u32::from(m[1].armor[l] - after[1].armor[l])).collect();
            if after[1].prone {
                continue;
            }
            let Some(loc) = lost.iter().position(|&n| n > 0) else { continue };
            let covered = loc == LOC_LA || raised == 1 && matches!(loc, LOC_CT | LOC_LT | LOC_LL);
            let worn = 11 - after[1].x6().shield_dc[0];
            // E7-R13: a through-armour result does not go to the shield.
            assert!(worn == u8::from(covered), "seed {seed}: location {loc}, raised {raised}, worn {worn}");
            assert_eq!(after[1].damage_taken_this_phase, if covered { 7 } else { 10 });
        }
    }
}

#[test]
fn a_raised_shield_bars_and_costs_mp() {
    let (b, mut m) = pair(&[(LOC_LA, Shield(3)), (LOC_RA, Gun(WeaponType::MediumLaser)), (LOC_CT, Gun(WeaponType::MediumLaser))], &[], 1);
    assert_eq!((m[0].effective_walk_mp(), m[0].punch_damage(0)), (4, 9));
    let kinds = |m: &[Mech]| options(&b, &m[0], &m[1], 0, 1).into_iter().map(|d| d.kind).collect::<Vec<_>>();
    assert!(kinds(&m).contains(&PhysicalKind::PunchBoth));
    m[0].x6_mut().shield_raised = 1;
    assert!(kinds(&m).iter().all(|k| matches!(k, PhysicalKind::Kick | PhysicalKind::PunchRight)));
    assert!(combat::kick_to_hit_with_leg(&b, &m[0], &m[1], 0).is_none() && combat::kick_to_hit_with_leg(&b, &m[0], &m[1], 1).is_some());
    let ready: Vec<bool> = (0..2).map(|w| m[0].weapon_ready(w)).collect();
    assert_eq!(ready, m[0].weapons[..2].iter().map(|w| usize::from(w.loc) == LOC_RA).collect::<Vec<_>>());
    for _ in 0..5 {
        crit(&mut m[0], LOC_LA, CritSlot::Shield(0));
    }
    assert!(!shield(&m[0], 0));
    assert_eq!(m[0].effective_walk_mp(), 5);
}

#[test]
fn bots_raise_a_shield_only_when_it_pays() {
    // Three PPCs against a unit that can shoot nothing.
    let (b, mut m) = pair(&[(LOC_RT, Gun(WeaponType::PPC)); 3], &[(LOC_LA, Shield(3))], 5);
    steps6::run(Step::Ranged, &b, &mut m, 0, &mut Shared);
    assert_eq!(m[1].x6().shield_raised, 1);
    combat::end_attack_phase(&mut m);
    assert_eq!(m[1].x6().shield_raised, 0);
    steps6::run(Step::Movement, &b, &mut m, 0, &mut Shared);
    assert_eq!(m[1].x6().shield_raised, 0, "nothing to gain while moving");
    // Its own guns are worth more than what a harmless enemy can do.
    let bearer = [(LOC_LA, Shield(3)), (LOC_LT, Gun(WeaponType::PPC)), (LOC_LT, Gun(WeaponType::PPC))];
    let (b, mut m) = pair(&[(LOC_RT, Gun(WeaponType::SmallLaser))], &bearer, 3);
    steps6::run(Step::Ranged, &b, &mut m, 0, &mut Shared);
    assert_eq!(m[1].x6().shield_raised, 0);
}

#[test]
fn bots_choose_and_the_ledger_accepts() {
    for items in [
        &[(LOC_RA, Melee(MeleeWeapon::Hatchet))][..], &[(LOC_LA, Melee(MeleeWeapon::Mace))], &[(LOC_RA, Melee(MeleeWeapon::Lance))],
        &[(LOC_RA, Claw), (LOC_LA, Claw)], &[(LOC_RA, Melee(MeleeWeapon::RetractableBlade))], &[(LOC_RA, Melee(MeleeWeapon::VibroLarge))],
        &[(LOC_LL, Talons)], &[(LOC_LA, Shield(2))],
    ] {
        for facing in [0, 1, 5] {
            let (mut b, mut m) = pair(items, &[(LOC_RT, Spikes)], 1);
            b.switches = EquipmentSwitches::of(BLADE_IN_PUNCH);
            m[0].facing = facing;
            let (d, v) = bot::best_physical(&b, &m, 0);
            assert!(d.kind != PhysicalKind::None && v > 0.0, "{items:?} facing {facing}");
            assert_eq!(check(&b, &m[0], &m[1], &d), Ok(()));
            let played = phase_history::physical_continuation(&mut b, &mut m, 0, &mut Rng::new(3)).unwrap_or_else(|e| panic!("{items:?}: {e}"));
            assert_eq!(played.len(), 2);
            assert!(alternating_turns::physical_key(&d).contains(&format!("{:?}", d.kind)));
        }
    }
}

#[test]
fn the_fire_planner_frees_the_weapon_arm_alone() {
    let (b, mut m) = pair(&[(LOC_RA, Melee(MeleeWeapon::Lance)), (LOC_RA, Gun(WeaponType::SmallLaser)), (LOC_LA, Gun(WeaponType::LargeLaser))], &[], 1);
    // The arm with the lance may punch too (Core p.82), and both fists do more than the lance: only a gun worth more than that
    // difference keeps the left arm firing. A medium laser is worth less.
    m[0].leg_hip_hit[0] = true; // no kick, which would leave both arms free to fire
    let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 0b11, ..WeaponDeclaration::hold(0) };
    bot::free_arms_for_physical(&b, &m, &mut d);
    let kept: Vec<usize> = (0..2).filter(|w| d.weapon_mask & (1 << w) != 0).map(|w| usize::from(m[0].weapons[w].loc)).collect();
    let best = [[true, false], [false, true], [false; 2]].map(|fired| { let mut n = m.clone(); n[0].arm_fired_this_turn = fired; let (d, v) = bot::best_physical(&b, &n, 0); (d.kind, v) });
    assert_eq!(kept, [LOC_LA], "the lance's arm holds fire, the other shoots: {best:?}");
}

/// Core p.196. The vibroblade itself supplies the activation choice.
#[test]
fn review_vibroblade_alone() {
    let (b, ms) = pair(&[(LOC_RA, Melee(MeleeWeapon::VibroLarge))], &[], 1);
    assert!(ms.iter().all(Mech::x6_empty));
    let (d, _) = bot::best_physical(&b, &ms, 0);
    assert!(d.x6().active, "{d:?}");
    assert_eq!(check(&b, &ms[0], &ms[1], &d), Ok(()));
}
