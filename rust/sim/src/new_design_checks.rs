// Tests of the designs and items admitted after release 0.1. BOT_TEST_MEKS names the mekfiles/meks folder.
use crate::combat::*;
use crate::hex::{Board, Coord};
use crate::mech::*;
use crate::movement::MoveCandidate;
use crate::rng::Rng;

fn load(rel: &str, id: u8, team: u8) -> Mech {
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    crate::mtf::parse_mtf_str(&std::fs::read_to_string(root.join(rel)).unwrap(), id, team).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn weapons(m: &Mech) -> Vec<(WeaponType, usize, Option<u8>)> {
    m.weapons[..m.num_weapons as usize].iter().map(|w| (w.wtype, w.loc as usize, w.loc2.map(|l|l.get()))).collect()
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

pub(crate) fn read(head: &[(&str, &str)], put: &[(usize, &str, usize)]) -> Result<Mech, String> {
    crate::mtf::parse_mtf_str(&text(head, put), 0, 0).map_err(|e| e.message)
}

#[test]
fn mek_b_weapons_match_megamek_profiles() {
    use crate::unit_file::{parse_admitting, Item};

    let profiles = include_str!("../tests/fixtures/mek_b_profiles.tsv");
    let cases = include_str!("../tests/fixtures/mek_b_shots.tsv");
    let board = Board::new_flat(12, 30);
    let mut target = load("3039u/Atlas AS7-D.mtf", 1, 1);
    target.facing = 3;
    for line in profiles.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let name = fields[0];
        let ammo = fields[1];
        let numbers: Vec<u8> = fields[2..].iter().map(|value| value.parse().unwrap()).collect();
        let mut slots = vec![(LOC_RA, name, usize::from(numbers[6]))];
        if !ammo.is_empty() {
            slots.push((LOC_LT, ammo, 1));
        }
        let design = text(&[], &slots);
        assert!(parse_admitting(&design, 0, 0, &[]).is_err(), "{name}");
        let item = match name {
            "Primitive Prototype PPC" => Item::MekBPrimitivePpc,
            _ if name.ends_with("Primitive") || name.ends_with("Prototype") => Item::MekBPrototypes,
            _ => Item::MekBWeapons,
        };
        let unit = parse_admitting(&design, 0, 0, &[item]).unwrap();
        let weapon = unit.weapons[0].wtype;
        let spec = weapon.spec();
        assert_eq!(unit.num_weapons, 1, "{name}");
        assert_eq!(
            [spec.heat, spec.damage, spec.min_range as u8, spec.short_range as u8, spec.med_range as u8,
                spec.long_range as u8, spec.crit_slots, spec.cluster_rack, spec.ammo_per_ton as u8],
            numbers.as_slice(), "{name}",
        );
        assert_eq!(unit.num_ammo, u8::from(!ammo.is_empty()), "{name}");
        if !ammo.is_empty() {
            assert_eq!(unit.ammo[0].wtype, weapon.ammunition());
            assert_eq!(unit.ammo[0].shots, spec.ammo_per_ton);
            assert_eq!(unit.ammo[0].loc as usize, LOC_LT);
            assert!(unit.weapon_ready(0));
            assert!(matches!(unit.crits[LOC_LT][0], CritSlot::Ammo(0)));
        }
        assert_eq!(weapon.range_modifier_env(spec.long_range + 1, false), None);
        if weapon.is_energy() {
            assert_eq!(weapon.range_modifier_env(spec.short_range, true), Some(2));
            assert_eq!(weapon.range_modifier_env(spec.med_range, true), Some(4));
            assert_eq!(weapon.range_modifier_env(spec.med_range + 1, true), None);
        }
        let mut shooter = load("3039u/Archer ARC-2R.mtf", 0, 0);
        shooter.pos = Coord::new(4, 26);
        shooter.facing = 0;
        shooter.gunnery = 4;
        let mount = usize::from(shooter.add_weapon(weapon, LOC_RA, false).unwrap());
        if !ammo.is_empty() {
            shooter.add_ammo(weapon.ammunition(), LOC_LT, 1);
        }
        shooter.settle_loads();
        let mut compared = 0;
        for row in cases.lines() {
            let fields: Vec<_> = row.split('\t').collect();
            if fields[0] != name { continue; }
            let distance: i16 = fields[1].parse().unwrap();
            target.pos = Coord::new(4, 26 - distance);
            let hit = weapon_to_hit(&board, &shooter, &target, mount, 0, false).map(|(number, _)| number);
            let expected = (fields[2] != "-").then(|| fields[2].parse().unwrap());
            assert_eq!(hit, expected, "{name} at {distance}");
            compared += 1;
        }
        assert_eq!(compared, 5, "{name}");
    }
}

#[test]
fn mek_b_weapon_failures_and_heat() {
    use crate::mek_b_weapons::{extra_heat, misfire};
    use WeaponType::*;
    let board = Board::new_flat(12, 12);
    for weapon in [Hvac10, PrototypeGauss, PrototypeLB10X, PrototypeLB10XSlug, PrimitiveAC10, PrototypeUltra10] {
        let mut unit = Mech::from_template(0, 0, 0);
        let slot = usize::from(unit.add_weapon(weapon, LOC_RT, false).unwrap());
        unit.add_ammo(weapon.ammunition(), LOC_LT, 1);
        let mut rng = Rng::new(17);
        assert!(!misfire(&board, &mut unit, slot, 3, &mut rng));
        assert!(!unit.weapons[slot].destroyed);
        let cancelled = misfire(&board, &mut unit, slot, 2, &mut rng);
        assert_eq!(cancelled, !matches!(weapon, PrimitiveAC10 | PrototypeUltra10));
        assert_eq!(unit.weapons[slot].destroyed, weapon != PrototypeUltra10);
        assert_eq!(unit.pilot_hits > 0, weapon == Hvac10);
    }
    let mut empty = Mech::from_template(0, 0, 0);
    let gun = usize::from(empty.add_weapon(Hvac10, LOC_RT, false).unwrap());
    assert!(misfire(&board, &mut empty, gun, 2, &mut Rng::new(17)));
    assert_eq!(empty.pilot_hits, 0);
    for weapon in [PrototypeERLarge, PrototypeMediumPulse, PrototypeClanERMedium, PrototypeClanERSmall] {
        let mut unit = Mech::from_template(0, 0, 0);
        let w = usize::from(unit.add_weapon(weapon, LOC_RT, false).unwrap());
        let mut rng = Rng::new(42);
        let rolled = rng.clone().d6();
        extra_heat(&mut unit, w, &mut rng);
        assert_eq!(unit.weapon_heat_this_turn, if weapon.spec().is_clan { 0 } else { rolled });
    }
}

#[test]
fn mek_b_mixed_sinks_and_single_slot_prototype_jets() {
    use crate::unit_file::{parse_admitting, Item};
    let design = text(&[("jump mp", "2")], &[
        (LOC_LT, "ISDoubleHeatSinkPrototype", 6),
        (LOC_RT, "ISPrototypeImprovedJumpJet", 2),
    ]);
    let mut unit = parse_admitting(&design, 0, 0, &[Item::MekBPrototypes]).unwrap();
    assert_eq!((unit.active_heat_sinks, unit.sink_cooling()), (8, 12));
    unit.x6_mut().sinks_off = 8;
    assert_eq!(unit.sink_cooling(), 4);
    let board = Board::new_flat(12, 12);
    for (slot, cooling) in [(1, 2), (0, 2), (5, 0)] {
        apply_single_crit(&board, &mut unit, LOC_LT, slot, false, &mut Rng::new(1));
        assert_eq!(unit.sink_cooling(), cooling);
    }
    assert_eq!((unit.jump_heat(1), unit.jump_heat(4)), (6, 8));
    assert_eq!(unit.working_jets(LOC_RT), 2);
}

#[test]
fn mek_b_tools_lose_their_swing_with_the_mount() {
    use crate::unit_file::{parse_admitting, Item};
    let board = Board::new_flat(12, 12);
    let mut target = Mech::from_template(1, 1, 0);
    target.pos = Coord::new(4, 3);
    for (name, slots, points, modifier) in [
        ("Chainsaw", 5, 5, 0), ("MiningDrill", 4, 4, -1), ("Spot Welder", 1, 5, -1),
        ("IS Flail", 4, 9, 0), ("Chain Whip", 2, 3, -2), ("Backhoe", 6, 6, 1),
        ("IS Wrecking Ball", 5, 8, 1), ("Dual Saw", 7, 7, 0), ("Combine", 4, 3, -2),
        ("Heavy-Duty Pile Driver", 8, 10, 2), ("Rock Cutter", 5, 5, 1),
    ] {
        let source = text(&[], &[(LOC_RA, name, slots)]);
        let mut unit = parse_admitting(&source, 0, 0, &[Item::MekBTools]).unwrap();
        unit.pos = Coord::new(4, 4);
        unit.facing = 0;
        unit.piloting = 5;
        unit.arm_has_lower[1] = true;
        let swing = |a: &Mech| melee_to_hit(&board, a, &target, 1, 0);
        assert_eq!(unit.melee_damage(1), points, "{name}");
        assert_eq!(swing(&unit), Some(5 + modifier), "{name}");
        unit.arm_fired_this_turn[1] = true;
        assert_eq!(swing(&unit), None);
        unit.arm_fired_this_turn[1] = false;
        apply_single_crit(&board, &mut unit, LOC_RA, 2, false, &mut Rng::new(2));
        assert_eq!(swing(&unit), None);
    }
}

#[test]
fn mek_b_movement_matches_release_units() {
    use crate::unit_file::{parse_admitting, Item, ADMITTED};
    let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").unwrap());
    let mut items = ADMITTED.to_vec();
    items.extend([Item::MekBPrototypes, Item::MekBPrimitivePpc, Item::MekBMovement]);
    let read = |name| {
        let source = std::fs::read_to_string(root.join(name)).unwrap();
        parse_admitting(&source, 0, 0, &items).unwrap()
    };
    let board = Board::new_flat(12, 12);
    for (name, singles, capacity, jump) in [
        ("XTRs/Succession Wars/Super Griffin GRF-2N-X.mtf", 10, 20, 6),
        ("XTRs/Succession Wars/Marauder MAD-4X.mtf", 12, 24, 0),
    ] {
        let mut m = read(name);
        assert_eq!((m.active_heat_sinks, m.sink_cooling(), m.effective_jump_mp()), (singles, capacity, jump));
        let (loc, slot) = (0..8).find_map(|loc| m.crits[loc].iter()
            .position(|s| matches!(s, CritSlot::PrototypeSink(_))).map(|slot| (loc, slot))).unwrap();
        apply_single_crit(&board, &mut m, loc, slot, false, &mut Rng::new(1));
        assert_eq!(m.sink_cooling(), capacity - 2);
    }
    let mut tracked = read("3145/NTNU RS/NTNU/Brahma BRM-6T.mtf");
    assert_eq!(tracked.effective_walk_mp(), 5);
    tracked.x6_mut().tracked = true;
    let track = tracked.crits[LOC_LL].iter().position(|&c| c == CritSlot::Track).unwrap();
    apply_single_crit(&board, &mut tracked, LOC_LL, track, false, &mut Rng::new(1));
    assert_eq!(tracked.effective_walk_mp(), 2);
    let mut quad = read("3085u/Cutting Edge/Thunder Fox TFT-C3.mtf");
    assert_eq!((quad.effective_jump_mp(), quad.jump_heat(4)), (4, 0));
    let slot = quad.crits[LOC_LL].iter().position(|&c| c == CritSlot::JumpBooster).unwrap();
    apply_single_crit(&board, &mut quad, LOC_LL, slot, false, &mut Rng::new(1));
    assert_eq!(quad.effective_jump_mp(), 0);
    let griffin = read("XTRs/Primitives IV/Griffin GRF-1A.mtf");
    assert_eq!((griffin.effective_jump_mp(), griffin.jump_heat(1), griffin.jump_heat(4)), (3, 3, 4));
    assert_eq!(griffin.x6().prototype_jets, 1);
}

#[test]
fn mek_b_saw_in_woods_is_a_physical_turn_even_without_a_target() {
    use crate::unit_file::{parse_admitting, Item};
    let mut board = Board::new_flat(12, 12);
    let source = text(&[], &[(LOC_RA, "Chainsaw", 5)]);
    let mut unit = parse_admitting(&source, 0, 0, &[Item::MekBTools]).unwrap();
    unit.pos = Coord::new(4, 4);
    unit.facing = 0;
    let offered = |board: &Board, m| crate::phase_history::physical_turn_eligible(board, &[m], 0);
    assert!(!offered(&board, unit));
    board.get_mut(unit.pos.neighbor(4)).woods = 1;
    assert!(!offered(&board, unit));
    board.get_mut(unit.pos.neighbor(2)).woods = 1;
    assert!(offered(&board, unit));
    unit.arm_fired_this_turn[1] = true;
    board.get_mut(unit.pos).woods = 1;
    assert!(offered(&board, unit));
    apply_single_crit(&board, &mut unit, LOC_RA, 2, false, &mut Rng::new(1));
    assert!(!offered(&board, unit));
}

/// Every design the import accepts, by path.
pub(crate) fn played() -> Vec<(String, Mech)> {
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
            if slots != m.slot_width(m.weapons[w].wtype.spec().crit_slots) as usize {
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
            (format!("{:?}", w.wtype), w.loc, w.loc2.map_or(-1, |l|i32::from(l.get())), w.rear_mounted as u8, s.heat, s.damage, s.cluster_rack,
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
/// location:slot = ordinary, aimed at the left torso, aimed at the head; x if there is no such shot. Flag k0, k1 or k2: the
/// load in the guns, by its place in `WeaponType::loads`.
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
        for (i, _) in f[3].match_indices('S') {
            let at = |k: usize| f[3].as_bytes()[i + k] - b'0';
            let h = b.get_mut(Coord::new(6, 28 - i16::from(at(1))));
            h.smoke = at(2);
            crate::fire_smoke::set_haze(h);
        }
        // The sixth field: the first four numbers of a WEATHER row.
        if let Some(sky) = f.get(5) {
            let n: Vec<i8> = sky.split(',').map(|x| x.parse().unwrap()).collect();
            ms[0].weather.shots = n.try_into().unwrap();
        }
        refresh_pods(&b, &mut ms);
        for w in 0..ms[0].num_weapons as usize {
            let load_count = ms[0].weapons[w].wtype.loads().len();
            if let Some(loads) = f.get(6) {
                let loc = ms[0].weapons[w].loc as usize;
                let slot = ms[0].crits[loc].iter().position(|&c| c == CritSlot::Weapon(w as u8)).unwrap();
                let key = format!("{loc}:{slot}");
                let index = loads.split(',').filter_map(|entry| entry.split_once('='))
                    .find(|(mount, _)| *mount == key)
                    .map_or(0, |(_, index)| index.parse().unwrap());
                if load_count > 0 {
                    assert!(index < load_count, "{case}: invalid load for {key}");
                    ms[0].set_load(w, index);
                }
            } else {
                ms[0].set_load(w, digit('k', 1).unwrap_or(0) as usize % load_count.max(1));
            }
        }
        if ms.len() > 2 {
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
            let got: Vec<_> = of(&m, t).iter().map(|&w| (m.weapons[w].loc as usize, m.weapons[w].second_loc().unwrap())).collect();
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
        let mut board = Board::new_flat(16, 17);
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
        resolve_weapon_phase(&mut board, &mut ms, &[d], &mut Rng::new(3));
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
            (vec![("gyro", "Heavy Duty Gyro")], vec![]),
            (vec![("armor", "Primitive(Inner Sphere)")], vec![]),
            (vec![("cockpit", "Primitive Cockpit")], vec![]),
            (vec![("ejection", "Full Head Ejection System")], vec![]),
        ] {
            read(&head, &put).unwrap();
        }
        for head in [
            ("structure", "IS Industrial"), ("heat sinks", "10 Laser"), ("cockpit", "Primitive Industrial Cockpit"),
            ("engine", "275 I.C.E. Engine"), ("mass", "105"),
        ] {
            assert!(read(&[head], &[]).is_ok(), "{head:?}");
        }
        for head in [
            ("Config", "LAM"), ("Config", "Tripod"), ("Config", "QuadVee"), ("cockpit", "Interface Cockpit"), ("armor", "Patchwork"),
        ] {
            assert!(read(&[head], &[]).is_err(), "{head:?}");
        }
        for (name, n) in [
            ("Mek Taser", 3), ("NovaCEWS", 1), ("ISDoubleHeatSinkPrototype", 3), ("Chainsaw", 5), ("ISVehicleFlamer", 1),
            ("CLWERPPC", 3), ("ISElectronicWarfareEquipment", 4), ("ISHVAC10", 6), ("CLiATM12", 5), ("Primitive Prototype PPC", 3),
        ] {
            assert!(read(&[], &[(LOC_RT, name, n)]).is_ok(), "{name}");
        }
        for (name, n) in [
            ("ISArrowIV", 12), ("ISRISCLaserPulseModule", 1), ("CLImprovedLargeLaser", 1), ("CLMekMortar8", 3), ("ISLightBlazer", 2),
            ("Zz Unknown Device", 1), ("BeagleActiveProbePrototype", 3), ("ISAMSAmmo (ARMORED)", 1),
        ] {
            assert!(read(&[], &[(LOC_RT, name, n)]).is_err(), "{name}");
        }
        // Core p.207. The two probe slots each carry their own protection.
        let probe = read(&[], &[(LOC_RT, "BeagleActiveProbe (ARMORED)", 2)]).unwrap();
        assert!(probe.has_bap);
        assert_eq!(probe.x6().slot_armored[LOC_RT], 3);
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
pub(crate) fn duel(mut a: Mech, mut b: Mech, dist: i16) -> (Board, Vec<Mech>) {
    (a.id, a.team, b.id, b.team) = (10, 0, 11, 1);
    (a.pos, b.pos) = (Coord::new(6, 28), Coord::new(6, 28 - dist));
    b.facing = 3;
    (Board::new_flat(13, 30), vec![a, b])
}

pub(crate) fn plain() -> Mech {
    read(&[], &[]).unwrap()
}

/// What the cluster roll of weapon `w` of unit 0 is modified by, read from the damage of many volleys at unit 1.
pub(crate) fn cluster_mod_of(board: &mut Board, ms: &[Mech], w: usize) -> i32 {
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
        let (mut b, ms) = duel(lrm10(1, CAPABLE), plain(), 14);
        assert_eq!(cluster_mod_of(&mut b, &ms, 0), 2);
        for (y, want) in [(28 - 7, 2), (28 - 6, 0), (28 - 8, 0), (28 - 14, 0), (28, 0)] {
            let mut ms = ms.clone();
            jammer(&mut ms, 6, y);
            assert_eq!(cluster_mod_of(&mut b, &ms, 0), want, "suite at row {y}");
            ms[2].team = 0;
            assert_eq!(cluster_mod_of(&mut b, &ms, 0), 2, "friendly suite at row {y}");
        }
    }

    #[test]
    fn needs_the_system_its_missiles_and_sight() {
        for gun in [lrm10(1, "IS Ammo LRM-10"), lrm10(0, CAPABLE)] {
            let (mut b, ms) = duel(gun, plain(), 14);
            assert_eq!(cluster_mod_of(&mut b, &ms, 0), 0);
        }
        // The system lost to a critical hit; the launcher still fires.
        let (mut b, mut ms) = duel(lrm10(1, CAPABLE), plain(), 14);
        live_spent_crit(&b, &mut ms[0], LOC_RT, 2);
        assert!(ms[0].weapon_ready(0));
        assert_eq!(cluster_mod_of(&mut b, &ms, 0), 0);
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
            resolve_weapon_phase(&mut b, &mut after, &[d], &mut Rng::new(seed));
            let dealt = after[0].total_damage_dealt;
            assert!(dealt == 0 || dealt == u32::from(cluster_hits(10, roll)), "seed {seed}");
        }
    }

    #[test]
    fn each_system_serves_its_own_launcher() {
        let m = read(&[], &[(LOC_RT, "LRM 10", 4), (LOC_RT, "ISArtemisIV", 1), (LOC_LT, CAPABLE, 1)]).unwrap();
        assert_eq!((m.num_weapons, m.weapons[0].guided(), m.weapons[1].guided()), (2, true, false));
        let (mut b, ms) = duel(m, plain(), 14);
        assert_eq!((cluster_mod_of(&mut b, &ms, 0), cluster_mod_of(&mut b, &ms, 1)), (2, 0));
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
        read(&[], &[(LOC_RT, "ISAngelECMSuite", 2)]).unwrap();
        for (name, n) in [(SUITE, 4), ("WatchdogECMSuite", 4)] {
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
            ("improvedsmallheavylaser", "improvedheavysmalllaser"), ("improvedmediumheavylaser", "improvedheavymediumlaser"),
            ("hyperassaultgauss20", "hag20"), ("hyperassaultgauss30", "hag30"), ("hyperassaultgauss40", "hag40"),
            ("mml3lrm", "mml3"), ("mml5lrm", "mml5"), ("mml7lrm", "mml7"), ("mml9lrm", "mml9"),
            ("improvedlargeheavylaser", "improvedheavylargelaser"),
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
            for word in ["(omnipod)", "(r)", "(split)", "(t)", "(clan)", "artemis v-capable", "artemis-capable", "narc-capable", " - full", " - half", "ammo", "rifle"] {
                name = name.replace(word, "");
            }
            let mut name = bare(&name);
            // "ISLBXAC10", and the two loads, which have rows of their own.
            if let Some(size) = name.strip_prefix("lbxac") {
                name = format!("lb{size}xac");
            } else if name.starts_with("lb") && w.loads().len() > 1 {
                assert_eq!(name.ends_with("cluster"), w.spec().is_lbx, "{line}");
                name = name.replace("cluster", "ac");
            }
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
        for line in ["ISLightBlazer", "Light Blazer", "CLStreakLRM11", "ISHVAC10",
            "ISRotaryAC5", "ISLBXAC10Prototype", "IS LB 10-X AC Ammo (THB)", "IS LB 10-X Cluster Ammo (THB)", "CLStreakLRM10OS", "Enhanced LRM 10 (OS)", "Clan Heavy Machine Gun Array", "CLiATM9", "Clan Ammo iATM-12 HE", "IS Ammo MML-7 SRM Inferno", "ISMML7 (OS)",
            "ISERFlamer", "ISHeavyFlamer", "ISMagshotGR", "ISNarcBeacon", "ISMPod",
            "IS Ammo LRTorpedo-15", "Clan Streak LRM 1 Ammo", "ISEnhancedLRM10 Ammo Thunder", "ISEnhancedLRM10 Ammo Artemis-capable w/ Incendiary", "SRM 6 (OS)", "ISSRM6OS", "ISMediumXPulseLaser (ARMORED)", "Light Auto Cannon/10",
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
                resolve_weapon_phase(&mut b, &mut after, &[d], &mut Rng::new(seed));
                assert!([0, damage].contains(&after[0].total_damage_dealt), "{dist} {wet}");
                hits += after[0].total_damage_dealt;
            }
            assert!(hits > 0);
        }
    }

    #[test]
    fn mrm40_cluster() {
        assert_eq!((cluster_hits(40, 7 - 1), cluster_hits(40, 3 - 1)), (24, 12));
        let (mut b, ms) = duel(armed("MRM 40", 7), plain(), 5);
        assert_eq!(cluster_mod_of(&mut b, &ms, 0), -1);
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
        let mobile = aiming::at_mobile_targets();
        assert_eq!(mobile, std::env::var("BOT_AIM_MOBILE").as_deref() == Ok("1"));
        let mut a = read(&[], &[(LOC_LA, "ISTargetingComputer", 2)]).unwrap();
        for _ in 0..4 {
            a.add_weapon(ERMediumLaser, LOC_RT, false).unwrap();
        }
        a.gunnery = 1;
        let (mut b, mut ms) = duel(a, plain(), 4);
        ms[1].armor[LOC_CT] = 0;
        ms[1].internal[LOC_CT] = 8;
        let d = crate::bot::choose_weapon_declaration(&b, &ms, 0);
        assert_ne!(d.weapon_mask, 0);
        let (_, q) = crate::queen_bot::salvo_declaration(&b, &ms, 0, 1, 13, None).unwrap();
        assert_ne!(q.weapon_mask, 0);
        for shot in [&d, &q] {
            assert_eq!(shot.aim != NO_AIM, mobile, "{shot:?}");
        }
        let mut d = d;
        d.aim = NO_AIM;
        let mut aimed = d;
        aimed.aim = aiming::plan_aim(&b, &ms, 0, 1, d.torso_twist, false, d.weapon_mask, 0, 1.0).unwrap().aim;
        assert!((0..4).any(|w| aimed.aim[w] == LOC_CT as u8));
        let mut kills = [0; 2];
        for seed in 0..400 {
            for (k, d) in [d, aimed].iter().enumerate() {
                let mut after = ms.clone();
                resolve_weapon_phase(&mut b, &mut after, &[*d], &mut Rng::new(seed));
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
        let (mut b, ms) = pair(ERMediumLaser, 5);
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
                resolve_weapon_phase(&mut b, &mut after, &[d], &mut Rng::new(seed));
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
            // Core patch 0273: nobody may name another location.
            for aim in 0..8 {
                let leg = matches!(aim as usize, LOC_LL | LOC_RL);
                assert_eq!(declared_aim(&b, &ms[0], &ms[1], 0, aim, 1, 5, false, false), if leg { AimedShot::At(aim as usize, 9) } else { AimedShot::None });
            }
            let mut d = WeaponDeclaration::hold(0);
            (d.target_idx, d.weapon_mask) = (1, 1);
            for aim in [AIM_NONE, LOC_LL as u8] {
                d.aim[0] = aim;
                for seed in 0..150 {
                    let mut after = ms.clone();
                    resolve_weapon_phase(&mut b, &mut after, &[d], &mut Rng::new(seed));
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

    // Core pp.62, 67, 127; Core patch 0274, the cases of LegWeaponInShallowWaterTest: "Underwater attacks cannot be made through Depth 0
    // hexes". Both stand in Depth 1.
    #[test]
    fn a_leg_weapon_in_shallow_water_does_not_fire_across_dry_ground() {
        for (between, fires) in [(&[][..], true), (&[1], true), (&[1, 1], true), (&[2], true), (&[2, 1], true),
                (&[0], false), (&[1, 0], false), (&[0, 1], false)] {
            let mut a = read(&[], &[(LOC_LA, "ISTargetingComputer", 2)]).unwrap();
            a.gunnery = 6;
            a.add_weapon(ERMediumLaser, LOC_RL, false).unwrap();
            a.add_weapon(ERMediumLaser, LOC_RT, false).unwrap();
            let (mut b, ms) = duel(a, plain(), between.len() as i16 + 1);
            b.hexes.iter_mut().for_each(|h| h.water = 1);
            for (i, &depth) in between.iter().enumerate() {
                b.get_mut(Coord::new(ms[1].pos.x, ms[1].pos.y + 1 + i as i16)).water = depth;
            }
            let shot = |w| weapon_to_hit_full(&b, &ms, 0, 1, w, 0, false);
            assert_eq!(shot(0), fires.then_some((7, false, false)), "{between:?}");
            // The torso weapon is above the water: +1 for the target's cover, no change of range.
            assert_eq!(shot(1), Some((6, true, false)), "{between:?}");
        }
    }

    // Core pp.70, 200; Core patch 0273, the cases of SubmergedAimTest: under water the same rules hold for the head, a pulse laser and
    // cover, here from a bed that rises in front of the target.
    #[test]
    fn aimed_shots_follow_the_same_rules_under_water() {
        let setup = |w: WeaponType, still: bool, before: u8| {
            let mut a = read(&[], &[(LOC_LA, "ISTargetingComputer", 2)]).unwrap();
            a.gunnery = 6;
            a.add_weapon(w, LOC_RT, false).unwrap();
            let (mut b, mut ms) = duel(a, plain(), 3);
            b.hexes.iter_mut().for_each(|h| h.water = 2);
            let near = ms[1].pos.neighbor(ms[1].pos.direction_to(ms[0].pos));
            b.get_mut(near).water = before;
            ms[1].shutdown = still;
            (b, ms)
        };
        let aim = |(b, ms): &(Board, Vec<Mech>), loc: usize| {
            let (tn, cover, indirect) = weapon_to_hit_full(b, ms, 0, 1, 0, 0, false).unwrap();
            declared_aim(b, &ms[0], &ms[1], 0, loc as u8, 1, tn, cover, indirect)
        };
        let still = setup(ERMediumLaser, true, 2);
        assert_eq!((aim(&still, LOC_LT), aim(&still, LOC_HD)), (AimedShot::At(LOC_LT, 3), AimedShot::At(LOC_HD, 11)));
        let moving = setup(ERMediumLaser, false, 2);
        assert_eq!((aim(&moving, LOC_LT), aim(&moving, LOC_HD)), (AimedShot::At(LOC_LT, 11), AimedShot::None));
        assert_eq!(aim(&setup(MediumPulseLaser, false, 2), LOC_LT), AimedShot::None);
        let covered = setup(ERMediumLaser, true, 1);
        assert_eq!((aim(&covered, LOC_LT), aim(&covered, LOC_LL)), (AimedShot::At(LOC_LT, 3), AimedShot::None));
    }

    #[test]
    fn hits_go_where_the_shot_is_aimed() {
        let (mut b, mut ms) = pair(ERMediumLaser, 3);
        ms[0].gunnery = 0;
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask, d.aim[0]) = (1, 1, LOC_LL as u8);
        let (mut hits, mut leg) = (0, 0);
        for seed in 0..600 {
            let mut after = ms.clone();
            resolve_weapon_phase(&mut b, &mut after, &[d], &mut Rng::new(seed));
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
    let (mut b, mut ms) = duel(a, e, 6);
    let mut moves = vec![];
    ms[1].facing = 0;
    crate::movement::with_scratch(|sc| crate::movement::enumerate_moves(&b, &ms, 1, sc, &mut moves));
    let away = *moves.iter().find(|m| m.dest.distance(ms[0].pos) == 7 && !m.end_prone && !m.attempt_stand).unwrap();
    refresh_pods(&b, &mut ms);
    assert!(ms[0].pod_blind);
    crate::combat::apply_move(&mut b, &mut ms, 1, away, &mut Rng::new(1));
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

// Core pp.186, 187, 197, 249, 252. The cases e8-row-*, e8-tn-*, e8-streak-lrm-* and e8-indirect-* of v6, and elrm-artemis.
mod long_range_missiles {
    use super::*;
    use WeaponType::*;

    #[test]
    fn rows() {
        // (weapon, heat, ranges, slots, shots per ton)
        for (w, heat, range, slots, shots) in [
            (EnhancedLRM5, 2, [3, 7, 14, 21], 2, 24), (EnhancedLRM10, 4, [3, 7, 14, 21], 4, 12),
            (EnhancedLRM15, 5, [3, 7, 14, 21], 6, 8), (EnhancedLRM20, 6, [3, 7, 14, 21], 9, 6),
            (ExtendedLRM5, 3, [10, 12, 22, 38], 1, 18), (ExtendedLRM10, 6, [10, 12, 22, 38], 4, 9),
            (ExtendedLRM15, 8, [10, 12, 22, 38], 6, 6), (ExtendedLRM20, 10, [10, 12, 22, 38], 8, 4),
            (ClanStreakLRM5, 2, [0, 7, 14, 21], 1, 24), (ClanStreakLRM10, 4, [0, 7, 14, 21], 2, 12),
            (ClanStreakLRM15, 5, [0, 7, 14, 21], 3, 8), (ClanStreakLRM20, 6, [0, 7, 14, 21], 5, 6),
        ] {
            let s = w.spec();
            let rack: u8 = s.name.rsplit(' ').next().unwrap().parse().unwrap();
            assert_eq!((s.heat, [s.min_range, s.short_range, s.med_range, s.long_range]), (heat, range), "{w:?}");
            assert_eq!((s.crit_slots, s.ammo_per_ton, s.uses_ammo), (slots, shots, true), "{w:?}");
            assert_eq!((s.cluster_rack, s.cluster_group, s.damage, s.to_hit_mod, s.cluster_mod), (rack, 5, 1, 0, 0), "{w:?}");
            assert_eq!((s.is_streak, s.is_lrm, s.is_clan), (w as u8 >= ClanStreakLRM5 as u8, !s.is_streak, s.is_streak), "{w:?}");
            assert_eq!(w.ammo_explosion_dmg_per_shot(), u32::from(rack));
        }
    }

    fn streak(loc: usize) -> Mech {
        read(&[], &[(loc, "CLStreakLRM10", 2), (LOC_LT, "Clan Streak LRM 10 Ammo", 1)]).unwrap()
    }

    fn launcher(name: &'static str, bin: &'static str) -> Mech {
        read(&[], &[(LOC_RT, name, 4), (LOC_LT, bin, 1)]).unwrap()
    }

    #[test]
    fn target_numbers_and_indirect_fire() {
        let extended = launcher("Extended LRM 10", "IS Ammo Extended LRM-10");
        let enhanced = launcher("Enhanced LRM 10", "ISEnhancedLRM10 Ammo");
        for (gun, dist, want) in [(streak(LOC_RT), 7, 4), (extended, 8, 4 + 3), (extended, 12, 4), (extended, 22, 6), (enhanced, 3, 4 + 1), (enhanced, 4, 4)] {
            let (b, ms) = duel(gun, plain(), dist);
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).map(|x| x.0), Some(want), "{dist}");
        }
        for (gun, legal) in [(streak(LOC_RT), false), (extended, true), (enhanced, true)] {
            let (mut b, mut ms) = duel(gun, plain(), 14);
            for x in 0..13 {
                b.get_mut(Coord::new(x, 21)).elevation = 6;
            }
            let mut s = plain();
            (s.id, s.pos) = (12, Coord::new(7, 18));
            ms.push(s);
            assert_eq!(weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).map(|x| x.2), legal.then_some(true));
        }
    }

    #[test]
    fn a_streak_volley_hits_whole_or_costs_nothing() {
        let (mut b, ms) = duel(streak(LOC_LL), plain(), 7);
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 1);
        let mut seen = [0; 2];
        for seed in 0..100 {
            let mut after = ms.clone();
            after[1].armor = [60; 11];
            resolve_weapon_phase(&mut b, &mut after, &[d], &mut Rng::new(seed));
            let hit = after[0].total_damage_dealt > 0;
            seen[usize::from(hit)] += 1;
            let cost = (after[0].total_damage_dealt, after[0].weapon_heat_this_turn, after[0].ammo_for(ClanStreakLRM10));
            assert_eq!(cost, if hit { (10, 4, 11) } else { (0, 0, 12) });
            assert!(after[0].leg_fired_this_turn[0], "that leg may not kick, hit or miss");
            let groups: Vec<u8> = (0..11).map(|l| 60 - after[1].armor[l]).filter(|&n| n > 0).collect();
            assert!(groups.iter().all(|n| n % 5 == 0), "{groups:?}");
        }
        assert!(seen[0] > 5 && seen[1] > 50, "{seen:?}");
    }

    // Core p.206: an engaged Streak salvo takes the 7 row.
    #[test]
    fn a_streak_volley_met_by_an_ams() {
        let (mut b, mut ms) = duel(streak(LOC_RT), plain(), 7);
        assert!(ms[1].add_ams(LOC_CT, false));
        ms[1].ams_ammo = 12;
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 1);
        for seed in 0..60 {
            let mut after = ms.clone();
            after[1].armor = [60; 11];
            resolve_weapon_phase(&mut b, &mut after, &[d], &mut Rng::new(seed));
            assert!([0, u32::from(cluster_hits(10, 7))].contains(&after[0].total_damage_dealt));
        }
    }

    #[test]
    fn artemis() {
        for (name, bin) in [("Extended LRM 10", "IS Ammo Extended LRM-10 Artemis-capable"), ("Enhanced LRM 10", "ISEnhancedLRM10 Ammo Artemis-capable")] {
            let gun = read(&[], &[(LOC_RT, name, 4), (LOC_RT, "ISArtemisIV", 1), (LOC_LT, bin, 1)]).unwrap();
            let (mut b, ms) = duel(gun, plain(), 12);
            assert_eq!(cluster_mod_of(&mut b, &ms, 0), 2, "{name}");
        }
        assert!(read(&[], &[(LOC_RT, "CLStreakLRM10", 2), (LOC_RT, "CLArtemisIV", 1), (LOC_LT, "Clan Streak LRM 10 Ammo", 1)]).is_err());
    }
}

// Core pp.90-91, 96-97, 207-208. The cases case2-* of v6's group E6D.
mod case_ii {
    use super::*;

    /// A 'Mech with CASE II and two bins of machine gun ammunition in `loc`.
    fn cased(loc: usize) -> Mech {
        let mut m = read(&[], &[(loc, "ISCASEII", 1), (loc, "IS Machine Gun Ammo - Full", 2)]).unwrap();
        assert!(m.has_case_ii[loc] && !m.has_case[loc]);
        m.armor = [15; 11];
        m
    }

    /// The first dice of `Rng::new(seed)` that show `roll`.
    fn seed(roll: u8) -> u64 {
        (0..).find(|&s| Rng::new(s).roll_2d6() == roll).unwrap()
    }

    fn bang(m: &Mech, loc: usize, points: u32, seed: u64) -> Mech {
        let mut after = *m;
        apply_internal_explosion(&Board::new_flat(8, 8), &mut after, loc, points, false, &mut Rng::new(seed));
        after
    }

    #[test]
    fn caps() {
        let quiet = seed(2);
        for (at, from, points, rear, panel, lost) in [
            (LOC_LT, LOC_LT, 400, true, ARMOR_LTR, 10), (LOC_LA, LOC_LA, 400, false, LOC_LA, 10), (LOC_LT, LOC_LT, 6, true, ARMOR_LTR, 5),
            (LOC_LT, LOC_LA, 400, true, ARMOR_LTR, 10),
        ] {
            let m = cased(at);
            let after = bang(&m, from, points, quiet);
            assert_eq!(m.internal[at] - after.internal[at], 1, "{at} {from} {points}");
            assert_eq!(m.armor[panel] - after.armor[panel], lost, "{at} {from} {points} {rear}");
            assert_eq!(m.internal[LOC_CT], after.internal[LOC_CT]);
            assert_eq!(after.internal[LOC_LA] == 0, from != at);
        }
        let mut m = cased(LOC_LT);
        m.internal[LOC_LT] = 1;
        let after = bang(&m, LOC_LT, 400, quiet);
        assert_eq!((after.internal[LOC_LT], after.internal[LOC_CT]), (0, m.internal[LOC_CT]));
        assert_eq!(after.damage_taken_this_phase, 1, "no armour is vented");
    }

    // The check of an explosion is made at -1, that of a weapon's hit is not.
    #[test]
    fn critical_checks() {
        let mut m = cased(LOC_LT);
        m.ammo.iter_mut().for_each(|b| b.shots = 0);
        let hits = |m: &Mech| m.crit_hit[LOC_LT].iter().filter(|&&h| h).count();
        for (roll, want) in [(8, 0), (9, 1), (12, 2)] {
            assert_eq!(hits(&bang(&m, LOC_LT, 400, seed(roll))), want, "{roll}");
        }
        let mut shot = m;
        shot.armor[LOC_LT] = 0;
        apply_damage(&Board::new_flat(8, 8), &mut shot, LOC_LT, false, 5, false, false, false, &mut Rng::new(seed(8)));
        assert_eq!(hits(&shot), 1);
    }

    #[test]
    fn the_second_bin_of_a_destroyed_location() {
        for (roll, want) in [(8, 0), (9, 1)] {
            let mut m = cased(LOC_LT);
            m.internal[LOC_LT] = 1;
            m.pilot_hits = 0;
            trigger_ammo_explosion(&Board::new_flat(8, 8), &mut m, 0, false, &mut Rng::new(seed(roll)));
            assert_eq!(m.internal[LOC_LT], 0);
            assert_eq!(m.pilot_hits, 1 + want, "{roll}: a second explosion hurts the pilot again");
        }
    }

    // Core p.208: a hit on the slot is rolled again.
    #[test]
    fn the_slot_takes_no_critical_hit() {
        let m = read(&[("techbase", "Clan")], &[(LOC_RA, "CLCASEII", 1), (LOC_RA, "Medium Laser", 1)]).unwrap();
        assert!(m.has_case_ii[LOC_RA]);
        assert_eq!(m.crits[LOC_RA][2], CritSlot::Empty);
        assert_eq!(m.crits[LOC_RA][3], CritSlot::Weapon(0));
        assert!(read(&[], &[(LOC_RT, "ISCASEP", 1)]).is_err());
    }
}

// Core pp.57, 66, 70, 76, 92, 124, 196-197, 200-201. The cases range-*, target-*, intervening-partly, beagle-*, bloodhound-*,
// probe-out-target-in, indirect-probe-*, smoke-los and watchdog-critical of v6's group E2.
mod probe {
    use super::*;

    const ALL: [(&str, usize, u8, i16); 5] = [
        ("CLLightActiveProbe", 1, 3, 3), ("BeagleActiveProbe", 2, 4, 4), ("CLActiveProbe", 1, 5, 5), ("WatchdogECMSuite", 2, 5, 5),
        ("BloodhoundActiveProbe", 3, 8, 8),
    ];

    /// A Clan 'Mech with a Clan ER large laser, an LRM 20 and the named probe.
    fn seer(probe: Option<(&'static str, usize)>) -> Mech {
        let mut put = vec![(LOC_RT, "CLERLargeLaser", 1), (LOC_RT, "CLLRM20", 4), (LOC_LT, "Clan Ammo LRM-20", 1)];
        put.extend(probe.map(|(name, n)| (LOC_LT, name, n)));
        read(&[("techbase", "Clan")], &put).unwrap()
    }

    fn beagle() -> Mech {
        seer(Some(("BeagleActiveProbe", 2)))
    }

    fn haze(b: &mut Board, y: i16, level: u8) {
        let h = b.get_mut(Coord::new(6, y));
        h.smoke = level;
        crate::fire_smoke::set_haze(h);
    }

    fn tn(b: &Board, ms: &[Mech]) -> Option<i32> {
        let mut ms = ms.to_vec();
        refresh_pods(b, &mut ms);
        weapon_to_hit_full(b, &ms, 0, 1, 0, 0, false).map(|x| x.0)
    }

    #[test]
    fn ranges() {
        for (name, slots, range, reach) in ALL {
            let m = seer(Some((name, slots)));
            assert!(m.has_bap && m.probe_range == range && m.has_ecm == name.contains("ECM"), "{name}");
            for (dist, delta) in [(reach, 0), (reach + 1, 1)] {
                let (mut b, ms) = duel(m, plain(), dist);
                let clear = tn(&b, &ms).unwrap();
                haze(&mut b, ms[1].pos.y, 1);
                assert_eq!(tn(&b, &ms), Some(clear + delta), "{name} at {dist}");
            }
        }
    }

    #[test]
    fn smoke_in_the_targets_hex() {
        for (m, dist, woods, smoke, fire, delta) in [
            (beagle(), 4, 0, 2, 0, 0), (beagle(), 1, 1, 1, 0, 1), (beagle(), 1, 0, 0, 2, 0), (seer(None), 1, 0, 2, 0, 2), (beagle(), 1, 2, 1, 0, 2),
        ] {
            let (mut b, ms) = duel(m, plain(), dist);
            let clear = tn(&b, &ms).unwrap();
            let h = b.get_mut(ms[1].pos);
            (h.woods, h.smoke, h.fire) = (woods, smoke, fire);
            crate::fire_smoke::set_haze(h);
            assert_eq!(tn(&b, &ms), Some(clear + delta), "woods {woods} smoke {smoke} fire {fire}");
        }
    }

    #[test]
    fn smoke_between() {
        // Hex by hex, in the range of the probe only.
        let (mut b, ms) = duel(seer(Some(("CLLightActiveProbe", 1))), plain(), 6);
        let clear = tn(&b, &ms).unwrap();
        haze(&mut b, 28 - 2, 1);
        haze(&mut b, 28 - 5, 1);
        assert_eq!(tn(&b, &ms), Some(clear + 1));
        // The line of sight stays blocked.
        let (mut b, ms) = duel(beagle(), plain(), 4);
        for y in 25..28 {
            haze(&mut b, y, 1);
        }
        assert_eq!(tn(&b, &ms), None);
        // Smoke below the line adds nothing, so nothing is taken off.
        let (mut b, ms) = duel(beagle(), plain(), 4);
        for y in [24, 28] {
            b.get_mut(Coord::new(6, y)).elevation = 3;
        }
        let clear = tn(&b, &ms);
        haze(&mut b, 26, 1);
        assert_eq!(tn(&b, &ms), clear);
    }

    // A line along a hex border: only the side that the line of sight takes counts.
    #[test]
    fn smoke_beside_a_divided_line() {
        for side in 0..2 {
            for probe in [false, true] {
                let (mut b, mut ms) = duel(if probe { beagle() } else { seer(None) }, plain(), 4);
                ms[1].pos = Coord::new(9, 28);
                let mut steps = [crate::hex::InterveningStep { primary: ms[0].pos, alt: None }; 64];
                let (at, split) = (26..32).find_map(|y| {
                    let to = Coord::new(8, y);
                    let steps = crate::hex::intervening_hexes(ms[0].pos, to, &mut steps);
                    steps.iter().find_map(|s| Some((to, [s.primary, s.alt?])))
                }).expect("a divided line");
                ms[1].pos = at;
                let at = split[side];
                ms[0].facing = 1;
                let clear = tn(&b, &ms).unwrap();
                b.get_mut(at).smoke = 1;
                crate::fire_smoke::set_haze(b.get_mut(at));
                assert_eq!(tn(&b, &ms), Some(clear + i32::from(!probe)), "side {side} probe {probe}");
            }
        }
    }

    #[test]
    fn hostile_ecm() {
        // The field reaches the probe; the target's own suite, 1 hex away, does too.
        for (name, slots, delta) in [("BeagleActiveProbe", 2, 1), ("BloodhoundActiveProbe", 3, 0)] {
            let mut t = plain();
            t.has_ecm = true;
            let (mut b, ms) = duel(seer(Some((name, slots))), t, 1);
            let clear = tn(&b, &ms).unwrap();
            haze(&mut b, ms[1].pos.y, 1);
            assert_eq!(tn(&b, &ms), Some(clear + delta), "{name}");
        }
        // Only the target is inside.
        let (mut b, mut ms) = duel(beagle(), plain(), 4);
        let mut e = plain();
        (e.id, e.team, e.has_ecm, e.pos) = (12, 1, true, Coord::new(6, 28 - 7));
        ms.push(e);
        let clear = tn(&b, &ms).unwrap();
        haze(&mut b, 24, 1);
        assert_eq!(tn(&b, &ms), Some(clear));
        // A friendly suite does no harm.
        (ms[2].team, ms[2].pos) = (0, Coord::new(7, 28));
        assert_eq!(tn(&b, &ms), Some(clear));
    }

    #[test]
    fn physical_attacks() {
        for (m, delta) in [(beagle(), 0), (seer(None), 1)] {
            let (mut b, ms) = duel(m, plain(), 1);
            let mut rush = ms[0];
            rush.move_mode = MoveMode::Run;
            let all = |b: &Board| {
                [kick_to_hit(b, &ms[0], &ms[1]), punch_to_hit(b, &ms[0], &ms[1], 0), crate::displace::push_to_hit(b, &ms[0], &ms[1]),
                    crate::charge_dfa::charge_tn(b, &rush, MoveMode::Run, &ms[1])].map(|x| x.unwrap())
            };
            let clear = all(&b);
            haze(&mut b, ms[1].pos.y, 1);
            assert_eq!(all(&b), clear.map(|x| x + delta));
        }
    }

    // The hexes between count, not the target hex itself.
    #[test]
    fn hex_attacks() {
        for (m, delta) in [(beagle(), 0), (seer(None), 1)] {
            let (mut b, ms) = duel(m, plain(), 3);
            let tn = |b: &Board| crate::fire_smoke::hex_to_hit(b, &ms[0], 0, Coord::new(6, 25), 0, false).unwrap();
            let clear = tn(&b);
            haze(&mut b, 25, 1);
            assert_eq!(tn(&b), clear);
            haze(&mut b, 26, 1);
            assert_eq!(tn(&b), clear + delta);
        }
    }

    // The line of sight is the spotter's, the probe the attacker's.
    #[test]
    fn indirect_fire() {
        for (owner, delta) in [(0, 0), (2, 1), (9, 1)] {
            for smoky in [25, 24] {
                let gun = |k: usize| if owner == k { beagle() } else { seer(None) };
                let (mut b, mut ms) = duel(gun(0), plain(), 3);
                b.get_mut(Coord::new(6, 27)).elevation = 6;
                let mut s = gun(2);
                (s.id, s.pos, s.facing) = (12, Coord::new(6, 20), 3);
                ms.push(s);
                let shot = |b: &Board| {
                    let x = weapon_to_hit_full(b, &ms, 0, 1, 1, 0, false).unwrap();
                    assert!(x.2, "indirect");
                    let mut d = WeaponDeclaration::hold(0);
                    (d.target_idx, d.weapon_mask) = (1, 2);
                    let plan = plan_spotters(b, &ms, &[d]);
                    (x.0, weapon_to_hit_planned(b, &ms, 0, 1, 1, 0, false, &plan).unwrap().0)
                };
                let clear = shot(&b);
                haze(&mut b, smoky, 1);
                assert_eq!(shot(&b), (clear.0 + delta, clear.1 + delta), "probe of {owner}, smoke in row {smoky}");
            }
        }
    }

    #[test]
    fn lost() {
        for (name, slots, _, _) in ALL {
            let b = Board::new_flat(8, 8);
            for k in 1..=slots {
                let mut m = seer(Some((name, slots)));
                live_spent_crit(&b, &mut m, LOC_LT, k);
                assert!(!m.has_bap && !m.has_ecm, "{name} slot {k}");
            }
            let mut m = seer(Some((name, slots)));
            destroy_location(&mut m, LOC_LT);
            assert!(!m.has_bap && !m.has_ecm);
        }
    }

    #[test]
    fn refused() {
        for put in [
            vec![(LOC_LT, "BeagleActiveProbe", 4)], vec![(LOC_LT, "BeagleActiveProbe", 2), (LOC_RT, "BloodhoundActiveProbe", 3)],
            vec![(LOC_LT, "CLActiveProbe", 1), (LOC_RT, "WatchdogECMSuite", 2)], vec![(LOC_LT, "ISGuardianECMSuite", 2), (LOC_RT, "WatchdogECMSuite", 2)],
        ] {
            assert!(read(&[], &put).is_err(), "{put:?}");
        }
        assert!(read(&[], &[(LOC_LT, "BeagleActiveProbe", 2), (LOC_RT, "ISGuardianECMSuite", 2)]).is_ok());
    }
}

// Core pp.45, 50, 98, 253. The cases jump-heat-standard-*, jump-heat-improved-* and improved-jet-slot-* of v6's group E6M.
mod improved_jets {
    use super::*;

    const JET: &str = "Improved Jump Jet";

    fn jumper(improved: bool, mp: &'static str) -> Mech {
        let n = mp.parse::<usize>().unwrap() - 2;
        let (name, k) = if improved { (JET, 2) } else { ("Jump Jet", 1) };
        read(&[("jump mp", mp)], &[(LOC_LT, name, (n - n / 2) * k), (LOC_RT, name, n / 2 * k), (LOC_LL, name, k), (LOC_RL, name, k)]).unwrap()
    }

    #[test]
    fn heat() {
        let (standard, improved) = (jumper(false, "5"), jumper(true, "5"));
        assert!(improved.improved_jets && !standard.improved_jets);
        for (hexes, a, b) in [(1, 3, 3), (3, 3, 3), (4, 4, 3), (5, 5, 3), (6, 6, 3), (7, 7, 4), (8, 8, 4), (10, 10, 5)] {
            assert_eq!((standard.jump_heat(hexes), improved.jump_heat(hexes)), (a, b), "{hexes}");
        }
    }

    // The menu, the forecast and the Heat Phase.
    #[test]
    fn a_jump_costs_it() {
        for (improved, want) in [(false, 8), (true, 4)] {
            let (mut b, ms) = duel(jumper(improved, "8"), plain(), 20);
            let mut menu = vec![];
            crate::movement::with_scratch(|sc| crate::movement::enumerate_moves(&b, &ms, 0, sc, &mut menu));
            let far = *menu.iter().find(|m| m.mode == MoveMode::Jump && m.hexes_moved == 8).expect("8 hexes");
            assert_eq!(far.heat, want);
            let mut after = ms.clone();
            crate::combat::apply_move(&mut b, &mut after, 0, far, &mut Rng::new(1));
            assert_eq!(after[0].movement_heat, want);
        }
    }

    #[test]
    fn two_slots_are_one_jet() {
        let b = Board::new_flat(8, 8);
        for (hits, want) in [(vec![0], 3), (vec![1], 3), (vec![0, 1], 3), (vec![1, 0], 3), (vec![], 4)] {
            let mut m = jumper(true, "4");
            for k in hits {
                live_spent_crit(&b, &mut m, LOC_LT, k);
            }
            assert_eq!(m.effective_jump_mp(), want);
        }
        let mut m = jumper(true, "6");
        assert_eq!((m.working_jets(LOC_LT), m.working_jets(LOC_LL)), (2, 1));
        live_spent_crit(&b, &mut m, LOC_LT, 1);
        live_spent_crit(&b, &mut m, LOC_LT, 2);
        assert_eq!((m.effective_jump_mp(), m.working_jets(LOC_LT)), (4, 0));
        destroy_location(&mut m, LOC_LT);
        assert_eq!(m.effective_jump_mp(), 4);
        destroy_location(&mut m, LOC_LL);
        assert_eq!(m.effective_jump_mp(), 3);
    }

    #[test]
    fn jets_under_water_and_in_a_flooded_leg() {
        let m = jumper(true, "6");
        let mut b = Board::new_flat(8, 8);
        b.get_mut(m.pos).water = 1;
        assert_eq!(crate::movement::launch_mp(&m, b.get(m.pos)), 4);
        let mut wet = m;
        live_flood_hull(&mut wet, LOC_LL);
        assert_eq!(wet.effective_jump_mp(), 5);
        assert_eq!(crate::movement::launch_mp(&wet, b.get(m.pos)), 4);
    }

    #[test]
    fn every_played_design_has_its_jets() {
        for (file, m) in played() {
            let jets: u8 = (0..8).map(|l| m.working_jets(l)).sum();
            assert_eq!(jets, m.base_jump, "{file}");
        }
        assert!(read(&[], &[(LOC_LT, "ImprovedPrototypeJumpJet", 2)]).is_err());
    }
}

// Core pp.70, 74, 182-183, 192, 200, 249, 252. The cases e5-row-* and lbx-* of v6, critical-lb-10-x-*, and tc-*-lb-10-x-*.
mod lbx {
    use super::*;
    use WeaponType::*;

    const GUN: &str = "ISLBXAC10";
    const SLUGS: &str = "IS LB 10-X AC Ammo";
    const CLUSTER: &str = "IS LB 10-X Cluster Ammo";

    fn armed(guns: usize, bins: &[&'static str]) -> Mech {
        let mut put = vec![(LOC_RT, GUN, 6 * guns)];
        put.extend(bins.iter().map(|b| (LOC_LT, *b, 1)));
        read(&[], &put).unwrap()
    }

    /// The gun of unit 0 with the declared load.
    fn loaded(ms: &[Mech], cluster: bool) -> Vec<Mech> {
        let mut ms = ms.to_vec();
        assert!(ms[0].set_load(0, usize::from(cluster)));
        ms
    }

    fn tn(b: &Board, ms: &[Mech], cluster: bool) -> i32 {
        weapon_to_hit_full(b, &loaded(ms, cluster), 0, 1, 0, 0, false).unwrap().0
    }

    #[test]
    fn rows() {
        // (cluster round, rating, heat, minimum and ranges, slots, shots per ton)
        for (w, size, heat, range, slots, shots) in [
            (LB2X, 2, 1, [4, 9, 18, 27], 4, 45), (LB5X, 5, 1, [3, 7, 14, 21], 5, 20), (LB10X, 10, 2, [0, 6, 12, 18], 6, 10),
            (LB20X, 20, 6, [0, 4, 8, 12], 11, 5), (ClanLB2X, 2, 1, [4, 10, 20, 30], 3, 45), (ClanLB5X, 5, 1, [3, 8, 15, 24], 4, 20),
            (ClanLB10X, 10, 2, [0, 6, 12, 18], 5, 10), (ClanLB20X, 20, 6, [0, 4, 8, 12], 9, 5),
        ] {
            let &[slug, cluster] = w.loads() else { panic!() };
            assert_eq!((cluster, slug.loads()), (w, w.loads()));
            for (t, damage, rack, group, to_hit) in [(w, 1, size, 1, -1), (slug, size, 0, 0, 0)] {
                let s = t.spec();
                assert_eq!((s.heat, [s.min_range, s.short_range, s.med_range, s.long_range]), (heat, range), "{t:?}");
                assert_eq!((s.crit_slots, s.ammo_per_ton, s.uses_ammo, s.max_shots), (slots, shots, true, 1), "{t:?}");
                assert_eq!((s.damage, s.cluster_rack, s.cluster_group, s.to_hit_mod, s.cluster_mod), (damage, rack, group, to_hit, 0), "{t:?}");
                assert_eq!(t.ammo_explosion_dmg_per_shot(), u32::from(size), "{t:?}");
                assert!(t.is_autocannon() && t.uses_targeting_computer() == (rack == 0) && s.is_clan == (w as u8 >= 48), "{t:?}");
            }
        }
    }

    #[test]
    fn target_numbers() {
        for (computer, slug, cluster) in [(false, 4, 3), (true, 3, 3)] {
            let mut a = armed(1, &[SLUGS, CLUSTER]);
            a.has_targeting_computer = computer;
            let (b, ms) = duel(a, plain(), 5);
            assert_eq!((tn(&b, &ms, false), tn(&b, &ms, true)), (slug, cluster));
        }
        // An aimed slug, but no aimed cluster round.
        let (b, mut ms) = duel(armed(1, &[SLUGS, CLUSTER]), plain(), 5);
        ms[1].shutdown = true;
        for cluster in [false, true] {
            let ms = loaded(&ms, cluster);
            let aim = declared_aim(&b, &ms[0], &ms[1], 0, LOC_LT as u8, 1, 0, false, false);
            assert_eq!(aim != AimedShot::None, !cluster);
        }
    }

    // One hit of 10, or the cluster table's number of one-point hits, each with a location of its own.
    #[test]
    fn both_loads_are_resolved() {
        let (mut b, ms) = duel(armed(1, &[SLUGS, CLUSTER]), plain(), 5);
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 1);
        for cluster in [false, true] {
            let ms = loaded(&ms, cluster);
            let need = tn(&b, &ms, cluster);
            let mut spread = 0;
            for seed in 0..200 {
                let mut dice = Rng::new(seed);
                let (hit, roll) = (i32::from(dice.roll_2d6()) >= need, i32::from(dice.roll_2d6()));
                let mut after = ms.clone();
                after[1].armor = [60; 11];
                resolve_weapon_phase(&mut b, &mut after, &[d], &mut Rng::new(seed));
                let want = if !hit { 0 } else if cluster { u32::from(cluster_hits(10, roll)) } else { 10 };
                assert_eq!(after[0].total_damage_dealt, want, "cluster {cluster} seed {seed}");
                let places = after[1].armor.iter().filter(|&&a| a < 60).count();
                assert!(cluster || places == usize::from(hit));
                spread = spread.max(places);
                assert_eq!(after[0].weapon_heat_this_turn, 2);
                // The round came from the bin of the load; the next shot is a slug again.
                assert_eq!((after[0].ammo_for(LB10XSlug), after[0].ammo_for(LB10X)), if cluster { (10, 9) } else { (9, 10) });
                assert_eq!(after[0].weapons[0].wtype, LB10XSlug);
            }
            assert!(spread > if cluster { 4 } else { 0 });
        }
    }

    // What a gun holds between two phases: slugs while there are any.
    #[test]
    fn the_load_a_bot_fires() {
        let empty = |m: &mut Mech, t: WeaponType, left: u16| {
            m.ammo.iter_mut().filter(|b| b.wtype == t).for_each(|b| b.shots = left);
            m.settle_loads();
        };
        let types = |m: &Mech| m.weapons[..m.num_weapons as usize].iter().map(|w| w.wtype).collect::<Vec<_>>();
        let both = armed(2, &[SLUGS, CLUSTER]);
        assert_eq!(types(&both), [LB10XSlug; 2]);
        for (slugs, clusters, want) in [(1, 9, [LB10XSlug, LB10X]), (0, 9, [LB10X; 2]), (9, 0, [LB10XSlug; 2]), (0, 0, [LB10XSlug; 2])] {
            let mut m = both;
            empty(&mut m, LB10XSlug, slugs);
            empty(&mut m, LB10X, clusters);
            assert_eq!(types(&m), want, "{slugs} {clusters}");
            assert_eq!((0..2).all(|w| m.weapon_ready(w)), slugs + clusters > 0);
            // What it plans is legal.
            let (b, ms) = duel(m, plain(), 5);
            let d = crate::bot::choose_weapon_declaration(&b, &ms, 0);
            assert_eq!(d.weapon_mask, if slugs + clusters > 0 { 3 } else { 0 });
            assert_eq!(crate::phase_history::check_volley(&ms[0], &d, &[]), Ok(()));
        }
        assert_eq!(types(&armed(1, &[CLUSTER])), [LB10X]);
        assert_eq!(types(&armed(1, &[SLUGS])), [LB10XSlug]);
        // A bin lost with its torso: the gun goes on with the other load after the phase.
        let mut ms = [read(&[], &[(LOC_RT, GUN, 6), (LOC_LT, SLUGS, 1), (LOC_LL, CLUSTER, 1)]).unwrap()];
        destroy_location(&mut ms[0], LOC_LT);
        remove_disarmed_immobile(&mut ms);
        assert_eq!((ms[0].weapons[0].wtype, ms[0].weapon_ready(0)), (LB10X, true));
    }

    /// Slug's target number `need`; 5 hexes apart, so without range modifiers.
    fn choosing(guns: usize, bins: &[&'static str], need: u8) -> (Board, Vec<Mech>) {
        let mut a = armed(guns, bins);
        a.gunnery = need;
        duel(a, plain(), 5)
    }

    /// The guns that fire cluster rounds in the volley of each planner: Pretender's, then Queen's.
    fn clusters(b: &Board, ms: &[Mech]) -> [u32; 2] {
        [crate::bot::choose_weapon_declaration(b, ms, 0), crate::queen_bot::choose_queen_weapon_declaration_with_focus(b, ms, 0, Some(1))]
            .map(|d| {
                assert!(d.other_load.only(!d.weapon_mask).is_none());
                assert_eq!(crate::phase_history::check_volley(&ms[0], &d, &[]), Ok(()));
                let mut after = ms.to_vec();
                let kept = crate::loads::commit(&mut after, d);
                assert!(kept.other_load.is_none());
                (0..2).filter(|&w| kept.weapon_mask >> w & 1 == 1 && after[0].weapons[w].wtype == LB10X).fold(0, |m, w| m | 1 << w)
            })
    }

    #[test]
    fn a_hard_shot_is_fired_with_cluster_rounds() {
        for (need, want) in [(4, 0), (6, 0), (10, 1), (11, 1), (12, 1)] {
            let (b, ms) = choosing(1, &[SLUGS, CLUSTER], need);
            assert_eq!(clusters(&b, &ms), [want; 2], "target number {need}");
        }
        // A slug cannot hit at 13, the cluster round needs 12; too little is expected of it to spend the round.
        let (b, ms) = choosing(1, &[SLUGS, CLUSTER], 13);
        assert_eq!(tn(&b, &ms, true), 12);
        assert_eq!(clusters(&b, &ms), [0; 2]);
        // The computer helps the slug alone, so the cluster round is no easier to hit with.
        let (b, mut ms) = choosing(1, &[SLUGS, CLUSTER], 11);
        ms[0].has_targeting_computer = true;
        assert_eq!(clusters(&b, &ms), [0; 2]);
    }

    #[test]
    fn a_target_with_open_locations_is_shot_with_cluster_rounds() {
        let (b, mut ms) = choosing(1, &[SLUGS, CLUSTER], 6);
        assert_eq!(clusters(&b, &ms), [0; 2]);
        for loc in [LOC_LT, LOC_RT, LOC_CT, LOC_LA, LOC_RA] {
            ms[1].armor[loc] = 0;
        }
        assert_eq!(clusters(&b, &ms), [1; 2]);
        // The same armour gone from the back does not matter in front.
        let (b, mut ms) = choosing(1, &[SLUGS, CLUSTER], 6);
        for loc in [ARMOR_CTR, ARMOR_LTR, ARMOR_RTR] {
            ms[1].armor[loc] = 0;
        }
        assert_eq!(clusters(&b, &ms), [0; 2]);
    }

    #[test]
    fn the_rounds_that_are_left_bind_the_choice() {
        let left = |need, slugs, cluster| {
            let (b, mut ms) = choosing(2, &[SLUGS, CLUSTER], need);
            for bin in ms[0].ammo.iter_mut() {
                bin.shots = match bin.wtype { LB10XSlug => slugs, LB10X => cluster, _ => bin.shots };
            }
            ms[0].settle_loads();
            clusters(&b, &ms)
        };
        assert_eq!(left(11, 9, 9), [3; 2]);
        assert_eq!(left(11, 9, 1), [1; 2]);
        assert_eq!(left(11, 9, 0), [0; 2]);
        assert_eq!(left(4, 1, 9), [2; 2]); // one slug: the second gun already holds cluster rounds
        assert_eq!(left(4, 0, 9), [3; 2]);
        assert_eq!(left(11, 1, 9), [3; 2]);
    }

    // Volleys until the target is destroyed, with an LB-X autocannon and two medium lasers, by the choice of the load. A
    // MechWarrior who is knocked out may wake. DUEL_SET picks other targets.
    #[test]
    #[ignore]
    fn print_volleys_to_a_kill() {
        use crate::loads::{Choice, FLAT};
        let set: usize = std::env::var("DUEL_SET").map_or(0, |v| v.parse().unwrap());
        let targets: Vec<Mech> = played().into_iter().map(|x| x.1).filter(|m| m.tonnage >= 40).skip(set).step_by(29).collect();
        println!("{} targets, set {set}", targets.len());
        let always = Choice::Flat(1e6); // stands for cluster rounds always
        let rules = [("slugs", Choice::Slugs), ("cluster", always), ("flat", FLAT), ("counted", crate::loads::COUNTED)];
        for computer in [false, true] { for (size, slots) in [(5, 5), (10, 6), (20, 11)] { for need in if computer { 6..=8 } else { 4..=10 } {
            let names = [format!("ISLBXAC{size}"), format!("IS LB {size}-X AC Ammo"), format!("IS LB {size}-X Cluster Ammo")];
            let mut rows: Vec<Vec<f64>> = vec![vec![]; rules.len()];
            for (rule, row) in rules.iter().zip(rows.iter_mut()) {
                crate::loads::set_choice(rule.1);
                for (k, t) in targets.iter().enumerate() { for seed in 0..60u64 {
                    let mut a = read(&[], &[(LOC_RT, &names[0], slots), (LOC_LT, &names[1], 1), (LOC_LT, &names[2], 1), (LOC_RA, "Medium Laser", 1), (LOC_LA, "Medium Laser", 1)]).unwrap();
                    a.gunnery = need + u8::from(computer);
                    a.has_targeting_computer = computer;
                    let (mut b, mut ms) = duel(a, *t, 3);
                    ms[1].facing = [3, 3, 2, 4][seed as usize % 4];
                    let arc = crate::los::combat_arc(&b, &ms[0], &ms[1]);
                    let w = (0..3).find(|&w| ms[0].weapons[w].wtype.loads().len() > 1).unwrap();
                    let mut dice = Rng::new(seed * 1000 + k as u64);
                    let mut n = 0;
                    while ms[1].alive && n < 200 {
                        for bin in ms[0].ammo.iter_mut() { bin.shots = 9; }
                        let mut d = WeaponDeclaration::hold(0);
                        (d.target_idx, d.weapon_mask) = (1, 7);
                        d.other_load = if rule.0 == "cluster" { crate::loads::Reload { one: 1 << w, two: 0 } } else {
                            let o = crate::loads::other_loads(&ms[0], &ms[1], arc);
                            crate::loads::better_load(&ms[0], &o, w, |a| weapon_to_hit(&b, a, &ms[1], w, 0, false).map(|(tn, c)| (tn, c, false))).2
                        };
                        resolve_weapon_phase(&mut b, &mut ms, &[d], &mut dice);
                        end_attack_phase(&mut ms);
                        for m in ms.iter_mut() { (m.heat, m.weapon_heat_this_turn) = (0, 0); }
                        resolve_end_phase(&b, &mut ms, &mut dice);
                        begin_round(&mut ms);
                        (ms[1].prone, ms[1].shutdown, ms[1].heat) = (false, false, 0);
                        n += 1;
                    }
                    row.push(f64::from(n));
                } }
            }
            let line: Vec<String> = rules.iter().zip(&rows).map(|(rule, row)| {
                let n = row.len() as f64;
                let d: Vec<f64> = row.iter().zip(&rows[2]).map(|(x, y)| x - y).collect();
                let g = d.iter().sum::<f64>() / n;
                format!("{} {:.2} ({g:+.2} se {:.2})", rule.0, row.iter().sum::<f64>() / n, d.iter().map(|x| (x - g).powi(2)).sum::<f64>().sqrt() / n)
            }).collect();
            println!("KILL{} LB {size}-X {need} | {}", if computer { " computer" } else { "" }, line.join(" | "));
        } } }
    }

    // An LB-X autocannon alone, equally likely to hit with both loads: how many volleys each needs. Their ratio, over that of
    // their expected damage, is the worth of a point of cluster damage in points of a slug's.
    #[test]
    #[ignore]
    fn print_worth_of_a_pellet() {
        let targets: Vec<Mech> = played().into_iter().map(|x| x.1).filter(|m| m.tonnage >= 40).skip(14).step_by(29).collect();
        for (size, slug, cluster) in [(5, LB5XSlug, LB5X), (10, LB10XSlug, LB10X), (20, LB20XSlug, LB20X)] {
            let mut sums = [0.0f64; 2];
            for (load, sum) in sums.iter_mut().enumerate() {
                for (k, t) in targets.iter().enumerate() { for seed in 0..60u64 {
                    let mut a = plain();
                    let kind = [slug, cluster][load];
                    a.add_weapon(kind, LOC_RT, false).unwrap();
                    a.add_ammo(kind, LOC_LL, 1);
                    a.gunnery = 4 + load as u8;
                    let (mut b, mut ms) = duel(a, *t, 3);
                    let mut d = WeaponDeclaration::hold(0);
                    (d.target_idx, d.weapon_mask) = (1, 1);
                    let mut dice = Rng::new(seed * 1000 + k as u64);
                    let mut n = 0;
                    while ms[1].alive && n < 400 {
                        ms[0].ammo[0].shots = 9;
                        resolve_weapon_phase(&mut b, &mut ms, &[d], &mut dice);
                        end_attack_phase(&mut ms);
                        for m in ms.iter_mut() { (m.heat, m.weapon_heat_this_turn) = (0, 0); }
                        resolve_end_phase(&b, &mut ms, &mut dice);
                        begin_round(&mut ms);
                        (ms[1].prone, ms[1].shutdown, ms[1].heat) = (false, false, 0);
                        n += 1;
                    }
                    *sum += f64::from(n);
                } }
            }
            let damage = f64::from(cluster.expected_damage_on_hit()) / f64::from(size);
            println!("PELLET LB {size}-X: slug {:.2} volleys, cluster {:.2}; a point of cluster damage is worth {:.2}",
                sums[0] / (60 * targets.len()) as f64, sums[1] / (60 * targets.len()) as f64, sums[0] / sums[1] / damage);
        }
    }

    // At a target number where an intact target gets a slug.
    #[test]
    fn what_the_target_has_left_counts() {
        let (b, ms) = choosing(1, &[SLUGS, CLUSTER], 6);
        let with = |f: &dyn Fn(&mut Mech)| { let mut ms = ms.clone(); f(&mut ms[1]); clusters(&b, &ms) };
        assert_eq!(with(&|_| ()), [0; 2]);
        // The next injury kills its MechWarrior, but not in a cockpit in the torso.
        assert_eq!(with(&|m| m.pilot_hits = 5), [1; 2]);
        assert_eq!(with(&|m| { m.pilot_hits = 5; m.cockpit = COCKPIT_TORSO; }), [0; 2]);
        // Open where engine and gyro are, and open at an arm that holds nothing.
        assert_eq!(with(&|m| m.armor[LOC_CT] = 0), [1; 2]);
        assert_eq!(with(&|m| m.armor[LOC_LA] = 0), [0; 2]);
    }

    #[test]
    fn the_second_critical_hit_destroys_it() {
        let b = Board::new_flat(8, 8);
        let mut m = armed(1, &[SLUGS, CLUSTER]);
        live_spent_crit(&b, &mut m, LOC_RT, 0);
        assert!(m.weapon_ready(0));
        assert!(m.set_load(0, 1));
        live_spent_crit(&b, &mut m, LOC_RT, 1);
        assert!(!m.weapon_ready(0));
    }

    #[test]
    fn bins() {
        let m = armed(1, &[SLUGS, CLUSTER, CLUSTER]);
        let got: Vec<_> = m.ammo[..3].iter().map(|b| (b.wtype, b.munition, b.shots)).collect();
        assert_eq!(got, [(LB10XSlug, Munition::Standard, 10), (LB10X, Munition::Cluster, 10), (LB10X, Munition::Cluster, 10)]);
        assert!(!plain().set_load(0, 1));
        // The player loaded the only bin with cluster rounds.
        let mut m = armed(1, &[SLUGS]);
        assert!(m.set_rounds(0, 1));
        m.settle_loads();
        assert_eq!((m.weapons[0].wtype, m.ammo[0].wtype, m.ammo[0].munition), (LB10X, LB10X, Munition::Cluster));
        assert!(m.weapon_ready(0));
    }
}

/// Core pp.45, 180, 204: MASC and the supercharger.
mod boosters {
    use super::*;
    use crate::boosters::{self, BOTH, MASC, SUPERCHARGER};
    use crate::move_window::MoveWindow;

    /// Walking MP 5 in the middle of a flat board, with an enemy far off.
    fn pair(put: &[(usize, &str, usize)]) -> [Mech; 2] {
        let (mut m, mut e) = (read(&[], put).unwrap(), plain());
        (m.pos, e.id, e.team, e.pos) = (Coord::new(20, 20), 11, 1, Coord::new(39, 0));
        [m, e]
    }
    const WITH_MASC: &[(usize, &str, usize)] = &[(LOC_LT, "ISMASC", 3)];
    const WITH_SUPERCHARGER: &[(usize, &str, usize)] = &[(LOC_CT, "Supercharger", 1)];
    const WITH_BOTH: &[(usize, &str, usize)] = &[(LOC_LT, "ISMASC", 3), (LOC_CT, "Supercharger", 1)];

    fn menu(b: &Board, ms: &[Mech]) -> Vec<MoveCandidate> {
        let mut out = vec![];
        crate::movement::with_scratch(|sc| crate::movement::enumerate_moves(b, ms, 0, sc, &mut out));
        out
    }
    /// Farthest hex and most MP of the menu's moves with `boost`.
    fn reach(v: &[MoveCandidate], boost: u8) -> (i32, u8) {
        let of = || v.iter().filter(|c| c.boost == boost);
        (of().map(|c| c.dest.distance(Coord::new(20, 20))).max().unwrap_or(0), of().map(|c| c.mp_spent).max().unwrap_or(0))
    }
    /// A straight run north with `boost`.
    fn ahead(v: &[MoveCandidate], hexes: u8, boost: u8) -> MoveCandidate {
        *v.iter().find(|c| c.boost == boost && c.hexes_moved == hexes && c.mp_spent == hexes && !c.end_prone).unwrap()
    }
    /// A generator whose first 2d6 rolls fulfil `want`.
    fn dice(want: impl Fn(&mut Rng) -> bool) -> Rng {
        (0..2_000_000).map(Rng::new).find(|r| want(&mut r.clone())).unwrap()
    }

    #[test]
    fn the_menu_goes_as_far_as_the_devices_allow() {
        let b = Board::new_flat(41, 41);
        let v = menu(&b, &pair(&[]));
        assert!(v.iter().all(|c| c.boost == 0) && reach(&v, 0) == (8, 8));
        for (put, boost) in [(WITH_MASC, MASC), (WITH_SUPERCHARGER, SUPERCHARGER)] {
            let w = menu(&b, &pair(put));
            assert_eq!((reach(&w, 0), reach(&w, boost), reach(&w, BOTH)), ((8, 8), (10, 10), (0, 0)));
            // The moves without the device are those of the unit without it.
            assert_eq!(w.iter().filter(|c| c.boost == 0).copied().collect::<Vec<_>>(), v);
        }
        // Core p.45: 2.5 x 5, rounded up.
        let w = menu(&b, &pair(WITH_BOTH));
        assert_eq!([MASC, SUPERCHARGER, BOTH].map(|x| reach(&w, x)), [(10, 10), (10, 10), (13, 13)]);
        // Either device, or both against a failure, for the same run.
        let ten = |x| w.iter().filter(|c| c.boost == x && c.mp_spent <= 10).count();
        assert!(ten(MASC) > 0 && ten(MASC) == ten(SUPERCHARGER) && ten(BOTH) >= ten(MASC));
        for c in w.iter().filter(|c| c.boost != 0) {
            assert!(c.mode == MoveMode::Run && c.heat == 2 && !c.run_path.has_backward());
            assert_eq!(w.iter().filter(|x| *x == c).count(), 1);
        }
    }

    #[test]
    fn a_boosted_run_is_offered_only_where_it_gains() {
        let b = Board::new_flat(41, 41);
        let v = menu(&b, &pair(WITH_MASC));
        // A hex more may count: a charge enters one.
        let rank = |c: &MoveCandidate| crate::move_paths::rank(c.mode, c.hexes_moved);
        for c in v.iter().filter(|c| c.boost != 0 && !c.end_prone) {
            assert!(!v.iter().any(|x| x.boost == 0 && !x.end_prone && x.mode != MoveMode::Jump && x.dest == c.dest && x.facing == c.facing
                && rank(x) >= rank(c)), "{c:?}");
        }
        // It ends prone after all its MP but one, and the plain run's last MP may be spent so with the device only.
        assert!(v.iter().any(|c| c.boost == MASC && c.end_prone && c.mp_spent == 10));
        // A prone unit may declare it for more attempts to stand.
        let mut ms = pair(WITH_MASC);
        ms[0].prone = true;
        assert!(menu(&b, &ms).iter().any(|c| c.boost == MASC && c.attempt_stand && c.mp_spent == 2));
        // With damage it is twice the Walking MP that is left, and nothing with one leg: 2 MP either way (p.90).
        (ms[0].prone, ms[0].leg_foot_hit[0]) = (false, true);
        assert_eq!(reach(&menu(&b, &ms), MASC), (8, 8));
        (ms[0].leg_foot_hit[0], ms[0].internal[LOC_LL], ms[0].prone) = (false, 0, true);
        assert_eq!(reach(&menu(&b, &ms), MASC), (0, 0));
    }

    #[test]
    fn charges_with_a_booster() {
        let mut b = Board::new_flat(41, 41);
        let mut ms = pair(WITH_MASC);
        (ms[1].pos, ms[1].moved_this_turn) = (Coord::new(20, 10), true);
        let hexes = |v: Vec<MoveCandidate>| v.iter().filter(|c| c.run_path.attack().is_some()).map(|c| (c.hexes_moved, c.boost)).max();
        assert_eq!(hexes(menu(&b, &ms)), Some((10, MASC)));
        let go = menu(&b, &ms).into_iter().find(|c| c.run_path.attack().is_some() && c.hexes_moved == 10).unwrap();
        for ok in [true, false] {
            let mut after = ms;
            apply_move(&mut b, &mut after, 0, go, &mut dice(|r| (r.roll_2d6() >= 3) == ok));
            assert_eq!((after[0].charge.is_some(), after[0].run_only, after[0].moved_this_turn), (ok, !ok, ok));
        }
        // After a failure the plain run may still end in a charge.
        ms[1].pos = Coord::new(20, 13);
        let go = menu(&b, &ms).into_iter().find(|c| c.boost == MASC).unwrap();
        let (mut order, mut r) = (vec![0], dice(|r| r.roll_2d6() < 3));
        apply_move(&mut b, &mut ms, 0, go, &mut r);
        let charge = menu(&b, &ms).into_iter().find(|c| c.run_path.attack().is_some()).unwrap();
        assert!(ms[0].run_only && crate::phase_history::apply_cd_move(&mut b, &mut ms, &mut order, 0, charge, &mut r).unwrap().is_some() && order.is_empty());
    }

    // Core p.180: a turn without use takes one off the count.
    #[test]
    fn the_target_rises_and_falls() {
        let mut m = pair(WITH_BOTH)[0];
        let mut seen = vec![];
        for used in [true, true, true, true, true, true, false, false, true, false, false, false] {
            seen.push(m.boosters[0].target());
            m.boosters[0].used = used;
            boosters::next_turn(&mut m);
        }
        assert_eq!(seen, [3, 5, 7, 10, 11, 11, 11, 11, 11, 11, 11, 10]);
        assert_eq!((m.boosters[1].target(), m.boosters[0].used), (3, false));
        assert!((m.boosters[1].failure_chance() - 1.0 / 36.0).abs() < 1e-6);
        // In a game: the count goes on from one round to the next.
        let mut b = Board::new_flat(41, 41);
        let mut ms = pair(WITH_MASC);
        for n in 1..=3 {
            let c = ahead(&menu(&b, &ms), 9, MASC);
            apply_move(&mut b, &mut ms, 0, c, &mut dice(|r| r.roll_2d6() == 12));
            assert_eq!((ms[0].hexes_moved, ms[0].move_mode, ms[0].movement_heat, ms[0].used_minimum_movement), (9, MoveMode::Run, 2, false));
            resolve_end_phase(&b, &mut ms, &mut Rng::new(n));
            begin_round(&mut ms);
            assert_eq!(ms[0].boosters[0].level, n as u8);
            ms[0].pos = Coord::new(20, 20);
            ms[0].moved_this_turn = false;
        }
    }

    // The unit has not moved, keeps its turn and runs with what it has left; the damage comes at the end of the movement.
    #[test]
    fn a_failure_costs_the_bonus_and_comes_due_at_the_end() {
        let mut b = Board::new_flat(41, 41);
        // MASC fails with two critical hits, the supercharger works: 10 MP are left.
        let mut ms = pair(WITH_BOTH);
        let c = ahead(&menu(&b, &ms), 13, BOTH);
        let mut r = dice(|r| r.roll_2d6() < 3 && r.roll_2d6() >= 3 && r.roll_2d6() == 10);
        apply_move(&mut b, &mut ms, 0, c, &mut r);
        assert_eq!((ms[0].pos, ms[0].run_only, ms[0].mid_move(), ms[0].moved_this_turn), (Coord::new(20, 20), true, true, false));
        assert!(ms[0].crit_hit.iter().flatten().all(|h| !h));
        let v = menu(&b, &ms);
        assert!(v.iter().all(|c| c.boost == 0 && c.mode == MoveMode::Run));
        assert_eq!(reach(&v, 0), (10, 10));
        let c = ahead(&v, 10, 0);
        apply_move(&mut b, &mut ms, 0, c, &mut r);
        assert_eq!((ms[0].pos.distance(Coord::new(20, 20)), ms[0].hexes_moved, ms[0].mid_move(), ms[0].used_minimum_movement), (10, 10, false, false));
        let hits = |l: usize| ms[0].crit_hit[l].iter().filter(|&&h| h).count();
        assert_eq!((hits(LOC_LL) + hits(LOC_RL), hits(LOC_LL) * hits(LOC_RL)), (2, 0));
        assert!(ms[0].boosters[0].works && ms[0].boosters[0].used && !ms[0].boosters[0].owed);

        // The supercharger fails with two hits: it is gone at once, the engine is hit at the end, from the top slot down.
        let mut ms = pair(WITH_BOTH);
        let c = ahead(&menu(&b, &ms), 10, SUPERCHARGER);
        let mut r = dice(|r| r.roll_2d6() < 3 && r.roll_2d6() == 10);
        apply_move(&mut b, &mut ms, 0, c, &mut r);
        assert!(!ms[0].boosters[1].works && ms[0].crit_hit[LOC_CT].iter().filter(|&&h| h).count() == 1 && ms[0].engine_hits == 0);
        let v = menu(&b, &ms);
        // MASC was not declared and cannot be added now.
        assert_eq!((reach(&v, 0), v.iter().all(|c| c.boost == 0)), ((8, 8), true));
        let stay = v.into_iter().find(|c| c.mp_spent == 0).unwrap();
        apply_move(&mut b, &mut ms, 0, stay, &mut r);
        assert_eq!((ms[0].move_mode, ms[0].movement_heat, ms[0].engine_hits, ms[0].alive), (MoveMode::Run, 2, 2, true));
        assert_eq!(ms[0].crit_hit[LOC_CT][..3], [true, true, false]);

        // Both fail: the plain Running MP. A third engine hit destroys the unit.
        let mut ms = pair(WITH_BOTH);
        ms[0].engine_hits = 1;
        ms[0].crit_hit[LOC_CT][0] = true;
        let c = ahead(&menu(&b, &ms), 13, BOTH);
        let mut r = dice(|r| r.roll_2d6() < 3 && r.roll_2d6() < 3 && r.roll_2d6() < 8 && r.roll_2d6() == 11);
        apply_move(&mut b, &mut ms, 0, c, &mut r);
        let v = menu(&b, &ms);
        assert_eq!(reach(&v, 0), (8, 8));
        apply_move(&mut b, &mut ms, 0, ahead(&v, 8, 0), &mut r);
        assert!(!ms[0].alive);
    }

    #[test]
    fn how_often_what_fails() {
        let mut b = Board::new_flat(41, 41);
        let start = pair(WITH_BOTH);
        let c = ahead(&menu(&b, &start), 13, BOTH);
        let (mut masc, mut supercharger, mut both, mut leg) = (0, 0, 0, [0; 4]);
        const N: u64 = 40_000;
        for n in 0..N {
            let mut ms = start;
            (ms[0].boosters[0].level, ms[0].boosters[1].level) = (2, 1);
            let mut r = Rng::new(n);
            apply_move(&mut b, &mut ms, 0, c, &mut r);
            let f = ms[0].boosters.map(|x| x.failed);
            assert_eq!(ms[0].run_only, f[0] || f[1]);
            masc += u32::from(f[0]);
            supercharger += u32::from(f[1]);
            both += u32::from(f[0] && f[1]);
            assert!(!ms[0].pending_con_roll);
            if f == [true, false] {
                let stay = MoveCandidate { mode: MoveMode::Run, boost: 0, dest: ms[0].pos, hexes_moved: 0, mp_spent: 0, run_path: Default::default(), ..c };
                apply_move(&mut b, &mut ms, 0, stay, &mut r);
                assert!(!ms[0].pending_con_roll, "a fall from the hits settles the MechWarrior's roll at once");
                // A fall after the hits damages the legs too, so only the slots of a unit that stands are counted.
                if !ms[0].prone { leg[[LOC_LL, LOC_RL].map(|l| ms[0].crit_hit[l].iter().filter(|&&h| h).count()).iter().sum::<usize>().min(3)] += 1; }
            }
        }
        let near = |n: u32, p: f64| (f64::from(n) / N as f64 - p).abs() < 0.01;
        // 7+ and 5+.
        assert!(near(masc, 15.0 / 36.0) && near(supercharger, 6.0 / 36.0) && near(both, 90.0 / 1296.0), "{masc} {supercharger} {both}");
        assert!(leg[0] > leg[1] && leg[1] > leg[2] && leg[2] > leg[3] && leg[3] > 0, "{leg:?}");
    }

    // Core p.204: a device hit while it is in use stops, and the MP are counted again.
    #[test]
    fn a_fall_in_a_boosted_run() {
        let b = Board::new_flat(41, 41);
        let mut ms = pair(WITH_BOTH);
        let m = &mut ms[0];
        (m.prone, m.move_mode, m.moved_this_turn, m.hexes_moved) = (true, MoveMode::Run, true, 6);
        m.mwin = Some(MoveWindow { paid: 8, backward: false, entered: 0 });
        m.boosters.iter_mut().for_each(|x| x.used = true);
        let most = |ms: &[Mech]| menu(&b, ms).iter().map(|c| c.mp_spent).max().unwrap();
        assert_eq!(most(&ms), 13);
        let slot = ms[0].crits[LOC_LT].iter().position(|&c| c == CritSlot::MASC).unwrap();
        live_spent_crit(&b, &mut ms[0], LOC_LT, slot);
        assert_eq!((ms[0].boosters.map(|x| x.works), most(&ms)), ([false, true], 10));
        let slot = ms[0].crits[LOC_CT].iter().position(|&c| c == CritSlot::Supercharger).unwrap();
        live_spent_crit(&b, &mut ms[0], LOC_CT, slot);
        assert_eq!((ms[0].boosters.map(|x| x.works), most(&ms)), ([false; 2], 8));
        // One that was not used does not take its place.
        let mut ms = pair(WITH_BOTH);
        (ms[0].prone, ms[0].move_mode, ms[0].moved_this_turn) = (true, MoveMode::Run, true);
        ms[0].mwin = Some(MoveWindow { paid: 6, backward: false, entered: 0 });
        ms[0].boosters[0].used = true;
        assert_eq!(most(&ms), 10);
        ms[0].boosters[0].works = false;
        assert_eq!(most(&ms), 8);
        assert!(read(&[], &[(LOC_LT, "SuperchargerPrototype", 2)]).is_err());
        for name in ["ISMASC (ARMORED)", "CLMASC (ARMORED)"] {
            let mut m = read(&[], &[(LOC_LT, name, 2)]).unwrap();
            assert!(m.boosters[0].works && crate::gear6::absorbs(&mut m, LOC_LT, 0));
            assert_eq!(m.x6().slot_armored[LOC_LT], 2, "{name}");
        }
    }

    // A search can ask for one outcome; it takes no dice, and only the next activation.
    #[test]
    fn an_outcome_can_be_chosen() {
        let mut b = Board::new_flat(41, 41);
        let start = pair(WITH_BOTH);
        let all = boosters::outcomes(&start[0], BOTH);
        assert_eq!(all.iter().map(|x| x.0).collect::<Vec<_>>(), [0, SUPERCHARGER, MASC, BOTH]);
        assert!((all.iter().map(|x| x.1).sum::<f64>() - 1.0).abs() < 1e-9 && (all[3].1 - 1.0 / 1296.0).abs() < 1e-6);
        assert_eq!(boosters::outcomes(&start[0], 0), [(0, 1.0)]);
        let c = ahead(&menu(&b, &start), 13, BOTH);
        for (failed, _) in all {
            let (mut ms, mut r) = (start, Rng::new(5));
            boosters::decide_next(Some(failed));
            apply_move(&mut b, &mut ms, 0, c, &mut r);
            assert_eq!(ms[0].boosters.map(|x| x.failed), [failed & MASC != 0, failed & SUPERCHARGER != 0]);
            assert_eq!((ms[0].run_only, r.next_u64() == Rng::new(5).next_u64()), (failed != 0, true));
        }
    }

    // What raises and lowers the price of a failure.
    #[test]
    fn the_cost_of_a_failure() {
        let m = pair(WITH_BOTH)[0];
        let worth = crate::displace::remaining_points(&m);
        let costs = [0, 1].map(|k| boosters::failure_cost(&m, k));
        println!("COST worth {worth} {costs:?}");
        // One leg has four slots: a single hit lands on an actuator always and calls for a roll three times in four.
        let mut poor = m;
        poor.piloting = 7;
        assert!(boosters::failure_cost(&poor, 0) > costs[0]);
        let mut lying = m;
        lying.prone = true;
        assert!(boosters::failure_cost(&lying, 0) < costs[0]);
        let mut hurt = m;
        hurt.engine_hits = 2;
        assert!(boosters::failure_cost(&hurt, 1) > costs[1] + worth / 8.0);
        for l in [LOC_LL, LOC_RL] { hurt.crit_hit[l] = [true; 12]; }
        assert_eq!(boosters::failure_cost(&hurt, 0), 0.0);
    }

    #[test]
    fn a_boosted_score_is_an_expectation() {
        let b = Board::new_flat(41, 41);
        let ms = pair(WITH_BOTH);
        let mut m = ms[0];
        let v = menu(&b, &ms);
        let id = |boost, mp| v.iter().position(|c| c.boost == boost && c.mp_spent == mp && !c.end_prone).unwrap();
        let ids = [id(0, 8), id(MASC, 10), id(SUPERCHARGER, 10), id(BOTH, 10), id(BOTH, 13)];
        let weigh = |m: &Mech, point: f64| {
            let mut x: Vec<(f64, usize)> = [10.0, 20.0, 20.0, 20.0, 30.0].into_iter().zip(ids).collect();
            boosters::weigh(m, &v, &mut x, None, point, |x| x);
            x.into_iter().map(|x| x.0).collect::<Vec<_>>()
        };
        (m.boosters[0].level, m.boosters[1].level) = (2, 1);
        let (p, q) = (15.0 / 36.0, 6.0 / 36.0);
        let want = [10.0, 20.0 - 10.0 * p, 20.0 - 10.0 * q, 20.0 - 10.0 * p * q,
            30.0 * (1.0 - p) * (1.0 - q) + 20.0 * (p + q - 2.0 * p * q) + 10.0 * p * q];
        assert!(weigh(&m, 0.0).iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "{:?} {want:?}", weigh(&m, 0.0));
        let costs = [0, 1].map(|k| f64::from(boosters::failure_cost(&m, k)));
        assert!(costs[0] > 1.0 && costs[1] > costs[0] && costs[1] < f64::from(crate::displace::remaining_points(&m)), "{costs:?}");
        let paid = weigh(&m, 1.0);
        assert!((paid[1] - (want[1] - p * costs[0])).abs() < 1e-4 && paid[0] == 10.0);
        // The same gain is worth a first try, not a fourth.
        m.boosters[0].level = 0;
        assert!(weigh(&m, 1.0)[1] > 10.0);
        m.boosters[0].level = 3;
        assert!(weigh(&m, 1.0)[1] < 10.0);
    }
}

// Core pp.44-45, 204. A booster failed as the run was declared: the unit goes on with a run, and only once.
#[test]
fn after_a_failed_booster_the_move_is_a_run() {
    let mut b = Board::new_flat(17, 17);
    let mut m = read(&[("jump mp", "5")], &[(LOC_LT, "ISMASC", 3), (LOC_LT, "Jump Jet", 3), (LOC_RT, "Jump Jet", 2)]).unwrap();
    let mut e = plain();
    (m.pos, e.id, e.team, e.pos) = (Coord::new(8, 8), 11, 1, Coord::new(8, 2));
    let menu = |ms: &[Mech]| {
        let mut out = vec![];
        crate::movement::with_scratch(|sc| crate::movement::enumerate_moves(&b, ms, 0, sc, &mut out));
        out
    };
    for prone in [false, true] {
        m.prone = prone;
        let free = menu(&[m, e]);
        assert!(prone || free.iter().any(|c| c.mode == MoveMode::Jump) && free.iter().any(|c| c.run_path.has_backward()));
        m.run_only = true;
        let held = menu(&[m, e]);
        m.run_only = false;
        assert!(held.iter().all(|c| c.mode == MoveMode::Run && c.heat == 2 && !c.run_path.has_backward() && c.mp_spent <= 8));
        assert!(held.iter().any(|c| c.mp_spent == 0 && c.dest == m.pos), "it may stand still");
        assert!(held.iter().any(|c| c.dest.distance(m.pos) == if prone { 6 } else { 7 }));
        // Also where a walk goes backward: turn about, 6 hexes, less the 2 MP for standing up.
        for n in 1..if prone { 6 } else { 5 } {
            assert!(held.iter().any(|c| c.dest == Coord::new(8, 8 + n) && c.facing == 3 && !c.end_prone), "{n}");
        }
        // Every hex and facing that a walk forward or a run reaches is still there.
        let ends = |v: &[MoveCandidate]| v.iter().filter(|c| c.boost == 0 && c.mode != MoveMode::Jump && !c.run_path.has_backward())
            .map(|c| (c.dest.x, c.dest.y, c.facing, c.end_prone)).collect::<std::collections::BTreeSet<_>>();
        assert!(ends(&held).is_superset(&ends(&free)));
    }
    (m.prone, m.run_only) = (false, true);
    let mut ms = [m, e];
    let stay = menu(&ms).into_iter().find(|c| c.mp_spent == 0).unwrap();
    crate::combat::apply_move(&mut b, &mut ms, 0, stay, &mut Rng::new(1));
    assert_eq!((ms[0].move_mode, ms[0].movement_heat, ms[0].hexes_moved, ms[0].run_only), (MoveMode::Run, 2, 0, false));
}

// MegaMek's start zones for units that walk on, and the entry MP of Core p.224: the off-map hex has the entry hex's depth.
#[test]
fn walk_on_zones_and_entry_cost() {
    use crate::map_entry::{at_origin_beside, edge_hexes, entry_cost, menu, park};
    let mut b = Board::new_flat(16, 17);
    let n = |zone| edge_hexes(&b, zone).len();
    assert_eq!([n(0), n(1), n(2), n(3)], [16, 17, 16, 17]);
    // Half of each side, the corner hex once; the middle column and row belong to one corner or none.
    assert_eq!([n(4), n(5), n(6), n(7), n(8)], [15, 14, 14, 15, 62]);
    assert!(edge_hexes(&b, 10).iter().all(|c| c.y == 1) && edge_hexes(&b, 38).len() == 2 * 10 + 2 * 9);
    b.get_mut(Coord::new(4, 0)).water = 1;
    let (mut m, mut friend) = (read(&[("jump mp", "3")], &[(LOC_LT, "Jump Jet", 3)]).unwrap(), plain());
    (friend.id, friend.pos) = (11, Coord::new(8, 0));
    assert_eq!([entry_cost(&b, &m, Coord::new(4, 0)), entry_cost(&b, &m, Coord::new(5, 0))], [Some(2), Some(1)]);
    let mut ms = [m, friend];
    park(&b, &mut ms, &[0], 0);
    m = ms[0];
    assert!(m.walk_on == 1 && m.pos.y == 0 && m.facing == 3);
    let mut out = vec![];
    crate::movement::with_scratch(|sc| menu(&b, &ms, 0, sc, &mut out));
    // Only Core passage may use the occupied origin. Neither path may stop there.
    assert!(out.iter().any(|c| c.mode == MoveMode::Jump) && out.iter().all(|c| {
        let (u, e) = at_origin_beside(&b, &m, c, &ms).unwrap();
        u.walk_on == 0 && e.y == 0 && (crate::rows::enabled() || e != friend.pos) && c.dest != friend.pos
    }));
}

// Core pp.49, 224; Core patch 0264: a 'Mech with too few MP for a hex of its edge may still enter it, as a run, and does no more.
#[test]
fn minimum_movement_onto_the_map() {
    use crate::map_entry::{at_origin_beside, entry_cost, menu};
    let mut b = Board::new_flat(16, 17);
    for x in 0..16 { b.get_mut(Coord::new(x, 0)).woods = 2; }
    b.get_mut(Coord::new(3, 0)).pit = true;
    b.get_mut(Coord::new(4, 0)).woods = 0;
    (b.get_mut(Coord::new(5, 0)).woods, b.get_mut(Coord::new(5, 0)).water) = (0, 2);
    let mut m = plain();
    (m.walk_on, m.pos) = (1, Coord::new(8, 0));
    m.internal[LOC_LL] = 0; // Walking 1, Running 2
    m.armor[LOC_LL] = 0;
    let mut friend = plain();
    (friend.id, friend.pos) = (11, Coord::new(7, 0));
    let list = |m: Mech| {
        let mut out = vec![];
        crate::movement::with_scratch(|sc| menu(&b, &[m, friend], 0, sc, &mut out));
        out
    };
    assert_eq!((m.effective_walk_mp(), m.effective_run_mp(), entry_cost(&b, &m, Coord::new(8, 0))), (1, 2, Some(3)));
    let out = list(m);
    let at = |x: i16| out.iter().filter(|c| c.dest == Coord::new(x, 0)).collect::<Vec<_>>();
    for x in [0, 5, 8, 15] {
        let all = at(x);
        assert_eq!(all.len(), 6, "one for each facing, {x}");
        for c in all {
            assert_eq!((c.mode, c.hexes_moved, c.mp_spent, c.heat), (MoveMode::Run, 1, 3, 2));
            assert_eq!(at_origin_beside(&b, &m, c, &[friend]).map(|(u, e)| (u.facing, e)), Some((c.facing, c.dest)));
        }
    }
    assert!(at(3).is_empty() && at(7).is_empty(), "an ultra sublevel; the friend's hex");
    assert!(at(4).iter().all(|c| c.mp_spent <= 2), "within the MP: an ordinary move");
    // It is played as a run that ends in the entry hex: the lost leg asks for its roll (p.90), and the unit may not charge.
    let mv = *at(8).into_iter().find(|c| c.facing == 2).unwrap();
    let mut fell = 0;
    for seed in 0..200 {
        let mut ms = [m, friend];
        crate::combat::apply_move(&mut b.clone(), &mut ms, 0, mv, &mut Rng::new(seed));
        let u = &ms[0];
        assert_eq!((u.pos, u.walk_on, u.move_mode, u.movement_heat, u.hexes_moved, u.mid_move()), (Coord::new(8, 0), 0, MoveMode::Run, 2, 1, false));
        assert!(u.used_minimum_movement);
        fell += i32::from(u.prone);
    }
    assert!((60..200).contains(&fell), "{fell}");
    // Without MP there is no such move: the unit cannot walk on and is destroyed (p.224).
    m.heat = 5;
    assert_eq!(m.effective_walk_mp(), 0);
    let out = list(m);
    assert!(out.len() == 1 && out[0].mode == MoveMode::Stationary);
}

// Core pp.98, 224; ruling of 23 Dec 2026: a 'Mech whose gyro was destroyed before the game cannot walk on. Its turn to enter ends it.
#[test]
fn a_mek_without_a_gyro_does_not_walk_on() {
    let mut b = Board::new_flat(16, 17);
    let mut m = read(&[("jump mp", "3")], &[(LOC_LT, "Jump Jet", 3)]).unwrap();
    (m.walk_on, m.pos) = (1, Coord::new(8, 0));
    let mut foe = plain();
    (foe.id, foe.team, foe.pos) = (11, 1, Coord::new(8, 16));
    let list = |m: Mech| {
        let mut out = vec![];
        crate::movement::with_scratch(|sc| crate::map_entry::menu(&b, &[m, foe], 0, sc, &mut out));
        out
    };
    assert!([MoveMode::Walk, MoveMode::Run, MoveMode::Jump].iter().all(|&mode| list(m).iter().any(|c| c.mode == mode)));
    m.gyro_hits = 2;
    assert!(m.has_destroyed_gyro());
    let out = list(m);
    assert!(out.len() == 1 && out[0].mode == MoveMode::Stationary, "{} moves", out.len());
    let mut ms = [m, foe];
    crate::combat::apply_move(&mut b, &mut ms, 0, out[0], &mut Rng::new(1));
    assert!(!ms[0].alive && ms[1].alive);
}

// Core pp.63-65, 69, 123: a hex is an immobile target, -4. What the shooter did counts once, as its own movement: a jump is +3, not
// +3 and +1 for a target that jumped, and one that is stuck gets no -2 of a stuck target. MegaMek gives the same numbers.
#[test]
fn a_shot_at_a_hex_takes_nothing_of_the_shooter_for_the_target() {
    let b = Board::new_flat(16, 17);
    let mut m = read(&[], &[(LOC_LT, "Flamer", 1)]).unwrap();
    (m.pos, m.facing, m.gunnery) = (Coord::new(8, 8), 0, 4);
    let w = (0..m.num_weapons as usize).find(|&w| m.weapons[w].wtype == WeaponType::Flamer).unwrap();
    let tn = |change: fn(&mut Mech)| {
        let mut m = m;
        change(&mut m);
        crate::fire_smoke::hex_to_hit(&b, &m, w, Coord::new(8, 7), 0, false)
    };
    assert_eq!(tn(|_| {}), Some(0));
    assert_eq!(tn(|m| (m.move_mode, m.hexes_moved) = (MoveMode::Walk, 6)), Some(1));
    assert_eq!(tn(|m| (m.move_mode, m.hexes_moved) = (MoveMode::Run, 6)), Some(2));
    assert_eq!(tn(|m| (m.move_mode, m.hexes_moved) = (MoveMode::Jump, 0)), Some(3));
    assert_eq!(tn(|m| (m.move_mode, m.hexes_moved) = (MoveMode::Jump, 6)), Some(3));
    assert_eq!(tn(|m| m.stuck = true), Some(0), "stuck");
    assert_eq!(tn(|m| (m.stealth_active, m.narc_attached) = (true, true)), Some(0));
}
