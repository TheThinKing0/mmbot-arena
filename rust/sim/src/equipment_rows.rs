//! Rows of the weapons that release 0.1.3 does not play (Core pp.248-252). Their numbers go on from the last of that release;
//! recorded games hold numbers, so a new weapon goes to the end.
use crate::mech::{base_spec, HeatDice, WeaponClass, WeaponSpec, WeaponType};

const fn with_ammo(mut s: WeaponSpec, per_ton: u16) -> WeaponSpec {
    s.uses_ammo = true;
    s.ammo_per_ton = per_ton;
    s
}

/// The row of `w`, one of the weapons of this file.
pub(crate) const fn row(w: WeaponType) -> WeaponSpec {
    use WeaponClass::*;
    use WeaponType::*;
    match w {
        // Core pp.182, 190, 250, 252. No conventional range brackets:
        // only arrow6 can launch one. This also keeps ordinary bots from firing it.
        ArrowIV | ClanArrowIV => {
            let clan = matches!(w, ClanArrowIV);
            let mut s = with_ammo(base_spec("Arrow IV", Special, 10, 20, 0, 0, 0, 0, if clan { 12 } else { 15 }), 5);
            s.is_clan = clan;
            s
        }
        // Core pp.182, 248. The smaller two have radius zero.
        ThumperCannon | SniperCannon | LongTomCannon => {
            let mut s = match w {
                ThumperCannon => with_ammo(base_spec("Thumper Cannon", Ballistic, 5, 5, 3, 4, 9, 14, 7), 20),
                SniperCannon => with_ammo(base_spec("Sniper Cannon", Ballistic, 10, 10, 2, 4, 8, 12, 10), 10),
                _ => with_ammo(base_spec("Long Tom Cannon", Ballistic, 20, 20, 4, 6, 13, 20, 15), 5),
            };
            s.indirect = true;
            s
        }
        ProtoAC2 => {
            let mut s = with_ammo(base_spec("ProtoMech AC/2", Ballistic, 1, 2, 0, 7, 14, 20, 2), 40);
            s.is_clan = true;
            s
        }
        ProtoAC4 => {
            let mut s = with_ammo(base_spec("ProtoMech AC/4", Ballistic, 1, 4, 0, 5, 10, 15, 3), 20);
            s.is_clan = true;
            s
        }
        ProtoAC8 => {
            let mut s = with_ammo(base_spec("ProtoMech AC/8", Ballistic, 2, 8, 0, 3, 7, 10, 4), 10);
            s.is_clan = true;
            s
        }
        ClanRAC2 => {
            let mut s = with_ammo(base_spec("Clan Rotary AC/2", Ballistic, 1, 2, 0, 8, 17, 25, 4), 45);
            s.max_shots = 6;
            s.is_clan = true;
            s
        }
        ClanRAC5 => {
            let mut s = with_ammo(base_spec("Clan Rotary AC/5", Ballistic, 1, 5, 0, 7, 14, 21, 8), 20);
            s.max_shots = 6;
            s.is_clan = true;
            s
        }
        LightMGArray => {
            let mut s = with_ammo(base_spec("Light Machine Gun Array", Ballistic, 0, 1, 0, 2, 4, 6, 1), 200);
            s.cluster_mod = 2;
            s
        }
        MGArray => {
            let mut s = with_ammo(base_spec("Machine Gun Array", Ballistic, 0, 2, 0, 1, 2, 3, 1), 200);
            s.cluster_mod = 2;
            s
        }
        HeavyMGArray => {
            let mut s = with_ammo(base_spec("Heavy Machine Gun Array", Ballistic, 0, 3, 0, 1, 2, 2, 1), 100);
            s.cluster_mod = 2;
            s
        }
        Magshot => {
            let mut s = with_ammo(base_spec("Magshot Gauss Rifle", Ballistic, 1, 2, 0, 3, 6, 9, 2), 50);
            s.is_gauss = true;
            s.explosive = true;
            s
        }
        SilverBulletGauss => {
            let mut s = with_ammo(base_spec("Silver Bullet Gauss Rifle", Ballistic, 1, 1, 2, 7, 15, 22, 7), 8);
            s.is_gauss = true;
            s.explosive = true;
            s.cluster_rack = 15;
            s.cluster_group = 1;
            s.to_hit_mod = -1;
            s
        }
        LightRifle => {
            let mut s = with_ammo(base_spec("Light Rifle", Ballistic, 1, 3, 0, 4, 8, 12, 1), 18);
            s.is_rifle = true;
            s
        }
        MediumRifle => {
            let mut s = with_ammo(base_spec("Medium Rifle", Ballistic, 2, 6, 1, 5, 10, 15, 2), 9);
            s.is_rifle = true;
            s
        }
        HeavyRifle => {
            let mut s = with_ammo(base_spec("Heavy Rifle", Ballistic, 4, 9, 2, 6, 12, 18, 3), 6);
            s.is_rifle = true;
            s
        }
        BombastLaser => base_spec("Bombast Laser", Energy, 6, 8, 0, 5, 10, 15, 3),
        ERFlamer => {
            let mut s = base_spec("ER Flamer", Energy, 4, 2, 0, 3, 5, 7, 1);
            s.is_flamer = true;
            s.target_heat = 1;
            s
        }
        HeavyFlamer => {
            let mut s = with_ammo(base_spec("Heavy Flamer", Energy, 5, 4, 0, 2, 3, 4, 1), 10);
            s.is_flamer = true;
            s.target_heat = 4;
            s
        }
        LightPlasmaRifle => {
            let mut s = with_ammo(base_spec("Light Plasma Rifle", Energy, 4, 4, 0, 6, 12, 18, 2), 20);
            s.heat_dice = HeatDice::D3;
            s
        }
        HeavyPlasmaRifle => {
            let mut s = with_ammo(base_spec("Heavy Plasma Rifle", Energy, 12, 12, 0, 4, 8, 12, 3), 8);
            s.heat_dice = HeatDice::TwoD6;
            s
        }
        ClanChemicalSmallLaser => {
            let mut s = with_ammo(base_spec("Clan Small Chemical Laser", Energy, 1, 3, 0, 1, 2, 3, 1), 60);
            s.is_clan = true;
            s
        }
        ClanChemicalMediumLaser => {
            let mut s = with_ammo(base_spec("Clan Medium Chemical Laser", Energy, 2, 5, 0, 3, 6, 9, 1), 30);
            s.is_clan = true;
            s
        }
        ClanChemicalLargeLaser => {
            let mut s = with_ammo(base_spec("Clan Large Chemical Laser", Energy, 6, 8, 0, 5, 10, 15, 2), 10);
            s.is_clan = true;
            s
        }
        Thunderbolt5 => {
            let mut s = with_ammo(base_spec("Thunderbolt 5", Missile, 3, 5, 5, 6, 12, 18, 1), 12);
            s.indirect = true;
            s
        }
        Thunderbolt10 => {
            let mut s = with_ammo(base_spec("Thunderbolt 10", Missile, 5, 10, 5, 6, 12, 18, 2), 6);
            s.indirect = true;
            s
        }
        Thunderbolt15 => {
            let mut s = with_ammo(base_spec("Thunderbolt 15", Missile, 7, 15, 5, 6, 12, 18, 3), 4);
            s.indirect = true;
            s
        }
        Thunderbolt20 => {
            let mut s = with_ammo(base_spec("Thunderbolt 20", Missile, 8, 20, 5, 6, 12, 18, 5), 3);
            s.indirect = true;
            s
        }
        RocketLauncher10 => {
            let mut s = base_spec("Rocket Launcher 10", Missile, 3, 1, 0, 5, 11, 18, 1);
            s.cluster_rack = 10;
            s.cluster_group = 5;
            s.to_hit_mod = 1;
            s.one_shot = true;
            s
        }
        RocketLauncher15 => {
            let mut s = base_spec("Rocket Launcher 15", Missile, 4, 1, 0, 4, 9, 15, 2);
            s.cluster_rack = 15;
            s.cluster_group = 5;
            s.to_hit_mod = 1;
            s.one_shot = true;
            s
        }
        RocketLauncher20 => {
            let mut s = base_spec("Rocket Launcher 20", Missile, 5, 1, 0, 3, 7, 12, 3);
            s.cluster_rack = 20;
            s.cluster_group = 5;
            s.to_hit_mod = 1;
            s.one_shot = true;
            s
        }
        INarcBeacon => with_ammo(base_spec("iNarc Missile Beacon", Missile, 0, 0, 0, 4, 9, 15, 3), 4),
        MPod => {
            let mut s = base_spec("M-Pod", Special, 0, 1, 0, 1, 2, 3, 1);
            s.cluster_rack = 15;
            s.cluster_group = 1;
            s.cluster_by_bracket = [15, 10, 5];
            s.to_hit_mod = -1;
            s.one_shot = true;
            s
        }
        APDSAmmo => with_ammo(base_spec("APDS ammunition", Special, 0, 2, 0, 0, 0, 0, 1), 12),
        _ => crate::mek_b_weapons::row(w),
    }
}

/// The columns by range bracket and those that follow from others.
pub(crate) const fn finish(w: WeaponType, mut s: WeaponSpec) -> WeaponSpec {
    use WeaponType::*;
    s.indirect |= s.is_lrm && !s.is_streak;
    s.damage_by_bracket = match w {
        HeavyGaussRifle => [25, 20, 10],
        SnubNosePPC => [10, 8, 5],
        SmallVSPLaser => [5, 4, 3],
        MediumVSPLaser => [9, 7, 5],
        LargeVSPLaser => [11, 9, 7],
        _ => [s.damage; 3],
    };
    if s.cluster_by_bracket[0] == 0 {
        s.cluster_by_bracket = [s.cluster_rack; 3];
    }
    match w {
        Flamer | ClanFlamer => s.target_heat = 2,
        PlasmaRifle => s.heat_dice = HeatDice::D6,
        ClanPlasmaCannon => s.heat_dice = HeatDice::TwoD6,
        _ => {}
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use WeaponType::*;

    /// The new columns agree with the functions that release 0.1.3 asks.
    #[test]
    fn brackets_agree_with_the_functions() {
        for w in WeaponType::all() {
            let s = w.spec();
            for (k, d) in [s.short_range, s.med_range, s.long_range].into_iter().enumerate() {
                assert_eq!(s.damage_by_bracket[k], w.damage_at_range(d), "{}", s.name);
            }
            assert!(!w.is_ams_ammo() || !s.indirect);
        }
        assert!(LRM5.spec().indirect && MML9.spec().indirect && Thunderbolt5.spec().indirect);
        assert!(!SRM6.spec().indirect && !ClanStreakLRM5.spec().indirect);
    }

    #[test]
    fn numbers_go_on_from_the_release() {
        assert_eq!((ClanPlasmaCannon as u8, ProtoAC2 as u8, APDSAmmo as u8), (152, 153, 183));
        assert_eq!((ProtoAC8.spec().damage, RocketLauncher20.spec().cluster_rack, MPod.spec().cluster_by_bracket), (8, 20, [15, 10, 5]));
        assert_eq!((ClanRAC5.spec().max_shots, INarcBeacon.spec().ammo_per_ton, HeavyFlamer.spec().target_heat), (6, 4, 4));
    }
}
