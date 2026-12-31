//! Parser for MegaMek `.mtf` files of biped BattleMechs and OmniMechs.

use std::fs;
use std::path::Path;

use crate::mech::{
    CritSlot, EngineType, Mech, MeleeWeapon, Munition, WeaponType, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT,
    LOC_HD, LOC_LA, LOC_LL, LOC_LT, LOC_RA, LOC_RL, LOC_RT,
};

#[derive(Debug, Clone)]
pub struct MtfParseError {
    pub message: String,
}

impl std::fmt::Display for MtfParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MTF parse error: {}", self.message)
    }
}

impl std::error::Error for MtfParseError {}

/// Strip slot annotations such as `(OMNIPOD)` or `(SPLIT)`. Returns `(cleaned_lowercase, is_rear_mounted)`.
pub(crate) fn clean_slot_token(raw: &str) -> (String, bool) {
    let mut s = raw.trim().to_string();
    let mut rear = false;
    if s.contains("(R)") || s.ends_with(" (R)") {
        rear = true;
        s = s.replace("(R)", "");
    }
    for tag in [
        "(OMNIPOD)",
        "(omnipod)",
        "(SPLIT)",
        "(split)",
        "(T)",
        "(C)",
        "(R)",
    ] {
        if s.contains(tag) {
            s = s.replace(tag, "");
        }
    }
    // Strip a trailing ammunition count such as ":24" or "(12)"
    if let Some(colon) = s.find(':') {
        s.truncate(colon);
    }
    (s.trim().to_lowercase(), rear)
}

/// Weapons whose names the loose matchers below would give another row, by their letters and digits without the prefix
/// of the tech base. The same names stand in their ammunition.
const EXACT: &[(&str, bool, WeaponType)] = {
    use WeaponType::*;
    &[
        ("lightautocannon2", false, LightAC2), ("lac2", false, LightAC2), ("lightautocannon5", false, LightAC5),
        ("lac5", false, LightAC5), ("binarylaserblazercannon", false, Blazer), ("blazer", false, Blazer),
        ("binarylasercannon", false, Blazer), ("smallreengineeredlaser", false, SmallReengineeredLaser),
        ("mediumreengineeredlaser", false, MediumReengineeredLaser), ("largereengineeredlaser", false, LargeReengineeredLaser),
        ("smallxpulselaser", false, SmallXPulseLaser), ("mediumxpulselaser", false, MediumXPulseLaser),
        ("largexpulselaser", false, LargeXPulseLaser), ("ersmallpulselaser", true, ClanERSmallPulseLaser),
        ("ermediumpulselaser", true, ClanERMediumPulseLaser), ("erlargepulselaser", true, ClanERLargePulseLaser),
        ("enhancedlrm5", false, EnhancedLRM5), ("enhancedlrm10", false, EnhancedLRM10),
        ("enhancedlrm15", false, EnhancedLRM15), ("enhancedlrm20", false, EnhancedLRM20),
        ("extendedlrm5", false, ExtendedLRM5), ("extendedlrm10", false, ExtendedLRM10),
        ("extendedlrm15", false, ExtendedLRM15), ("extendedlrm20", false, ExtendedLRM20),
        ("streaklrm5", true, ClanStreakLRM5), ("streaklrm10", true, ClanStreakLRM10),
        ("streaklrm15", true, ClanStreakLRM15), ("streaklrm20", true, ClanStreakLRM20),
        ("improvedheavysmalllaser", true, ClanImprovedHeavySmallLaser), ("improvedsmallheavylaser", true, ClanImprovedHeavySmallLaser),
        ("improvedheavymediumlaser", true, ClanImprovedHeavyMediumLaser), ("improvedmediumheavylaser", true, ClanImprovedHeavyMediumLaser),
        ("improvedheavylargelaser", true, ClanImprovedHeavyLargeLaser), ("improvedlargeheavylaser", true, ClanImprovedHeavyLargeLaser),
        ("hag20", true, HAG20), ("hag30", true, HAG30), ("hag40", true, HAG40), ("hyperassaultgaussrifle20", false, HAG20),
        ("hyperassaultgaussrifle30", false, HAG30), ("hyperassaultgaussrifle40", false, HAG40),
        ("lighttag", true, LightTAG),
        ("improvedheavygaussrifle", false, ImprovedHeavyGaussRifle), ("improvedheavygauss", false, ImprovedHeavyGaussRifle),
        ("smallvsplaser", false, SmallVSPLaser), ("mediumvsplaser", false, MediumVSPLaser), ("largevsplaser", false, LargeVSPLaser),
        ("plasmarifle", false, PlasmaRifle), ("plasmacannon", true, ClanPlasmaCannon),
        // Weapons with a choice of ammunition by their load; `Mech::settle_loads` changes it.
        ("atm3", true, ATM3), ("atm3er", true, ATM3ER), ("atm3he", true, ATM3HE),
        ("atm6", true, ATM6), ("atm6er", true, ATM6ER), ("atm6he", true, ATM6HE),
        ("atm9", true, ATM9), ("atm9er", true, ATM9ER), ("atm9he", true, ATM9HE),
        ("atm12", true, ATM12), ("atm12er", true, ATM12ER), ("atm12he", true, ATM12HE),
        ("mml3", false, MML3), ("mml3lrm", false, MML3), ("mml3srm", false, MML3SRM),
        ("mml5", false, MML5), ("mml5lrm", false, MML5), ("mml5srm", false, MML5SRM),
        ("mml7", false, MML7), ("mml7lrm", false, MML7), ("mml7srm", false, MML7SRM),
        ("mml9", false, MML9), ("mml9lrm", false, MML9), ("mml9srm", false, MML9SRM),
        ("lbxac2", false, LB2XSlug), ("lb2xac", false, LB2XSlug), ("lb2xcluster", false, LB2X),
        ("lbxac5", false, LB5XSlug), ("lb5xac", false, LB5XSlug), ("lb5xcluster", false, LB5X),
        ("lbxac10", false, LB10XSlug), ("lb10xac", false, LB10XSlug), ("lb10xcluster", false, LB10X),
        ("lbxac20", false, LB20XSlug), ("lb20xac", false, LB20XSlug), ("lb20xcluster", false, LB20X),
        ("lbxac2", true, ClanLB2XSlug), ("lb2xac", true, ClanLB2XSlug), ("lb2xcluster", true, ClanLB2X),
        ("lbxac5", true, ClanLB5XSlug), ("lb5xac", true, ClanLB5XSlug), ("lb5xcluster", true, ClanLB5X),
        ("lbxac10", true, ClanLB10XSlug), ("lb10xac", true, ClanLB10XSlug), ("lb10xcluster", true, ClanLB10X),
        ("lbxac20", true, ClanLB20XSlug), ("lb20xac", true, ClanLB20XSlug), ("lb20xcluster", true, ClanLB20X),
    ]
};

fn exact_weapon(tok: &str) -> Option<WeaponType> {
    let compact = tok.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().replace("ammo", "");
    let compact = compact.strip_suffix("artemiscapable").or(compact.strip_suffix("narccapable")).unwrap_or(&compact);
    let clan = compact.strip_prefix("clan").or_else(|| compact.strip_prefix("cl"));
    let name = clan.or_else(|| compact.strip_prefix("is")).unwrap_or(compact);
    // The Clan weapons here always carry their prefix.
    EXACT.iter().find(|e| e.0 == name && e.1 == clan.is_some()).map(|e| e.2)
}

/// Map a normalized slot token to a `WeaponType`.
fn match_weapon_token(tok: &str, default_clan: bool) -> Option<WeaponType> {
    use WeaponType::*;
    // Reject ammunition, fire control, pods and other equipment first
    if tok.contains("ammo")
        || tok.contains("pods")
        || tok.contains("artemis")
        || tok.contains("apollo")
        || tok.contains("capacitor")
        || tok.contains("case")
        || tok.contains("ams")
        || tok.contains("anti-missile")
        || tok.contains("antimissile")
    {
        return None;
    }

    if let Some(w) = exact_weapon(tok) {
        return Some(w);
    }
    let is_clan = tok.starts_with("cl")
        || tok.starts_with("clan ")
        || (!tok.starts_with("is") && !tok.starts_with("inner sphere") && default_clan);

    // Letters and digits only
    let compact: String = tok
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let stripped = compact
        .strip_prefix("clan")
        .or_else(|| compact.strip_prefix("cl"))
        .or_else(|| compact.strip_prefix("is"))
        .unwrap_or(&compact);

    if stripped == "tag" {
        return Some(TAG);
    }
    if stripped.contains("narc") {
        return Some(if is_clan { ClanNarcBeacon } else { NarcBeacon });
    }

    if stripped.contains("flamer") {
        return Some(if is_clan { ClanFlamer } else { Flamer });
    }
    if stripped.contains("ppc") {
        // Display name "Snub-Nose PPC", internal name "ISSNPPC".
        if stripped.contains("snub") || stripped.starts_with("snppc") {
            return Some(SnubNosePPC);
        }
        if stripped.contains("heavy") {
            return Some(HeavyPPC);
        }
        if stripped.contains("light") {
            return Some(LightPPC);
        }
        // "erppc", and "werppc" for the Clan ER PPC.
        if stripped.contains("erppc") {
            return Some(if is_clan { ClanERPPC } else { ERPPC });
        }
        return Some(PPC);
    }
    if stripped.contains("laser") {
        // Laser-named equipment that is no weapon, and lasers the simulator does not model.
        if stripped.contains("insulator")
            || stripped.contains("pulsemodule")
            || stripped.contains("heatsink")
            || stripped.contains("blazer")
            || stripped.contains("bombast")
            || stripped.contains("hyperlaser")
        {
            return None;
        }
        if stripped.contains("micro") {
            return Some(if stripped.contains("pulse") {
                ClanMicroPulseLaser
            } else {
                ClanERMicroLaser
            });
        }
        if stripped.contains("heavy") {
            if stripped.contains("large") {
                return Some(ClanHeavyLargeLaser);
            }
            if stripped.contains("medium") || stripped.contains("med") {
                return Some(ClanHeavyMediumLaser);
            }
            return Some(ClanHeavySmallLaser);
        }
        if stripped.contains("pulse") {
            if stripped.contains("large") {
                return Some(if is_clan { ClanLargePulseLaser } else { LargePulseLaser });
            }
            if stripped.contains("medium") || stripped.contains("med") {
                return Some(if is_clan { ClanMediumPulseLaser } else { MediumPulseLaser });
            }
            return Some(if is_clan { ClanSmallPulseLaser } else { SmallPulseLaser });
        }
        // "er" must follow the tech-base prefix: every "laser" contains "er".
        if stripped.starts_with("er") {
            if stripped.contains("large") {
                return Some(if is_clan { ClanERLargeLaser } else { ERLargeLaser });
            }
            if stripped.contains("medium") || stripped.contains("med") {
                return Some(if is_clan { ClanERMediumLaser } else { ERMediumLaser });
            }
            return Some(if is_clan { ClanERSmallLaser } else { ERSmallLaser });
        }
        // The Clans have no standard lasers; MegaMek reads "Medium Laser" on a Clan unit as the Inner Sphere weapon.
        if stripped.contains("large") {
            return Some(LargeLaser);
        }
        if stripped.contains("medium") || stripped.contains("med") {
            return Some(MediumLaser);
        }
        if stripped.contains("small") {
            return Some(SmallLaser);
        }
        return None;
    }

    if stripped.contains("gauss") {
        if stripped.contains("apgauss") || stripped.contains("antipersonnel") {
            return Some(ClanAPGauss);
        }
        if stripped.contains("heavy") {
            return Some(HeavyGaussRifle);
        }
        if stripped.contains("light") {
            return Some(LightGaussRifle);
        }
        return Some(if is_clan { ClanGaussRifle } else { GaussRifle });
    }
    if stripped == "mg" || stripped.contains("machinegun") || stripped == "lightmg" || stripped == "heavymg" || stripped == "lmg" || stripped == "hmg" {
        if stripped.contains("heavy") || stripped == "hmg" {
            return Some(HeavyMG);
        }
        if stripped.contains("light") || stripped == "lmg" {
            return Some(LightMG);
        }
        return Some(if is_clan { ClanMG } else { MachineGun });
    }
    if stripped.contains("rotary") || stripped.starts_with("rac") {
        if stripped.contains('5') {
            return Some(RAC5);
        }
        return Some(RAC2);
    }
    if stripped.contains("lb") && (stripped.contains("x") || stripped.contains("ac")) {
        if stripped.contains("20") {
            return Some(if is_clan { ClanLB20X } else { LB20X });
        }
        if stripped.contains("10") {
            return Some(if is_clan { ClanLB10X } else { LB10X });
        }
        if stripped.contains('5') {
            return Some(if is_clan { ClanLB5X } else { LB5X });
        }
        if stripped.contains('2') {
            return Some(if is_clan { ClanLB2X } else { LB2X });
        }
    }
    if stripped.contains("ultra") || stripped.starts_with("uac") {
        if stripped.contains("20") {
            return Some(if is_clan { ClanUAC20 } else { UAC20 });
        }
        if stripped.contains("10") {
            return Some(if is_clan { ClanUAC10 } else { UAC10 });
        }
        if stripped.contains('5') {
            return Some(if is_clan { ClanUAC5 } else { UAC5 });
        }
        if stripped.contains('2') {
            return Some(if is_clan { ClanUAC2 } else { UAC2 });
        }
    }
    if stripped.contains("autocannon") || stripped.starts_with("ac") || stripped.starts_with("lac") || stripped.contains("lightac") {
        if stripped.contains("20") {
            return Some(AC20);
        }
        if stripped.contains("10") {
            return Some(AC10);
        }
        if stripped.contains('5') {
            return Some(AC5);
        }
        if stripped.contains('2') {
            return Some(AC2);
        }
    }

    if stripped.contains("mrm") {
        if stripped.contains("40") { return Some(MRM40); }
        if stripped.contains("30") { return Some(MRM30); }
        if stripped.contains("20") { return Some(MRM20); }
        if stripped.contains("10") { return Some(MRM10); }
    }
    if stripped.contains("streak") && stripped.contains("srm") {
        if stripped.contains('6') { return Some(if is_clan { ClanStreakSRM6 } else { StreakSRM6 }); }
        if stripped.contains('4') { return Some(if is_clan { ClanStreakSRM4 } else { StreakSRM4 }); }
        if stripped.contains('2') { return Some(if is_clan { ClanStreakSRM2 } else { StreakSRM2 }); }
    }
    if stripped.contains("lrm") {
        if stripped.contains("20") { return Some(if is_clan { ClanLRM20 } else { LRM20 }); }
        if stripped.contains("15") { return Some(if is_clan { ClanLRM15 } else { LRM15 }); }
        if stripped.contains("10") { return Some(if is_clan { ClanLRM10 } else { LRM10 }); }
        if stripped.contains('5') { return Some(if is_clan { ClanLRM5 } else { LRM5 }); }
    }
    if stripped.contains("srm") {
        if stripped.contains('6') { return Some(if is_clan { ClanSRM6 } else { SRM6 }); }
        if stripped.contains('4') { return Some(if is_clan { ClanSRM4 } else { SRM4 }); }
        if stripped.contains('2') { return Some(if is_clan { ClanSRM2 } else { SRM2 }); }
    }

    None
}

/// Map a normalized ammunition token to `(WeaponType, half_ton)`.
fn match_ammo_token(tok: &str, default_clan: bool) -> Option<(WeaponType, bool)> {
    if !tok.contains("ammo") && !tok.contains("narc pods") && !tok.contains("narcpods") {
        return None;
    }
    if tok.contains("ams") {
        return None; // AMS ammunition is handled separately
    }
    // Ammunition of unmodelled weapons must not feed a modelled one.
    let compact: String = tok.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if compact.contains("silverbullet")
        || compact.contains("laser")
    {
        return None;
    }
    let half = tok.contains("half");
    if let Some(w) = exact_weapon(tok) {
        return Some((w, half));
    }
    let cleaned = tok
        .replace("ammo", "")
        .replace("cluster", "")
        .replace("artemis v-capable", "")
        .replace("artemis-capable", "")
        .replace("artemis", "")
        .replace("narc-capable", "")
        .replace("half", "")
        .replace("full", "")
        .replace("pods", "narc");
    let wtype = match_weapon_token(cleaned.trim(), default_clan)?;
    Some((wtype, half))
}

/// How the simulator treats a slot item or header choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotClass {
    /// The simulator plays its rules.
    Modelled,
    /// Tonnage and slots only.
    Inert,
    /// Not modelled: the design is refused; the text names the family.
    Unsupported(&'static str),
}

/// The weapon types the simulator models.
const MODELLED_WEAPONS: &[WeaponType] = {
    use WeaponType::*;
    &[
        SmallLaser, MediumLaser, LargeLaser, ERSmallLaser, ERMediumLaser, ERLargeLaser, SmallPulseLaser,
        MediumPulseLaser, LargePulseLaser, ClanERSmallLaser, ClanERMediumLaser, ClanERLargeLaser, ClanERMicroLaser,
        ClanSmallPulseLaser, ClanMediumPulseLaser, ClanLargePulseLaser, ClanMicroPulseLaser, ClanHeavySmallLaser,
        ClanHeavyMediumLaser, ClanHeavyLargeLaser, PPC, ERPPC, ClanERPPC, HeavyPPC, LightPPC, Flamer, ClanFlamer,
        MachineGun, ClanMG, AC2, AC5, AC10, AC20, UAC2, UAC5, UAC10, UAC20, ClanUAC2, ClanUAC5, ClanUAC10, ClanUAC20,
        GaussRifle, ClanGaussRifle, LightGaussRifle, HeavyGaussRifle, ClanAPGauss, LRM5, LRM10, LRM15, LRM20,
        ClanLRM5, ClanLRM10, ClanLRM15, ClanLRM20, SRM2, SRM4, SRM6, ClanSRM2, ClanSRM4, ClanSRM6, StreakSRM2,
        StreakSRM4, StreakSRM6, ClanStreakSRM2, ClanStreakSRM4, ClanStreakSRM6, MRM10, MRM20, MRM30, MRM40, TAG, LightMG,
        HeavyMG, SnubNosePPC, LightAC2, LightAC5, Blazer, SmallReengineeredLaser, MediumReengineeredLaser,
        LargeReengineeredLaser, SmallXPulseLaser, MediumXPulseLaser, LargeXPulseLaser, ClanERSmallPulseLaser,
        ClanERMediumPulseLaser, ClanERLargePulseLaser, EnhancedLRM5, EnhancedLRM10, EnhancedLRM15,
        EnhancedLRM20, ExtendedLRM5, ExtendedLRM10, ExtendedLRM15, ExtendedLRM20, ClanStreakLRM5,
        ClanStreakLRM10, ClanStreakLRM15, ClanStreakLRM20, LB2X, LB5X, LB10X, LB20X, ClanLB2X, ClanLB5X, ClanLB10X,
        ClanLB20X, LB2XSlug, LB5XSlug, LB10XSlug, LB20XSlug, ClanLB2XSlug, ClanLB5XSlug,
        ClanLB10XSlug, ClanLB20XSlug, ClanImprovedHeavySmallLaser, ClanImprovedHeavyMediumLaser,
        ClanImprovedHeavyLargeLaser, HAG20, HAG30, HAG40, LightTAG, ImprovedHeavyGaussRifle, SmallVSPLaser,
        MediumVSPLaser, LargeVSPLaser, ATM3, ATM6, ATM9, ATM12, ATM3ER, ATM6ER, ATM9ER, ATM12ER, ATM3HE, ATM6HE,
        ATM9HE, ATM12HE, MML3, MML5, MML7, MML9, MML3SRM, MML5SRM, MML7SRM, MML9SRM, PlasmaRifle,
        ClanPlasmaCannon,
    ]
};

/// The weapon for a physical weapon attack that an item is; claws change punches instead.
fn physical_weapon(tok: &str) -> Option<MeleeWeapon> {
    Some(match tok {
        "hatchet" => MeleeWeapon::Hatchet,
        "sword" => MeleeWeapon::Sword,
        "mace" => MeleeWeapon::Mace,
        "retractable blade" => MeleeWeapon::RetractableBlade,
        _ => return None,
    })
}

/// Names that the token matchers would mistake for a modelled weapon or its ammunition. `None` if the name is the
/// modelled item.
fn variant_family(compact: &str) -> Option<&'static str> {
    let stripped = compact
        .strip_prefix("clan")
        .or_else(|| compact.strip_prefix("cl"))
        .or_else(|| compact.strip_prefix("is"))
        .unwrap_or(compact);
    const FAMILIES: &[(&str, &str)] = &[
        ("prototype", "prototype equipment"),
        ("primitive", "primitive equipment"),
        ("improved", "improved equipment"),
        ("climp", "improved ammunition"),
        ("xpulse", "X-pulse laser"),
        ("vsp", "variable speed pulse laser"),
        ("reengineered", "re-engineered laser"),
        ("chem", "chemical laser"),
        ("werppc", "enhanced ER PPC"),
        ("enhanced", "enhanced LRM"),
        ("extended", "extended LRM"),
        ("streaklrm", "Streak LRM"),
        ("hypervelocity", "hyper-velocity autocannon"),
        ("hvac", "hyper-velocity autocannon"),
        ("lightauto", "light autocannon"),
        ("lac2", "light autocannon"),
        ("lac5", "light autocannon"),
        ("lac10", "light autocannon"),
        ("lac20", "light autocannon"),
        ("heavyflamer", "heavy flamer"),
        ("erflamer", "ER flamer"),
        ("vehicle", "vehicle flamer"),
        ("array", "machine gun array"),
        ("magshot", "Magshot Gauss rifle"),
        ("silverbullet", "Silver Bullet Gauss rifle"),
        ("hyperassault", "Hyper-Assault Gauss rifle"),
        ("thunderbolt", "Thunderbolt missile"),
        ("torpedo", "torpedo"),
        ("lighttag", "light TAG"),
    ];
    for (k, fam) in FAMILIES {
        if compact.contains(k) {
            return Some(fam);
        }
    }
    if stripped.starts_with("er") && stripped.contains("pulse") {
        return Some("ER pulse laser");
    }
    if compact.ends_with("os") {
        return Some("one-shot weapon");
    }
    None
}

/// The munition an ammunition slot names; `Standard` without a munition word, `Other` for words outside Core.
pub fn munition_of(tok: &str) -> Munition {
    let words: Vec<String> = tok
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect();
    let has = |w: &str| words.iter().any(|x| x == w);
    let compact: String = tok.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if compact.contains("cluster") {
        return Munition::Cluster;
    }
    if has("ap") || compact.contains("armorpiercing") {
        return Munition::ArmorPiercing;
    }
    if compact.contains("caseless") {
        return Munition::Caseless;
    }
    if compact.contains("flak") {
        return Munition::Flak;
    }
    if compact.contains("precision") {
        return Munition::Precision;
    }
    if compact.contains("acid") {
        return Munition::Acid;
    }
    if compact.contains("thunder") {
        if compact.contains("arrowiv") { return Munition::ThunderIv; }
        if compact.contains("augmented") { return Munition::ThunderAugmented; }
        if compact.contains("vibrabomb") { return Munition::ThunderVibrabomb; }
        if compact.contains("active") { return Munition::ThunderActive; }
        if compact.contains("inferno") { return Munition::ThunderInferno; }
    }
    if crate::arrow_payload::enabled() && compact.contains("arrowiv") {
        if compact.contains("inferno") { return Munition::InfernoIv; }
        if compact.contains("smoke") { return Munition::SmokeIv; }
    }
    if compact.contains("inferno") {
        return Munition::Inferno;
    }
    if compact.contains("semiguided") {
        return Munition::SemiGuided;
    }
    if compact.contains("thunder") && !compact.contains("thunderbolt") {
        return Munition::Thunder;
    }
    if compact.contains("homing") {
        return Munition::Homing;
    }
    if compact.contains("explosive") {
        return Munition::NarcExplosive;
    }
    if compact.contains("haywire") {
        return Munition::NarcHaywire;
    }
    if compact.contains("nemesis") {
        return Munition::NarcNemesis;
    }
    if compact.contains("narc") && compact.contains("ecm") {
        return Munition::NarcEcm;
    }
    for w in [
        "tracer", "incendiary", "swarm", "frag", "smoke", "listen", "seeking", "tandem", "deadfire", "dead-fire",
        "leader", "ftl", "sandblaster", "mine", "illumination", "anti-tsm", "antitsm", "flechette", "slug",
        "vibrabomb", "laserinhibiting", "heatseeking", "emp", "davycrockett",
    ] {
        if compact.contains(&w.replace('-', "")) {
            return Munition::Other;
        }
    }
    if compact.contains("artemisv") {
        return Munition::ArtemisV;
    }
    if compact.contains("artemis") {
        return Munition::ArtemisIv;
    }
    Munition::Standard
}

/// Whether `tok` is a name of `w` or of its ammunition. The matchers above read parts of names, so that "Autocannon/15"
/// looks like an AC/5 to them.
fn own_name(tok: &str, w: WeaponType) -> bool {
    let bare = |s: &str| {
        let s: String = s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        s.strip_prefix("clan").or_else(|| s.strip_prefix("cl")).or_else(|| s.strip_prefix("is")).unwrap_or(&s).to_string()
    };
    let mut name = tok.to_string();
    for word in ["(clan)", "artemis v-capable", "artemis-capable", "narc-capable", " - full", " - half", "ammo", "rifle"] {
        name = name.replace(word, "");
    }
    let (name, row) = (bare(&name), bare(&w.spec().name.replace(" Rifle", "")));
    const SHORT: &[(&str, &str)] = &[
        ("autocannon", "ac"), ("snppc", "snubnoseppc"), ("mg", "machinegun"), ("lightmg", "lightmachinegun"),
        ("heavymg", "heavymachinegun"),
    ];
    name == row || SHORT.iter().any(|(a, b)| name.strip_prefix(a).is_some_and(|rest| format!("{b}{rest}") == row))
}

/// The class of one slot item of a design whose tech base is `default_clan`.
pub fn slot_class(tok: &str, default_clan: bool) -> SlotClass {
    use SlotClass::*;
    let compact: String = tok.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if tok.is_empty() || tok == "-empty-" || tok == "empty" {
        return Modelled;
    }
    if tok.contains('|') {
        return Unsupported("two items in one slot (superheavy)");
    }
    if tok.contains("armored") {
        return Unsupported("armored component");
    }
    const FIXED: &[&str] = &[
        "life support", "sensors", "cockpit", "fusion engine", "gyro", "shoulder", "upper arm actuator",
        "lower arm actuator", "hand actuator", "hip", "upper leg actuator", "lower leg actuator", "foot actuator",
    ];
    if FIXED.contains(&tok) {
        return Modelled;
    }
    match compact.as_str() {
        // structure and armour kinds are checked in `header_class`
        "isendosteel" | "clanendosteel" | "endosteel" | "isferrofibrous" | "clanferrofibrous" | "ferrofibrous"
        // Core pp.94, 201, 205: slots that take no critical hits
        | "islightferrofibrous" | "isheavyferrofibrous" | "isendocomposite" | "clanendocomposite"
        | "heatsink" | "isdoubleheatsink" | "cldoubleheatsink" | "doubleheatsink" | "clandoubleheatsink"
        | "jumpjet" | "improvedjumpjet" | "iscase" | "clcase" | "case" | "iscaseii" | "clcaseii" => return Modelled,
        "isantimissilesystem" | "clantimissilesystem" | "isams" | "clams" | "isamsammo" | "clamsammo" => return Modelled,
        "istag" | "cltag" => return Modelled,
        // Core p.201: the Watchdog is a Clan ECM suite and a Clan active probe.
        "isguardianecmsuite" | "isguardianecm" | "clecmsuite" | "clanecmsuite" | "watchdogecmsuite" => return Modelled,
        "beagleactiveprobe" | "bloodhoundactiveprobe" | "clactiveprobe" | "cllightactiveprobe" => return Modelled,
        "isartemisiv" | "clartemisiv" | "clartemisv" => return Modelled,
        "istargetingcomputer" | "cltargetingcomputer" => return Modelled,
        "ismasc" | "clmasc" | "supercharger" => return Modelled,
        // The file carries slots. c3net6 binds the selected computer at setup.
        "isc3slaveunit" | "isc3masterunit" | "isc3boostedsystemslaveunit" | "isc3masterboostedsystemunit" | "isc3iunit"
        | "clc3slaveunit" | "clc3masterunit" => return Inert,
        // A-Pods and B-Pods have no effect among 'Mechs, and neither explodes
        "isantipersonnelpod" | "isbpod" => return Inert,
        "novacews" => return Unsupported("Nova CEWS"),
        _ => {}
    }
    if exact_weapon(tok).is_some() || physical_weapon(tok).is_some() || matches!(tok, "isclaw" | "clclaw") {
        return Modelled;
    }
    if let Some(fam) = variant_family(&compact) {
        return Unsupported(fam);
    }
    if tok.contains("ammo") || tok.contains("narc pods") || tok.contains("narcpods") {
        return match match_ammo_token(tok, default_clan) {
            Some((w, _)) if !MODELLED_WEAPONS.contains(&w) => Unsupported("ammunition of a weapon not modelled"),
            Some(_) if !munition_of(tok).modelled() => Unsupported("special munition"),
            Some((w, _)) if !own_name(tok, w) => Unsupported("ammunition of a weapon not modelled"),
            Some(_) => Modelled,
            None => Unsupported("ammunition of a weapon not modelled"),
        };
    }
    // parsed equipment without rules in the simulator
    const KNOWN: &[(&str, &str)] = &[
        ("angel", "Angel ECM"),
        ("watchdog", "Watchdog CEWS"),
        ("ecm", "ECM"),
        ("activeprobe", "active probe"),
        ("laserantimissile", "laser AMS"),
        ("masc", "MASC"),
        ("supercharger", "supercharger"),
        ("targetingcomputer", "targeting computer"),
        ("artemis", "Artemis V"),
        ("apollo", "Apollo FCS"),
        ("caseii", "CASE II"),
        ("hatchet", "physical weapon"),
        ("sword", "physical weapon"),
        ("mace", "physical weapon"),
        // Close to last of all items to add. It pays only at 9 or more heat, which the bots would have to plan a turn ahead with
        // the move into melee, by shutting heat sinks off, and against opponents who heat or cool the target.
        ("triplestrength", "triple-strength myomer"),
        ("tsm", "triple-strength myomer"),
        ("stealth", "stealth armour"),
        ("narc", "Narc"),
        ("c3", "C3 (not a Core C3 computer)"),
    ];
    for (k, fam) in KNOWN {
        if compact.contains(k) {
            return Unsupported(fam);
        }
    }
    match match_weapon_token(tok, default_clan) {
        Some(w) if MODELLED_WEAPONS.contains(&w) && own_name(tok, w) => Modelled,
        Some(_) => Unsupported("weapon not modelled"),
        None => Unsupported("item not modelled"),
    }
}

/// The class of a header choice (`key` in lower case).
pub fn header_class(key: &str, val: &str) -> SlotClass {
    use SlotClass::*;
    let v = val.trim().to_lowercase();
    let compact: String = v
        .replace("(inner sphere)", "")
        .replace("(clan)", "")
        .replace("(is)", "")
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect();
    match key {
        "config" => match v.as_str() {
            "biped" | "biped omnimek" => Modelled,
            _ => Unsupported("not a biped Mek"),
        },
        "engine" => match compact.as_str() {
            // Core p.204: no rule but engine hits; the compact engine has its three slots in the centre torso.
            "fusionengine" | "xlengine" | "lightengine" | "compactengine" => Modelled,
            _ => Unsupported("engine type not modelled"),
        },
        "myomer" => match compact.as_str() {
            "standard" => Modelled,
            _ => Unsupported("myomer not modelled"),
        },
        "armor" => match compact.as_str() {
            "standard" | "standardarmor" | "ferrofibrous" | "lightferrofibrous" | "heavyferrofibrous" => Modelled,
            // Not in Core. MegaMek gives a BattleMech's primitive armour and cockpit no rule in play.
            "primitive" => Modelled,
            _ => Unsupported("armour type not modelled"),
        },
        "structure" => match compact.as_str() {
            "standard" | "isstandard" | "clanstandard" | "isendosteel" | "clanendosteel" | "endosteel" | "isendocomposite"
            | "clanendocomposite" => Modelled,
            _ => Unsupported("internal structure not modelled"),
        },
        "gyro" => match compact.as_str() {
            // Core p.204: no rule but gyro hits; the compact gyro has two slots.
            "standardgyro" | "xlgyro" | "compactgyro" => Modelled,
            _ => Unsupported("gyro not modelled"),
        },
        "cockpit" => match compact.as_str() {
            "standardcockpit" | "primitivecockpit" | "smallcockpit" | "torsomountedcockpit" | "commandconsole" | "virtualrealitypilotingpod" => Modelled,
            _ => Unsupported("cockpit not modelled"),
        },
        "heat sinks" => match compact.as_str() {
            "single" | "double" | "isdouble" | "clandouble" => Modelled,
            _ => Unsupported("heat sink type not modelled"),
        },
        "lam" | "motive" => Unsupported("not a biped Mek"),
        _ => Modelled,
    }
}

/// Why the import refuses a design, one reason per item; empty if accepted.
pub fn screen_mtf_str(content: &str) -> Vec<String> {
    let mut refused = Vec::new();
    if let Err(e) = parse_mtf_checked(content, 0, 0, &mut refused) {
        refused.insert(0, e.message);
    }
    if !refused.is_empty() && !crate::unit_file::ADMITTED.is_empty() {
        return crate::unit_file::parse(content, 0, 0).err().unwrap_or_default();
    }
    refused
}

/// FNV-1a 64 over the designs sorted by name, each as `name \0 content \0` with CRLF read as LF. `name` is the path
/// below `mekfiles/meks/`.
pub fn pool_manifest_hash(designs: &[(String, String)]) -> String {
    let mut v: Vec<&(String, String)> = designs.iter().collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v.dedup_by(|a, b| a.0 == b.0);
    let mut h: u64 = 0xcbf29ce484222325;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    for (name, content) in v {
        eat(name.replace('\\', "/").as_bytes());
        eat(&[0]);
        eat(content.replace("\r\n", "\n").as_bytes());
        eat(&[0]);
    }
    format!("{h:016x}")
}

/// The weapon and the ammunition that a slot line of a design stands for, if the import accepts it.
pub(crate) fn weapon_of_line(line: &str, default_clan: bool) -> Option<(WeaponType, bool)> {
    let (tok, _) = clean_slot_token(line);
    if slot_class(&tok, default_clan) != SlotClass::Modelled {
        return None;
    }
    match match_ammo_token(&tok, default_clan) {
        Some((w, _)) => Some((w, true)),
        None => match_weapon_token(&tok, default_clan).map(|w| (w, false)),
    }
}

const LOC_NAMES: [&str; 8] = ["HD", "CT", "LT", "RT", "LA", "RA", "LL", "RL"];

pub(crate) fn location_header(line: &str) -> Option<usize> {
    match line.trim() {
        "Left Arm:" => Some(LOC_LA),
        "Right Arm:" => Some(LOC_RA),
        "Left Torso:" => Some(LOC_LT),
        "Right Torso:" => Some(LOC_RT),
        "Center Torso:" => Some(LOC_CT),
        "Head:" => Some(LOC_HD),
        "Left Leg:" => Some(LOC_LL),
        "Right Leg:" => Some(LOC_RL),
        _ => None,
    }
}

/// Core p.196: one probe works at a time, the player's choice.
const TWO_PROBES: &str = "two active probes";

fn fit_probe(m: &mut Mech, range: u8, refused: &mut Vec<String>) {
    if m.probe_in_suite || m.has_bap && m.probe_range != range {
        refused.push(TWO_PROBES.into());
    }
    m.has_bap = true;
    m.probe_range = range;
}

/// Parse an `.mtf` string into a `Mech`. Refuses quads, tripods, LAMs, IndustrialMechs and any design with an
/// unmodelled item, naming it.
pub fn parse_mtf_str(content: &str, id: u8, team: u8) -> Result<Mech, MtfParseError> {
    let mut refused = Vec::new();
    let read = parse_mtf_checked(content, id, team, &mut refused);
    if (read.is_err() || !refused.is_empty()) && !crate::unit_file::ADMITTED.is_empty() {
        return crate::unit_file::parse(content, id, team)
            .map_err(|why| MtfParseError { message: format!("equipment the bot does not know: {}", why.join("; ")) });
    }
    let mech = read?;
    if !refused.is_empty() && !crate::game_rules::all_off() {
        return Err(MtfParseError { message: format!("equipment the bot does not know: {}", refused.join("; ")) });
    }
    Ok(mech)
}

/// What this reader alone makes of a design, whatever `unit_file` admits.
#[cfg(test)]
pub(crate) fn own_reading(content: &str) -> Option<Mech> {
    let mut refused = Vec::new();
    parse_mtf_checked(content, 0, 0, &mut refused).ok().filter(|_| refused.is_empty())
}

/// As above, but adds each unmodelled item to `refused`.
fn parse_mtf_checked(content: &str, id: u8, team: u8, refused: &mut Vec<String>) -> Result<Mech, MtfParseError> {
    let mut chassis = String::new();
    let mut model = String::new();
    let mut config = String::from("Biped");
    let mut is_clan = false;
    let mut tonnage: u8 = 0;
    let mut engine_type = EngineType::Standard;
    let mut double_hs = false;
    let mut clan_sinks = None;
    let mut heat_sinks: u8 = 10;
    let mut walk_mp: u8 = 4;
    let mut jump_mp: u8 = 0;
    let mut has_tsm = false;
    let mut has_stealth = false;
    let mut vr_pod = false;
    let mut cockpit = crate::mech::COCKPIT_STANDARD;
    let mut armor = [0u8; 11];

    let mut loc_lines: [Vec<String>; 8] = Default::default();
    let mut cur_loc: Option<usize> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            if line.is_empty() {
                cur_loc = None;
            }
            continue;
        }

        if let Some(loc) = location_header(line) {
            cur_loc = Some(loc);
            continue;
        }

        // Stop reading critical slots at the fluff keys
        if line.starts_with("overview:")
            || line.starts_with("capabilities:")
            || line.starts_with("deployment:")
            || line.starts_with("history:")
            || line.starts_with("manufacturer:")
            || line.starts_with("systemmanufacturer:")
        {
            cur_loc = None;
            continue;
        }

        if let Some(loc) = cur_loc {
            loc_lines[loc].push(line.to_string());
            continue;
        }

        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_lowercase();
            let val = v.trim();
            if let SlotClass::Unsupported(fam) = header_class(&key, val) {
                refused.push(format!("{key} '{val}': {fam}"));
            }
            match key.as_str() {
                "chassis" => chassis = val.to_string(),
                "model" => model = val.to_string(),
                "config" => config = val.to_string(),
                "cockpit" => {
                    vr_pod = val.to_lowercase().contains("virtual reality");
                    let v = val.to_lowercase();
                    cockpit = if vr_pod { crate::mech::COCKPIT_VR } else if v.contains("small") { crate::mech::COCKPIT_SMALL }
                        else if v.contains("torso") { crate::mech::COCKPIT_TORSO } else if v.contains("command console") { crate::mech::COCKPIT_CONSOLE }
                        else { crate::mech::COCKPIT_STANDARD };
                }
                "techbase" => {
                    let vl = val.to_lowercase();
                    is_clan = vl.starts_with("clan") || vl.contains("clan chassis");
                }
                "mass" => {
                    let raw = val.parse::<u16>().unwrap_or(0);
                    if raw > 100 {
                        refused.push(format!("mass {raw} t: superheavy (Core Meks weigh 20-100 t)"));
                    }
                    tonnage = raw.min(100) as u8;
                }
                "engine" => {
                    let vl = val.to_lowercase();
                    if vl.contains("xxl") {
                        engine_type = EngineType::XXL;
                    } else if vl.contains("xl") {
                        // The file names the maker's side; an unmarked XL engine follows the design.
                        if vl.contains("clan") || (is_clan && !vl.contains("(is)") && !vl.contains("inner sphere")) {
                            engine_type = EngineType::ClanXL;
                        } else {
                            engine_type = EngineType::ISXL;
                        }
                    } else if vl.contains("light") {
                        engine_type = EngineType::Light;
                    } else if vl.contains("compact") {
                        engine_type = EngineType::Compact;
                    } else {
                        engine_type = EngineType::Standard;
                    }
                }
                "myomer" => {
                    let vl = val.to_lowercase();
                    if vl.contains("triple") || vl.contains("tsm") {
                        has_tsm = true;
                    }
                }
                "heat sinks" => {
                    let vl = val.to_lowercase();
                    if let Some(num_tok) = vl.split_whitespace().next() {
                        heat_sinks = num_tok.parse::<u8>().unwrap_or(10);
                    }
                    double_hs = vl.contains("double");
                    clan_sinks = if vl.contains("clan") { Some(true) } else if vl.contains("is ") { Some(false) } else { None };
                }
                "walk mp" => {
                    walk_mp = val.parse::<u8>().unwrap_or(4);
                }
                "jump mp" => {
                    jump_mp = val.parse::<u8>().unwrap_or(0);
                }
                "armor" => {
                    if val.to_lowercase().contains("stealth") {
                        has_stealth = true;
                    }
                }
                "hd armor" => armor[LOC_HD] = val.parse::<u8>().unwrap_or(0),
                "ct armor" => armor[LOC_CT] = val.parse::<u8>().unwrap_or(0),
                "lt armor" => armor[LOC_LT] = val.parse::<u8>().unwrap_or(0),
                "rt armor" => armor[LOC_RT] = val.parse::<u8>().unwrap_or(0),
                "la armor" => armor[LOC_LA] = val.parse::<u8>().unwrap_or(0),
                "ra armor" => armor[LOC_RA] = val.parse::<u8>().unwrap_or(0),
                "ll armor" => armor[LOC_LL] = val.parse::<u8>().unwrap_or(0),
                "rl armor" => armor[LOC_RL] = val.parse::<u8>().unwrap_or(0),
                "rtc armor" => armor[ARMOR_CTR] = val.parse::<u8>().unwrap_or(0),
                "rtl armor" => armor[ARMOR_LTR] = val.parse::<u8>().unwrap_or(0),
                "rtr armor" => armor[ARMOR_RTR] = val.parse::<u8>().unwrap_or(0),
                _ => {}
            }
        }
    }

    let cfg_l = config.to_lowercase();
    if cfg_l.contains("quad") || cfg_l.contains("tripod") || cfg_l.contains("lam") {
        return Err(MtfParseError {
            message: format!("unsupported non-biped config '{config}'"),
        });
    }
    if tonnage < 10 || tonnage > 100 || chassis.is_empty() {
        return Err(MtfParseError {
            message: format!("invalid mass ({tonnage}) or missing chassis"),
        });
    }

    let has_lower = [
        loc_lines[LOC_LA].iter().any(|l| l.to_lowercase().contains("lower arm")),
        loc_lines[LOC_RA].iter().any(|l| l.to_lowercase().contains("lower arm")),
    ];
    let has_hands = [
        loc_lines[LOC_LA].iter().any(|l| l.to_lowercase().contains("hand actuator")),
        loc_lines[LOC_RA].iter().any(|l| l.to_lowercase().contains("hand actuator")),
    ];

    let full_name = if model.is_empty() {
        chassis
    } else {
        format!("{chassis} {model}")
    };

    let mut mech = Mech::new_empty(
        id,
        team,
        255,
        &full_name,
        tonnage,
        1000,
        is_clan,
        engine_type,
        double_hs,
        walk_mp,
        jump_mp,
        heat_sinks,
        armor,
        has_lower,
        has_hands,
    );
    mech.has_tsm = has_tsm;
    mech.clan_sinks = clan_sinks.unwrap_or(is_clan);
    mech.has_stealth_armor = has_stealth;
    mech.vr_pod = vr_pod;
    mech.cockpit = cockpit;

    // A weapon's slots are on consecutive lines: track runs so that each weapon is mounted once.
    let hs_slots_per_unit = mech.slots_per_sink();

    for loc in 0..8usize {
        let max_slots = if loc == LOC_HD || loc == LOC_LL || loc == LOC_RL { 6 } else { 12 };
        let mut active_weapon: Option<(WeaponType, bool, u8, u8)> = None; // (wtype, rear, w_idx, slots_remaining)
        let mut last_missile_idx: Option<u8> = None;
        let mut leg_hs_slot_count: u8 = 0;

        for (physical, raw) in loc_lines[loc].iter().take(max_slots).enumerate() {
            let record = |unit: &mut Mech, component: CritSlot| {
                // Rows are physical positions. Internal gaps remain Empty.
                debug_assert!(unit.crit_counts[loc] as usize <= physical);
                unit.crit_counts[loc] = physical as u8;
                unit.push_crit(loc, component);
            };
            let (tok, rear) = clean_slot_token(raw);
            if tok.is_empty() || tok == "-empty-" || tok == "empty" {
                active_weapon = None;
                continue;
            }
            match slot_class(&tok, is_clan) {
                SlotClass::Unsupported(fam) => refused.push(format!("{} [{}]: {fam}", raw.trim(), LOC_NAMES[loc])),
                SlotClass::Inert if tok == "isbpod" => {
                    record(&mut mech, CritSlot::AntiPersonnelPod);
                    active_weapon = None;
                    continue;
                }
                SlotClass::Inert if tok != "isc3slaveunit" && tok != "isantipersonnelpod" => {
                    record(&mut mech, CritSlot::C3);
                    active_weapon = None;
                    continue;
                }
                _ => {}
            }

            if tok == "isc3slaveunit" || tok == "isantipersonnelpod" {
                record(&mut mech, if tok == "isc3slaveunit" {
                    CritSlot::C3Slave
                } else {
                    CritSlot::AntiPersonnelPod
                });
                active_weapon = None;
                continue;
            }

            if tok == "life support" {
                record(&mut mech, CritSlot::LifeSupport);
                active_weapon = None;
                continue;
            }
            if tok == "sensors" {
                record(&mut mech, CritSlot::Sensors);
                active_weapon = None;
                continue;
            }
            if tok.contains("cockpit") {
                record(&mut mech, CritSlot::Cockpit);
                active_weapon = None;
                continue;
            }
            // "Fusion Engine"; not the Re-engineered Lasers.
            if tok.contains("engine") && !tok.contains("engineered") {
                record(&mut mech, CritSlot::Engine);
                active_weapon = None;
                continue;
            }
            if tok.contains("gyro") {
                record(&mut mech, CritSlot::Gyro);
                active_weapon = None;
                continue;
            }
            if tok == "shoulder" {
                record(&mut mech, CritSlot::Shoulder);
                active_weapon = None;
                continue;
            }
            if tok.contains("upper arm") {
                record(&mut mech, CritSlot::UpperArm);
                active_weapon = None;
                continue;
            }
            if tok.contains("lower arm") {
                record(&mut mech, CritSlot::LowerArm);
                active_weapon = None;
                continue;
            }
            if tok.contains("hand actuator") {
                record(&mut mech, CritSlot::Hand);
                active_weapon = None;
                continue;
            }
            if tok == "hip" {
                record(&mut mech, CritSlot::Hip);
                active_weapon = None;
                continue;
            }
            if tok.contains("upper leg") {
                record(&mut mech, CritSlot::UpperLeg);
                active_weapon = None;
                continue;
            }
            if tok.contains("lower leg") {
                record(&mut mech, CritSlot::LowerLeg);
                active_weapon = None;
                continue;
            }
            if tok.contains("foot actuator") {
                record(&mut mech, CritSlot::Foot);
                active_weapon = None;
                continue;
            }

            // Armour and structure slots (take no critical hits)
            if tok.contains("endo steel")
                || tok.contains("endo-steel")
                || tok.contains("endo-composite")
                || tok.contains("ferro-fibrous")
                || tok.contains("ferro fibrous")
                || tok.contains("stealth")
                || tok.contains("tsm")
                || tok.contains("triple strength")
                || tok.contains("reflective")
                || tok.contains("reactive")
                || tok.contains("composite")
                || tok.contains("reinforced")
                || tok.contains("hardened")
                || tok.contains("ballistic-reinforced")
                || tok.contains("ferro-lamellor")
            {
                active_weapon = None;
                continue;
            }

            if tok.contains("caseii") || tok.contains("case ii") {
                mech.has_case_ii[loc] = true;
                active_weapon = None;
                continue;
            }
            if tok.contains("case") {
                mech.has_case[loc] = true;
                active_weapon = None;
                continue;
            }

            if tok.contains("heat sink") || tok.contains("heatsink") {
                record(&mut mech, CritSlot::HeatSink);
                if loc == LOC_LL || loc == LOC_RL {
                    leg_hs_slot_count += 1;
                }
                active_weapon = None;
                continue;
            }
            if tok.contains("jump jet") || tok.contains("jumpjet") {
                mech.improved_jets |= tok.starts_with("improved");
                record(&mut mech, CritSlot::JumpJet);
                active_weapon = None;
                continue;
            }

            if tok.contains("ecm") || tok.contains("angel") {
                mech.has_ecm = true;
                record(&mut mech, CritSlot::ECM);
                if tok.contains("watchdog") && !mech.probe_in_suite {
                    if mech.has_bap {
                        refused.push(TWO_PROBES.into());
                    }
                    fit_probe(&mut mech, 5, refused);
                    mech.probe_in_suite = true;
                }
                // The Guardian and the Watchdog have two slots, the Clan suite one.
                if mech.crits.iter().flatten().filter(|&&c| c == CritSlot::ECM).count() > if tok.starts_with("cl") { 1 } else { 2 } {
                    refused.push("two ECM suites".into()); // Core p.200: one works at a time, the player's choice
                }
                active_weapon = None;
                continue;
            }
            if tok.contains("activeprobe") {
                let (range, slots) = match tok.as_str() {
                    "beagleactiveprobe" => (4, 2), // as in the unit files; one in Core's table
                    "bloodhoundactiveprobe" => (crate::probe::BLOODHOUND, 3),
                    "cllightactiveprobe" => (3, 1),
                    _ => (5, 1),
                };
                fit_probe(&mut mech, range, refused);
                record(&mut mech, CritSlot::BAP);
                if mech.crits.iter().flatten().filter(|&&c| c == CritSlot::BAP).count() > slots {
                    refused.push(TWO_PROBES.into());
                }
                active_weapon = None;
                continue;
            }
            if tok.contains("ams") && tok.contains("ammo") {
                // One-ton AMS bins.
                let capacity = if tok.starts_with("cl") { 24 } else { 12 };
                let idx = mech.num_ammo;
                if (idx as usize) < crate::mek_b_records::bins() {
                    let wtype = if capacity == 24 { WeaponType::ClanAMSAmmo } else { WeaponType::ISAMSAmmo };
                    mech.ammo[idx as usize] = crate::mech::AmmoBin {
                        wtype, loc: loc as u8, shots: capacity, destroyed: false, munition: Munition::Standard,
                    };
                    mech.num_ammo += 1;
                    record(&mut mech, CritSlot::Ammo(idx));
                    mech.ams_ammo = mech.ams_ammo.saturating_add(capacity);
                }
                active_weapon = None;
                continue;
            }
            if tok.contains("anti-missile") || tok.contains("antimissile") || tok == "isams" || tok == "clams" {
                if !mech.add_ams(loc, rear) {
                    refused.push("more than four anti-missile systems".into());
                }
                record(&mut mech, CritSlot::AMS);
                active_weapon = None;
                continue;
            }
            if tok.contains("masc") || tok.contains("supercharger") {
                let k = usize::from(tok.contains("supercharger"));
                mech.boosters[k].works = true;
                record(&mut mech, [CritSlot::MASC, CritSlot::Supercharger][k]);
                active_weapon = None;
                continue;
            }
            if tok.contains("targeting computer") || tok.contains("targetingcomputer") {
                mech.has_targeting_computer = true;
                record(&mut mech, CritSlot::TargetingComputer);
                active_weapon = None;
                continue;
            }
            // "Artemis-capable" in a bin's name does not mean a fire-control system.
            if tok.contains("artemis") && !tok.contains("ammo") {
                let five = tok.contains("artemisv");
                record(&mut mech, if five { CritSlot::ArtemisV(crate::guidance::UNLINKED) } else { CritSlot::ArtemisIV(crate::guidance::UNLINKED) });
                active_weapon = None;
                continue;
            }
            if tok.contains("apollo") {
                if let Some(w_idx) = last_missile_idx {
                    mech.weapons[w_idx as usize].has_apollo = true;
                }
                active_weapon = None;
                continue;
            }

            // Core pp.194-196, in arms only.
            let melee = physical_weapon(&tok);
            if melee.is_some() || tok == "isclaw" || tok == "clclaw" {
                active_weapon = None;
                let Some(arm) = [LOC_LA, LOC_RA].iter().position(|&l| l == loc) else {
                    refused.push(format!("{} [{}]: physical weapon outside an arm", raw.trim(), LOC_NAMES[loc]));
                    continue;
                };
                let other = mech.melee_weapon[arm] != MeleeWeapon::None && Some(mech.melee_weapon[arm]) != melee;
                if other || melee.is_some() && mech.claw[arm] {
                    refused.push(format!("{} [{}]: two physical weapons in an arm", raw.trim(), LOC_NAMES[loc]));
                }
                match melee {
                    Some(m) => mech.melee_weapon[arm] = m,
                    None => mech.claw[arm] = true,
                }
                record(&mut mech, if melee.is_some() { CritSlot::Melee(arm as u8) } else { CritSlot::Claw(arm as u8) });
                continue;
            }

            if let Some((wtype, half)) = match_ammo_token(&tok, is_clan) {
                active_weapon = None;
                let idx = mech.num_ammo;
                if (idx as usize) < crate::mek_b_records::bins() {
                    let shots = wtype.spec().ammo_per_ton;
                    mech.ammo[idx as usize] = crate::mech::AmmoBin {
                        wtype,
                        loc: loc as u8,
                        shots: if half { (shots / 2).max(1) } else { shots },
                        destroyed: false,
                        munition: match munition_of(&tok) {
                            Munition::Standard if tok.replace('-', "").ends_with("narccapable") => crate::unit_file::narc_capable(wtype),
                            m => m,
                        },
                    };
                    mech.num_ammo += 1;
                    record(&mut mech, CritSlot::Ammo(idx));
                }
                continue;
            }

            if let Some(wtype) = match_weapon_token(&tok, is_clan) {
                let spec = wtype.spec();
                if let Some((prev_wt, prev_rear, prev_idx, rem)) = active_weapon {
                    if prev_wt == wtype && prev_rear == rear && rem > 0 {
                        record(&mut mech, CritSlot::Weapon(prev_idx));
                        active_weapon = if rem > 1 {
                            Some((prev_wt, prev_rear, prev_idx, rem - 1))
                        } else {
                            None
                        };
                        continue;
                    }
                }
                let idx = mech.num_weapons;
                if (idx as usize) < crate::mek_b_records::weapons() {
                    mech.weapons[idx as usize] = crate::mech::MountedWeapon {
                        wtype,
                        loc: loc as u8,
                        rear_mounted: rear,
                        destroyed: false,
                        ac_damaged: false,
                        has_artemis_iv: false, artemis_v: false,
                        has_apollo: false,
                        loc2: None,
                    };
                    mech.num_weapons += 1;
                    record(&mut mech, CritSlot::Weapon(idx));
                    if wtype.is_tag() {
                        mech.has_tag = true;
                    }
                    if spec.is_lrm || spec.is_srm || spec.is_mrm {
                        last_missile_idx = Some(idx);
                    }
                    active_weapon = if spec.crit_slots > 1 {
                        Some((wtype, rear, idx, spec.crit_slots - 1))
                    } else {
                        None
                    };
                }
                continue;
            }

            active_weapon = None;
        }

        if loc == LOC_LL || loc == LOC_RL {
            mech.leg_heat_sinks = mech
                .leg_heat_sinks
                .saturating_add(leg_hs_slot_count / hs_slots_per_unit);
        }
    }

    crate::split_weapons::join(&mut mech);
    crate::munition6::finish_import(content, &mut mech, refused);
    mech.settle_loads();

    // Stealth Armor starts active if ECM is also mounted
    if mech.has_stealth_armor && mech.has_ecm {
        mech.stealth_active = true;
    }

    Ok(mech)
}

/// Load a MegaMek `.mtf` file from disk.
pub fn parse_mtf_file<P: AsRef<Path>>(path: P, id: u8, team: u8) -> Result<Mech, MtfParseError> {
    let content = fs::read_to_string(path.as_ref()).map_err(|e| MtfParseError {
        message: format!("failed to read {:?}: {e}", path.as_ref()),
    })?;
    parse_mtf_str(&content, id, team)
}

#[cfg(test)]
mod tests {
    use super::*;
    use WeaponType::*;

    #[test]
    fn imported_artemis_v_checks_both_the_bin_and_the_sheet() {
        let read = |base, gun, rounds| crate::new_design_checks::read(
            &[("techbase", base)], &[(LOC_RT, gun, 1), (LOC_LT, rounds, 1)]);
        let clan = "Clan Ammo LRM-10 (Clan) Artemis V-capable";
        assert!(read("Inner Sphere", "ISLRM5", "IS Ammo LRM-5 Artemis V-capable").is_err());
        assert!(read("Inner Sphere", "CLLRM10", clan).is_err());
        for base in ["Clan", "Mixed (IS Chassis)", "Mixed (Clan Chassis)"] {
            assert!(read(base, "CLLRM10", clan).is_ok(), "{base}");
        }
    }

    #[test]
    fn lone_artemis_v_in_last_torso_slot() {
        let result = crate::new_design_checks::read(&[("techbase", "Clan")], &[
            (LOC_RT, "CLLRM10", 1), (LOC_RT, "-Empty-", 10), (LOC_RT, "CLArtemisV", 1),
        ]);
        assert!(result.unwrap_err().contains("incomplete Artemis V"));
    }

    /// Parse one critical-slot line as `parse_mtf_str` does.
    fn weapon(raw: &str, clan_unit: bool) -> Option<WeaponType> {
        match_weapon_token(&clean_slot_token(raw).0, clan_unit)
    }

    fn ammo(raw: &str, clan_unit: bool) -> Option<(WeaponType, bool)> {
        match_ammo_token(&clean_slot_token(raw).0, clan_unit)
    }

    #[test]
    fn is_standard_lasers_are_not_er() {
        for clan_unit in [false, true] {
            assert_eq!(weapon("Small Laser", clan_unit), Some(SmallLaser));
            assert_eq!(weapon("Medium Laser", clan_unit), Some(MediumLaser));
            assert_eq!(weapon("Large Laser", clan_unit), Some(LargeLaser));
            assert_eq!(weapon("ISSmallLaser", clan_unit), Some(SmallLaser));
            assert_eq!(weapon("ISMediumLaser", clan_unit), Some(MediumLaser));
            assert_eq!(weapon("ISLargeLaser", clan_unit), Some(LargeLaser));
            assert_eq!(weapon("IS Medium Laser", clan_unit), Some(MediumLaser));
            assert_eq!(weapon("Medium Laser (R)", clan_unit), Some(MediumLaser));
            assert_eq!(weapon("Large Laser (OMNIPOD)", clan_unit), Some(LargeLaser));
        }
        let ml = MediumLaser.spec();
        assert_eq!((ml.heat, ml.long_range), (3, 9));
    }

    #[test]
    fn is_er_lasers() {
        for clan_unit in [false, true] {
            assert_eq!(weapon("ISERSmallLaser", clan_unit), Some(ERSmallLaser));
            assert_eq!(weapon("ISERMediumLaser", clan_unit), Some(ERMediumLaser));
            assert_eq!(weapon("ISERLargeLaser", clan_unit), Some(ERLargeLaser));
            assert_eq!(weapon("ISERLargeLaserPrototype", clan_unit), Some(ERLargeLaser));
            assert_eq!(weapon("ISERMediumLaser (armored)", clan_unit), Some(ERMediumLaser));
        }
        assert_eq!(weapon("ER Small Laser", false), Some(ERSmallLaser));
        assert_eq!(weapon("ER Medium Laser", false), Some(ERMediumLaser));
        assert_eq!(weapon("ER Large Laser", false), Some(ERLargeLaser));
    }

    #[test]
    fn clan_er_lasers() {
        for clan_unit in [false, true] {
            assert_eq!(weapon("CLERSmallLaser", clan_unit), Some(ClanERSmallLaser));
            assert_eq!(weapon("CLERMediumLaser", clan_unit), Some(ClanERMediumLaser));
            assert_eq!(weapon("CLERLargeLaser", clan_unit), Some(ClanERLargeLaser));
            assert_eq!(weapon("CLERMediumLaserPrototype", clan_unit), Some(ClanERMediumLaser));
            assert_eq!(weapon("CLERMicroLaser", clan_unit), Some(ClanERMicroLaser));
        }
        assert_eq!(weapon("ER Small Laser", true), Some(ClanERSmallLaser));
        assert_eq!(weapon("ER Medium Laser", true), Some(ClanERMediumLaser));
        assert_eq!(weapon("ER Large Laser", true), Some(ClanERLargeLaser));
    }

    #[test]
    fn pulse_lasers() {
        for clan_unit in [false, true] {
            assert_eq!(weapon("ISSmallPulseLaser", clan_unit), Some(SmallPulseLaser));
            assert_eq!(weapon("ISMediumPulseLaser", clan_unit), Some(MediumPulseLaser));
            assert_eq!(weapon("ISLargePulseLaser", clan_unit), Some(LargePulseLaser));
            assert_eq!(weapon("CLSmallPulseLaser", clan_unit), Some(ClanSmallPulseLaser));
            assert_eq!(weapon("CLMediumPulseLaser", clan_unit), Some(ClanMediumPulseLaser));
            assert_eq!(weapon("CLLargePulseLaser", clan_unit), Some(ClanLargePulseLaser));
            assert_eq!(weapon("CLMicroPulseLaser", clan_unit), Some(ClanMicroPulseLaser));
            assert_eq!(weapon("ISSmallXPulseLaser", clan_unit), Some(SmallXPulseLaser));
            assert_eq!(weapon("ISMediumXPulseLaser", clan_unit), Some(MediumXPulseLaser));
            assert_eq!(weapon("ISLargeXPulseLaser", clan_unit), Some(LargeXPulseLaser));
            assert_eq!(weapon("CLERSmallPulseLaser", clan_unit), Some(ClanERSmallPulseLaser));
            assert_eq!(weapon("CLERMediumPulseLaser", clan_unit), Some(ClanERMediumPulseLaser));
            assert_eq!(weapon("CLERLargePulseLaser", clan_unit), Some(ClanERLargePulseLaser));
        }
    }

    #[test]
    fn heavy_lasers() {
        for clan_unit in [false, true] {
            assert_eq!(weapon("CLHeavySmallLaser", clan_unit), Some(ClanHeavySmallLaser));
            assert_eq!(weapon("CLHeavyMediumLaser", clan_unit), Some(ClanHeavyMediumLaser));
            assert_eq!(weapon("CLHeavyLargeLaser", clan_unit), Some(ClanHeavyLargeLaser));
            assert_eq!(weapon("CLImprovedSmallHeavyLaser", clan_unit), Some(ClanImprovedHeavySmallLaser));
            assert_eq!(weapon("CLImprovedMediumHeavyLaser", clan_unit), Some(ClanImprovedHeavyMediumLaser));
            assert_eq!(weapon("CLImprovedHeavyLargeLaser", clan_unit), Some(ClanImprovedHeavyLargeLaser));
        }
    }

    #[test]
    fn laser_named_equipment_is_not_a_weapon() {
        for raw in [
            "ISLaserInsulator",
            "ISRISCLaserPulseModule",
            "Laser Heat Sink",
            "ISLaserAntiMissileSystem",
            "CLLaserAntiMissileSystem",
        ] {
            assert_eq!(weapon(raw, false), None, "{raw}");
        }
    }

    #[test]
    fn ppcs() {
        assert_eq!(weapon("PPC", false), Some(PPC));
        assert_eq!(weapon("ISERPPC", false), Some(ERPPC));
        assert_eq!(weapon("CLERPPC", true), Some(ClanERPPC));
        assert_eq!(weapon("ISSNPPC", false), Some(SnubNosePPC));
        assert_eq!(weapon("Snub-Nose PPC", false), Some(SnubNosePPC));
        assert_eq!(weapon("Heavy PPC", false), Some(HeavyPPC));
        assert_eq!(weapon("Light PPC", false), Some(LightPPC));
        assert_eq!(weapon("Primitive Prototype PPC", false), Some(PPC));
        assert_eq!(weapon("PPC Capacitor", false), None);
    }

    #[test]
    fn ballistics_and_missiles_unchanged() {
        assert_eq!(weapon("Autocannon/2", false), Some(AC2));
        assert_eq!(weapon("Autocannon/20", true), Some(AC20));
        assert_eq!(weapon("ISLBXAC10", false), Some(LB10XSlug));
        assert_eq!(weapon("CLLBXAC20", true), Some(ClanLB20XSlug));
        assert_eq!(weapon("ISUltraAC5", false), Some(UAC5));
        assert_eq!(weapon("CLUltraAC2", true), Some(ClanUAC2));
        assert_eq!(weapon("ISRotaryAC5", false), Some(RAC5));
        assert_eq!(weapon("ISGaussRifle", false), Some(GaussRifle));
        assert_eq!(weapon("CLGaussRifle", true), Some(ClanGaussRifle));
        assert_eq!(weapon("Machine Gun", false), Some(MachineGun));
        assert_eq!(weapon("Machine Gun", true), Some(ClanMG));
        assert_eq!(weapon("Heavy Machine Gun", false), Some(HeavyMG));
        assert_eq!(weapon("LRM 15", false), Some(LRM15));
        assert_eq!(weapon("LRM 15", true), Some(ClanLRM15));
        assert_eq!(weapon("CLLRM10", true), Some(ClanLRM10));
        assert_eq!(weapon("SRM 6", false), Some(SRM6));
        assert_eq!(weapon("ISStreakSRM2", false), Some(StreakSRM2));
        assert_eq!(weapon("CLStreakSRM6", true), Some(ClanStreakSRM6));
        assert_eq!(weapon("MRM 40", false), Some(MRM40));
        assert_eq!(weapon("ISMML7", false), Some(MML7));
        assert_eq!(weapon("CLATM9", true), Some(ATM9));
        assert_eq!(weapon("Flamer", false), Some(Flamer));
    }

    #[test]
    fn ammo_tokens() {
        assert_eq!(ammo("IS Ammo AC/20", false), Some((AC20, false)));
        assert_eq!(ammo("IS Ammo SRM-6", false), Some((SRM6, false)));
        assert_eq!(ammo("IS Ammo LRM-15 Artemis-capable", false), Some((LRM15, false)));
        assert_eq!(ammo("IS Machine Gun Ammo - Half", false), Some((MachineGun, true)));
        assert_eq!(ammo("IS Gauss Ammo", false), Some((GaussRifle, false)));
        assert_eq!(ammo("Clan Ammo ATM-12", true), Some((ATM12, false)));
        assert_eq!(ammo("Clan Ammo ATM-12 ER", true), Some((ATM12ER, false)));
        assert_eq!(ammo("Clan Ammo ATM-12 HE", true), Some((ATM12HE, false)));
        assert_eq!(ammo("IS Heavy Machine Gun Ammo - Full", false), Some((HeavyMG, false)));
        assert_eq!(ammo("IS Heavy Machine Gun Ammo - Half", false), Some((HeavyMG, true)));
        assert_eq!(ammo("Clan Heavy Machine Gun Ammo - Full", true), Some((HeavyMG, false)));
        assert_eq!(ammo("Hyper-Assault Gauss Rifle/20 Ammo", true), Some((HAG20, false)));
        assert_eq!(ammo("Silver Bullet Gauss Ammo", false), None);
        assert_eq!(ammo("CLMediumChemLaserAmmo", true), None);
    }

    const RE_ENGINEERED_MTF: &str = "chassis:Test\nmodel:T-1\nConfig:Biped\ntechbase:Inner Sphere\n\
mass:50\nengine:200 Fusion Engine\nheat sinks:10 Single\nwalk mp:4\njump mp:0\n\
CT armor:10\n\nRight Arm:\nShoulder\nUpper Arm Actuator\nLarge Re-engineered Laser\n\
Large Re-engineered Laser\nMedium Laser\n-Empty-\n\nCenter Torso:\nFusion Engine\nFusion Engine\n\
Fusion Engine\nGyro\nGyro\nGyro\nGyro\nFusion Engine\nFusion Engine\nFusion Engine\nSmall Laser\n-Empty-\n";

    #[test]
    fn re_engineered_laser_is_not_an_engine_slot() {
        let mut refused = vec![];
        let m = parse_mtf_checked(RE_ENGINEERED_MTF, 0, 0, &mut refused).unwrap();
        assert_eq!(refused, Vec::<String>::new());
        let ra = &m.crits[LOC_RA][..m.crit_counts[LOC_RA] as usize];
        assert!(!ra.iter().any(|c| *c == CritSlot::Engine), "{ra:?}");
        let ct = &m.crits[LOC_CT][..m.crit_counts[LOC_CT] as usize];
        assert_eq!(ct.iter().filter(|c| **c == CritSlot::Engine).count(), 6);
        let mut ws: Vec<_> = m.weapons[..m.num_weapons as usize].iter().map(|w| w.wtype as u8).collect();
        ws.sort();
        assert_eq!(ws, vec![SmallLaser as u8, MediumLaser as u8, LargeReengineeredLaser as u8]);
    }

    #[test]
    fn hunchback_4p_has_standard_lasers() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mm-data/data/mekfiles/meks/3039u/Hunchback HBK-4P.mtf");
        if !p.exists() {
            return;
        }
        let m = parse_mtf_file(&p, 0, 0).unwrap();
        let ws: Vec<_> = m.weapons[..m.num_weapons as usize].iter().map(|w| w.wtype).collect();
        assert_eq!(ws.iter().filter(|w| **w == MediumLaser).count(), 8);
        assert_eq!(ws.iter().filter(|w| **w == SmallLaser).count(), 1);
        assert!(!ws.iter().any(|w| matches!(w, ERMediumLaser | ERSmallLaser)));
    }
}
