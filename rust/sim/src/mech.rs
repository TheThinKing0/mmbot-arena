//! BattleMech model: weapons, engines, heat sinks, equipment, damage state and derived values.

use crate::hex::Coord;
pub use crate::x6::*;

pub const LOC_HD: usize = 0;
/// Cockpit types.
pub const COCKPIT_STANDARD: u8 = 0;
pub const COCKPIT_SMALL: u8 = 1;
pub const COCKPIT_CONSOLE: u8 = 2;
pub const COCKPIT_TORSO: u8 = 3;
pub const COCKPIT_VR: u8 = 4;
pub const COCKPIT_INTERFACE: u8 = 5;
pub const LOC_CT: usize = 1;
pub const LOC_LT: usize = 2;
pub const LOC_RT: usize = 3;
pub const LOC_LA: usize = 4;
pub const LOC_RA: usize = 5;
pub const LOC_LL: usize = 6;
pub const LOC_RL: usize = 7;

/// Indices of the rear torso armour in `armor[0..11]`.
pub const ARMOR_CTR: usize = 8;
pub const ARMOR_LTR: usize = 9;
pub const ARMOR_RTR: usize = 10;

pub const NUM_TEMPLATES: usize = 12;
pub const MAX_WEAPONS: usize = 28;
pub const MAX_AMMO_BINS: usize = 16;
/// Compact simulation slots. Large live games use the field menu instead.
pub const MOST_UNITS: usize = 48;

/// Location that receives transferred damage; `None` for HD and CT.
#[inline(always)]
pub const fn inward_location(loc: usize) -> Option<usize> {
    match loc {
        LOC_LA | LOC_LL => Some(LOC_LT),
        LOC_RA | LOC_RL => Some(LOC_RT),
        LOC_LT | LOC_RT | crate::big_meks::CL => Some(LOC_CT),
        _ => None,
    }
}

/// Internal structure by tonnage: `[HD, CT, LT, RT, LA, RA, LL, RL]`.
pub const fn internal_structure_for_tonnage(tonnage: u8) -> [u8; 8] {
    match tonnage {
        10 => [3, 4, 3, 3, 1, 1, 2, 2],
        15 => [3, 5, 4, 4, 2, 2, 3, 3],
        20 => [3, 6, 5, 5, 3, 3, 4, 4],
        25 => [3, 8, 6, 6, 4, 4, 6, 6],
        30 => [3, 10, 7, 7, 5, 5, 7, 7],
        35 => [3, 11, 8, 8, 6, 6, 8, 8],
        40 => [3, 12, 10, 10, 6, 6, 10, 10],
        45 => [3, 14, 11, 11, 7, 7, 11, 11],
        50 => [3, 16, 12, 12, 8, 8, 12, 12],
        55 => [3, 18, 13, 13, 9, 9, 13, 13],
        60 => [3, 20, 14, 14, 10, 10, 14, 14],
        65 => [3, 21, 15, 15, 10, 10, 15, 15],
        70 => [3, 22, 15, 15, 11, 11, 15, 15],
        75 => [3, 23, 16, 16, 12, 12, 16, 16],
        80 => [3, 25, 17, 17, 13, 13, 17, 17],
        85 => [3, 27, 18, 18, 14, 14, 18, 18],
        90 => [3, 29, 19, 19, 15, 15, 19, 19],
        95 => [3, 30, 20, 20, 16, 16, 20, 20],
        100 => [3, 31, 21, 21, 17, 17, 21, 21],
        105 => [4, 32, 22, 22, 17, 17, 22, 22],
        110 => [4, 33, 23, 23, 18, 18, 23, 23],
        115 => [4, 35, 24, 24, 19, 19, 24, 24],
        120 => [4, 36, 25, 25, 20, 20, 25, 25],
        125 => [4, 38, 26, 26, 21, 21, 26, 26],
        130 => [4, 39, 27, 27, 21, 21, 27, 27],
        135 => [4, 41, 28, 28, 22, 22, 28, 28],
        140 => [4, 42, 29, 29, 23, 23, 29, 29],
        145 => [4, 44, 31, 31, 24, 24, 31, 31],
        150 => [4, 45, 32, 32, 25, 25, 32, 32],
        155 => [4, 47, 33, 33, 26, 26, 33, 33],
        160 => [4, 48, 34, 34, 26, 26, 34, 34],
        165 => [4, 50, 35, 35, 27, 27, 35, 35],
        170 => [4, 51, 36, 36, 28, 28, 36, 36],
        175 => [4, 53, 37, 37, 29, 29, 37, 37],
        180 => [4, 54, 38, 38, 30, 30, 38, 38],
        185 => [4, 56, 39, 39, 31, 31, 39, 39],
        190 => [4, 57, 40, 40, 31, 31, 40, 40],
        195 => [4, 59, 41, 41, 32, 32, 41, 41],
        200 => [4, 60, 42, 42, 33, 33, 42, 42],
        _ => [3, 16, 12, 12, 8, 8, 12, 12],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EngineType {
    Standard = 0,
    ISXL = 1,
    ClanXL = 2,
    Light = 3,
    Compact = 4,
    XXL = 5,
}

impl EngineType {
    /// Engine hits from the loss of a side torso.
    #[inline]
    pub const fn side_torso_engine_hits(self) -> u8 {
        match self {
            EngineType::Standard | EngineType::Compact => 0,
            EngineType::ClanXL | EngineType::Light => 2,
            EngineType::ISXL | EngineType::XXL => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MeleeWeapon {
    None = 0,
    Hatchet = 1, // tons / 5 up, -1 to hit (Core p.79)
    Sword = 2,   // tons / 10 up + 1, -2 to hit (Core p.79)
    Mace = 3,    // tons / 4 up, +1 to hit, no roll on a miss (Core p.194)
    /// A girder or limb used as a club (Core p.79)
    Club = 4,
    /// A tree used as a club, gone after one hit (Core p.79)
    TreeClub = 5,
    RetractableBlade = 6, // tons / 10 up, -2 to hit, also without a working hand (Core pp.194-195)
    Lance = 7,
    VibroSmall = 8,
    VibroMedium = 9,
    VibroLarge = 10,
    Chainsaw = 11,
    DualSaw = 12,
    MiningDrill = 13,
    SpotWelder = 14,
    RockCutter = 15,
    Combine = 16,
    PileDriver = 17,
    Backhoe = 18,
    WreckingBall = 19,
    Flail = 20,
    ChainWhip = 21,
}

/// An anti-missile system (Core p.206).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ams {
    pub mounted: bool,
    pub lost: bool,
    pub loc: u8,
    pub rear: bool,
}
pub const MAX_AMS: usize = 4;

/// Place of a club found on the field in `Mech::melee_weapon`, after the built-in weapons of the two arms.
pub const HELD: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WeaponClass {
    Energy = 0,
    Ballistic = 1,
    Missile = 2,
    Special = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WeaponType {
    SmallLaser = 0,
    MediumLaser = 1,
    LargeLaser = 2,
    ERSmallLaser = 3,
    ERMediumLaser = 4,
    ERLargeLaser = 5,
    SmallPulseLaser = 6,
    MediumPulseLaser = 7,
    LargePulseLaser = 8,
    PPC = 9,
    ERPPC = 10,
    LightPPC = 11,
    HeavyPPC = 12,
    SnubNosePPC = 13,
    Flamer = 14,

    ClanERSmallLaser = 15,
    ClanERMediumLaser = 16,
    ClanERLargeLaser = 17,
    ClanSmallPulseLaser = 18,
    ClanMediumPulseLaser = 19,
    ClanLargePulseLaser = 20,
    ClanHeavySmallLaser = 21,
    ClanHeavyMediumLaser = 22,
    ClanHeavyLargeLaser = 23,
    ClanERMicroLaser = 24,
    ClanMicroPulseLaser = 25,
    ClanERPPC = 26,
    ClanFlamer = 27,

    MachineGun = 28,
    LightMG = 29,
    HeavyMG = 30,
    AC2 = 31,
    AC5 = 32,
    AC10 = 33,
    AC20 = 34,
    UAC2 = 35,
    UAC5 = 36,
    UAC10 = 37,
    UAC20 = 38,
    LB2X = 39,
    LB5X = 40,
    LB10X = 41,
    LB20X = 42,
    RAC2 = 43,
    RAC5 = 44,
    GaussRifle = 45,
    LightGaussRifle = 46,
    HeavyGaussRifle = 47,

    ClanMG = 48,
    ClanUAC2 = 49,
    ClanUAC5 = 50,
    ClanUAC10 = 51,
    ClanUAC20 = 52,
    ClanLB2X = 53,
    ClanLB5X = 54,
    ClanLB10X = 55,
    ClanLB20X = 56,
    ClanGaussRifle = 57,
    ClanAPGauss = 58,

    LRM5 = 59,
    LRM10 = 60,
    LRM15 = 61,
    LRM20 = 62,
    SRM2 = 63,
    SRM4 = 64,
    SRM6 = 65,
    StreakSRM2 = 66,
    StreakSRM4 = 67,
    StreakSRM6 = 68,
    MRM10 = 69,
    MRM20 = 70,
    MRM30 = 71,
    MRM40 = 72,
    MML3 = 73,
    MML5 = 74,
    MML7 = 75,
    MML9 = 76,
    NarcBeacon = 77,
    TAG = 78,

    ClanLRM5 = 79,
    ClanLRM10 = 80,
    ClanLRM15 = 81,
    ClanLRM20 = 82,
    ClanSRM2 = 83,
    ClanSRM4 = 84,
    ClanSRM6 = 85,
    ClanStreakSRM2 = 86,
    ClanStreakSRM4 = 87,
    ClanStreakSRM6 = 88,
    ATM3 = 89,
    ATM6 = 90,
    ATM9 = 91,
    ATM12 = 92,
    ClanNarcBeacon = 93,
    // Ammunition only; not selectable attacks.
    ISAMSAmmo = 94,
    ClanAMSAmmo = 95,

    LightAC2 = 96,
    LightAC5 = 97,
    Blazer = 98,
    SmallReengineeredLaser = 99,
    MediumReengineeredLaser = 100,
    LargeReengineeredLaser = 101,
    SmallXPulseLaser = 102,
    MediumXPulseLaser = 103,
    LargeXPulseLaser = 104,
    ClanERSmallPulseLaser = 105,
    ClanERMediumPulseLaser = 106,
    ClanERLargePulseLaser = 107,
    EnhancedLRM5 = 108,
    EnhancedLRM10 = 109,
    EnhancedLRM15 = 110,
    EnhancedLRM20 = 111,
    ExtendedLRM5 = 112,
    ExtendedLRM10 = 113,
    ExtendedLRM15 = 114,
    ExtendedLRM20 = 115,
    ClanStreakLRM5 = 116,
    ClanStreakLRM10 = 117,
    ClanStreakLRM15 = 118,
    ClanStreakLRM20 = 119,
    // LB-X autocannons loaded with slugs. The rows above are those of the cluster rounds.
    LB2XSlug = 120,
    LB5XSlug = 121,
    LB10XSlug = 122,
    LB20XSlug = 123,
    ClanLB2XSlug = 124,
    ClanLB5XSlug = 125,
    ClanLB10XSlug = 126,
    ClanLB20XSlug = 127,
    ClanImprovedHeavySmallLaser = 128,
    ClanImprovedHeavyMediumLaser = 129,
    ClanImprovedHeavyLargeLaser = 130,
    HAG20 = 131,
    HAG30 = 132,
    HAG40 = 133,
    LightTAG = 134,
    ImprovedHeavyGaussRifle = 135,
    SmallVSPLaser = 136,
    MediumVSPLaser = 137,
    LargeVSPLaser = 138,
    ATM3ER = 139,
    ATM6ER = 140,
    ATM9ER = 141,
    ATM12ER = 142,
    ATM3HE = 143,
    ATM6HE = 144,
    ATM9HE = 145,
    ATM12HE = 146,
    MML3SRM = 147,
    MML5SRM = 148,
    MML7SRM = 149,
    MML9SRM = 150,
    PlasmaRifle = 151,
    ClanPlasmaCannon = 152,
    // Rows in equipment_rows.rs.
    ProtoAC2 = 153,
    ProtoAC4 = 154,
    ProtoAC8 = 155,
    ClanRAC2 = 156,
    ClanRAC5 = 157,
    LightMGArray = 158,
    MGArray = 159,
    HeavyMGArray = 160,
    Magshot = 161,
    SilverBulletGauss = 162,
    LightRifle = 163,
    MediumRifle = 164,
    HeavyRifle = 165,
    BombastLaser = 166,
    ERFlamer = 167,
    HeavyFlamer = 168,
    LightPlasmaRifle = 169,
    HeavyPlasmaRifle = 170,
    ClanChemicalSmallLaser = 171,
    ClanChemicalMediumLaser = 172,
    ClanChemicalLargeLaser = 173,
    Thunderbolt5 = 174,
    Thunderbolt10 = 175,
    Thunderbolt15 = 176,
    Thunderbolt20 = 177,
    RocketLauncher10 = 178,
    RocketLauncher15 = 179,
    RocketLauncher20 = 180,
    INarcBeacon = 181,
    MPod = 182,
    APDSAmmo = 183,
    ImprovedLargeLaser = 184,
    LightBlazer = 185,
    EnhancedPPC = 186,
    ImprovedLRM15 = 187,
    ImprovedLRM20 = 188,
    ImprovedSRM6 = 189,
    PrimitivePPC = 190,
    ImprovedAC5 = 191,
    ImprovedGauss = 192,
    Hvac10 = 193,
    PrimitiveAC10 = 194,
    PrototypeGauss = 195,
    PrototypeLB10X = 196,
    PrototypeLB10XSlug = 197,
    PrototypeUltra10 = 198,
    PrototypeStreak4 = 199,
    PrototypeStreak6 = 200,
    PrototypeClanERMedium = 201,
    PrototypeClanERSmall = 202,
    PrototypeERLarge = 203,
    PrototypeMediumPulse = 204,
    PrototypeRL10 = 205,
    PrototypeRL15 = 206,
    PrototypeRL20 = 207,
    FluidGun = 208,
    NailRivet = 209,
    Tsemp = 210,
    TsempOneShot = 211,
    TsempRepeating = 212,
    MekTaser = 213,
    VehicleFlamer = 214,
    C3RemoteSensor = 215,
    RiscHyperLaser = 216,
    ClanMortar4 = 217,
    ClanMortar8 = 218,
    IATM3 = 219,
    IATM3ER = 220,
    IATM3HE = 221,
    IATM6 = 222,
    IATM6ER = 223,
    IATM6HE = 224,
    IATM9 = 225,
    IATM9ER = 226,
    IATM9HE = 227,
    IATM12 = 228,
    IATM12ER = 229,
    IATM12HE = 230,
    ThumperCannon = 231,
    SniperCannon = 232,
    LongTomCannon = 233,
    ArrowIV = 234,
    ClanArrowIV = 235,
}

/// What rain, snow, wind and extreme temperatures do to every unit alike. The numbers are MegaMek's own and come with the
/// request: Core gives rain, snow and wind no attack modifier (p.121), MegaMek plays them by Tactical Operations.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Weather {
    /// Modifier of a weapon attack, by `WeaponType::wind_class`.
    pub shots: [i8; 4],
    /// Modifier of every piloting roll.
    pub balance: i8,
    /// Wind part of the outdoor modifier, excluded indoors (Core p.121).
    pub wind_psr: u8,
    /// Walk reduction from the host's planetary conditions, after heat and before Run.
    pub wind_mp: u8,
    /// Heat that the cold takes off each turn; less than 0 is heat added.
    pub cooling: i8,
    /// Gravity in tenths of a G above Terran standard, less than 0 below it (Core p.121).
    pub gravity: i8,
    /// Core pp.120-121. Only the host's versioned WEATHER extension sets these.
    pub core_wind: bool,
    /// Electromagnetic interference disables active probes without changing their switches.
    pub emi: bool,
    pub extreme: i8,
}
impl std::fmt::Debug for Weather {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("Weather");
        d.field("shots", &self.shots).field("balance", &self.balance);
        if self.wind_psr != 0 { d.field("wind_psr", &self.wind_psr); }
        if self.wind_mp != 0 { d.field("wind_mp", &self.wind_mp); }
        d.field("cooling", &self.cooling).field("gravity", &self.gravity);
        // This is a key of the public history: without the extension it stays as it was, byte for byte.
        if self.core_wind { d.field("core_wind", &true); }
        if self.emi { d.field("emi", &true); }
        if self.extreme != 0 { d.field("extreme", &self.extreme); }
        d.finish()
    }
}
impl Weather {
    /// Damage of a fall that would be `points` on Terra, rounded up (Core p.121).
    #[inline]
    pub const fn fall(&self, points: u32) -> u32 {
        if self.gravity == 0 { points } else { (points * (10 + self.gravity as i32) as u32).div_ceil(10) }
    }
}

/// Dice of the heat that a hit gives its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeatDice {
    None,
    D3,
    D6,
    TwoD6,
}

#[derive(Clone, Copy, Debug)]
pub struct WeaponSpec {
    pub name: &'static str,
    pub class: WeaponClass,
    pub heat: u8,
    /// Damage per hit, or per missile or pellet.
    pub damage: u8,
    /// Rack size (0 for direct-fire weapons).
    pub cluster_rack: u8,
    /// Damage group size: 5 for LRMs and MRMs, 6 for ATMs (Core p.186), 2 for SRMs, 1 for LB-X cluster.
    pub cluster_group: u8,
    pub min_range: i32,
    pub short_range: i32,
    pub med_range: i32,
    pub long_range: i32,
    pub uses_ammo: bool,
    pub ammo_per_ton: u16,
    pub crit_slots: u8,
    /// To-hit modifier (pulse -2, LB-X cluster -1, heavy laser +1).
    pub to_hit_mod: i8,
    /// Cluster roll modifier (MRM -1, ATM +2; Core p.186).
    pub cluster_mod: i8,
    /// Shots per attack: 2 for Ultra, 4 for rotary, 1 otherwise.
    pub max_shots: u8,
    pub is_streak: bool,
    pub is_lbx: bool,
    pub is_lrm: bool,
    pub is_srm: bool,
    pub is_mrm: bool,
    pub is_atm: bool,
    pub is_gauss: bool,
    /// Explodes at its first critical hit, for 2 points per slot (Core p.96).
    pub explosive: bool,
    pub is_flamer: bool,
    pub is_clan: bool,
    /// May fire indirectly.
    pub indirect: bool,
    /// Core p.190: 3 points less against armour.
    pub is_rifle: bool,
    pub one_shot: bool,
    /// Outside heat of a hit: these points and the dice.
    pub target_heat: u8,
    pub heat_dice: HeatDice,
    /// By range bracket: short, medium, long. The cluster size is 0 for a weapon that is no cluster weapon.
    pub damage_by_bracket: [u8; 3],
    pub cluster_by_bracket: [u8; 3],
}

pub(crate) const fn base_spec(
    name: &'static str,
    class: WeaponClass,
    heat: u8,
    damage: u8,
    min_range: i32,
    short_range: i32,
    med_range: i32,
    long_range: i32,
    crit_slots: u8,
) -> WeaponSpec {
    WeaponSpec {
        name,
        class,
        heat,
        damage,
        cluster_rack: 0,
        cluster_group: 0,
        min_range,
        short_range,
        med_range,
        long_range,
        uses_ammo: false,
        ammo_per_ton: 0,
        crit_slots,
        to_hit_mod: 0,
        cluster_mod: 0,
        max_shots: 1,
        is_streak: false,
        is_lbx: false,
        is_lrm: false,
        is_srm: false,
        is_mrm: false,
        is_atm: false,
        is_gauss: false,
        explosive: false,
        is_flamer: false,
        is_clan: false,
        indirect: false,
        is_rifle: false,
        one_shot: false,
        target_heat: 0,
        heat_dice: HeatDice::None,
        damage_by_bracket: [0; 3],
        cluster_by_bracket: [0; 3],
    }
}

/// A launcher of an LRM type: groups of 5.
const fn lrm(mut s: WeaponSpec, rack: u8, ammo_per_ton: u16) -> WeaponSpec {
    s.uses_ammo = true;
    s.ammo_per_ton = ammo_per_ton;
    s.cluster_rack = rack;
    s.cluster_group = 5;
    s.is_lrm = true;
    s
}

/// A Clan Streak LRM launcher (Core p.187): no indirect fire.
const fn streak_lrm(s: WeaponSpec, rack: u8, ammo_per_ton: u16) -> WeaponSpec {
    let mut s = lrm(s, rack, ammo_per_ton);
    s.is_lrm = false;
    s.is_streak = true;
    s.is_clan = true;
    s
}

/// A pulse laser with its target number modifier.
const fn pulse(mut s: WeaponSpec, to_hit_mod: i8, is_clan: bool) -> WeaponSpec {
    s.to_hit_mod = to_hit_mod;
    s.is_clan = is_clan;
    s
}

/// Core p.184: the cluster modifier depends on the range (`range_cluster_mod`).
const fn hag(name: &'static str, heat: u8, rack: u8, slots: u8, shots: u16) -> WeaponSpec {
    let mut s = base_spec(name, WeaponClass::Ballistic, heat, 1, 2, 8, 16, 24, slots);
    s.cluster_rack = rack;
    s.cluster_group = 5;
    s.uses_ammo = true;
    s.ammo_per_ton = shots;
    s.is_gauss = true;
    s.explosive = true;
    s.is_clan = true;
    s
}

/// Core p.185: damage and modifier depend on the range bracket (`damage_at_range`, `range_to_hit`). The row has those of
/// long range.
const fn vsp(name: &'static str, heat: u8, damage: u8, short: i32, med: i32, long: i32, slots: u8) -> WeaponSpec {
    let mut s = base_spec(name, WeaponClass::Energy, heat, damage, 0, short, med, long, slots);
    s.to_hit_mod = -1;
    s
}

/// Core p.186, E33: groups of 6, the effect of Artemis IV built in. The row has standard missiles.
const fn atm(name: &'static str, heat: u8, rack: u8, slots: u8, shots: u16) -> WeaponSpec {
    let mut s = base_spec(name, WeaponClass::Missile, heat, 2, 4, 5, 10, 15, slots);
    s.uses_ammo = true;
    s.ammo_per_ton = shots;
    s.cluster_rack = rack;
    s.cluster_group = 6;
    s.cluster_mod = 2;
    s.is_atm = true;
    s.is_clan = true;
    s
}

/// CLIATMHandler inherits Core's grouping but never the ATM's Artemis bonus.
/// Indirect mode spends on a miss and rolls a normal cluster.
const fn iatm(name: &'static str, heat: u8, rack: u8, slots: u8, shots: u16) -> WeaponSpec {
    let mut s = atm(name, heat, rack, slots, shots);
    s.cluster_mod = 0;
    s.indirect = true;
    s.is_streak = true;
    s
}

/// The launcher `s` with extended-range missiles.
const fn atm_er(mut s: WeaponSpec, name: &'static str) -> WeaponSpec {
    (s.name, s.damage) = (name, 1);
    (s.short_range, s.med_range, s.long_range) = (9, 18, 27);
    s
}

/// The launcher `s` with high-explosive missiles.
const fn atm_he(mut s: WeaponSpec, name: &'static str) -> WeaponSpec {
    (s.name, s.damage) = (name, 3);
    (s.min_range, s.short_range, s.med_range, s.long_range) = (0, 3, 6, 9);
    s
}

/// Core p.186: fires LRMs or SRMs. The row has LRMs.
const fn mml(name: &'static str, heat: u8, rack: u8, slots: u8, shots: u16) -> WeaponSpec {
    let mut s = base_spec(name, WeaponClass::Missile, heat, 1, 6, 7, 14, 21, slots);
    s.uses_ammo = true;
    s.ammo_per_ton = shots;
    s.cluster_rack = rack;
    s.cluster_group = if rack < 5 { rack } else { 5 }; // an MML 3 has no group of five
    s.is_lrm = true;
    s
}

/// The launcher `s` with SRMs.
const fn mml_srm(mut s: WeaponSpec, name: &'static str, shots: u16) -> WeaponSpec {
    (s.name, s.damage, s.ammo_per_ton) = (name, 2, shots);
    (s.min_range, s.short_range, s.med_range, s.long_range) = (0, 3, 6, 9);
    (s.cluster_group, s.is_lrm, s.is_srm) = (2, false, true);
    s
}

const fn plasma(name: &'static str, heat: u8, damage: u8, range: [i32; 3], slots: u8, is_clan: bool) -> WeaponSpec {
    let mut s = base_spec(name, WeaponClass::Energy, heat, damage, 0, range[0], range[1], range[2], slots);
    s.uses_ammo = true;
    s.ammo_per_ton = 10;
    s.is_clan = is_clan;
    s
}

const fn improved_heavy(mut s: WeaponSpec, name: &'static str) -> WeaponSpec {
    s.name = name;
    s.to_hit_mod = 0;
    s.explosive = true;
    s
}

/// The weapon types 0 to 152. A larger number here does not build: the table would name a type that does not exist.
const WEAPON_TYPES: usize = WeaponType::ClanArrowIV as usize + 1;
static SPECS: [WeaponSpec; WEAPON_TYPES] = {
    let mut table = [WeaponType::SmallLaser.spec_made(); WEAPON_TYPES];
    let mut i = 0;
    while i < WEAPON_TYPES {
        table[i] = unsafe { std::mem::transmute::<u8, WeaponType>(i as u8) }.spec_made();
        i += 1;
    }
    table
};
pub(crate) static LOADS: [&[WeaponType]; WEAPON_TYPES] = {
    let mut table: [&[WeaponType]; WEAPON_TYPES] = [&[]; WEAPON_TYPES];
    let mut i = 0;
    while i < WEAPON_TYPES {
        table[i] = unsafe { std::mem::transmute::<u8, WeaponType>(i as u8) }.loads_made();
        i += 1;
    }
    table
};

impl WeaponType {
    pub const fn improved_atm(self) -> bool {
        self as u8 >= Self::IATM3 as u8 && self as u8 <= Self::IATM12HE as u8
    }

    pub const fn is_ams_ammo(self) -> bool {
        matches!(self, Self::ISAMSAmmo | Self::ClanAMSAmmo)
    }
    /// The weapon's row. Read for every weapon of every planned volley, so it comes from a table made when the program
    /// is built; a type beyond the table is made on the spot.
    #[inline(always)]
    pub const fn spec(self) -> WeaponSpec {
        if (self as usize) < WEAPON_TYPES { SPECS[self as usize] } else { self.spec_made() }
    }
    const fn spec_made(self) -> WeaponSpec {
        crate::equipment_rows::finish(self, self.row())
    }
    const fn row(self) -> WeaponSpec {
        use WeaponClass::*;
        use WeaponType::*;
        match self {
            ISAMSAmmo | ClanAMSAmmo => {
                let mut s = base_spec("AMS ammunition", Special, 0, 2, 0, 0, 0, 0, 1);
                s.uses_ammo = true;
                s.is_clan = matches!(self, ClanAMSAmmo);
                s.ammo_per_ton = if s.is_clan { 24 } else { 12 };
                s
            }
            // Core pp.248, 249 and 252; the modifiers p.185.
            LightAC2 | LightAC5 => {
                let mut s = if matches!(self, LightAC2) {
                    base_spec("Light AC/2", Ballistic, 1, 2, 0, 6, 12, 18, 1)
                } else {
                    base_spec("Light AC/5", Ballistic, 1, 5, 0, 5, 10, 15, 2)
                };
                s.uses_ammo = true;
                s.ammo_per_ton = if matches!(self, LightAC2) { 45 } else { 20 };
                s
            }
            Blazer => base_spec("Binary Laser (Blazer) Cannon", Energy, 16, 12, 0, 5, 10, 15, 4),
            SmallReengineeredLaser => pulse(base_spec("Small Re-engineered Laser", Energy, 4, 4, 0, 1, 2, 3, 1), -1, false),
            MediumReengineeredLaser => pulse(base_spec("Medium Re-engineered Laser", Energy, 6, 6, 0, 3, 6, 9, 2), -1, false),
            LargeReengineeredLaser => pulse(base_spec("Large Re-engineered Laser", Energy, 9, 9, 0, 5, 10, 15, 5), -1, false),
            SmallXPulseLaser => pulse(base_spec("Small X-Pulse Laser", Energy, 3, 3, 0, 2, 4, 5, 1), -2, false),
            MediumXPulseLaser => pulse(base_spec("Medium X-Pulse Laser", Energy, 6, 6, 0, 3, 6, 9, 1), -2, false),
            LargeXPulseLaser => pulse(base_spec("Large X-Pulse Laser", Energy, 14, 9, 0, 5, 10, 15, 2), -2, false),
            ClanERSmallPulseLaser => pulse(base_spec("Clan ER Small Pulse Laser", Energy, 3, 5, 0, 2, 4, 6, 1), -1, true),
            ClanERMediumPulseLaser => pulse(base_spec("Clan ER Medium Pulse Laser", Energy, 6, 7, 0, 5, 9, 14, 2), -1, true),
            ClanERLargePulseLaser => pulse(base_spec("Clan ER Large Pulse Laser", Energy, 13, 10, 0, 7, 15, 23, 3), -1, true),
            SmallLaser => base_spec("Small Laser", Energy, 1, 3, 0, 1, 2, 3, 1),
            MediumLaser => base_spec("Medium Laser", Energy, 3, 5, 0, 3, 6, 9, 1),
            LargeLaser => base_spec("Large Laser", Energy, 8, 8, 0, 5, 10, 15, 2),
            ERSmallLaser => base_spec("ER Small Laser", Energy, 2, 3, 0, 2, 4, 5, 1),
            ERMediumLaser => base_spec("ER Medium Laser", Energy, 5, 5, 0, 4, 8, 12, 1),
            ERLargeLaser => base_spec("ER Large Laser", Energy, 12, 8, 0, 7, 14, 19, 2),
            SmallPulseLaser => {
                let mut s = base_spec("Small Pulse Laser", Energy, 2, 3, 0, 1, 2, 3, 1);
                s.to_hit_mod = -2;
                s
            }
            MediumPulseLaser => {
                let mut s = base_spec("Medium Pulse Laser", Energy, 4, 6, 0, 2, 4, 6, 1);
                s.to_hit_mod = -2;
                s
            }
            LargePulseLaser => {
                let mut s = base_spec("Large Pulse Laser", Energy, 10, 9, 0, 3, 7, 10, 2);
                s.to_hit_mod = -2;
                s
            }
            PPC => base_spec("PPC", Energy, 10, 10, 3, 6, 12, 18, 3),
            ERPPC => base_spec("ER PPC", Energy, 15, 10, 0, 7, 14, 23, 3),
            LightPPC => base_spec("Light PPC", Energy, 5, 5, 3, 6, 12, 18, 2),
            HeavyPPC => base_spec("Heavy PPC", Energy, 15, 15, 3, 6, 12, 18, 4),
            SnubNosePPC => base_spec("Snub-Nose PPC", Energy, 10, 10, 0, 9, 13, 15, 2),
            Flamer => {
                let mut s = base_spec("Flamer", Energy, 3, 2, 0, 1, 2, 3, 1);
                s.is_flamer = true;
                s
            }

            ClanERSmallLaser => {
                let mut s = base_spec("Clan ER Small Laser", Energy, 2, 5, 0, 2, 4, 6, 1);
                s.is_clan = true;
                s
            }
            ClanERMediumLaser => {
                let mut s = base_spec("Clan ER Medium Laser", Energy, 5, 7, 0, 5, 10, 15, 1);
                s.is_clan = true;
                s
            }
            ClanERLargeLaser => {
                let mut s = base_spec("Clan ER Large Laser", Energy, 12, 10, 0, 8, 15, 25, 1);
                s.is_clan = true;
                s
            }
            ClanSmallPulseLaser => {
                let mut s = base_spec("Clan Small Pulse Laser", Energy, 2, 3, 0, 2, 4, 6, 1);
                s.to_hit_mod = -2;
                s.is_clan = true;
                s
            }
            ClanMediumPulseLaser => {
                let mut s = base_spec("Clan Medium Pulse Laser", Energy, 4, 7, 0, 4, 8, 12, 1);
                s.to_hit_mod = -2;
                s.is_clan = true;
                s
            }
            ClanLargePulseLaser => {
                let mut s = base_spec("Clan Large Pulse Laser", Energy, 10, 10, 0, 6, 14, 20, 2);
                s.to_hit_mod = -2;
                s.is_clan = true;
                s
            }
            ClanHeavySmallLaser => {
                let mut s = base_spec("Clan Heavy Small Laser", Energy, 3, 6, 0, 1, 2, 3, 1);
                s.to_hit_mod = 1;
                s.is_clan = true;
                s
            }
            ClanHeavyMediumLaser => {
                let mut s = base_spec("Clan Heavy Medium Laser", Energy, 7, 10, 0, 3, 6, 9, 2);
                s.to_hit_mod = 1;
                s.is_clan = true;
                s
            }
            ClanHeavyLargeLaser => {
                let mut s = base_spec("Clan Heavy Large Laser", Energy, 18, 16, 0, 5, 10, 15, 3);
                s.to_hit_mod = 1;
                s.is_clan = true;
                s
            }
            // Core p.185: no modifier, but explosive
            ClanImprovedHeavySmallLaser => improved_heavy(ClanHeavySmallLaser.row(), "Clan Improved Heavy Small Laser"),
            ClanImprovedHeavyMediumLaser => improved_heavy(ClanHeavyMediumLaser.row(), "Clan Improved Heavy Medium Laser"),
            ClanImprovedHeavyLargeLaser => improved_heavy(ClanHeavyLargeLaser.row(), "Clan Improved Heavy Large Laser"),
            SmallVSPLaser => vsp("Small VSP Laser", 3, 3, 2, 4, 6, 1),
            MediumVSPLaser => vsp("Medium VSP Laser", 7, 5, 2, 5, 9, 2),
            LargeVSPLaser => vsp("Large VSP Laser", 10, 7, 4, 8, 15, 4),
            // Core p.189: energy weapons with inert ammunition. `heat_worth` has the heat that they inflict.
            PlasmaRifle => plasma("Plasma Rifle", 10, 10, [5, 10, 15], 2, false),
            ClanPlasmaCannon => plasma("Clan Plasma Cannon", 7, 0, [6, 12, 18], 1, true),
            HAG20 => hag("HAG/20", 4, 20, 6, 6),
            HAG30 => hag("HAG/30", 6, 30, 8, 4),
            HAG40 => hag("HAG/40", 8, 40, 10, 3),
            ClanERMicroLaser => {
                let mut s = base_spec("Clan ER Micro Laser", Energy, 1, 2, 0, 1, 2, 4, 1);
                s.is_clan = true;
                s
            }
            ClanMicroPulseLaser => {
                let mut s = base_spec("Clan Micro Pulse Laser", Energy, 1, 3, 0, 1, 2, 3, 1);
                s.to_hit_mod = -2;
                s.is_clan = true;
                s
            }
            ClanERPPC => {
                let mut s = base_spec("Clan ER PPC", Energy, 15, 15, 0, 7, 14, 23, 2);
                s.is_clan = true;
                s
            }
            ClanFlamer => {
                let mut s = base_spec("Clan Flamer", Energy, 3, 2, 0, 1, 2, 3, 1);
                s.is_flamer = true;
                s.is_clan = true;
                s
            }

            MachineGun => {
                let mut s = base_spec("Machine Gun", Ballistic, 0, 2, 0, 1, 2, 3, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 200;
                s
            }
            LightMG => {
                let mut s = base_spec("Light Machine Gun", Ballistic, 0, 1, 0, 2, 4, 6, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 200;
                s
            }
            HeavyMG => {
                let mut s = base_spec("Heavy Machine Gun", Ballistic, 0, 3, 0, 1, 2, 2, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 100;
                s
            }
            AC2 => {
                let mut s = base_spec("AC/2", Ballistic, 1, 2, 4, 8, 16, 24, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 45;
                s
            }
            AC5 => {
                let mut s = base_spec("AC/5", Ballistic, 1, 5, 3, 6, 12, 18, 4);
                s.uses_ammo = true;
                s.ammo_per_ton = 20;
                s
            }
            AC10 => {
                let mut s = base_spec("AC/10", Ballistic, 3, 10, 0, 5, 10, 15, 7);
                s.uses_ammo = true;
                s.ammo_per_ton = 10;
                s
            }
            AC20 => {
                let mut s = base_spec("AC/20", Ballistic, 7, 20, 0, 3, 6, 9, 10);
                s.uses_ammo = true;
                s.ammo_per_ton = 5;
                s
            }
            UAC2 => {
                let mut s = base_spec("Ultra AC/2", Ballistic, 1, 2, 3, 8, 17, 25, 3);
                s.uses_ammo = true;
                s.ammo_per_ton = 45;
                s.max_shots = 2;
                s
            }
            UAC5 => {
                let mut s = base_spec("Ultra AC/5", Ballistic, 1, 5, 2, 6, 13, 20, 5);
                s.uses_ammo = true;
                s.ammo_per_ton = 20;
                s.max_shots = 2;
                s
            }
            UAC10 => {
                let mut s = base_spec("Ultra AC/10", Ballistic, 4, 10, 0, 6, 12, 18, 7);
                s.uses_ammo = true;
                s.ammo_per_ton = 10;
                s.max_shots = 2;
                s
            }
            UAC20 => {
                let mut s = base_spec("Ultra AC/20", Ballistic, 8, 20, 0, 3, 7, 10, 10);
                s.uses_ammo = true;
                s.ammo_per_ton = 5;
                s.max_shots = 2;
                s
            }
            LB2X => {
                let mut s = base_spec("LB 2-X AC", Ballistic, 1, 1, 4, 9, 18, 27, 4);
                s.uses_ammo = true;
                s.ammo_per_ton = 45;
                s.cluster_rack = 2;
                s.cluster_group = 1;
                s.to_hit_mod = -1;
                s.is_lbx = true;
                s
            }
            LB5X => {
                let mut s = base_spec("LB 5-X AC", Ballistic, 1, 1, 3, 7, 14, 21, 5);
                s.uses_ammo = true;
                s.ammo_per_ton = 20;
                s.cluster_rack = 5;
                s.cluster_group = 1;
                s.to_hit_mod = -1;
                s.is_lbx = true;
                s
            }
            LB10X => {
                let mut s = base_spec("LB 10-X AC", Ballistic, 2, 1, 0, 6, 12, 18, 6);
                s.uses_ammo = true;
                s.ammo_per_ton = 10;
                s.cluster_rack = 10;
                s.cluster_group = 1;
                s.to_hit_mod = -1;
                s.is_lbx = true;
                s
            }
            LB20X => {
                let mut s = base_spec("LB 20-X AC", Ballistic, 6, 1, 0, 4, 8, 12, 11);
                s.uses_ammo = true;
                s.ammo_per_ton = 5;
                s.cluster_rack = 20;
                s.cluster_group = 1;
                s.to_hit_mod = -1;
                s.is_lbx = true;
                s
            }
            RAC2 => {
                let mut s = base_spec("Rotary AC/2", Ballistic, 1, 2, 0, 6, 12, 18, 3);
                s.uses_ammo = true;
                s.ammo_per_ton = 45;
                s.max_shots = 6;
                s
            }
            RAC5 => {
                let mut s = base_spec("Rotary AC/5", Ballistic, 1, 5, 0, 5, 10, 15, 6);
                s.uses_ammo = true;
                s.ammo_per_ton = 20;
                s.max_shots = 6;
                s
            }
            GaussRifle => {
                let mut s = base_spec("Gauss Rifle", Ballistic, 1, 15, 2, 7, 15, 22, 7);
                s.uses_ammo = true;
                s.ammo_per_ton = 8;
                s.is_gauss = true;
                s.explosive = true;
                s
            }
            ImprovedHeavyGaussRifle => {
                let mut s = base_spec("Improved Heavy Gauss Rifle", Ballistic, 2, 22, 3, 6, 12, 19, 11);
                s.uses_ammo = true;
                s.ammo_per_ton = 4;
                s.is_gauss = true;
                s.explosive = true;
                s
            }
            LightGaussRifle => {
                let mut s = base_spec("Light Gauss Rifle", Ballistic, 1, 8, 3, 8, 17, 25, 5);
                s.uses_ammo = true;
                s.ammo_per_ton = 16;
                s.is_gauss = true;
                s.explosive = true;
                s
            }
            HeavyGaussRifle => {
                // Core p.184: no piloting roll; damage 25/20/10 by range.
                let mut s = base_spec("Heavy Gauss Rifle", Ballistic, 2, 25, 4, 6, 13, 20, 11);
                s.uses_ammo = true;
                s.ammo_per_ton = 4;
                s.is_gauss = true;
                s.explosive = true;
                s
            }

            ClanMG => {
                let mut s = base_spec("Clan Machine Gun", Ballistic, 0, 2, 0, 1, 2, 3, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 200;
                s.is_clan = true;
                s
            }
            ClanUAC2 => {
                let mut s = base_spec("Clan Ultra AC/2", Ballistic, 1, 2, 2, 9, 18, 27, 2);
                s.uses_ammo = true;
                s.ammo_per_ton = 45;
                s.max_shots = 2;
                s.is_clan = true;
                s
            }
            ClanUAC5 => {
                let mut s = base_spec("Clan Ultra AC/5", Ballistic, 1, 5, 0, 7, 14, 21, 3);
                s.uses_ammo = true;
                s.ammo_per_ton = 20;
                s.max_shots = 2;
                s.is_clan = true;
                s
            }
            ClanUAC10 => {
                let mut s = base_spec("Clan Ultra AC/10", Ballistic, 3, 10, 0, 6, 12, 18, 4);
                s.uses_ammo = true;
                s.ammo_per_ton = 10;
                s.max_shots = 2;
                s.is_clan = true;
                s
            }
            ClanUAC20 => {
                let mut s = base_spec("Clan Ultra AC/20", Ballistic, 7, 20, 0, 4, 8, 12, 8);
                s.uses_ammo = true;
                s.ammo_per_ton = 5;
                s.max_shots = 2;
                s.is_clan = true;
                s
            }
            ClanLB2X => {
                let mut s = base_spec("Clan LB 2-X AC", Ballistic, 1, 1, 4, 10, 20, 30, 3);
                s.uses_ammo = true;
                s.ammo_per_ton = 45;
                s.cluster_rack = 2;
                s.cluster_group = 1;
                s.to_hit_mod = -1;
                s.is_lbx = true;
                s.is_clan = true;
                s
            }
            ClanLB5X => {
                let mut s = base_spec("Clan LB 5-X AC", Ballistic, 1, 1, 3, 8, 15, 24, 4);
                s.uses_ammo = true;
                s.ammo_per_ton = 20;
                s.cluster_rack = 5;
                s.cluster_group = 1;
                s.to_hit_mod = -1;
                s.is_lbx = true;
                s.is_clan = true;
                s
            }
            ClanLB10X => {
                let mut s = base_spec("Clan LB 10-X AC", Ballistic, 2, 1, 0, 6, 12, 18, 5);
                s.uses_ammo = true;
                s.ammo_per_ton = 10;
                s.cluster_rack = 10;
                s.cluster_group = 1;
                s.to_hit_mod = -1;
                s.is_lbx = true;
                s.is_clan = true;
                s
            }
            ClanLB20X => {
                let mut s = base_spec("Clan LB 20-X AC", Ballistic, 6, 1, 0, 4, 8, 12, 9);
                s.uses_ammo = true;
                s.ammo_per_ton = 5;
                s.cluster_rack = 20;
                s.cluster_group = 1;
                s.to_hit_mod = -1;
                s.is_lbx = true;
                s.is_clan = true;
                s
            }
            ClanGaussRifle => {
                let mut s = base_spec("Clan Gauss Rifle", Ballistic, 1, 15, 2, 7, 15, 22, 6);
                s.uses_ammo = true;
                s.ammo_per_ton = 8;
                s.is_gauss = true;
                s.explosive = true;
                s.is_clan = true;
                s
            }
            ClanAPGauss => {
                let mut s = base_spec("Clan AP Gauss Rifle", Ballistic, 1, 3, 0, 3, 6, 9, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 40;
                s.is_gauss = true;
                s.explosive = true;
                s.is_clan = true;
                s
            }

            LRM5 => {
                let mut s = base_spec("LRM 5", Missile, 2, 1, 6, 7, 14, 21, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 24;
                s.cluster_rack = 5;
                s.cluster_group = 5;
                s.is_lrm = true;
                s
            }
            LRM10 => {
                let mut s = base_spec("LRM 10", Missile, 4, 1, 6, 7, 14, 21, 2);
                s.uses_ammo = true;
                s.ammo_per_ton = 12;
                s.cluster_rack = 10;
                s.cluster_group = 5;
                s.is_lrm = true;
                s
            }
            LRM15 => {
                let mut s = base_spec("LRM 15", Missile, 5, 1, 6, 7, 14, 21, 3);
                s.uses_ammo = true;
                s.ammo_per_ton = 8;
                s.cluster_rack = 15;
                s.cluster_group = 5;
                s.is_lrm = true;
                s
            }
            LRM20 => {
                let mut s = base_spec("LRM 20", Missile, 6, 1, 6, 7, 14, 21, 5);
                s.uses_ammo = true;
                s.ammo_per_ton = 6;
                s.cluster_rack = 20;
                s.cluster_group = 5;
                s.is_lrm = true;
                s
            }
            SRM2 => {
                let mut s = base_spec("SRM 2", Missile, 2, 2, 0, 3, 6, 9, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 50;
                s.cluster_rack = 2;
                s.cluster_group = 2;
                s.is_srm = true;
                s
            }
            SRM4 => {
                let mut s = base_spec("SRM 4", Missile, 3, 2, 0, 3, 6, 9, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 25;
                s.cluster_rack = 4;
                s.cluster_group = 2;
                s.is_srm = true;
                s
            }
            SRM6 => {
                let mut s = base_spec("SRM 6", Missile, 4, 2, 0, 3, 6, 9, 2);
                s.uses_ammo = true;
                s.ammo_per_ton = 15;
                s.cluster_rack = 6;
                s.cluster_group = 2;
                s.is_srm = true;
                s
            }
            StreakSRM2 => {
                let mut s = base_spec("Streak SRM 2", Missile, 2, 2, 0, 3, 6, 9, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 50;
                s.cluster_rack = 2;
                s.cluster_group = 2;
                s.is_streak = true;
                s.is_srm = true;
                s
            }
            StreakSRM4 => {
                let mut s = base_spec("Streak SRM 4", Missile, 3, 2, 0, 3, 6, 9, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 25;
                s.cluster_rack = 4;
                s.cluster_group = 2;
                s.is_streak = true;
                s.is_srm = true;
                s
            }
            StreakSRM6 => {
                let mut s = base_spec("Streak SRM 6", Missile, 4, 2, 0, 3, 6, 9, 2);
                s.uses_ammo = true;
                s.ammo_per_ton = 15;
                s.cluster_rack = 6;
                s.cluster_group = 2;
                s.is_streak = true;
                s.is_srm = true;
                s
            }
            MRM10 => {
                // Core p.186: -1 on the cluster roll, 0 with Apollo
                let mut s = base_spec("MRM 10", Missile, 4, 1, 0, 3, 8, 15, 2);
                s.uses_ammo = true;
                s.ammo_per_ton = 24;
                s.cluster_rack = 10;
                s.cluster_group = 5;
                s.cluster_mod = -1;
                s.is_mrm = true;
                s
            }
            MRM20 => {
                let mut s = base_spec("MRM 20", Missile, 6, 1, 0, 3, 8, 15, 3);
                s.uses_ammo = true;
                s.ammo_per_ton = 12;
                s.cluster_rack = 20;
                s.cluster_group = 5;
                s.cluster_mod = -1;
                s.is_mrm = true;
                s
            }
            MRM30 => {
                let mut s = base_spec("MRM 30", Missile, 10, 1, 0, 3, 8, 15, 5);
                s.uses_ammo = true;
                s.ammo_per_ton = 8;
                s.cluster_rack = 30;
                s.cluster_group = 5;
                s.cluster_mod = -1;
                s.is_mrm = true;
                s
            }
            MRM40 => {
                let mut s = base_spec("MRM 40", Missile, 12, 1, 0, 3, 8, 15, 7);
                s.uses_ammo = true;
                s.ammo_per_ton = 6;
                s.cluster_rack = 40;
                s.cluster_group = 5;
                s.cluster_mod = -1;
                s.is_mrm = true;
                s
            }
            MML3 => mml("MML 3", 2, 3, 2, 40),
            MML5 => mml("MML 5", 3, 5, 3, 24),
            MML7 => mml("MML 7", 4, 7, 4, 17),
            MML9 => mml("MML 9", 5, 9, 5, 13),
            MML3SRM => mml_srm(MML3.row(), "MML 3 SRM", 33),
            MML5SRM => mml_srm(MML5.row(), "MML 5 SRM", 20),
            MML7SRM => mml_srm(MML7.row(), "MML 7 SRM", 14),
            MML9SRM => mml_srm(MML9.row(), "MML 9 SRM", 11),
            NarcBeacon => {
                let mut s = base_spec("Narc Missile Beacon", Special, 0, 0, 0, 3, 6, 9, 2);
                s.uses_ammo = true;
                s.ammo_per_ton = 6;
                s
            }
            TAG => base_spec("TAG", Special, 0, 0, 0, 5, 9, 15, 1), // Core p.200
            LightTAG => {
                let mut s = base_spec("Light TAG", Special, 0, 0, 0, 3, 6, 9, 1);
                s.is_clan = true;
                s
            }

            LB2XSlug => crate::loads::slug(LB2X.row()),
            LB5XSlug => crate::loads::slug(LB5X.row()),
            LB10XSlug => crate::loads::slug(LB10X.row()),
            LB20XSlug => crate::loads::slug(LB20X.row()),
            ClanLB2XSlug => crate::loads::slug(ClanLB2X.row()),
            ClanLB5XSlug => crate::loads::slug(ClanLB5X.row()),
            ClanLB10XSlug => crate::loads::slug(ClanLB10X.row()),
            ClanLB20XSlug => crate::loads::slug(ClanLB20X.row()),
            // Core pp.186, 187, 249, 252.
            EnhancedLRM5 => lrm(base_spec("Enhanced LRM 5", Missile, 2, 1, 3, 7, 14, 21, 2), 5, 24),
            EnhancedLRM10 => lrm(base_spec("Enhanced LRM 10", Missile, 4, 1, 3, 7, 14, 21, 4), 10, 12),
            EnhancedLRM15 => lrm(base_spec("Enhanced LRM 15", Missile, 5, 1, 3, 7, 14, 21, 6), 15, 8),
            EnhancedLRM20 => lrm(base_spec("Enhanced LRM 20", Missile, 6, 1, 3, 7, 14, 21, 9), 20, 6),
            ExtendedLRM5 => lrm(base_spec("Extended LRM 5", Missile, 3, 1, 10, 12, 22, 38, 1), 5, 18),
            ExtendedLRM10 => lrm(base_spec("Extended LRM 10", Missile, 6, 1, 10, 12, 22, 38, 4), 10, 9),
            ExtendedLRM15 => lrm(base_spec("Extended LRM 15", Missile, 8, 1, 10, 12, 22, 38, 6), 15, 6),
            ExtendedLRM20 => lrm(base_spec("Extended LRM 20", Missile, 10, 1, 10, 12, 22, 38, 8), 20, 4),
            ClanStreakLRM5 => streak_lrm(base_spec("Clan Streak LRM 5", Missile, 2, 1, 0, 7, 14, 21, 1), 5, 24),
            ClanStreakLRM10 => streak_lrm(base_spec("Clan Streak LRM 10", Missile, 4, 1, 0, 7, 14, 21, 2), 10, 12),
            ClanStreakLRM15 => streak_lrm(base_spec("Clan Streak LRM 15", Missile, 5, 1, 0, 7, 14, 21, 3), 15, 8),
            ClanStreakLRM20 => streak_lrm(base_spec("Clan Streak LRM 20", Missile, 6, 1, 0, 7, 14, 21, 5), 20, 6),
            ClanLRM5 => {
                let mut s = base_spec("Clan LRM 5", Missile, 2, 1, 0, 7, 14, 21, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 24;
                s.cluster_rack = 5;
                s.cluster_group = 5;
                s.is_lrm = true;
                s.is_clan = true;
                s
            }
            ClanLRM10 => {
                let mut s = base_spec("Clan LRM 10", Missile, 4, 1, 0, 7, 14, 21, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 12;
                s.cluster_rack = 10;
                s.cluster_group = 5;
                s.is_lrm = true;
                s.is_clan = true;
                s
            }
            ClanLRM15 => {
                let mut s = base_spec("Clan LRM 15", Missile, 5, 1, 0, 7, 14, 21, 2);
                s.uses_ammo = true;
                s.ammo_per_ton = 8;
                s.cluster_rack = 15;
                s.cluster_group = 5;
                s.is_lrm = true;
                s.is_clan = true;
                s
            }
            ClanLRM20 => {
                let mut s = base_spec("Clan LRM 20", Missile, 6, 1, 0, 7, 14, 21, 4);
                s.uses_ammo = true;
                s.ammo_per_ton = 6;
                s.cluster_rack = 20;
                s.cluster_group = 5;
                s.is_lrm = true;
                s.is_clan = true;
                s
            }
            ClanSRM2 => {
                let mut s = base_spec("Clan SRM 2", Missile, 2, 2, 0, 3, 6, 9, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 50;
                s.cluster_rack = 2;
                s.cluster_group = 2;
                s.is_srm = true;
                s.is_clan = true;
                s
            }
            ClanSRM4 => {
                let mut s = base_spec("Clan SRM 4", Missile, 3, 2, 0, 3, 6, 9, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 25;
                s.cluster_rack = 4;
                s.cluster_group = 2;
                s.is_srm = true;
                s.is_clan = true;
                s
            }
            ClanSRM6 => {
                let mut s = base_spec("Clan SRM 6", Missile, 4, 2, 0, 3, 6, 9, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 15;
                s.cluster_rack = 6;
                s.cluster_group = 2;
                s.is_srm = true;
                s.is_clan = true;
                s
            }
            ClanStreakSRM2 => {
                let mut s = base_spec("Clan Streak SRM 2", Missile, 2, 2, 0, 4, 8, 12, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 50;
                s.cluster_rack = 2;
                s.cluster_group = 2;
                s.is_streak = true;
                s.is_srm = true;
                s.is_clan = true;
                s
            }
            ClanStreakSRM4 => {
                let mut s = base_spec("Clan Streak SRM 4", Missile, 3, 2, 0, 4, 8, 12, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 25;
                s.cluster_rack = 4;
                s.cluster_group = 2;
                s.is_streak = true;
                s.is_srm = true;
                s.is_clan = true;
                s
            }
            ClanStreakSRM6 => {
                let mut s = base_spec("Clan Streak SRM 6", Missile, 4, 2, 0, 4, 8, 12, 2);
                s.uses_ammo = true;
                s.ammo_per_ton = 15;
                s.cluster_rack = 6;
                s.cluster_group = 2;
                s.is_streak = true;
                s.is_srm = true;
                s.is_clan = true;
                s
            }
            ATM3 => atm("ATM 3", 2, 3, 2, 20),
            ATM6 => atm("ATM 6", 4, 6, 3, 10),
            ATM9 => atm("ATM 9", 6, 9, 4, 7),
            ATM12 => atm("ATM 12", 8, 12, 5, 5),
            ATM3ER => atm_er(ATM3.row(), "ATM 3 ER"),
            ATM6ER => atm_er(ATM6.row(), "ATM 6 ER"),
            ATM9ER => atm_er(ATM9.row(), "ATM 9 ER"),
            ATM12ER => atm_er(ATM12.row(), "ATM 12 ER"),
            ATM3HE => atm_he(ATM3.row(), "ATM 3 HE"),
            ATM6HE => atm_he(ATM6.row(), "ATM 6 HE"),
            ATM9HE => atm_he(ATM9.row(), "ATM 9 HE"),
            ATM12HE => atm_he(ATM12.row(), "ATM 12 HE"),
            ClanNarcBeacon => {
                let mut s = base_spec("Clan Narc Beacon", Special, 0, 0, 0, 4, 8, 12, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 6;
                s.is_clan = true;
                s
            }
            Tsemp | TsempOneShot | TsempRepeating | MekTaser => crate::mek_c::row(self),
            C3RemoteSensor => {
                // ISC3RemoteSensorLauncher uses the ordinary missile handler,
                // with zero damage and no sensor deployment in this build.
                let mut s = base_spec("C3 Remote Sensor Launcher", Missile, 0, 0, 0, 3, 6, 9, 3);
                s.uses_ammo = true;
                s.ammo_per_ton = 4;
                s
            }
            RiscHyperLaser => {
                let mut s = base_spec("RISC Hyper Laser", Energy, 24, 20, 0, 8, 15, 25, 6);
                s.explosive = true;
                s
            }
            ClanMortar4 | ClanMortar8 => crate::mek_mortars::row(self),
            IATM3 => iatm("Improved ATM 3", 2, 3, 2, 20),
            IATM3ER => atm_er(IATM3.row(), "Improved ATM 3 ER"),
            IATM3HE => atm_he(IATM3.row(), "Improved ATM 3 HE"),
            IATM6 => iatm("Improved ATM 6", 4, 6, 3, 10),
            IATM6ER => atm_er(IATM6.row(), "Improved ATM 6 ER"),
            IATM6HE => atm_he(IATM6.row(), "Improved ATM 6 HE"),
            IATM9 => iatm("Improved ATM 9", 6, 9, 4, 7),
            IATM9ER => atm_er(IATM9.row(), "Improved ATM 9 ER"),
            IATM9HE => atm_he(IATM9.row(), "Improved ATM 9 HE"),
            IATM12 => iatm("Improved ATM 12", 8, 12, 5, 5),
            IATM12ER => atm_er(IATM12.row(), "Improved ATM 12 ER"),
            IATM12HE => atm_he(IATM12.row(), "Improved ATM 12 HE"),
            VehicleFlamer => {
                let mut s = base_spec("Flamer (Vehicle)", Energy, 3, 2, 0, 1, 2, 3, 1);
                s.uses_ammo = true;
                s.ammo_per_ton = 20;
                s.is_flamer = true;
                s.target_heat = 2;
                s
            }
            _ => crate::equipment_rows::row(self),
        }
    }

    /// Every weapon and ammunition type, in the order of its number.
    pub fn all() -> impl Iterator<Item = WeaponType> {
        (0..WEAPON_TYPES as u8).map(|i| unsafe { std::mem::transmute::<u8, WeaponType>(i) })
    }

    #[inline]
    pub const fn is_autocannon(self) -> bool {
        use WeaponType::*;
        matches!(
            self,
            AC2 | AC5 | AC10 | AC20 | LightAC2 | LightAC5 | ImprovedAC5 | Hvac10
                | PrimitiveAC10 | PrototypeLB10X | PrototypeLB10XSlug | PrototypeUltra10
                | UAC2 | UAC5 | UAC10 | UAC20
                | LB2X | LB5X | LB10X | LB20X
                | RAC2 | RAC5
                | ClanUAC2 | ClanUAC5 | ClanUAC10 | ClanUAC20
                | ClanLB2X | ClanLB5X | ClanLB10X | ClanLB20X
                | LB2XSlug | LB5XSlug | LB10XSlug | LB20XSlug
                | ClanLB2XSlug | ClanLB5XSlug | ClanLB10XSlug | ClanLB20XSlug
                | ProtoAC2 | ProtoAC4 | ProtoAC8 | ClanRAC2 | ClanRAC5
        )
    }

    /// Core p.200: any reference to TAG applies to light TAG.
    #[inline]
    pub const fn is_tag(self) -> bool {
        matches!(self, WeaponType::TAG | WeaponType::LightTAG)
    }

    #[inline]
    pub const fn is_plasma(self) -> bool {
        matches!(self, WeaponType::PlasmaRifle | WeaponType::ClanPlasmaCannon)
    }

    #[inline]
    pub const fn is_energy(self) -> bool {
        matches!(self.spec().class, WeaponClass::Energy)
    }

    /// Pulse weapons (Core p.182, type P): the lasers with a bonus to hit, re-engineered lasers among them (p.185).
    #[inline]
    pub const fn is_pulse(self) -> bool {
        self.is_energy() && self.spec().to_hit_mod < 0
    }

    /// The entry of `Weather::shots`: energy, direct-fire ballistic, missile, others.
    #[inline]
    pub const fn wind_class(self) -> usize {
        match self {
            WeaponType::MachineGun | WeaponType::LightMG | WeaponType::HeavyMG | WeaponType::ClanMG
                | WeaponType::LightMGArray | WeaponType::MGArray | WeaponType::HeavyMGArray
                | WeaponType::SilverBulletGauss | WeaponType::FluidGun => 3,
            WeaponType::NarcBeacon | WeaponType::ClanNarcBeacon | WeaponType::INarcBeacon => 2,
            _ => self.spec().class as usize,
        }
    }

    /// Whether a Targeting Computer helps this weapon.
    #[inline]
    pub const fn uses_targeting_computer(self) -> bool {
        let s = self.spec();
        matches!(s.class, WeaponClass::Energy | WeaponClass::Ballistic)
            && !matches!(self, WeaponType::MekTaser)
            && !s.is_lbx
            && !crate::area6::cannon(self) // Type F, Core pp.200, 248
            && !s.is_flamer
            && !matches!(self, WeaponType::MachineGun | WeaponType::LightMG | WeaponType::HeavyMG | WeaponType::ClanMG
                | WeaponType::LightMGArray | WeaponType::MGArray | WeaponType::HeavyMGArray | WeaponType::SilverBulletGauss
                | WeaponType::FluidGun | WeaponType::NailRivet)
    }

    /// Damage per hit at range `dist`.
    #[inline]
    pub const fn damage_at_range(self, dist: i32) -> u8 {
        match self {
            WeaponType::SnubNosePPC => {
                if dist <= 9 { 10 } else if dist <= 13 { 8 } else { 5 }
            }
            WeaponType::HeavyGaussRifle => {
                if dist <= 6 { 25 } else if dist <= 13 { 20 } else { 10 }
            }
            WeaponType::SmallVSPLaser => {
                if dist <= 2 { 5 } else if dist <= 4 { 4 } else { 3 }
            }
            WeaponType::MediumVSPLaser => {
                if dist <= 2 { 9 } else if dist <= 5 { 7 } else { 5 }
            }
            WeaponType::LargeVSPLaser => {
                if dist <= 4 { 11 } else if dist <= 8 { 9 } else { 7 }
            }
            _ => self.spec().damage,
        }
    }

    #[inline]
    pub const fn is_vsp(self) -> bool {
        matches!(self, WeaponType::SmallVSPLaser | WeaponType::MediumVSPLaser | WeaponType::LargeVSPLaser)
    }

    /// Core p.185: what the range bracket (0 short, 1 medium, 2 long) adds to a VSP laser's modifier: -3, -2, -1 in all.
    #[inline]
    const fn range_to_hit(self, bracket: i32) -> i32 {
        if self.is_vsp() { bracket - 2 } else { 0 }
    }

    /// Core p.184: a HAG adds 2 to its cluster roll at short range and takes 2 off at long range.
    #[inline]
    pub const fn range_cluster_mod(self, dist: i32) -> i32 {
        if !matches!(self, WeaponType::HAG20 | WeaponType::HAG30 | WeaponType::HAG40) {
            0
        } else if dist <= 8 {
            2
        } else if dist <= 16 {
            0
        } else {
            -2
        }
    }

    /// The same for a shot fired under water, which counts as one bracket farther (Core p.127).
    pub const fn damage_from(self, dist: i32, underwater: bool) -> u8 {
        match self {
            WeaponType::SnubNosePPC if underwater => if dist <= 9 { 8 } else { 5 },
            _ if underwater && self.is_vsp() => self.damage_at_range(self.damage_distance(dist, true)),
            _ => self.damage_at_range(dist),
        }
    }

    /// The distance at which `damage_at_range` gives `damage_from(dist, underwater)`.
    pub const fn damage_distance(self, dist: i32, underwater: bool) -> i32 {
        match self {
            WeaponType::SnubNosePPC if underwater => if dist <= 9 { 10 } else { 14 },
            _ if underwater && self.is_vsp() => {
                let s = self.spec();
                if dist <= s.short_range { s.med_range } else { s.long_range }
            }
            _ => dist,
        }
    }

    /// Expected damage on a hit, at short range or at the given range.
    pub fn expected_damage_on_hit_with_mod(self, dist: i32, cluster_mod: i32) -> f32 {
        let s = self.spec();
        let dmg = self.damage_at_range(dist) as f32;
        if s.cluster_rack == 0 {
            if s.max_shots > 1 {
                // Average number of hits: Ultra about 1.417, rotary about 2.64
                expected_cluster_hits(s.max_shots, 0) * dmg
            } else {
                dmg
            }
        } else if s.is_streak {
            (s.cluster_rack as f32) * dmg
        } else {
            expected_cluster_hits(s.cluster_rack, cluster_mod + self.range_cluster_mod(dist)) * dmg
        }
    }

    /// The damage at short range, with half a point for each point of heat of a plasma weapon: how much a gun is worth where
    /// no target is known.
    pub fn expected_damage_on_hit(self) -> f32 {
        let s = self.spec();
        let heat = match self { WeaponType::PlasmaRifle => 1.75, WeaponType::ClanPlasmaCannon | WeaponType::HeavyPlasmaRifle => 3.5,
            WeaponType::LightPlasmaRifle => 1.0, _ => 0.0 };
        heat + self.expected_damage_on_hit_with_mod(s.short_range.max(1), s.cluster_mod as i32)
    }

    /// Damage per shot in an ammunition explosion: the full rack.
    pub const fn ammo_explosion_dmg_per_shot(self) -> u32 {
        let s = self.spec();
        if s.is_gauss || self.is_plasma() || matches!(self, WeaponType::FluidGun | WeaponType::NailRivet) {
            // Gauss and plasma ammunition is inert (Core pp.96, 189)
            return 0;
        }
        match self {
            WeaponType::HeavyFlamer => return 5, // Core p.184
            WeaponType::MekTaser => return 6,
            WeaponType::INarcBeacon => return 3, // Core p.188
            WeaponType::LightPlasmaRifle | WeaponType::HeavyPlasmaRifle => return 0,
            _ => {}
        }
        if s.cluster_rack == 0 {
            s.damage as u32
        } else {
            (s.cluster_rack as u32) * (s.damage as u32)
        }
    }

    /// Range modifier with minimum range; `None` if out of range. Underwater ranges for energy weapons (Core p.127).
    #[inline]
    pub const fn range_modifier_env(self, dist: i32, underwater: bool) -> Option<i32> {
        let s = self.spec();
        if dist <= 0 {
            return None;
        }
        if underwater && self.is_energy() {
            if dist > s.med_range {
                return None;
            }
            let base = if dist <= s.short_range { 2 + self.range_to_hit(1) } else { 4 + self.range_to_hit(2) };
            let min_pen = if s.min_range > 0 && dist <= s.min_range {
                s.min_range - dist + 1
            } else {
                0
            };
            return Some(base + min_pen);
        }

        if dist > s.long_range {
            return None;
        }
        let base = if dist <= s.short_range {
            self.range_to_hit(0)
        } else if dist <= s.med_range {
            2 + self.range_to_hit(1)
        } else {
            4 + self.range_to_hit(2)
        };
        let min_pen = if s.min_range > 0 && dist <= s.min_range {
            s.min_range - dist + 1
        } else {
            0
        };
        Some(base + min_pen)
    }

    #[inline]
    pub const fn range_modifier(self, dist: i32) -> Option<i32> {
        self.range_modifier_env(dist, false)
    }
}

/// Cluster Hits Table; `roll` is clamped to `2..=12`.
pub const fn cluster_hits(rack_size: u8, roll_2d6: i32) -> u8 {
    let idx = if roll_2d6 < 2 {
        0
    } else if roll_2d6 > 12 {
        10
    } else {
        (roll_2d6 - 2) as usize
    };
    const CLUSTER_2: [u8; 11] = [1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2];
    const CLUSTER_3: [u8; 11] = [1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3];
    const CLUSTER_4: [u8; 11] = [1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4];
    const CLUSTER_5: [u8; 11] = [1, 2, 2, 3, 3, 3, 3, 4, 4, 5, 5];
    const CLUSTER_6: [u8; 11] = [2, 2, 3, 3, 4, 4, 4, 5, 5, 6, 6];
    const CLUSTER_7: [u8; 11] = [2, 2, 3, 4, 4, 4, 4, 6, 6, 7, 7];
    // Not in Core p.74; ProtoMech AC/8 flak needs it. MegaMek's column.
    const CLUSTER_8: [u8; 11] = [2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 8];
    const CLUSTER_9: [u8; 11] = [3, 3, 4, 5, 5, 5, 5, 7, 7, 9, 9];
    const CLUSTER_10: [u8; 11] = [3, 3, 4, 6, 6, 6, 6, 8, 8, 10, 10];
    const CLUSTER_12: [u8; 11] = [4, 4, 5, 8, 8, 8, 8, 10, 10, 12, 12];
    const CLUSTER_15: [u8; 11] = [5, 5, 6, 9, 9, 9, 9, 12, 12, 15, 15];
    const CLUSTER_20: [u8; 11] = [6, 6, 9, 12, 12, 12, 12, 16, 16, 20, 20];
    const CLUSTER_30: [u8; 11] = [10, 10, 12, 18, 18, 18, 18, 24, 24, 30, 30];
    const CLUSTER_40: [u8; 11] = [12, 12, 18, 24, 24, 24, 24, 32, 32, 40, 40];
    match rack_size {
        2 => CLUSTER_2[idx],
        3 => CLUSTER_3[idx],
        4 => CLUSTER_4[idx],
        5 => CLUSTER_5[idx],
        6 => CLUSTER_6[idx],
        7 => CLUSTER_7[idx],
        8 => CLUSTER_8[idx],
        9 => CLUSTER_9[idx],
        10 => CLUSTER_10[idx],
        12 => CLUSTER_12[idx],
        15 => CLUSTER_15[idx],
        20 => CLUSTER_20[idx],
        30 => CLUSTER_30[idx],
        40 => CLUSTER_40[idx],
        other => other,
    }
}

/// Expected cluster hits over 2d6 with `roll_mod`.
#[inline]
pub fn expected_cluster_hits(rack_size: u8, roll_mod: i32) -> f32 {
    // Asked for every missile rack of every planned volley: the sums for modifiers -16 to 15 are made once.
    static KEPT: std::sync::OnceLock<Vec<[f32; 32]>> = std::sync::OnceLock::new();
    if !(-16..16).contains(&roll_mod) {
        return expected_cluster_hits_made(rack_size, roll_mod);
    }
    KEPT.get_or_init(|| (0..=u8::MAX).map(|rack| std::array::from_fn(|k| expected_cluster_hits_made(rack, k as i32 - 16))).collect())
        [rack_size as usize][(roll_mod + 16) as usize]
}

fn expected_cluster_hits_made(rack_size: u8, roll_mod: i32) -> f32 {
    const WEIGHTS: [f32; 11] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0];
    let mut sum = 0.0f32;
    for i in 0..11 {
        let r = (i as i32) + 2 + roll_mod;
        sum += WEIGHTS[i] * (cluster_hits(rack_size, r) as f32);
    }
    sum / 36.0
}

/// Escalating Failure Table (Core pp.180, 204).
#[inline]
pub const fn escalating_failure_tn(level: u8) -> u8 {
    match level {
        0 => 2,
        1 => 3,
        2 => 5,
        3 => 7,
        4 => 10,
        5 => 11,
        _ => 13,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CritSlot {
    Empty,
    LifeSupport,
    Sensors,
    Cockpit,
    Engine,
    Gyro,
    Shoulder,
    UpperArm,
    LowerArm,
    Hand,
    Hip,
    UpperLeg,
    LowerLeg,
    Foot,
    HeatSink,
    PrototypeSink(u8),
    Track,
    JumpBooster,
    JumpJet,
    Weapon(u8),
    ArtemisIV(u8),
    ArtemisV(u8),
    C3Slave,
    /// An A-Pod or B-Pod, without effect among 'Mechs.
    AntiPersonnelPod,
    Ammo(u8),
    ECM,
    BAP,
    AMS,
    MASC,
    Supercharger,
    TargetingComputer,
    Melee(u8), // 0=LA, 1=RA
    Claw(u8),
    /// A C3 master, boosted C3 or C3i slot: mapped by c3net6 when designated.
    C3,
    // Items of `unit_file::Item`.
    /// Can be hit, no rule.
    Inert,
    Apollo(u8),
    Capacitor(u8),
    /// Leg 0, 1; a quad's front legs 2, 3.
    Talon(u8),
    Spikes(u8),
    Shield(u8),
    Reactive,
    /// A `SYS_*` bit.
    StealthSystem(u8),
    CoolantPod,
    RadicalSink,
    PartialWing,
    SuperCooledMyomer,
    Aes,
    HarJel,
    /// Place in `MechX6::pd`.
    PointDefence(u8),
    BlueShield,
    QuadTurret,
    HeadTurret,
    ShoulderTurret,
    DroneOs,
    Modular(u8),
    ChainDrape,
    Insulator(u8),
    /// RISC laser pulse module, and the laser it belongs to.
    PulseModule(u8),
    EmergencyCoolant,
    RamPlate,
    /// Extended fuel tank, identified by its first slot in this location.
    ExtendedFuelTank(u8),
    CompactPair,
    DisabledSink,
    DisabledPair,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MountedWeapon {
    pub wtype: WeaponType,
    pub loc: u8,
    pub rear_mounted: bool,
    pub destroyed: bool,
    /// Core p.183: the second critical hit destroys an autocannon.
    pub ac_damaged: bool,
    /// Linked Artemis IV (+2 on the cluster roll).
    pub has_artemis_iv: bool,
    pub artemis_v: bool,
    /// Linked Apollo (Core p.197).
    pub has_apollo: bool,
    /// The outer location of a weapon split between two.
    // Only an arm or side torso can be the outer location. Zero is the head,
    // so None needs no extra byte on any of the twenty mounts.
    pub loc2: Option<std::num::NonZeroU8>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct AmmoBin {
    pub wtype: WeaponType,
    pub loc: u8,
    pub shots: u16,
    pub destroyed: bool,
    /// The bin's munition (Core pp.190-193).
    pub munition: Munition,
}

/// A standard bin prints without its munition, which keeps trace hashes stable.
impl std::fmt::Debug for AmmoBin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("AmmoBin");
        d.field("wtype", &self.wtype).field("loc", &self.loc).field("shots", &self.shots).field("destroyed", &self.destroyed);
        if self.munition != Munition::Standard {
            d.field("munition", &self.munition);
        }
        d.finish()
    }
}

/// Munitions (Core pp.190-193). `Other` is any outside Core. Narc-capable bins are standard ammunition. Recorded games hold the
/// numbers: a new munition goes to the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Munition {
    #[default]
    Standard = 0,
    /// Autocannon: armour-piercing, caseless, flak, precision; LB-X cluster.
    ArmorPiercing,
    Caseless,
    Flak,
    Precision,
    Cluster,
    /// Missiles: acid (AX), inferno, semi-guided, thunder.
    Acid,
    Inferno,
    SemiGuided,
    Thunder,
    /// Arrow IV homing; Narc and iNarc pods.
    Homing = 14,
    NarcExplosive,
    NarcHaywire,
    NarcEcm,
    NarcNemesis,
    /// Artemis IV missiles: guided from a launcher with the fire control, else as standard ones.
    ArtemisIv,
    /// A munition outside Core.
    Other,
    ArtemisV,
    NarcEquipped,
    InfernoIv,
    SmokeIv,
    ThunderIv,
    FluidCoolant = 26,
    /// Non-shaped-charge mortar shells are carried only.
    MortarAirburst = 27,
    MortarPersonnel,
    MortarFlare,
    MortarGuided,
    MortarSmoke,
    ThunderAugmented,
    ThunderInferno,
    ThunderActive,
    ThunderVibrabomb,
}

impl Munition {
    pub const fn thunder(self) -> bool {
        matches!(self, Self::Thunder | Self::ThunderAugmented | Self::ThunderInferno | Self::ThunderActive | Self::ThunderVibrabomb)
    }

    /// True if the simulator models this munition.
    pub fn modelled(self) -> bool {
        matches!(self, Munition::Standard | Munition::ArtemisIv | Munition::ArtemisV)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MoveMode {
    Stationary = 0,
    Walk = 1,
    Run = 2,
    Jump = 3,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Mech {
    pub id: u8,
    pub team: u8,
    pub template_id: u8,
    // Design names are immutable. Copies in a rollout share their original bytes.
    pub name_buf: &'static [u8; 48],
    pub name_len: u8,
    pub tonnage: u8,
    pub bv: u16,
    pub is_clan: bool,
    /// Import metadata for E26, including later lobby changes to integral rounds.
    pub mixed_tech: bool,
    pub engine_type: EngineType,
    pub double_heat_sinks: bool,
    /// Double heat sinks of Clan make, with two slots. A design of the other tech base can carry them.
    pub clan_sinks: bool,

    pub base_walk: u8,
    pub base_jump: u8,

    pub gunnery: u8,
    pub piloting: u8,
    pub pilot_hits: u8,
    pub pilot_unconscious: bool,
    /// True only between the first lost consciousness roll and this turn's recovery.
    pub pilot_ko_this_round: bool,

    pub pos: Coord,
    pub facing: u8,
    pub torso_twist: i8,
    pub twisted_in_weapon_phase: bool,
    pub prone: bool,
    pub shutdown: bool,
    pub alive: bool,

    pub moved_this_turn: bool,
    pub move_mode: MoveMode,
    pub hexes_moved: u8,
    pub movement_heat: u8,
    pub used_minimum_movement: bool,
    /// For a charge, hexes_moved includes the target's hex.
    pub charge: Option<crate::charge::ChargeOrder>,
    /// Core p.51: open after a fall or failed stand in this unit's own move, while MP of the declared mode are left.
    pub mwin: Option<crate::move_window::MoveWindow>,
    /// Core p.204: a booster failed as this unit declared a run. It has not moved yet, and its move must be a run.
    pub run_only: bool,
    /// MASC, then the supercharger.
    pub boosters: [crate::boosters::Booster; 2],

    // Armour (0..8 front and limbs, 8=CTR, 9=LTR, 10=RTR)
    pub armor: [u8; 11],
    pub max_armor: [u8; 11],
    pub internal: [u8; 8],
    pub max_internal: [u8; 8],

    // 8 locations x 12 slots
    pub crits: [[CritSlot; 12]; 8],
    pub crit_hit: [[bool; 12]; 8],
    pub crit_counts: [u8; 8],

    pub has_case: [bool; 8],
    pub has_case_ii: [bool; 8],

    pub has_ecm: bool,
    pub has_bap: bool,
    /// Range of the active probe in hexes, 0 without one (Core p.197).
    pub probe_range: u8,
    /// The probe is half of a Watchdog CEWS: a hit on the suite takes both (Core p.201).
    pub probe_in_suite: bool,
    /// Hostile ECM jams the probe. Kept by `combat::refresh_pods`.
    pub probe_jammed: bool,
    pub has_tag: bool,
    /// The unit that this one hit with TAG this turn. It spots that unit and no other, without a penalty (Core pp.70, 200).
    pub tagged: Option<usize>,
    pub ams: [Ams; MAX_AMS],
    pub ams_ammo: u16,
    pub ams_shots_this_turn: u8,
    pub has_tsm: bool,
    pub has_stealth_armor: bool,
    pub stealth_active: bool,
    pub has_targeting_computer: bool,
    /// Built in: left arm, right arm. Then a club from the field.
    pub melee_weapon: [MeleeWeapon; 3],
    /// Working claws (Core pp.82, 194).
    pub claw: [bool; 2],
    pub narc_attached: bool,

    pub engine_hits: u8,
    /// Engine slots already counted in engine_hits, by side torso (left, right). crit_hit also covers breached slots.
    side_engine_hits: [u8; 2],
    pub gyro_hits: u8,
    pub sensor_hits: u8,
    pub life_support_hit: bool,
    pub pending_con_roll: bool,
    /// Bit i: location i had a slot open to critical hits when this attack phase began.
    pub attack_crit_start: u8,
    pub arm_shoulder_hit: [bool; 2],
    pub arm_upper_hit: [bool; 2],      // Core p.98: +1 to hit
    pub arm_has_lower: [bool; 2],
    pub arm_has_hand: [bool; 2],
    /// Core p.127. A flooded leg is still present.
    pub leg_breached: [bool; 2],
    /// Flooded locations other than legs. Their slots are still present.
    pub hull_breaches: u8,
    pub leg_hip_hit: [bool; 2],        // 0=LL, 1=RL (Core pp.99, 110)
    pub leg_upper_lower_hits: [u8; 2],
    pub leg_foot_hit: [bool; 2],       // -1 MP, no piloting modifier (Core pp.110-111)

    pub heat: i16,
    pub active_heat_sinks: u8,
    pub leg_heat_sinks: u8, // heat sinks in the legs, for Depth 1 cooling
    pub active_jump_jets: u8,
    /// Improved jump jets: two slots each, half the heat.
    pub improved_jets: bool,

    pub weapons: [MountedWeapon; MAX_WEAPONS],
    pub num_weapons: u8,
    pub ammo: [AmmoBin; MAX_AMMO_BINS],
    pub num_ammo: u8,

    pub damage_taken_this_phase: u16,
    pub arm_fired_this_turn: [bool; 2],
    /// Virtual Reality Piloting Pod (Interstellar Operations: Alternate Eras p.63): Gunnery -1, Piloting -2; under
    /// hostile ECM no weapon attacks and Piloting +3.
    pub vr_pod: bool,
    /// Hostile ECM blinds the pod: Piloting +3. Kept by `combat::refresh_pods`.
    pub pod_blind: bool,
    /// Cockpit type (`COCKPIT_*`, Core p.203). MegaMek treats the VR pod as torso-mounted for damage.
    pub cockpit: u8,
    /// Core p.203: the command console's second MechWarrior. The `pilot_*` fields always hold the current pilot;
    /// `console_seat` is true while that is the second slot's.
    pub crew2: crate::equipment_rules::Warrior,
    pub console_seat: bool,
    /// Core p.62: the arms are reversed this turn. Cleared at the turn's end.
    pub arms_reversed: bool,
    /// Core pp.102-103: outside heat gained this turn, at most 15.
    pub outside_heat: u8,
    /// Bogged down in liquid magma (`ground.rs`): no move, no kick, -2 to hit it.
    pub stuck: bool,
    /// Fell in liquid magma: once free and on its feet it is stuck again (Tactical Operations: Advanced Rules p.60).
    pub held_prone: bool,
    /// Magma heat gained this turn, outside the cap of `outside_heat`.
    pub magma_heat: u8,
    /// The last magma crust that broke under this unit; the board is told by the server.
    pub sunk: Option<Coord>,
    /// The weather, the same for every unit.
    pub weather: Weather,
    /// Low Visibility (Core p.121): 0 none, 1 its shots are at +1, 2 its sensor check of this turn ignores that.
    pub obscured: u8,
    /// Core p.37: 0 on the map; k > 0 waits to walk on from zone k - 1 of `map_entry::edge_hexes`. Its
    /// `pos` is then a parking hex that it does not occupy.
    pub walk_on: u8,
    /// On the bot's side, but another player moves it. It cannot be named as the spotter of a bot's unit.
    pub ally: bool,
    /// Core pp.79, 90, 97: the hex where each severed limb (left arm, right arm, left leg, right leg) lies until it
    /// is picked up.
    pub limbs_left: [Option<Coord>; 4],
    /// Core pp.69-70: this unit spots for indirect fire this turn (+1 to its own attacks).
    pub spotting: bool,
    pub leg_fired_this_turn: [bool; 2],
    pub weapon_heat_this_turn: u8,
    pub total_damage_dealt: u32,
    /// New equipment, by `x6()` and `x6_mut()`: see x6.rs.
    pub(crate) x6: crate::x6::Kept<crate::x6::MechX6>,
}
crate::x6::debug_x6!(Mech {
    id, team, template_id, name_buf, name_len, tonnage, bv, is_clan, mixed_tech, engine_type, double_heat_sinks, clan_sinks,
    base_walk, base_jump, gunnery, piloting, pilot_hits, pilot_unconscious, pilot_ko_this_round, pos, facing, torso_twist,
    twisted_in_weapon_phase, prone, shutdown, alive, moved_this_turn, move_mode, hexes_moved, movement_heat,
    used_minimum_movement, charge, mwin, run_only, boosters, armor, max_armor, internal, max_internal, crits, crit_hit,
    crit_counts, has_case, has_case_ii, has_ecm, has_bap, probe_range, probe_in_suite, probe_jammed, has_tag, tagged, ams,
    ams_ammo, ams_shots_this_turn, has_tsm, has_stealth_armor, stealth_active, has_targeting_computer, melee_weapon, claw,
    narc_attached, engine_hits, side_engine_hits, gyro_hits, sensor_hits, life_support_hit, pending_con_roll,
    attack_crit_start, arm_shoulder_hit, arm_upper_hit, arm_has_lower, arm_has_hand, leg_breached, hull_breaches,
    leg_hip_hit, leg_upper_lower_hits, leg_foot_hit, heat, active_heat_sinks, leg_heat_sinks, active_jump_jets,
    improved_jets, weapons, num_weapons, ammo, num_ammo, damage_taken_this_phase, arm_fired_this_turn, vr_pod, pod_blind,
    cockpit, crew2, console_seat, arms_reversed, outside_heat, stuck, held_prone, magma_heat, sunk, weather, obscured,
    walk_on, ally, limbs_left, spotting, leg_fired_this_turn, weapon_heat_this_turn, total_damage_dealt,
});

impl Mech {
    pub fn hull_breached(&self, location: usize) -> bool {
        location < 8 && self.hull_breaches & (1 << location) != 0
    }

    /// The shoulder of arm `arm` (0 left, 1 right) works. In a breached arm nothing does (Core p.127).
    pub fn shoulder_works(&self, arm: usize) -> bool {
        let loc = [LOC_LA, LOC_RA][arm];
        self.internal[loc] > 0 && !self.arm_shoulder_hit[arm] && !self.hull_breached(loc)
    }

    pub fn leg_flooded(&self, location: usize) -> bool {
        match location {
            crate::big_meks::CL => self.x6().center_leg[4]!=0,
            LOC_LL => self.leg_breached[0],
            LOC_RL => self.leg_breached[1],
            _ => crate::quad6::front_leg_flooded(self, location),
        }
    }

    /// Ammunition in `location` cannot be fired. It can still explode (Core p.127).
    pub fn bins_flooded(&self, location: usize) -> bool {
        self.hull_breached(location) || self.leg_flooded(location)
    }

    pub fn leg_unusable(&self, location: usize) -> bool {
        if location==crate::big_meks::CL {return self.x6().center_leg[1]==0 || self.leg_flooded(location);}
        self.internal[location] == 0 || self.leg_flooded(location)
    }

    pub fn structure_at(&self,loc:usize)->u8 {
        if loc==crate::big_meks::CL {self.x6().center_leg[1]} else {self.internal[loc]}
    }

    pub fn leg_armor(&self,loc:usize)->u8 {
        if loc==crate::big_meks::CL {self.x6().center_leg[0]} else {self.armor[loc]}
    }

    #[inline]
    pub fn name(&self) -> &str {
        std::str::from_utf8(&self.name_buf[..self.name_len as usize]).unwrap_or("")
    }

    #[inline]
    pub fn total_armor(&self) -> u32 {
        self.armor.iter().map(|&v| v as u32).sum::<u32>() + u32::from(self.x6().center_leg[0])
    }

    #[inline]
    pub fn total_max_armor(&self) -> u32 {
        self.max_armor.iter().map(|&v| v as u32).sum::<u32>() + u32::from(self.x6().center_leg[2])
    }

    #[inline]
    pub fn total_internal(&self) -> u32 {
        self.internal.iter().map(|&v| v as u32).sum::<u32>() + u32::from(self.x6().center_leg[1])
    }

    #[inline]
    pub fn total_max_internal(&self) -> u32 {
        self.max_internal.iter().map(|&v| v as u32).sum::<u32>() + if self.is_tripod() {u32::from(self.max_internal[LOC_LL])} else {0}
    }

    #[inline]
    pub fn health_frac(&self) -> f32 {
        if !self.alive {
            return 0.0;
        }
        let cur = (self.total_armor() + self.total_internal()) as f32;
        let max = (self.total_max_armor() + self.total_max_internal()).max(1) as f32;
        cur / max
    }

    /// Triple-Strength Myomer is active at heat 9 or more.
    #[inline]
    pub const fn tsm_active(&self) -> bool {
        self.has_tsm && self.heat >= 9
    }

    /// MP lost to heat.
    #[inline]
    pub const fn heat_mp_penalty(&self) -> u8 {
        if self.heat >= 25 {
            5
        } else if self.heat >= 20 {
            4
        } else if self.heat >= 15 {
            3
        } else if self.heat >= 10 {
            2
        } else if self.heat >= 5 {
            1
        } else {
            0
        }
    }

    /// To-hit modifier from heat.
    #[inline]
    pub const fn heat_fire_mod(&self) -> i32 {
        if self.heat >= 24 {
            4
        } else if self.heat >= 17 {
            3
        } else if self.heat >= 13 {
            2
        } else if self.heat >= 8 {
            1
        } else {
            0
        }
    }

    /// Cooling per turn: 1 per single sink, 2 per double.
    #[inline]
    pub fn sink_cooling(&self) -> u8 {
        let x = self.x6();
        let on = crate::sinks6::physical_on(self, x.sinks_off);
        // Core p.204
        let wing = if x.wing != 0 { 3u8.saturating_sub(x.wing_hits) } else { 0 };
        (if self.double_heat_sinks { on.saturating_mul(2) } else { on }).saturating_add(wing).saturating_add(x.prototype_sinks * 2)
    }

    /// Fully submerged cooling in the shot and move forecasts (Core p.103).
    #[inline]
    pub fn deep_water_cooling(&self) -> u8 {
        if self.x6().laser_sinks() || self.x6().compact_sinks() {
            self.sink_cooling().min(6)
        } else {
            self.active_heat_sinks.min(6)
        }
    }

    /// What the leg heat sinks add under water, for a unit standing in Depth 1 (Core p.103): 1 a single sink, 2 a double one, 6 at most.
    #[inline]
    pub fn submerged_leg_sink_cooling(&self) -> u8 {
        if self.x6().compact_sinks() || self.x6().laser_sinks() {
            return crate::sinks6::advanced_water(self, 1, false);
        }
        let points = if self.double_heat_sinks { 2 } else { 1 };
        let all = self.leg_heat_sinks.saturating_mul(points).saturating_add(self.x6().prototype_leg_sinks * 2);
        if all < 6 { all } else { 6 }
    }

    /// `sink_cooling` with what extreme cold adds or extreme heat takes away.
    #[inline]
    pub fn base_cooling(&self) -> u8 {
        self.sink_cooling().saturating_add_signed(self.weather.cooling)
    }

    /// Hip damage or a destroyed leg (Core pp.47, 90).
    #[inline]
    pub fn has_hip_or_leg_level_restriction(&self) -> bool {
        if self.is_quad() { return crate::quad6::level_restricted(self); }
        self.is_tripod() && (self.leg_unusable(crate::big_meks::CL) || self.center_damage().hip)
            || self.leg_unusable(LOC_LL)
            || self.leg_unusable(LOC_RL)
            || self.leg_hip_hit[0]
            || self.leg_hip_hit[1]
    }

    /// Omitted from movement and initiative (Core pp.41, 49).
    #[inline]
    pub fn is_immobile(&self) -> bool {
        if !self.alive || self.shutdown || self.pilot_unconscious {
            return true;
        }
        self.all_legs_lost()
    }

    /// Core pp.90, 238.
    #[inline]
    pub fn all_legs_lost(&self) -> bool {
        if self.is_tripod() {return crate::quad6::legs_lost(self)>=2;}
        self.leg_unusable(LOC_LL) && self.leg_unusable(LOC_RL) && (!self.is_quad() || self.leg_unusable(LOC_LA) && self.leg_unusable(LOC_RA))
    }

    /// Core p.98. A destroyed gyro restricts movement but does not make the unit immobile.
    #[inline]
    /// The unit has begun its move, so no other may move now.
    pub fn mid_move(&self) -> bool {
        self.mwin.is_some() || self.run_only
    }

    pub fn has_destroyed_gyro(&self) -> bool {
        // Reading E6-R7: a heavy-duty gyro is destroyed by the fourth hit (Core p.98).
        self.gyro_hits >= if self.x6().gyro_kind == 1 { 4 } else { 2 }
    }

    #[inline]
    pub fn legs_forcing_running_psr(&self) -> u8 {
        if self.is_quad() { return crate::quad6::running_checks(self); }
        let mut n = u8::from(self.is_tripod() && (self.leg_unusable(crate::big_meks::CL)||self.center_damage().hip));
        if self.leg_unusable(LOC_LL) || self.leg_hip_hit[0] {
            n += 1;
        }
        if self.leg_unusable(LOC_RL) || self.leg_hip_hit[1] {
            n += 1;
        }
        n
    }

    #[inline]
    pub fn legs_forcing_landing_psr(&self) -> u8 {
        if self.is_quad() { return crate::quad6::landing_checks(self); }
        let mut n = u8::from(self.is_tripod() && (self.leg_unusable(crate::big_meks::CL)||self.x6().center_leg[3]&15!=0));
        if self.leg_unusable(LOC_LL)
            || self.leg_hip_hit[0]
            || self.leg_upper_lower_hits[0] > 0
            || self.leg_foot_hit[0]
        {
            n += 1;
        }
        if self.leg_unusable(LOC_RL)
            || self.leg_hip_hit[1]
            || self.leg_upper_lower_hits[1] > 0
            || self.leg_foot_hit[1]
        {
            n += 1;
        }
        n
    }

    /// Actuator damage leaves at least 1 MP; heat can then reduce it to 0.
    pub fn effective_walk_mp(&self) -> u8 {
        self.walk_before_weather().saturating_sub(self.weather.wind_mp)
    }

    fn walk_before_weather(&self) -> u8 {
        if self.is_immobile() {
            return 0;
        }
        if self.x6().tracked { return self.tracked_walk(); }
        if self.is_quad() { return crate::quad6::walk_mp(self); }
        if self.leg_unusable(LOC_LL) || self.leg_unusable(LOC_RL) || self.is_tripod() && self.leg_unusable(crate::big_meks::CL) {
            return crate::build6::one_leg_walk(self);
        }
        let mut mp = self.base_walk as i32 - i32::from(crate::melee6::walk_loss(self));
        if self.is_tripod() {let l=self.center_damage(); mp-=i32::from(l.hip)+i32::from(l.actuators)+i32::from(l.foot);}
        if self.leg_hip_hit[0] { mp -= 1; }
        if self.leg_hip_hit[1] { mp -= 1; }
        mp -= (self.leg_upper_lower_hits[0] + self.leg_upper_lower_hits[1]) as i32;
        if self.leg_foot_hit[0] { mp -= 1; }
        if self.leg_foot_hit[1] { mp -= 1; }
        mp = mp.max(1);
        mp -= self.heat_mp_penalty() as i32 + crate::mek_c::walk_loss(self);
        if self.tsm_active() {
            mp += 2;
        }
        mp.max(0) as u8
    }

    /// Rounded up after all Walk modifiers.
    pub fn effective_run_mp(&self) -> u8 {
        let walk = self.effective_walk_mp();
        walk.saturating_add(walk.div_ceil(2)).saturating_sub(crate::armour6::run_penalty(self))
    }

    pub fn effective_jump_mp(&self) -> u8 {
        if self.is_immobile() || self.prone {
            return 0;
        }
        if self.has_mechanical_jump() {
            return crate::melee6::jump_mp(self, self.x6().jump_booster).saturating_sub(u8::from(crate::mek_c::modular(self)));
        }
        crate::melee6::jump_mp(self, crate::cooling6::jump_mp(self)).saturating_sub(u8::from(crate::mek_c::modular(self)))
    }

    #[inline]
    pub fn tmm(&self) -> i32 {
        self.earned_tmm() - if self.is_immobile(){4}else{0}
    }

    /// Core p.63: the modifier stays if a fall or immobility follows the move.
    #[inline]
    pub fn earned_tmm(&self) -> i32 {
        let base = match self.hexes_moved {
            0..=2 => 0,
            3..=4 => 1,
            5..=6 => 2,
            7..=9 => 3,
            10..=17 => 4,
            _ => 5,
        };
        if self.move_mode == MoveMode::Jump {
            base + 1
        } else {
            base
        }
    }

    /// Attacker movement modifier: 0, +1, +2 or +3 by mode (Core pp.63, 70). The +2 for firing prone (p.67) is
    /// separate.
    #[inline]
    pub fn movement_mode_mod(&self) -> i32 {
        match self.move_mode {
            MoveMode::Stationary => 0,
            MoveMode::Walk => 1,
            MoveMode::Run => 2,
            MoveMode::Jump => 3,
        }
    }

    /// Spotter movement modifier (Core p.70).
    #[inline]
    pub fn spotter_move_mod(&self) -> i32 {
        if !crate::move_rules::on(crate::move_rules::SPOTTER_MOVE_MOD) { self.attacker_move_mod() } else { self.movement_mode_mod() }
    }

    /// Movement modifier plus +2 while prone, cumulative (Core p.68).
    #[inline]
    pub fn attacker_move_mod(&self) -> i32 {
        // Core pp.63, 67. Prone firing is additional to movement.
        let movement = match self.move_mode {
            MoveMode::Stationary => 0,
            MoveMode::Walk => 1,
            MoveMode::Run => 2,
            MoveMode::Jump => 3,
        };
        movement + if self.prone && self.tripod_props() { 1 } else if self.prone && !crate::quad6::prone_free(self) { 2 } else { 0 }
    }

    #[inline]
    pub fn ammo_for(&self, wtype: WeaponType) -> u16 {
        let wtype = wtype.ammunition();
        let mut total = 0u16;
        for i in 0..(self.num_ammo as usize) {
            let b = self.ammo[i];
            if !b.destroyed && b.wtype == wtype && !crate::mek_mortars::carried(b.munition) && !self.bins_flooded(b.loc as usize) {
                total = total.saturating_add(b.shots);
            }
        }
        total
    }

    /// The bin MegaMek draws from: the first usable one in equipment order (LL, RL, LA, RA, LT, RT, CT, HD; slots
    /// ascending).
    pub fn megamek_ammo_bin(&self, wtype: WeaponType) -> Option<usize> {
        let wtype = wtype.ammunition();
        const JAVA_INDEX: [u8; 8] = [0, 1, 3, 2, 5, 4, 7, 6]; // simulator location -> MegaMek location index
        let mut best: Option<((u8, usize), usize)> = None;
        for i in 0..(self.num_ammo as usize) {
            let b = self.ammo[i];
            if b.destroyed || b.wtype != wtype || b.shots == 0 || crate::mek_mortars::carried(b.munition) || self.bins_flooded(b.loc as usize) {
                continue;
            }
            let loc = b.loc as usize;
            let slot = self.crits[loc].iter().position(|c| *c == CritSlot::Ammo(i as u8)).unwrap_or(12);
            let key = (7 - JAVA_INDEX[loc], slot);
            if best.is_none_or(|(k, _)| key < k) {
                best = Some((key, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// One shot of `wtype` from bin `bin` while it can supply it, else as `consume_ammo`.
    pub fn consume_ammo_from(&mut self, wtype: WeaponType, bin: u8) -> bool {
        if bin != crate::combat::BIN_AUTO && crate::game_rules::on(crate::game_rules::NAMED_BIN) && crate::equipment_rules::bin_usable(self, wtype, bin as usize) {
            self.ammo[bin as usize].shots -= 1;
            return true;
        }
        self.consume_ammo(wtype)
    }

    pub fn consume_ammo(&mut self, wtype: WeaponType) -> bool {
        let wtype = wtype.ammunition();
        if let Some(pick) = crate::equipment_rules::choose_bin(self, wtype) { // Core p.72: the player's choice
            return match pick {
                Some(i) => {
                    self.ammo[i].shots -= 1;
                    true
                }
                None => false,
            };
        }
        if crate::attack_rules::on(crate::attack_rules::AUTOMATIC_BIN) {
            return match self.megamek_ammo_bin(wtype) {
                Some(i) => {
                    self.ammo[i].shots -= 1;
                    true
                }
                None => false,
            };
        }
        for i in 0..(self.num_ammo as usize) {
            if self.bins_flooded(self.ammo[i].loc as usize) { continue; }
            let b = &mut self.ammo[i];
            if !b.destroyed && b.wtype == wtype && b.shots > 0 && !crate::mek_mortars::carried(b.munition) {
                b.shots -= 1;
                return true;
            }
        }
        false
    }

    pub fn add_ams(&mut self, loc: usize, rear: bool) -> bool {
        let Some(free) = self.ams.iter_mut().find(|x| !x.mounted) else { return false };
        *free = Ams { mounted: true, lost: false, loc: loc as u8, rear };
        true
    }

    /// A critical hit takes one system of its location.
    pub(crate) fn lose_ams(&mut self, loc: usize) {
        if let Some(x) = self.ams.iter_mut().find(|x| x.mounted && !x.lost && usize::from(x.loc) == loc) {
            x.lost = true;
        }
    }

    pub fn ams_works(&self, x: &Ams) -> bool {
        x.mounted && !x.lost && self.internal[usize::from(x.loc)] > 0 && !self.bins_flooded(usize::from(x.loc))
    }

    pub fn num_ams(&self) -> u8 {
        self.ams.iter().filter(|x| self.ams_works(x)).count() as u8
    }

    pub fn has_ams(&self) -> bool {
        self.num_ams() > 0
    }

    pub fn consume_ams_round(&mut self) {
        if self.ams_ammo == 0 { return; }
        for i in 0..self.num_ammo as usize {
            if self.ams_rounds(i) > 0 {
                self.ammo[i].shots -= 1;
                break;
            }
        }
        self.ams_ammo -= 1;
    }

    /// The rounds that bin `i` can give an anti-missile system.
    fn ams_rounds(&self, i: usize) -> u16 {
        let b = self.ammo[i];
        if b.wtype.is_ams_ammo() && !b.destroyed && !self.bins_flooded(b.loc as usize) { b.shots } else { 0 }
    }

    /// Set `ams_ammo` from the bins, after a unit's state was imported.
    pub fn count_ams_ammo(&mut self) {
        self.ams_ammo = (0..self.num_ammo as usize).map(|i| self.ams_rounds(i)).sum();
    }

    pub fn has_live_ammo(&self) -> bool {
        for i in 0..(self.num_ammo as usize) {
            let b = self.ammo[i];
            if !b.destroyed && b.shots > 0 && crate::fire6::explosion_per_shot(&b) > 0 {
                return true;
            }
        }
        false
    }

    /// Piloting modifier from damage: gyro hit +2, destroyed leg +4, destroyed hip +1, upper or lower leg +1, foot 0.
    #[inline]
    /// Cockpit modifier to piloting rolls: small or torso-mounted +1 (Core pp.111, 203), VR pod -2, or +3
    /// while hostile ECM blinds it.
    pub fn cockpit_psr_mod(&self) -> i32 {
        let vr = if self.vr_pod && crate::move_rules::on(crate::move_rules::VR_POD) { if self.pod_blind { 3 } else { -2 } } else { 0 };
        let k = if crate::attack_rules::on(crate::attack_rules::COCKPIT_TYPES) && matches!(self.cockpit, COCKPIT_SMALL | COCKPIT_TORSO) { 1 } else { 0 };
        vr + k + self.sensor_physical_mod() // Core p.203
    }

    /// Out in Core's Wind (p.121).
    #[inline]
    pub fn in_wind(&self) -> bool {
        self.weather.core_wind && self.x6().stand != crate::bld6::INSIDE
    }

    /// The current surface matters when an entry or collapse changes shelter (Core p.121).
    #[inline]
    pub fn weather_psr(&self) -> i32 {
        let wind = if self.x6().stand == crate::bld6::INSIDE { self.weather.wind_psr } else { 0 };
        i32::from(self.weather.balance) - i32::from(wind)
    }

    /// Every piloting modifier the unit itself carries: damage and cockpit.
    pub fn psr_forecast_mod(&self) -> i32 {
        self.psr_damage_mod() + self.weather_psr() + if crate::attack_rules::on(crate::attack_rules::COCKPIT_TYPES) { self.cockpit_psr_mod() } else { 0 }
    }

    /// Core p.62: neither arm was built with a lower arm or hand actuator, no weapon is split between a torso and an
    /// arm, and the unit is not prone.
    pub fn can_reverse_arms(&self) -> bool {
        crate::attack_rules::on(crate::attack_rules::ARM_REVERSAL) && !self.prone && !self.is_quad()
            && [LOC_LA, LOC_RA].iter().all(|&l| !self.crits[l].iter().any(|c| matches!(c, CritSlot::LowerArm | CritSlot::Hand)))
            && !self.weapons[..self.num_weapons as usize].iter().any(|w| w.loc2.is_some() && w.arm().is_some())
    }

    /// Torso-mounted cockpit or VR pod, as MegaMek's `hasTorsoMountedCockpit`.
    #[inline]
    pub fn torso_cockpit(&self) -> bool {
        crate::attack_rules::on(crate::attack_rules::COCKPIT_TYPES) && matches!(self.cockpit, COCKPIT_TORSO | COCKPIT_VR)
    }

    pub fn psr_damage_mod(&self) -> i32 {
        let mut m = i32::from(crate::mek_c::modular(self)) + i32::from(self.x6().status().taser_penalty) + crate::armour6::psr_mod(self) + crate::gear6::psr_mod(self) + if self.x6().gyro_kind == 1 { i32::from(self.gyro_hits) } else if self.gyro_hits > 0 { 2 } else { 0 };
        m += i32::from(self.x6().industrial_tsm);
        if self.is_quad() { return m + crate::quad6::psr_mod(self); }
        if self.is_tripod() {
            let l=self.center_damage();
            m += self.pilot_bonus() - i32::from(self.tripod_stable())
                + if self.leg_unusable(crate::big_meks::CL) {4} else {i32::from(l.hip)+i32::from(l.actuators)};
        }
        if self.leg_unusable(LOC_LL) {
            m += 4;
        } else {
            if self.leg_hip_hit[0] { m += 1; }
            m += self.leg_upper_lower_hits[0] as i32;
        }
        if self.leg_unusable(LOC_RL) {
            m += 4;
        } else {
            if self.leg_hip_hit[1] { m += 1; }
            m += self.leg_upper_lower_hits[1] as i32;
        }
        m
    }

    /// Arm weapon modifier (Core pp.97-98): shoulder +4, upper arm +1, lower arm 0.
    #[inline]
    pub fn arm_fire_mod(&self, loc: usize) -> i32 {
        let arm = match loc {
            LOC_LA => 0,
            LOC_RA => 1,
            _ => return 0,
        };
        if self.arm_shoulder_hit[arm] {
            4
        } else if self.arm_upper_hit[arm] {
            1
        } else {
            0
        }
    }

    /// Core pp.69, 81: +2 per upper or lower leg actuator, +1 per foot. Damage in either leg applies to every kick.
    #[inline]
    pub fn kick_actuator_mod(&self) -> i32 {
        2 * (i32::from(self.leg_upper_lower_hits[0]) + i32::from(self.leg_upper_lower_hits[1]))
            + i32::from(self.leg_foot_hit[0])
            + i32::from(self.leg_foot_hit[1])
    }

    /// Core pp.69, 82: hand +1, lower arm +2, upper arm +2, missing by design or destroyed.
    #[inline]
    pub fn punch_actuator_mod(&self, arm: usize) -> i32 {
        2 * i32::from(self.arm_upper_hit[arm])
            + 2 * i32::from(!self.arm_has_lower[arm])
            + i32::from(!self.arm_has_hand[arm])
    }

    /// Core p.82: lower arm +2, upper arm +2. A destroyed shoulder or hand forbids the attack.
    #[inline]
    pub fn melee_actuator_mod(&self, arm: usize) -> i32 {
        2 * i32::from(self.arm_upper_hit[arm]) + 2 * i32::from(!self.arm_has_lower[arm])
    }

    #[inline]
    pub fn weapon_ready(&self, idx: usize) -> bool {
        if idx >= self.num_weapons as usize {
            return false;
        }
        let w = self.weapons[idx];
        if w.destroyed || self.internal[w.loc as usize] == 0 || self.leg_flooded(w.loc as usize) || self.hull_breached(w.loc as usize) {
            return false;
        }
        if w.second_loc().is_some_and(|l| self.internal[l] == 0 || self.hull_breached(l)) {
            return false;
        }
        if !self.x6_empty() {
            let mount = self.mount(idx);
            if crate::melee6::weapon_barred(self, &w) || mount.flags & (MOUNT_JAMMED | MOUNT_FEED_BROKEN) != 0 {
                return false;
            }
            if *mount != WeaponX6::default() || self.x6().weap_off != 0 || self.x6().torpedo_bins != 0 {
                return crate::table6::ready(self, idx);
            }
        }
        let spec = w.wtype.spec();
        if spec.uses_ammo && self.ammo_for(w.wtype) == 0 {
            return false;
        }
        true
    }

    /// Core p.81: halved, rounded down, for each destroyed upper or lower leg actuator in either leg, after TSM; at
    /// least 1.
    #[inline]
    pub fn kick_damage(&self) -> u8 {
        if self.x6().talon != [0; 2] { return (0..2).map(|leg| crate::melee6::kick_damage(self, leg)).max().unwrap_or(0) as u8; }
        let mut base=self.tonnage/5;
        if self.physical_tsm(){base=base.saturating_mul(2)}
        if self.leg_hip_hit[0] || self.leg_hip_hit[1] || self.center_damage().hip {return 0}
        let mut losses=self.leg_upper_lower_hits[0]+self.leg_upper_lower_hits[1]+self.center_damage().actuators;
        while losses>0 {base/=2; losses-=1}
        if base==0 {1} else {base}
    }

    /// Core p.82: halved, rounded down, for the upper arm and again for the lower arm, after TSM; at least 1. A
    /// destroyed shoulder gives 0.
    #[inline]
    pub fn punch_damage(&self, arm: usize) -> u8 {
        if self.arm_shoulder_hit[arm] {
            return 0;
        }
        let mut base = crate::melee6::punch_base(self, arm);
        if self.physical_tsm() {
            base = base.saturating_mul(2);
        }
        if self.arm_shoulder_hit[arm]{return 0}
        // Core pp.82, 97-98. Apply each loss after base modifiers and round down.
        if self.arm_upper_hit[arm]{base/=2}
        if !self.arm_has_lower[arm]{base/=2}
        if base==0 {1} else {base}
    }

    /// Damage of a hatchet, sword, mace or club, doubled by active TSM.
    #[inline]
    pub fn melee_damage(&self, arm: usize) -> u8 {
        if crate::melee6::armed(self, arm) { return crate::melee6::weapon_damage(self, self.melee_weapon[arm], false) as u8; }
        let base = match self.melee_weapon[arm] {
            MeleeWeapon::None => 0,
            MeleeWeapon::Hatchet => (self.tonnage + 4) / 5,
            MeleeWeapon::Sword => ((self.tonnage + 9) / 10) + 1,
            MeleeWeapon::Mace => (self.tonnage + 3) / 4,
            MeleeWeapon::RetractableBlade => (self.tonnage + 9) / 10,
            MeleeWeapon::Club | MeleeWeapon::TreeClub => self.tonnage / 5, // Core p.79: tons / 5, rounded down
            // Core pp.194, 196. An active vibroblade has a damage of its own.
            MeleeWeapon::Lance => (self.tonnage + 4) / 5,
            MeleeWeapon::VibroSmall | MeleeWeapon::VibroMedium | MeleeWeapon::VibroLarge => (self.tonnage + 9) / 10 + 1,
            tool => return tool.tool_damage(self.physical_tsm()),
        };
        // Core p.82: actuator damage changes the target number, never the damage.
        if self.physical_tsm() { base.saturating_mul(2) } else { base }
    }

    /// Damage of a fall by one level or less, before the world's gravity.
    #[inline]
    pub const fn fall_damage_on_terra(&self) -> u8 {
        (self.tonnage + 9) / 10
    }
    /// What such a fall does here (Core pp.115, 121).
    #[inline]
    pub const fn fall_damage(&self) -> u8 {
        self.weather.fall(self.fall_damage_on_terra() as u32) as u8
    }

    pub fn push_crit(&mut self, loc: usize, slot: CritSlot) {
        let c = self.crit_counts[loc] as usize;
        let max_slots = if loc == LOC_HD || self.is_leg(loc) { 6 } else { 12 };
        if c < max_slots {
            self.crits[loc][c] = slot;
            self.crit_counts[loc] += 1;
        }
    }

    pub fn add_weapon(&mut self, wtype: WeaponType, loc: usize, rear_mounted: bool) -> Option<u8> {
        let idx = self.num_weapons;
        if (idx as usize) >= MAX_WEAPONS {
            return None;
        }
        self.weapons[idx as usize] = MountedWeapon {
            wtype,
            loc: loc as u8,
            rear_mounted,
            destroyed: false,
            ac_damaged: false,
            has_artemis_iv: false, artemis_v: false,
            has_apollo: false,
            loc2: None,
        };
        self.num_weapons += 1;
        let slots = wtype.spec().crit_slots;
        for _ in 0..slots {
            self.push_crit(loc, CritSlot::Weapon(idx));
        }
        Some(idx)
    }

    pub fn add_ammo(&mut self, wtype: WeaponType, loc: usize, tons: u8) {
        for _ in 0..tons {
            let idx = self.num_ammo;
            if (idx as usize) >= MAX_AMMO_BINS {
                return;
            }
            self.ammo[idx as usize] = AmmoBin {
                wtype,
                loc: loc as u8,
                shots: wtype.spec().ammo_per_ton,
                destroyed: false,
                munition: Munition::Standard,
            };
            self.num_ammo += 1;
            self.push_crit(loc, CritSlot::Ammo(idx));
        }
    }

    /// Core pp.91, 97. A destroyed side torso counts each engine slot in it once; critical hits elsewhere still
    /// count.
    pub(crate) fn record_engine_damage(&mut self, loc: usize, location_lost: bool) {
        let added = if matches!(loc, LOC_LT | LOC_RT) {
            let side = usize::from(loc == LOC_RT);
            let previous = self.side_engine_hits[side];
            let count = if location_lost {
                self.slot_width(self.engine_type.side_torso_engine_hits()).saturating_sub(previous)
            } else {
                1
            };
            self.side_engine_hits[side] = previous.saturating_add(count);
            count
        } else {
            debug_assert!(!location_lost);
            1
        };
        self.engine_hits = self.engine_hits.saturating_add(added);
        if self.engine_hits >= self.engine_limit() {
            self.alive = false;
        }
    }

    pub(crate) fn slots_per_sink(&self) -> u8 {
        self.slot_width(if !self.double_heat_sinks { 1 } else if self.clan_sinks { 2 } else { 3 })
    }

    /// Core pp.95, 98. Mark only the struck slot. Other slots of the same sink still absorb critical hits without a
    /// further loss of cooling.
    pub(crate) fn hit_sink_slot(&mut self, loc: usize, slot: usize) {
        if matches!(self.crits[loc][slot], CritSlot::CompactPair | CritSlot::DisabledPair) {
            if !self.crit_hit[loc][slot] {
                crate::sinks6::lost(self, loc, slot);
                self.crit_hit[loc][slot] = true;
                self.active_heat_sinks = self.active_heat_sinks.saturating_sub(1);
                if self.is_leg(loc) { self.leg_heat_sinks = self.leg_heat_sinks.saturating_sub(1); }
            }
            return;
        }
        debug_assert!(self.crits[loc][slot].ordinary_sink());
        let width = self.slots_per_sink() as usize;
        let slots = &self.crits[loc][..self.crit_counts[loc] as usize];
        let ordinal = slots[..slot].iter().filter(|&&s| s.ordinary_sink()).count();
        let already_lost = slots.iter().enumerate()
            .filter(|&(_, &s)| s.ordinary_sink())
            .skip(ordinal / width * width)
            .take(width)
            .any(|(i, _)| self.crit_hit[loc][i]);
        self.crit_hit[loc][slot] = true;
        if !already_lost {
            crate::sinks6::lost(self, loc, slot);
            self.active_heat_sinks = self.active_heat_sinks.saturating_sub(1);
            if self.is_leg(loc) {
                self.leg_heat_sinks = self.leg_heat_sinks.saturating_sub(1);
            }
        }
    }

    pub fn add_heat_sinks(&mut self, loc: usize, count: u8) {
        for _ in 0..count {
            for _ in 0..self.slots_per_sink() {
                self.push_crit(loc, CritSlot::HeatSink);
            }
            if self.is_leg(loc) {
                self.leg_heat_sinks += 1;
            }
        }
    }

    pub fn add_jump_jets(&mut self, loc: usize, count: u8) {
        for _ in 0..count {
            self.push_crit(loc, CritSlot::JumpJet);
        }
    }

    pub fn new_empty(
        id: u8,
        team: u8,
        template_id: u8,
        name: &str,
        tonnage: u8,
        bv: u16,
        is_clan: bool,
        engine_type: EngineType,
        double_heat_sinks: bool,
        walk: u8,
        jump: u8,
        heat_sinks: u8,
        armor: [u8; 11],
        has_lower_arms: [bool; 2],
        has_hands: [bool; 2],
    ) -> Self {
        let internal = internal_structure_for_tonnage(tonnage);
        let mut name_buf = [0u8; 48];
        let bytes = name.as_bytes();
        let name_len = bytes.len().min(48);
        name_buf[..name_len].copy_from_slice(&bytes[..name_len]);
        Self {
            id,
            team,
            template_id,
            name_buf: crate::design_name::intern(name_buf),
            name_len: name_len as u8,
            tonnage,
            bv,
            is_clan,
            mixed_tech: false,
            engine_type,
            double_heat_sinks,
            clan_sinks: is_clan,
            base_walk: walk,
            base_jump: jump,
            gunnery: 4,
            piloting: 5,
            pilot_hits: 0,
            pilot_unconscious: false,
            pilot_ko_this_round: false,
            pos: Coord::new(0, 0),
            facing: 0,
            torso_twist: 0,
            twisted_in_weapon_phase: false,
            prone: false,
            shutdown: false,
            alive: true,
            moved_this_turn: false,
            move_mode: MoveMode::Stationary,
            hexes_moved: 0,
            movement_heat: 0,
            used_minimum_movement: false,
            mwin: None,
            run_only: false,
            charge: None,
            boosters: Default::default(),
            armor,
            max_armor: armor,
            internal,
            max_internal: internal,
            crits: [[CritSlot::Empty; 12]; 8],
            crit_hit: [[false; 12]; 8],
            crit_counts: [0; 8],
            has_case: [is_clan; 8], // Clan 'Mechs have CASE in every location
            has_case_ii: [false; 8],
            has_ecm: false,
            has_bap: false,
            probe_range: 0,
            probe_in_suite: false,
            probe_jammed: false,
            has_tag: false,
            tagged: None,
            ams: [Ams::default(); MAX_AMS],
            ams_ammo: 0,
            ams_shots_this_turn: 0,
            has_tsm: false,
            has_stealth_armor: false,
            stealth_active: false,
            has_targeting_computer: false,
            melee_weapon: [MeleeWeapon::None; 3],
            claw: [false; 2],
            narc_attached: false,
            engine_hits: 0,
            side_engine_hits: [0; 2],
            gyro_hits: 0,
            sensor_hits: 0,
            life_support_hit: false,
            pending_con_roll: false,
            attack_crit_start: 0,
            arm_shoulder_hit: [false; 2],
            arm_upper_hit: [false; 2],
            arm_has_lower: has_lower_arms,
            arm_has_hand: has_hands,
            leg_breached: [false; 2],
            hull_breaches: 0,
            leg_hip_hit: [false; 2],
            leg_upper_lower_hits: [0; 2],
            leg_foot_hit: [false; 2],
            heat: 0,
            active_heat_sinks: heat_sinks,
            leg_heat_sinks: 0,
            active_jump_jets: jump,
            improved_jets: false,
            weapons: [MountedWeapon {
                wtype: WeaponType::SmallLaser,
                loc: 0,
                rear_mounted: false,
                destroyed: true,
                ac_damaged: false,
                has_artemis_iv: false, artemis_v: false,
                has_apollo: false,
                loc2: None,
            }; MAX_WEAPONS],
            num_weapons: 0,
            ammo: [AmmoBin {
                wtype: WeaponType::MachineGun,
                loc: 0,
                shots: 0,
                destroyed: true,
                munition: Munition::Standard,
            }; MAX_AMMO_BINS],
            num_ammo: 0,
            damage_taken_this_phase: 0,
            arm_fired_this_turn: [false; 2],
            vr_pod: false,
            pod_blind: false,
            cockpit: 0,
            crew2: crate::equipment_rules::Warrior::default(),
            console_seat: false,
            arms_reversed: false,
            outside_heat: 0,
            stuck: false,
            held_prone: false,
            magma_heat: 0,
            sunk: None,
            weather: Weather::default(),
            obscured: 0,
            walk_on: 0,
            ally: false,
            limbs_left: [None; 4],
            spotting: false,
            leg_fired_this_turn: [false; 2],
            weapon_heat_this_turn: 0,
            total_damage_dealt: 0,
            x6: Kept::NONE,
        }
    }

    fn new_chassis(
        id: u8,
        team: u8,
        template_id: u8,
        name: &'static str,
        tonnage: u8,
        bv: u16,
        walk: u8,
        jump: u8,
        heat_sinks: u8,
        armor: [u8; 11],
        has_lower_arms: [bool; 2],
        has_hands: [bool; 2],
    ) -> Self {
        let mut m = Self::new_empty(
            id,
            team,
            template_id,
            name,
            tonnage,
            bv,
            false,
            EngineType::Standard,
            false,
            walk,
            jump,
            heat_sinks,
            armor,
            has_lower_arms,
            has_hands,
        );

        m.push_crit(LOC_HD, CritSlot::LifeSupport);
        m.push_crit(LOC_HD, CritSlot::Sensors);
        m.push_crit(LOC_HD, CritSlot::Cockpit);
        m.push_crit(LOC_HD, CritSlot::Sensors);
        m.push_crit(LOC_HD, CritSlot::LifeSupport);

        for _ in 0..6 {
            m.push_crit(LOC_CT, CritSlot::Engine);
        }
        for _ in 0..4 {
            m.push_crit(LOC_CT, CritSlot::Gyro);
        }

        for (i, &loc) in [LOC_LA, LOC_RA].iter().enumerate() {
            m.push_crit(loc, CritSlot::Shoulder);
            m.push_crit(loc, CritSlot::UpperArm);
            if has_lower_arms[i] {
                m.push_crit(loc, CritSlot::LowerArm);
            }
            if has_hands[i] {
                m.push_crit(loc, CritSlot::Hand);
            }
        }

        for &loc in &[LOC_LL, LOC_RL] {
            m.push_crit(loc, CritSlot::Hip);
            m.push_crit(loc, CritSlot::UpperLeg);
            m.push_crit(loc, CritSlot::LowerLeg);
            m.push_crit(loc, CritSlot::Foot);
        }

        m
    }

    /// One of 12 built-in BattleMechs (`template_id` in `0..12`).
    pub fn from_template(id: u8, team: u8, template_id: u8) -> Self {
        use WeaponType::*;
        match template_id % (NUM_TEMPLATES as u8) {
            0 => {
                let mut m = Self::new_chassis(
                    id, team, 0, "Locust LCT-1V", 20, 432, 8, 0, 10,
                    [8, 10, 8, 8, 4, 4, 8, 8, 2, 2, 2],
                    [false, false], [false, false],
                );
                m.add_weapon(MediumLaser, LOC_CT, false);
                m.add_weapon(MachineGun, LOC_LA, false);
                m.add_weapon(MachineGun, LOC_RA, false);
                m.add_ammo(MachineGun, LOC_CT, 1);
                m.add_heat_sinks(LOC_LT, 2);
                m.add_heat_sinks(LOC_RT, 2);
                m
            }
            1 => {
                let mut m = Self::new_chassis(
                    id, team, 1, "Jenner JR7-D", 35, 875, 7, 5, 10,
                    [7, 10, 8, 8, 4, 4, 6, 6, 3, 4, 4],
                    [false, false], [false, false],
                );
                m.add_weapon(MediumLaser, LOC_LA, false);
                m.add_weapon(MediumLaser, LOC_LA, false);
                m.add_weapon(MediumLaser, LOC_RA, false);
                m.add_weapon(MediumLaser, LOC_RA, false);
                m.add_weapon(SRM4, LOC_CT, false);
                m.add_ammo(SRM4, LOC_CT, 1);
                m.add_jump_jets(LOC_LT, 2);
                m.add_jump_jets(LOC_RT, 2);
                m.add_jump_jets(LOC_LL, 1);
                m.add_heat_sinks(LOC_LT, 1);
                m
            }
            2 => {
                let mut m = Self::new_chassis(
                    id, team, 2, "Panther PNT-9R", 35, 769, 4, 4, 13,
                    [9, 14, 10, 10, 10, 10, 12, 12, 7, 5, 5],
                    [true, true], [true, true],
                );
                m.add_weapon(PPC, LOC_RA, false);
                m.add_weapon(SRM4, LOC_CT, false);
                m.add_ammo(SRM4, LOC_LT, 1);
                m.add_jump_jets(LOC_LL, 2);
                m.add_jump_jets(LOC_RL, 2);
                m.add_heat_sinks(LOC_LT, 4);
                m.add_heat_sinks(LOC_RT, 4);
                m
            }
            3 => {
                let mut m = Self::new_chassis(
                    id, team, 3, "Wolverine WVR-6R", 55, 1101, 5, 5, 12,
                    [9, 20, 16, 16, 16, 16, 20, 20, 7, 6, 6],
                    [true, true], [true, true],
                );
                m.add_weapon(AC5, LOC_RA, false);
                m.add_weapon(MediumLaser, LOC_HD, false);
                m.add_weapon(SRM6, LOC_LT, false);
                m.add_ammo(AC5, LOC_LT, 1);
                m.add_ammo(SRM6, LOC_LT, 1);
                m.add_jump_jets(LOC_CT, 1);
                m.add_jump_jets(LOC_LL, 2);
                m.add_jump_jets(LOC_RL, 2);
                m.add_heat_sinks(LOC_RT, 2);
                m
            }
            4 => {
                let mut m = Self::new_chassis(
                    id, team, 4, "Hunchback HBK-4G", 50, 1041, 4, 0, 13,
                    [9, 26, 20, 20, 16, 16, 20, 20, 5, 4, 4],
                    [true, true], [true, true],
                );
                m.add_weapon(AC20, LOC_RT, false);
                m.add_weapon(MediumLaser, LOC_LA, false);
                m.add_weapon(MediumLaser, LOC_RA, false);
                m.add_weapon(SmallLaser, LOC_HD, false);
                m.add_ammo(AC20, LOC_LT, 2);
                m.add_heat_sinks(LOC_LT, 3);
                m.add_heat_sinks(LOC_LL, 1);
                m.add_heat_sinks(LOC_RL, 1);
                m
            }
            5 => {
                let mut m = Self::new_chassis(
                    id, team, 5, "Hunchback HBK-4P", 50, 1138, 4, 0, 23,
                    [9, 26, 20, 20, 16, 16, 20, 20, 5, 4, 4],
                    [true, true], [true, true],
                );
                for _ in 0..6 {
                    m.add_weapon(MediumLaser, LOC_RT, false);
                }
                m.add_weapon(MediumLaser, LOC_LA, false);
                m.add_weapon(MediumLaser, LOC_RA, false);
                m.add_weapon(SmallLaser, LOC_HD, false);
                m.add_heat_sinks(LOC_LT, 8);
                m.add_heat_sinks(LOC_RT, 3);
                m.add_heat_sinks(LOC_LL, 2);
                m.add_heat_sinks(LOC_RL, 2);
                m
            }
            6 => {
                let mut m = Self::new_chassis(
                    id, team, 6, "Centurion CN9-A", 50, 945, 4, 0, 10,
                    [9, 18, 13, 13, 16, 16, 16, 16, 7, 6, 6],
                    [true, true], [true, false],
                );
                m.add_weapon(AC10, LOC_RA, false);
                m.add_weapon(MediumLaser, LOC_CT, false);
                m.add_weapon(MediumLaser, LOC_CT, true);
                m.add_weapon(LRM10, LOC_LT, false);
                m.add_ammo(AC10, LOC_RT, 2);
                m.add_ammo(LRM10, LOC_LT, 2);
                m.add_heat_sinks(LOC_LL, 1);
                m.add_heat_sinks(LOC_RL, 1);
                m
            }
            7 => {
                let mut m = Self::new_chassis(
                    id, team, 7, "Catapult CPLT-C1", 65, 1399, 4, 4, 15,
                    [9, 24, 19, 19, 13, 13, 18, 18, 11, 8, 8],
                    [false, false], [false, false],
                );
                m.add_weapon(LRM15, LOC_LA, false);
                m.add_weapon(LRM15, LOC_RA, false);
                m.add_weapon(MediumLaser, LOC_CT, false);
                m.add_weapon(MediumLaser, LOC_CT, false);
                m.add_weapon(MediumLaser, LOC_LT, false);
                m.add_weapon(MediumLaser, LOC_RT, false);
                m.add_ammo(LRM15, LOC_LT, 1);
                m.add_ammo(LRM15, LOC_RT, 1);
                m.add_jump_jets(LOC_LT, 2);
                m.add_jump_jets(LOC_RT, 2);
                m.add_heat_sinks(LOC_LT, 2);
                m.add_heat_sinks(LOC_RT, 2);
                m.add_heat_sinks(LOC_LL, 1);
                m
            }
            8 => {
                let mut m = Self::new_chassis(
                    id, team, 8, "Thunderbolt TDR-5S", 65, 1335, 4, 0, 15,
                    [9, 30, 24, 24, 20, 20, 29, 29, 11, 6, 6],
                    [true, true], [true, true],
                );
                m.add_weapon(LargeLaser, LOC_RA, false);
                m.add_weapon(MediumLaser, LOC_LT, false);
                m.add_weapon(MediumLaser, LOC_LT, false);
                m.add_weapon(MediumLaser, LOC_LT, false);
                m.add_weapon(LRM15, LOC_RT, false);
                m.add_weapon(SRM2, LOC_LT, false);
                m.add_weapon(MachineGun, LOC_LA, false);
                m.add_weapon(MachineGun, LOC_LA, false);
                m.add_ammo(LRM15, LOC_RT, 2);
                m.add_ammo(SRM2, LOC_LT, 1);
                m.add_ammo(MachineGun, LOC_CT, 1);
                m.add_heat_sinks(LOC_LL, 2);
                m.add_heat_sinks(LOC_RL, 2);
                m.add_heat_sinks(LOC_RT, 1);
                m
            }
            9 => {
                let mut m = Self::new_chassis(
                    id, team, 9, "Warhammer WHM-6R", 70, 1299, 4, 0, 18,
                    [9, 22, 17, 17, 20, 20, 15, 15, 9, 8, 8],
                    [true, true], [false, false],
                );
                m.add_weapon(PPC, LOC_LA, false);
                m.add_weapon(PPC, LOC_RA, false);
                m.add_weapon(MediumLaser, LOC_LT, false);
                m.add_weapon(MediumLaser, LOC_RT, false);
                m.add_weapon(SmallLaser, LOC_LT, false);
                m.add_weapon(SmallLaser, LOC_RT, false);
                m.add_weapon(SRM6, LOC_RT, false);
                m.add_weapon(MachineGun, LOC_LT, false);
                m.add_weapon(MachineGun, LOC_RT, false);
                m.add_ammo(SRM6, LOC_CT, 1);
                m.add_ammo(MachineGun, LOC_CT, 1);
                m.add_heat_sinks(LOC_LT, 3);
                m.add_heat_sinks(LOC_RT, 2);
                m.add_heat_sinks(LOC_LL, 2);
                m.add_heat_sinks(LOC_RL, 1);
                m
            }
            10 => {
                let mut m = Self::new_chassis(
                    id, team, 10, "Awesome AWS-8Q", 80, 1605, 3, 0, 28,
                    [9, 30, 24, 24, 24, 24, 33, 33, 19, 10, 10],
                    [true, true], [true, false],
                );
                m.add_weapon(PPC, LOC_RA, false);
                m.add_weapon(PPC, LOC_RT, false);
                m.add_weapon(PPC, LOC_LT, false);
                m.add_weapon(SmallLaser, LOC_HD, false);
                m.add_heat_sinks(LOC_LT, 6);
                m.add_heat_sinks(LOC_RT, 6);
                m.add_heat_sinks(LOC_LA, 2);
                m.add_heat_sinks(LOC_LL, 2);
                m.add_heat_sinks(LOC_RL, 2);
                m
            }
            _ => {
                let mut m = Self::new_chassis(
                    id, team, 11, "Atlas AS7-D", 100, 1897, 3, 0, 20,
                    [9, 47, 32, 32, 34, 34, 41, 41, 14, 10, 10],
                    [true, true], [true, true],
                );
                m.add_weapon(AC20, LOC_RT, false);
                m.add_weapon(LRM20, LOC_LT, false);
                m.add_weapon(SRM6, LOC_LT, false);
                m.add_weapon(MediumLaser, LOC_LA, false);
                m.add_weapon(MediumLaser, LOC_RA, false);
                m.add_weapon(MediumLaser, LOC_CT, true);
                m.add_weapon(MediumLaser, LOC_CT, true);
                m.add_ammo(AC20, LOC_RT, 2);
                m.add_ammo(LRM20, LOC_LT, 2);
                m.add_ammo(SRM6, LOC_LT, 1);
                m.add_heat_sinks(LOC_LT, 4);
                m.add_heat_sinks(LOC_LL, 2);
                m.add_heat_sinks(LOC_RL, 2);
                m
            }
        }
    }
}

#[cfg(test)]
mod table_checks {
    use super::*;

    #[test]
    fn kept_cluster_sums_and_weapon_rows_are_the_made_ones() {
        for rack in 0..=u8::MAX {
            for roll_mod in -20..20 {
                assert_eq!(expected_cluster_hits(rack, roll_mod).to_bits(), expected_cluster_hits_made(rack, roll_mod).to_bits(), "{rack} {roll_mod}");
            }
        }
        for i in 0..WEAPON_TYPES {
            let t = unsafe { std::mem::transmute::<u8, WeaponType>(i as u8) };
            assert_eq!(format!("{:?}", t.spec()), format!("{:?}", t.spec_made()));
            assert_eq!(t.loads(), t.loads_made());
        }
    }
}
