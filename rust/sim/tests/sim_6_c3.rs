//! Core pp.70, 196, 198-200, 202, 209. Real shots, no stochastic hit rolls.
use bot_sim::{c3net6::*, combat, ecm6, fire_smoke, tag6};
use bot_sim::equipment_switches::{EquipmentSwitches, C3, TAG_STEP};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;

fn mek(id: u8, team: u8, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "network", 55, 1000, false, EngineType::Standard,
        false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(10, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m
}

fn link(m: &mut Mech, kind: u8, parent: Option<u8>) {
    m.crits[LOC_RT][..6].fill(CritSlot::C3);
    m.crit_counts[LOC_RT] = 6;
    install(m, 1, parent, Computer { kind, loc: LOC_RT, slot: 0, rear: false, off: false }, false).unwrap();
}

fn setup() -> (Board, Vec<Mech>) {
    let mut b = Board::new_flat(28, 34);
    b.switches = EquipmentSwitches::of(C3 | TAG_STEP);
    // Long PPC shot (16), short eye (2).
    let mut u = vec![mek(10, 0, 24), mek(20, 0, 10), mek(30, 1, 8)];
    u[0].add_weapon(WeaponType::PPC, LOC_RA, false).unwrap();
    link(&mut u[0], SLAVE, Some(20));
    link(&mut u[1], MASTER, None);
    validate(&u).unwrap();
    (b, u)
}

fn shot(b: &Board, u: &[Mech]) -> Option<i32> {
    combat::weapon_to_hit_full(b, u, 0, 2, 0, 0, false).map(|x| x.0)
}

fn pair(b: &Board, u: &[Mech]) -> ecm6::EcmFlags { ecm6::pair(b, u, &u[0], &u[2]) }

fn saving(b: &Board, u: &[Mech]) -> i32 {
    let d = u[0].pos.distance(u[2].pos);
    WeaponType::PPC.range_modifier(d).unwrap() - range(WeaponType::PPC, d, false, false, pair(b, u)).unwrap()
}

#[test]
fn ppc_uses_the_same_eye_for_a_structure_or_a_hex_beside_a_cannon() {
    use bot_sim::{bld6, bldfire6::*, fire_smoke::HexAttack, rng::Rng, x6::Bld};
    let (mut b, mut units) = setup();
    let hex = units[2].pos;
    units.truncate(2);
    units[0].gunnery = 6;
    for kind in [AT_BUILDING, AT_BRIDGE, AT_GROUND] {
        *b.bld_mut(hex) = match kind {
            AT_BUILDING => Bld { class: bld6::HEAVY, levels: 2, ..Default::default() },
            AT_BRIDGE => Bld { class: bld6::HEAVY, kind: bld6::BRIDGE, deck: 2, ..Default::default() },
            _ => {
                units[0].add_weapon(WeaponType::ThumperCannon, LOC_LT, false).unwrap();
                Bld::default()
            }
        };
        let mut shot = HexAttack { attacker: 0, w_idx: 0, hex, secondary: false, twist: 0, x6: Default::default() };
        shot.x6_mut().kind = kind;
        for (off, expected) in [(false, 2), (true, 6)] {
            units[1].x6_mut().c3_off = off;
            let tn = fire_smoke::declare_hex(&mut b, &units, &[], &[], &[], &mut shot, &mut Rng::new(3));
            assert_eq!(tn, Ok(expected), "Core p.198, kind {kind}, eye off {off}");
        }
    }
}

#[test]
fn actual_range_and_sight_stay_the_shooters() {
    let (mut b, mut u) = setup();
    let close = shot(&b, &u).unwrap();
    let p = combat::plan_spotters(&b, &u, &[]);
    assert_eq!(combat::weapon_to_hit_planned(&b, &u, 0, 2, 0, 0, false, &p).unwrap().0, close);
    let flags = pair(&b, &u);
    assert_eq!(range(WeaponType::PPC, 3, false, false, flags), Some(1));
    assert_eq!(range(WeaponType::PPC, 2, false, false, flags), Some(2));
    assert_eq!(range(WeaponType::PPC, 19, false, false, flags), None);
    assert_eq!(range(WeaponType::PPC, 11, true, false, flags), Some(2));
    assert_eq!(range(WeaponType::LRM5, 16, false, true, flags), Some(4));
    u[0].pos.y = 27;
    assert_eq!(shot(&b, &u), None);
    u[0].pos.y = 24;
    b.get_mut(Coord::new(10, 17)).elevation = 9;
    assert_eq!(shot(&b, &u), None);
    assert_eq!(saving(&b, &u), 4, "the eye need not see the shooter");
}

#[test]
fn indirect_volley_with_a_real_spotter_gets_no_c3() {
    let (mut b, mut u) = setup();
    b.get_mut(Coord::new(10, 17)).elevation = 9;
    u[0].add_weapon(WeaponType::LRM5, LOC_LA, false).unwrap();
    u[0].add_ammo(WeaponType::LRM5, LOC_LT, 1);
    let indirect = |units: &[Mech]| combat::weapon_to_hit_full(&b, units, 0, 2, 1, 0, false).unwrap();
    let with = indirect(&u);
    assert!(with.2);
    u[1].x6_mut().c3_off = true;
    assert_eq!(with, indirect(&u));
}

#[test]
fn company_limit_and_all_master_lance() {
    let mut units = vec![mek(0, 0, 30)];
    link(&mut units[0], MASTER, None);
    for i in 1..=3 {
        let mut m = mek(i, 0, 16 + i as i16);
        link(&mut m, MASTER, Some(0));
        units.push(m);
    }
    for i in 0..9 {
        let mut m = mek(4 + i, 0, 1 + i as i16);
        link(&mut m, if i < 3 { MASTER } else { SLAVE }, Some(1 + i / 3));
        units.push(m);
        assert_eq!(validate(&units).is_ok(), i < 8);
    }
}

#[test]
fn move_changes_pair_key_and_the_friends_volley() {
    let (b, mut u) = setup();
    let near = pair(&b, &u);
    let tn = shot(&b, &u).unwrap();
    assert!(eye_value(&b, &u, 1, &u[1]) > 0.0);
    let hex = |u: &[Mech]| fire_smoke::hex_to_hit_in(&b, u, &u[0], 0, u[2].pos, 0, false).unwrap();
    let here = hex(&u);
    u[1].pos.y = 17;
    assert_ne!(near, pair(&b, &u));
    assert_eq!(shot(&b, &u), Some(tn + 2));
    assert_eq!(hex(&u), here + 2);
    u[1].pos.y = 23;
    assert_eq!(shot(&b, &u), Some(tn + 4));
    assert_eq!(eye_value(&b, &u, 1, &u[1]), 0.0);
}

#[test]
fn sight_master_and_battlefield_are_required() {
    let (mut b, u) = setup();
    for k in 0..8 {
        let mut v = u.clone();
        match k {
            0 => v[1].walk_on = 1,
            1 => v[1].shutdown = true,
            2 => v[1].alive = false,
            3 => v[1].x6_mut().c3_off = true,
            4 => v[0].crit_hit[LOC_RT][0] = true,
            5 => v[1].crit_hit[LOC_RT][4] = true,
            6 => v[1].x6_mut().c3_net = 2,
            _ => v[1].team = 1,
        }
        assert_eq!(saving(&b, &v), 0, "{k}");
    }
    b.get_mut(Coord::new(10, 9)).elevation = 8;
    assert_eq!(saving(&b, &u), 0);
    b.get_mut(Coord::new(10, 9)).elevation = 0;
    b.get_mut(u[1].pos).water = 2;
    assert_eq!(saving(&b, &u), 0);
}

#[test]
fn stealth_is_latched_at_turn_start_except_chameleon() {
    for bit in [SYS_STEALTH, SYS_NULL, SYS_VOID, SYS_CHAMELEON] {
        let (b, mut u) = setup();
        u[1].has_ecm = true;
        u[1].x6_mut().sys_fitted = bit | SYS_ECM;
        u[1].x6_mut().sys_on = bit | SYS_ECM;
        combat::begin_round(&mut u);
        u[1].x6_mut().sys_on = SYS_ECM;
        assert_eq!(saving(&b, &u), if bit == SYS_CHAMELEON { 4 } else { 0 });
        combat::begin_round(&mut u);
        assert_eq!(saving(&b, &u), 4);
    }
}

#[test]
fn endpoint_ecm_never_stacks_and_boosting_is_local() {
    let (b, mut u) = setup();
    let mut jammer = mek(40, 1, 30);
    jammer.has_ecm = true;
    u.push(jammer);
    assert_eq!(saving(&b, &u), 2, "six hexes");
    u[1].pos.y = 17;
    assert_eq!(saving(&b, &u), 1);
    u[1].pos.y = 10;
    u[0].x6_mut().c3_kind = BOOSTED_SLAVE;
    assert_eq!(saving(&b, &u), 4);
    u[3].x6_mut().ecm_kind = ECM_ANGEL;
    assert_eq!(saving(&b, &u), 2);
    u[2].has_ecm = true;
    assert_eq!(saving(&b, &u), 2);
    u[3].pos.y = 17;
    assert_eq!(saving(&b, &u), 2, "standard master in a standard field");
    u[2].has_ecm = false;
    assert_eq!(saving(&b, &u), 4, "the line crosses hostile ECM");
    u[3].pos.y = 2;
    assert_eq!(saving(&b, &u), 4, "the target alone is jammed");
}

#[test]
fn peers_use_the_best_available_clear_or_degraded_sighting() {
    let (b, mut u) = setup();
    for i in 0..2 {
        u[i].x6_mut().c3_kind = IMPROVED;
        u[i].x6_mut().c3_parent = 0;
    }
    let mut peer = mek(41, 0, 14);
    link(&mut peer, IMPROVED, None);
    assert!(!peer.has_tag);
    u.push(peer);
    let mut jammer = mek(42, 1, 4);
    jammer.has_ecm = true;
    u.push(jammer);
    assert_eq!(saving(&b, &u), 4, "the farther clear eye is still short");
    u[3].pos.y = 17;
    assert_eq!(saving(&b, &u), 2, "clear medium ties degraded short");
    u[1].alive = false;
    assert_eq!(saving(&b, &u), 2);
    u[3].x6_mut().c3_off = true;
    assert_eq!(saving(&b, &u), 0);
}

#[test]
fn company_master_jams_direct_masters_only() {
    let (b, mut u) = setup();
    let mut company = mek(40, 0, 31);
    link(&mut company, MASTER, None);
    u[1].x6_mut().c3_parent = 41;
    u.push(company);
    let mut other = mek(50, 0, 11);
    link(&mut other, SLAVE, Some(20));
    u.push(other);
    let mut jammer = mek(60, 1, 32);
    jammer.has_ecm = true;
    u.push(jammer);
    validate(&u).unwrap();
    assert_eq!(saving(&b, &u), 4);
    u[4].alive = false;
    assert_eq!(saving(&b, &u), 2);
    u[3].alive = false;
    assert_eq!(saving(&b, &u), 4);
}

#[test]
fn only_masters_have_tag_and_dead_tonnage_is_dormant() {
    let (b, mut u) = setup();
    assert!(tag6::takes_turn(&u[1]) && !tag6::takes_turn(&u[0]));
    assert!(tag6::to_hit(&b, &u, 1, 2, 0, 0).is_some());
    let mut bare = mek(20, 0, 10);
    bare.crits[LOC_RT].fill(CritSlot::C3);
    assert!(bare.x6_empty() && !tag6::takes_turn(&bare));
    u[1] = bare;
    u[0].x6_mut().c3_net = 0;
    let mut old = b.clone();
    old.switches = EquipmentSwitches::NONE;
    assert_eq!(pair(&b, &u), ecm6::EcmFlags::NONE);
    assert_eq!(shot(&old, &u), shot(&b, &u));
}

#[test]
fn company_lances_use_their_assigned_computer() {
    let (b, mut u) = setup();
    let mtf = format!("Left Torso:\n-Empty-\n{}{}\nRight Torso:\nISC3SlaveUnit\n",
        "ISC3MasterBoostedSystemUnit (R)\n".repeat(6), "ISC3MasterUnit\n".repeat(5));
    let chips = computers(&mtf);
    assert_eq!(chips.len(), 3);
    assert_eq!((chips[0].kind, chips[0].rear, chips[1].slot, chips[2].kind), (BOOSTED_MASTER, true, 7, SLAVE));
    u[1].crits[LOC_LT][1..].fill(CritSlot::C3);
    for chip in &chips[..2] { install(&mut u[1], 1, None, *chip, true).unwrap(); }
    u[0].x6_mut().c3_port = 1;
    validate(&u).unwrap();
    assert_eq!(saving(&b, &u), 4);
    u[1].crit_hit[LOC_LT][6] = true;
    assert_eq!(saving(&b, &u), 0);
    u[0].x6_mut().c3_port = 2;
    assert_eq!(saving(&b, &u), 4);
    u[1].x6_mut().c3_local_off[1] = true;
    assert_eq!(saving(&b, &u), 0);
}

#[test]
fn pregame_network_limits() {
    let (_, mut u) = setup();
    for i in 0..3 {
        let mut m = mek(40 + i, 0, 11 + i as i16);
        link(&mut m, SLAVE, Some(20));
        u.push(m);
        assert_eq!(validate(&u).is_ok(), i < 2);
    }
    u.pop();
    u[3].x6_mut().c3_kind = MASTER;
    assert!(validate(&u).is_err(), "mixed children");
    u[3].x6_mut().c3_kind = IMPROVED;
    assert!(validate(&u).is_err(), "C3i cannot join C3");
    let mut peers = vec![];
    for i in 0..7 {
        let mut m = mek(i, 0, 10 + i as i16);
        link(&mut m, IMPROVED, None);
        peers.push(m);
        assert_eq!(validate(&peers).is_ok(), (1..=5).contains(&i));
    }
}

#[test]
fn subordinate_cannot_consolidate_two_lances() {
    let (_, mut u) = setup();
    let mut root = mek(44, 0, 16);
    link(&mut root, MASTER, None);
    u[1].x6_mut().c3_parent = 45;
    u[1].crits[LOC_LT][..10].fill(CritSlot::C3);
    for slot in [0,5] {
        install(&mut u[1], 1, None, Computer { kind: MASTER, loc: LOC_LT, slot, rear: false, off: false }, true).unwrap();
    }
    u[0].x6_mut().c3_port = 1;
    let mut slave = mek(45, 0, 17);
    link(&mut slave, SLAVE, Some(20));
    slave.x6_mut().c3_port = 2;
    u.extend([root, slave]);
    assert!(validate(&u).is_err());
}

#[test]
fn superheavy_masters_use_three_slots_each_and_keep_separate_tags() {
    let mut m = mek(1, 0, 8);
    // Ares ARS-V1C: each torso has a master starting at the eighth slot.
    let chip = Computer { kind: MASTER, loc: LOC_RT, slot: 7, off: false, rear: false };
    for loc in [LOC_RT, LOC_LT] {
        m.crits[loc][7..10].fill(CritSlot::C3);
        m.crit_counts[loc] = 10;
    }
    assert!(install(&mut m, 0, None, chip, false).is_err());
    m.tonnage = 135;
    m.x6_mut().big_version = 1;
    m.crit_hit[LOC_LT][9] = true;
    m.crit_hit[LOC_RT][10] = true; // just outside the right computer
    install(&mut m, 0, None, chip, false).unwrap();
    install(&mut m, 0, None, Computer { loc: LOC_LT, ..chip }, true).unwrap();
    assert!(m.weapon_ready(0));
    assert!(m.weapons[1].destroyed);
    assert!(matches!(m.crits[LOC_RT][9], CritSlot::Weapon(0)));
    assert!(!matches!(m.crits[LOC_RT][10], CritSlot::Weapon(_)));
}

#[test]
fn power_off_is_not_tag_destruction() {
    let mut m = mek(12, 0, 11);
    m.crits[LOC_RT][..5].fill(CritSlot::C3);
    install(&mut m, 0, None, Computer { kind: MASTER, loc: LOC_RT, slot: 0, rear: false, off: true }, false).unwrap();
    assert!(!m.weapons[0].destroyed);
    assert!(!m.weapon_ready(0));
    use bot_sim::steps6::{questions, Step, Question};
    for step in [Step::Start, Step::End] {
        let q = Question::Computer(0);
        assert!(questions(step, EquipmentSwitches::of(C3), &m).contains(&q));
        q.set(&mut m, 1);
        assert!(m.weapon_ready(0));
        q.set(&mut m, 0);
        assert!(!m.weapon_ready(0));
    }
}

#[test]
fn woods_and_smoke_block_only_the_eye() {
    for smoke in [false, true] {
        let (mut b, mut u) = setup();
        u[1].pos = Coord::new(4, 8);
        assert_eq!(saving(&b, &u), 4);
        for x in 5..=7 {
            for y in 7..=9 {
                let h = b.get_mut(Coord::new(x, y));
                if smoke { h.haze = (7 - x) as u8; } else { h.woods = 1; }
            }
        }
        assert!(shot(&b, &u).is_some());
        assert_eq!(saving(&b, &u), 0);
        assert_eq!(ecm6::movement(&b, &u)(&u[0], &u[2]), pair(&b, &u));
    }
}

/// Keep the terrain, orders and endpoints identical to C3OrdersTest.java.
#[test]
fn paired_ppc_orders() {
    for name in ["clear", "three-woods", "smoke", "around", "master-hit", "master-lost", "master-shutdown",
                 "eye-ecm", "shooter-ecm", "target-only", "intervening", "underwater", "wind-ecm"] {
        let (mut b, mut u) = setup();
        u[1].pos = Coord::new(4, 8);
        let mut spare = mek(40, 0, 8);
        spare.pos.x = 16;
        link(&mut spare, SLAVE, Some(20));
        spare.walk_on = if name == "around" { 0 } else { 1 };
        u.push(spare);
        match name {
            "master-hit" => u[1].crit_hit[LOC_RT][0] = true,
            "master-lost" => u[1].alive = false,
            "master-shutdown" => u[1].shutdown = true,
            "underwater" => b.get_mut(u[1].pos).water = 2,
            "three-woods" | "smoke" | "around" => {
                for x in 5..=7 {
                    for y in 7..=9 {
                        let h = b.get_mut(Coord::new(x, y));
                        if name == "smoke" { h.haze = (7 - x) as u8; } else { h.woods = 1; }
                    }
                }
            }
            "clear" => {}
            _ => {
                if name == "wind-ecm" {
                    for x in 0..b.width { for y in 0..b.height { b.get_mut(Coord::new(x,y)).wind = true; } }
                }
                let mut jammer = mek(50, 1, 16);
                jammer.has_ecm = true;
                jammer.pos = match name {
                    "eye-ecm" | "wind-ecm" => Coord::new(4, 14),
                    "shooter-ecm" => Coord::new(10, 30),
                    "target-only" => Coord::new(16, 8),
                    _ => Coord::new(10, 16),
                };
                u.push(jammer);
            }
        }
        let delta = shot(&b, &u).unwrap() - i32::from(u[0].gunnery);
        println!("C3-PPC {name} {delta}");
        let want = match name {
            "clear" | "around" | "intervening" | "target-only" => 0,
            "eye-ecm" | "shooter-ecm" | "wind-ecm" => 2,
            _ => 4,
        };
        assert_eq!(delta, want, "{name}");
    }
}

#[test]
fn c3_does_not_replace_the_homing_number_or_choose_a_tag() {
    use bot_sim::{arrow6::{Order,State},mech::Munition};
    let (b,mut u) = setup();
    u[0].add_weapon(WeaponType::ArrowIV, LOC_LT, false).unwrap();
    u[0].add_ammo(WeaponType::ArrowIV, LOC_CT, 2);
    u[0].ammo[0].munition = Munition::Homing;
    let o = Order { shooter:0,mount:1,bin:0,aim:u[2].pos,posture:0,spotter:None,second:true };
    let f = State::solutions(&b,&u,&[],&[o],false).unwrap()[0].1;
    assert_eq!(f.tn,4);
    assert!(f.candidates(&u).is_empty());
    u[1].tagged = Some(2);
    assert_eq!(f.candidates(&u),[2]);
}

#[test]
fn four_target_groups_each_use_their_own_eye_and_secondary_modifier() {
    let (b, mut u) = setup();
    for i in 1..=3 {
        let mut t = mek(30+i,1,8);
        t.pos.x += i16::from(i);
        u.push(t);
        u[0].add_weapon(WeaponType::PPC, LOC_RA, false).unwrap();
    }
    let mut d = combat::WeaponDeclaration::hold(0);
    d.target_idx = 2;
    d.weapon_mask = 1;
    d.secondary_target_idx = Some(3);
    d.secondary_weapon_mask = 14;
    d.set_extra(2,2,4);
    d.set_extra(3,3,5);
    assert!(d.valid_groups(u.len()));
    let mut isolated = u.clone();
    isolated[1].shutdown = true;
    let groups = d.groups(&u);
    assert_eq!(groups.len(), 4);
    for (index,(t,mask,secondary)) in groups.into_iter().enumerate() {
        assert_eq!((t,mask,secondary), (2+index,1<<index,index!=0));
        let tn = |ms:&[Mech]| combat::weapon_to_hit_full(&b,ms,0,t,index,0,secondary).unwrap().0;
        assert_eq!(tn(&isolated)-tn(&u),4);
    }
}

#[test]
fn review_local_survivors() {
    let (b, mut u) = setup();
    let mut company = mek(40, 0, 31);
    link(&mut company, MASTER, None);
    u[1].x6_mut().c3_parent = 41;
    u.push(company);
    validate(&u).unwrap();
    assert_eq!(saving(&b, &u), 4);
    u[3].alive = false;
    assert_eq!(saving(&b, &u), 4, "same surviving lance, 28 Dec ruling");
}
#[test]
fn review_targeting_computer_and_eye() {
    let (b, mut u) = setup();
    let tn = shot(&b, &u).unwrap();
    u[0].has_targeting_computer = true;
    assert_eq!(shot(&b, &u), Some(tn - 1));
    u[1].shutdown = true;
    assert_eq!(shot(&b, &u), Some(tn + 3));
}
#[test]
fn review_separate_lances() {
    let (b, mut u) = setup();
    let mut company = mek(40, 0, 31);
    link(&mut company, MASTER, None);
    u[1].pos.y = 23;
    u[1].x6_mut().c3_parent = 41;
    u.push(company);
    let mut other = mek(50, 0, 10);
    link(&mut other, MASTER, Some(40));
    u.push(other);
    validate(&u).unwrap();
    assert_eq!(saving(&b, &u), 4);
    u[3].alive = false;
    assert_eq!(saving(&b, &u), 0, "two disconnected lances");
    u[1].pos.y = 17;
    assert_eq!(saving(&b, &u), 2, "same lance only");
}
