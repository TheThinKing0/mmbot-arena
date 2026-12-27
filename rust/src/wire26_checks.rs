// Core pp.72,184. AmmoType.createISSBGaussRifleAmmo uses M_CLUSTER.
// The two labels are identical to the bins in lv3 s14, 00001.in.
#[test]
fn fix26_cluster_is_the_stock_silver_bullet_load() {
    let root = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
    let text = fs::read_to_string(root.join("3145/NTNU RS/Marauder MAD-9D.mtf")).unwrap();
    let mut m = mtf::parse_mtf_str(&text, 7, 0).unwrap();
    let before = m;
    let bins = "3:10:133,3:11:133";
    wire6_loadout(&mut m, &text, &[bins], false).unwrap();
    wire6_bins(&m, bins).unwrap();
    assert_eq!(m, before);
    let w = m.weapons.iter().position(|w| w.wtype == bot_sim::mech::WeaponType::SilverBulletGauss).unwrap();
    let place = wire6_place(&m, w as u8).unwrap().replace('.', ":");
    let mut s = snap("FIRE", vec![m], &[], &["WIRE6\t2", "X6\t7\t2\trhs=1", &format!("LOAD\t7\t{place}:133")]);
    wire6_read(&mut s).unwrap();
    // Same code on a different weapon and other labels on the Silver Bullet still fail.
    assert!(wire6_bins(&m, "3:10:135").is_err());
    m.ammo[0].wtype = bot_sim::mech::WeaponType::GaussRifle;
    assert!(wire6_bins(&m, bins).is_err());
}

// Import labels derived from the pinned Java factories (port/java/ammo26.py).
// The list includes empty designs and coolant pods, whose rounds are in UNIT.
fn check_java_bins(rel: &str, text: &str, m: Mech, list: &str) -> R<usize> {
    let mut seen = HashSet::new();
    let mut pods = 0;
    let mut loads = Vec::new();
    for entry in list.split(',').filter(|v| !v.is_empty()) {
        let (key, code) = entry.rsplit_once(':').ok_or("bad Java label")?;
        match crit_at(&m, key)? {
            CritSlot::CoolantPod if code == "-1" => pods += 1,
            CritSlot::Ammo(i) if seen.insert(i) && code != "-1" => loads.push(entry),
            slot => return Err(format!("Java {entry} names {slot:?}")),
        }
    }
    if pods != m.x6().cool_pods || seen.len() != m.num_ammo as usize {
        return Err(format!("Java bins {} pods {pods}, Rust bins {} pods {}", seen.len(), m.num_ammo, m.x6().cool_pods));
    }
    let mut s = snap("STEP", vec![m], &[], &["WIRE6\t2"]);
    if !loads.is_empty() {
        let row = loads.join(",");
        if !wire6_take(&["ROUNDS", "7", &row], &mut s.meta, &mut s.six)? {
            s.meta.push(fields(&format!("ROUNDS\t7\t{row}")));
        }
        let bins = s.six.iter().filter(|r| r[0] == "ROUNDS").map(|r| r[2].as_str()).collect::<Vec<_>>();
        wire6_loadout(&mut s.units[0], text, &bins, false)?;
        read_items(&mut s)?;
        if m.ammo != s.units[0].ammo { return Err(format!("changed stock rounds {rel} {row}")); }
    }
    Ok(seen.len() + pods as usize)
}

#[test]
fn fix26_captured_snapshot_matrix() {
    // Run with the full Java catalogue in the v6 gate. The single-design case
    // remains self-contained for builders without a MegaMek source tree.
    let root = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
    let Some(path) = env::var_os("WIRE26_LABELS") else {
        let rel = "3145/NTNU RS/Marauder MAD-9D.mtf";
        let text = fs::read_to_string(root.join(rel)).unwrap();
        let m = mtf::parse_mtf_str(&text, 7, 0).unwrap();
        assert_eq!(check_java_bins(rel, &text, m, "3:10:133,3:11:133").unwrap(), 2);
        return;
    };
    let data = fs::read_to_string(path).unwrap();
    let mut left = data.lines().map(|line| line.split_once('\t').unwrap()).collect::<HashMap<_,_>>();
    let mut files = vec![];
    walk(&root, &root, &mut files).unwrap();
    let (mut total, mut bins, mut errors) = (0, 0, vec![]);
    for (rel, _, _) in files {
        let text = fs::read_to_string(root.join(&rel)).unwrap();
        let Ok(m) = mtf::parse_mtf_str(&text, 7, 0) else { continue };
        if !bot_sim::unit_file::unrecorded(&text, &m, bot_sim::unit_file::ADMITTED).is_empty() { continue; }
        total += 1;
        let labels = left.remove(rel.as_str()).unwrap_or_else(|| panic!("missing {rel}"));
        match check_java_bins(&rel, &text, m, labels) {
            Ok(n) => bins += n,
            Err(e) => errors.push(format!("{rel}: {e}")),
        }
    }
    eprintln!("Java labels: {total} designs, {bins} slots accepted, {} disagreements", errors.len());
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert_eq!(total, 3787);
    assert!(left.is_empty());
}
