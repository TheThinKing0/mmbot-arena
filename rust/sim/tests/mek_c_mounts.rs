//! Direct comparisons are refreshed by MountOracleTest in the kit's Java package.
use bot_sim::{combat::{self, WeaponDeclaration}, hex::{Board, Coord}, mech::*, mek_turrets as turret, mek_mortars as mortar};
use std::collections::HashMap;

fn load(file: &str) -> Mech {
    let root = std::path::PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap());
    let mut m = bot_sim::mtf::parse_mtf_file(root.join(file), 0, 0).unwrap_or_else(|e| panic!("{file}: {e}"));
    m.pos = Coord::new(6, 22);
    m.facing = 0;
    m.gunnery = 4;
    m.piloting = 5;
    m
}

#[test]
#[ignore = "set BOT_MEKS_C=1 and MEK_C_CASES to MountOracleTest's output"]
fn mek_c_mounts_vs_java() {
    assert!(bot_sim::mek_c::enabled());
    let source = std::fs::read_to_string(std::env::var_os("MEK_C_CASES").unwrap()).unwrap();
    let mut units = HashMap::new();
    let mut checks = [0; 4];
    let mut b = Board::new_flat(15, 28);
    let mut t = Mech::from_template(1, 1, 0);
    for row in source.lines() {
        let (name, values) = row.split_once('\t').unwrap();
        let mut a = *units.entry(name).or_insert_with(|| load(name));
        let (kind, values) = values.split_once(' ').unwrap();
        let numbers: Vec<i32> = values.split_whitespace().map(|v| v.parse().unwrap()).collect();
        let CritSlot::Weapon(w) = a.crits[numbers[0] as usize][numbers[1] as usize] else { panic!("wrong mount {row}") };
        let w = usize::from(w);
        match kind {
            "arc" => {
                let (twist, f, dir) = (numbers[2] as i8, numbers[3] as u8, numbers[4] as u8);
                t.pos = a.pos.neighbor(dir).neighbor(dir);
                turret::read(&mut a, w, f, true, &mut 0).unwrap();
                assert_eq!(turret::can_bear(&a, w, twist, t.pos), numbers[5] == 1, "{row}");
                assert_eq!(combat::weapon_to_hit_full(&b, &[a,t], 0, 1, w, twist, false).is_some(),
                    numbers[5] == 1, "{row}");
                checks[0] += 1;
            }
            "direct" | "indirect" | "spotted" => {
                let indirect = kind != "direct";
                b.get_mut(Coord::new(6,19)).elevation = if indirect { 4 } else { 0 };
                t.pos = Coord::new(6, 22 - numbers[2] as i16);
                let tn = if kind == "spotted" {
                    let mut observer = Mech::from_template(2, 0, 0);
                    observer.pos = Coord::new(6, 14);
                    let ms = [a,t,observer];
                    let mut d = WeaponDeclaration::hold(0);
                    d.target_idx = 1;
                    d.weapon_mask = 1 << w;
                    bot_sim::spotter_plan::set_named(&mut d, Some(2));
                    let plan = bot_sim::spotter_plan::plan(&b, &ms, &[d]);
                    combat::weapon_to_hit_planned(&b, &ms, 0, 1, w, 0, false, &plan)
                } else { combat::weapon_to_hit_full(&b, &[a,t], 0, 1, w, 0, false) }.map(|v| (v.0,v.2));
                assert_eq!(tn, (numbers[3] <= 12).then_some((numbers[3], indirect)), "{row}");
                b.get_mut(Coord::new(6,19)).elevation = 0;
                checks[1 + usize::from(indirect) + usize::from(kind == "spotted")] += 1;
            }
            _ => panic!("unknown fixture {row}"),
        }
    }
    assert_eq!(units.len(), 14);
    assert_eq!(checks, [1980, 112, 14, 14]);
    eprintln!("{} designs, arc/direct/indirect/spotted {checks:?}", units.len());
}

#[test]
#[ignore = "requires BOT_MEKS_C=1 and the MTF root"]
fn mek_c_independent_shoulders_and_lock() {
    let a = load("ProtoTypes/Stiletto STO-6S.mtf");
    let mut t = Mech::from_template(1, 1, 0);
    t.pos = Coord::new(6,20);
    let mut other = t;
    other.id = 2;
    other.pos = Coord::new(6,24);
    let mut d = WeaponDeclaration::hold(0);
    d.target_idx = 1;
    d.secondary_target_idx = Some(2);
    d.torso_twist = 1;
    for w in 0..a.num_weapons as usize {
        if !turret::mounted(&a, w) { continue; }
        if a.weapons[w].loc as usize == LOC_LT { d.weapon_mask |= 1 << w; }
        else { d.secondary_weapon_mask |= 1 << w; }
    }
    turret::settle(&[a,t,other], &mut d);
    assert_eq!((d.weapon_mask.count_ones(), d.secondary_weapon_mask.count_ones()), (2,2));
    assert_eq!(d.posture(), 1);
    let mut fixed = a;
    turret::apply(&mut fixed, &d, true);
    for w in 0..a.num_weapons as usize {
        if !turret::mounted(&a, w) { continue; }
        let left = a.weapons[w].loc as usize == LOC_LT;
        assert_eq!(turret::can_bear(&fixed,w,1,t.pos), left);
        assert_eq!(turret::can_bear(&fixed,w,1,other.pos), !left);
    }
    let mut damaged = a;
    let k = a.crits[LOC_RT].iter().position(|&s| s == CritSlot::ShoulderTurret).unwrap();
    combat::live_spent_crit(&Board::new_flat(15,28), &mut damaged, LOC_RT, k);
    turret::settle(&[damaged,t,other], &mut d);
    assert_eq!(d.secondary_weapon_mask, 0);
    assert_eq!(d.weapon_mask.count_ones(), 2);
}

#[test]
#[ignore = "requires BOT_MEKS_C=1 and the MTF root"]
fn mek_c_mortar_shells_and_unspotted_order() {
    let mut a = load("3058Uu/Crossbow D.mtf");
    let w = a.weapons.iter().position(|g| mortar::mortar(g.wtype)).unwrap();
    let mut t = Mech::from_template(1, 1, 0);
    t.pos = Coord::new(6, 15);
    let mut b = Board::new_flat(15, 28);
    b.get_mut(Coord::new(6, 19)).elevation = 4;
    let mut d = WeaponDeclaration::hold(0);
    d.target_idx = 1;
    d.weapon_mask = 1 << w;
    bot_sim::spotter_plan::assign_fixed(&b, &[a,t], std::slice::from_mut(&mut d), 0);
    assert_eq!(d.weapon_mask, 1 << w);
    assert!(bot_sim::spotter_plan::named(&d).is_none());
    let wt = a.weapons[w].wtype;
    let before = a.ammo_for(wt);
    let mut ms = [a,t];
    combat::resolve_weapon_phase(&mut b.clone(), &mut ms, &[d], &mut bot_sim::rng::Rng::new(3));
    assert_eq!(ms[0].ammo_for(wt), before - 1);
    assert_eq!(ms[0].weapon_heat_this_turn, 10);
    for bin in a.ammo.iter_mut().filter(|v| v.wtype == wt) { bin.munition = Munition::MortarFlare; }
    assert!(!a.weapon_ready(w));
    assert_eq!(a.ammo_for(wt), 0);
    assert_eq!(wt.ammo_explosion_dmg_per_shot(), 16);
}

#[test]
fn mek_c_override_rolls() {
    use bot_sim::mek_c;
    let b = Board::new_flat(8, 8);
    for (heat, roll, extra, hits, down) in [(14,2,7,1,false), (18,2,8,2,true),
        (18,4,7,0,false), (22,5,7,0,true), (26,8,7,0,false)] {
        let mut m = Mech::from_template(0, 0, 0);
        m.x6_mut().mek_c1 |= mek_c::OVERRIDE;
        let mut rng = (0..1000).map(bot_sim::rng::Rng::new).find(|r| r.clone().roll_2d6() == extra).unwrap();
        mek_c::override_check(&b, &mut m, 4 + 2 * ((heat - 14) / 4), roll, &mut rng);
        assert_eq!((m.engine_hits, m.shutdown), (hits, down));
        assert!(m.x6().mek_c1 & mek_c::OVERRIDE != 0);
    }
}

#[test]
fn mek_c_improved_atm_payment_and_clusters() {
    use bot_sim::rng::Rng;
    use bot_sim::hex::Coord;
    for indirect in [false,true] {
        let mut b = Board::new_flat(15, 15);
        let mut a = Mech::new_empty(0, 0, 0, "Launcher", 55, 1000, true, EngineType::Standard,
            true, 5, 0, 10, [30;11], [true;2], [true;2]);
        a.pos = Coord::new(6, 10);
        a.facing = 0;
        a.gunnery = 4;
        a.add_weapon(WeaponType::IATM9, LOC_RT, false);
        a.add_ammo(WeaponType::IATM9, LOC_LT, 1);
        // Keep the struck sections free of ammunition and weapons so a
        // through-armour critical cannot add blast damage to these totals.
        let mut t = Mech::new_empty(1, 1, 0, "Target", 100, 1000, false, EngineType::Standard,
            true, 5, 0, 10, [40;11], [true;2], [true;2]);
        t.pos = Coord::new(6, 5);
        t.armor = [40;11];
        t.max_armor = t.armor;
        let mut spot = Mech::from_template(2, 0, 0);
        spot.pos = Coord::new(6, 4);
        if indirect { b.get_mut(Coord::new(6, 7)).elevation = 4; }
        let mut order = WeaponDeclaration::hold(0);
        order.weapon_mask = 1;
        order.target_idx = 1;
        if indirect { bot_sim::spotter_plan::set_named(&mut order, Some(2)); }
        let mut outcomes = std::collections::BTreeSet::new();
        for seed in 0..150 {
            let mut ms = [a,t,spot];
            combat::resolve_weapon_phase(&mut b.clone(), &mut ms, &[order], &mut Rng::new(seed));
            let loss = t.total_armor() - ms[1].total_armor();
            let paid = indirect || loss != 0;
            assert_eq!(ms[0].ammo[0].shots, 7 - u16::from(paid));
            assert_eq!(ms[0].weapon_heat_this_turn, 6 * u8::from(paid));
            outcomes.insert(loss);
        }
        assert!(outcomes.contains(&0) && outcomes.contains(&18), "{outcomes:?}");
        assert_eq!(outcomes.contains(&10), indirect);
        if !indirect { assert_eq!(outcomes.len(), 2, "{outcomes:?}"); }
    }
}

// PhysicalAttackAction.setCommonModifiers adds one for modular armour.
// The hit number is part of the two-leg proof checked by LeaguePhysical.
#[test]
fn mek_c_modular_kick_proof() {
    let b = Board::new_flat(8, 8);
    let mut a = Mech::from_template(0, 0, 0);
    let mut t = Mech::from_template(1, 1, 0);
    a.pos = Coord::new(3, 4);
    a.facing = 0;
    t.pos = a.pos.neighbor(0);
    let proof = |m: &Mech| [0, 1].map(|leg| combat::kick_to_hit_with_leg(&b, m, &t, leg).unwrap());
    let plain = proof(&a);
    a.x6_mut().mek_c1 |= bot_sim::mek_c::PLATES;
    assert_eq!(proof(&a), plain.map(|tn| tn + 1));
    a.x6_mut().mek_c1 &= !bot_sim::mek_c::PLATES;
    assert_eq!(proof(&a), plain);
}
