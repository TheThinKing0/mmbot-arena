//! The table of every item name and header choice of a unit file, and the units made from it: Inner Sphere and Clan 'Mechs with
//! two or four legs. A name outside the table is refused.
//!
//! `mtf.rs` reads the designs of release 0.1.3 as before. A design that it refuses comes here, and is played once every
//! new item it carries stands in `ADMITTED`.
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::mech::*;
use crate::mtf::location_header;

#[path = "stand_in.rs"]
pub mod stand_in;

/// Items that release 0.1.3 does not play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// Cargo, searchlight and the like: tonnage and a slot that can be hit, no rule.
    CarriedOnly,
    TripleStrengthMyomer,
    XxlEngine,
    HeavyDutyGyro,
    RotaryAutocannon,
    ProtoMechAutocannon,
    AngelEcm,
    StealthArmour,
    /// Null-Signature, Void-Signature and Chameleon systems.
    SignatureSystem,
    RocketLauncher,
    OneShotLauncher,
    Thunderbolt,
    Torpedo,
    MachineGunArray,
    Magshot,
    ErFlamer,
    HeavyFlamer,
    Apollo,
    /// Composite and reinforced structure.
    SpecialStructure,
    /// Reflective, hardened, ferro-lamellor, ballistic-reinforced, impact-resistant, heat-dissipating and anti-penetrative armour.
    SpecialArmour,
    ReactiveArmour,
    CoolantPod,
    RadicalHeatSinks,
    PartialWing,
    SuperCooledMyomer,
    PpcCapacitor,
    LaserAms,
    SilverBulletGauss,
    BombastLaser,
    MPod,
    Rifle,
    ChemicalLaser,
    /// Light and heavy plasma rifles.
    OtherPlasmaRifle,
    ActuatorEnhancement,
    ArmouredComponent,
    HarJel,
    Apds,
    BlueShield,
    Talons,
    Lance,
    Vibroblade,
    Spikes,
    Shield,
    Narc,
    INarc,
    Quad,
    QuadTurret,
    /// Bins that a design file loads with armour-piercing, flak, precision, caseless, inferno, semi-guided or acid rounds.
    SpecialMunition,
    TsempAndTaser,
    ShortRangeEw,
    DroneControl,
    InterfaceCockpit,
    VehicleFlamerGun,
    ExternalArmour,
    DonorSections,
    Patchwork,
    LaserEnhancement,
    C3Sensors,
    RamPlate,
    LocalTurret,
    MekMortar,
    RiscOverride,
    ImprovedAtm,
    MekBWeapons,
    MekBPrimitivePpc,
    MekBPrototypes,
    MekBTools,
    MekBMovement,
    UnloadedWorkGear,
    ExtendedFuelTank,
    AdvancedSinks,
    IndustrialMek,
    ArtilleryCannon,
    ArrowIV,
    PulseModule,
    EmergencyCoolant,
    /// Mine dispenser, grenade launcher, chaff pod, booby trap, bridge layer: carried, never used.
    VehicularGear,
}
/// The items that are played. A lane adds its item here, with its proof, and nowhere else: the bot program asks `unrecorded`.
pub const ADMITTED: &[Item] = &[
    Item::CarriedOnly,
    Item::TripleStrengthMyomer,
    Item::XxlEngine,
    Item::HeavyDutyGyro,
    Item::ProtoMechAutocannon,
    Item::AngelEcm,
    Item::Thunderbolt,
    Item::Torpedo,
    Item::ErFlamer,
    Item::HeavyFlamer,
    Item::Apollo,
    Item::ReactiveArmour,
    Item::PartialWing,
    Item::SuperCooledMyomer,
    Item::Rifle,
    Item::ChemicalLaser,
    Item::OtherPlasmaRifle,
    Item::ActuatorEnhancement,
    Item::Talons,
    // Live snapshots need equipment rows for this group.
    Item::RotaryAutocannon,
    Item::StealthArmour,
    Item::SignatureSystem,
    Item::RocketLauncher,
    Item::OneShotLauncher,
    Item::MachineGunArray,
    Item::Magshot,
    Item::SilverBulletGauss,
    Item::SpecialStructure,
    Item::SpecialArmour,
    Item::CoolantPod,
    Item::RadicalHeatSinks,
    Item::PpcCapacitor,
    Item::LaserAms,
    Item::BombastLaser,
    Item::MPod,
    Item::Apds,
    Item::BlueShield,
    Item::Vibroblade,
    Item::Shield,
    Item::Narc,
    Item::INarc,
    Item::Quad,
    Item::QuadTurret,
    Item::HarJel,
    Item::Lance,
    Item::Spikes,
    Item::SpecialMunition,
    Item::ArmouredComponent,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Played by release 0.1.3.
    Modelled,
    /// Accepted while the item, or both, stand in `ADMITTED`.
    New(Item, Option<Item>),
    Refused(&'static str),
}
use Class::*;

pub(super) const fn new(item: Item) -> Class {
    New(item, None)
}

/// What an item adds to the unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// No slot is recorded: a hit there is rolled again (Core p.94). See `records_nothing`.
    Filler,
    Slot(CritSlot),
    Sink,
    Case,
    CaseII,
    Weapon(WeaponType),
    /// An unprefixed name: the Inner Sphere or the Clan weapon, by the tech base of the chassis.
    ByBase(WeaponType, WeaponType),
    Torpedo(WeaponType),
    Ammo { wtype: WeaponType, shots: u16, torpedo: bool, munition: Munition },
    Ams,
    AmsAmmo(WeaponType),
    /// `PointDefence::kind`, slots.
    Defence(u8, u8),
    /// Place in `Mech::boosters`.
    Booster(usize),
    ImprovedJet,
    PrototypeJet(u8),
    PrototypeSink,
    JumpBooster(u8),
    /// Slots of the suite.
    Ecm(u8),
    AngelEcm,
    /// Range and slots.
    Probe(u8, u8),
    Watchdog,
    EwSuite(bool),
    DroneOs,
    Modular,
    Drape,
    Computer,
    ArtemisIv,
    ArtemisV,
    Apollo,
    Capacitor,
    Melee(MeleeWeapon),
    Claw,
    Talons,
    Spikes,
    Shield(u8),
    System(u16),
    CoolantPod,
    RadicalSink,
    Wing,
    CooledMyomer,
    Aes,
    HarJel(u8),
    EmergencyCoolant,
}

type Table = HashMap<String, (Class, Part)>;

pub(super) struct Builder(Table);
impl Builder {
    /// `names`: lower-case letters and digits, blank-separated. `~x` stands for "isx", `+x` for "clx" and "clanx".
    pub(super) fn add(&mut self, class: Class, names: &str, part: Part) {
        for n in names.split_whitespace() {
            let full = match n.as_bytes()[0] {
                b'~' => vec![format!("is{}", &n[1..])],
                b'+' => vec![format!("cl{}", &n[1..]), format!("clan{}", &n[1..])],
                _ => vec![n.to_string()],
            };
            for f in full {
                assert!(self.0.insert(f.clone(), (class, part)).is_none(), "{f} stands twice in the item table");
            }
        }
    }

    fn weapon(&mut self, class: Class, names: &str, w: WeaponType) {
        self.add(class, names, Part::Weapon(w));
    }

    /// Both spellings of a bin, "IS Ammo X" and "IS X Ammo", for each blank-separated X.
    fn bin(&mut self, class: Class, clan: bool, bases: &str, wtype: WeaponType, shots: u16, torpedo: bool, munition: Munition) {
        let p = if clan { '+' } else { '~' };
        for b in bases.split_whitespace() {
            self.add(class, &format!("{p}ammo{b} {p}{b}ammo"), Part::Ammo { wtype, shots, torpedo, munition });
        }
    }

    fn ammo(&mut self, class: Class, clan: bool, bases: &str, w: WeaponType) {
        self.bin(class, clan, bases, w, w.spec().ammo_per_ton, false, Munition::Standard);
    }

    /// Half-ton and one-ton bins.
    fn gun_ammo(&mut self, class: Class, clan: bool, bases: &str, w: WeaponType) {
        let p = if clan { '+' } else { '~' };
        for b in bases.split_whitespace() {
            for (size, shots) in [("full", w.spec().ammo_per_ton), ("half", w.spec().ammo_per_ton / 2)] {
                let part = Part::Ammo { wtype: w, shots: if shots == 0 { 1 } else { shots }, torpedo: false, munition: Munition::Standard };
                self.add(class, &format!("{p}ammo{b}{size} {p}{b}ammo{size}"), part);
            }
        }
    }
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(build)
}

fn build() -> Table {
    use CritSlot as C;
    use WeaponType::*;
    let mut t = Builder(HashMap::new());
    let b = &mut t;

    for (name, slot) in [
        ("lifesupport", C::LifeSupport), ("sensors", C::Sensors), ("cockpit", C::Cockpit), ("fusionengine", C::Engine),
        ("gyro", C::Gyro), ("shoulder", C::Shoulder), ("upperarmactuator", C::UpperArm), ("lowerarmactuator", C::LowerArm),
        ("handactuator", C::Hand), ("hip", C::Hip), ("upperlegactuator", C::UpperLeg), ("lowerlegactuator", C::LowerLeg),
        ("footactuator", C::Foot), ("jumpjet", C::JumpJet),
    ] {
        b.add(Modelled, name, Part::Slot(slot));
    }
    b.add(Modelled, "~endosteel clanendosteel endosteel ~ferrofibrous clanferrofibrous ferrofibrous", Part::Filler);
    b.add(Modelled, "heatsink doubleheatsink ~doubleheatsink +doubleheatsink", Part::Sink);
    b.add(Modelled, "case ~case +case", Part::Case);
    b.add(Modelled, "~antimissilesystem ~ams +antimissilesystem +ams", Part::Ams);
    b.add(Modelled, "~amsammo", Part::AmsAmmo(ISAMSAmmo));
    b.add(Modelled, "+amsammo", Part::AmsAmmo(ClanAMSAmmo));

    b.add(Modelled, "~c3slaveunit", Part::Slot(C::C3Slave));
    b.add(Modelled, "~c3masterunit ~c3boostedsystemslaveunit ~c3masterboostedsystemunit ~c3iunit clc3slaveunit clc3masterunit",
        Part::Slot(C::C3));
    b.add(Modelled, "~antipersonnelpod ~bpod", Part::Slot(C::AntiPersonnelPod));
    b.add(Modelled, "~lightferrofibrous ~heavyferrofibrous ~endocomposite clanendocomposite", Part::Filler);
    // Items without a Core rule that do nothing in ordinary gravity, air and daylight.
    let carried = new(Item::CarriedOnly);
    b.add(carried, "+antipersonnelpod +bpod", Part::Slot(C::AntiPersonnelPod));
    b.add(carried, "~ferrofibrousprototype ~endosteelprototype", Part::Filler);
    b.add(carried, "~c3emergencymaster environmentalsealingmech umu cargo cargocontainer10tons liquidstorage ~mass \
        searchlight lifthoistarrestinghoist communicationsequipment remotesensordispenser ~collapsiblecommandmodule \
        ~groundmobilehpg ~reconcamera paramedicequipment mechsprayer ejectionseatindustrialmech \
        ~remotedronecommandconsole", Part::Slot(C::Inert));
    crate::mek_coverage_a::register_slots(b);

    for (names, w) in [
        ("smalllaser ~smalllaser", SmallLaser), ("mediumlaser ~mediumlaser", MediumLaser),
        ("largelaser ~largelaser", LargeLaser), ("~ersmalllaser", ERSmallLaser), ("~ermediumlaser", ERMediumLaser),
        ("~erlargelaser", ERLargeLaser), ("~smallpulselaser", SmallPulseLaser), ("~mediumpulselaser", MediumPulseLaser),
        ("~largepulselaser", LargePulseLaser), ("ppc ~ppc", PPC), ("~erppc", ERPPC), ("lightppc ~lightppc ~lppc", LightPPC),
        ("heavyppc ~heavyppc ~hppc", HeavyPPC), ("~flamer", Flamer), ("+ersmalllaser", ClanERSmallLaser),
        ("+ermediumlaser", ClanERMediumLaser), ("+erlargelaser", ClanERLargeLaser), ("+ermicrolaser", ClanERMicroLaser),
        ("+micropulselaser", ClanMicroPulseLaser), ("+smallpulselaser", ClanSmallPulseLaser),
        ("+mediumpulselaser", ClanMediumPulseLaser), ("+largepulselaser", ClanLargePulseLaser),
        ("+heavysmalllaser +smallheavylaser", ClanHeavySmallLaser), ("+heavymediumlaser +mediumheavylaser", ClanHeavyMediumLaser),
        ("+heavylargelaser +largeheavylaser", ClanHeavyLargeLaser), ("+erppc", ClanERPPC), ("+flamer", ClanFlamer),
        ("~machinegun ~mg", MachineGun), ("+machinegun +mg", ClanMG), ("~gaussrifle", GaussRifle),
        ("~lightgaussrifle", LightGaussRifle), ("~heavygaussrifle", HeavyGaussRifle), ("+gaussrifle", ClanGaussRifle),
        ("+apgaussrifle", ClanAPGauss), ("~tag +tag", TAG),
    ] {
        b.weapon(Modelled, names, w);
    }
    b.add(Modelled, "flamer", Part::ByBase(Flamer, ClanFlamer));
    b.add(Modelled, "machinegun", Part::ByBase(MachineGun, ClanMG));
    for (n, ac, uac, clan) in [(2, AC2, UAC2, ClanUAC2), (5, AC5, UAC5, ClanUAC5), (10, AC10, UAC10, ClanUAC10), (20, AC20, UAC20, ClanUAC20)] {
        b.weapon(Modelled, &format!("autocannon{n} ~autocannon{n} ac{n} ~ac{n}"), ac);
        b.weapon(Modelled, &format!("~ultraac{n}"), uac);
        b.weapon(Modelled, &format!("+ultraac{n}"), clan);
        b.ammo(Modelled, false, &format!("ac{n} autocannon{n}"), ac);
        b.ammo(Modelled, false, &format!("ultraac{n}"), uac);
        b.ammo(Modelled, true, &format!("ultraac{n}"), clan);
    }
    for (n, is, clan) in [(5, LRM5, ClanLRM5), (10, LRM10, ClanLRM10), (15, LRM15, ClanLRM15), (20, LRM20, ClanLRM20)] {
        launcher(b, &format!("lrm{n}"), &format!("lrt{n} lrtorpedo{n}"), is, clan);
    }
    for (n, is, clan) in [(2, SRM2, ClanSRM2), (4, SRM4, ClanSRM4), (6, SRM6, ClanSRM6)] {
        launcher(b, &format!("srm{n}"), &format!("srt{n} srtorpedo{n}"), is, clan);
    }
    for (n, is, clan) in [(2, StreakSRM2, ClanStreakSRM2), (4, StreakSRM4, ClanStreakSRM4), (6, StreakSRM6, ClanStreakSRM6)] {
        b.weapon(Modelled, &format!("~streaksrm{n}"), is);
        b.weapon(Modelled, &format!("+streaksrm{n}"), clan);
        b.ammo(Modelled, false, &format!("streaksrm{n}"), is);
        b.ammo(Modelled, true, &format!("streaksrm{n}"), clan);
    }
    for (n, w) in [(10, MRM10), (20, MRM20), (30, MRM30), (40, MRM40)] {
        b.weapon(Modelled, &format!("mrm{n} ~mrm{n}"), w);
        b.ammo(Modelled, false, &format!("mrm{n}"), w);
    }
    b.gun_ammo(Modelled, false, "mg machinegun", MachineGun);
    b.gun_ammo(Modelled, true, "mg machinegun", ClanMG);
    b.ammo(Modelled, false, "gauss gaussrifle", GaussRifle);
    b.ammo(Modelled, false, "lightgauss lightgaussrifle", LightGaussRifle);
    b.ammo(Modelled, false, "heavygauss heavygaussrifle", HeavyGaussRifle);
    b.ammo(Modelled, true, "gauss gaussrifle", ClanGaussRifle);
    b.ammo(Modelled, true, "apgauss apgaussrifle", ClanAPGauss);

    b.add(Modelled, "~masc +masc", Part::Booster(0));
    b.add(Modelled, "supercharger", Part::Booster(1));

    b.add(Modelled, "~guardianecmsuite ~guardianecm", Part::Ecm(2));
    b.add(Modelled, "+ecmsuite", Part::Ecm(1));
    b.add(new(Item::AngelEcm), "~angelecmsuite ~angelecm +angelecmsuite +angelecm", Part::AngelEcm);
    b.add(Modelled, "watchdogecmsuite watchdogecm clwatchdogecm", Part::Watchdog);
    // The Beagle probe has two slots in the unit files, one in Core's table.
    b.add(Modelled, "+lightactiveprobe", Part::Probe(3, 1));
    b.add(Modelled, "beagleactiveprobe ~beagleactiveprobe", Part::Probe(4, 2));
    b.add(Modelled, "+activeprobe", Part::Probe(5, 1));
    b.add(Modelled, "bloodhoundactiveprobe ~bloodhoundactiveprobe", Part::Probe(crate::probe::BLOODHOUND, 3));

    b.add(Modelled, "~artemisiv clartemisiv", Part::ArtemisIv);
    b.add(Modelled, "clartemisv", Part::ArtemisV);
    // A bin's type is its load: see loads.rs.
    for (n, loads) in [(3, [ATM3, ATM3ER, ATM3HE]), (6, [ATM6, ATM6ER, ATM6HE]), (9, [ATM9, ATM9ER, ATM9HE]), (12, [ATM12, ATM12ER, ATM12HE])] {
        b.weapon(Modelled, &format!("+atm{n}"), loads[0]);
        for (load, w) in ["", "er", "he"].into_iter().zip(loads) {
            b.bin(Modelled, true, &format!("atm{n}{load}"), w, w.spec().ammo_per_ton, false, Munition::Standard);
        }
    }
    for (n, lrm, srm) in [(3, MML3, MML3SRM), (5, MML5, MML5SRM), (7, MML7, MML7SRM), (9, MML9, MML9SRM)] {
        b.weapon(Modelled, &format!("~mml{n}"), lrm);
        b.ammo(Modelled, false, &format!("mml{n}lrm"), lrm);
        b.ammo(Modelled, false, &format!("mml{n}srm"), srm);
    }

    b.add(Modelled, "~targetingcomputer +targetingcomputer", Part::Computer);

    for (n, is, clan) in [(2, [LB2XSlug, LB2X], [ClanLB2XSlug, ClanLB2X]), (5, [LB5XSlug, LB5X], [ClanLB5XSlug, ClanLB5X]),
        (10, [LB10XSlug, LB10X], [ClanLB10XSlug, ClanLB10X]), (20, [LB20XSlug, LB20X], [ClanLB20XSlug, ClanLB20X])] {
        for (is_clan, p, [slug, cluster]) in [(false, '~', is), (true, '+', clan)] {
            b.weapon(Modelled, &format!("{p}lbxac{n} {p}lb{n}xac"), slug);
            b.ammo(Modelled, is_clan, &format!("lb{n}xac"), slug);
            b.bin(Modelled, is_clan, &format!("lb{n}xcluster"), cluster, cluster.spec().ammo_per_ton, false, Munition::Cluster);
        }
    }
    let rotary = new(Item::RotaryAutocannon);
    for (n, is, clan, light) in [(2, RAC2, ClanRAC2, LightAC2), (5, RAC5, ClanRAC5, LightAC5)] {
        b.weapon(rotary, &format!("~rotaryac{n} ~rac{n}"), is);
        b.weapon(rotary, &format!("+rotaryac{n} +rac{n}"), clan);
        b.ammo(rotary, false, &format!("rotaryac{n}"), is);
        b.ammo(rotary, true, &format!("rotaryac{n}"), clan);
        b.weapon(Modelled, &format!("lightautocannon{n} ~lightautocannon{n} ~lac{n} lac{n}"), light);
        b.ammo(Modelled, false, &format!("lac{n} lightautocannon{n}"), light);
    }
    for (n, w) in [(2, ProtoAC2), (4, ProtoAC4), (8, ProtoAC8)] {
        b.weapon(new(Item::ProtoMechAutocannon), &format!("+protomechac{n}"), w);
        b.ammo(new(Item::ProtoMechAutocannon), true, &format!("protomechac{n}"), w);
    }

    b.add(Modelled, "improvedjumpjet", Part::ImprovedJet);
    b.add(new(Item::TripleStrengthMyomer), "triplestrengthmyomer", Part::Filler);
    b.add(Modelled, "~caseii +caseii", Part::CaseII);

    for (names, w) in [("hatchet", MeleeWeapon::Hatchet), ("sword", MeleeWeapon::Sword), ("mace", MeleeWeapon::Mace),
        ("retractableblade", MeleeWeapon::RetractableBlade)] {
        b.add(Modelled, names, Part::Melee(w));
    }
    b.add(new(Item::Lance), "~lance lance", Part::Melee(MeleeWeapon::Lance));
    b.add(Modelled, "~claw clclaw", Part::Claw);
    b.add(new(Item::Talons), "talons", Part::Talons);
    for (size, w) in [("small", MeleeWeapon::VibroSmall), ("medium", MeleeWeapon::VibroMedium), ("large", MeleeWeapon::VibroLarge)] {
        b.add(new(Item::Vibroblade), &format!("~{size}vibroblade {size}vibroblade"), Part::Melee(w));
    }
    b.add(new(Item::Spikes), "spikes", Part::Spikes);
    for (k, size) in ["small", "medium", "large"].into_iter().enumerate() {
        b.add(new(Item::Shield), &format!("~{size}shield {size}shield"), Part::Shield(k as u8 + 1));
    }

    for (item, names, w) in [
        (None, "~snppc snubnoseppc ~snubnosedppc", SnubNosePPC), (None, "binarylaserblazercannon ~blazer ~binarylasercannon", Blazer),
        (Some(Item::ErFlamer), "erflamer ~erflamer +erflamer", ERFlamer),
        (Some(Item::HeavyFlamer), "heavyflamer ~heavyflamer +heavyflamer", HeavyFlamer),
        (None, "lightmachinegun ~lightmachinegun ~lightmg +lightmachinegun +lightmg", LightMG),
        (None, "heavymachinegun ~heavymachinegun ~heavymg +heavymachinegun +heavymg", HeavyMG),
        (Some(Item::MachineGunArray), "~lmga +lmga ~lightmachinegunarray +lightmachinegunarray", LightMGArray),
        (Some(Item::MachineGunArray), "~mga +mga ~machinegunarray +machinegunarray", MGArray),
        (Some(Item::MachineGunArray), "~hmga +hmga ~heavymachinegunarray +heavymachinegunarray", HeavyMGArray),
        (None, "~improvedheavygaussrifle", ImprovedHeavyGaussRifle), (Some(Item::Magshot), "~magshotgr", Magshot),
        (None, "+ersmallpulselaser +erpulsesmalllaser", ClanERSmallPulseLaser),
        (None, "+ermediumpulselaser +erpulsemediumlaser", ClanERMediumPulseLaser),
        (None, "+erlargepulselaser +erpulselargelaser", ClanERLargePulseLaser),
        (None, "~smallxpulselaser ~xpulsesmalllaser", SmallXPulseLaser), (None, "~mediumxpulselaser ~xpulsemediumlaser", MediumXPulseLaser),
        (None, "~largexpulselaser ~xpulselargelaser", LargeXPulseLaser),
        (None, "smallreengineeredlaser ~smallreengineeredlaser", SmallReengineeredLaser),
        (None, "mediumreengineeredlaser ~mediumreengineeredlaser", MediumReengineeredLaser),
        (None, "largereengineeredlaser ~largereengineeredlaser", LargeReengineeredLaser),
        (None, "+improvedsmallheavylaser +improvedheavysmalllaser", ClanImprovedHeavySmallLaser),
        (None, "+improvedmediumheavylaser +improvedheavymediumlaser", ClanImprovedHeavyMediumLaser),
        (None, "+improvedheavylargelaser +improvedlargeheavylaser", ClanImprovedHeavyLargeLaser),
        (Some(Item::RocketLauncher), "rl10 ~rl10 rocketlauncher10 ~rocketlauncher10", RocketLauncher10),
        (Some(Item::RocketLauncher), "rl15 ~rl15 rocketlauncher15 ~rocketlauncher15", RocketLauncher15),
        (Some(Item::RocketLauncher), "rl20 ~rl20 rocketlauncher20 ~rocketlauncher20", RocketLauncher20),
        (None, "~smallvsplaser", SmallVSPLaser), (None, "~mediumvsplaser", MediumVSPLaser), (None, "~largevsplaser", LargeVSPLaser),
        (Some(Item::BombastLaser), "bombastlaser ~bombastlaser", BombastLaser), (Some(Item::MPod), "~mpod", MPod),
        (None, "+lighttag", LightTAG),
    ] {
        b.weapon(item.map_or(Modelled, new), names, w);
    }
    let (torpedo, thunderbolt) = (new(Item::Torpedo), new(Item::Thunderbolt));
    for (n, nlrm, elrm, streak, tbolt) in [
        (5, EnhancedLRM5, ExtendedLRM5, ClanStreakLRM5, Thunderbolt5), (10, EnhancedLRM10, ExtendedLRM10, ClanStreakLRM10, Thunderbolt10),
        (15, EnhancedLRM15, ExtendedLRM15, ClanStreakLRM15, Thunderbolt15), (20, EnhancedLRM20, ExtendedLRM20, ClanStreakLRM20, Thunderbolt20),
    ] {
        b.weapon(Modelled, &format!("enhancedlrm{n} ~enhancedlrm{n}"), nlrm);
        b.ammo(Modelled, false, &format!("enhancedlrm{n}"), nlrm);
        b.add(torpedo, &format!("enhancedlrt{n} ~enhancedlrt{n}"), Part::Torpedo(nlrm));
        b.bin(torpedo, false, &format!("enhancedlrt{n}"), nlrm, nlrm.spec().ammo_per_ton, true, Munition::Standard);
        b.weapon(Modelled, &format!("extendedlrm{n} ~extendedlrm{n}"), elrm);
        b.ammo(Modelled, false, &format!("extendedlrm{n}"), elrm);
        b.weapon(Modelled, &format!("+streaklrm{n}"), streak);
        b.ammo(Modelled, true, &format!("streaklrm{n}"), streak);
        b.weapon(thunderbolt, &format!("thunderbolt{n} ~thunderbolt{n}"), tbolt);
        b.ammo(thunderbolt, false, &format!("thunderbolt{n}"), tbolt);
    }
    for (clan, w) in [(false, ArrowIV), (true, ClanArrowIV)] {
        let class = new(Item::ArrowIV);
        b.weapon(class, if clan { "+arrowiv" } else { "~arrowiv" }, w);
        for (suffix, kind) in [("", Munition::Standard), ("homing", Munition::Homing),
                               ("fascam", Munition::ThunderIv), ("thunder", Munition::ThunderIv),
                               ("thunderfascam", Munition::ThunderIv), // MegaMek writes Thunder (FASCAM)
                               ("smoke", Munition::SmokeIv), ("infernoiv", Munition::InfernoIv)] {
            if kind != Munition::ThunderIv && !crate::arrow6::load(kind) { continue; }
            b.bin(class, clan, &format!("arrowiv{suffix}"), w, 5, false, kind);
        }
    }
    for (name, weapon) in [("thumpercannon", ThumperCannon), ("snipercannon", SniperCannon), ("longtomcannon", LongTomCannon)] {
        // Core p.248 has a single row for both tech bases. Do not match the field pieces.
        let long = name.replace("cannon", "artillerycannon");
        b.weapon(new(Item::ArtilleryCannon), &format!("~{name} +{name} ~{long} +{long}"), weapon);
        for clan in [false, true] {
            b.ammo(new(Item::ArtilleryCannon), clan, &format!("{name} {long}"), weapon);
        }
    }
    b.add(new(Item::Apollo), "~apollo", Part::Apollo);
    for clan in [false, true] {
        b.gun_ammo(Modelled, clan, "lightmachinegun lightmg", LightMG);
        b.gun_ammo(Modelled, clan, "heavymachinegun heavymg", HeavyMG);
        b.ammo(new(Item::HeavyFlamer), clan, "heavyflamer", HeavyFlamer);
    }
    b.ammo(Modelled, false, "improvedheavygauss improvedheavygaussrifle", ImprovedHeavyGaussRifle);
    b.ammo(new(Item::Magshot), false, "magshotgr", Magshot);

    for (n, w) in [(20, HAG20), (30, HAG30), (40, HAG40)] {
        b.weapon(Modelled, &format!("+hag{n}"), w);
        let part = Part::Ammo { wtype: w, shots: w.spec().ammo_per_ton, torpedo: false, munition: Munition::Standard };
        b.add(Modelled, &format!("hyperassaultgaussrifle{n}ammo"), part);
    }
    for (item, names, bins, clan, w) in [
        (None, "~plasmarifle", "plasmarifle", false, PlasmaRifle), (None, "+plasmacannon", "plasmacannon", true, ClanPlasmaCannon),
        (Some(Item::OtherPlasmaRifle), "~lightplasmarifle", "lightplasmarifle", false, LightPlasmaRifle),
        (Some(Item::OtherPlasmaRifle), "~heavyplasmarifle", "heavyplasmarifle", false, HeavyPlasmaRifle),
        (Some(Item::Rifle), "~lightrifle riflecannonlight", "lightrifle", false, LightRifle),
        (Some(Item::Rifle), "~mediumrifle riflecannonmedium", "mediumrifle", false, MediumRifle),
        (Some(Item::Rifle), "~heavyrifle riflecannonheavy", "heavyrifle", false, HeavyRifle),
        (Some(Item::ChemicalLaser), "+smallchemicallaser +smallchemlaser", "smallchemlaser", true, ClanChemicalSmallLaser),
        (Some(Item::ChemicalLaser), "+mediumchemicallaser +mediumchemlaser", "mediumchemlaser", true, ClanChemicalMediumLaser),
        (Some(Item::ChemicalLaser), "+largechemicallaser +largechemlaser", "largechemlaser", true, ClanChemicalLargeLaser),
        (Some(Item::SilverBulletGauss), "~sbgr ~silverbulletgaussrifle", "sbgaussrifle silverbulletgauss", false, SilverBulletGauss),
    ] {
        let class = item.map_or(Modelled, new);
        b.weapon(class, names, w);
        b.ammo(class, clan, bins, w);
    }
    b.add(new(Item::SilverBulletGauss), "silverbulletgaussammo", Part::Ammo {
        wtype: SilverBulletGauss, shots: SilverBulletGauss.spec().ammo_per_ton, torpedo: false, munition: Munition::Standard });
    b.add(new(Item::PpcCapacitor), "ppccapacitor ~ppccapacitor clppccapacitor", Part::Capacitor);
    b.add(new(Item::LaserAms), "~laserantimissilesystem", Part::Defence(2, 2));
    b.add(new(Item::LaserAms), "+laserantimissilesystem", Part::Defence(3, 1));

    b.weapon(new(Item::Narc), "~narcbeacon ~narc", NarcBeacon);
    b.weapon(new(Item::Narc), "+narcbeacon +narc", ClanNarcBeacon);
    b.weapon(new(Item::INarc), "~improvednarc ~inarc", INarcBeacon);
    for (item, names, wtype, munition) in [
        (Item::Narc, "~narcpods", NarcBeacon, Munition::Standard), (Item::Narc, "~narcexplosivepods", NarcBeacon, Munition::NarcExplosive),
        (Item::Narc, "clnarcpods clannarcpods", ClanNarcBeacon, Munition::Standard), (Item::INarc, "~inarcpods", INarcBeacon, Munition::Standard),
        (Item::INarc, "~inarcexplosivepods", INarcBeacon, Munition::NarcExplosive), (Item::INarc, "~inarcecmpods", INarcBeacon, Munition::NarcEcm),
        (Item::INarc, "~inarchaywirepods", INarcBeacon, Munition::NarcHaywire),
        (Item::INarc, "~inarcnemesispods", INarcBeacon, Munition::NarcNemesis),
    ] {
        b.add(new(item), names, Part::Ammo { wtype, shots: wtype.spec().ammo_per_ton, torpedo: false, munition });
    }

    b.add(new(Item::StealthArmour), "~stealth", Part::Filler);
    b.add(new(Item::SignatureSystem), "meknullsignaturesystem nullsignaturesystem", Part::System(SYS_NULL));
    b.add(new(Item::SignatureSystem), "mekvoidsignaturesystem voidsignaturesystem", Part::System(SYS_VOID));
    b.add(new(Item::SignatureSystem), "chameleonlightpolarizationshield", Part::System(SYS_CHAMELEON));
    b.add(new(Item::BlueShield), "blueshieldparticlefielddamper", Part::System(SYS_BLUE_SHIELD));
    b.add(new(Item::SpecialArmour), "~reflective clanreflective ~ballisticreinforced ~antipenetrativeablation ~heatdissipating \
        ~impactresistant clanferrolamellor", Part::Filler);
    b.add(new(Item::ReactiveArmour), "~reactive clanreactive", Part::Slot(C::Reactive));
    b.add(new(Item::CoolantPod), "coolantpod", Part::CoolantPod);
    b.add(new(Item::RadicalHeatSinks), "radicalheatsinksystem", Part::RadicalSink);
    b.add(new(Item::PartialWing), "~partialwing +partialwing", Part::Wing);
    b.add(new(Item::SuperCooledMyomer), "~supercooledmyomer", Part::CooledMyomer);
    b.add(new(Item::ActuatorEnhancement), "~aes claes", Part::Aes);
    b.add(new(Item::HarJel), "~harjel clanharjel", Part::HarJel(1));
    b.add(new(Item::HarJel), "harjelrepairsystemsharjelii", Part::HarJel(2));
    b.add(new(Item::HarJel), "harjelrepairsystemsharjeliii", Part::HarJel(3));
    b.add(new(Item::Apds), "~apds", Part::Defence(1, 2));
    b.ammo(new(Item::Apds), false, "apds", APDSAmmo);
    b.add(new(Item::QuadTurret), "~quadturret clquadturret", Part::Slot(C::QuadTurret));
    if crate::mek_c::enabled() {
        b.add(new(Item::ShortRangeEw), "novacews clncews", Part::EwSuite(true));
        b.add(new(Item::ShortRangeEw), "~electronicwarfareequipment", Part::EwSuite(false));
        b.add(new(Item::DroneControl), "~droneoperatingsystem cldroneoperatingsystem", Part::DroneOs);
        b.add(new(Item::LaserEnhancement), "~laserinsulator", Part::Slot(C::Insulator(u8::MAX)));
        b.weapon(new(Item::LaserEnhancement), "~rischyperlaser", RiscHyperLaser);
        // MiscType.createRISCViralJammerDecoy has no game rules.
        b.add(new(Item::CarriedOnly), "riscviraljammerdecoy", Part::Slot(C::Inert));
        b.weapon(new(Item::C3Sensors), "~c3remotesensorlauncher", C3RemoteSensor);
        b.add(new(Item::C3Sensors), "~c3sensors", Part::Ammo {
            wtype: C3RemoteSensor, shots: 4, torpedo: false, munition: Munition::Standard,
        });
        let flamer = new(Item::VehicleFlamerGun);
        b.weapon(flamer, "flamervehicle vehicleflamer ~vehicleflamer +vehicleflamer", VehicleFlamer);
        b.ammo(flamer, false, "vehicleflamer", VehicleFlamer);
        b.ammo(flamer, true, "vehicleflamer", VehicleFlamer);
        b.add(new(Item::ExternalArmour), "~modulararmor +modulararmor", Part::Modular);
        b.add(new(Item::ExternalArmour), "chaindrapecape", Part::Drape);
        b.add(new(Item::RamPlate), "ramplate", Part::Slot(C::RamPlate));
        b.add(new(Item::LocalTurret), "~headturret clheadturret", Part::Slot(C::HeadTurret));
        b.add(new(Item::LocalTurret), "~shoulderturret clshoulderturret", Part::Slot(C::ShoulderTurret));
        for (rack, wt) in [(4, ClanMortar4), (8, ClanMortar8)] {
            b.weapon(new(Item::MekMortar), &format!("+mechmortar{rack}"), wt);
            for (kind, munition) in crate::mek_mortars::LOADS {
                b.add(new(Item::MekMortar), &format!("+ammo{kind}mortar{rack}"), Part::Ammo {
                    wtype: wt, shots: wt.spec().ammo_per_ton, torpedo: false, munition,
                });
            }
        }
        for (rack, wt) in [(3, IATM3), (6, IATM6), (9, IATM9), (12, IATM12)] {
            b.weapon(new(Item::ImprovedAtm), &format!("+iatm{rack}"), wt);
            for (&load, suffix) in wt.loads().iter().zip(["", "er", "he"]) {
                b.add(new(Item::ImprovedAtm), &format!("+ammoiatm{rack}{suffix} +iatm{rack}ammo{suffix}"), Part::Ammo {
                    wtype: load, shots: load.spec().ammo_per_ton, torpedo: false, munition: Munition::Standard,
                });
            }
        }
        let emp = new(Item::TsempAndTaser);
        b.weapon(emp, "tsempcannon ~tsempcannon", Tsemp);
        b.weapon(emp, "tsemponeshot ~tsempos", TsempOneShot);
        b.weapon(emp, "tsemprepeatingcannon ~tsemprepeating", TsempRepeating);
        b.weapon(emp, "mektaser ~mektaser ~battlemechtaser", MekTaser);
        b.add(emp, "taserammo mektaserammo", Part::Ammo {
            wtype: MekTaser, shots: MekTaser.spec().ammo_per_ton, torpedo: false, munition: Munition::Standard,
        });
    }
    if crate::mek_group_d::enabled() { crate::mek_group_d::register(b); }
    let mek_b = new(Item::MekBWeapons);
    for (names, weapon) in [
        ("improvedlargelaser implargelaser", ImprovedLargeLaser),
        ("lightblazer islightblazerr", LightBlazer),
        ("enhancedppc clwerppc wolverineerppc iseherppc", EnhancedPPC),
        ("improvedlrm15 +improvedlrm15 +implrm15", ImprovedLRM15),
        ("improvedlrm20 +improvedlrm20 +implrm20", ImprovedLRM20),
        ("improvedsrm6 +improvedsrm6", ImprovedSRM6),
        ("improvedautocannon5 climpac5", ImprovedAC5),
        ("improvedgaussrifle climpgaussrifle", ImprovedGauss),
        ("hypervelocityautocannon10 ishvac10 ishypervelocityautocannon10 hvac10", Hvac10),
    ] {
        b.weapon(mek_b, names, weapon);
    }
    for (names, wtype) in [
        ("clanimprovedlrm15ammo", ImprovedLRM15),
        ("clanimprovedlrm20ammo", ImprovedLRM20),
        ("climpammosrm6", ImprovedSRM6),
        ("climpammoac5", ImprovedAC5),
        ("climpgaussammo", ImprovedGauss),
        ("isammohvac10 ishvac10ammo ishypervelocityautocannon10ammo hypervelocityac10ammo", Hvac10),
    ] {
        b.add(mek_b, names, Part::Ammo { wtype, shots: wtype.spec().ammo_per_ton, torpedo: false, munition: Munition::Standard });
    }
    b.weapon(new(Item::MekBPrimitivePpc), "primitiveprototypeppc particlecannonprimitive isppcp", PrimitivePPC);
    let movement = new(Item::MekBMovement);
    b.add(movement, "industrialtriplestrengthmyomer industrialtsm isindustrialtsm", Part::Filler);
    b.add(movement, "tracks", Part::Slot(C::Track));
    b.add(movement, "mechanicaljumpbooster", Part::JumpBooster(0));
    let tools = new(Item::MekBTools);
    for (name, tool) in [
        ("chainsaw", MeleeWeapon::Chainsaw), ("dualsaw", MeleeWeapon::DualSaw),
        ("miningdrill", MeleeWeapon::MiningDrill), ("spotwelder", MeleeWeapon::SpotWelder),
        ("rockcutter", MeleeWeapon::RockCutter), ("combine", MeleeWeapon::Combine),
        ("heavydutypiledriver", MeleeWeapon::PileDriver), ("backhoe", MeleeWeapon::Backhoe),
        ("iswreckingball", MeleeWeapon::WreckingBall), ("isflail", MeleeWeapon::Flail),
        ("chainwhip", MeleeWeapon::ChainWhip),
    ] {
        b.add(tools, name, Part::Melee(tool));
    }
    b.add(tools, "salvagearm", Part::Slot(C::Inert));
    b.weapon(tools, "isfluidgun", FluidGun);
    b.ammo(tools, false, "fluidgun", FluidGun);
    b.add(tools, "coolantfluidgunammo iscoolantfluidgunammo", Part::Ammo {
        wtype: FluidGun, shots: 20, torpedo: false, munition: Munition::FluidCoolant,
    });
    b.weapon(tools, "nailrivetgun isnailrivetgun clnailrivetgun", NailRivet);
    b.gun_ammo(tools, false, "nailrivet", NailRivet);
    let prototypes = new(Item::MekBPrototypes);
    for (name, weapon) in [
        ("autocannon10primitive", PrimitiveAC10),
        ("isgaussrifleprototype", PrototypeGauss),
        ("islbxac10prototype", PrototypeLB10XSlug),
        ("clultraac10prototype", PrototypeUltra10),
        ("clstreaksrm4prototype", PrototypeStreak4),
        ("clstreaksrm6prototype", PrototypeStreak6),
        ("clermediumlaserprototype", PrototypeClanERMedium),
        ("clersmalllaserprototype", PrototypeClanERSmall),
        ("iserlargelaserprototype", PrototypeERLarge),
        ("ismediumpulselaserprototype", PrototypeMediumPulse),
        ("clrocketlauncher10prototype", PrototypeRL10),
        ("clrocketlauncher15prototype", PrototypeRL15),
        ("rocketlauncher20prototype", PrototypeRL20),
    ] {
        b.weapon(prototypes, name, weapon);
    }
    b.add(prototypes, "isammoac10primitive", Part::Ammo {
        wtype: PrimitiveAC10, shots: 8, torpedo: false, munition: Munition::Standard,
    });
    b.add(prototypes, "isprototypejumpjet", Part::PrototypeJet(1));
    b.add(prototypes, "isprototypeimprovedjumpjet", Part::PrototypeJet(2));
    b.add(prototypes, "isdoubleheatsinkprototype", Part::PrototypeSink);
    t.0
}

fn launcher(b: &mut Builder, name: &str, torpedoes: &str, is: WeaponType, clan: WeaponType) {
    let torpedo = new(Item::Torpedo);
    b.add(Modelled, name, Part::ByBase(is, clan));
    for (is_clan, p, w) in [(false, '~', is), (true, '+', clan)] {
        b.weapon(Modelled, &format!("{p}{name}"), w);
        b.ammo(Modelled, is_clan, name, w);
        for t in torpedoes.split_whitespace() {
            b.add(torpedo, &format!("{p}{t}"), Part::Torpedo(w));
            b.bin(torpedo, is_clan, t, w, w.spec().ammo_per_ton, true, Munition::Standard);
        }
    }
    b.add(torpedo, torpedoes, Part::Torpedo(is));
}

/// Why a name outside the table is refused. The patterns only name the reason, so they may be loose.
fn family(name: &str) -> &'static str {
    for (patterns, why) in [
        ("iatm", "improved ATM (not Core)"),
        ("novacews", "Nova CEWS (not Core)"),
        ("prototype primitive", "prototype equipment (not Core)"),
        ("hvac hypervelocity", "hyper-velocity autocannon (not Core)"),
        ("arrowiv thumper sniper longtom", "artillery"),
        ("improvedlargelaser improvedgauss improvedlrm improvedsrm improvedautocannon climp", "improved Clan weapon (not Core)"),
        ("lightblazer", "Light Blazer (not Core)"),
        ("werppc", "enhanced ER PPC (not Core)"),
        ("vehicle vehicular", "vehicle weapon (not Core)"),
        ("mortar", "'Mech mortar (not Core)"),
        ("taser tsemp", "taser or TSEMP (not Core)"),
        ("risc laserinsulator", "RISC item or laser insulator (not Core)"),
        ("electronicwarfare", "EW equipment (not Core)"),
        ("laserheatsink compactheatsink", "laser or compact heat sinks (not Core)"),
        ("backhoe chainsaw dualsaw combine piledriver rockcutter miningdrill salvagearm spotwelder wreckingball chainwhip \
          flail nailrivet dumper", "industrial tool (not Core)"),
        ("industrialtriplestrength", "industrial myomer (not Core)"),
        ("thunder", "mine-laying munition"),
        ("boobytrap chaffpod chaindrape modulararmor droneoperating c3 jumpbooster bombbay avionics landinggear \
          conversiongear quadveewheels fueltank tracks shoulderturret headturret smartrobotic fluid minedispenser \
          grenadelauncher bridgelayer ramplate", "non-Core equipment"),
    ] {
        if patterns.split_whitespace().any(|p| name.contains(p)) {
            return why;
        }
    }
    "unknown item"
}

impl Part {
    /// The slot stays `CritSlot::Empty` in the unit.
    fn records_nothing(self) -> bool {
        matches!(self, Part::Filler | Part::Case | Part::CaseII)
    }
}

struct Line {
    class: Class,
    part: Part,
    rear: bool,
    turret: bool,
    armored: bool,
    /// `MOUNT_ONE_SHOT`, `MOUNT_IMPROVED_ONE_SHOT` or 0.
    one_shot: u16,
}

/// The weapon a line of a design file names, whether or not it is admitted.
#[cfg(test)]
pub(crate) fn gun_named(raw: &str, clan: bool) -> Option<WeaponType> {
    match lookup(raw).part {
        Part::Weapon(w) => Some(w),
        Part::ByBase(is, clans) => Some(if clan { clans } else { is }),
        _ => None,
    }
}

fn lookup(raw: &str) -> Line {
    lookup_for_admission(raw, None)
}

fn lookup_for_admission(raw: &str, items: Option<&[Item]>) -> Line {
    let mut text = raw.trim().to_lowercase();
    let mut item = Line { class: Modelled, part: Part::Filler, rear: false, turret: false, armored: false, one_shot: 0 };
    if text.contains('|') {
        item.class = Refused("two items in one slot (superheavy)");
        return item;
    }
    let mut tag = |t: &str| {
        let found = text.contains(t);
        text = text.replace(t, "");
        found
    };
    tag("(omnipod)");
    tag("(split)");
    tag("(c)");
    tag("(clan)");
    item.rear = tag("(r)");
    item.turret = tag("(t)");
    item.armored = tag("(armored)");
    if tag("(os)") {
        item.one_shot = MOUNT_ONE_SHOT;
    }
    if tag("(ios)") | tag("(i-os)") {
        item.one_shot = MOUNT_IMPROVED_ONE_SHOT;
    }
    let size = text.split_once(":size:").and_then(|(_, value)| {
        value.trim().strip_suffix(".0").unwrap_or(value.trim()).parse::<u8>().ok()
    });
    if let Some(i) = text.find(":size:") { text.truncate(i); }
    let name: String = text.chars().filter(char::is_ascii_alphanumeric).collect();
    let mut found = table().get(&name).copied();
    if found.is_none() {
        let short = name.strip_suffix("ios").map(|n| (n, MOUNT_IMPROVED_ONE_SHOT))
            .or_else(|| name.strip_suffix("os").map(|n| (n, MOUNT_ONE_SHOT)));
        if let Some((n, flag)) = short.filter(|_| item.one_shot == 0) {
            found = table().get(n).copied().filter(|f| matches!(f.1, Part::Weapon(_) | Part::ByBase(..) | Part::Torpedo(_)));
            item.one_shot = flag;
        } else {
            found = munition_bin(&name);
        }
    }
    let Some((class, part)) = found.filter(|(class, _)| match class {
        New(item @ (Item::MekBWeapons | Item::MekBPrimitivePpc | Item::MekBPrototypes | Item::MekBTools | Item::MekBMovement), _) => items.is_none_or(|set| set.contains(item)),
        _ => true,
    }) else {
        item.class = Refused(family(&name));
        return item;
    };
    (item.class, item.part) = (class, part);
    if part == Part::JumpBooster(0) {
        match size {
            Some(mp @ 1..=32) => item.part = Part::JumpBooster(mp),
            _ => item.class = Refused("mechanical jump booster size"),
        }
    }
    if item.one_shot != 0 {
        item.class = match part {
            Part::Weapon(w) | Part::ByBase(w, _) | Part::Torpedo(w) if missile_launcher(w) => with(class, Item::OneShotLauncher),
            _ => Refused("one-shot version of an item that has none"),
        };
    }
    if item.armored {
        // Core p.207. Equipment armour can never protect an ammunition bin.
        item.class = match part {
            Part::Ammo { .. } | Part::AmsAmmo(_) => Refused("ammunition bins cannot be armoured"),
            _ => with(item.class, Item::ArmouredComponent),
        };
    }
    item
}

fn missile_launcher(w: WeaponType) -> bool {
    let s = w.spec();
    !s.one_shot && (s.class == WeaponClass::Missile || matches!(w, WeaponType::NarcBeacon | WeaponType::ClanNarcBeacon))
}

/// `class`, needing `item` too.
fn with(class: Class, item: Item) -> Class {
    match class {
        Modelled => new(item),
        New(first, None) => New(first, Some(item)),
        New(_, Some(_)) => Refused("three new items in one"),
        Refused(_) => class,
    }
}

const GROUP_C: &[Item] = &[
    Item::TsempAndTaser, Item::ShortRangeEw, Item::DroneControl, Item::InterfaceCockpit,
    Item::VehicleFlamerGun, Item::ExternalArmour, Item::DonorSections, Item::Patchwork,
    Item::LaserEnhancement, Item::C3Sensors, Item::RamPlate,
    Item::LocalTurret, Item::MekMortar, Item::RiscOverride, Item::ImprovedAtm,
];

pub fn active_admission() -> &'static [Item] {
    static ITEMS: OnceLock<Vec<Item>> = OnceLock::new();
    ITEMS.get_or_init(|| {
        let mut items = ADMITTED.to_vec();
        crate::mek_coverage_a::add_admitted(&mut items);
        if crate::mek_c::enabled() { items.extend_from_slice(GROUP_C); }
        if crate::mek_group_d::enabled() { items.extend_from_slice(crate::mek_group_d::ITEMS); }
        items.extend(crate::mek_b_weapons::enabled().then_some(Item::MekBWeapons));
        items.extend(crate::mek_b_weapons::primitive_ppc_enabled().then_some(Item::MekBPrimitivePpc));
        items.extend(crate::mek_b_weapons::prototypes_enabled().then_some(Item::MekBPrototypes));
        items.extend(crate::mek_b_tools::enabled().then_some(Item::MekBTools));
        items.extend(crate::mek_b_tools::movement_enabled().then_some(Item::MekBMovement));
        if crate::area6::enabled() { items.extend([Item::ArtilleryCannon, Item::ArrowIV]); }
        items
    })
}

pub fn admitted(item: Item) -> bool {
    active_admission().contains(&item)
}

fn played(class: Class, items: &[Item]) -> bool {
    match class {
        Modelled => true,
        New(a, b) => [Some(a), b].into_iter().flatten().all(|i| items.contains(&i)),
        Refused(_) => false,
    }
}

/// Slot lines of the design `m` that `m` leaves empty although their item records something, or is none of 0.1.3's and `items`
/// (`ADMITTED`): a weapon beyond the last place, an item that a reader has passed over. The bot program refuses such a design.
pub fn unrecorded(content: &str, m: &Mech, items: &[Item]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for (loc, lines) in sections(content).1.iter().enumerate() {
        for (line, slot) in lines.iter().zip(&m.crits[loc]) {
            if *slot != CritSlot::Empty || no_item(line) || out.iter().any(|x| x == line) {
                continue;
            }
            let item = lookup(line);
            if !(item.part.records_nothing() && played(item.class, items)) {
                out.push(line.to_string());
            }
        }
    }
    out
}

/// The new items of a design, each once, admitted or not.
pub fn new_items(content: &str) -> Vec<Item> {
    let (head, slots) = sections(content);
    let classes = head.iter().map(|(key, val)| header_class(key, val))
        .chain(slots.iter().flatten().filter(|line| !no_item(line)).map(|line| lookup(line).class));
    let mut out: Vec<Item> = vec![];
    for class in classes {
        if let New(a, b) = class {
            for item in [Some(a), b].into_iter().flatten() {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    out
}

/// The munition of a bin of `wtype` marked "Narc-capable": standard missiles until a Narc pod can guide them. Both readers ask here.
pub(crate) fn narc_capable(wtype: WeaponType) -> Munition {
    if admitted(Item::Narc) && legal(wtype, false, false, Munition::NarcEquipped) { Munition::NarcEquipped } else { Munition::Standard }
}

/// Core pp.188, 193. Keep the 0.1.3 record of custom designs when no new item
/// or munition mode is in use. A v6 snapshot names the actual rounds even on old designs.
pub(crate) fn normalize_narc_bins(content: &str, m: &mut Mech) {
    use crate::equipment_switches::{EquipmentSwitches, MUNITIONS};
    let bins = &mut m.ammo[..m.num_ammo as usize];
    if !bins.iter().any(|b| b.munition == Munition::NarcEquipped)
        || EquipmentSwitches::of_program().on(MUNITIONS)
        || !new_items(content).is_empty()
    {
        return;
    }
    for b in bins {
        if b.munition == Munition::NarcEquipped { b.munition = Munition::Standard; }
    }
}

/// Rounds in a bin whose full load of standard ammunition is `full`: the half load first, then the munition's multiplier, each
/// rounded down (Core pp.37, 190; M-R4). Core pp.191-192: armour-piercing x0.8, caseless x2, precision x0.6; cluster, flak and
/// every missile munition x1.
pub fn bin_rounds(full: u16, half_load: bool, munition: Munition) -> u16 {
    let n = if half_load { full / 2 } else { full };
    match munition {
        Munition::ArmorPiercing => n * 4 / 5,
        Munition::Precision => n * 3 / 5,
        Munition::Caseless => n * 2,
        _ => n,
    }
}

/// Core pp.191-192. Besides the suffix form, MegaMek's AC family inserts
/// the munition immediately before the last "Ammo" in the internal name.
fn munition_bin(name: &str) -> Option<(Class, Part)> {
    for (suffix, munition) in [
        ("artemisvcapable", Munition::ArtemisV), ("artemiscapable", Munition::ArtemisIv), ("narccapable", Munition::NarcEquipped),
        ("armorpiercing", Munition::ArmorPiercing), ("precision", Munition::Precision), ("caseless", Munition::Caseless),
        ("thunderaugmented", Munition::ThunderAugmented), ("thunderactive", Munition::ThunderActive),
        ("thunderinferno", Munition::ThunderInferno), ("thundervibrabomb", Munition::ThunderVibrabomb),
        ("flak", Munition::Flak), ("inferno", Munition::Inferno), ("semiguided", Munition::SemiGuided), ("thunder", Munition::Thunder), ("acid", Munition::Acid),
    ] {
        let base = name.strip_suffix(suffix).and_then(|n| table().get(n)).or_else(|| {
            if !matches!(munition, Munition::ArmorPiercing | Munition::Precision | Munition::Caseless | Munition::Flak) {
                return None;
            }
            let (prefix, tail) = name.rsplit_once("ammo")?;
            table().get(&format!("{}ammo{tail}", prefix.strip_suffix(suffix)?))
        });
        let Some((class, Part::Ammo { wtype, shots, torpedo, munition: Munition::Standard })) = base.copied() else {
            continue;
        };
        if !legal(wtype, false, torpedo, munition) {
            return None;
        }
        let (class, munition) = match munition {
            Munition::ArtemisV | Munition::ArtemisIv => (class, munition),
            Munition::NarcEquipped => (class, narc_capable(wtype)),
            _ => (with(class, Item::SpecialMunition), munition),
        };
        return Some((class, Part::Ammo { wtype, shots: bin_rounds(shots, false, munition), torpedo, munition }));
    }
    None
}

/// May a bin of `wtype` hold this munition? `clan`: the tech base that counts, the 'Mech's, or the weapon's on a mixed-tech
/// 'Mech (Core p.190, E26). No era or faction limit. Core pp.186-193.
pub fn legal(wtype: WeaponType, clan: bool, torpedo: bool, munition: Munition) -> bool {
    use WeaponType::*;
    if crate::arrow6::launcher(wtype) {
        return !torpedo && crate::arrow6::load(munition);
    }
    if torpedo {
        // Core p.187.
        return matches!(munition, Munition::Standard | Munition::ArtemisIv | Munition::ArtemisV) && legal(wtype, clan, false, munition);
    }
    let s = wtype.spec();
    let clan = clan || s.is_clan;
    let guided = !s.is_streak && (s.is_lrm || s.is_srm);
    let (srm, lrm) = (guided && s.is_srm, guided && s.is_lrm);
    let extended = matches!(wtype, ExtendedLRM5 | ExtendedLRM10 | ExtendedLRM15 | ExtendedLRM20);
    let thunderbolt = matches!(wtype, Thunderbolt5 | Thunderbolt10 | Thunderbolt15 | Thunderbolt20);
    let slug_gun = wtype.is_autocannon() && s.max_shots == 1 && !s.is_lbx && wtype.loads().is_empty();
    let proto = matches!(wtype, ProtoAC2 | ProtoAC4 | ProtoAC8);
    match munition {
        Munition::Standard => s.uses_ammo,
        Munition::FluidCoolant => wtype == FluidGun,
        Munition::ArmorPiercing => slug_gun && (proto || !clan),
        Munition::Flak => slug_gun,
        Munition::Precision => slug_gun && !clan,
        Munition::Caseless => (slug_gun || matches!(wtype, RAC2 | RAC5)) && !clan,
        Munition::Cluster => s.is_lbx,
        // Core pp.188,193. Homing is Standard for both families. CoreRulesWeapons
        // excludes the ordinary explosive pod from Clan launchers.
        Munition::NarcExplosive => wtype == INarcBeacon || wtype == NarcBeacon && !clan,
        Munition::NarcEcm | Munition::NarcHaywire | Munition::NarcNemesis => wtype == INarcBeacon,
        Munition::Inferno => srm,
        Munition::Acid => srm && !clan,
        Munition::Thunder => crate::mines6::launcher(wtype).is_some(),
        k if k.thunder() => lrm && !extended && !thunderbolt && crate::mines6::launcher(wtype).is_some(),
        Munition::SemiGuided => (lrm && !extended || thunderbolt) && !clan,
        Munition::ArtemisIv => guided,
        Munition::ArtemisV => guided && s.is_clan,
        Munition::NarcEquipped => guided && !extended || thunderbolt,
        _ => false,
    }
}

/// The class of one slot text of a design file.
pub fn slot_class(raw: &str) -> Class {
    lookup(raw).class
}

/// The letters of a header choice without its tech base mark. `header_class` and `parse` both read this text and no other.
fn header_word(val: &str) -> String {
    val.to_lowercase().replace("(inner sphere)", "").replace("(clan)", "").replace("(is)", "").chars()
        .filter(char::is_ascii_alphabetic).collect()
}

/// The tech base mark of a header choice: true for Clan.
fn clan_mark(val: &str) -> Option<bool> {
    let v = val.to_lowercase();
    if v.contains("(clan)") { Some(true) } else if v.contains("(is)") || v.contains("(inner sphere)") { Some(false) } else { None }
}

/// The class of a header line. Keys that change no rule are `Modelled`; an unknown key is refused.
pub fn header_class(key: &str, val: &str) -> Class {
    let v = val.trim().to_lowercase();
    let word = header_word(val);
    let industrial = word.contains("industrial") || word.contains("commercial");
    match key {
        "config" => match v.as_str() {
            "biped" | "biped omnimek" => Modelled,
            "biped frankenmek" if crate::mek_c::enabled() => new(Item::DonorSections),
            "quad" | "quad omnimek" => new(Item::Quad),
            _ => Refused("not a biped or quad 'Mech"),
        },
        "engine" => match word.as_str() {
            "fusionengine" | "xlengine" | "lightengine" | "compactengine" => Modelled,
            // Core p.204 gives an XXL engine its rules without a limit of size.
            "xxlengine" | "largexxlengine" => new(Item::XxlEngine),
            "iceengine" | "internalcombustionengine" | "fuelcellengine" | "fissionengine" => new(Item::IndustrialMek),
            _ => Refused("engine type"),
        },
        "myomer" => match word.as_str() {
            "standard" => Modelled,
            "triplestrength" => new(Item::TripleStrengthMyomer),
            "industrialtriplestrength" if crate::mek_b_tools::movement_enabled() => new(Item::MekBMovement),
            "supercooled" => new(Item::SuperCooledMyomer),
            _ => Refused("myomer"),
        },
        "hd structure" | "ct structure" | "lt structure" | "rt structure" | "la structure" | "ra structure"
        | "ll structure" | "rl structure" if crate::mek_c::enabled() => new(Item::DonorSections),
        "armor" => match word.as_str() {
            "patchwork" if crate::mek_c::enabled() => new(Item::Patchwork),
            "standard" | "standardarmor" | "ferrofibrous" | "lightferrofibrous" | "heavyferrofibrous" | "primitive" => Modelled,
            "ferrofibrousprototype" => new(Item::CarriedOnly),
            "stealth" => new(Item::StealthArmour),
            "reactive" => new(Item::ReactiveArmour),
            _ if armor_kind(&word).is_some() => new(Item::SpecialArmour),
            "industrial" | "heavyindustrial" | "commercial" => new(Item::IndustrialMek),
            _ if industrial => Refused("IndustrialMech armour"),
            _ => Refused("armour type"),
        },
        "structure" => match word.as_str() {
            "hybrid" if crate::mek_c::enabled() => new(Item::DonorSections),
            "standard" | "isstandard" | "clanstandard" | "endosteel" | "isendosteel" | "clanendosteel" | "isendocomposite"
            | "clanendocomposite" => Modelled,
            "isendosteelprototype" => new(Item::CarriedOnly),
            "iscomposite" | "isreinforced" | "clanreinforced" => new(Item::SpecialStructure),
            "isindustrial" | "clanindustrial" | "industrial" => new(Item::IndustrialMek),
            _ if industrial => Refused("IndustrialMech structure"),
            _ => Refused("internal structure"),
        },
        "gyro" => match word.as_str() {
            "standardgyro" | "xlgyro" | "compactgyro" => Modelled,
            "heavydutygyro" => new(Item::HeavyDutyGyro),
            "none" if crate::mek_c::enabled() => new(Item::InterfaceCockpit),
            _ => Refused("gyro"),
        },
        "cockpit" => match word.as_str() {
            "standardcockpit" | "smallcockpit" | "torsomountedcockpit" | "commandconsole" | "virtualrealitypilotingpod"
            | "primitivecockpit" => Modelled,
            "interfacecockpit" if crate::mek_c::enabled() => new(Item::InterfaceCockpit),
            "industrialcockpit" | "primitiveindustrialcockpit" => new(Item::IndustrialMek),
            _ => Refused("cockpit"),
        },
        "heat sinks" => match word.as_str() {
            "single" | "double" | "isdouble" | "clandouble" => Modelled,
            "laser" | "compact" => new(Item::AdvancedSinks),
            _ => Refused("heat sink type"),
        },
        "mass" => match v.parse::<u16>() {
            Ok(10..=100) => Modelled,
            Ok(101..) => Refused("superheavy (over 100 t)"),
            _ => Refused("mass"),
        },
        "walk mp" | "jump mp" | "hd armor" | "ct armor" | "lt armor" | "rt armor" | "la armor" | "ra armor" | "ll armor" | "rl armor"
        | "rtc armor" | "rtl armor" | "rtr armor" | "fll armor" | "frl armor" | "rll armor" | "rrl armor" => {
            if v.parse::<u8>().is_ok() { Modelled }
            else if crate::mek_c::enabled() && matches!(key, "hd armor" | "ct armor" | "lt armor" | "rt armor" | "la armor" | "ra armor" | "ll armor" | "rl armor")
                && v.contains(':') { new(Item::Patchwork) }
            else { Refused("not a number") }
        }
        "techbase" => match v.as_str() {
            "inner sphere" | "clan" | "mixed (is chassis)" | "mixed (clan chassis)" => Modelled,
            _ => Refused("tech base"),
        },
        "clancaseoptedoutlocs" => {
            if v.split(',').all(|l| location(l).is_some()) { Modelled } else { Refused("location") }
        }
        "nocrit" if v == "smartroboticcontrolsystem:none" && crate::mek_c::enabled() => new(Item::DroneControl),
        "nocrit" => {
            let (name, loc) = v.split_once(':').unwrap_or((&v, ""));
            match lookup(name) {
                Line { class: Modelled, part: Part::Case, .. } if location(loc).is_some() => Modelled,
                Line { class: Refused(why), .. } => Refused(why),
                _ => Refused("item without a slot"),
            }
        }
        "version" | "generator" | "chassis" | "clanname" | "model" | "mul id" | "mul2_id" | "uuid" | "refitfromuuid" | "ejection" | "era"
        | "original era" | "source" | "published" | "rules level" | "role" | "availability" | "missionroles" | "faction"
        | "quirk" | "weaponquirk" | "base chassis heat sinks" | "weapons" | "bv" | "overview" | "capabilities" | "deployment"
        | "history" | "manufacturer" | "primaryfactory" | "systemmanufacturer" | "systemmode" | "notes" | "fluffdate"
        | "fluffimage" | "imagefile" | "icon" => Modelled,
        "lam" | "motive" => Refused("not a biped or quad 'Mech"),
        "heat sink kit" if crate::mek_c::enabled() && word == "rischeatsinkoverridekit" => new(Item::RiscOverride),
        "heat sink kit" => Refused("RISC item or laser insulator (not Core)"),
        "mechanicaljumpbooster" => Refused("non-Core equipment"),
        _ => Refused("unknown header"),
    }
}

/// `ARMOR_KIND_*`; stealth armour has none.
fn armor_kind(word: &str) -> Option<u8> {
    Some(match word {
        "stealth" => 0,
        "antipenetrativeablation" => ARMOR_KIND_ABA,
        "ballisticreinforced" => ARMOR_KIND_BALLISTIC_REINFORCED,
        "ferrolamellor" => ARMOR_KIND_FERRO_LAMELLOR,
        "hardened" => ARMOR_KIND_HARDENED,
        "heatdissipating" => ARMOR_KIND_HEAT_DISSIPATING,
        "impactresistant" => ARMOR_KIND_IMPACT_RESISTANT,
        "reflective" => ARMOR_KIND_REFLECTIVE,
        "reactive" => ARMOR_KIND_REACTIVE,
        _ => return None,
    })
}

const LOC_NAMES: [&str; 8] = ["HD", "CT", "LT", "RT", "LA", "RA", "LL", "RL"];

fn location(name: &str) -> Option<usize> {
    LOC_NAMES.iter().position(|l| l.eq_ignore_ascii_case(name.trim()))
}

fn quad_leg(line: &str) -> Option<usize> {
    Some(match line {
        "Front Left Leg:" => LOC_LA,
        "Front Right Leg:" => LOC_RA,
        "Rear Left Leg:" => LOC_LL,
        "Rear Right Leg:" => LOC_RL,
        _ => return None,
    })
}

/// Armour keys of a quad's file, in the order of `Mech::armor`.
const QUAD_ARMOR_KEYS: [&str; 11] = ["hd", "ct", "lt", "rt", "fll", "frl", "rll", "rrl", "rtc", "rtl", "rtr"];

/// Makes a quad out of an empty biped: no arms, and front legs as strong as the rear ones.
fn four_legs(m: &mut Mech) {
    m.x6_mut().entity_kind = QUAD;
    for (front, rear) in [(LOC_LA, LOC_LL), (LOC_RA, LOC_RL)] {
        (m.internal[front], m.max_internal[front]) = (m.internal[rear], m.max_internal[rear]);
    }
}

/// A slot line that holds nothing.
fn no_item(line: &str) -> bool {
    line.eq_ignore_ascii_case("-empty-") || line.eq_ignore_ascii_case("empty")
}

/// The header lines in their order, keys in lower case, and the slot lines by location.
fn sections(content: &str) -> (Vec<(String, &str)>, [Vec<&str>; 8]) {
    let (mut head, mut slots): (Vec<_>, [Vec<&str>; 8]) = Default::default();
    let mut at = None;
    for line in content.lines().map(str::trim) {
        if line.is_empty() {
            at = None;
        } else if line.starts_with('#') {
        } else if let Some(loc) = location_header(line).or_else(|| quad_leg(line)) {
            at = Some(loc);
        } else if let Some((key, val)) = line.split_once(':').filter(|(k, _)| {
            at.is_none() || matches!(*k, "overview" | "capabilities" | "deployment" | "history" | "manufacturer" | "systemmanufacturer")
        }) {
            at = None;
            head.push((key.trim().to_lowercase(), val.trim()));
        } else if let Some(loc) = at {
            slots[loc].push(line);
        }
    }
    (head, slots)
}

/// The unit, or every reason why it is not played.
pub fn parse(content: &str, id: u8, team: u8) -> Result<Mech, Vec<String>> {
    parse_admitting(content, id, team, active_admission())
}

/// `parse` as if `items` were `ADMITTED`: for a proof before an item is admitted.
pub fn parse_admitting(content: &str, id: u8, team: u8, items: &[Item]) -> Result<Mech, Vec<String>> {
    let (lines, slots) = sections(content);
    let big = crate::big_meks::enabled();
    let heavy = big && lines.iter().any(|(k,v)| k=="mass" && v.parse::<u8>().is_ok_and(|n| (105..=200).contains(&n) && n%5==0));
    let tripod = big && lines.iter().any(|(k,v)| k=="config" && matches!(v.to_lowercase().as_str(),"tripod"|"tripod omnimek"));
    let mut head: HashMap<String, String> = HashMap::new();
    let mut cased = [None; 8];
    let mut refused = vec![];
    let mut admit = |class: Class, what: String| match class {
        Modelled => {}
        New(a, b) => for item in [Some(a), b].into_iter().flatten().filter(|i| !items.contains(i)) {
            refused.push(format!("{what}: {item:?} is not played yet"));
        },
        Refused(why) => refused.push(format!("{what}: {why}")),
    };

    for (key, val) in lines {
        let special = match key.as_str() {
            "config" => tripod,
            "cl armor" => tripod && val.parse::<u8>().is_ok(),
            "center leg" => tripod && val.is_empty(),
            "mass" => heavy,
            "gyro" => heavy && header_word(val)=="superheavygyro",
            "cockpit" => match (heavy,tripod) {
                (true,true)=>header_word(val)=="superheavytripodcockpit",
                (true,false)=>header_word(val)=="superheavycockpit",
                (false,true)=>header_word(val)=="tripodcockpit",
                _=>false,
            },
            _=>false
        };
        if !special { admit(header_class(&key, val), format!("{key} '{val}'")); }
        if key == "nocrit" {
            if let Some(loc) = val.split_once(':').and_then(|(_, l)| location(l)) {
                cased[loc] = Some(true);
            }
        } else if key == "clancaseoptedoutlocs" {
            val.split(',').filter_map(location).for_each(|l| cased[l] = Some(false));
        }
        head.insert(key, val.to_string());
    }
    let get = |key: &str| head.get(key).map_or("", String::as_str);
    let number = |key: &str| get(key).parse::<u8>().unwrap_or(0);
    for key in ["chassis", "config", "techbase", "mass", "engine", "walk mp", "heat sinks", "armor", "structure"] {
        if get(key).is_empty() {
            admit(Refused("missing"), key.to_string());
        }
    }
    let quad = get("config").to_lowercase().starts_with("quad");
    for key in ["fll armor", "frl armor", "rll armor", "rrl armor"] {
        if quad && get(key).is_empty() {
            admit(Refused("missing in a quad's file"), key.to_string());
        }
    }
    let weapon_limit = crate::mek_b_records::weapons();
    let bin_limit = crate::mek_b_records::bins();
    let mut mounted: [Vec<(usize, Line)>; 8] = Default::default();
    for loc in 0..8 {
        let room = if matches!(loc, LOC_HD | LOC_LL | LOC_RL) || quad && matches!(loc, LOC_LA | LOC_RA) { 6 } else { 12 };
        for (k, raw) in slots[loc].iter().enumerate() {
            if no_item(raw) {
                continue;
            }
            let paired = heavy.then(|| raw.split_once('|')).flatten()
                .filter(|(a,b)| a.trim()==b.trim_end_matches(" (OMNIPOD)").trim());
            let mut item = lookup_for_admission(paired.map_or(*raw, |(a,_)| a), Some(items));
            if paired.is_some() {
                match &mut item.part {
                    Part::Ammo { shots, .. } => *shots *= 2,
                    _ => item.class=Refused("unsupported paired slot"),
                }
            }
            if k >= room {
                item.class = Refused("more slots than the location has");
            }
            admit(item.class, format!("{raw} [{}]", LOC_NAMES[loc]));
            mounted[loc].push((k, item));
        }
    }
    if !refused.is_empty() {
        return Err(refused);
    }

    let base = get("techbase").to_lowercase();
    let is_clan = base.starts_with("clan") || base.contains("clan chassis");
    let word = |key: &str| header_word(get(key));
    let engine_type = match word("engine").as_str() {
        "xxlengine" | "largexxlengine" => EngineType::XXL,
        // An Inner Sphere XL engine in a Clan chassis is marked "(IS)".
        "xlengine" => if clan_mark(get("engine")).unwrap_or(is_clan) { EngineType::ClanXL } else { EngineType::ISXL },
        "lightengine" => EngineType::Light,
        "compactengine" => EngineType::Compact,
        _ => EngineType::Standard,
    };
    let sinks = word("heat sinks");
    let sink_count: u8 = get("heat sinks").chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(10);
    let double = sinks.ends_with("double") || sinks == "laser";
    let armor = if quad { QUAD_ARMOR_KEYS } else { ["hd", "ct", "lt", "rt", "la", "ra", "ll", "rl", "rtc", "rtl", "rtr"] }
        .map(|l| number(&format!("{l} armor")));
    let has = |arm: usize, wanted: CritSlot| mounted[arm].iter().any(|(_, i)| i.part == Part::Slot(wanted));
    let name = format!("{} {}", get("chassis"), get("model"));
    let mut m = Mech::new_empty(id, team, 255, name.trim_end(), number("mass"), 1000, is_clan, engine_type, double, number("walk mp"),
        number("jump mp"), sink_count, armor,
        [has(LOC_LA, CritSlot::LowerArm), has(LOC_RA, CritSlot::LowerArm)], [has(LOC_LA, CritSlot::Hand), has(LOC_RA, CritSlot::Hand)]);
    if heavy || tripod { m.x6_mut().big_version=1; }
    if tripod {
        let cl:Vec<_>=content.lines().map(str::trim).skip_while(|l| !l.eq_ignore_ascii_case("Center Leg:"))
            .skip(1).take_while(|l| !l.is_empty()).collect();
        let mut open=0u8;
        if cl.len()<4 || cl.iter().skip(6).any(|l| !no_item(l)) || !head.contains_key("cl armor") { return Err(vec!["missing center leg".into()]); }
        for (k,line) in cl.iter().take(6).enumerate() {
            let item=lookup(line);
            if k<4 {
                if item.part!=Part::Slot([CritSlot::Hip,CritSlot::UpperLeg,CritSlot::LowerLeg,CritSlot::Foot][k]) {return Err(vec![format!("invalid CL actuator {line}")]);}
            } else if no_item(line) || item.part.records_nothing() && played(item.class,items) {continue;}
            else if item.part!=Part::Slot(CritSlot::AntiPersonnelPod) {return Err(vec![format!("unmodelled CL slot {line}")]);}
            open|=1<<k;
        }
        m.x6_mut().entity_kind=crate::big_meks::TRIPOD;
        let armor=number("cl armor");
        let structure=m.internal[LOC_LL];
        m.x6_mut().center_leg=[armor,structure,armor,0,0,0,open];
    }
    if quad {
        four_legs(&mut m);
    }
    m.has_tsm = word("myomer") == "triplestrength";
    if word("heat sink kit") == "rischeatsinkoverridekit" { m.x6_mut().mek_c1 |= crate::mek_c::OVERRIDE; }
    m.x6_mut().industrial_tsm = word("myomer") == "industrialtriplestrength";
    m.x6_mut().scm = (word("myomer") == "supercooled").into();
    m.x6_mut().structure_kind = match word("structure").as_str() {
        "iscomposite" => 1,
        "isreinforced" | "clanreinforced" => 2,
        _ => 0,
    };
    m.x6_mut().gyro_kind = (word("gyro") == "heavydutygyro").into();
    let armor_word = word("armor");
    m.x6_mut().armor_kind = armor_kind(&armor_word).unwrap_or(0);
    m.has_stealth_armor = armor_word == "stealth";
    if m.has_stealth_armor {
        m.x6_mut().sys_fitted |= SYS_STEALTH;
    }
    m.cockpit = match word("cockpit").as_str() {
        "virtualrealitypilotingpod" => COCKPIT_VR,
        "smallcockpit" => COCKPIT_SMALL,
        "torsomountedcockpit" => COCKPIT_TORSO,
        "commandconsole" => COCKPIT_CONSOLE,
        "interfacecockpit" => COCKPIT_INTERFACE,
        _ => COCKPIT_STANDARD,
    };
    m.vr_pod = m.cockpit == COCKPIT_VR;
    m.clan_sinks = sinks.starts_with("clan") || !sinks.starts_with("is") && clan_mark(get("heat sinks")).unwrap_or(is_clan);

    if items.contains(&Item::IndustrialMek) {
        let sealed = slots.iter().flatten().any(|line| header_word(line) == "environmentalsealingmech");
        crate::industrial::configure(&mut m, &word("structure"), &armor_word, &word("cockpit"), &word("engine"), sealed);
    }
    let mut faults: Vec<String> = vec![];
    if crate::mek_c::enabled() {
        if word("config") == "bipedfrankenmek" {
            if let Err(why) = crate::mek_c::donors(&mut m, &head) { faults.push(why.into()); }
        } else if word("structure") == "hybrid" || head.keys().any(|k| k.ends_with(" structure")) {
            faults.push("donor sections without FrankenMek configuration".into());
        }
        if armor_word == "patchwork" && !quad {
            if let Err(why) = crate::mek_c::patchwork(&mut m, &head) { faults.push(why.into()); }
        } else if armor_word == "patchwork" || head.iter().any(|(k, v)| k.ends_with(" armor") && v.contains(':')) {
            faults.push("invalid patchwork configuration".into());
        }
    }
    if sinks == "laser" {
        m.clan_sinks = true;
        m.x6_mut().set_laser_sinks(true);
    } else if sinks == "compact" {
        m.x6_mut().set_compact_sinks(true);
    }
    let (mut bins, mut defences) = (0, 0);
    // The slots that the suites and probes aboard take.
    let (mut suite, mut probe) = (0, 0);
    for loc in 0..8 {
        let mut leg_sinks = 0;
        let mut prototype_slots = 0u8;
        // The item whose further slots follow: (what, index, slots to come).
        let mut run: Option<(Part, u8, u8, u16, bool)> = None;
        let mut next = 0;
        for (k, item) in &mounted[loc] {
            if *k != next {
                run = None;
            }
            next = k + 1;
            let mut flags = item.one_shot | if item.turret { MOUNT_QUAD_TURRET } else { 0 };
            let part = match item.part {
                p if p.records_nothing() => {
                    run = None;
                    m.has_case[loc] |= p == Part::Case;
                    m.has_case_ii[loc] |= p == Part::CaseII;
                    continue;
                }
                // MtfFile.getEquipmentType: a name without a tech base is the Inner Sphere's in every mixed file, on a Clan chassis too.
                Part::ByBase(is, clan) => Part::Weapon(if base.starts_with("clan") { clan } else { is }),
                Part::Torpedo(w) => {
                    flags |= MOUNT_TORPEDO;
                    Part::Weapon(w)
                }
                p => p,
            };
            let arm = (loc == LOC_RA) as usize;
            let mut wrong_place = false;
            let slot = match (part, run) {
                (Part::Weapon(_) | Part::Defence(..), Some((p, i, left, f, r))) if p == part && f == flags && r == item.rear => {
                    run = (left > 1).then_some((p, i, left - 1, f, r));
                    if matches!(p, Part::Weapon(_)) { CritSlot::Weapon(i) } else { CritSlot::PointDefence(i) }
                }
                _ => {
                    run = None;
                    match part {
                        Part::Slot(CritSlot::CompactPair) => {
                            leg_sinks += u8::from(m.is_leg(loc));
                            // Two physical sinks, one entry in MegaMek's bulk control.
                            m.active_heat_sinks = m.active_heat_sinks.saturating_sub(1);
                            CritSlot::CompactPair
                        }
                        Part::Slot(s) => s,
                        Part::Sink => {
                            leg_sinks += u8::from(m.is_leg(loc));
                            CritSlot::HeatSink
                        }
                        Part::Weapon(wtype) => {
                            let i = m.num_weapons;
                            if i as usize == weapon_limit {
                                faults.push(format!("more than {weapon_limit} weapons"));
                                break;
                            }
                            m.weapons[i as usize] = MountedWeapon {
                                wtype, loc: loc as u8, rear_mounted: item.rear, destroyed: false, ac_damaged: false,
                                has_artemis_iv: false, artemis_v: false, has_apollo: false, loc2: None,
                            };
                            m.x6_mut().mounts[i as usize].flags = flags;
                            m.num_weapons += 1;
                            m.has_tag |= wtype.is_tag();
                            let slots = m.slot_width(wtype.spec().crit_slots);
                            run = (slots > 1).then_some((part, i, slots - 1, flags, item.rear));
                            CritSlot::Weapon(i)
                        }
                        Part::Ammo { .. } | Part::AmsAmmo(_) => {
                            let (wtype, shots, torpedo, munition) = match part {
                                Part::Ammo { wtype, shots, torpedo, munition } => (wtype, shots, torpedo, munition),
                                Part::AmsAmmo(w) => (w, w.spec().ammo_per_ton, false, Munition::Standard),
                                _ => unreachable!(),
                            };
                            // Core pp.190–192 E26. Slot lookup alone cannot know the chassis tech base.
                            if matches!(item.class, New(Item::SpecialMunition, _) | New(_, Some(Item::SpecialMunition))) {
                                let clan = crate::munition6::weapon_clan(&m, base.contains("mixed"), wtype);
                                if !legal(wtype, clan, torpedo, munition) {
                                    faults.push(format!("illegal munition for {}", wtype.spec().name));
                                }
                            }
                            if matches!(part, Part::AmsAmmo(_)) {
                                m.ams_ammo += shots;
                            }
                            let i = m.num_ammo;
                            bins += 1;
                            if i as usize == bin_limit {
                                continue;
                            }
                            m.ammo[i as usize] = AmmoBin {
                                wtype, loc: loc as u8, shots, destroyed: false, munition,
                            };
                            m.x6_mut().torpedo_bins |= u16::from(torpedo) << i;
                            m.num_ammo += 1;
                            CritSlot::Ammo(i)
                        }
                        Part::Ams => {
                            if !m.add_ams(loc, item.rear) {
                                faults.push("more than four anti-missile systems".into());
                            }
                            CritSlot::AMS
                        }
                        Part::Defence(kind, slots) => {
                            if defences == m.x6().pd.len() {
                                faults.push(format!("more than {defences} point-defence systems"));
                                break;
                            }
                            m.x6_mut().pd[defences] = PointDefence { kind, loc: loc as u8, destroyed: 0, used: 0 };
                            m.x6_mut().pd_rear |= u8::from(item.rear) << defences;
                            m.x6_mut().sys_fitted |= SYS_POINT_DEFENCE;
                            run = (slots > 1).then_some((part, defences as u8, slots - 1, flags, item.rear));
                            defences += 1;
                            CritSlot::PointDefence(defences as u8 - 1)
                        }
                        Part::Booster(k) => {
                            m.boosters[k].works = true;
                            [CritSlot::MASC, CritSlot::Supercharger][k]
                        }
                        Part::JumpBooster(mp) => {
                            if m.base_jump != 0 || m.x6().jump_booster != 0 && mp != m.x6().jump_booster {
                                faults.push("inconsistent mechanical jump booster".into());
                            }
                            m.x6_mut().jump_booster = mp;
                            CritSlot::JumpBooster
                        }
                        Part::PrototypeJet(kind) => {
                            if m.x6().prototype_jets != 0 && m.x6().prototype_jets != kind {
                                faults.push("mixed prototype jump jets".into());
                            }
                            m.x6_mut().prototype_jets = kind;
                            CritSlot::JumpJet
                        }
                        Part::PrototypeSink => {
                            let sink = prototype_slots / 3;
                            prototype_slots += 1;
                            CritSlot::PrototypeSink(sink)
                        }
                        Part::ImprovedJet => {
                            m.improved_jets = true;
                            CritSlot::JumpJet
                        }
                        Part::Ecm(slots) => {
                            m.has_ecm = true;
                            suite = slots;
                            CritSlot::ECM
                        }
                        Part::AngelEcm => {
                            m.has_ecm = true;
                            m.x6_mut().ecm_kind = ECM_ANGEL;
                            suite = 2;
                            CritSlot::ECM
                        }
                        Part::Probe(range, slots) => {
                            if m.has_bap && m.probe_range != range || m.probe_in_suite && !(m.x6().ecm_kind == ECM_NOVA && range == 5) {
                                faults.push("two active probes".into());
                            }
                            (m.has_bap, m.probe_range) = (true, range);
                            probe = slots;
                            CritSlot::BAP
                        }
                        Part::DroneOs => {
                            // Entity.hasDroneOs tests presence even after a critical.
                            m.x6_mut().mek_c1 |= crate::mek_c::DRONE;
                            CritSlot::DroneOs
                        }
                        Part::Modular => {
                            let face = crate::struct6::facing(loc, item.rear);
                            if loc == LOC_HD || crate::mek_c::remaining(&m, face) != 0 {
                                faults.push("unsupported modular armour placement".into());
                            }
                            m.x6_mut().mek_c1 |= crate::mek_c::PLATES;
                            crate::mek_c::panel_slot(face, 10)
                        }
                        Part::Drape => {
                            m.x6_mut().mek_c1 |= crate::mek_c::DRAPE;
                            CritSlot::ChainDrape
                        }
                        Part::EwSuite(nova) => {
                            let kind = if nova { ECM_NOVA } else { ECM_EW };
                            let same_probe = nova && m.has_bap && !m.has_ecm && m.probe_range == 5;
                            if (m.has_bap || m.has_ecm) && !same_probe && m.x6().ecm_kind != kind {
                                faults.push("multiple electronic suites".into());
                            }
                            m.x6_mut().ecm_kind = kind;
                            m.x6_mut().sys_fitted |= SYS_ECM | SYS_PROBE;
                            (m.has_ecm, m.has_bap, m.probe_range, m.probe_in_suite) = (true, true, if nova { 5 } else { 4 }, true);
                            suite = if nova { 1 } else { 4 };
                            CritSlot::ECM
                        }
                        Part::Watchdog => {
                            if m.has_bap && !m.probe_in_suite {
                                faults.push("two active probes".into());
                            }
                            (m.has_ecm, m.has_bap, m.probe_range, m.probe_in_suite) = (true, true, 5, true);
                            suite = 2;
                            CritSlot::ECM
                        }
                        Part::Computer => {
                            m.has_targeting_computer = true;
                            CritSlot::TargetingComputer
                        }
                        Part::ArtemisIv => CritSlot::ArtemisIV(crate::guidance::UNLINKED),
                        Part::ArtemisV => CritSlot::ArtemisV(crate::guidance::UNLINKED),
                        Part::Apollo => CritSlot::Apollo(crate::guidance::UNLINKED),
                        Part::Capacitor => CritSlot::Capacitor(crate::guidance::UNLINKED),
                        Part::Melee(w) => {
                            let torso = w.is_industrial() && matches!(loc, LOC_LT | LOC_RT);
                            let arm = usize::from(matches!(loc, LOC_RA | LOC_RT));
                            wrong_place = !torso && (!matches!(loc, LOC_LA | LOC_RA) || quad);
                            if torso {
                                m.x6_mut().torso_tools |= 1 << arm;
                                if item.rear { m.x6_mut().rear_tools |= 1 << arm; }
                            }
                            if m.claw[arm] || !matches!(m.melee_weapon[arm], MeleeWeapon::None) && m.melee_weapon[arm] != w {
                                faults.push(format!("two physical weapons in an arm [{}]", LOC_NAMES[loc]));
                            }
                            m.melee_weapon[arm] = w;
                            CritSlot::Melee(arm as u8)
                        }
                        Part::Claw => {
                            wrong_place = !matches!(loc, LOC_LA | LOC_RA) || quad;
                            if m.melee_weapon[arm] != MeleeWeapon::None {
                                faults.push(format!("two physical weapons in an arm [{}]", LOC_NAMES[loc]));
                            }
                            m.claw[arm] = true;
                            CritSlot::Claw(arm as u8)
                        }
                        Part::Talons => {
                            wrong_place = !m.is_leg(loc);
                            let leg = matches!(loc, LOC_RL | LOC_RA) as usize;
                            // Bit 1 the leg, bit 2 a quad's front leg; the front legs' slots are 2 and 3.
                            let front = matches!(loc, LOC_LA | LOC_RA);
                            m.x6_mut().talon[leg] |= 1 << front as u8;
                            CritSlot::Talon(leg as u8 + 2 * front as u8)
                        }
                        Part::Spikes => {
                            m.x6_mut().spikes |= 1 << loc;
                            CritSlot::Spikes(loc as u8)
                        }
                        Part::Shield(size) => {
                            wrong_place = !matches!(loc, LOC_LA | LOC_RA);
                            m.x6_mut().shield_size[arm] = size;
                            // Core p.195.
                            let mut x = m.x6_mut();
                            (x.shield_da[arm], x.shield_dc[arm]) = [(3, 11), (5, 18), (7, 25)][size as usize - 1];
                            CritSlot::Shield(arm as u8)
                        }
                        Part::System(bit) => {
                            m.x6_mut().sys_fitted |= bit;
                            if bit == SYS_BLUE_SHIELD { CritSlot::BlueShield } else { CritSlot::StealthSystem(bit as u8) }
                        }
                        Part::CoolantPod => {
                            m.x6_mut().cool_pods += 1;
                            CritSlot::CoolantPod
                        }
                        Part::RadicalSink => {
                            m.x6_mut().rhs = 1;
                            CritSlot::RadicalSink
                        }
                        Part::Wing => {
                            m.x6_mut().wing = 1;
                            CritSlot::PartialWing
                        }
                        Part::CooledMyomer => CritSlot::SuperCooledMyomer,
                        Part::EmergencyCoolant => {
                            if crate::mek_group_d::coolant_works(&m) { faults.push("two emergency coolant systems".into()); }
                            crate::mek_group_d::fit_coolant(&mut m);
                            CritSlot::EmergencyCoolant
                        }
                        Part::Aes => {
                            m.x6_mut().aes |= 1 << loc;
                            CritSlot::Aes
                        }
                        Part::HarJel(kind) => {
                            m.x6_mut().harjel[loc] = kind;
                            CritSlot::HarJel
                        }
                        Part::Filler | Part::Case | Part::CaseII | Part::ByBase(..) | Part::Torpedo(_) => unreachable!(),
                    }
                }
            };
            if wrong_place {
                faults.push(format!("{} [{}]: not in a limb that can carry it", slots[loc][*k], LOC_NAMES[loc]));
            }
            m.crit_counts[loc] = *k as u8;
            m.push_crit(loc, slot);
            if item.armored {
                m.x6_mut().slot_armored[loc] |= 1 << k;
            }
        }
        // Core p.207, MtfFile.setSystemCriticalArmored. An MTF mark on any
        // system slot covers that system in this location. Expand only at
        // import so spent slots in a live mask are never restored.
        let marked = m.x6().slot_armored[loc];
        if marked != 0 {
            let mut mask = marked;
            for (k, &slot) in m.crits[loc].iter().enumerate() {
                if marked >> k & 1 != 0 && matches!(slot, CritSlot::Engine | CritSlot::Gyro | CritSlot::Cockpit
                    | CritSlot::LifeSupport | CritSlot::Sensors)
                {
                    for (j, &other) in m.crits[loc].iter().enumerate() {
                        if other == slot { mask |= 1 << j; }
                    }
                }
            }
            m.x6_mut().slot_armored[loc] = mask;
        }
        if prototype_slots % 3 != 0 {
            faults.push(format!("incomplete prototype double sink in {}", LOC_NAMES[loc]));
        }
        if prototype_slots != 0 {
            // The file's count includes the prototypes. MegaMek's numerical
            // on/off command can operate only the ordinary sinks.
            let count = prototype_slots / 3;
            if count > m.active_heat_sinks { faults.push("too many prototype sinks".into()); }
            m.active_heat_sinks = m.active_heat_sinks.saturating_sub(count);
            m.x6_mut().prototype_sinks += count;
            if m.is_leg(loc) { m.x6_mut().prototype_leg_sinks += count; }
        }
        m.leg_heat_sinks += leg_sinks / m.slots_per_sink();
        if sinks == "laser" && m.crits[loc].iter().filter(|&&s| s == CritSlot::HeatSink).count()
            % if crate::mek_group_d::enabled() { m.slots_per_sink() as usize } else { 2 } != 0 {
            faults.push(format!("incomplete laser heat sink in {}", LOC_NAMES[loc]));
        }
    }
    for (loc, on) in cased.into_iter().enumerate() {
        if let Some(on) = on {
            m.has_case[loc] = on;
        }
    }
    if played(new(Item::ExtendedFuelTank), items) {
        if let Err(why) = crate::mek_coverage_a::link_fuel_tanks(&mut m, get("engine"), &word("engine")) {
            faults.push(why.into());
        }
    }

    for gone in crate::split_weapons::join(&mut m) {
        let mut x = m.x6_mut();
        x.mounts[gone..].rotate_left(1);
        x.mounts[MAX_WEAPONS - 1] = WeaponX6::default();
    }
    for w in 0..m.num_weapons as usize {
        let held = m.crits.iter().flatten().filter(|&&c| c == CritSlot::Weapon(w as u8)).count();
        let s = m.weapons[w].wtype.spec();
        if held != m.slot_width(s.crit_slots) as usize {
            faults.push(format!("{}: {held} slots of {}", s.name, s.crit_slots));
        }
    }
    crate::munition6::finish_import(content, &mut m, &mut faults);
    for loc in 0..8 {
        link(&mut m, loc);
    }
    if crate::mek_c::enabled() {
        crate::mek_c::link_insulators(&mut m, &mut faults);
        if let Err(why) = crate::mek_turrets::install(&mut m) { faults.push(why.into()); }
    }
    crate::mek_group_d::link(&mut m, &mut faults);
    group_arrays(&mut m);
    // Files name one kind of Narc pod for the launchers of both tech bases.
    let narc = |m: &Mech, w| m.weapons[..m.num_weapons as usize].iter().any(|v| v.wtype == w);
    for (is, other) in [(WeaponType::NarcBeacon, WeaponType::ClanNarcBeacon), (WeaponType::ClanNarcBeacon, WeaponType::NarcBeacon)] {
        if narc(&m, other) && !narc(&m, is) {
            let n = m.num_ammo as usize;
            m.ammo[..n].iter_mut().filter(|b| b.wtype == is).for_each(|b| b.wtype = other);
        }
    }
    // Stealth armour needs a working suite, so the suite has its switch then. That of any other suite or probe comes with the
    // board's `ELECTRONICS_OFF`: `ecm6::switches`.
    if m.has_ecm && m.has_stealth_armor {
        m.x6_mut().sys_fitted |= SYS_ECM;
    }
    m.x6_mut().sys_on = m.x6().sys_fitted & !SYS_START_OFF;

    if bins > bin_limit {
        faults.push(format!("{bins} ammunition bins: more than {bin_limit}"));
    }
    // One suite and one probe work at a time, the player's choice (Core pp.196, 200): not played.
    let slots = |kind| m.crits.iter().flatten().filter(|&&s| s == kind).count();
    if crate::mek_c::enabled() {
        if slots(CritSlot::RamPlate) != 0 && (!quad || slots(CritSlot::RamPlate) != 3
            || [LOC_CT, LOC_LT, LOC_RT].iter().any(|&l| !m.crits[l].contains(&CritSlot::RamPlate))) {
            faults.push("ram plate needs one slot in each torso of a quad".into());
        }
        if m.x6().drape() && (slots(CritSlot::ChainDrape) != 6 || [LOC_LT, LOC_RT].iter()
            .any(|&l| m.crits[l].iter().filter(|&&s| s == CritSlot::ChainDrape).count() != 3)) {
            faults.push("chain drape cape needs three slots in each side torso".into());
        }
        if m.cockpit == COCKPIT_INTERFACE || word("gyro") == "none" {
            if m.cockpit != COCKPIT_INTERFACE || word("gyro") != "none" || slots(CritSlot::Gyro) != 0
                || slots(CritSlot::Cockpit) != 2 || m.crits[LOC_HD][2..4] != [CritSlot::Cockpit; 2] {
                faults.push("interface cockpit needs two head slots and no gyro".into());
            }
        }
        if matches!(m.x6().ecm_kind, ECM_NOVA | ECM_EW) {
            let expected = if m.x6().ecm_kind == ECM_NOVA { 1 } else { 4 };
            if slots(CritSlot::ECM) != expected || (slots(CritSlot::BAP) != 0
                && !(m.x6().ecm_kind == ECM_NOVA && m.probe_range == 5 && slots(CritSlot::BAP) == 1)) || m.has_stealth_armor {
                faults.push("unsupported electronic suite combination".into());
            }
        }
    }
    if slots(CritSlot::ECM) > suite as usize {
        faults.push("two ECM suites".into());
    }
    if slots(CritSlot::BAP) > probe as usize {
        faults.push("two active probes".into());
    }
    // The Koshi carries a second five-hex probe. Only one operates
    // (Core p.197). Each can survive loss of the other.
    if m.x6().ecm_kind == ECM_NOVA && slots(CritSlot::BAP) == 1 { m.probe_in_suite = false; }
    let boost = usize::from(m.boosters[0].works) + usize::from(m.boosters[1].works);
    let run = ((m.base_walk as usize + 2 * usize::from(m.has_tsm)) * [3, 4, 5][boost]).div_ceil(2);
    let limit = usize::from(crate::mek_b_records::movement());
    if run > limit {
        faults.push(format!("{run} Running MP: more than {limit}"));
    }
    if let Err(e) = crate::munition6::mixed_caseless(&m) {
        faults.push(e);
    }
    m.settle_loads();
    if faults.is_empty() { Ok(m) } else { Err(faults) }
}

/// Links each Apollo system and PPC capacitor to the first free weapon of its location that can use it.
fn link(m: &mut Mech, loc: usize) {
    use WeaponType::*;
    for k in 0..m.crit_counts[loc] as usize {
        let slot = m.crits[loc][k];
        let fits = |w: &MountedWeapon, free: bool| w.loc as usize == loc && match slot {
            CritSlot::Apollo(crate::guidance::UNLINKED) => w.wtype.spec().is_mrm && !w.has_apollo,
            CritSlot::Capacitor(crate::guidance::UNLINKED) => matches!(w.wtype, PPC | ERPPC | LightPPC | HeavyPPC | SnubNosePPC | ClanERPPC | EnhancedPPC)
                && free,
            _ => false,
        };
        if !matches!(slot, CritSlot::Apollo(crate::guidance::UNLINKED) | CritSlot::Capacitor(crate::guidance::UNLINKED)) {
            continue;
        }
        let Some(i) = (0..m.num_weapons as usize).find(|&i| fits(&m.weapons[i], m.mount(i).flags & MOUNT_CAPACITOR == 0)) else {
            m.crits[loc][k] = CritSlot::Inert;
            continue;
        };
        m.crits[loc][k] = if matches!(slot, CritSlot::Apollo(_)) {
            m.weapons[i].has_apollo = true;
            CritSlot::Apollo(i as u8)
        } else {
            m.x6_mut().mounts[i].flags |= MOUNT_CAPACITOR;
            CritSlot::Capacitor(i as u8)
        };
    }
}

/// Each machine gun array takes up to four free guns of its kind in its location.
fn group_arrays(m: &mut Mech) {
    use WeaponType::*;
    let mut group = 0;
    for a in 0..m.num_weapons as usize {
        let guns: &[WeaponType] = match m.weapons[a].wtype {
            LightMGArray => &[LightMG],
            MGArray => &[MachineGun, ClanMG],
            HeavyMGArray => &[HeavyMG],
            _ => continue,
        };
        group += 1;
        let loc = m.weapons[a].loc;
        let free: Vec<usize> = (0..m.num_weapons as usize)
            .filter(|&w| m.weapons[w].loc == loc && m.mount(w).group == 0 && guns.contains(&m.weapons[w].wtype)).take(4).collect();
        let mut x = m.x6_mut();
        for w in free.into_iter().chain([a]) {
            x.mounts[w].group = group;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<(String, String)> {
        fn walk(folder: &std::path::Path, out: &mut Vec<(String, String)>) {
            for f in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()) {
                if f.is_dir() {
                    walk(&f, out);
                } else if f.extension().is_some_and(|x| x == "mtf") {
                    out.push((f.display().to_string(), String::from_utf8_lossy(&std::fs::read(&f).unwrap()).into_owned()));
                }
            }
        }
        let mut out = vec![];
        walk(std::path::Path::new(&std::env::var("BOT_TEST_MEKS").unwrap()), &mut out);
        out
    }

    /// Designs that both read and make another unit of. The known cause is CASE: `mtf.rs` passes over a CASE without a slot
    /// (`nocrit`) and one that a Clan design leaves out (`clancaseoptedoutlocs`); no stock design that it reads has either to effect.
    const OTHER_UNIT: [&str; 0] = [];

    /// The path below the folder of the unit files.
    fn short(path: &str) -> String {
        path[std::env::var("BOT_TEST_MEKS").unwrap().len()..].replace('\\', "/").trim_start_matches('/').to_string()
    }

    /// A design that `mtf.rs` reads is the same unit by this table, and what only this table reads carries an admitted item. The
    /// unused places behind the last weapon and bin are not compared.
    #[test]
    fn both_readers_make_the_same_unit() {
        let shown = |m: &Mech| {
            let mut m = *m;
            let (w, b) = (m.num_weapons as usize, m.num_ammo as usize);
            let empty = m.weapons[MAX_WEAPONS - 1];
            m.weapons[w..].fill(empty);
            for x in &mut m.weapons[w..] { x.destroyed = true; }
            let print = format!("{:?}|{:?}", &m.weapons[..w], &m.ammo[..b]);
            let blank = Mech::from_template(0, 0, 0);
            (m.weapons, m.ammo) = (blank.weapons, blank.ammo);
            format!("{print}|{m:?}")
        };
        let (mut same, mut other, mut only_new, mut only_mtf) = (0, vec![], vec![], vec![]);
        for (name, text) in files() {
            // Not `parse_mtf_str`: that one asks `parse` about a design it refuses.
            match (crate::mtf::own_reading(&text), parse(&text, 0, 0)) {
                (Some(a), Ok(b)) if shown(&a) == shown(&b) => same += 1,
                (Some(_), Ok(_)) => other.push(short(&name)),
                // Tripods and superheavies are read by this table alone.
                (None, Ok(m)) if m.is_superheavy() || m.is_tripod() || parse_admitting(&text, 0, 0, &[]).is_err() => {}
                (None, Ok(_)) => only_new.push(short(&name)),
                (Some(_), Err(_)) => only_mtf.push(short(&name)),
                _ => {}
            }
        }
        for list in [&mut other, &mut only_mtf] { list.sort(); }
        assert_eq!(only_mtf, [""; 0]);
        assert_eq!(other, OTHER_UNIT);
        assert_eq!(only_new, [""; 0], "without a new item");
        assert!(same > 2600, "{same}");
    }

    /// The bot program's check follows this table: it refuses what a reader has dropped, and an item only until it is admitted.
    #[test]
    fn an_admitted_item_admits_its_slots() {
        let mut refused = vec![];
        for (name, text) in files() {
            if let Some(m) = crate::mtf::own_reading(&text).filter(|m| !unrecorded(&text, m, ADMITTED).is_empty()) {
                assert!(m.num_weapons as usize == crate::mek_b_records::weapons() || m.num_ammo as usize == crate::mek_b_records::bins(), "{name}");
                refused.push(short(&name));
            }
        }
        refused.sort();
        assert_eq!(refused, [""; 0]);
        for (item, head, slot) in [
            (Item::TripleStrengthMyomer, ("myomer", "Triple-Strength"), "Triple Strength Myomer"),
            (Item::StealthArmour, ("armor", "Stealth(Inner Sphere)"), "IS Stealth"),
            (Item::SpecialArmour, ("armor", "Reflective(Inner Sphere)"), "IS Reflective"),
            (Item::CarriedOnly, ("structure", "IS Endo Steel Prototype"), "IS Endo Steel Prototype"),
        ] {
            let text = design(&[head], &[("Left Torso", &[slot, slot, "ISCASE", "IS Endo Steel", "Medium Laser"])]);
            assert!(parse_admitting(&text, 0, 0, &[]).is_err());
            let m = parse_admitting(&text, 0, 0, &[item]).unwrap();
            assert_eq!(unrecorded(&text, &m, &[item]), [""; 0], "{item:?}");
            assert_eq!(unrecorded(&text, &m, &[]), [slot], "{item:?}");
        }
        // An item that has a slot in the unit does not pass when a reader has missed it, admitted or not.
        let text = design(&[], &[("Left Torso", &["ISPartialWing", "ISC3SlaveUnit", "Medium Laser"])]);
        let blank = Mech::from_template(0, 0, 0);
        let mut m = blank;
        m.crits[LOC_LT] = [CritSlot::Empty; 12];
        let left = unrecorded(&text, &m, &[Item::PartialWing]);
        assert!(["ISPartialWing", "ISC3SlaveUnit", "Medium Laser"].iter().all(|s| left.iter().any(|l| l == s)), "{left:?}");
        // A quad's legs are looked at too.
        let quad = "Config:Quad\n\nFront Left Leg:\nMedium Laser\n";
        m.crits[LOC_LA] = [CritSlot::Empty; 12];
        assert_eq!(unrecorded(quad, &m, &[Item::Quad]), ["Medium Laser"]);
    }

    /// The order of admission (PORT.md section 5) and the designs played after each step, counted by text (`admission.py`).
    #[test]
    fn designs_of_each_admission_step() {
        use Item::*;
        let steps: [(&[Item], usize); 14] = [
            (&[], 2701), (&[TripleStrengthMyomer, XxlEngine, HeavyDutyGyro], 2823), (&[RotaryAutocannon, ProtoMechAutocannon], 2918),
            (&[StealthArmour, SignatureSystem], 3007),
            (&[RocketLauncher, OneShotLauncher, Thunderbolt, Torpedo, MachineGunArray, Magshot, ErFlamer, HeavyFlamer, Apollo], 3139),
            (&[CarriedOnly], 3166),
            (&[SpecialArmour, ReactiveArmour, CoolantPod, RadicalHeatSinks, PartialWing, SuperCooledMyomer], 3327), (&[AngelEcm], 3371),
            (&[SpecialStructure], 3421),
            (&[PpcCapacitor, LaserAms, SilverBulletGauss, BombastLaser, MPod, Rifle, ChemicalLaser, OtherPlasmaRifle], 3521),
            (&[ActuatorEnhancement, ArmouredComponent, HarJel], 3592), (&[Talons, Lance, Narc, INarc], 3664),
            (&[Vibroblade, Spikes, Shield, Apds, BlueShield], 3705), (&[Quad, QuadTurret, SpecialMunition], 3808),
        ];
        let files = files();
        let mut items: Vec<Item> = vec![];
        let mut counted = vec![];
        for (more, _) in steps {
            items.extend(more);
            let plays = files.iter().filter_map(|(name, text)| parse_admitting(text, 0, 0, &items).ok().map(|m| (name, text, m)));
            counted.push(plays.inspect(|(name, text, m)| assert_eq!(unrecorded(text, m, &items), [""; 0], "{name}")).count());
        }
        // With the switches of 28 December 2026 on, 21 designs more need no item of this list.
        // The December data update adds one design that needs no extra equipment.
        let extra = usize::from(files.iter().any(|(name, _)| short(name) == "unofficial/Black Hawk (Nova) Phelan.mtf"));
        assert_eq!(counted, steps.map(|s| s.1 + extra));

        let mut released = 0;
        let mut admitted = 0;
        assert_eq!(files.len(), 4305 + extra);
        for (name, text) in &files {
            let parsed = parse(text, 0, 0);
            if parse_admitting(text, 0, 0, &[]).is_ok() {
                released += 1;
                assert!(parsed.is_ok(), "previously accepted: {name}");
            }
            if let Ok(m) = parsed {
                admitted += 1;
                assert!(unrecorded(text, &m, active_admission()).is_empty(), "{name}");
            }
        }
        assert_eq!((released, admitted), (2701 + extra, 4258 + extra));

        // What stays refused, each design under the first reason that fits.
        let reasons = [("config 'LAM'", 23), ("config 'QuadVee", 13), ("artillery", 10), ("mismatched legs", 1)];
        let mut refused = reasons.map(|(name, _)| (name, 0));
        for (name, text) in &files {
            let Err(why) = parse(text, 0, 0) else { continue };
            let why = why.join("\n");
            let k = reasons.iter().position(|(reason, _)| why.contains(reason)).unwrap_or_else(|| panic!("{name}: {why}"));
            refused[k].1 += 1;
        }
        assert_eq!(refused, reasons);
    }

    const HEAD: [(&str, &str); 20] = [
        ("chassis", "Test"), ("model", "T-1"), ("Config", "Biped"), ("techbase", "Inner Sphere"), ("mass", "50"), ("engine", "200 Fusion Engine"),
        ("structure", "IS Standard"), ("myomer", "Standard"), ("heat sinks", "10 Single"), ("walk mp", "4"), ("jump mp", "0"),
        ("armor", "Standard(Inner Sphere)"), ("gyro", "Standard Gyro"), ("cockpit", "Standard Cockpit"), ("HD armor", "9"), ("CT armor", "5"),
        ("LT armor", "5"), ("RT armor", "5"), ("LA armor", "5"), ("RA armor", "5"),
    ];

    /// A design file with these header lines in place of the usual ones and these slots.
    fn design(head: &[(&str, &str)], slots: &[(&str, &[&str])]) -> String {
        let mut out = String::new();
        for (key, val) in HEAD {
            let val = head.iter().find(|h| h.0 == key).map_or(val, |h| h.1);
            out += &format!("{key}:{val}\n");
        }
        for (loc, items) in slots {
            out += &format!("\n{loc}:\n{}\n", items.join("\n"));
        }
        out
    }

    /// The one bin of the design by each reader.
    fn bins(line: &str) -> [Option<(WeaponType, u16, Munition)>; 2] {
        bins_on("Inner Sphere", line)
    }

    fn bins_on(base: &str, line: &str) -> [Option<(WeaponType, u16, Munition)>; 2] {
        let text = design(&[("techbase", base)], &[("Left Torso", &[line])]);
        [crate::mtf::own_reading(&text), parse_admitting(&text, 0, 0, &[Item::SpecialMunition]).ok()]
            .map(|m| m.map(|m| (m.ammo[0].wtype, m.ammo[0].shots, m.ammo[0].munition)))
    }

    /// A snapshot can override the design default with an explicit ROUNDS row.
    fn narc_bin() -> Munition {
        if crate::equipment_switches::EquipmentSwitches::of_program().on(crate::equipment_switches::MUNITIONS) { Munition::NarcEquipped } else { Munition::Standard }
    }

    /// Core p.207. MtfFile.setSystemCriticalArmored scopes the mark to this
    /// system in this location, including non-contiguous slots.
    #[test]
    fn fix27_component_armour_follows_the_system() {
        let text = design(&[], &[
            ("Center Torso", &["Gyro (ARMORED)", "Gyro", "Gyro", "Gyro", "Fusion Engine", "Cockpit"]),
            ("Head", &["Sensors", "Life Support", "Sensors (ARMORED)", "Life Support"]),
        ]);
        let mut m = crate::mtf::parse_mtf_str(&text, 0, 0).unwrap();
        assert_eq!((m.x6().slot_armored[LOC_CT], m.x6().slot_armored[LOC_HD]), (15, 5));
        assert!(crate::gear6::absorbs(&mut m, LOC_CT, 2));
        assert_eq!(m.x6().slot_armored[LOC_CT], 11, "a spent layer stays spent");
    }

    /// Core pp.191-192 and AmmoType's internal names for AC, LAC, PAC and RAC.
    #[test]
    fn fix27_canonical_ac_names() {
        use WeaponType::*;
        for (name, gun, munition) in [
            ("IS Precision Ammo AC/5", AC5, Munition::Precision),
            ("IS Flak Ammo LAC/5", LightAC5, Munition::Flak),
            ("Clan ProtoMech AC/4 Armor-Piercing Ammo", ProtoAC4, Munition::ArmorPiercing),
            ("ISRotaryAC5 Caseless Ammo", RAC5, Munition::Caseless),
        ] {
            let text = design(&[], &[("Left Torso", &[name])]);
            let m = crate::mtf::parse_mtf_str(&text, 0, 0).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let b = m.ammo[0];
            assert_eq!((b.wtype, b.munition, b.shots), (gun, munition, bin_rounds(gun.spec().ammo_per_ton, false, munition)));
        }
        for bad in ["IS Caseless Ammo Ultra AC/10", "Clan ProtoMech AC/4 Precision Ammo", "IS Flak Ammo LRM-5"] {
            assert!(matches!(slot_class(bad), Refused(_)), "{bad}");
        }
    }

    #[test]
    fn admit5_component_armour_excludes_bins() {
        // Core p.207. The tag cannot turn either kind of bin into a legal component.
        let read = |s: &str| parse_admitting(&design(&[], &[("Left Torso", &[s])]), 0, 0, &[Item::ArmouredComponent]);
        let laser = read("Medium Laser (ARMORED)").unwrap();
        assert_eq!(laser.x6().slot_armored[LOC_LT], 1);
        for bin in ["IS Ammo AC/10", "ISAMSAmmo", "CLAMSAmmo"] {
            assert_eq!(read(bin).unwrap().num_ammo, 1);
            let tagged = format!("{bin} (ARMORED)");
            assert!(matches!(slot_class(&tagged), Refused(_)), "{tagged}");
            assert!(read(&tagged).is_err());
            assert!(crate::mtf::parse_mtf_str(&design(&[], &[("Left Torso", &[&tagged])]), 0, 0).is_err());
        }
    }

    #[test]
    fn admit5_files_carry_each_item() {
        use Item::*;
        for (item, loc, slot) in [
            (HarJel, "Left Torso", "HarJel Repair Systems (HarJel II)"),
            (Lance, "Right Arm", "IS Lance"),
            (Spikes, "Center Torso", "Spikes"),
            (SpecialMunition, "Left Torso", "IS Ammo AC/10 Precision"),
            (ArmouredComponent, "Left Torso", "Medium Laser (ARMORED)"),
        ] {
            let text = design(&[], &[(loc, &[slot])]);
            assert_eq!(new_items(&text), [item]);
            let expected = parse_admitting(&text, 0, 0, &[item]).unwrap();
            assert_eq!(parse(&text, 0, 0).unwrap(), expected);
            assert_eq!(crate::mtf::parse_mtf_str(&text, 0, 0).unwrap(), expected);
        }
    }

    #[test]
    fn old_custom_narc_capable_file_stays_plain() {
        let text = design(&[], &[("Left Torso", &["IS Ammo LRM-15 Narc-capable", "IS Ammo LRM-15"])]);
        for m in [crate::mtf::parse_mtf_str(&text, 0, 0).unwrap(), parse(&text, 0, 0).unwrap()] {
            assert_eq!(m.ammo[0].munition, narc_bin());
            assert_eq!(crate::fire6::special(&m), narc_bin() != Munition::Standard);
        }
    }

    #[test]
    fn a_design_with_a_beacon_keeps_its_narc_rounds() {
        let text = design(&[], &[("Left Torso", &["IS Ammo LRM-15 Narc-capable", "IS Ammo LRM-15"]),
                                 ("Right Torso", &["ISNarcBeacon", "ISNarcBeacon"])]);
        let m = parse(&text, 0, 0).unwrap();
        assert_eq!(m.ammo[0].munition, Munition::NarcEquipped);
        assert!(crate::fire6::special(&m));
    }

    #[test]
    fn both_readers_load_a_bin_alike() {
        let narc = narc_bin();
        use WeaponType::*;
        for (line, want) in [
            ("IS Ammo LRM-15 Narc-capable", (LRM15, 8, narc)), ("IS Ammo MML-9 LRM Narc-capable", (MML9, 13, narc)),
            ("Clan Ammo SRM-6 (Clan) Narc-capable (OMNIPOD)", (ClanSRM6, 15, narc)),
            ("IS Ammo LRM-15 Artemis-capable", (LRM15, 8, Munition::ArtemisIv)), ("IS Ammo LRM-15", (LRM15, 8, Munition::Standard)),
            ("IS LB 10-X Cluster Ammo", (LB10X, 10, Munition::Cluster)), ("IS Ammo AC/10", (AC10, 10, Munition::Standard)),
        ] {
            assert_eq!(bins(line), [Some(want); 2], "{line}");
        }
        let five = "Clan Ammo LRM-20 (Clan) Artemis V-capable";
        assert_eq!(bins(five), [None; 2], "E26: pure Inner Sphere sheet");
        for base in ["Clan", "Mixed (IS Chassis)", "Mixed (Clan Chassis)"] {
            assert_eq!(bins_on(base, five), [Some((ClanLRM20, 6, Munition::ArtemisV)); 2], "{base}");
        }
    }

    /// Core pp.190–192 E26. Apply the same restrictions to the file and a lobby loadout.
    #[test]
    fn review_mtf_caseless() {
        let read = |base, rounds: &[&str]| {
            let text = design(&[("techbase", base)], &[("Right Arm", &["ISAC10"; 7]), ("Left Torso", rounds)]);
            parse_admitting(&text, 0, 0, &[Item::SpecialMunition])
        };
        let caseless = "IS Ammo AC/10 Caseless";
        assert!(read("Inner Sphere", &[caseless]).is_ok());
        assert!(read("Inner Sphere", &[caseless, "IS Ammo AC/10"]).is_err());
        assert!(read("Clan", &[caseless]).is_err());
        assert!(read("Mixed (Clan Chassis)", &[caseless]).is_ok());
    }

    /// Core pp.191-193: the multiplier of the munition that the file names acts on the bin.
    #[test]
    fn a_munition_changes_the_rounds_of_its_bin() {
        use WeaponType::*;
        for (line, want) in [
            ("IS Ammo AC/10 Caseless", (AC10, 20, Munition::Caseless)), ("IS Ammo AC/5 Armor-Piercing", (AC5, 16, Munition::ArmorPiercing)),
            ("IS Ammo LAC/5 Precision", (LightAC5, 12, Munition::Precision)), ("IS Ammo AC/20 Flak", (AC20, 5, Munition::Flak)),
            ("IS Ammo SRM-6 Inferno", (SRM6, 15, Munition::Inferno)), ("IS Ammo SRM-6 Acid", (SRM6, 15, Munition::Acid)),
            ("IS Ammo LRM-15 Semi-Guided", (LRM15, 8, Munition::SemiGuided)),
            ("IS Ammo LRM-15 Thunder", (LRM15, 8, Munition::Thunder)),
        ] {
            assert_eq!(bins(line), [None, Some(want)], "{line}");
        }
        assert_eq!(bins("IS Ammo Ultra AC/10 Caseless"), [None; 2], "p.192: AC, LAC and RAC only");
    }

    #[test]
    fn a_point_defence_to_the_rear_is_mounted_so() {
        for (item, line, slots) in [(Item::LaserAms, "ISLaserAntiMissileSystem", 2), (Item::LaserAms, "CLLaserAntiMissileSystem", 1), (Item::Apds, "ISAPDS", 2)] {
            let rear = format!("{line} (R)");
            let lines = [vec![line; slots], vec![rear.as_str(); slots]].concat();
            let m = parse_admitting(&design(&[], &[("Center Torso", &lines[..])]), 0, 0, &[item]).unwrap();
            assert_eq!((m.x6().pd.map(|p| p.kind != 0), m.x6().pd_rear), ([true, true, false, false], 2), "{line}");
        }
    }

    /// `header_class` and `parse` read the same letters: marks, hyphens and capitals make no other unit.
    #[test]
    fn a_header_choice_is_read_as_it_is_classed() {
        let unit = |head: &[(&str, &str)], items: &[Item]| parse_admitting(&design(head, &[]), 0, 0, items).unwrap();
        for gyro in ["Heavy Duty Gyro", "Heavy-Duty Gyro", "HEAVY DUTY GYRO"] {
            assert_eq!(unit(&[("gyro", gyro)], &[Item::HeavyDutyGyro]).x6().gyro_kind, 1, "{gyro}");
        }
        for engine in ["400 XXL Engine", "400 XXL (Clan) Engine", "425 Large XXL Engine", "425 Large XXL (Clan) Engine"] {
            assert_eq!(unit(&[("engine", engine)], &[Item::XxlEngine]).engine_type, EngineType::XXL, "{engine}");
        }
        for (base, engine, want) in [
            ("Inner Sphere", "200 XL Engine", EngineType::ISXL), ("Inner Sphere", "200 XL (Clan) Engine", EngineType::ClanXL),
            ("Clan", "200 XL Engine", EngineType::ClanXL), ("Clan", "200 XL Engine(IS)", EngineType::ISXL),
            ("Clan", "200 XL Engine (Inner Sphere)", EngineType::ISXL), ("Clan", "200 Light Engine(IS)", EngineType::Light),
        ] {
            let text = design(&[("techbase", base), ("engine", engine)], &[]);
            assert_eq!(parse_admitting(&text, 0, 0, &[]).unwrap().engine_type, want, "{base} {engine}");
            assert_eq!(crate::mtf::own_reading(&text).unwrap().engine_type, want, "{base} {engine}");
        }
        for (structure, kind) in [("IS Composite", 1), ("IS-Composite", 1), ("Clan Reinforced", 2), ("IS Standard", 0)] {
            assert_eq!(unit(&[("structure", structure)], &[Item::SpecialStructure]).x6().structure_kind, kind, "{structure}");
        }
        for myomer in ["Triple-Strength", "Triple Strength"] {
            assert!(unit(&[("myomer", myomer)], &[Item::TripleStrengthMyomer]).has_tsm);
        }
        assert_eq!(unit(&[("myomer", "Super Cooled")], &[Item::SuperCooledMyomer]).x6().scm, 1);
        for (cockpit, kind) in [("Command-Console", COCKPIT_CONSOLE), ("Torso Mounted Cockpit", COCKPIT_TORSO), ("Virtual-Reality Piloting Pod", COCKPIT_VR)] {
            assert_eq!(unit(&[("cockpit", cockpit)], &[]).cockpit, kind, "{cockpit}");
        }
        for (base, sinks, double, clan) in [("Clan", "12 IS Double", true, false), ("Clan", "12 Double", true, true), ("Clan", "12 Double (IS)", true, false),
            ("Inner Sphere", "12 Clan Double", true, true), ("Inner Sphere", "12 Single", false, false)] {
            let m = unit(&[("techbase", base), ("heat sinks", sinks)], &[]);
            assert_eq!((m.double_heat_sinks, m.clan_sinks), (double, clan), "{base} {sinks}");
        }
    }

    /// The board alone says whether a suite has a switch: a unit carries nothing for it, whichever reader made it.
    #[test]
    fn a_suite_is_read_without_a_switch() {
        let text = design(&[], &[("Left Torso", &["ISGuardianECMSuite", "ISGuardianECMSuite", "BeagleActiveProbe", "BeagleActiveProbe"])]);
        let units = [crate::mtf::own_reading(&text).unwrap(), parse(&text, 0, 0).unwrap()];
        assert!(units.iter().all(|m| m.has_ecm && m.has_bap && m.x6_empty()));
        let stealth = design(&[("armor", "Stealth(Inner Sphere)")], &[("Left Torso", &["ISGuardianECMSuite", "ISGuardianECMSuite"])]);
        let m = parse_admitting(&stealth, 0, 0, &[Item::StealthArmour]).unwrap();
        assert_eq!((m.x6().sys_fitted, m.x6().sys_on), (SYS_STEALTH | SYS_ECM, SYS_ECM));
    }

    /// The game data of 0.1.3 gave nearly every Mek file this line. An unknown header refuses the design.
    #[test]
    fn the_id_line_of_newer_unit_files_is_known() {
        assert_eq!(header_class("mul2_id", "3081"), Class::Modelled);
        assert!(matches!(header_class("mul3_id", "3081"), Class::Refused(_)));
    }

    #[test]
    fn every_name_stands_once_and_new_items_are_refused() {
        table();
        for (raw, class) in [
            ("Medium Laser", Modelled), ("ISLBXAC10", Modelled), ("IS LB 10-X Cluster Ammo", Modelled), ("ISMML9", Modelled),
            ("IS Ammo MML-9 SRM", Modelled), ("CLATM12", Modelled), ("CLPlasmaCannon", Modelled), ("Hatchet", Modelled),
            ("ISRotaryAC5", new(Item::RotaryAutocannon)), ("ISMediumShield", new(Item::Shield)), ("Cargo", new(Item::CarriedOnly)),
            ("ISSRM4 (OS)", new(Item::OneShotLauncher)), ("Medium Laser (ARMORED)", new(Item::ArmouredComponent)),
            ("ISNarcBeacon (OS)", New(Item::Narc, Some(Item::OneShotLauncher))),
        ] {
            assert_eq!(slot_class(raw), class, "{raw}");
        }
        assert!(matches!(slot_class("ISLightBlazer"), Refused(_)));
        assert_eq!((header_class("engine", "300 XXL Engine"), header_class("config", "Quad")), (new(Item::XxlEngine), new(Item::Quad)));
    }
}
