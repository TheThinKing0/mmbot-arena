use bot_sim::mech::LOC_LT;

/// Core pp.183–186, 189. No gyro or switch is needed to make these weapon states meaningful.
#[test]
fn review_weapon_state_without_other_equipment() {
    use bot_sim::mech::WeaponType::*;
    for (gun, field) in [(RAC5, "jammed=1\tunjam=1"), (RocketLauncher10, "spent=1"),
        (MPod, "spent=1"), (BombastLaser, "charge=2"), (Magshot, "off=1")] {
        let mut m = unit(|_| {});
        m.weapons[0].wtype = gun;
        assert!(m.x6_empty());
        read(&mut m, &format!("w@4.0.{field}")).unwrap();
        let x = m.x6();
        match gun {
            RAC5 => assert_eq!((x.mounts[0].flags & MOUNT_JAMMED, x.unjam), (MOUNT_JAMMED, 1)),
            RocketLauncher10 | MPod => assert_ne!(x.mounts[0].flags & MOUNT_SPENT, 0),
            BombastLaser => assert_eq!(x.mounts[0].charge, 2),
            _ => assert_eq!(x.weap_off, 1),
        }
        let mut bare = unit(|_| {});
        bare.weapons[0].wtype = gun;
        assert!(wire6_read(&mut snap("FIRE", vec![bare], &[], &["WIRE6\t2"])).is_err());
    }
}

/// Core p.183. DECL supplies SINGLE, even if there is no companion DECL6 rate.
#[test]
fn review_rotary_single_history() {
    use bot_sim::mech::WeaponType::RAC5;
    let mut m = unit(|_| {});
    m.weapons[0].wtype = RAC5;
    m.num_ammo = 1;
    m.ammo[0] = bot_sim::mech::AmmoBin { wtype: RAC5, loc: LOC_LT as u8, shots: 1, destroyed: false,
        munition: bot_sim::mech::Munition::Standard };
    let d = WeaponDeclaration { weapon_mask: 1, single_mask: 1, ..WeaponDeclaration::hold(0) };
    for rows in [&["WIRE6\t2"][..], &["WIRE6\t2", "DECL6\t7\tq=1"]] {
        let mut orders = [d];
        wire6_declared(&snap("FIRE", vec![m], &[], rows), &mut orders, &mut []).unwrap();
        assert_eq!(bot_sim::ac6::check(&m, 0, true, &orders[0]), Ok(()));
        assert_eq!((orders[0].single_mask, orders[0].x6().shots[0]), (0, 1));
    }
    let bad = snap("FIRE", vec![m], &[], &["WIRE6\t2", "DECL6\t7\tk=4:0:2"]);
    assert!(wire6_declared(&bad, &mut [d], &mut []).is_err());
}

/// The pilot has already taken the hit from this pod (Core p.208).
#[test]
fn review_spent_pod_is_damage_free() {
    let mut m = unit(|x| x.cool_pods = 1);
    m.crits[LOC_LT][0] = CritSlot::CoolantPod;
    m.pilot_hits = 5;
    let mut expected = m;
    expected.crit_hit[LOC_LT][0] = true;
    expected.x6_mut().cool_pods = 0;
    spent_slot(&Board::new_flat(8, 8), &mut m, LOC_LT, 0);
    assert_eq!((m.alive, m.pilot_hits), (true, 5));
    assert_eq!(m, expected);
}

/// Core pp.204, 209. The turn starts with the damaged equipment.
#[test]
fn review_heat_after_import() {
    let mut m = unit(|x| { x.wing = 1; x.rhs = 1; });
    m.tonnage = 50;
    m.move_mode = MoveMode::Jump;
    m.hexes_moved = 6;
    m.movement_heat = bot_sim::build6::movement_heat(&m, m.move_mode, 6);
    assert_eq!(m.movement_heat, 4);
    for (rhs, heat) in [(1, 5), (2, 6)] {
        let row = format!("X6\t7\t2\twing_hits=1\trhs={rhs}");
        let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", &row]);
        wire6_read(&mut s).unwrap();
        assert_eq!(s.units[0].movement_heat, heat);
    }
}


/// Core p.186. The two MML loads have different ranges and damage even with standard missiles.
#[test]
fn review_mml_forms_and_loads() {
    use bot_sim::mech::{Munition, WeaponType::*};
    let mut m = unit(|_| {});
    m.weapons[0].wtype = MML5;
    m.num_ammo = 2;
    for (i, wt) in [MML5, MML5SRM].into_iter().enumerate() {
        m.crits[LOC_LA][2 + i] = CritSlot::Ammo(i as u8);
        m.ammo[i] = bot_sim::mech::AmmoBin { wtype: wt, loc: LOC_LA as u8, shots: 1, destroyed: false, munition: Munition::Standard };
    }
    wire6_bins(&m, "4:2:160,4:3:192").unwrap();
    for bad in ["4:2:192", "4:3:160", "4:2:128"] {
        assert!(wire6_bins(&m, bad).is_err(), "{bad}");
    }
    let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", "LOAD\t7\t4:0:192"]);
    wire6_read(&mut s).unwrap();
    assert_eq!(s.units[0].weapons[0].wtype, MML5SRM);
    // A declared Inferno shot still needs its munition when the gun can draw standard SRMs.
    let mut mixed = m;
    mixed.num_ammo = 3;
    mixed.ammo[2] = bot_sim::mech::AmmoBin { munition: Munition::Inferno, ..m.ammo[1] };
    let mut s = snap("FIRE", vec![mixed], &[], &["WIRE6\t2", "X6\t7\t2", "LOAD\t7\t4:0:199"]);
    wire6_read(&mut s).unwrap();
    let mut shots = [WeaponDeclaration { weapon_mask: 1, ..WeaponDeclaration::hold(0) }];
    wire6_declared(&s, &mut shots, &mut []).unwrap();
    assert_eq!(shots[0].bin[0], 2);

    for bad in [128, 199, 224, 256] {
        let row = format!("LOAD\t7\t4:0:{bad}");
        assert!(wire6_read(&mut snap("FIRE", vec![m], &[], &["WIRE6\t2", &row])).is_err());
    }
}

#[test]
fn review_biped_kick_leg() {
    let m = unit(|x| x.talon[1] = 1);
    for (kind, want) in [("KickLeft", 1), ("KickRight", 2)] {
        let mut s = snap("PHYS", vec![m], &[], &["WIRE6\t2"]);
        assert!(wire6_take(&["PDECL", "7", "8", kind, "0", "0"], &mut s.meta, &mut s.six).unwrap());
        assert_eq!(wire6_struck(&s, 0, &m).unwrap().leg, want);
    }
}

/// Core p.206. Two engagements exhaust a system.
#[test]
fn review_defence_count() {
    let mut m = unit(|x| x.pd[0] = PointDefence { kind: 2, loc: 2, destroyed: 0, used: 0 });
    for n in 0..=3 {
        let row = format!("pd=2,2,0,{n},0,0,0,0,0,0,0,0,0,0,0,0");
        assert_eq!(read(&mut m, &row).is_ok(), n <= 2);
        assert_eq!(m.x6().pd[0].used, n.min(2));
    }
}

#[test]
fn review_invalid_choices_rejected() {
    for value in [3, 2, 255] {
        let mut m = unit(|x| x.shield_size[0] = 2);
        assert!(read(&mut m, &format!("shield_da=5,0\tshield_dc=18,0\tshield_raised={value}")).is_err());
    }
}

#[test]
fn review_invalid_pod_location_rejected() {
    for value in [145, 4, 16, 255] {
        let mut m = unit(|x| x.cool_pods = 1);
        assert!(read(&mut m, &format!("cool_pods=1\theat_order={value}")).is_err());
    }
}

/// The state of a RISC emergency coolant system comes with every snapshot of its carrier, and a volley names beam or pulses.
#[test]
fn review_group_d_rows() {
    let root = std::path::PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap());
    let text = std::fs::read_to_string(root.join("XTRs/RISC/Wendigo-XR.mtf")).unwrap();
    let fresh = bot_sim::unit_file::parse(&text, 7, 0).unwrap();
    let mut m = fresh;
    read(&mut m, "sys_on=0\tarmor_hit_turn=0\tcoolant1=1,2,1,0,0").unwrap();
    assert!(bot_sim::mek_group_d::coolant_works(&m) && bot_sim::mek_group_d::coolant_level(&m) == 2);
    read(&mut m, "sys_on=0\tarmor_hit_turn=0\tcoolant1=0,3,1,0,1").unwrap();
    assert!(!bot_sim::mek_group_d::coolant_works(&m) && bot_sim::mek_group_d::coolant_damaged(&m));
    for wrong in ["", "\tcoolant1=2,0,0,0,0", "\tcoolant1=1,0,0,0"] {
        let row = format!("sys_on=0\tarmor_hit_turn=0{wrong}");
        assert!(read(&mut { fresh }, &row).is_err(), "{row}");
    }
    assert!(read(&mut unit(|_| {}), "coolant1=1,0,0,0,0").is_err());

    let w = (0..fresh.num_weapons as usize).find(|&w| bot_sim::mek_group_d::pulses(&fresh, w)).unwrap();
    let place = wire6_place(&fresh, w as u8).unwrap().replace('.', ":");
    let mut d = WeaponDeclaration { weapon_mask: 1 << w, target_idx: 1, ..WeaponDeclaration::hold(0) };
    let mut enemy = fresh;
    enemy.id = 8;
    let row = format!("DECL6\t7\tl={place}:2");
    wire6_declared(&snap("FIRE", vec![fresh, enemy], &[], &["WIRE6\t2", row.as_str()]), std::slice::from_mut(&mut d), &mut []).unwrap();
    assert!(bot_sim::mek_group_d::pulsed(&fresh, w, d.x6().level[w]));
    sender_has("Wire6.java", &["equals(\"Pulse\") ? 2 : 1"]);
    sender_has("X6.java", &["coolant1="]);
}
