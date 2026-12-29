//! Profiles for non-Core Mek weapons. Ammo remains specific to the weapon family.
use crate::mech::{base_spec, CritSlot, Mech, WeaponClass, WeaponSpec, WeaponType};
use crate::{hex::Board, rng::Rng};
use std::sync::OnceLock;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::mek_groups::on("BOT_MEK_B_WEAPONS"))
}

pub(crate) fn primitive_ppc_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::mek_groups::on("BOT_MEK_B_PRIMITIVE_PPC"))
}

pub(crate) fn prototypes_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::mek_groups::on("BOT_MEK_B_PROTOTYPES"))
}

impl WeaponType {
    pub fn lost_on_jam(self) -> bool {
        rolls_for_failure(self)
    }

    /// Prototype mounts keep their own profile when using a production bin.
    pub const fn ammunition(self) -> Self {
        use WeaponType::*;
        match self {
            PrototypeGauss => GaussRifle,
            PrototypeLB10X => LB10X,
            PrototypeLB10XSlug => LB10XSlug,
            PrototypeUltra10 => ClanUAC10,
            PrototypeStreak4 => ClanStreakSRM4,
            PrototypeStreak6 => ClanStreakSRM6,
            _ => self,
        }
    }
}

pub(crate) const fn row(weapon: WeaponType) -> WeaponSpec {
    use WeaponClass::{Ballistic, Energy, Missile};
    use WeaponType::*;

    let mut spec = match weapon {
        ImprovedLargeLaser => base_spec("Improved Large Laser", Energy, 8, 8, 0, 5, 10, 15, 1),
        LightBlazer => base_spec("Light Blazer", Energy, 6, 7, 0, 3, 6, 9, 2),
        EnhancedPPC => base_spec("Enhanced PPC", Energy, 15, 12, 0, 7, 14, 23, 3),
        ImprovedLRM15 => base_spec("Improved LRM 15", Missile, 5, 1, 6, 7, 14, 21, 2),
        ImprovedLRM20 => base_spec("Improved LRM 20", Missile, 6, 1, 6, 7, 14, 21, 4),
        ImprovedSRM6 => base_spec("Improved SRM 6", Missile, 4, 2, 0, 4, 8, 12, 2),
        PrimitivePPC => base_spec("Primitive Prototype PPC", Energy, 15, 10, 3, 6, 12, 18, 3),
        ImprovedAC5 => base_spec("Improved Autocannon/5", Ballistic, 1, 5, 3, 6, 12, 18, 2),
        ImprovedGauss => base_spec("Improved Gauss Rifle", Ballistic, 1, 15, 2, 7, 15, 22, 6),
        Hvac10 => base_spec("HVAC/10", Ballistic, 7, 10, 0, 6, 12, 20, 6),
        PrimitiveAC10 => base_spec("Autocannon/10 Primitive", Ballistic, 3, 10, 0, 5, 10, 15, 7),
        PrototypeGauss => base_spec("Prototype Gauss Rifle", Ballistic, 1, 15, 2, 7, 15, 22, 8),
        PrototypeLB10X | PrototypeLB10XSlug => base_spec("Prototype LB 10-X", Ballistic, 2, 10, 0, 6, 12, 18, 7),
        PrototypeUltra10 => base_spec("Prototype Ultra AC/10", Ballistic, 4, 10, 0, 6, 12, 18, 8),
        PrototypeStreak4 => base_spec("Prototype Streak SRM 4", Missile, 3, 2, 0, 3, 6, 9, 2),
        PrototypeStreak6 => base_spec("Prototype Streak SRM 6", Missile, 4, 2, 0, 3, 6, 9, 2),
        PrototypeClanERMedium => base_spec("Prototype Clan ER Medium Laser", Energy, 5, 5, 0, 4, 8, 12, 1),
        PrototypeClanERSmall => base_spec("Prototype Clan ER Small Laser", Energy, 2, 3, 0, 2, 4, 5, 1),
        PrototypeERLarge => base_spec("Prototype ER Large Laser", Energy, 12, 8, 0, 7, 14, 19, 2),
        PrototypeMediumPulse => base_spec("Prototype Medium Pulse Laser", Energy, 4, 6, 0, 2, 4, 6, 1),
        PrototypeRL10 => crate::equipment_rows::row(RocketLauncher10),
        PrototypeRL15 => crate::equipment_rows::row(RocketLauncher15),
        PrototypeRL20 => crate::equipment_rows::row(RocketLauncher20),
        FluidGun => base_spec("Fluid Gun", Ballistic, 0, 0, 0, 1, 2, 3, 2),
        NailRivet => base_spec("Nail/Rivet Gun", Ballistic, 0, 0, 0, 1, 1, 1, 1),
        _ => panic!("a weapon without a row"),
    };
    spec.is_clan = matches!(weapon, ImprovedLargeLaser | EnhancedPPC | ImprovedLRM15 | ImprovedLRM20
        | ImprovedSRM6 | ImprovedAC5 | ImprovedGauss | PrototypeUltra10 | PrototypeStreak4
        | PrototypeStreak6 | PrototypeClanERMedium | PrototypeClanERSmall | PrototypeRL10 | PrototypeRL15 | PrototypeRL20);
    match weapon {
        FluidGun | NailRivet => {
            spec.uses_ammo = true;
            spec.ammo_per_ton = if matches!(weapon, FluidGun) { 20 } else { 300 };
        }
        PrimitiveAC10 | PrototypeGauss | PrototypeLB10X | PrototypeLB10XSlug | PrototypeUltra10 => {
            spec.uses_ammo = true;
            spec.ammo_per_ton = if matches!(weapon, PrototypeGauss | PrimitiveAC10) { 8 } else { 10 };
            spec.is_gauss = matches!(weapon, PrototypeGauss);
            spec.explosive = spec.is_gauss;
            if matches!(weapon, PrototypeUltra10) { spec.max_shots = 2; }
            if matches!(weapon, PrototypeLB10X) {
                spec.is_lbx = true;
                spec.cluster_rack = 10;
                spec.cluster_group = 1;
                spec.damage = 1;
                spec.to_hit_mod = -1;
                spec.cluster_mod = -1;
            }
        }
        PrototypeStreak4 | PrototypeStreak6 => {
            // PrototypeStreakHandler extends SRMHandler. No lock or ammo refund.
            spec.uses_ammo = true;
            spec.cluster_rack = if matches!(weapon, PrototypeStreak4) { 4 } else { 6 };
            spec.ammo_per_ton = if matches!(weapon, PrototypeStreak4) { 25 } else { 15 };
            spec.cluster_group = 2;
            spec.to_hit_mod = -1;
            spec.cluster_mod = 4;
            spec.is_srm = true;
        }
        PrototypeERLarge => spec.to_hit_mod = 1,
        PrototypeMediumPulse => spec.to_hit_mod = -1,
        PrototypeRL10 | PrototypeRL15 | PrototypeRL20 => spec.cluster_mod = -1,
        ImprovedAC5 | ImprovedGauss | Hvac10 => {
            spec.uses_ammo = true;
            spec.ammo_per_ton = if matches!(weapon, ImprovedAC5) { 20 } else { 8 };
            spec.is_gauss = matches!(weapon, ImprovedGauss);
            spec.explosive = spec.is_gauss;
        }
        ImprovedLRM15 | ImprovedLRM20 => {
            let (rack, rounds) = if matches!(weapon, ImprovedLRM15) { (15, 8) } else { (20, 6) };
            spec.uses_ammo = true;
            spec.ammo_per_ton = rounds;
            spec.cluster_rack = rack;
            spec.cluster_group = 5;
            spec.is_lrm = true;
        }
        ImprovedSRM6 => {
            spec.uses_ammo = true;
            spec.ammo_per_ton = 15;
            spec.cluster_rack = 6;
            spec.cluster_group = 2;
            spec.is_srm = true;
        }
        _ => {}
    }
    spec
}

pub(crate) fn rolls_for_failure(weapon: WeaponType) -> bool {
    use WeaponType::*;
    matches!(weapon, Hvac10 | PrototypeGauss | PrototypeLB10X | PrototypeLB10XSlug | PrimitiveAC10)
}

/// HVACWeaponHandler.doChecks consumes the round and heat even on a natural two.
/// Its explosion is separate from a critical hit on an idle gun (Core pp.96, 183).
pub(crate) fn misfire(board: &Board, m: &mut Mech, w: usize, roll: i32, rng: &mut Rng) -> bool {
    let gun = m.weapons[w];
    if roll != 2 || !rolls_for_failure(gun.wtype) {
        return false;
    }
    m.weapons[w].destroyed = true;
    if gun.wtype != WeaponType::Hvac10 {
        // A hit mount is lost without an explosion. PrimitiveACWeaponHandler
        // returns false, so its shot can still hit on a target number of two.
        return gun.wtype != WeaponType::PrimitiveAC10;
    }
    let loc = gun.loc as usize;
    for (slot, &crit) in m.crits[loc].iter().enumerate() {
        if crit == CritSlot::Weapon(w as u8) {
            m.crit_hit[loc][slot] = true;
        }
    }
    // EquipmentType.isExplosive checks the remaining supply after the
    // handler has expended this round. With the last shot only the gun is lost.
    if hvac_loaded(m) {
        let blast = 2 * u32::from(m.slot_width(gun.wtype.spec().crit_slots));
        crate::combat::apply_internal_explosion(board, m, loc, blast, false, rng);
    }
    true
}

pub(crate) fn hvac_loaded(m: &Mech) -> bool {
    m.ammo[..m.num_ammo as usize].iter().any(|bin| {
        bin.wtype == WeaponType::Hvac10 && !bin.destroyed && bin.shots != 0
    })
}

/// Cost per attempt, independent of the target number. Price the internal
/// damage and one future shot at half hit probability for the lost gun.
pub(crate) fn risk(m: &Mech, w: usize) -> f32 {
    let gun = m.weapons[w];
    if !rolls_for_failure(gun.wtype) { return 0.0; }
    let loc = gun.loc as usize;
    let blast = if gun.wtype != WeaponType::Hvac10 || m.ammo_for(gun.wtype) == 1 { 0.0 } else if m.has_case_ii[loc] { 1.0 } else if m.has_case[loc] { 10.0 } else { 12.0 };
    (blast + 0.5 * f32::from(gun.wtype.spec().damage)) / 36.0
}

/// PrototypeLaserHandler adds a die of firing heat, hit or miss. The Clan
/// prototypes use LaserWeapon directly and have fixed heat.
pub(crate) fn heat_die(weapon: WeaponType) -> bool {
    matches!(weapon, WeaponType::PrototypeERLarge | WeaponType::PrototypeMediumPulse)
}

pub(crate) fn extra_heat(m: &mut Mech, w: usize, rng: &mut Rng) {
    if heat_die(m.weapons[w].wtype) {
        m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(rng.d6());
    }
}

pub(crate) fn lose_sink(m: &mut Mech, loc: usize, slot: usize, index: u8) {
    let lost = m.crits[loc].iter().enumerate().any(|(k, &s)| {
        k != slot && s == CritSlot::PrototypeSink(index) && m.crit_hit[loc][k]
    });
    if !lost {
        let leg = m.is_leg(loc);
        let mut x = m.x6_mut();
        x.prototype_sinks = x.prototype_sinks.saturating_sub(1);
        if leg { x.prototype_leg_sinks = x.prototype_leg_sinks.saturating_sub(1); }
    }
}
