// Independent review of batch three (distribution/release1/REVIEW_BATCH_THREE_2026-12-23.md). Each test shows
// a finding there, now fixed; `print_new_designs` lists every item of the designs in the file NEW_DESIGNS.
use crate::combat::*;
use crate::hex::Coord;
use crate::mech::*;
use crate::new_design_checks::{duel, plain, played, read};
use crate::rng::Rng;
use WeaponType::*;

fn swing(kind: PhysicalKind, table: PhysTable) -> PhysicalDeclaration {
    PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind, physical_twist: 0, table, x6: Default::default() }
}

fn armed(put: &[(usize, &'static str, usize)]) -> Mech {
    let mut all = vec![];
    for l in [LOC_LA, LOC_RA] {
        all.extend([(l, "Lower Arm Actuator", 1), (l, "Hand Actuator", 1)]);
    }
    all.extend(put);
    read(&[], &all).unwrap()
}

/// Core p.77: behind the partial cover of Depth 1 water only a leg hit that does NOT use the Kick Location Table is
/// ignored. Both Meks stand in Depth 1; the hatchet calls the Kick table, and half its 11 points must land on a leg.
#[test]
fn a_called_kick_table_strikes_legs_in_water() {
    let (mut b, ms) = duel(armed(&[(LOC_RA, "Hatchet", 4)]), plain(), 1);
    for m in &ms {
        b.get_mut(m.pos).water = 1;
    }
    let (mut hits, mut lost) = (0, 0u32);
    for seed in 0..300 {
        let tn = melee_to_hit_on(&b, &ms[0], &ms[1], 1, 0, PhysTable::Kick).unwrap();
        hits += i32::from(i32::from(Rng::new(seed).roll_2d6()) >= tn);
        let mut after = ms.clone();
        resolve_physical_phase(&mut b, &mut after, &[swing(PhysicalKind::MeleeRight, PhysTable::Kick)], &mut Rng::new(seed));
        lost += after[0].total_damage_dealt;
    }
    assert!(hits > 0 && lost > 0, "{hits} hits, {lost} points");
}

/// Core pp.186, 200: hostile ECM takes the +2 of an ATM. The resolver does; `guidance::cluster_mod`, which the estimates of
/// aimed shots, incoming fire, spotting and freed arms read, must agree.
#[test]
fn the_estimate_of_an_atm_under_ecm() {
    let m = read(&[], &[(LOC_RT, "CLATM12", 5), (LOC_LT, "Clan Ammo ATM-12", 1)]).unwrap();
    let (b, mut ms) = duel(m, plain(), 5);
    ms[1].has_ecm = true;
    ms[1].crits[LOC_LT][0] = CritSlot::ECM;
    assert!(is_under_enemy_ecm(&b, &ms, 0, ms[1].pos));
    let (clear, jammed) = (expected_cluster_hits(12, 2), expected_cluster_hits(12, 0));
    println!("ATM 12 mean missiles {clear} clear, {jammed} jammed");
    assert_eq!(crate::guidance::cluster_mod(&b, &ms, &ms[0], 0, &ms[1], false), 0);
}

/// Core p.82: a swing bars only the weapons of its own arm. A target one level up cannot be kicked; the arm without the
/// hatchet must keep firing.
#[test]
fn a_swing_frees_only_its_own_arm() {
    let a = armed(&[(LOC_RA, "Hatchet", 4), (LOC_RA, "Small Laser", 1), (LOC_LA, "Medium Laser", 1)]);
    let (mut b, mut ms) = duel(a, plain(), 1);
    b.get_mut(ms[1].pos).elevation = 1;
    ms[0].piloting = 3;
    let mut d = WeaponDeclaration::hold(0);
    (d.target_idx, d.weapon_mask) = (1, 0b11);
    let names: Vec<_> = (0..2).map(|w| (w, ms[0].weapons[w].wtype, ms[0].weapons[w].loc)).collect();
    crate::bot::free_arms_for_physical(&b, &ms, &mut d);
    println!("{names:?} left {:b}", d.weapon_mask);
    let medium = (0..2).find(|&w| ms[0].weapons[w].wtype == MediumLaser).unwrap();
    assert_ne!(d.weapon_mask, 3, "the hatchet is worth more than a small laser");
    assert_ne!(d.weapon_mask >> medium & 1, 0, "the left arm's medium laser was given up for a swing of the right arm");
}

/// And the other way: the swing must not be given up because the other arm's guns are worth more than it.
#[test]
fn guns_of_the_other_arm_do_not_forbid_a_swing() {
    let a = armed(&[(LOC_RA, "Hatchet", 4), (LOC_RA, "Small Laser", 1), (LOC_LA, "PPC", 3), (LOC_LA, "PPC", 3)]);
    let (mut b, mut ms) = duel(a, plain(), 1);
    b.get_mut(ms[1].pos).elevation = 1;
    ms[0].gunnery = 1;
    ms[0].piloting = 3;
    let mut d = WeaponDeclaration::hold(0);
    (d.target_idx, d.weapon_mask) = (1, 0b111);
    crate::bot::free_arms_for_physical(&b, &ms, &mut d);
    let small = (0..3).find(|&w| ms[0].weapons[w].wtype == SmallLaser).unwrap();
    assert_eq!(d.weapon_mask >> small & 1, 0, "a small laser kept the hatchet from an 11-point swing");
}

/// Worth of loads against a target whose only working item in the weapon list does no damage.
#[test]
fn the_worth_of_a_target_with_only_tag_left() {
    let unarmed = read(&[], &[(LOC_RT, "ISTAG", 1), (LOC_RT, "Medium Laser", 1)]).unwrap();
    let worth = |t: &Mech| crate::load_worth::Worth::new(t, crate::los::Arc::Front, crate::loads::COUNTED).of(LB10X, false);
    let mut t = unarmed;
    let laser = (0..2).find(|&w| t.weapons[w].wtype == MediumLaser).unwrap();
    for m in [&mut t] {
        m.armor = [0; 11];
        m.weapons[laser].destroyed = true;
    }
    let mut none = t;
    none.weapons.iter_mut().for_each(|w| w.destroyed = true);
    let (tag, bare) = (worth(&t), worth(&none));
    println!("TAG left {tag}, nothing left {bare}");
    assert!(tag.is_finite() && tag < 1.5 * bare, "{tag} against {bare}");
}

/// Three plasma cannons at one target: the outside heat of a turn is capped at 15 (Core p.103), so their joint worth is less
/// than three times one.
#[test]
fn heat_of_several_plasma_weapons() {
    let hot = read(&[], &[(LOC_RT, "PPC", 3), (LOC_LT, "PPC", 3), (LOC_RA, "Medium Laser", 1)]).unwrap();
    let b = crate::hex::Board::new_flat(13, 30);
    let at = |out: u8| { let mut t = hot; t.outside_heat = out; crate::heat_worth::of(&b, ClanPlasmaCannon, &t) };
    println!("cannon after 0, 7, 14, 15 points: {} {} {} {}", at(0), at(7), at(14), at(15));
    let mut cold = hot;
    cold.heat = 0;
    println!("rifle {} on a warm target", crate::heat_worth::of(&b, PlasmaRifle, &cold));
}

/// Values for the page: the attack chosen by tonnage, skill and target.
#[test]
fn print_physical_choices() {
    for (name, slots) in [("Hatchet", 4), ("Sword", 4), ("Mace", 5), ("Retractable Blade", 4), ("ISClaw", 4)] {
        for pilot in [3u8, 5, 7] {
            for prone in [false, true] {
                let (b, mut ms) = duel(armed(&[(LOC_RA, name, slots)]), plain(), 1);
                ms[0].piloting = pilot;
                ms[1].prone = prone;
                let d = crate::bot::choose_physical_declaration(&b, &ms, 0);
                println!("{name} P{pilot} prone {prone}: {:?} {:?}", d.kind, d.table);
            }
        }
    }
}

/// Every item of the designs that batch three added, with the number of designs and what the import makes of it.
#[test]
#[ignore]
fn print_new_designs() {
    let new: std::collections::HashSet<String> = std::fs::read_to_string(std::env::var("NEW_DESIGNS").unwrap()).unwrap()
        .lines().skip(1).map(|l| l.split('\t').nth(1).unwrap().to_string()).collect();
    let root = std::env::var("BOT_TEST_MEKS").unwrap();
    let (mut items, mut heads) = (std::collections::BTreeMap::<String, usize>::new(), std::collections::BTreeMap::<String, usize>::new());
    let mut n = 0;
    for (file, m) in played() {
        let rel = file.replace('\\', "/").trim_start_matches(&root.replace('\\', "/")).trim_start_matches('/').to_string();
        if !new.contains(&rel) {
            continue;
        }
        n += 1;
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        let (mut weapons, mut listed, mut bins) = (0usize, 0usize, 0usize);
        let mut place = String::new();
        let mut seen = std::collections::BTreeSet::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() { place.clear(); continue; }
            if ["Left Arm:", "Right Arm:", "Left Torso:", "Right Torso:", "Center Torso:", "Head:", "Left Leg:", "Right Leg:"].contains(&line) {
                place = line.into();
                continue;
            }
            if !place.is_empty() {
                if line.to_lowercase().contains("ammo") { bins += 1; }
                seen.insert(line.to_lowercase());
            } else if let Some((k, v)) = line.split_once(':') {
                let k = k.to_lowercase();
                if k == "weapons" { listed = v.trim().parse().unwrap_or(0); }
                if ["config", "techbase", "engine", "structure", "myomer", "cockpit", "gyro", "heat sinks", "armor", "ejection", "nocrit", "clanname"].contains(&k.as_str())
                    || !["chassis", "model", "mul id", "era", "source", "rules level", "role", "quirk", "weaponquirk", "mass", "walk mp", "jump mp", "weapons"].contains(&k.as_str())
                        && !k.contains("armor") && v.len() < 60 {
                    let v = if k == "heat sinks" || k == "engine" { v.trim().split_once(' ').map_or(v, |x| x.1) } else { v };
                    *heads.entry(format!("{k}: {}", v.trim())).or_default() += 1;
                }
            }
        }
        weapons += m.num_weapons as usize;
        let own = m.num_ammo as usize;
        if own != bins { println!("BINS {rel}: {own} of {bins}"); }
        let known = weapons + (0..2).filter(|&a| m.melee_weapon[a] != MeleeWeapon::None).count() + m.claw.iter().filter(|c| **c).count() + usize::from(m.num_ams());
        if listed != 0 && known != listed { println!("COUNT {rel}: {known} of {listed}"); }
        for s in seen { *items.entry(s).or_default() += 1; }
        for w in &m.weapons[..weapons] {
            let s = w.wtype.spec();
            let bin = m.ammo[..own].iter().any(|b| b.wtype == w.wtype || w.wtype.loads().contains(&b.wtype));
            if s.uses_ammo && !bin { println!("NOAMMO {rel}: {:?}", w.wtype); }
        }
        for b in &m.ammo[..own] {
            if !b.wtype.is_ams_ammo() && !m.weapons[..weapons].iter().any(|w| w.wtype == b.wtype || w.wtype.loads().contains(&b.wtype)) {
                println!("ORPHAN {rel}: {:?}", b.wtype);
            }
        }
        for (loc, crits) in m.crits.iter().enumerate() {
            for c in crits { if matches!(c, CritSlot::ArtemisV(255) | CritSlot::ArtemisIV(255)) { println!("UNLINKED {rel} {loc}"); } }
        }
    }
    println!("{n} designs of {}", new.len());
    for (k, v) in items { println!("ITEM {v}\t{k}"); }
    for (k, v) in heads { println!("HEAD {v}\t{k}"); }
}

/// Loki (Hellbringer) D carries four plasma cannons. Each is valued as if it were the only one, but a turn's outside heat ends
/// at 15 (Core p.103). Compares what the bot fires with the joint worth of one to four hits.
#[test]
fn four_plasma_cannons_on_one_target() {
    let cannon = |l| (l, "CLPlasmaCannon", 1);
    let m = read(&[("heat sinks", "18 Double")], &[cannon(LOC_LA), cannon(LOC_RA), cannon(LOC_LT), cannon(LOC_RT), (LOC_LT, "CLPlasmaCannonAmmo", 1), (LOC_RT, "Medium Laser", 1)]).unwrap();
    let hot = read(&[], &[(LOC_RT, "PPC", 3), (LOC_LT, "PPC", 3), (LOC_RA, "Medium Laser", 1)]).unwrap();
    let (b, ms) = duel(m, hot, 5);
    let d = crate::bot::choose_weapon_declaration(&b, &ms, 0);
    let fired = (0..5).filter(|&w| d.weapon_mask >> w & 1 == 1 && ms[0].weapons[w].wtype == ClanPlasmaCannon).count();
    let one = crate::heat_worth::of(&b, ClanPlasmaCannon, &hot);
    // Joint worth of n hits: the worth of each next one after the heat already on the target, over the dice.
    let mut joint = vec![0.0f32];
    let mut on = std::collections::BTreeMap::from([(0u8, 1.0f32)]);
    for _ in 0..4 {
        let (mut next, mut more) = (std::collections::BTreeMap::new(), 0.0);
        for (&h, &p) in &on {
            let mut t = hot;
            t.outside_heat = h;
            more += p * crate::heat_worth::of(&b, ClanPlasmaCannon, &t);
            for x in 1..=6u8 { for y in 1..=6u8 { *next.entry(h + x + y).or_insert(0.0) += p / 36.0; } }
        }
        joint.push(joint.last().unwrap() + more);
        on = next;
    }
    println!("fires {fired} cannons; alone {one}, joint {joint:?}, as counted {}", 4.0 * one);
    let mut heats = crate::heat_worth::Heats::on(&b, &hot);
    for n in 1..5 {
        assert!((heats.add(ClanPlasmaCannon, 1.0) - (joint[n] - joint[n - 1])).abs() < 1e-3, "hit {n}");
    }
    // The salvo search counts no more for them than four sure hits are worth, beside the laser's 5 points.
    let salvo = crate::bot::best_salvo_vs_target_full_ex(&b, &ms, 0, None, 1, None, 30, None);
    assert!(salvo.edmg < joint[4] + 5.0 && salvo.edmg > 0.6 * joint[2], "{} for {joint:?}", salvo.edmg);
}

/// Core p.206: with two anti-missile systems a Mek may engage four attacks, and the loss of one leaves the other. Lobo, Night
/// Wolf and Rifleman IIC 6 were added with two.
#[test]
fn two_anti_missile_systems() {
    let mut t = read(&[], &[(LOC_LA, "ISAntiMissileSystem", 1), (LOC_RA, "ISAntiMissileSystem", 1), (LOC_LT, "ISAMS Ammo", 1)]).unwrap();
    assert!(t.has_ams());
    let k = t.crits[LOC_LA].iter().position(|&c| c == CritSlot::AMS).unwrap();
    apply_single_crit(&crate::hex::Board::new_flat(8, 8), &mut t, LOC_LA, k, false, &mut Rng::new(1));
    assert!(t.has_ams(), "the hit on the left arm's system also took the right arm's");
}

/// The worst attacks meet a system first; an attack that only one system covers is not left out for one that both cover.
#[test]
fn which_attacks_the_systems_engage() {
    use crate::equipment_rules::engaged;
    let sorted = |a| { let mut e = engaged(a); e.sort_unstable(); e };
    assert_eq!(sorted(vec![(0, 5.0, 1), (1, 9.0, 1), (2, 7.0, 1)]), [1, 2]);
    assert_eq!(sorted((0..6).map(|k| (k, k as f32, 3)).collect()), [2, 3, 4, 5]);
    assert_eq!(sorted(vec![(0, 9.0, 3), (1, 8.0, 3), (2, 2.0, 1), (3, 1.0, 1)]), [0, 1, 2, 3]);
    assert_eq!(sorted(vec![(0, 9.0, 1), (1, 8.0, 1), (2, 7.0, 1), (3, 1.0, 2)]), [0, 1, 3]);
}

/// A friend's declared cannon counts in the view that the next unit plans with.
#[test]
fn heat_that_a_friend_has_declared() {
    let m = read(&[], &[(LOC_RT, "CLPlasmaCannon", 1), (LOC_LT, "CLPlasmaCannonAmmo", 1)]).unwrap();
    let hot = read(&[], &[(LOC_RT, "PPC", 3), (LOC_LT, "PPC", 3), (LOC_RA, "Medium Laser", 1)]).unwrap();
    let (b, mut ms) = duel(m, hot, 5);
    let mut friend = m;
    (friend.id, friend.pos) = (12, Coord::new(8, 28));
    ms.push(friend);
    let d = crate::bot::choose_weapon_declaration(&b, &ms, 0);
    assert_ne!(d.weapon_mask, 0);
    let (view, sig) = crate::alternating_turns::view(&b, &ms, &[d], 0);
    assert!(view[1].outside_heat > 0 && ms[1].outside_heat == 0 && !sig.is_empty());
    assert!(crate::heat_worth::of(&b, ClanPlasmaCannon, &view[1]) < crate::heat_worth::of(&b, ClanPlasmaCannon, &ms[1]));
}
