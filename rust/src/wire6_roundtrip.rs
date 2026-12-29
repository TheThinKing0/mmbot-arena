// These checks also inspect the sender when the patched generator is supplied.
// The pure Rust assertions run in the joined crate without a Java checkout.
fn sender_has(file: &str, needles: &[&str]) {
    if let Some(root) = env::var_os("WIRE24_JAVA") {
        let body = fs::read_to_string(PathBuf::from(root).join(file)).unwrap();
        for needle in needles { assert!(body.contains(needle), "{file} missing {needle}"); }
    }
}

#[test]
fn roundtrip_start_before_movement() {
    let mut s = snap("STEP", pair(|x| x.sys_fitted = SYS_NULL), &[],
        &["WIRE6\t2", "X6\t7\t2\tsys_on=0", "X6\t8\t2", "STEP\tStart"]);
    wire6_read(&mut s).unwrap();
    let reply = wire6_step(&s);
    assert!(reply == "STEP" || reply == "STEP\t7:s2=1", "{reply}");
    let on = if reply == "STEP" { 0 } else { SYS_NULL };
    let mut fresh = unit(|x| x.sys_fitted = SYS_NULL);
    read(&mut fresh, &format!("sys_on={on}")).unwrap();
    assert_eq!(fresh.x6().sys_on, on);
    sender_has("v6_wire.py", &["step(\"Start\")"]);
    sender_has("Wire6.java", &["setModeImmediately", "sendUpdateEntity"]);
}

#[test]
fn roundtrip_heat_without_attack_reports() {
    let mut s = snap("STEP", pair(|x| x.rhs = 1), &[],
        &["WIRE6\t2", "X6\t7\t2\trhs=2\theat_order=2", "X6\t8\t2", "STEP\tHeat"]);
    wire6_read(&mut s).unwrap();
    assert_eq!(wire6_step(&s), "STEP\t7:o=0");
    sender_has("v6_wire.py", &["GamePhase.MOVEMENT_REPORT", "step(\"Heat\")"]);
}

#[test]
fn roundtrip_pending_without_volley() {
    let mut s = snap("FIRE", pair(|x| x.mounts[0].flags = MOUNT_CAPACITOR), &[],
        &["WIRE6\t2", "X6\t7\t2", "X6\t8\t2", "DECL6\t7\te=4:0"]);
    wire6_read(&mut s).unwrap();
    assert_eq!(s.units[0].mount(0).charge, 1);
    let mut fresh = unit(|x| x.mounts[0].flags = MOUNT_CAPACITOR);
    read(&mut fresh, &format!("w@4.0.charge={}", s.units[0].mount(0).charge)).unwrap();
    assert_eq!(fresh.mount(0).charge, 1);

    // The same charge beside an accepted volley is replayed from charge 0,
    // even when the mount update already reached the client. Test both orders.
    for reversed in [false, true] {
        let mut units = pair(|x| x.mounts[0].flags = MOUNT_CAPACITOR);
        units[0].weapons[0].wtype = bot_sim::mech::WeaponType::PPC;
        let mut s = snap("FIRE", units, &["DECL\t7\t0\t8\t5:0\t-1\t-\t-\t-\t-1"],
            &["WIRE6\t2", "X6\t7\t2\tw@4.0.charge=1", "X6\t8\t2", "DECL6\t7\te=4:0"]);
        if reversed { s.six.reverse(); }
        wire6_read(&mut s).unwrap();
        assert_eq!(s.units[0].mount(0).charge, 0);
        let mut d = WeaponDeclaration { weapon_mask: 2, target_idx: 1, ..WeaponDeclaration::hold(0) };
        wire6_declared(&s, std::slice::from_mut(&mut d), &mut []).unwrap();
        assert_eq!(d.x6().charge_mask, 1);
        bot_sim::special6::charge(&mut s.units[0], &d);
        assert_eq!(s.units[0].mount(0).charge, 1);
    }
    sender_has("X6.java", &["pendingMode().getName().equals(\"Charge\")", "ChargeLevel.CHARGING"]);
}

#[test]
fn roundtrip_torso_faces() {
    for mask in 0..2048 {
        let mut m = unit(|x| x.armor_kind = ARMOR_KIND_HARDENED);
        read(&mut m, &format!("armor_half={mask}")).unwrap();
        assert_eq!(m.x6().armor_half, mask);
    }
    sender_has("X6.java", &["new HitData(LOC[l], true)", "l + 7"]);
}

#[test]
fn roundtrip_visibility_at_end() {
    let mut m = unit(|x| x.sys_fitted = SYS_NULL);
    read(&mut m, "sys_on=0\twoke=1").unwrap();
    assert!(m.x6().woke);
    let s = snap("STEP", vec![m], &[], &["WIRE6\t2", "STEP\tEnd"]);
    assert_eq!(wire6_step(&s), "STEP");
    sender_has("X6.java", &["isArmorDamagedThisTurn", "getDisplacementAttacks", "\"woke\""]);
}

#[test]
fn roundtrip_shifts_every_facing() {
    let b = Board::new_flat(11, 11);
    let mut m = unit(|x| x.entity_kind = QUAD);
    m.pos = Coord::new(5, 5);
    for facing in 0..6 {
        m.facing = facing;
        let mut moves = vec![];
        bot_sim::movement::enumerate_moves(&b, &[m], 0, &mut Default::default(), &mut moves);
        for (offset, letter) in [(5, "Q"), (1, "W"), (4, "Z"), (2, "X")] {
            let dest = m.pos.neighbor((facing + offset) % 6);
            let mv = moves.iter().find(|c| c.dest == dest && c.facing == facing && c.mp_spent == 2 && c.mode == MoveMode::Walk).unwrap();
            assert_eq!(routes(&b, &[m], 0, mv), [letter]);
        }
    }
    sender_has("Wire6.java", &["case 'Z' -> MoveStepType.LATERAL_RIGHT_BACKWARDS", "case 'X' -> MoveStepType.LATERAL_LEFT_BACKWARDS"]);
}

// Core pp.195–196, 208. Exercise the UNIT reader on the actual slot layout.
fn stock_row(rel: &str, mp: [u8; 2], fields6: &str, spent: bool, pending: Option<Pending>) -> R<Row> {
    let root = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
    let m = mtf::parse_mtf_file(root.join(rel), 7, 0).unwrap();
    let mut bins = vec![];
    for (l, slots) in m.crits.iter().enumerate() {
        for (k, slot) in slots.iter().enumerate() {
            match slot {
                CritSlot::Ammo(i) => bins.push(format!("{l}:{k}:{}", m.ammo[*i as usize].shots)),
                CritSlot::CoolantPod => bins.push(format!("{l}:{k}:{}", u8::from(!spent || l != bot_sim::mech::LOC_LT))),
                _ => {}
            }
        }
    }
    let csv = |v: &[u8]| v.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
    let mask = pending.unwrap_or_default().1.map(|n| n.to_string()).join(",");
    let line = format!("UNIT\t7\t0\tstock\t1\t1\t0\t4\t5\t0\t0\t0\t0\t0\t0\t0\t0\t0\t{}\t{}\t{}\t{}\t0\t{mask}\t{}\t1000\t-\t{}",
        csv(&m.max_armor), csv(&m.max_internal), mp[0], mp[1], if bins.is_empty() { "-".into() } else { bins.join(",") },
        m.max_armor.iter().map(|&a| u32::from(a)).sum::<u32>());

    let mut row = super::unit(&line.split('\t').collect::<Vec<_>>(), &HashMap::from([("stock".into(), vec![rel.into()])]),
        &root, None, &[], None, &Board::new_flat(8, 8), pending)?;
    read(&mut row.m, fields6)?;
    check_mp(row.id, &row.m, &mut row.view, row.mp)?;
    Ok(row)
}

#[test]
fn fix24_spent_shield_mp() {
    let path = "3145/Davion/Black Knight BLK-NT-2Y.mtf";
    let row = |mp, da, dc, p| stock_row(path, mp, &format!("shield_da=0,{da}\tshield_dc=0,{dc}"), false, p);
    assert_eq!(row([3,5], 5, 1, None).unwrap().m.effective_walk_mp(), 3);
    assert_eq!(row([4,6], 5, 0, None).unwrap().m.effective_walk_mp(), 4);
    assert!(row([3,5], 5, 0, None).is_err());
    let m = row([3,5], 1, 6, None).unwrap().m;
    let mut hits = [0; 8];
    hits[LOC_RA] = 1 << m.crits[LOC_RA].iter().position(|s| matches!(s, CritSlot::Shield(_))).unwrap();
    assert_eq!(row([4,6], 0, 1, Some((0, hits))).unwrap().m.effective_walk_mp(), 4);
}

#[test]
fn fix24_spent_pod() {
    use bot_sim::mech::{LOC_LT, LOC_RT};
    let mut m = stock_row("3055U/Colossus CL-P3.mtf", [3,5], "cool_pods=3", true, None).unwrap().m;
    let b = Board::new_flat(8, 8);
    for (l, count) in [(LOC_LT, 3), (LOC_RT, 2)] {
        let fresh = mtf::parse_mtf_file(PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap()).join("3055U/Colossus CL-P3.mtf"), 7, 0).unwrap();
        let k = fresh.crits[l].iter().position(|s| *s == CritSlot::CoolantPod).unwrap();
        assert_eq!(m.crits[l][k], if l == LOC_LT { CritSlot::Inert } else { CritSlot::CoolantPod });
        bot_sim::combat::live_spent_crit(&b, &mut m, l, k);
        assert_eq!(m.x6().cool_pods, count);
    }
}

#[test]
fn fix24_kick_proof() {
    let mut units = pair(|x| x.talon[1] = 1);
    units[0].tonnage = 30;
    units[0].facing = 0;
    units[1].pos = Coord::new(1, 0);
    let s = snap("PHYS", units, &[], &[]);
    for (leg, name) in [(1, "KickLeft"), (2, "KickRight"), (0, "KickRight")] {
        let d = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::Kick, physical_twist: 0,
            table: bot_sim::combat::PhysTable::Full, x6: PhysicalX6 { leg, ..PhysicalX6::NONE } };
        assert_eq!(kick_leg(&s.b, &s.units, d).unwrap(), (name, None));
    }
}

#[test]
fn fix24_legacy_history() {
    for kind in ["KickLeft", "KickRight"] {
        let mut s = snap("PHYS", pair(|_| {}), &[], &[]);
        let row = ["PDECL", "7", "8", kind, "0", "0"];
        if !wire6_take(&row, &mut s.meta, &mut s.six).unwrap() { s.meta.push(fields(&row.join("\t"))); }
        wire6_read(&mut s).unwrap();
        assert!(s.six.is_empty());
        assert_eq!(wire6_struck(&s, 0, &s.units[0]).unwrap().leg, if kind == "KickLeft" { 1 } else { 2 });
    }
    assert!(wire6_read(&mut snap("STEP", pair(|_| {}), &[], &["STEP\tHeat"])).is_err());
}

#[test]
fn fix24_failed_shield() {
    for (lost, offered) in [(0, true), (1, false)] {
        let mut m = unit(|x| x.sys_fitted = SYS_BLUE_SHIELD);
        read(&mut m, &format!("sys_on=0\tblue_turns=6\tblue_lost={lost}")).unwrap();
        assert_eq!(bot_sim::pd6::shield_offered(&m), offered);
    }
}

#[test]
fn fix24_heat_total() {
    for (mode, movement, extra) in [(MoveMode::Walk, 1, 0), (MoveMode::Run, 6, 0), (MoveMode::Jump, 4, 0),
            (MoveMode::Jump, 4, 7), (MoveMode::Jump, 4, 10)] {
        let mut units = pair(|x| x.wing = 1);
        let m = &mut units[0];
        if mode == MoveMode::Run { m.engine_type = bot_sim::mech::EngineType::XXL; }
        (m.moved_this_turn, m.move_mode, m.movement_heat, m.hexes_moved) = (true, mode, movement, 5);
        let mut s = snap("STEP", units, &[], &["WIRE6\t2", "STEP\tHeat", "X6\t7\t2\twing_hits=1", "X6\t8\t2",
            &if mode == MoveMode::Jump { format!("WARM\t7\t{}\t{movement}", movement + extra) }
                else { format!("WARM\t7\t{}", movement + extra) }]);
        wire6_read(&mut s).unwrap();
        assert_eq!((s.units[0].movement_heat, s.units[0].weapon_heat_this_turn), (movement, extra));
    }
}

#[test]
fn fix24_turret_hold() {
    let s = snap("FIRE", pair(|x| {
        x.entity_kind = QUAD;
        x.mounts[0].flags = MOUNT_QUAD_TURRET;
        x.turret_facing = 2;
        x.turret_locked = 1;
    }), &[], &["WIRE6\t2"]);
    assert_eq!(wire6_fire(&s, 0, &WeaponDeclaration::hold(0), &[], "PASS\t7".into()).unwrap(), "PASS\t7");
}

#[test]
fn fix24_worker_capabilities() {
    let answer = worker_answer(b"\nWIRE6?\n".to_vec());
    let expected = if EquipmentSwitches::of_program().on(bot_sim::equipment_switches::TAG_STEP) { "WIRE6\t2\tTAG" }
        else if bot_sim::area6::enabled() { "WIRE6\t2\tTAGIV" } else { "WIRE6\t2" };
    assert_eq!(answer.unwrap(), expected);
    assert!(wire6_read(&mut snap("TAG", pair(|_| {}), &[], &[])).is_err());
}

#[test]
fn fix24_java_contract() {
    sender_has("Wire6.java", &["getAmmoType().isTorpedo()", "ChargeLevel.CHARGED", "retained"]);
    sender_has("X6.java", &["M_EXPLOSIVE", "\"blue_lost\"", "misc.isHit()"]);
    sender_has("v6_wire.py", &["Wire6.waiting", "Wire6.preview", "WIRE6 capability", "if (spotter == null && Wire6.on()) continue", "!tagStep"]);
}

// Core pp.127,187–188,193. Feed Java's explicit codes through both bin and gun lookup.
#[test]
fn fix24_stock_loads() {
    let root = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
    for (path, code) in [("3025 CCE/Light/Javelin JVN-10U.mtf", 224),
                         ("Force Packs/Third Star League/Kintaro KTO-22.mtf", 143)] {
        let text = fs::read_to_string(root.join(path)).unwrap();
        let mut m = mtf::parse_mtf_str(&text, 7, 0).unwrap();
        let i = (0..m.num_ammo as usize).find(|&i| if code == 224 {
            m.x6().torpedo_bins >> i & 1 != 0
        } else { m.ammo[i].munition == bot_sim::mech::Munition::NarcExplosive }).unwrap();
        let w = (0..m.num_weapons as usize).find(|&w| bot_sim::fire6::bin_feeds(&m, w, i)).unwrap();
        let loc = m.ammo[i].loc as usize;
        let slot = m.crits[loc].iter().position(|&c| c == CritSlot::Ammo(i as u8)).unwrap();
        let bin = format!("{loc}:{slot}:{code}");
        wire6_loadout(&mut m, &text, &[&bin], false).unwrap();
        assert!(wire6_loadout(&mut m, &text, &[&bin, &bin], false).is_err());
        assert!(wire6_loadout(&mut m, &text, &[&format!("{loc}:{slot}:128")], false).is_err());
        let place = wire6_place(&m, w as u8).unwrap().replace('.', ":");
        let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", "X6\t7\t2", &format!("LOAD\t7\t{place}:{code}")]);
        wire6_read(&mut s).unwrap();
    }
}

// Core pp.37,185. A bare STEP would leave the real Strider uncharged.
#[test]
fn fix24_bombast_start() {
    let path = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap()).join("3058Uu/Strider SR1-OX.mtf");
    let mut units = pair(|_| {});
    units[0] = mtf::parse_mtf_file(path, 7, 0).unwrap();
    units[0].pos = Coord::new(3, 6);
    units[0].gunnery = 4;
    units[1].pos = Coord::new(3, 1);
    let gun = units[0].weapons.iter().position(|w| w.wtype == bot_sim::mech::WeaponType::BombastLaser).unwrap();
    let place = wire6_place(&units[0], gun as u8).unwrap();
    let mut s = snap("STEP", units, &[], &["WIRE6\t2", "X6\t7\t2", "X6\t8\t2", "STEP\tStart"]);
    wire6_read(&mut s).unwrap();
    assert_eq!(wire6_step(&s), format!("STEP\t7:c{place}=2"));
}

/// Core pp.78, 194, 196, 224. The accepted charge has the same weapon from either seat.
#[test]
fn admit5_charge_both_seats() {
    use bot_sim::mech::MeleeWeapon;
    for team in [0, 1] {
        for choice in 0..=2 {
            let mut ms = pair(|x| x.spikes = 2);
            ms[0].melee_weapon[1] = MeleeWeapon::Lance;
            ms[0].team = team;
            ms[1].team = 1 - team;
            ms[1].id = 1;
            ms[1].pos = Coord::new(1, 0);
            ms[0].facing = 0;
            ms[0].move_mode = MoveMode::Run;
            ms[0].moved_this_turn = true;
            let mut s = snap("FIRE", ms, &[], &["WIRE6\t2", "X6\t7\t2", "X6\t8\t2"]);
            let line = format!("CDORDER\t1\t7\t8\t0\t3\t1\t0\t{choice}");
            assert!(wire6_take(&line.split('\t').collect::<Vec<_>>(), &mut s.meta, &mut s.six).unwrap());
            read_charge_orders(&s.b, &s.ids, &s.meta, &mut s.units, false).unwrap();
            wire6_read(&mut s).unwrap();
            assert_eq!(s.units[0].x6().charge_weapon, choice);
            assert_eq!(s.units[0].charge.unwrap().target_idx, 1);
        }
    }
}

/// Core pp.207-208. A final consumed layer and the following undamaged turn must survive a fresh import.
#[test]
fn admit5_remaining_masks() {
    let mut m = unit(|x| { x.harjel[2] = 3; x.slot_armored[2] = 1; });
    assert!(read(&mut m, "slot_armored=0,0,0,0,0,0,0,0").is_err(), "HarJel II/III needs this turn's mask");
    let mut m = unit(|x| { x.harjel[2] = 3; x.slot_armored[2] = 1; });
    read(&mut m, "slot_armored=0,0,0,0,0,0,0,0\tarmor_hit_turn=4").unwrap();
    assert!(!bot_sim::gear6::absorbs(&mut m, 2, 0));
    m.armor[2] -= 5;
    bot_sim::gear6::repair(std::slice::from_mut(&mut m));
    let remaining = m.armor[2];
    assert_eq!(remaining + 1, m.max_armor[2]);
    read(&mut m, "slot_armored=0,0,0,0,0,0,0,0\tarmor_hit_turn=0").unwrap();
    bot_sim::gear6::repair(std::slice::from_mut(&mut m));
    assert_eq!(m.armor[2], remaining);
}

/// A lobby load on a stock gun has the same admission gate as an MTF load.
#[test]
fn admit5_precision_on_stock_gun() {
    use bot_sim::mech::{WeaponType, Munition};
    let mut m = unit(|_| {});
    m.is_clan = false;
    m.num_ammo = 0;
    m.crit_counts[LOC_LA] = 1;
    m.weapons[0].wtype = WeaponType::AC10;
    m.add_ammo(WeaponType::AC10, LOC_LA, 2);
    wire6_loadout(&mut m, "", &["4:1:132,4:2:128"], bot_sim::unit_file::admitted(Item::SpecialMunition)).unwrap();
    assert_eq!((m.ammo[0].munition, m.ammo[0].shots), (Munition::Precision, 6));
    assert_eq!(m.ammo[1].munition, Munition::Standard);
    assert!(wire6_loadout(&mut m, "", &["4:1:130"], true).is_err());
}

#[test]
fn admit5_generated_rows() {
    sender_has("v6_wire.py", &["Wire6.chargeOrder", "Wire6.privateBin"]);
    sender_has("Wire6.java", &["chargeOrder(", "privateBin(", "hexLoad("]);
    sender_has("X6.java", &["r.always(\"armor_hit_turn\"", "isOriginalArmored()"]);
}

/// Core pp.123,192. A hex-only declaration has no unit weapon to which OWNBIN could belong.
#[test]
fn admit5_own_hex_bin_is_not_a_unit_shot() {
    use bot_sim::mech::{WeaponType, Munition};
    let mut ms = pair(|_| {});
    ms[1].team = 0;
    ms[1].num_ammo = 0;
    ms[1].crit_counts[LOC_LA] = 1;
    ms[1].weapons[0].wtype = WeaponType::SRM6;
    ms[1].add_ammo(WeaponType::SRM6, LOC_LA, 2);
    ms[1].ammo[1].munition = Munition::Inferno;
    let mut s = snap("FIRE", ms, &["PHASE\t1\t1\t0\t0", "USED\t1\t0", "POOL\t7",
        "DECL\t8\t0\t-1\t-\t-1\t-\t-\t-\t-1", "XHEX\t8\t4:0\t3\t2\t0\t0",
        "OWNBIN\t8\t4:0\t4:2"], &["WIRE6\t2", "X6\t7\t2", "X6\t8\t2", "LOAD\t8\t4:0:135"]);
    wire6_read(&mut s).unwrap();
    let cap = capture(&s).unwrap();
    assert_eq!(cap.own[0].bin, bot_sim::combat::NO_BIN);
    assert_eq!(cap.hex[0].x6().bin, 2);
    assert_eq!(cap.own_hex, [(1, 0, 1)]);
    s.units[1].team = 1;
    assert!(capture(&s).is_err(), "an enemy may never send a private bin");
}

/// Core p.208. A slot hit in the snapshot is already resolved, including the leak.
#[test]
fn admit5_harjel_import_does_not_replay_the_leak() {
    let mut m = unit(|x| x.harjel[LOC_LA] = 1);
    m.crits[LOC_LA][1] = CritSlot::HarJel;
    spent_slot(&Board::new_flat(8, 8), &mut m, LOC_LA, 1);
    assert_eq!(m.x6().harjel[LOC_LA], 0);
    assert!(!m.hull_breached(LOC_LA), "only UNIT reports the resulting breach");
}
