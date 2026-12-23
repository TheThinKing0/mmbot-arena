// Tests of the designs and items admitted after release 0.1. BOT_TEST_MEKS names the mekfiles/meks folder.
use crate::combat::*;
use crate::hex::{Board, Coord};
use crate::mech::*;
use crate::rng::Rng;

fn load(rel: &str, id: u8, team: u8) -> Mech {
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    crate::mtf::parse_mtf_str(&std::fs::read_to_string(root.join(rel)).unwrap(), id, team).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn weapons(m: &Mech) -> Vec<(WeaponType, usize, Option<u8>)> {
    m.weapons[..m.num_weapons as usize].iter().map(|w| (w.wtype, w.loc as usize, w.loc2)).collect()
}

fn of(m: &Mech, t: WeaponType) -> Vec<usize> {
    (0..m.num_weapons as usize).filter(|&w| m.weapons[w].wtype == t).collect()
}

/// The text of a 55-ton design. `head` replaces header lines; `put` adds items (location, name, slots).
fn text(head: &[(&str, &str)], put: &[(usize, &str, usize)]) -> String {
    let mut lines = vec![
        ("chassis", "Test"), ("model", "T-1"), ("Config", "Biped"), ("techbase", "Inner Sphere"), ("mass", "55"),
        ("engine", "275 Fusion Engine"), ("structure", "IS Standard"), ("myomer", "Standard"), ("cockpit", "Standard Cockpit"),
        ("gyro", "Standard Gyro"), ("heat sinks", "10 Single"), ("walk mp", "5"), ("jump mp", "0"), ("armor", "Standard(Inner Sphere)"),
    ];
    for h in head {
        match lines.iter_mut().find(|l| l.0 == h.0) {
            Some(l) => *l = *h,
            None => lines.push(*h),
        }
    }
    let of = |k: &str| lines.iter().find(|l| l.0 == k).unwrap().1.to_string();
    let mut out: String = lines.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    for l in ["LA", "RA", "LT", "RT", "CT", "LL", "RL"] {
        out += &format!("{l} armor:18\n");
    }
    out += "HD armor:9\nRTL armor:6\nRTR armor:6\nRTC armor:6\n";
    let engine = if of("engine").contains("Compact") { 0 } else { 3 };
    let gyro = if of("gyro").contains("Compact") { 2 } else { 4 };
    for (loc, name) in [(LOC_LA, "Left Arm"), (LOC_RA, "Right Arm"), (LOC_LT, "Left Torso"), (LOC_RT, "Right Torso"),
        (LOC_CT, "Center Torso"), (LOC_HD, "Head"), (LOC_LL, "Left Leg"), (LOC_RL, "Right Leg")] {
        let mut slots: Vec<&str> = match loc {
            LOC_LA | LOC_RA => vec!["Shoulder", "Upper Arm Actuator"],
            LOC_LL | LOC_RL => vec!["Hip", "Upper Leg Actuator", "Lower Leg Actuator", "Foot Actuator"],
            LOC_HD => vec!["Life Support", "Sensors", "Cockpit", "Sensors", "Life Support"],
            LOC_CT => [vec!["Fusion Engine"; 3], vec!["Gyro"; gyro], vec!["Fusion Engine"; engine]].concat(),
            _ => vec![],
        };
        for p in put.iter().filter(|p| p.0 == loc) {
            slots.extend(vec![p.1; p.2]);
        }
        let room = if matches!(loc, LOC_HD | LOC_LL | LOC_RL) { 6 } else { 12 };
        assert!(slots.len() <= room, "{name}");
        slots.resize(12, "-Empty-");
        out += &format!("\n{name}:\n{}\n", slots.join("\n"));
    }
    out
}

fn read(head: &[(&str, &str)], put: &[(usize, &str, usize)]) -> Result<Mech, String> {
    crate::mtf::parse_mtf_str(&text(head, put), 0, 0).map_err(|e| e.message)
}

/// Every design the import accepts, by path.
fn played() -> Vec<(String, Mech)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, Mech)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "mtf") {
                let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned();
                if let Ok(m) = crate::mtf::parse_mtf_str(&text, 0, 0) {
                    out.push((p.display().to_string(), m));
                }
            }
        }
    }
    let mut out = vec![];
    walk(&std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS")), &mut out);
    assert!(out.len() > 1200);
    out
}

#[test]
fn every_weapon_of_every_played_design_has_all_its_slots() {
    let mut split = 0;
    let mut wrong = vec![];
    for (file, m) in played() {
        for w in 0..m.num_weapons as usize {
            let slots = m.crits.iter().flatten().filter(|&&c| c == CritSlot::Weapon(w as u8)).count();
            if slots != m.weapons[w].wtype.spec().crit_slots as usize {
                wrong.push(format!("{file}: {:?} has {slots}", m.weapons[w].wtype));
            }
        }
        split += usize::from(m.weapons[..m.num_weapons as usize].iter().any(|w| w.loc2.is_some()));
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
    println!("{split} designs with a split weapon");
}

/// One JSON line for each played design, for a comparison with the units MegaMek loads.
#[test]
#[ignore]
fn print_units() {
    for (file, m) in played() {
        let crits: Vec<Vec<String>> = (0..8).map(|l| m.crits[l][..m.crit_counts[l] as usize].iter().map(|c| format!("{c:?}")).collect()).collect();
        let ws: Vec<_> = m.weapons[..m.num_weapons as usize].iter().map(|w| {
            let s = w.wtype.spec();
            (format!("{:?}", w.wtype), w.loc, w.loc2.map_or(-1, i32::from), w.rear_mounted as u8, s.heat, s.damage, s.cluster_rack,
             w.has_artemis_iv as u8, s.uses_ammo as u8)
        }).collect();
        let ws: Vec<String> = ws.iter().map(|w| format!("[{:?},{},{},{},{},{},{},{},{}]", w.0, w.1, w.2, w.3, w.4, w.5, w.6, w.7, w.8)).collect();
        let bins: Vec<String> = m.ammo[..m.num_ammo as usize].iter().map(|b| format!("[\"{:?}\",{},{}]", b.wtype, b.loc, b.shots)).collect();
        println!("UNIT {{\"path\":{file:?},\"walk\":{},\"jump\":{},\"sinks\":{},\"legs\":{},\"slots_per_sink\":{},\"armor\":{:?},\"internal\":{:?},\"engine\":\"{:?}\",\"crits\":{crits:?},\"weapons\":[{}],\"bins\":[{}],\"case\":{:?},\"ecm\":{},\"tc\":{}}}",
            m.base_walk, m.base_jump, m.active_heat_sinks, m.leg_heat_sinks, m.slots_per_sink(), m.armor, m.internal, m.engine_type,
            ws.join(","), bins.join(","), m.has_case, m.has_ecm, m.has_targeting_computer);
    }
}

/// Target numbers of every weapon in the cases of TN_CASES (attacker|target|distance|flags), for a comparison with MegaMek:
/// location:slot = ordinary, aimed at the left torso, aimed at the head; x if there is no such shot.
#[test]
#[ignore]
fn print_target_numbers() {
    for case in std::fs::read_to_string(std::env::var("TN_CASES").unwrap()).unwrap().lines() {
        let f: Vec<&str> = case.split('|').collect();
        let (mut b, mut ms) = duel(load(f[0], 0, 0), load(f[1], 1, 1), f[2].parse().unwrap());
        if f[3].contains('w') {
            (ms[0].move_mode, ms[0].hexes_moved) = (MoveMode::Walk, 3);
        }
        if f[3].contains('r') {
            (ms[1].move_mode, ms[1].hexes_moved) = (MoveMode::Run, 6);
        }
        ms[1].shutdown = f[3].contains('i');
        if f[3].contains('c') {
            b.get_mut(Coord::new(6, ms[1].pos.y + 1)).elevation = 1;
        }
        if f[3].contains('u') {
            (ms[0].arm_upper_hit[0], ms[0].arm_shoulder_hit[1]) = (true, true);
        }
        ms[0].prone = f[3].contains('p');
        let digit = |c: char, k: usize| f[3].find(c).map(|i| i16::from(f[3].as_bytes()[i + k] - b'0'));
        let mut out = format!("TN {case}");
        if let Some(depth) = digit('E', 2) {
            let mut e = load(f[4], 2, 1);
            (e.id, e.pos, e.facing) = (12, Coord::new(6 + digit('E', 1).unwrap(), 28), 3);
            ms.push(e);
            b.get_mut(e.pos).water = depth as u8;
        }
        if let Some(lake) = digit('L', 1) {
            let suite = ms.get(2).map(|e| (e.pos, b.get(e.pos).water));
            b.hexes.iter_mut().for_each(|h| h.water = lake as u8);
            b.get_mut(ms[0].pos).water = digit('A', 1).unwrap() as u8;
            b.get_mut(ms[1].pos).water = digit('T', 1).unwrap() as u8;
            if let Some((pos, depth)) = suite {
                b.get_mut(pos).water = depth;
            }
        }
        if ms.len() > 2 {
            refresh_pods(&b, &mut ms);
            let jam = |k: usize| u8::from(is_under_enemy_ecm(&b, &ms, 0, ms[k].pos));
            out += &format!("\tecm={},{},{}", jam(0), jam(1), i32::from(ms[0].piloting) + ms[0].cockpit_psr_mod());
        }
        for w in 0..ms[0].num_weapons as usize {
            let loc = ms[0].weapons[w].loc as usize;
            let slot = ms[0].crits[loc].iter().position(|&c| c == CritSlot::Weapon(w as u8)).unwrap();
            let shot = weapon_to_hit_full(&b, &ms, 0, 1, w, 0, false);
            let aimed = |l: usize| match shot.map(|(tn, cover, ind)| declared_aim(&b, &ms[0], &ms[1], w, l as u8, 1, tn, cover, ind)) {
                Some(AimedShot::At(_, tn)) => tn.to_string(),
                _ => "x".into(),
            };
            let plain = shot.map_or("x".to_string(), |s| s.0.to_string());
            out += &format!("\t{loc}:{slot}={plain},{},{}", aimed(LOC_LT), aimed(LOC_HD));
            if f[3].contains('L') {
                out += &format!(",{}", aimed(LOC_LL));
            }
        }
        println!("{out}");
    }
}

mod split {
    use super::*;
    use WeaponType::*;

    #[test]
    fn a_split_weapon_is_mounted_once() {
        for (file, t, places) in [
            ("3050U/King Crab KGC-000.mtf", AC20, vec![(LOC_LT, LOC_LA), (LOC_RT, LOC_RA)]),
            ("3060u/Blitzkrieg BTZ-3F.mtf", UAC20, vec![(LOC_CT, LOC_LT)]),
        ] {
            let m = load(file, 0, 0);
            let got: Vec<_> = of(&m, t).iter().map(|&w| (m.weapons[w].loc as usize, m.weapons[w].loc2.unwrap() as usize)).collect();
            assert_eq!(got, places, "{file}");
            for w in of(&m, t) {
                let slots = m.crits.iter().flatten().filter(|&&c| c == CritSlot::Weapon(w as u8)).count();
                assert_eq!(slots, t.spec().crit_slots as usize, "{file}");
            }
        }
        // The other weapons keep their own slots.
        let m = load("3050U/King Crab KGC-000.mtf", 0, 0);
        assert_eq!(weapons(&m).len(), 4);
        for (w, x) in m.weapons[..4].iter().enumerate() {
            let at: Vec<usize> = (0..8).filter(|&l| m.crits[l].contains(&CritSlot::Weapon(w as u8))).collect();
            assert!(at.contains(&(x.loc as usize)) && at.len() == 1 + usize::from(x.loc2.is_some()));
        }
    }

    // Core p.60: no side arc. Core p.76: the arm has fired. Core pp.97-98: hits on the arm count.
    #[test]
    fn a_split_weapon_fires_from_the_torso_and_uses_the_arm() {
        let board = Board::new_flat(16, 17);
        let mut a = load("3050U/King Crab KGC-000.mtf", 0, 0);
        let mut b = load("3050U/King Crab KGC-000.mtf", 1, 1);
        (a.pos, b.pos) = (Coord::new(7, 8), Coord::new(7, 6));
        let left = *of(&a, AC20).iter().find(|&&w| a.weapons[w].limb() == LOC_LA).unwrap();
        let tn = |a: &Mech, b: &Mech| weapon_to_hit(&board, a, b, left, 0, false).map(|x| x.0);
        let plain = tn(&a, &b).unwrap();
        a.arm_upper_hit[0] = true;
        assert_eq!(tn(&a, &b), Some(plain + 1));
        a.arm_shoulder_hit[0] = true;
        assert_eq!(tn(&a, &b), Some(plain + 4));
        a.arm_upper_hit[0] = false;
        a.arm_shoulder_hit[0] = false;
        // To the left: an arm weapon could fire there.
        b.pos = Coord::new(5, 9);
        assert_eq!(crate::los::relative_arc(a.pos, a.facing, b.pos), crate::los::Arc::Left);
        assert_eq!(tn(&a, &b), None);
        b.pos = Coord::new(7, 6);
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 1 << left);
        let mut ms = [a, b];
        resolve_weapon_phase(&board, &mut ms, &[d], &mut Rng::new(3));
        assert_eq!(ms[0].arm_fired_this_turn, [true, false]);
        assert_eq!(ms[0].ammo_for(AC20), a.ammo_for(AC20) - 1);
    }

    #[test]
    fn the_loss_of_the_arm_takes_the_weapon() {
        let mut m = load("3050U/King Crab KGC-000.mtf", 0, 0);
        let left = *of(&m, AC20).iter().find(|&&w| m.weapons[w].limb() == LOC_LA).unwrap();
        let mut wet = m;
        wet.hull_breaches |= 1 << LOC_LA;
        assert!(m.weapon_ready(left) && !wet.weapon_ready(left));
        destroy_location(&mut m, LOC_LA);
        assert!(!m.weapon_ready(left) && of(&m, AC20).iter().any(|&w| m.weapon_ready(w)));
    }

    #[test]
    fn an_engine_marked_inner_sphere_is_one() {
        assert_eq!(load("Rec Guides ilClan/Vol 1/Pack Hunter 5.mtf", 0, 0).engine_type, EngineType::ISXL);
    }
}

// Core pp.94, 98, 201, 204, 205.
mod inert {
    use super::*;

    const LIGHT: (&str, &str) = ("armor", "Light Ferro-Fibrous(Inner Sphere)");
    const HEAVY: (&str, &str) = ("armor", "Heavy Ferro-Fibrous(Inner Sphere)");
    const ENDO: (&str, &str) = ("structure", "IS Endo-Composite");
    const ENGINE: (&str, &str) = ("engine", "275 Compact Engine");
    const GYRO: (&str, &str) = ("gyro", "Compact Gyro");

    fn over_torsos(name: &'static str, n: usize) -> Vec<(usize, &'static str, usize)> {
        vec![(LOC_LT, name, n / 2), (LOC_RT, name, n - n / 2)]
    }

    #[test]
    fn accepted_and_refused() {
        for (head, put) in [
            (vec![LIGHT], over_torsos("IS Light Ferro-Fibrous", 7)),
            (vec![HEAVY], over_torsos("IS Heavy Ferro-Fibrous", 21)),
            (vec![ENDO], over_torsos("IS Endo-Composite", 7)),
            (vec![ENGINE], vec![]),
            (vec![GYRO], vec![]),
            (vec![("armor", "Primitive(Inner Sphere)")], vec![]),
            (vec![("cockpit", "Primitive Cockpit")], vec![]),
            (vec![("ejection", "Full Head Ejection System")], vec![]),
        ] {
            read(&head, &put).unwrap();
        }
        for head in [
            ("structure", "IS Industrial"), ("Config", "LAM"), ("Config", "Tripod"), ("Config", "QuadVee"), ("heat sinks", "10 Laser"),
            ("cockpit", "Interface Cockpit"), ("cockpit", "Primitive Industrial Cockpit"), ("engine", "275 I.C.E. Engine"),
            ("mass", "105"), ("armor", "Patchwork"), ("gyro", "Heavy Duty Gyro"),
        ] {
            assert!(read(&[head], &[]).is_err(), "{head:?}");
        }
        for (name, n) in [
            ("ISArrowIV", 12), ("Mek Taser", 3), ("NovaCEWS", 1), ("ISDoubleHeatSinkPrototype", 3), ("ISRISCLaserPulseModule", 1),
            ("Chainsaw", 5), ("CLImprovedLargeLaser", 1), ("CLMekMortar8", 3), ("ISVehicleFlamer", 1), ("ISLightBlazer", 2),
            ("CLWERPPC", 3), ("ISElectronicWarfareEquipment", 4), ("ISHVAC10", 6), ("CLiATM12", 5), ("Zz Unknown Device", 1),
            ("Primitive Prototype PPC", 3), ("WatchdogECMSuite", 2),
        ] {
            assert!(read(&[], &[(LOC_RT, name, n)]).is_err(), "{name}");
        }
    }

    // Core p.94: a hit on such a slot is rolled again.
    #[test]
    fn armour_and_structure_slots_take_no_critical_hits() {
        let board = Board::new_flat(8, 8);
        for (head, name) in [(LIGHT, "IS Light Ferro-Fibrous"), (ENDO, "IS Endo-Composite")] {
            let whole = read(&[head], &[(LOC_LA, name, 7)]).unwrap();
            let mut hit = std::collections::BTreeSet::new();
            for seed in 0..300 {
                let mut m = whole;
                m.armor[LOC_LA] = 0;
                apply_damage(&board, &mut m, LOC_LA, false, 1, false, false, false, &mut Rng::new(seed));
                if m.internal[LOC_LA] > 0 {
                    hit.extend((0..12).filter(|&k| m.crit_hit[LOC_LA][k]));
                }
            }
            assert_eq!(hit.into_iter().collect::<Vec<_>>(), [0, 1], "{name}");
        }
    }

    // An Inner Sphere 'Mech with Clan double heat sinks.
    #[test]
    fn double_heat_sinks_have_the_slots_of_their_maker() {
        let m = load("Rec Guides ilClan/Vol 4/Awesome AWS-11H.mtf", 0, 0);
        assert!(!m.is_clan && m.slots_per_sink() == 2 && m.leg_heat_sinks == 2);
    }

    #[test]
    fn compact_engine_and_gyro() {
        let board = Board::new_flat(8, 8);
        let engine = read(&[ENGINE], &[]).unwrap();
        assert_eq!(engine.crits[LOC_CT].iter().filter(|&&c| c == CritSlot::Engine).count(), 3);
        let mut m = engine;
        for k in 0..3 {
            assert!(m.alive);
            live_spent_crit(&board, &mut m, LOC_CT, k);
        }
        assert!(!m.alive, "three engine hits");
        let mut m = engine;
        destroy_location(&mut m, LOC_LT);
        assert_eq!((m.engine_hits, m.alive), (0, true), "no slots in the side torsos");

        let mut m = read(&[GYRO], &[]).unwrap();
        let at: Vec<usize> = (0..12).filter(|&k| m.crits[LOC_CT][k] == CritSlot::Gyro).collect();
        assert_eq!(at, [3, 4]);
        live_spent_crit(&board, &mut m, LOC_CT, 3);
        assert!(!m.has_destroyed_gyro());
        live_spent_crit(&board, &mut m, LOC_CT, 4);
        assert!(m.has_destroyed_gyro());
    }
}

/// A flat board, `a` at the bottom facing `b` `dist` hexes ahead.
fn duel(mut a: Mech, mut b: Mech, dist: i16) -> (Board, Vec<Mech>) {
    (a.id, a.team, b.id, b.team) = (10, 0, 11, 1);
    (a.pos, b.pos) = (Coord::new(6, 28), Coord::new(6, 28 - dist));
    b.facing = 3;
    (Board::new_flat(13, 30), vec![a, b])
}

fn plain() -> Mech {
    read(&[], &[]).unwrap()
}

/// What the cluster roll of weapon `w` of unit 0 is modified by, read from the damage of many volleys at unit 1.
fn cluster_mod_of(board: &Board, ms: &[Mech], w: usize) -> i32 {
    let mut fits: Vec<i32> = (-3..=4).collect();
    let mut hits = 0;
    let mut d = WeaponDeclaration::hold(0);
    (d.target_idx, d.weapon_mask) = (1, 1 << w);
    let spec = ms[0].weapons[w].wtype.spec();
    let (tn, _, _) = weapon_to_hit_full(board, ms, 0, 1, w, 0, false).expect("a legal shot");
    for seed in 0..200 {
        let mut dice = Rng::new(seed);
        let (hit, roll) = (i32::from(dice.roll_2d6()), i32::from(dice.roll_2d6()));
        let mut after = ms.to_vec();
        after[1].armor = [60; 11];
        resolve_weapon_phase(board, &mut after, &[d], &mut Rng::new(seed));
        let dealt = after[0].total_damage_dealt;
        assert_eq!(dealt > 0, hit >= tn, "seed {seed}");
        if dealt > 0 {
            hits += 1;
            fits.retain(|m| u32::from(cluster_hits(spec.cluster_rack, roll + m)) * u32::from(spec.damage) == dealt);
        }
    }
    assert!(hits > 20 && fits.len() == 1, "{fits:?} after {hits} hits");
    fits[0]
}

// Core pp.70, 180, 192, 197, 200. The cases e3-cluster-artemis-*, e3-artemis-*, e3-hits-lrm10-* and endpoints-* of v6.
mod artemis {
    use super::*;

    const CAPABLE: &str = "IS Ammo LRM-10 Artemis-capable";

    fn lrm10(systems: usize, bin: &'static str) -> Mech {
        read(&[], &[(LOC_RT, "LRM 10", 2), (LOC_RT, "ISArtemisIV", systems), (LOC_LT, bin, 1)]).unwrap()
    }

    /// An enemy of unit 0 with a working ECM suite, `y` hexes down the column of the duel.
    fn jammer(ms: &mut Vec<Mech>, x: i16, y: i16) {
        let mut e = plain();
        (e.id, e.team, e.pos, e.has_ecm) = (12, 1, Coord::new(x, y), true);
        ms.push(e);
    }

    #[test]
    fn bonus_and_ecm() {
        let (b, ms) = duel(lrm10(1, CAPABLE), plain(), 14);
        assert_eq!(cluster_mod_of(&b, &ms, 0), 2);
        for (y, want) in [(28 - 7, 2), (28 - 6, 0), (28 - 8, 0), (28 - 14, 0), (28, 0)] {
            let mut ms = ms.clone();
            jammer(&mut ms, 6, y);
            assert_eq!(cluster_mod_of(&b, &ms, 0), want, "suite at row {y}");
            ms[2].team = 0;
            assert_eq!(cluster_mod_of(&b, &ms, 0), 2, "friendly suite at row {y}");
        }
    }

    #[test]
    fn needs_the_system_its_missiles_and_sight() {
        for gun in [lrm10(1, "IS Ammo LRM-10"), lrm10(0, CAPABLE)] {
            let (b, ms) = duel(gun, plain(), 14);
            assert_eq!(cluster_mod_of(&b, &ms, 0), 0);
        }
        // The system lost to a critical hit; the launcher still fires.
        let (b, mut ms) = duel(lrm10(1, CAPABLE), plain(), 14);
        live_spent_crit(&b, &mut ms[0], LOC_RT, 2);
        assert!(ms[0].weapon_ready(0));
        assert_eq!(cluster_mod_of(&b, &ms, 0), 0);
        // Indirect fire over a ridge.
        let (mut b, mut ms) = duel(lrm10(1, CAPABLE), plain(), 14);
        for x in 0..13 {
            b.get_mut(Coord::new(x, 21)).elevation = 6;
        }
        let mut s = plain();
        (s.id, s.pos) = (12, Coord::new(7, 18));
        ms.push(s);
        assert!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap().2);
        assert_eq!(crate::guidance::cluster_mod(&b, &ms, &ms[0], 0, &ms[1], true), 0);
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 1);
        for seed in 0..100 {
            let mut dice = Rng::new(seed);
            let (_, roll) = (dice.roll_2d6(), i32::from(dice.roll_2d6()));
            let mut after = ms.clone();
            resolve_weapon_phase(&b, &mut after, &[d], &mut Rng::new(seed));
            let dealt = after[0].total_damage_dealt;
            assert!(dealt == 0 || dealt == u32::from(cluster_hits(10, roll)), "seed {seed}");
        }
    }

    #[test]
    fn each_system_serves_its_own_launcher() {
        let m = read(&[], &[(LOC_RT, "LRM 10", 4), (LOC_RT, "ISArtemisIV", 1), (LOC_LT, CAPABLE, 1)]).unwrap();
        assert_eq!((m.num_weapons, m.weapons[0].guided(), m.weapons[1].guided()), (2, true, false));
        let (b, ms) = duel(m, plain(), 14);
        assert_eq!((cluster_mod_of(&b, &ms, 0), cluster_mod_of(&b, &ms, 1)), (2, 0));
        // The system is listed before its launcher.
        let m = read(&[], &[(LOC_RT, "ISArtemisIV", 1), (LOC_RT, "LRM 10", 2), (LOC_LT, CAPABLE, 1)]).unwrap();
        assert!(m.weapons[0].guided());
        assert_eq!((cluster_hits(10, 7 + 2), cluster_hits(10, 12 + 2)), (8, 10));
    }

    #[test]
    fn refused() {
        for put in [
            vec![(LOC_RT, "LRM 10", 2), (LOC_RT, "ISArtemisIV", 1), (LOC_LT, CAPABLE, 1), (LOC_LT, "IS Ammo LRM-10", 1)],
            vec![(LOC_RT, "ISArtemisIV", 1)],
            vec![(LOC_RT, "ISStreakSRM6", 2), (LOC_RT, "ISArtemisIV", 1), (LOC_LT, "IS Ammo Streak SRM-6", 1)],
            vec![(LOC_RT, "CLLRM10", 1), (LOC_RT, "CLArtemisV", 2), (LOC_LT, "Clan Ammo LRM-10 (Clan) Artemis V-capable", 1)],
        ] {
            assert!(read(&[], &put).is_err(), "{put:?}");
        }
    }

    // The bots' own estimate of a volley counts the bonus, and loses it under ECM.
    #[test]
    fn salvo_estimate() {
        let (b, mut ms) = duel(lrm10(1, CAPABLE), plain(), 14);
        let value = |ms: &[Mech]| crate::bot::best_salvo_vs_target_full(&b, ms, 0, None, 1, None, 13, None).0;
        let clear = value(&ms);
        jammer(&mut ms, 0, 14);
        let jammed = value(&ms);
        let ratio = expected_cluster_hits(10, 2) / expected_cluster_hits(10, 0);
        assert!((clear / jammed - ratio).abs() < 1e-3, "{clear} {jammed}");
    }
}

// Core pp.92, 104, 117, 196, 200. The cases field-* and unaffected of v6's group E2.
mod ecm {
    use super::*;

    const SUITE: &str = "ISGuardianECMSuite";

    fn carrier(loc: usize) -> Mech {
        read(&[], &[(loc, SUITE, 2)]).unwrap()
    }

    /// Whether `me`, `dist` hexes from the carrier `e`, is inside its field; `depth` of water under each.
    fn reached(e: &Mech, dist: i16, depths: [u8; 2], change: impl Fn(&mut Mech)) -> bool {
        let (mut b, mut ms) = duel(*e, plain(), dist);
        change(&mut ms[0]);
        for k in 0..2 {
            b.get_mut(ms[k].pos).water = depths[k];
        }
        is_under_enemy_ecm(&b, &ms, 1, ms[1].pos)
    }

    #[test]
    fn field() {
        let e = carrier(LOC_RT);
        let still = |_: &mut Mech| {};
        assert!(e.has_ecm && reached(&e, 6, [0, 0], still) && !reached(&e, 7, [0, 0], still));
        assert!(!reached(&e, 6, [0, 0], |m| m.team = 1), "friendly");
        assert!(reached(&e, 6, [0, 0], |m| m.pilot_unconscious = true));
        assert!(!reached(&e, 6, [0, 0], |m| m.shutdown = true));
        assert!(!reached(&e, 6, [0, 2], still), "above");
        assert!(!reached(&e, 6, [2, 0], still), "below");
        assert!(reached(&e, 6, [2, 2], still));
        assert!(reached(&e, 3, [2, 1], still), "standing in Depth 1");
        assert!(!reached(&e, 3, [1, 0], |m| m.prone = true));
        let leg = carrier(LOC_LL);
        assert!(!reached(&leg, 3, [1, 0], still) && reached(&leg, 3, [1, 2], still) && reached(&leg, 3, [0, 0], still));
        assert!(!reached(&leg, 3, [0, 0], |m| m.leg_breached[0] = true), "flooded");
        assert!(read(&[("techbase", "Clan")], &[(LOC_RT, "CLECMSuite", 1)]).unwrap().has_ecm);
    }

    #[test]
    fn lost() {
        let b = Board::new_flat(8, 8);
        let mut m = carrier(LOC_RT);
        live_spent_crit(&b, &mut m, LOC_RT, 0);
        assert!(!m.has_ecm);
        let mut m = carrier(LOC_RT);
        destroy_location(&mut m, LOC_RT);
        assert!(!m.has_ecm);
    }

    // Core p.200: Streaks, targeting computers, TAG and everything not listed go on working.
    #[test]
    fn ordinary_shots_are_unaffected() {
        let gun = read(&[], &[(LOC_RT, "ISStreakSRM6", 2), (LOC_RA, "Medium Laser", 1), (LOC_LT, "IS Ammo Streak SRM-6", 1)]).unwrap();
        let (b, ms) = duel(gun, carrier(LOC_RT), 5);
        let (_, clear) = duel(gun, plain(), 5);
        for w in 0..2 {
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, w, 0, false), weapon_to_hit_full(&b, &clear, 0, 1, w, 0, false));
        }
    }

    #[test]
    fn refused() {
        for (name, n) in [("ISAngelECMSuite", 2), ("WatchdogECMSuite", 2), ("BeagleActiveProbe", 2), ("NovaCEWS", 1), (SUITE, 4)] {
            assert!(read(&[], &[(LOC_RT, name, n)]).is_err(), "{name}");
        }
    }

    #[test]
    fn a_piloting_pod_is_blinded() {
        let mut a = read(&[], &[(LOC_RA, "Medium Laser", 1)]).unwrap();
        a.vr_pod = true;
        let (b, ms) = duel(a, carrier(LOC_RT), 6);
        assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false), None);
        let (b, ms) = duel(a, carrier(LOC_RT), 7);
        assert!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).is_some());
    }
}

// Core pp.248-252. The cases e8-row-*, e8-tn-*, e8-snub-* and e8-mrm40-* of v6, and e5's light autocannons.
mod table {
    use super::*;
    use WeaponType::*;

    #[test]
    fn rows() {
        // (weapon, heat, damage by bracket, short, medium, long, slots, shots per ton, target number modifier)
        type Row = (WeaponType, u8, [u8; 3], [i32; 3], u8, u16, i8);
        let rows: [Row; 16] = [
            (LightMG, 0, [1; 3], [2, 4, 6], 1, 200, 0),
            (HeavyMG, 0, [3; 3], [1, 2, 2], 1, 100, 0), // no long range
            (LightAC2, 1, [2; 3], [6, 12, 18], 1, 45, 0),
            (LightAC5, 1, [5; 3], [5, 10, 15], 2, 20, 0),
            (MRM40, 12, [1; 3], [3, 8, 15], 7, 6, 0),
            (SnubNosePPC, 10, [10, 8, 5], [9, 13, 15], 2, 0, 0),
            (Blazer, 16, [12; 3], [5, 10, 15], 4, 0, 0),
            (SmallReengineeredLaser, 4, [4; 3], [1, 2, 3], 1, 0, -1),
            (MediumReengineeredLaser, 6, [6; 3], [3, 6, 9], 2, 0, -1),
            (LargeReengineeredLaser, 9, [9; 3], [5, 10, 15], 5, 0, -1),
            (SmallXPulseLaser, 3, [3; 3], [2, 4, 5], 1, 0, -2),
            (MediumXPulseLaser, 6, [6; 3], [3, 6, 9], 1, 0, -2),
            (LargeXPulseLaser, 14, [9; 3], [5, 10, 15], 2, 0, -2),
            (ClanERSmallPulseLaser, 3, [5; 3], [2, 4, 6], 1, 0, -1),
            (ClanERMediumPulseLaser, 6, [7; 3], [5, 9, 14], 2, 0, -1),
            (ClanERLargePulseLaser, 13, [10; 3], [7, 15, 23], 3, 0, -1),
        ];
        for (w, heat, damage, range, slots, shots, tn) in rows {
            let s = w.spec();
            assert_eq!((s.heat, s.min_range, [s.short_range, s.med_range, s.long_range]), (heat, 0, range), "{w:?}");
            assert_eq!(range.map(|r| w.damage_at_range(r)), damage, "{w:?}");
            assert_eq!((s.crit_slots, s.ammo_per_ton, s.uses_ammo, s.to_hit_mod), (slots, shots, shots > 0, tn), "{w:?}");
            assert_eq!((s.max_shots, s.is_streak, s.is_lrm, s.is_gauss, s.is_flamer), (1, false, false, false, false), "{w:?}");
            if w == MRM40 {
                assert_eq!((s.cluster_rack, s.cluster_group, s.cluster_mod), (40, 5, -1));
            } else {
                assert_eq!(s.cluster_rack, 0);
            }
        }
        assert!(LightAC2.is_autocannon() && LightAC5.is_autocannon(), "Core p.183: the first critical hit");
    }

    /// Every name in the unit files that the import takes for a weapon or its ammunition is a name of that very weapon.
    #[test]
    fn every_admitted_name_has_its_own_row() {
        let letters = |s: &str| s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>();
        let bare = |s: &str| {
            let s = letters(s);
            let cut = s.strip_prefix("clan").or(s.strip_prefix("cl")).or(s.strip_prefix("is")).unwrap_or(&s).to_string();
            cut.replace("(clan)", "")
        };
        // Other spellings than the row's own name.
        let same: &[(&str, &str)] = &[
            ("autocannon", "ac"), ("lightautocannon", "lightac"), ("lac", "lightac"), ("snppc", "snubnoseppc"),
            ("erpulselaser", "erpulselaser"), ("mg", "machinegun"), ("lightmg", "lightmachinegun"), ("heavymg", "heavymachinegun"),
        ];
        let mut seen = std::collections::BTreeMap::new();
        fn walk(dir: &std::path::Path, f: &mut dyn FnMut(&str)) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(&p, f);
                } else if p.extension().is_some_and(|x| x == "mtf") {
                    f(&String::from_utf8_lossy(&std::fs::read(&p).unwrap()));
                }
            }
        }
        walk(&std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS")), &mut |text| {
            let clan = text.lines().any(|l| l.to_lowercase().starts_with("techbase:clan") || l.to_lowercase().contains("clan chassis"));
            for line in text.lines().filter(|l| !l.starts_with('#') && !l.contains(',')) {
                if line.contains(':') && !line.contains(":SIZE") {
                    continue;
                }
                if let Some(w) = crate::mtf::weapon_of_line(line, clan) {
                    seen.insert((line.trim().to_string(), clan), w);
                }
            }
        });
        assert!(seen.len() > 150);
        // MegaMek's own list: every equipment name of its Core build that takes a critical slot on a 'Mech.
        for line in include_str!("megamek_names.txt").lines() {
            for clan in [false, true] {
                if let Some(w) = crate::mtf::weapon_of_line(line, clan) {
                    seen.insert((line.to_string(), clan), w);
                }
            }
        }
        let mut wrong = vec![];
        for ((line, clan), (w, ammo)) in &seen {
            let mut name = line.to_lowercase();
            for word in ["(omnipod)", "(r)", "(split)", "(t)", "(clan)", "artemis-capable", "narc-capable", " - full", " - half", "ammo", "rifle"] {
                name = name.replace(word, "");
            }
            let name = bare(&name);
            let row = bare(&w.spec().name.replace(" Rifle", ""));
            let alike = |n: &str| {
                n == row || same.iter().any(|(a, b)| n.strip_prefix(a).is_some_and(|rest| format!("{b}{rest}") == row))
            };
            if !alike(&name) {
                wrong.push(format!("{line} (Clan {clan}, ammunition {ammo}) is read as {:?}", w));
            }
            // A prefix decides the tech base; both make the light and heavy machine guns alike.
            let prefix = line.to_lowercase();
            if prefix.starts_with("cl") && !w.spec().is_clan && !matches!(w, LightMG | HeavyMG | TAG)
                || prefix.starts_with("is") && w.spec().is_clan
            {
                wrong.push(format!("{line} is read as {w:?}, of the other tech base"));
            }
        }
        assert!(wrong.is_empty(), "{} of {}: {wrong:#?}", wrong.len(), seen.len());
    }

    #[test]
    fn names_of_other_weapons_are_refused() {
        for line in ["ISLightBlazer", "Light Blazer", "CLStreakLRM10", "ISHVAC10", "CLImprovedHeavyLargeLaser", "ISMediumVSPLaser",
            "ISRotaryAC5", "ISLBXAC10", "ISEnhancedLRM10", "ISExtendedLRM10", "Clan Heavy Machine Gun Array", "ISMML7", "CLATM9",
            "ISERFlamer", "ISHeavyFlamer", "CLLightTAG", "ISMagshotGR", "ISImprovedHeavyGaussRifle", "ISNarcBeacon", "ISMPod",
            "IS Ammo LRTorpedo-15", "Clan Streak LRM 10 Ammo", "SRM 6 (OS)", "ISSRM6OS", "ISMediumXPulseLaser (ARMORED)", "Light Auto Cannon/10",
            "Light Auto Cannon/20", "IS Ammo LAC/10", "IS Ammo LAC/20", "ISLAC10", "IS Precision Ammo LAC/5",
            "Autocannon/15", "IS Ammo AC/15", "Ammo Medium N-Gauss", "CLAdvancedSRM4", "Clan Machine Gun Ammo - Proto",
            "Clan Ammo LRM-10 (Clan) Artemis-capable w/ Incendiary", "Clan Ammo SRM-6 (Clan) Anti-Radiation"] {
            assert_eq!(crate::mtf::weapon_of_line(line, false), None, "{line}");
        }
    }

    fn armed(gun: &'static str, n: usize) -> Mech {
        read(&[], &[(LOC_RT, gun, n), (LOC_LT, "IS MRM 40 Ammo", 1)]).unwrap()
    }

    #[test]
    fn target_numbers() {
        for (gun, slots, dist, want) in [
            ("CLERMediumPulseLaser", 2, 5, 3), ("Medium Re-engineered Laser", 2, 3, 3), ("ISMediumXPulseLaser", 1, 3, 2),
            ("MRM 40", 7, 3, 4), ("Binary Laser (Blazer) Cannon", 4, 5, 4), ("ISSNPPC", 2, 5, 4), ("ISSNPPC", 2, 11, 6),
            ("ISSNPPC", 2, 14, 8),
        ] {
            let (b, ms) = duel(armed(gun, slots), plain(), dist);
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).map(|x| x.0), Some(want), "{gun} at {dist}");
        }
        let (mut b, mut ms) = duel(armed("MRM 40", 7), plain(), 8);
        for x in 0..13 {
            b.get_mut(Coord::new(x, 24)).elevation = 6;
        }
        let mut s = plain();
        (s.id, s.pos) = (12, Coord::new(7, 22));
        ms.push(s);
        assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false), None, "no indirect fire");
    }

    // Core p.127: under water the snub-nose PPC counts the next bracket, its damage included.
    #[test]
    fn snub_nose_ppc_by_range_and_water() {
        for (dist, wet, want) in [(5, false, Some((4, 10))), (11, false, Some((6, 8))), (14, false, Some((8, 5))),
            (5, true, Some((6, 8))), (11, true, Some((8, 5))), (14, true, None)] {
            let (mut b, ms) = duel(armed("ISSNPPC", 2), plain(), dist);
            for h in b.hexes.iter_mut() {
                h.water = if wet { 2 } else { 0 };
            }
            let tn = weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).map(|x| x.0);
            assert_eq!(tn, want.map(|w| w.0), "{dist} {wet}");
            let Some((_, damage)) = want else { continue };
            let mut d = WeaponDeclaration::hold(0);
            (d.target_idx, d.weapon_mask) = (1, 1);
            let mut hits = 0;
            for seed in 0..40 {
                let mut after = ms.clone();
                resolve_weapon_phase(&b, &mut after, &[d], &mut Rng::new(seed));
                assert!([0, damage].contains(&after[0].total_damage_dealt), "{dist} {wet}");
                hits += after[0].total_damage_dealt;
            }
            assert!(hits > 0);
        }
    }

    #[test]
    fn mrm40_cluster() {
        assert_eq!((cluster_hits(40, 7 - 1), cluster_hits(40, 3 - 1)), (24, 12));
        let (b, ms) = duel(armed("MRM 40", 7), plain(), 5);
        assert_eq!(cluster_mod_of(&b, &ms, 0), -1);
    }
}

// Core pp.70, 74, 182, 185, 200-201. The cases of v6's group E4 for the weapons of this simulator.
mod computer {
    use super::*;
    use crate::aiming;
    use WeaponType::*;

    /// Gunnery 6, a working computer, a standing target `dist` hexes ahead.
    fn pair(w: WeaponType, dist: i16) -> (Board, Vec<Mech>) {
        let mut a = read(&[], &[(LOC_LA, "ISTargetingComputer", 2)]).unwrap();
        assert!(a.has_targeting_computer);
        a.gunnery = 6;
        a.add_weapon(w, LOC_RT, false).unwrap();
        if w.spec().uses_ammo {
            a.add_ammo(w, LOC_LT, 1);
        }
        duel(a, plain(), dist)
    }

    /// Target number, aimed or not; `None` if the shot or its aim is not legal, 13 if no roll can hit.
    fn tn(b: &Board, ms: &[Mech], aim: Option<usize>, shots: u8, secondary: bool) -> Option<i32> {
        let (tn, cover, indirect) = weapon_to_hit_full(b, ms, 0, 1, 0, 0, secondary)?;
        let Some(loc) = aim else { return Some(tn) };
        match aimed_shot(b, &ms[0], &ms[1], 0, loc as u8, shots, tn, cover, indirect) {
            AimedShot::At(l, tn) => {
                assert_eq!(l, loc);
                Some(tn)
            }
            AimedShot::Impossible => Some(13),
            AimedShot::None => None,
        }
    }

    #[test]
    fn target_numbers() {
        for (w, immobile, aim, want) in [
            (ERMediumLaser, false, None, Some(7)),
            (ERMediumLaser, true, None, Some(3)),
            (ERMediumLaser, false, Some(LOC_LT), Some(11)),
            (ERMediumLaser, false, Some(LOC_HD), None),
            (ERMediumLaser, true, Some(LOC_LT), Some(3)),
            (ERMediumLaser, true, Some(LOC_HD), Some(11)),
            (MediumPulseLaser, false, None, Some(7)),
            (MediumPulseLaser, true, None, Some(3)),
            (MediumPulseLaser, false, Some(LOC_LT), None),
            (MediumPulseLaser, false, Some(LOC_HD), None),
            (MediumPulseLaser, true, Some(LOC_LT), Some(4)),
            (MediumPulseLaser, true, Some(LOC_HD), Some(11)),
        ] {
            let (b, mut ms) = pair(w, 5);
            ms[1].shutdown = immobile;
            assert_eq!(tn(&b, &ms, aim, 1, false), want, "{w:?} immobile {immobile} aim {aim:?}");
        }
        // Re-engineered lasers are pulse weapons (Core p.185).
        let (b, ms) = pair(MediumReengineeredLaser, 3);
        assert_eq!((tn(&b, &ms, None, 1, false), tn(&b, &ms, Some(LOC_LT), 1, false)), (Some(4), None));
    }

    #[test]
    fn without_a_computer() {
        let (b, mut ms) = pair(ERMediumLaser, 5);
        ms[0].has_targeting_computer = false;
        assert_eq!(tn(&b, &ms, Some(LOC_LT), 1, false), None);
        ms[1].shutdown = true;
        assert_eq!((tn(&b, &ms, Some(LOC_LT), 1, false), tn(&b, &ms, Some(LOC_HD), 1, false)), (Some(4), Some(11)));
    }

    #[test]
    fn bonus_by_weapon() {
        for (w, want) in [
            (Flamer, 0), (MachineGun, 0), (LightMG, 0), (HeavyMG, 0), (LRM10, 0), (MRM40, 0), (SRM6, 0), (GaussRifle, -1), (UAC5, -1),
            (ClanAPGauss, -1), (Blazer, -1), (PPC, -1), (SnubNosePPC, -1), (LightAC5, -1), (AC20, -1), (ClanERMediumPulseLaser, -1),
        ] {
            let (b, mut ms) = pair(w, w.spec().short_range as i16);
            let with = tn(&b, &ms, None, 1, false).unwrap();
            ms[0].has_targeting_computer = false;
            assert_eq!(with - tn(&b, &ms, None, 1, false).unwrap(), want, "{w:?}");
        }
    }

    #[test]
    fn rate_cover_water_ecm_and_second_target() {
        let left = Some(LOC_LT);
        let (b, ms) = pair(UAC5, 5);
        assert_eq!((tn(&b, &ms, left, 1, false), tn(&b, &ms, left, 2, false)), (Some(9), None));
        let (b, ms) = pair(ERMediumLaser, 5);
        assert_eq!(tn(&b, &ms, left, 1, true), Some(12));
        let mut jammed = ms.clone();
        jammed[1].has_ecm = true;
        assert_eq!(tn(&b, &jammed, None, 1, false), Some(7));
        let mut hill = b.clone();
        hill.get_mut(Coord::new(ms[1].pos.x, ms[1].pos.y + 1)).elevation = 1;
        assert_eq!(tn(&hill, &ms, None, 1, false), Some(8));
        assert_eq!((tn(&hill, &ms, left, 1, false), tn(&hill, &ms, Some(LOC_LL), 1, false)), (Some(11), None));
        let (mut sea, mut ms) = pair(ERMediumLaser, 4);
        sea.hexes.iter_mut().for_each(|h| h.water = 2);
        assert_eq!(tn(&sea, &ms, Some(LOC_HD), 1, false), None);
        ms[1].shutdown = true;
        assert_eq!(tn(&sea, &ms, left, 1, false), Some(3));
    }

    #[test]
    fn a_lost_computer_helps_no_more() {
        let (b, whole) = pair(ERMediumLaser, 5);
        for torso in [false, true] {
            let mut ms = whole.clone();
            if torso {
                destroy_location(&mut ms[0], LOC_LA);
            } else {
                live_spent_crit(&b, &mut ms[0], LOC_LA, 2);
            }
            assert_eq!((tn(&b, &ms, None, 1, false), tn(&b, &ms, Some(LOC_LT), 1, false)), (Some(8), None));
        }
    }

    // The bots aim at a mobile target only with the switch on (aiming::at_mobile_targets): more damage is nearly always better.
    // The choice behind the switch works, and the shots land there.
    #[test]
    fn mobile_aims_wait_behind_a_switch() {
        assert!(!aiming::at_mobile_targets());
        let mut a = read(&[], &[(LOC_LA, "ISTargetingComputer", 2)]).unwrap();
        for _ in 0..4 {
            a.add_weapon(ERMediumLaser, LOC_RT, false).unwrap();
        }
        a.gunnery = 1;
        let (b, mut ms) = duel(a, plain(), 4);
        ms[1].armor[LOC_CT] = 0;
        ms[1].internal[LOC_CT] = 8;
        let d = crate::bot::choose_weapon_declaration(&b, &ms, 0);
        assert!(d.weapon_mask != 0 && d.aim == NO_AIM, "{d:?}");
        let (_, q) = crate::queen_bot::salvo_declaration(&b, &ms, 0, 1, 13, None).unwrap();
        assert!(q.weapon_mask != 0 && q.aim == NO_AIM, "{q:?}");
        let mut aimed = d;
        aimed.aim = aiming::plan_aim(&b, &ms, 0, 1, d.torso_twist, false, d.weapon_mask, 0, 1.0).unwrap().aim;
        assert!((0..4).any(|w| aimed.aim[w] == LOC_CT as u8));
        let mut kills = [0; 2];
        for seed in 0..400 {
            for (k, d) in [d, aimed].iter().enumerate() {
                let mut after = ms.clone();
                resolve_weapon_phase(&b, &mut after, &[*d], &mut Rng::new(seed));
                kills[k] += u32::from(!after[1].alive);
            }
        }
        assert!(kills[1] > kills[0], "{kills:?}");
        // An immobile target is aimed at as without a computer.
        ms[1].shutdown = true;
        let d = crate::bot::choose_weapon_declaration(&b, &ms, 0);
        assert!((0..4).any(|w| d.aim[w] == LOC_CT as u8), "{d:?}");
    }

    // MegaMek allows an aim at a location that is gone; the damage goes inward. The bots do not aim there.
    #[test]
    fn a_destroyed_location_can_be_aimed_at_but_not_by_a_bot() {
        let (b, ms) = pair(ERMediumLaser, 5);
        for (loc, inward) in [(LOC_LA, LOC_LT), (LOC_RA, LOC_RT), (LOC_LL, LOC_LT), (LOC_RL, LOC_RT), (LOC_LT, LOC_CT), (LOC_RT, LOC_CT)] {
            let mut ms = ms.clone();
            destroy_location(&mut ms[1], loc);
            assert_eq!(tn(&b, &ms, Some(loc), 1, false), None);
            let (plain, cover, indirect) = weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap();
            assert_eq!(declared_aim(&b, &ms[0], &ms[1], 0, loc as u8, 1, plain, cover, indirect), AimedShot::At(loc, plain + 4));
            ms[0].gunnery = 0;
            let mut d = WeaponDeclaration::hold(0);
            (d.target_idx, d.weapon_mask, d.aim[0]) = (1, 1, loc as u8);
            let (mut hits, mut there) = (0, 0);
            for seed in 0..300 {
                let mut after = ms.clone();
                resolve_weapon_phase(&b, &mut after, &[d], &mut Rng::new(seed));
                hits += u32::from(after[0].total_damage_dealt > 0);
                there += u32::from(after[1].armor[inward] < ms[1].armor[inward]);
            }
            assert!(hits > 100 && there * 2 > hits, "{loc}: {there} of {hits} at {inward}");
        }
    }

    // Core pp.67, 127: from under water a 'Mech standing in Depth 1 is hit in the legs. Judged by the weapon's own place: the
    // same holds for a leg weapon of a 'Mech that stands in Depth 1 itself.
    #[test]
    fn under_water_at_a_wading_target() {
        for (depth, loc) in [(2, LOC_RT), (1, LOC_RL)] {
            let mut a = read(&[], &[(LOC_LA, "ISTargetingComputer", 2)]).unwrap();
            a.gunnery = 4;
            a.add_weapon(ERMediumLaser, loc, false).unwrap();
            a.add_weapon(ERMediumLaser, LOC_CT, false).unwrap();
            let (mut b, ms) = duel(a, plain(), 3);
            b.hexes.iter_mut().for_each(|h| h.water = depth);
            b.get_mut(ms[1].pos).water = 1;
            // Range +2 for the next bracket, computer -1, no cover.
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false), Some((5, false, false)));
            assert!(aim_legal(&b, &ms[0], &ms[1], 0, LOC_LL, 1, false, false));
            assert!(!aim_legal(&b, &ms[0], &ms[1], 0, LOC_CT, 1, false, false));
            for aim in 0..8 {
                assert_eq!(declared_aim(&b, &ms[0], &ms[1], 0, aim, 1, 5, false, false), AimedShot::At(aim as usize, 9));
            }
            let mut d = WeaponDeclaration::hold(0);
            (d.target_idx, d.weapon_mask) = (1, 1);
            for aim in [AIM_NONE, LOC_LL as u8, LOC_CT as u8] {
                d.aim[0] = aim;
                for seed in 0..150 {
                    let mut after = ms.clone();
                    resolve_weapon_phase(&b, &mut after, &[d], &mut Rng::new(seed));
                    if after[1].prone {
                        continue; // a flooded leg, and the damage of the fall
                    }
                    for l in (0..8).filter(|&l| !matches!(l, LOC_LL | LOC_RL) && l != aim as usize) {
                        assert_eq!(after[1].armor[l], ms[1].armor[l], "depth {depth} aim {aim} location {l}");
                    }
                }
            }
            // The torso gun of the wading 'Mech is dry: ordinary range, water cover, any location but the legs.
            if depth == 1 {
                assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 1, 0, false), Some((4, true, false)));
                assert!(aim_legal(&b, &ms[0], &ms[1], 1, LOC_CT, 1, true, false));
                assert!(!aim_legal(&b, &ms[0], &ms[1], 1, LOC_LL, 1, true, false));
            }
        }
    }

    #[test]
    fn hits_go_where_the_shot_is_aimed() {
        let (b, mut ms) = pair(ERMediumLaser, 3);
        ms[0].gunnery = 0;
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask, d.aim[0]) = (1, 1, LOC_LL as u8);
        let (mut hits, mut leg) = (0, 0);
        for seed in 0..600 {
            let mut after = ms.clone();
            resolve_weapon_phase(&b, &mut after, &[d], &mut Rng::new(seed));
            hits += u32::from(after[0].total_damage_dealt > 0);
            leg += u32::from(after[1].armor[LOC_LL] < ms[1].armor[LOC_LL]);
        }
        // Half by the aim die, and 4 in 36 of the rest.
        let share = f64::from(leg) / f64::from(hits);
        assert!(hits > 400 && (share - (0.5 + 0.5 * 4.0 / 36.0)).abs() < 0.06, "{leg} of {hits}");
    }
}

// Interstellar Operations: Alternate Eras p.63, as MegaMek has it: Piloting -2, or +3 under hostile ECM.
#[test]
fn a_blinded_piloting_pod_pilots_worse() {
    let mut a = plain();
    a.vr_pod = true;
    let mut e = plain();
    e.has_ecm = true;
    for (dist, want) in [(6, 3), (7, -2)] {
        let (b, mut ms) = duel(a, e, dist);
        refresh_pods(&b, &mut ms);
        assert_eq!((ms[0].cockpit_psr_mod(), ms[1].cockpit_psr_mod()), (want, 0));
        // A forecast at another hex asks about that hex.
        let mut there = ms[0];
        there.pos.y -= 1;
        assert_eq!(psr_forecast_at(&b, &ms, &there), 3);
    }
    // The suite's carrier leaves: the mark goes with the move.
    let (b, mut ms) = duel(a, e, 6);
    let mut moves = vec![];
    ms[1].facing = 0;
    crate::movement::with_scratch(|sc| crate::movement::enumerate_moves(&b, &ms, 1, sc, &mut moves));
    let away = *moves.iter().find(|m| m.dest.distance(ms[0].pos) == 7 && !m.end_prone && !m.attempt_stand).unwrap();
    refresh_pods(&b, &mut ms);
    assert!(ms[0].pod_blind);
    crate::combat::apply_move(&b, &mut ms, 1, away, &mut Rng::new(1));
    assert!(!ms[0].pod_blind);
}

// Core p.127: the salvo search expects what the resolver deals.
#[test]
fn snub_nose_ppc_is_priced_by_its_bracket_under_water() {
    let gun = read(&[], &[(LOC_RT, "ISSNPPC", 2)]).unwrap();
    for (dist, wet, damage) in [(5, false, 10.0), (5, true, 8.0), (11, false, 8.0), (11, true, 5.0)] {
        let (mut b, ms) = duel(gun, plain(), dist);
        b.hexes.iter_mut().for_each(|h| h.water = if wet { 2 } else { 0 });
        let tn = weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap().0;
        let edmg = crate::bot::best_salvo_vs_target_full(&b, &ms, 0, None, 1, None, 13, None).0;
        assert!((edmg - prob_2d6(tn) * damage).abs() < 1e-4, "{dist} {wet}: {edmg}");
    }
}
