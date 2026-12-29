// Core pp.182,186,192. The integral round belongs to a launcher, never an external bin.
#[test]
fn fix27_quickdraw_inferno() {
    use bot_sim::{combat::BIN_AUTO, fire6, mech::Munition, table6};
    let root = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
    let mut m = mtf::parse_mtf_file(root.join("3050U/Quickdraw QKD-5M.mtf"), 7, 0).unwrap();
    let w = weapon_at(&m, "1:11").unwrap();
    assert!(table6::one_shot(&m, w));
    let bins = m.ammo;
    read(&mut m, "w@1.11.round=135").unwrap();
    assert!(wire6_integral(&mut m, w, "135", false).is_err());
    let shot = fire6::altered(&m, w, BIN_AUTO).unwrap();
    assert_eq!((shot.munition, shot.spec.damage, shot.spec.target_heat), (Munition::Inferno, 0, 2));
    assert_eq!(fire6::bin_of(&m, w, Munition::Inferno), None);
    assert!(!bot_sim::munition6::live_inferno(&m), "no explosive bin");
    let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", "LOAD\t7\t1:11:135", "X6\t7\t2\tw@1.11.round=135"]);
    wire6_read(&mut s).unwrap();
    let mut d = WeaponDeclaration { weapon_mask: 1 << w, ..WeaponDeclaration::hold(0) };
    wire6_declared(&s, std::slice::from_mut(&mut d), &mut []).unwrap();
    assert_eq!(d.bin[w], BIN_AUTO);
    assert_eq!(fire6::announced(&m, &d)[w], BIN_AUTO);
    let mut target = Mech::from_template(0, 1, 1);
    (m.pos, m.facing, target.pos, target.facing) = (Coord::new(4, 6), 0, Coord::new(4, 3), 3);
    target.team = 1;
    d.target_idx = 1;
    let mut most = 0;
    for seed in 0..100 {
        let mut pair = [m, target];
        bot_sim::combat::begin_round(&mut pair);
        bot_sim::combat::resolve_weapon_phase(&mut s.b.clone(), &mut pair, &[d], &mut bot_sim::rng::Rng::new(seed));
        assert_eq!(pair[1].armor, target.armor);
        assert_eq!(pair[0].ammo, bins);
        assert!(!pair[0].weapon_ready(w));
        most = most.max(pair[1].outside_heat);
    }
    assert_eq!(most, 8);
    let mut hex = m;
    assert_eq!(fire6::draw_burst(&mut hex, w, BIN_AUTO, 1), 1);
    assert_eq!(fire6::draw_burst(&mut hex, w, BIN_AUTO, 1), 0);
    assert_eq!(hex.ammo, bins);
    table6::spend(&mut m, w);
    assert!(!m.weapon_ready(w));
    assert_eq!(m.ammo, bins);
}

fn fix27_launcher(flags: u16) -> Mech {
    let mut m = unit(|x| x.mounts[0].flags = flags);
    for slot in m.crits.iter_mut().flatten() {
        if *slot == CritSlot::Weapon(0) { *slot = CritSlot::Empty; }
    }
    m.weapons[0].loc = 4;
    m.crits[4][0] = CritSlot::Weapon(0);
    m.crit_counts[4] = 1;
    m
}

#[test]
fn fix27_improved_mml() {
    use bot_sim::{fire6, mech::{Munition, WeaponType::*}};
    let mut m = fix27_launcher(MOUNT_IMPROVED_ONE_SHOT);
    m.weapons[0].wtype = MML5;
    read(&mut m, "w@4.0.round=199").unwrap();
    assert_eq!(m.weapons[0].wtype, MML5SRM);
    assert_eq!(fire6::munition(&m, 0, 255), Munition::Inferno);
    m.settle_loads();
    assert_eq!(m.weapons[0].wtype, MML5SRM);
    for bad in ["w@4.0.round=135", "w@4.0.round=167", "w@5.0.round=128"] {
        assert!(read(&mut m, bad).is_err(), "{bad}");
    }
}

// Core pp.188,193–194. Java's homing pod is M_STANDARD, not an Arrow IV homing missile.
#[test]
fn fix27_pod_swaps() {
    use bot_sim::mech::{Munition::*, WeaponType::*};
    for weapon in [INarcBeacon, NarcBeacon, ClanNarcBeacon, SRM4] {
        let mut m = unit(|_| {});
        m.num_ammo = 1;
        m.ammo[0].wtype = weapon;
        m.ammo[0].munition = Standard;
        m.ammo[0].shots = weapon.spec().ammo_per_ton;
        m.crits[2][0] = CritSlot::Ammo(0);
        m.crit_counts[2] = 1;
        for (code, want) in [(143, NarcExplosive), (144, NarcHaywire), (145, NarcEcm), (146, NarcNemesis), (128, Standard)] {
            let legal = weapon == INarcBeacon || code == 128 || weapon == NarcBeacon && code == 143;
            let mut candidate = m;
            let result = wire6_loadout(&mut candidate, "", &[&format!("2:0:{code}")], true);
            assert_eq!(result.is_ok(), legal, "{weapon:?} {code}: {result:?}");
            if legal {
                m = candidate;
                assert_eq!(m.ammo[0].munition, want);
            }
        }
    }
}

// Core pp.192,197. The surviving critical slot records the physical link even
// when the stock bin gave no bonus.
#[test]
fn fix27_guidance_after_a_change() {
    use bot_sim::{guidance, mech::{Munition, WeaponType::LRM15}};
    let mut m = unit(|_| {});
    m.weapons[0].wtype = LRM15;
    m.weapons[0].loc = 4;
    m.crits[4][2] = CritSlot::ArtemisIV(0);
    m.crit_counts[4] = 3;
    m.num_ammo = 1;
    m.ammo[0].wtype = LRM15;
    m.ammo[0].munition = Munition::Standard;
    m.ammo[0].shots = 8;
    m.crits[2][0] = CritSlot::Ammo(0);
    m.crit_counts[2] = 1;
    assert!(!guidance::guides(&m, 0));
    wire6_loadout(&mut m, "", &["2:0:148"], true).unwrap();
    assert!(guidance::guides(&m, 0));
    assert_eq!(m.weapons[0].clear_cluster_mod(), 2);
    let mut clan = m;
    clan.is_clan = true;
    clan.weapons[0].wtype = bot_sim::mech::WeaponType::ClanLRM15;
    clan.ammo[0].wtype = clan.weapons[0].wtype;
    clan.crits[4][1..=2].fill(CritSlot::ArtemisV(0));
    wire6_loadout(&mut clan, "", &["2:0:149"], true).unwrap();
    assert_eq!(clan.weapons[0].clear_cluster_mod(), 3);
    wire6_loadout(&mut m, "", &["2:0:128"], true).unwrap();
    assert!(!guidance::guides(&m, 0));
    m.crit_hit[4][2] = true;
    wire6_loadout(&mut m, "", &["2:0:148"], true).unwrap();
    assert!(!guidance::guides(&m, 0));
}

#[test]
fn fix27_sender() {
    sender_has("Wire6.java", &["!on() || m.entityIsQuad()", "integralLoad("]);
    sender_has("X6.java", &["p + \"round\""]);
    sender_has("v6_wire.py", &["!Wire6.armBarred(unit, loc)"]);
}

#[test]
fn fix27_integral_guidance() {
    use bot_sim::{guidance, mech::{Munition, WeaponType::LRM15}, fire6};
    let mut m = fix27_launcher(MOUNT_ONE_SHOT);
    m.weapons[0].wtype = LRM15;
    m.weapons[0].loc = 4;
    m.crits[4][1] = CritSlot::ArtemisIV(0);
    m.crit_counts[4] = 2;
    read(&mut m, "w@4.0.round=148").unwrap();
    assert_eq!(fire6::drawn(&m, 0, 255), Munition::ArtemisIv);
    assert!(guidance::guides(&m, 0));
    read(&mut m, "w@4.0.round=128").unwrap();
    assert!(!guidance::guides(&m, 0));
    let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", "X6\t7\t2\tw@4.0.round=128", "LOAD\t7\t4:0:148"]);
    assert!(wire6_read(&mut s).is_err());
}

#[test]
fn fix27_kit_gate() {
    sender_has("../ui_pack/LobbyCompatibility.java", &["return loadWarning(unit)", "AmmoTypeEnum.SBGAUSS"]);
}


// Core pp.182–194. Compare the label's meaning independently of the number
// assigned to it by X6.munition. Exercise both legacy and extended readers.
fn fix27_choice(m: Mech, text: &str, f: &[&str]) -> R<usize> {
    use bot_sim::{fire6, table6, mech::Munition::*};
    let [_, key, at, family, flag, form, code] = *f else { return Err("load table fields".into()) };
    let form = number::<usize>(form)?;
    let kind = match flag {
        "M_STANDARD" | "M_TORPEDO" | "M_EXTENDED_RANGE" | "M_HIGH_EXPLOSIVE" => Standard,
        "M_CLUSTER" if matches!(family, "SBGAUSS" | "MPOD") => Standard,
        "M_CLUSTER" => Cluster,
        "M_ARMOR_PIERCING" => ArmorPiercing, "M_FLAK" => Flak,
        "M_PRECISION" => Precision, "M_CASELESS" => Caseless,
        "M_AX_HEAD" => Acid, "M_INFERNO" => Inferno, "M_SEMIGUIDED" => SemiGuided,
        "M_ARTEMIS_CAPABLE" => ArtemisIv, "M_ARTEMIS_V_CAPABLE" => ArtemisV, "M_NARC_CAPABLE" => NarcEquipped,
        "M_NARC_EX" | "M_EXPLOSIVE" => NarcExplosive,
        "M_ECM" => NarcEcm, "M_HAYWIRE" => NarcHaywire, "M_NEMESIS" => NarcNemesis,
        _ => return Err("unknown lobby flag".into()),
    };
    let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", &write_equipment(&m, &m)]);
    let mut guns = Vec::new();
    let (base, bin) = match (at, crit_at(&m, key)?) {
        ("B", CritSlot::CoolantPod) if family == "COOLANT_POD" && code == "-1" => return Ok(0),
        ("O", CritSlot::AntiPersonnelPod) if family == "BPOD" && flag == "M_STANDARD" && form == 0 => {
            // Compare against the same imported sheet: a probe or ECM suite
            // can have its own state restored by the other X6 members.
            let mut baseline = snap("FIRE", vec![m], &[], &["WIRE6\t2", &write_equipment(&m, &m)]);
            wire6_read(&mut baseline)?;
            s.six[1].push(format!("w@{}.round={code}", key.replace(':', ".")));
            wire6_read(&mut s)?;
            if s.units != baseline.units { return Err("inert pod changed the unit".into()); }
            return Ok(0);
        }
        ("O", CritSlot::Weapon(w)) if table6::one_shot(&m, w as usize) => {
            s.six[1].push(format!("w@{}.round={code}", key.replace(':', ".")));
            guns.push(w as usize);
            (m.weapons[w as usize].wtype, None)
        }
        ("B", CritSlot::Ammo(i)) => {
            let b = m.ammo[i as usize];
            let mut entries = vec![format!("{key}:{code}")];
            // A caseless conversion includes every bin serving that gun.
            if kind == Caseless || b.munition == Caseless {
                for (l, slots) in m.crits.iter().enumerate() {
                    for (k, &slot) in slots.iter().enumerate() {
                        if let CritSlot::Ammo(j) = slot {
                            if i != j && m.ammo[j as usize].wtype == b.wtype { entries.push(format!("{l}:{k}:{code}")); }
                        }
                    }
                }
            }
            let bins = entries.join(",");
            if wire6_take(&["ROUNDS", "7", &bins], &mut s.meta, &mut s.six)? {
                wire6_loadout(&mut s.units[0], text, &[&bins], true)?;
            } else { s.meta.push(fields(&format!("ROUNDS\t7\t{bins}"))); }
            for w in 0..m.num_weapons as usize {
                let t = m.weapons[w].wtype;
                if table6::draws_ammo(&m, w) && (t == b.wtype || t.loads().contains(&b.wtype))
                    && table6::is_torpedo(&m, w) == (form == 3) { guns.push(w); }
            }
            (b.wtype, Some(i))
        }
        _ => return Err("no corresponding mount".into()),
    };
    let rounds = match family {
        "AC_LBX" => base.loads()[usize::from(kind == Cluster)],
        "ATM" => base.loads()[match flag { "M_EXTENDED_RANGE" => 1, "M_HIGH_EXPLOSIVE" => 2, _ => 0 }],
        "MML" => base.loads()[form - 1],
        _ => base,
    };
    for &w in &guns {
        let slot = wire6_place(&m, w as u8).ok_or("missing launcher")?.replace('.', ":");
        let load = format!("{slot}:{code}");
        if !wire6_take(&["LOAD", "7", &load], &mut s.meta, &mut s.six)? {
            s.meta.push(fields(&format!("LOAD\t7\t{load}")));
        }
    }
    read_items(&mut s)?;
    wire6_read(&mut s)?;
    let m = &s.units[0];
    if let Some(i) = bin {
        let b = m.ammo[i as usize];
        if b.wtype != rounds || b.munition != kind || (m.x6().torpedo_bins >> i & 1 != 0) != (form == 3) {
            return Err(format!("wrong bin {b:?}"));
        }
    }
    for &w in &guns {
        if m.weapons[w].wtype != rounds || fire6::drawn(m, w, bin.unwrap_or(255)) != kind {
            return Err(format!("wrong shot from {w}"));
        }
    }
    Ok(guns.len())
}

#[test]
fn fix27_load_matrix() {
    let root = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
    let Some(path) = env::var_os("WIRE27_LABELS") else {
        let text = fs::read_to_string(root.join("3050U/Quickdraw QKD-5M.mtf")).unwrap();
        let m = mtf::parse_mtf_str(&text, 7, 0).unwrap();
        assert_eq!(fix27_choice(m, &text, &["QKD", "1:11", "O", "SRM", "M_INFERNO", "0", "135"]).unwrap(), 1);
        return;
    };
    let data = fs::read_to_string(path).unwrap();
    let mut designs = HashSet::new();
    let (mut labels, mut shots, mut slots, mut integral) = (0, 0, HashSet::new(), HashSet::new());
    let (mut current, mut errors) = (None, vec![]);
    for line in data.lines() {
        let f = line.split('\t').collect::<Vec<_>>();
        if f[1] == "-" {
            assert!(designs.insert(f[0]));
            let text = fs::read_to_string(root.join(f[0])).unwrap();
            current = Some((f[0], mtf::parse_mtf_str(&text, 7, 0).unwrap(), text));
            continue;
        }
        let (rel, m, text) = current.as_ref().unwrap();
        assert_eq!(*rel, f[0]);
        slots.insert((f[0], f[1]));
        if f[2] == "O" { integral.insert((f[0], f[1])); }
        labels += 1;
        match fix27_choice(*m, text, &f) {
            Ok(n) => shots += n,
            Err(e) => errors.push(format!("{line} {e}")),
        }
    }
    eprintln!("Java load matrix: {} designs, {} slots, {} integral, {labels} labels, {shots} launcher checks, {} disagreements",
              designs.len(), slots.len(), integral.len(), errors.len());
    assert!(errors.is_empty(), "{}", errors[..errors.len().min(50)].join("\n"));
    assert_eq!(designs.len(), 3787);
    assert_eq!((slots.len(), integral.len(), labels), (9394, 281, 25959));
}

// Core pp.186,189. Enumerate every fixed weapon row. Neither a declaration
// against a unit nor one against a hex may invent a bin or spend the shot.
#[test]
fn fix28_fixed_rounds() {
    use bot_sim::{fire_smoke::HexAttack, mech::WeaponType};
    // The one-shot TSEMP has no integral missile. Its EMP bridge and spent state are checked separately.
    for gun in WeaponType::all().filter(|g| g.spec().one_shot && *g != WeaponType::TsempOneShot) {
        let code = if gun == WeaponType::MPod { 133 } else { 128 };
        for spent in [0, 1] {
            let mut m = fix27_launcher(0);
            m.weapons[0].wtype = gun;
            let row = format!("w@4.0.spent={spent}");
            read(&mut m, &row).unwrap();
            let before = m;
            read(&mut m, &format!("w@4.0.round={code}")).unwrap();
            assert_eq!(m, before);
            for bad in [128, 133, 135, 160, 192, 224].into_iter().filter(|&v| v != code) {
                assert!(read(&mut m, &format!("w@4.0.round={bad}")).is_err());
                let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", "X6\t7\t2", &format!("LOAD\t7\t4:0:{bad}")]);
                assert!(wire6_read(&mut s).is_err());
            }
            for hex in [false, true] {
                let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", &format!("LOAD\t7\t4:0:{code}"),
                    &format!("X6\t7\t2\t{row}\tw@4.0.round={code}")]);
                wire6_read(&mut s).unwrap();
                let mut d = WeaponDeclaration { weapon_mask: 1, ..WeaponDeclaration::hold(0) };
                let mut h = HexAttack { attacker: 0, w_idx: 0, hex: Coord::new(1, 2), secondary: false, twist: 0, x6: Default::default() };
                if hex { wire6_declared(&s, &mut [], std::slice::from_mut(&mut h)).unwrap(); }
                else { wire6_declared(&s, std::slice::from_mut(&mut d), &mut []).unwrap(); }
                assert_eq!((d.bin[0], h.x6().bin), (bot_sim::combat::BIN_AUTO, 0));
                assert_eq!(s.units[0], before);
            }
        }
    }
}

#[test]
fn fix28_inert_pod() {
    let mut m = unit(|_| {});
    m.crits[6][4] = CritSlot::AntiPersonnelPod;
    let before = m;
    read(&mut m, "w@6.4.round=128\tw@6.4.spent=1").unwrap();
    assert_eq!(m, before);
    assert!(read(&mut m, "w@6.4.round=133").is_err());
    assert!(read(&mut m, "w@6.4.charge=1").is_err());
}
