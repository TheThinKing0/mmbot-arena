//! M1: loadouts and half loads (Core pp.37, 186-193; Q5, M-R4).
use bot_sim::equipment_switches::{EquipmentSwitches, MUNITIONS};
use bot_sim::mech::*;
use bot_sim::mtf;
use bot_sim::munition6::{self, shots, Side};
use bot_sim::unit_file::legal;
use Munition::*;

const ON: EquipmentSwitches = EquipmentSwitches::of(MUNITIONS);
const HEAD: &str = "chassis:Test\nmodel:T-1\nConfig:Biped\ntechbase:Inner Sphere\nmass:50\nengine:200 Fusion Engine\nstructure:IS Standard\n\
myomer:Standard\nheat sinks:10 Single\nwalk mp:4\njump mp:0\narmor:Standard(Inner Sphere)\nLA armor:5\nRA armor:5\nLT armor:5\n\
RT armor:5\nCT armor:5\nHD armor:9\nLL armor:5\nRL armor:5\nRTL armor:2\nRTR armor:2\nRTC armor:2\nweapons:0\n";

fn design(tech: &str, items: &[(usize, &[&str])]) -> String {
    let mut t = HEAD.replace("techbase:Inner Sphere", &format!("techbase:{tech}"));
    for (name, loc) in [("Left Arm", LOC_LA), ("Right Arm", LOC_RA), ("Left Torso", LOC_LT), ("Right Torso", LOC_RT),
        ("Center Torso", LOC_CT), ("Head", LOC_HD), ("Left Leg", LOC_LL), ("Right Leg", LOC_RL)] {
        t += &format!("\n{name}:\n");
        let fixed: &[&str] = match loc {
            LOC_LA | LOC_RA => &["Shoulder", "Upper Arm Actuator"],
            LOC_CT => &["Fusion Engine", "Fusion Engine", "Fusion Engine", "Gyro", "Gyro", "Gyro", "Gyro", "Fusion Engine",
                "Fusion Engine", "Fusion Engine"],
            LOC_HD => &["Life Support", "Sensors", "Cockpit", "-Empty-", "Sensors", "Life Support"],
            LOC_LL | LOC_RL => &["Hip", "Upper Leg Actuator", "Lower Leg Actuator", "Foot Actuator"],
            _ => &[],
        };
        for s in fixed.iter().chain(items.iter().filter(|i| i.0 == loc).flat_map(|i| i.1)) {
            t += &format!("{s}\n");
        }
    }
    t
}
fn load(text: &str, loadout: &str) -> Result<Mech, String> {
    munition6::parse(ON, text, loadout, 0, 0)
}
fn lbx() -> String {
    design("Inner Sphere", &[(LOC_RT, &["ISLBXAC10"; 6]), (LOC_LT, &["IS LB 10-X AC Ammo", "IS LB 10-X AC Ammo"])])
}

#[test]
fn rounds_after_half_load_and_multiplier() {
    let guns = [45, 20, 10, 5];
    for (munition, full, half) in [
        (ArmorPiercing, [36, 16, 8, 4], [17, 8, 4, 1]), (Caseless, [90, 40, 20, 10], [44, 20, 10, 4]),
        (Precision, [27, 12, 6, 3], [13, 6, 3, 1]), (Flak, guns, [22, 10, 5, 2]),
    ] {
        assert_eq!(guns.map(|n| shots(n, false, munition)), full);
        // M-R4
        assert_eq!(guns.map(|n| shots(n, true, munition)), half);
    }
    assert_eq!([shots(8, true, Standard), shots(15, true, Standard)], [4, 7]);
}

#[test]
fn legal_pairs() {
    use WeaponType::*;
    for (w, clan, torpedo, munition, want) in [
        (AC10, false, false, ArmorPiercing, true), (AC10, true, false, ArmorPiercing, false), (LightAC5, false, false, ArmorPiercing, true),
        (ProtoAC4, true, false, ArmorPiercing, true), (ProtoAC4, true, false, Precision, false), (ProtoAC4, true, false, Flak, true),
        (ProtoAC4, true, false, Caseless, false), (AC10, true, false, Flak, true), (RAC5, false, false, Caseless, true),
        (RAC5, false, false, ArmorPiercing, false), (ClanRAC5, true, false, Caseless, false), (UAC5, false, false, Precision, false),
        (LB10X, false, false, Cluster, true), (LB10X, false, false, Flak, false), (LB10XSlug, false, false, Precision, false),
        (ClanSRM6, true, false, Inferno, true), (ClanSRM6, true, false, Acid, false), (SRM6, false, false, Acid, true),
        (LRM15, false, false, Acid, false), (MML5SRM, false, false, Inferno, true), (MML5, false, false, Inferno, false),
        (StreakSRM6, false, false, Inferno, false), (LRM15, false, false, SemiGuided, true), (ClanLRM15, true, false, SemiGuided, false),
        (ExtendedLRM10, false, false, ArtemisIv, true), (ExtendedLRM10, false, false, SemiGuided, false),
        (EnhancedLRM10, false, false, SemiGuided, true), (Thunderbolt10, false, false, SemiGuided, true),
        (Thunderbolt10, false, false, NarcEquipped, true), (ExtendedLRM10, false, false, NarcEquipped, false),
        (ClanLRM15, true, false, ArtemisV, true), (LRM15, false, false, ArtemisV, false), (MRM20, false, false, Inferno, false),
        (LRM15, false, false, Thunder, true), (LRM5, false, true, ArtemisIv, true), (LRM5, false, true, SemiGuided, false),
    ] {
        assert_eq!(legal(w, clan, torpedo, munition), want, "{w:?} {munition:?}");
    }
}

#[test]
fn a_loadout_changes_the_named_bin_only() {
    let text = lbx();
    let plain = load(&text, "").unwrap();
    assert_eq!(format!("{plain:?}"), format!("{:?}", mtf::parse_mtf_str(&text, 0, 0).unwrap()));
    let m = load(&text, "LT.1=cluster/h").unwrap();
    assert_eq!((m.ammo[0].wtype, m.ammo[0].shots), (WeaponType::LB10XSlug, 10));
    assert_eq!((m.ammo[1].wtype, m.ammo[1].munition, m.ammo[1].shots, m.x6().half_bins), (WeaponType::LB10X, Cluster, 5, 2));
    assert_eq!(m.bv, plain.bv, "Q5c");
}

/// A bin that the design file has loaded with another count of rounds starts from the full load again.
#[test]
fn a_loadout_replaces_the_munition_of_the_file() {
    let text = design("Inner Sphere", &[(LOC_LT, &["IS Ammo AC/10 Caseless"])]);
    let m = bot_sim::unit_file::parse_admitting(&text, 0, 0, &[bot_sim::unit_file::Item::SpecialMunition]).unwrap();
    assert_eq!((m.ammo[0].munition, m.ammo[0].shots), (Caseless, 20));
    for (word, want) in [("standard", 10), ("caseless", 20), ("ap", 8), ("standard/h", 5)] {
        let mut m = m;
        munition6::apply(ON, &mut m, false, &format!("LT.0={word}")).unwrap();
        assert_eq!(m.ammo[0].shots, want, "{word}");
    }
}

#[test]
fn an_mml_bin_takes_either_missile() {
    let text = design("Inner Sphere", &[(LOC_RT, &["ISMML5"; 3]), (LOC_LT, &["IS Ammo MML-5 LRM"])]);
    let m = load(&text, "LT.0=srm").unwrap();
    assert_eq!((m.ammo[0].wtype, m.ammo[0].shots), (WeaponType::MML5SRM, 20));
    assert_eq!(m.weapons[0].wtype, WeaponType::MML5SRM, "the gun holds what there is");
    assert!(load(&text, "LT.0=standard").is_err(), "the word must name the missile");
}

#[test]
fn bad_loadouts_are_refused() {
    let text = lbx();
    for bad in ["LT.1", "LT.9=cluster", "XX.1=cluster", "RT.0=cluster", "LT.1=flak", "LT.1=cluster,LT.1=standard", "LT.1=tracer", "LT.x=cluster",
        "LT.1=precision", ","] {
        assert!(load(&text, bad).is_err(), "{bad}");
    }
}

#[test]
fn caseless_fills_every_bin_or_none() {
    let text = design("Inner Sphere", &[(LOC_RT, &["ISAC5"; 4]), (LOC_LT, &["IS Ammo AC/5", "IS Ammo AC/5"])]);
    assert!(load(&text, "LT.0=caseless").is_err());
    let m = load(&text, "LT.0=caseless,LT.1=caseless").unwrap();
    assert_eq!([m.ammo[0].shots, m.ammo[1].shots], [40, 40]);
}

#[test]
fn mixed_tech_uses_the_weapons_own_base() {
    let items: &[(usize, &[&str])] = &[(LOC_RT, &["CLSRM6"]), (LOC_LT, &["Clan Ammo SRM-6"]), (LOC_LA, &["ISAC5"; 4]), (LOC_RA, &["IS Ammo AC/5"])];
    let clan = design("Clan", items);
    let mixed = design("Mixed (Clan Chassis)", items);
    assert!(load(&mixed, "LT.0=acid").is_err());
    assert!(load(&mixed, "RA.2=ap").is_ok());
    assert!(load(&clan, "RA.2=ap").is_err());
}

#[test]
fn artemis_v_loadout_cannot_bypass_the_sheet() {
    let items: &[(usize, &[&str])] = &[(LOC_RT, &["CLLRM10"]), (LOC_LT, &["Clan Ammo LRM-10"])];
    for base in ["Inner Sphere", "Clan", "Mixed (IS Chassis)", "Mixed (Clan Chassis)"] {
        let text = design(base, items);
        assert!(load(&text, "").is_ok(), "{base}");
        assert_eq!(load(&text, "LT.0=artemis-v").is_ok(), base != "Inner Sphere", "{base}");
    }
}

#[test]
fn the_draw_is_legal_and_repeatable() {
    let text = lbx();
    let m = mtf::parse_mtf_str(&text, 0, 0).unwrap();
    let mut changed = 0;
    for seed in 0..400 {
        let l = munition6::draw(ON, &m, &text, Side::default(), seed);
        assert_eq!(l, munition6::draw(ON, &m, &text, Side::default(), seed));
        load(&text, &l).unwrap_or_else(|e| panic!("{l}: {e}"));
        assert!(!l.contains("LT.0"), "one bin of a pair stays");
        changed += u32::from(!l.is_empty());
        assert!(munition6::draw(EquipmentSwitches::NONE, &m, &text, Side::default(), seed).is_empty(), "nothing without the switch");
    }
    assert!((150..250).contains(&changed), "{changed}");
    let half = (0..1000).filter(|&s| munition6::scenario_draws(s)).count();
    assert!((430..570).contains(&half), "{half}");
    // Without a tagger no semi-guided, without its system no Artemis.
    let lrm = design("Inner Sphere", &[(LOC_RT, &["ISLRM10"; 2]), (LOC_LT, &["IS Ammo LRM-10", "IS Ammo LRM-10"])]);
    let m = mtf::parse_mtf_str(&lrm, 0, 0).unwrap();
    assert!((0..200).all(|s| munition6::draw(ON, &m, &lrm, Side::default(), s).is_empty()));
}

#[test]
fn start_file_entry() {
    assert_eq!(munition6::split_entry("meks/a b.mtf|LT.1=cluster"), ("meks/a b.mtf", "LT.1=cluster"));
    assert_eq!(munition6::split_entry("meks/a b.mtf"), ("meks/a b.mtf", ""));
}
