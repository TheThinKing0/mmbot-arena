//! What the second reader of all Mek groups found on 28 December 2026, on the stock sheets it named. The numbers come from
//! TaserEffects, TSEMPHandler, CoreRulesExplosions, RifleWeaponHandler and MtfFile of the patched game.
use crate::combat::{resolve_weapon_phase, weapon_to_hit, WeaponDeclaration};
use crate::hex::{Board, Coord};
use crate::mech::*;
use crate::mek_c::{on_hit, pulse, taser, Status};
use crate::rng::Rng;

fn design(file: &str, id: u8) -> Mech {
    let root = std::path::PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap());
    let mut m = crate::unit_file::parse(&std::fs::read_to_string(root.join(file)).unwrap(), id, id).unwrap();
    m.pos = Coord::new(5, 5);
    m
}

const STRONG_ARM: &str = "TRO Irregulars/StrongArm SC CV-M ConstructionMech MOD.mtf";
const PATRON: &str = "3075/Patron PTN-1 LoaderMech.mtf";
const RAVEN: &str = "3039u/Raven RVN-1X.mtf";
const OMEGA: &str = "Jihad Final Reckoning/OMEGA SHP-4X.mtf";

fn dice(total: u8) -> Rng {
    (1..100_000).map(Rng::new).find(|r| r.clone().roll_2d6() == total).unwrap()
}

#[test]
fn a_taser_stops_an_industrial_mek_for_four_turns_on_eight() {
    for (file, need, turns) in [(STRONG_ARM, 8, 4), (RAVEN, 11, 3)] {
        for roll in 2..=12 {
            let mut m = design(file, 0);
            taser(&mut m, 0, &mut dice(roll));
            let s = m.x6().status();
            let stopped = roll >= need;
            assert_eq!((m.shutdown, s.taser_lock, s.taser_turns), (stopped, if stopped { turns } else { 0 }, if stopped { 0 } else { turns }), "{file} {roll}");
            for left in (0..turns).rev() {
                crate::mek_c::next_round(&mut m);
                let s = m.x6().status();
                assert_eq!(s.taser_lock.max(s.taser_turns), left);
                assert_eq!(s.taser_penalty, if stopped || left == 0 { 0 } else { 2 });
            }
        }
    }
    // The other fields and flags of the word stay.
    let mut m = design(STRONG_ARM, 0);
    let all = Status { tsemp_effect: 1, tsemp_fired: true, tsemp_hits: 4, taser_lock: 4, taser_turns: 4, taser_penalty: 2, taser_heat: true };
    let mut x = m.x6_mut();
    x.set_status(all);
    let s = x.status();
    assert_eq!((s.tsemp_effect, s.tsemp_fired, s.tsemp_hits, s.taser_lock, s.taser_turns, s.taser_penalty), (1, true, 4, 4, 4, 2));
    assert!(!x.drone_os() && !x.drape());
}

#[test]
fn a_tsemp_pulse_asks_for_the_chassis_and_the_engine() {
    // Shutdown and interference numbers of the first hit: BattleMek 9 and 7, IndustrialMek 8 and 6, one harder with an ICE.
    let marco = "Operation Klondike/Marco MR-8E.mtf";
    for (file, change) in [(RAVEN, 0), (PATRON, 1), (STRONG_ARM, 1), (marco, 1)] {
        let m = design(file, 0);
        let change = if m.x6().drive() == crate::industrial::ICE { change - 1 } else { change };
        assert_eq!(m.x6().industrial(), file != RAVEN);
        for roll in 2..=12 {
            let mut m = m;
            pulse(&mut m, &mut dice(roll));
            let effect = match i32::from(roll) + change { 9.. => 2, 7..=8 => 1, _ => 0 };
            assert_eq!(m.x6().status().tsemp_effect, effect, "{file} {roll}");
        }
    }
    assert_ne!(design(PATRON, 0).x6().drive(), crate::industrial::ICE);
}

#[test]
fn the_price_of_an_electromagnetic_hit_follows_the_chassis() {
    let shooter = design(RAVEN, 0);
    let worker = design(PATRON, 1);
    // The same sheet, taken for a BattleMek.
    let mut fighter = worker;
    fighter.x6_mut().set_industrial(false);
    let mut stalling = worker;
    stalling.x6_mut().set_drive(crate::industrial::ICE);
    let price = |t: &Mech, w| on_hit(w, &shooter, t).unwrap();
    for w in [WeaponType::MekTaser, WeaponType::Tsemp] {
        assert!(price(&worker, w) > 1.2 * price(&fighter, w), "{w:?}");
    }
    assert!((price(&stalling, WeaponType::Tsemp) - price(&fighter, WeaponType::Tsemp)).abs() < 1e-4);
    assert_eq!(price(&design(OMEGA, 1), WeaponType::MekTaser), 0.0);
}

#[test]
fn a_taser_leaves_a_superheavy_alone() {
    let b = Board::new_flat(12, 12);
    let mut a = design("Urbanfest/UrbanKnight UM-DKX.mtf", 0);
    let w = (0..a.num_weapons as usize).find(|&w| a.weapons[w].wtype == WeaponType::MekTaser).unwrap();
    a.gunnery = 0;
    for (file, hurt) in [(OMEGA, false), (STRONG_ARM, true)] {
        let mut t = design(file, 1);
        t.pos = Coord::new(5, 4);
        let armour = t.total_armor();
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 1 << w);
        let mut hits = 0;
        for seed in 0..40 {
            let mut ms = [a, t];
            resolve_weapon_phase(&mut b.clone(), &mut ms, &[d], &mut Rng::new(seed));
            hits += u32::from(ms[1].total_armor() < armour);
            assert!(hurt || !crate::mek_c::disrupted(&ms[1]) && !ms[1].shutdown, "{file} {seed}");
        }
        assert_eq!(hits > 0, hurt, "{file}");
    }
}

#[test]
fn a_superheavys_weapon_explodes_for_the_slots_it_fills() {
    // Core p.240: Gauss 7 slots in 4, improved heavy Gauss 11 in 6, TSEMP 5 in 3.
    for (file, gun, points) in [(OMEGA, WeaponType::GaussRifle, 8), ("3145/Republic/Ares ARS-V1 Hera.mtf", WeaponType::ImprovedHeavyGaussRifle, 12),
        ("3145/Republic/Poseidon PSD-V2.mtf", WeaponType::Tsemp, 6), ("3050U/Atlas AS7-K.mtf", WeaponType::GaussRifle, 14)] {
        let m = design(file, 0);
        let w = (0..m.num_weapons as usize).find(|&w| m.weapons[w].wtype == gun).unwrap_or_else(|| panic!("{file}"));
        assert_eq!(crate::table6::blast(&m, w), points, "{file}");
    }
}

/// MegaMek reads the plain name "LRM 10" of a mixed file as the Inner Sphere launcher of two slots, on a Clan chassis too.
#[test]
fn a_plain_name_in_a_mixed_file_is_inner_sphere() {
    let m = design("Jihad Secrets/Pulverizer PUL-2V.mtf", 0);
    assert_eq!(m.num_weapons, 4);
    let w = (0..4).find(|&w| m.weapons[w].wtype == WeaponType::LRM10).unwrap();
    assert!(m.weapon_ready(w) && crate::fire6::rounds(&m, w) == 12);
}

#[test]
fn a_rifle_loses_nothing_to_commercial_armour() {
    let s = WeaponSpec { is_rifle: true, ..WeaponType::AC5.spec() };
    let mut m = design(PATRON, 0);
    let damage = |m: &Mech| crate::special6::rifle_damage(&s, m, LOC_CT, false, 6);
    m.x6_mut().set_commercial(false);
    assert_eq!(damage(&m), 3);
    m.x6_mut().set_commercial(true);
    assert_eq!(damage(&m), 6);
}

#[test]
fn a_structure_volley_turns_both_shoulders_before_it_is_committed() {
    use crate::{alternating_turns as turns, bldcalc6, bldfire6, fire_smoke, phase_history};
    let mut board = Board::new_flat(16, 17);
    let hex = Coord::new(5, 12);
    *board.bld_mut(hex) = crate::x6::Bld { class: crate::bld6::HARDENED, levels: 2, ..Default::default() };
    let mut a = design("XTRs/Steiner/Stiletto STO-6X.mtf", 0);
    (a.pos, a.facing, a.gunnery) = (Coord::new(7, 15), 2, 3);
    let mut units = [a, design(PATRON, 1)];
    turns::blind::enable();
    turns::clear();
    let shots: Vec<_> = (0..4).map(|w_idx| fire_smoke::HexAttack {
        attacker: 0, w_idx, hex, secondary: false, twist: 0,
        x6: crate::x6::HexAttackX6 { kind: bldfire6::AT_BUILDING, ..Default::default() },
    }).collect();
    bldcalc6::choose(0, shots.clone());
    let d = phase_history::publish(&board, &mut units, WeaponDeclaration::hold(0), &[], crate::equipment_rules::BinPolicy::Drain);
    assert_eq!(turns::hex_attacks(), shots);
    crate::combat::resolve_declared_weapon_phase(&mut board, &mut units, &[d], &mut Rng::new(7));
    assert_eq!(fire_smoke::last_attacks(), shots);
    assert!((0..4).all(|w| crate::mek_turrets::in_current_arc(&units[0], w, 0, hex)));
    turns::clear();
    crate::game_rules::set_options(None);
}

/// Stiletto: both shoulders turn. The left guns fire ahead, the right ones behind, so both targets lie in a primary arc
/// (ComputeArc.isInPrimaryArc): the one named first is the primary target, the other costs +1 (Core p.64).
#[test]
fn a_target_under_a_turned_turret_is_in_the_forward_arc() {
    let b = Board::new_flat(14, 14);
    let mut a = design("ProtoTypes/Stiletto STO-6S.mtf", 0);
    (a.pos, a.facing, a.gunnery) = (Coord::new(6, 7), 0, 4);
    let mut near = design(PATRON, 1);
    near.pos = Coord::new(6, 5);
    let mut behind = design(PATRON, 2);
    (behind.team, behind.pos) = (1, Coord::new(6, 9));
    // Enough armour everywhere for the whole of each hit.
    (near.armor, behind.armor) = ([90; 11], [90; 11]);
    let ms = [a, near, behind];
    let guns = |loc| (0..a.num_weapons).filter(|&w| a.weapons[w as usize].loc as usize == loc).fold(0u32, |x, w| x | 1 << w);
    let (ahead, back) = (guns(LOC_LT), guns(LOC_RT));
    crate::alternating_turns::blind::enable();
    for (first, second, one, two) in [(1, 2, ahead, back), (2, 1, back, ahead)] {
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask, d.secondary_target_idx, d.secondary_weapon_mask) = (first, one, Some(second), two);
        crate::mek_turrets::settle(&ms, &mut d);
        assert!(crate::mek_turrets::front(&a, &d, behind.pos) && !crate::quad6::in_forward_arc(&a, d.posture(), behind.pos));
        let mut dealt = [0u32; 3];
        for seed in 0..4000 {
            let mut after = ms;
            resolve_weapon_phase(&mut b.clone(), &mut after, &[d], &mut Rng::new(seed));
            for t in [1, 2] { dealt[t] += u32::from(ms[t].total_armor()) - u32::from(after[t].total_armor()); }
        }
        for (t, mask, more) in [(first, one, 0), (second, two, 1)] {
            let tn = weapon_to_hit(&b, &a, &ms[t], mask.trailing_zeros() as usize, d.posture(), false).unwrap().0 + more;
            let expected = 10.0 * crate::combat::prob_2d6(tn);
            // What the planner reads from the declaration, then what the resolution does.
            let fire = crate::alternating_turns::incoming_declared(&b, &ms, &[d], t);
            assert!((fire.damage - expected).abs() < 0.01, "{t} at {tn}: {} for {expected}", fire.damage);
            assert!((dealt[t] as f32 / 4000.0 - expected).abs() < 0.25, "{t} at {tn}: {} for {expected}", dealt[t] as f32 / 4000.0);
        }
    }
    crate::game_rules::set_options(None);
}

/// Core pp.77, 240, as BigLevelsTest.java has it for the game: for a target -3 to 3 levels from the attacker, ordinary or superheavy,
/// the table of a punch, a kick and a club, or none. The target numbers differ only by +1 for a superheavy attacker, -1 for such a
/// target and -2 for a prone one. A push stays on one level.
#[test]
fn levels_and_tables_of_superheavies() {
    use crate::combat::{physical_table, PhysTable as T, PhysicalKind as K};
    let (n, p, k, f) = (None, Some(T::Punch), Some(T::Kick), Some(T::Full));
    let book = |big: bool, prone: bool| match (big, prone) {
        (false, false) => [[n, n, n, p, k, n, n], [n, n, p, k, n, n, n], [n, n, p, f, k, n, n]],
        (false, true) => [[n, n, n, n, p, n, n], [n, n, n, f, n, n, n], [n, n, n, f, f, n, n]],
        (true, false) => [[n, n, p, p, k, n, n], [n, p, k, k, n, n, n], [n, p, f, f, k, n, n]],
        (true, true) => [[n, n, p, n, p, n, n], [n, n, f, f, n, n, n], [n, n, f, f, f, n, n]],
    };
    let load = |big, id| {
        let mut m = design(if big { "3145/NTNU RS/NTNU/Omega SHP-5R.mtf" } else { "3039u/Quickdraw QKD-4G.mtf" }, id);
        (m.arm_has_hand, m.arm_has_lower, m.piloting, m.facing) = ([true; 2], [true; 2], 5, 0);
        m
    };
    for big_attacker in [false, true] { for big_target in [false, true] { for prone in [false, true] { for d in -3i8..=3 {
        let mut b = Board::new_flat(8, 8);
        let (a, mut t) = (load(big_attacker, 0), load(big_target, 1));
        t.pos = a.pos.neighbor(0);
        t.prone = prone;
        b.get_mut(a.pos).elevation = 3;
        b.get_mut(t.pos).elevation = 3 + d;
        let base = 5 - 1 + i32::from(big_attacker) - i32::from(big_target) - 2 * i32::from(prone);
        let hits = [(crate::combat::punch_to_hit(&b, &a, &t, 0), K::PunchLeft), (crate::combat::kick_to_hit(&b, &a, &t), K::Kick),
            (crate::equipment_rules::club_to_hit(&b, &a, &t, 0), K::Club)];
        for ((hit, kind), row) in hits.into_iter().zip(book(big_target, prone)) {
            let table = hit.map(|_| physical_table(&b, &a, &t, kind));
            assert_eq!(table, row[(d + 3) as usize], "{kind:?} level {d}, superheavy {big_attacker} at {big_target}, prone {prone}");
            assert!(hit.is_none_or(|tn| tn == base), "{kind:?} level {d}: {hit:?} for {base}");
        }
        assert_eq!(crate::displace::push_to_hit(&b, &a, &t), (!prone && d == 0).then_some(base));
    }}}}
}

/// ClubAttackAction.hasHitTableChoice (Core p.81): the hit table is chosen with a hatchet, sword, mace or blade, never with a tool.
#[test]
fn a_tool_leaves_no_choice_of_the_hit_table() {
    use crate::combat::{melee_to_hit_on, PhysTable};
    let b = Board::new_flat(10, 10);
    let mut t = design(PATRON, 1);
    t.pos = Coord::new(5, 4);
    for (file, choice) in [("TRO Irregulars/Harvester HVR-199 AgroMech.mtf", false), ("3039u/Hatchetman HCT-3F.mtf", true)] {
        let mut a = design(file, 0);
        (a.facing, a.piloting) = (0, 2);
        let arm = (0..2).find(|&k| a.melee_weapon[k] != MeleeWeapon::None).unwrap();
        let hit = |table| melee_to_hit_on(&b, &a, &t, arm, 0, table);
        assert!(hit(PhysTable::Full).is_some(), "{file}");
        for table in [PhysTable::Punch, PhysTable::Kick] {
            assert_eq!(hit(table), hit(PhysTable::Full).filter(|_| choice).map(|tn| tn + 4), "{file}");
        }
    }
}

/// Core p.240 and fix 0965: woods two levels tall cover a superheavy as others, standing or prone; one level covers only a prone Mek
/// of ordinary height. The same modifier for a shot and a kick.
#[test]
fn woods_cover_a_superheavy() {
    let mut a = design(RAVEN, 0);
    a.facing = 0;
    let w = (0..a.num_weapons as usize).find(|&w| a.weapons[w].wtype.is_energy()).unwrap();
    for (file, big) in [(OMEGA, true), ("3039u/Quickdraw QKD-4G.mtf", false)] { for prone in [false, true] { for low in [false, true] {
        let mut t = design(file, 1);
        t.pos = a.pos.neighbor(0);
        t.prone = prone;
        let numbers = |woods: u8| {
            let mut b = Board::new_flat(10, 10);
            let hex = b.get_mut(t.pos);
            (hex.woods, hex.low) = (woods, low);
            (weapon_to_hit(&b, &a, &t, w, 0, false).unwrap().0, crate::combat::kick_to_hit(&b, &a, &t).unwrap())
        };
        let (shot, kick) = numbers(0);
        for woods in 1..=2 {
            let more = if !low || prone && !big { i32::from(woods) } else { 0 };
            assert_eq!(numbers(woods), (shot + more, kick + more), "{file} prone {prone} low {low} woods {woods}");
        }
    }}}
}
