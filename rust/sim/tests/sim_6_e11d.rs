//! AES, armoured slots, HarJel. The cases of fixture group E11D, each printed as an observation line
//! (`armoured-self-damage` is a unit test of `gear6.rs`).
use bot_sim::combat::{self, apply_damage, apply_internal_explosion};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::{charge_dfa, displace, equipment_rules, move_rules, attack_rules, game_rules};

const FULL: [u8; 11] = [9, 20, 20, 20, 14, 14, 20, 20, 10, 10, 10];
const ARMS: u8 = 1 << LOC_LA | 1 << LOC_RA;
const LEGS: u8 = 1 << LOC_LL | 1 << LOC_RL;

fn on<T>(f: impl FnOnce() -> T) -> T {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    f()
}

fn board() -> Board {
    Board::new_flat(16, 16)
}

fn unit() -> Mech {
    let mut m = Mech::new_empty(0, 0, 255, "Test", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, FULL, [true; 2], [true; 2]);
    m.pos = Coord::new(5, 8);
    m
}

fn dice(rolls: &[u8]) -> Rng {
    (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        rolls.iter().all(|&x| r.roll_2d6() == x)
    }).unwrap()
}

fn drawn(mut from: Rng, to: &Rng) -> usize {
    let end = format!("{to:?}");
    (0..1000).find(|_| { let same = format!("{from:?}") == end; from.next_u64(); same }).unwrap()
}

fn say(id: &str, fields: &[(&str, String, &str)]) {
    let shown: Vec<String> = fields.iter().map(|(k, v, _)| format!("\"{k}\": {v}")).collect();
    println!("{{\"id\": \"e11d-{id}\", \"observed\": {{{}}}}}", shown.join(", "));
    for (k, got, want) in fields {
        assert_eq!(got, want, "{id}: {k}");
    }
}

/// One critical hit in `loc`: the check of a 1-point explosion there shows 8.
fn critical(m: &mut Mech, loc: usize, rng: &mut Rng) {
    on(|| apply_internal_explosion(&board(), m, loc, 1, false, rng));
}

#[test]
fn aes_target_numbers() {
    on(|| {
        let b = board();
        let mut foe = unit();
        foe.id = 1;
        foe.team = 1;
        foe.pos = unit().pos.neighbor(0);
        foe.facing = 3;
        let with = |aes: u8| { let mut m = unit(); m.x6_mut().aes = aes; m };
        let shot = |aes: u8, loc: usize| {
            let mut m = with(aes);
            let w = m.add_weapon(WeaponType::MediumLaser, loc, false).unwrap();
            let mut far = foe;
            far.pos = Coord::new(5, 5);
            combat::weapon_to_hit(&b, &m, &far, w as usize, 0, false).unwrap().0
        };
        let (left, right) = (1 << LOC_LA, 1 << LOC_RA);
        for (key, tn, want) in [
            ("arm-laser", shot(right, LOC_RA), "3"),
            ("other-arm-laser", shot(right, LOC_LA), "4"),
            ("arm-punch", combat::punch_to_hit(&b, &with(right), &foe, 1).unwrap(), "3"),
            ("one-arm-club", equipment_rules::club_to_hit(&b, &with(right), &foe, 0).unwrap(), "4"),
            ("both-arms-club", equipment_rules::club_to_hit(&b, &with(ARMS), &foe, 0).unwrap(), "3"),
            ("legs-kick", combat::kick_to_hit(&b, &with(LEGS), &foe).unwrap(), "3"),
            ("one-leg-kick", combat::kick_to_hit(&b, &with(1 << LOC_LL), &foe).unwrap(), "4"),
            ("both-arms-push", displace::push_to_hit(&b, &with(ARMS), &foe).unwrap(), "3"),
            ("legs-charge", charge_dfa::charge_tn(&b, &with(LEGS), MoveMode::Walk, &foe).unwrap(), "5"),
        ] {
            say(&format!("aes-{key}"), &[("tn", tn.to_string(), want)]);
        }
        // A weapon split between the arm and the torso gains nothing (Core p.206).
        let mut m = with(left);
        let w = usize::from(m.add_weapon(WeaponType::MediumLaser, LOC_LT, false).unwrap());
        m.weapons[w].loc2 = std::num::NonZeroU8::new(LOC_LA as u8);
        let mut far = foe;
        far.pos = Coord::new(5, 5);
        assert_eq!(combat::weapon_to_hit(&b, &m, &far, w, 0, false).unwrap().0, 4);
    });
}

#[test]
fn aes_piloting_and_loss() {
    let tn = |m: &Mech| on(|| (i32::from(m.piloting) + m.psr_forecast_mod()).to_string());
    let mut m = unit();
    m.x6_mut().aes = LEGS;
    say("aes-psr-legs", &[("psr_tn", tn(&m), "3")]);
    // Nothing but AES in the leg, whichever slot is hit.
    m.crit_counts[LOC_LL] = 0;
    for _ in 0..6 {
        m.push_crit(LOC_LL, CritSlot::Aes);
    }
    critical(&mut m, LOC_LL, &mut dice(&[8]));
    say("aes-psr-legs-hit", &[("psr_tn", tn(&m), "5")]);
}

#[test]
fn armoured_slots() {
    let mut m = unit();
    let w = m.add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap();
    m.crit_counts[LOC_RT] = 0;
    m.push_crit(LOC_RT, CritSlot::Weapon(w));
    m.x6_mut().slot_armored[LOC_RT] = 1;
    for (hits, want) in [(1, "false"), (2, "true")] {
        critical(&mut m, LOC_RT, &mut dice(&[8]));
        say(&format!("armoured-{hits}"), &[("destroyed", m.weapons[w as usize].destroyed.to_string(), want)]);
    }
    for (key, armoured, want) in [("yes", true, "false"), ("no", false, "true")] {
        let mut m = unit();
        m.armor[LOC_LA] = 0;
        m.push_crit(LOC_LA, CritSlot::Shoulder);
        m.x6_mut().slot_armored[LOC_LA] = u16::from(armoured);
        on(|| apply_damage(&board(), &mut m, LOC_LA, false, 1, false, false, false, &mut dice(&[12])));
        say(&format!("armoured-shoulder-{key}"), &[
            ("limb_blown_off", (m.internal[LOC_LA] == 0).to_string(), want),
            ("shoulder_destroyed", m.crit_hit[LOC_LA][0].to_string(), want),
        ]);
        assert_eq!(m.x6().slot_armored[LOC_LA], 0, "the armour is spent");
    }
}

#[test]
fn harjel_and_breaches() {
    let mut b = board();
    b.get_mut(unit().pos).water = 1;
    for (key, kind, left, roll, rolled, breached) in [
        ("none-4", 0, 5, 4, "true", "true"), ("i-armoured", 1, 5, 2, "false", "false"), ("i-bare", 1, 0, 2, "false", "true"),
        ("ii-2", 2, 5, 2, "true", "true"), ("ii-3", 2, 5, 3, "true", "false"), ("iii-3", 3, 5, 3, "true", "false"),
    ] {
        let mut m = unit();
        m.x6_mut().harjel[LOC_LL] = kind;
        m.armor[LOC_LL] = left + 5;
        let mut rng = dice(&[roll]);
        let start = rng;
        on(|| apply_damage(&b, &mut m, LOC_LL, false, 5, false, false, false, &mut rng));
        say(&format!("breach-{key}"), &[
            ("breach_roll_made", (drawn(start, &rng) > 0).to_string(), rolled),
            ("breached", m.leg_flooded(LOC_LL).to_string(), breached),
        ]);
    }
}

#[test]
fn harjel_criticals() {
    // The check, the slot, then a second check that shows 2.
    let seed = (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 8 && r.gen_range(12) < 12 && r.roll_2d6() == 2
    }).unwrap();
    for kind in [1, 2] {
        let mut m = unit();
        m.x6_mut().harjel[LOC_LA] = kind;
        m.crit_counts[LOC_LA] = 0;
        for _ in 0..12 {
            m.push_crit(LOC_LA, CritSlot::HarJel);
        }
        let mut rng = seed;
        critical(&mut m, LOC_LA, &mut rng);
        let breached = ("breached", m.hull_breached(LOC_LA).to_string(), if kind == 1 { "true" } else { "false" });
        if kind == 1 {
            say("harjel-critical", &[breached]);
        } else {
            say("harjel2-critical", &[breached, ("critical_checks", ((drawn(seed, &rng) - 3) / 2).to_string(), "1")]);
        }
        assert_eq!(m.x6().harjel[LOC_LA], 0);
    }
}

#[test]
fn harjel_repairs() {
    for (key, kind, loc, start, left, hit, want) in [
        ("ii", 2, LOC_RT, [10, 5], [4, 5], true, "[6, 5]"),
        ("ii-both", 2, LOC_RT, [10, 5], [4, 3], true, "[5, 4]"),
        ("iii-both", 3, LOC_RT, [10, 5], [4, 2], true, "[6, 4]"),
        ("iii-cap", 3, LOC_RT, [10, 5], [9, 5], true, "[10, 5]"),
        ("no-damage", 2, LOC_RT, [10, 5], [4, 5], false, "[4, 5]"),
        // E11-R2, decided as MegaMek.
        ("stripped", 2, LOC_RA, [10, 0], [0, 0], true, "[0]"),
    ] {
        let mut m = unit();
        let faces: &[usize] = if loc == LOC_RT { &[LOC_RT, ARMOR_RTR] } else { &[LOC_RA] };
        m.x6_mut().harjel[loc] = kind;
        for (i, &face) in faces.iter().enumerate() {
            m.max_armor[face] = start[i];
            m.armor[face] = left[i];
            if hit && left[i] < start[i] {
                m.x6_mut().armor_hit_turn |= 1 << face;
            }
        }
        let mut ms = [m];
        on(|| combat::resolve_end_phase(&board(), &mut ms, &mut Rng::new(1)));
        let after: Vec<u8> = faces.iter().map(|&f| ms[0].armor[f]).collect();
        say(&format!("repair-{key}"), &[("armour_after", format!("{after:?}"), want)]);
        assert_eq!(ms[0].x6().armor_hit_turn, 0);
    }
    // The damage itself marks the facing; the next turn repairs nothing.
    let mut ms = [unit()];
    ms[0].x6_mut().harjel[LOC_LL] = 3;
    on(|| {
        apply_damage(&board(), &mut ms[0], LOC_LL, false, 10, false, false, false, &mut Rng::new(1));
        for want in [14, 14] {
            combat::resolve_end_phase(&board(), &mut ms, &mut Rng::new(1));
            assert_eq!(ms[0].armor[LOC_LL], want);
        }
    });
}

/// p.127: all components of a breached location stop working, its ammunition too, which can still explode.
#[test]
fn anti_missile_ammunition_in_a_flooded_leg() {
    let mut b = board();
    b.get_mut(unit().pos).water = 1;
    let mut m = unit();
    m.armor[LOC_LL] = 10;
    for (i, loc) in [LOC_LL, LOC_LT].into_iter().enumerate() {
        m.ammo[i] = AmmoBin { wtype: WeaponType::ISAMSAmmo, loc: loc as u8, shots: 12, destroyed: false, munition: Munition::Standard };
        m.push_crit(loc, CritSlot::Ammo(i as u8));
    }
    (m.num_ammo, m.ams_ammo) = (2, 24);
    assert!(m.add_ams(LOC_LT, false));
    on(|| {
        apply_damage(&b, &mut m, LOC_LL, false, 5, false, false, false, &mut dice(&[4]));
        assert!(m.leg_flooded(LOC_LL));
        assert_eq!(m.ams_ammo, 12);
        m.consume_ams_round();
        assert_eq!((m.ammo[0].shots, m.ammo[1].shots, m.ams_ammo), (12, 11, 11));
        // The blast stays in the leg and makes no critical hit, which would pass on to the other bin.
        m.internal[LOC_LL] = 40;
        combat::trigger_ammo_explosion(&b, &mut m, 0, false, &mut dice(&[2]));
        assert_eq!(m.ammo[1].shots, 11);
        assert_eq!((m.ammo[0].shots, m.ams_ammo), (0, 11), "it explodes, and is not taken off twice");
    });
}
