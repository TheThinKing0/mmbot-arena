//! A second reader for the rows of `equipment_rows.rs`: each against the Core tables (pp.248-252) as transcribed in tables.md, and
//! the modifiers against the rule text in rules.md. The rows of release 0.1.3 are checked in main's own files; here only their new
//! columns are. CORE_DOCS names the folder of both documents, by default docs/core-rulebook of the repository.
use bot_sim::mech::{HeatDice, WeaponClass, WeaponType, WeaponType::*};
use std::collections::BTreeMap;

const IS: char = 'I';
const CLAN: char = 'C';

fn doc(name: &str) -> String {
    let root = std::env::var("CORE_DOCS").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../../../docs/core-rulebook").into());
    std::fs::read_to_string(format!("{root}/{name}")).unwrap_or_else(|e| panic!("{root}/{name}: {e}")).replace("\r\n", "\n")
}

/// The weapons that release 0.1.3 does not play, and the rotary autocannons, whose rate goes to six.
fn new_rows() -> impl Iterator<Item = WeaponType> {
    // This is the 0.1.4 Core table. Later, non-Core profiles have their own Java comparisons.
    WeaponType::all().filter(|&w| (ProtoAC2 as u8..=APDSAmmo as u8).contains(&(w as u8)) || matches!(w, RAC2 | RAC5 | ThumperCannon | SniperCannon | LongTomCannon))
}

/// (tech base, item) -> the row's cells.
fn table() -> BTreeMap<(char, String), Vec<String>> {
    let t = doc("tables.md");
    let part = &t[t.find("<a id=\"p248\"></a>").unwrap()..t.find("<a id=\"p253\"></a>").unwrap()];
    let (mut tech, mut group, mut out) = (IS, String::new(), BTreeMap::new());
    for line in part.lines() {
        if line.starts_with("### ") {
            tech = if line.contains("CLAN") { CLAN } else { IS };
        }
        if !line.starts_with("| ") || line.starts_with("| Item") {
            continue;
        }
        let c: Vec<String> = line.trim_matches('|').split('|').map(|x| x.trim().replace("&#42;", "*")).collect();
        let bold = c[0].starts_with("**");
        let name = c[0].trim_matches('*').to_string();
        if bold && c[9].is_empty() {
            continue;
        }
        let name = match name.strip_prefix("&emsp;") {
            Some(ammo) => format!("{group} {ammo}"),
            None => { group = name.clone(); name }
        };
        assert_eq!(c.len(), 12, "{line}");
        assert!(out.insert((tech, name.clone()), c).is_none(), "{name} twice");
    }
    out
}

/// Where each weapon type stands in the book.
fn item(w: WeaponType) -> Vec<(char, String)> {
    let v = format!("{w:?}");
    let n = v.trim_start_matches(|c: char| !c.is_ascii_digit());
    let i = |s: &str| vec![(IS, s.to_string())];
    let c = |s: &str| vec![(CLAN, s.to_string())];
    let both = |s: &str| vec![(IS, s.to_string()), (CLAN, s.to_string())];
    match w {
        ThumperCannon => i("Artillery Cannon, Thumper"),
        SniperCannon => i("Artillery Cannon, Sniper"),
        LongTomCannon => i("Artillery Cannon, Long Tom"),
        MGArray => i("Machine Gun"),
        LightMGArray => both("Light Machine Gun"),
        HeavyMGArray => both("Heavy Machine Gun"),
        RAC2 | RAC5 => i(&format!("Rotary AC/{n}")),
        ProtoAC2 | ProtoAC4 | ProtoAC8 => c(&format!("ProtoMech AC/{n}")),
        ClanRAC2 | ClanRAC5 => c(&format!("Rotary AC/{n}")),
        Magshot => i("Magshot Gauss Rifle"),
        SilverBulletGauss => i("Silver Bullet Gauss"),
        LightRifle => i("Light Rifle (Cannon)"),
        MediumRifle => i("Medium Rifle (Cannon)"),
        HeavyRifle => i("Heavy Rifle (Cannon)"),
        BombastLaser => i("Bombast Laser"),
        ERFlamer => both("ER Flamer"),
        HeavyFlamer => both("Heavy Flamer"),
        LightPlasmaRifle => i("Light Plasma Rifle"),
        HeavyPlasmaRifle => i("Heavy Plasma Rifle"),
        ClanChemicalSmallLaser => c("Chemical Laser, Small"),
        ClanChemicalMediumLaser => c("Chemical Laser, Medium"),
        ClanChemicalLargeLaser => c("Chemical Laser, Large"),
        Thunderbolt5 | Thunderbolt10 | Thunderbolt15 | Thunderbolt20 => i(&format!("Thunderbolt {n}")),
        RocketLauncher10 | RocketLauncher15 | RocketLauncher20 => i(&format!("Rocket Launcher {n}")),
        INarcBeacon => i("iNarc Missile Beacon"),
        MPod => i("M-Pod"),
        APDSAmmo => i("Advanced Point Defense System (APDS)"),
        _ => panic!("{w:?} is not one of the new rows"),
    }
}

fn number(s: &str) -> Option<i32> {
    let d: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    d.parse().ok()
}

struct Damage { each: i32, rack: i32, group: i32, shots: i32 }

fn damage(s: &str) -> Damage {
    let mut d = Damage { each: 0, rack: 0, group: 0, shots: 1 };
    let s = s.replace('*', "");
    if let Some((by, _)) = s.split_once("; C1") {
        (d.each, d.rack, d.group) = (1, number(by).unwrap(), 1); // M-pod: 15/10/5 are cluster sizes
    } else if let Some(c) = s.strip_prefix('C') {
        let (g, r) = c.split_once('/').unwrap();
        (d.each, d.group, d.rack) = (1, number(g).unwrap(), number(r).unwrap());
    } else if let Some((m, c)) = s.split_once("/Msl, C") {
        let (g, r) = c.split_once('/').unwrap();
        (d.each, d.group, d.rack) = (number(m).unwrap(), number(g).unwrap(), number(r).unwrap());
    } else if let Some((m, r)) = s.split_once("/Sht, R") {
        (d.each, d.shots) = (number(m).unwrap(), number(r).unwrap());
    } else {
        d.each = number(&s).unwrap_or(0);
    }
    d
}

#[test]
fn every_new_row_is_the_books() {
    let t = table();
    let mut checked = 0;
    for w in new_rows() {
        let s = w.spec();
        for key in item(w) {
            let row = t.get(&key).unwrap_or_else(|| panic!("{key:?}: no such row"));
            let array = matches!(w, LightMGArray | MGArray | HeavyMGArray);
            let mut bad = vec![];
            let mut eq = |what: &str, ours: i32, book: i32| if ours != book { bad.push(format!("{what} {ours}, book {book}")) };
            let types: Vec<&str> = row[1].split(", ").collect();
            let is = |x: &str| types.contains(&x);
            checked += 1;
            if w == APDSAmmo {
                // 2 points a shot (p.206), one slot
                eq("shots per ton", s.ammo_per_ton.into(), number(&row[10]).unwrap());
                eq("damage", s.damage.into(), 2);
                eq("slots", s.crit_slots.into(), 1);
                assert!(bad.is_empty() && s.uses_ammo, "{w:?}: {bad:?}");
                continue;
            }
            if w == BombastLaser {
                eq("heat", s.heat.into(), 6); // p.185, lowest level
                eq("damage", s.damage.into(), 8);
            } else {
                eq("heat", s.heat.into(), number(&row[2]).unwrap());
                let book = damage(&row[3]);
                eq("damage", s.damage.into(), book.each);
                eq("cluster size", s.cluster_rack.into(), book.rack);
                eq("group", s.cluster_group.into(), book.group);
                eq("shots", s.max_shots.into(), book.shots);
            }
            assert_eq!(s.damage_by_bracket, [s.damage; 3], "{w:?}");
            if w == MPod {
                assert_eq!((row[3].as_str(), s.cluster_by_bracket), ("15/10/5; C1", [15, 10, 5]));
            } else {
                assert_eq!(s.cluster_by_bracket, [s.cluster_rack; 3], "{w:?}");
            }
            eq("minimum", s.min_range, number(&row[4]).unwrap());
            let mut last = 0;
            for (what, ours, cell) in [("short", s.short_range, &row[5]), ("medium", s.med_range, &row[6]), ("long", s.long_range, &row[7])] {
                let (from, to) = cell.split_once('–').map_or((number(cell), number(cell)), |(a, b)| (number(a), number(b)));
                if let (Some(from), Some(to)) = (from, to) {
                    assert_eq!(from, last + 1, "{key:?}: the book's {what} range does not follow on");
                    last = to;
                }
                eq(what, ours, last);
            }
            eq("slots", s.crit_slots.into(), if array { 1 } else { number(&row[9]).unwrap() }); // array: p.253
            eq("shots per ton", s.ammo_per_ton.into(), number(&row[10]).unwrap_or(0));
            eq("needs ammunition", s.uses_ammo.into(), number(&row[10]).is_some().into());
            eq("one shot", s.one_shot.into(), (row[10] == "OS").into());
            eq("pulse", w.is_pulse().into(), is("P").into());
            eq("rapid fire", (s.max_shots > 1).into(), is("R").into());
            eq("cluster", (s.cluster_rack > 0).into(), is("C").into());
            eq("outside heat", (s.target_heat > 0 || s.heat_dice != HeatDice::None).into(), is("H").into());
            eq("explosive", s.explosive.into(), is("X").into());
            eq("energy", (s.class == WeaponClass::Energy).into(), (is("DE") || is("P")).into());
            eq("ballistic", (s.class == WeaponClass::Ballistic).into(), is("DB").into());
            eq("missile", (s.class == WeaponClass::Missile).into(), is("M").into());
            eq("Clan", s.is_clan.into(), (key.0 == CLAN && item(w).len() == 1).into());
            assert!(bad.is_empty(), "{w:?} against {key:?}: {}", bad.join("; "));
        }
    }
    assert_eq!(checked, 40, "36 types, four of them in both tech bases");
}

/// The text under a heading of rules.md, up to the next heading of the same or a higher level.
fn rule<'a>(rules: &'a str, heading: &str) -> &'a str {
    let at = rules.find(&format!("\n{heading}\n")).unwrap_or_else(|| panic!("{heading}")) + 1;
    let level = heading.chars().take_while(|c| *c == '#').count();
    let body = &rules[at + heading.len()..];
    let end = body.match_indices("\n#").map(|(i, _)| i)
        .find(|&i| body[i + 1..].chars().take_while(|c| *c == '#').count() <= level).unwrap_or(body.len());
    &body[..end]
}

#[test]
fn every_modifier_is_the_books() {
    let rules = doc("rules.md");
    let says = |heading: &str, text: &str| assert!(rule(&rules, heading).contains(text), "{heading}: {text}");
    says("#### SILVER BULLET GAUSS RIFLE", "–1 Target Number modifier");
    says("#### ROCKET LAUNCHER (RL)", "+1 Target Number modifier");
    says("#### M-POD", "–1 Target Number modifier");
    says("#### MACHINE GUN ARRAY (MGA)", "applying a +2 roll modifier");
    for w in new_rows() {
        let hit = match w { SilverBulletGauss | MPod => -1, RocketLauncher10 | RocketLauncher15 | RocketLauncher20 => 1, _ => 0 };
        let cluster = if matches!(w, LightMGArray | MGArray | HeavyMGArray) { 2 } else { 0 };
        assert_eq!((w.spec().to_hit_mod, w.spec().cluster_mod), (hit, cluster), "{w:?}");
    }

    for (heading, text, w, points, dice) in [
        ("### FLAMERS", "the same as the weapon’s Damage Value", Flamer, 2, HeatDice::None),
        ("### FLAMERS", "the same as the weapon’s Damage Value", ClanFlamer, 2, HeatDice::None),
        ("### FLAMERS", "the same as the weapon’s Damage Value", HeavyFlamer, 4, HeatDice::None),
        ("#### ER FLAMER", "only deals 1 heat point", ERFlamer, 1, HeatDice::None),
        ("#### PLASMA CANNON", "deals 2D6 heat points", ClanPlasmaCannon, 0, HeatDice::TwoD6),
        ("#### PLASMA RIFLE", "deals 1D6 heat points", PlasmaRifle, 0, HeatDice::D6),
        ("#### PLASMA RIFLE, HEAVY", "deals 2D6 heat points", HeavyPlasmaRifle, 0, HeatDice::TwoD6),
        ("#### PLASMA RIFLE, LIGHT", "deals 1D3 heat points", LightPlasmaRifle, 0, HeatDice::D3),
    ] {
        says(heading, text);
        assert_eq!((w.spec().target_heat, w.spec().heat_dice), (points, dice), "{w:?}");
        assert_eq!(w.rolls_heat(), dice != HeatDice::None, "{w:?}");
    }

    for (heading, launchers) in [
        ("#### ENHANCED LRM (NLRM) LAUNCHER", &[EnhancedLRM5, EnhancedLRM10, EnhancedLRM15, EnhancedLRM20][..]),
        ("#### EXTENDED LRM (ELRM) LAUNCHER", &[ExtendedLRM5, ExtendedLRM10, ExtendedLRM15, ExtendedLRM20]),
        ("#### LONG RANGE MISSILE (LRM) LAUNCHER", &[LRM5, LRM10, LRM15, LRM20, ClanLRM5, ClanLRM10, ClanLRM15, ClanLRM20]),
        ("#### MULTI-MISSILE LAUNCHER (MML)", &[MML3, MML5, MML7, MML9]),
        ("#### THUNDERBOLT MISSILE LAUNCHER", &[Thunderbolt5, Thunderbolt10, Thunderbolt15, Thunderbolt20]),
        ("#### STREAK LRM LAUNCHER", &[ClanStreakLRM5, ClanStreakLRM10, ClanStreakLRM15, ClanStreakLRM20]),
        ("#### SHORT RANGE MISSILE (SRM) LAUNCHER", &[SRM2, SRM4, SRM6, ClanSRM2, ClanSRM4, ClanSRM6]),
        ("#### MEDIUM RANGE MISSILE (MRM) LAUNCHER", &[MRM10, MRM20, MRM30, MRM40]),
        ("#### ROCKET LAUNCHER (RL)", &[RocketLauncher10, RocketLauncher15, RocketLauncher20]),
        ("#### ADVANCED TACTICAL MISSILE (ATM) LAUNCHER", &[ATM3, ATM6, ATM9, ATM12]),
    ] {
        let yes = rule(&rules, heading).contains("Indirect Fire: Yes");
        assert!(yes || rule(&rules, heading).contains("Indirect Fire: No"), "{heading}");
        for w in launchers {
            assert_eq!((w.spec().indirect, w.spec().is_lrm && !yes), (yes, false), "{w:?}");
        }
    }

    says("#### HEAVY FLAMER", "base damage of 5 times the number of shots");
    says("#### INARC MISSILE BEACON", "3 points of damage per pod");
    says("### PLASMA WEAPONS", "Ammunition: Non-explosive");
    for (w, per_shot) in [(HeavyFlamer, 5), (INarcBeacon, 3), (PlasmaRifle, 0), (LightPlasmaRifle, 0), (HeavyPlasmaRifle, 0),
        (ClanPlasmaCannon, 0), (SilverBulletGauss, 0), (Magshot, 0), (APDSAmmo, 2), (Thunderbolt20, 20), (HeavyRifle, 9),
        (ClanChemicalMediumLaser, 5), (ProtoAC4, 4), (ClanRAC5, 5)] {
        assert_eq!(w.ammo_explosion_dmg_per_shot(), per_shot, "{w:?}");
    }
}

#[test]
fn computer_and_autocannon_lists() {
    let rows = table();
    for w in new_rows() {
        let s = w.spec();
        let gun = matches!(s.class, WeaponClass::Energy | WeaponClass::Ballistic);
        let array = matches!(w, LightMGArray | MGArray | HeavyMGArray);
        // Core pp.200,248. Type F bars the computer even with standard shells.
        let flak = rows[&item(w)[0]][1].split(", ").any(|t| t == "F");
        assert_eq!(w.uses_targeting_computer(), gun && !flak && !array && !s.is_flamer && s.cluster_rack == 0, "{w:?}");
        let name = &item(w)[0].1;
        assert_eq!(w.is_autocannon(), name.contains("AC/"), "{w:?}");
    }
}
