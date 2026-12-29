//! `phase_history::publish` completes a proposal and then checks it: what it completes is what the check accepts, for every
//! state of new equipment. A disagreement is a panic, and in the live game a lost turn.
use bot_sim::combat::{self, WeaponDeclaration as Shot, AIM_NONE, BIN_AUTO};
use bot_sim::equipment_rules::BinPolicy;
use bot_sim::equipment_switches::{EquipmentSwitches, HEX_SHOTS, MUNITIONS, TAG_STEP};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::{alternating_turns, attack_rules, fire6, game_rules, move_rules, phase_history, quad6, spotter_plan};
use WeaponType::*;

fn rules_on() {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    alternating_turns::clear();
}

fn unit(id: u8, team: u8, x: i16, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "publish", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(x, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.moved_this_turn = true;
    m
}

const GUNS: [WeaponType; 14] = [RAC5, RAC5, UAC5, BombastLaser, PPC, LRM10, LRM10, SRM6, Thunderbolt10, RocketLauncher10, INarcBeacon, Flamer, MediumLaser, TAG];

fn some(rng: &mut Rng, n: usize) -> bool {
    rng.gen_range(n) == 0
}

/// Any mixture of guns, rounds, munitions and states that the port has.
fn armed(rng: &mut Rng, id: u8, team: u8) -> Mech {
    let mut m = unit(id, team, 3 + rng.gen_range(14) as i16, 3 + rng.gen_range(14) as i16);
    m.facing = rng.gen_range(6) as u8;
    m.gunnery = 1 + rng.gen_range(5) as u8;
    let quad = some(rng, 5);
    if quad {
        m.x6_mut().entity_kind = QUAD;
    }
    for _ in 0..2 + rng.gen_range(6) {
        let w = GUNS[rng.gen_range(GUNS.len())];
        let loc = if quad { [LOC_LT, LOC_RT, LOC_CT][rng.gen_range(3)] } else { [LOC_LA, LOC_RA, LOC_LT, LOC_RT, LOC_CT][rng.gen_range(5)] };
        if m.add_weapon(w, loc, false).is_none() {
            break;
        }
        let at = m.num_weapons as usize - 1;
        m.has_tag |= w == TAG;
        if w == PPC && some(rng, 2) {
            m.push_crit(loc, CritSlot::Capacitor(at as u8));
            m.x6_mut().mounts[at].flags |= MOUNT_CAPACITOR;
        }
        if matches!(w, PPC | BombastLaser) && some(rng, 4) {
            m.x6_mut().mounts[at].charge = 2;
        }
        if w == RAC5 && some(rng, 6) {
            m.x6_mut().mounts[at].flags |= MOUNT_JAMMED;
        }
        if quad && some(rng, 2) {
            m.x6_mut().mounts[at].flags |= MOUNT_QUAD_TURRET;
        }
        if w.spec().uses_ammo {
            for _ in 0..1 + rng.gen_range(2) {
                let i = m.num_ammo as usize;
                m.add_ammo(w, LOC_LT, 1);
                if i == m.num_ammo as usize {
                    break;
                }
                m.ammo[i].shots = rng.gen_range(9) as u16;
                m.ammo[i].munition = match (w, rng.gen_range(3)) {
                    (LRM10, 0) => Munition::SemiGuided,
                    (LRM10 | SRM6, 1) => Munition::NarcEquipped,
                    (SRM6, 0) => Munition::Inferno,
                    (INarcBeacon, 0) => Munition::NarcHaywire,
                    (RAC5, 0) => Munition::Precision,
                    _ => Munition::Standard,
                };
            }
        }
    }
    // Two arrays that share their rounds.
    if !quad && some(rng, 4) {
        for (group, loc) in [(1, LOC_LT), (2, LOC_RT)] {
            for w in [MachineGun, MachineGun, MachineGun, MGArray] {
                if m.add_weapon(w, loc, false).is_some() {
                    let at = m.num_weapons as usize - 1;
                    m.x6_mut().mounts[at].group = group;
                }
            }
        }
        let i = m.num_ammo as usize;
        m.add_ammo(MachineGun, LOC_LT, 1);
        if i < m.num_ammo as usize {
            m.ammo[i].shots = rng.gen_range(8) as u16;
        }
    }
    if some(rng, 4) {
        let mut x = m.x6_mut();
        (x.sys_fitted, x.sys_on) = (SYS_NULL, SYS_NULL);
    }
    if some(rng, 5) {
        m.has_ecm = true;
        m.push_crit(LOC_CT, CritSlot::ECM);
        let mut x = m.x6_mut();
        (x.sys_fitted, x.sys_on) = (SYS_ECM | SYS_STEALTH, SYS_ECM | SYS_STEALTH);
    }
    if some(rng, 6) {
        m.x6_mut().pods[LOC_LT] = 1 << rng.gen_range(4);
    }
    if !quad && some(rng, 6) {
        let mut x = m.x6_mut();
        (x.shield_size[0], x.shield_da[0], x.shield_dc[0], x.shield_raised) = (1, 3, 11, 1);
    }
    if m.has_tag && some(rng, 2) {
        let free = quad6::twists(&m);
        let p = free[rng.gen_range(free.len())];
        if p == combat::ARMS_REVERSED {
            m.arms_reversed = true;
        } else if m.is_quad() {
            m.x6_mut().turret_facing = (p - quad6::TURRET).max(0) as u8;
        } else {
            m.torso_twist = p;
        }
        let mut x = m.x6_mut();
        (x.tag_used, x.tag_posture) = (true, p != 0);
    }
    m
}

/// A proposal as wrong about new equipment as it can be: rates, levels, charges and bins at random. Its weapons are ready and its
/// posture is open to the unit, as the contract of `publish` has always been.
fn proposal(rng: &mut Rng, ms: &[Mech], i: usize) -> Shot {
    let m = &ms[i];
    let foes: Vec<usize> = (0..ms.len()).filter(|&t| ms[t].team != m.team).collect();
    let mut d = Shot { target_idx: foes[0], secondary_target_idx: Some(foes[1]), ..Shot::hold(i) };
    for w in (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)) {
        match rng.gen_range(3) {
            0 => d.weapon_mask |= 1 << w,
            1 => d.secondary_weapon_mask |= 1 << w,
            _ => {}
        }
    }
    if d.weapon_mask == 0 {
        (d.weapon_mask, d.target_idx, d.secondary_weapon_mask) = (d.secondary_weapon_mask, foes[1], 0);
    }
    if d.secondary_weapon_mask == 0 {
        d.secondary_target_idx = None;
    }
    if d.weapon_mask == 0 {
        d.target_idx = i;
    }
    let free = quad6::twists(m);
    d.set_posture(free[rng.gen_range(free.len())]);
    if !fire6::settles(m) {
        return d;
    }
    let mut x = *d.x6();
    for w in 0..MAX_WEAPONS {
        if some(rng, 3) {
            (x.shots[w], x.level[w]) = (rng.gen_range(9) as u8, rng.gen_range(5) as u8);
        }
        if some(rng, 4) {
            d.bin[w] = if some(rng, 3) { BIN_AUTO } else { rng.gen_range(MAX_AMMO_BINS) as u8 };
        }
        if some(rng, 5) {
            d.aim[w] = rng.gen_range(8) as u8;
        }
        if some(rng, 5) {
            x.charge_mask |= 1 << w;
        }
    }
    x.charge_named = some(rng, 2);
    *d.x6_mut() = x;
    d
}

#[test]
fn what_is_completed_is_accepted() {
    rules_on();
    let (mut fired, mut held) = (0, 0);
    for seed in 0..3000 {
        let mut rng = Rng::new(seed);
        let mut b = Board::new_flat(20, 20);
        b.switches = EquipmentSwitches::of([0, TAG_STEP, HEX_SHOTS, TAG_STEP | HEX_SHOTS | MUNITIONS][seed as usize % 4]);
        for _ in 0..30 {
            let c = Coord::new(rng.gen_range(20) as i16, rng.gen_range(20) as i16);
            (b.get_mut(c).woods, b.get_mut(c).elevation) = (rng.gen_range(3) as u8, rng.gen_range(4) as _);
        }
        let mut ms: Vec<Mech> = (0..4).map(|i| armed(&mut rng, i, i / 2)).collect();
        for i in 1..4 {
            while ms[..i].iter().any(|m| m.pos == ms[i].pos) {
                ms[i].pos = Coord::new(rng.gen_range(20) as i16, rng.gen_range(20) as i16);
            }
        }
        alternating_turns::clear();
        for i in [0, 2, 1, 3] {
            let mut d = proposal(&mut rng, &ms, i);
            if d.weapon_mask != 0 && some(&mut rng, 3) {
                spotter_plan::set_named(&mut d, Some(i ^ 1));
            }
            let d = phase_history::fit_ammo(&b, &ms, d);
            let again = phase_history::settled(&b, &ms, d);
            assert!(d.weapon_mask == 0 || d == again, "seed {seed}, unit {i}: {d:?}, completed twice {again:?}");
            assert_eq!(phase_history::check_volley(&ms[i], &d, &[]), Ok(()), "seed {seed}, unit {i}: {d:?}");
            let policy = if some(&mut rng, 2) { BinPolicy::Drain } else { BinPolicy::Princess };
            let done = phase_history::publish(&b, &mut ms, d, &[d], policy);
            *(if done.weapon_mask != 0 { &mut fired } else { &mut held }) += 1;
        }
    }
    alternating_turns::clear();
    assert!(fired > 1000 && held > 0, "{fired} volleys, {held} held");
}

/// A hex shot of a unit whose own volley was withdrawn keeps the twist taken with TAG.
#[test]
fn the_tag_posture_outlasts_a_withdrawn_volley() {
    rules_on();
    let mut b = Board::new_flat(20, 20);
    b.switches = EquipmentSwitches::of(TAG_STEP);
    b.get_mut(Coord::new(8, 8)).woods = 1;
    let mut a = unit(0, 0, 8, 10);
    for loc in [LOC_LT, LOC_RT] {
        a.add_weapon(Flamer, loc, false).unwrap();
    }
    a.has_tag = true;
    a.torso_twist = 1;
    {
        let mut x = a.x6_mut();
        (x.tag_used, x.tag_posture) = (true, true);
    }
    let mut ms = vec![a, unit(1, 1, 8, 8)];
    // The declared volley is impossible at this range. Both flamers can instead light the
    // occupied woods, worth three turns of heat against an immobile target.
    ms[1].shutdown = true;
    ms.push(unit(2, 1, 8, 1));
    let volley = Shot { weapon_mask: 3, target_idx: 2, torso_twist: 1, ..Shot::hold(0) };
    let d = phase_history::publish(&b, &mut ms, volley, &[volley], BinPolicy::Drain);
    let hexes = alternating_turns::hex_attacks();
    assert_eq!((d.weapon_mask, d.torso_twist, hexes.len()), (0, 1, 2), "{d:?} {hexes:?}");
    assert!(hexes.iter().all(|h| h.twist == 1 && h.hex == ms[1].pos));
    alternating_turns::clear();
}

/// A unit of release 0.1.3 is declared as it was proposed.
#[test]
fn an_old_unit_is_left_alone() {
    rules_on();
    let b = Board::new_flat(20, 20);
    let mut a = unit(0, 0, 8, 10);
    a.add_weapon(MediumLaser, LOC_RT, false).unwrap();
    let ms = [a, unit(1, 1, 8, 7)];
    let mut d = Shot { target_idx: 1, weapon_mask: 1, ..Shot::hold(0) };
    spotter_plan::set_named(&mut d, Some(1)); // a name without an indirect volley stands too, as before
    assert_eq!(phase_history::settled(&b, &ms, d), d);
    spotter_plan::set_named(&mut d, None); // the name lies in the record where 28 weapons fill the mask
    assert!(d.aim == [AIM_NONE; MAX_WEAPONS] && d.x6_empty());
}
