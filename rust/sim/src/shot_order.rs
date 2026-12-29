//! The order in which a unit's weapons are resolved, which is its player's choice (Core p.39): the largest damage group
//! first. A big hit opens the armour, and every later hit on the bare place is a chance of critical hits of its own. The
//! simulated volleys and the orders sent to the game use this one order. `BOT_SHOT_ORDER=0`: as the weapons are mounted.
use crate::combat::WeaponDeclaration;
use crate::hex::Board;
use crate::mech::{Mech, MAX_WEAPONS};

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BOT_SHOT_ORDER").map_or(true, |v| v != "0"))
}

/// Points of the largest group that one hit of weapon `w` puts on one location.
pub fn largest_group(board: &Board, a: &Mech, t: &Mech, d: &WeaponDeclaration, w: usize) -> u32 {
    let (gun, distance) = (&a.weapons[w], a.pos.distance(t.pos));
    let shot = crate::fire6::altered(a, w, d.bin[w]);
    let spec = crate::special6::at_range(shot.map_or_else(|| gun.wtype.spec(), |s| s.spec), distance);
    let wet = crate::combat::is_location_submerged(board, a, gun.loc as usize);
    let hit = shot.map_or_else(|| gun.wtype.damage_from(distance, wet), |s| s.spec.damage) as u32
        + u32::from(crate::special6::extra(a, w, d.x6().level[w]));
    if spec.cluster_rack > 0 && !crate::table6::is_array(gun.wtype) {
        (hit * u32::from(spec.cluster_rack)).min(u32::from(spec.cluster_group.max(1)))
    } else {
        hit
    }
}

/// The weapons of `mask` in the order they fire at `t`. Ties keep the order of the mounts.
pub fn of(board: &Board, a: &Mech, t: &Mech, d: &WeaponDeclaration, mask: u32) -> impl Iterator<Item = usize> {
    let mut list = [(0u32, 0u8); MAX_WEAPONS];
    let mut n = 0;
    let sort = on() && mask.count_ones() > 1;
    for w in 0..a.num_weapons as usize {
        if mask & (1 << w) != 0 {
            list[n] = (if sort { largest_group(board, a, t, d, w) } else { 0 }, w as u8);
            n += 1;
        }
    }
    if sort {
        list[..n].sort_by_key(|x| std::cmp::Reverse(x.0));
    }
    list.into_iter().take(n).map(|x| usize::from(x.1))
}

#[cfg(test)]
mod checks {
    use super::*;
    use crate::{hex::Coord, mech::*};

    fn unit(team: u8, y: i16) -> Mech {
        let mut m = Mech::new_empty(team, team, 0, "order", 75, 1000, false, EngineType::Standard, false, 4, 0, 20, [20; 11], [true; 2], [true; 2]);
        (m.pos, m.facing) = (Coord::new(5, y), 3 * team);
        m
    }

    #[test]
    fn large_before_small() {
        let (mut a, t) = (unit(0, 9), unit(1, 5));
        for (gun, loc) in [(WeaponType::SRM6, LOC_LT), (WeaponType::MediumLaser, LOC_LA), (WeaponType::LargeLaser, LOC_RA),
            (WeaponType::MediumLaser, LOC_RA), (WeaponType::GaussRifle, LOC_RT)] {
            a.add_weapon(gun, loc, false).unwrap();
        }
        let d = WeaponDeclaration { target_idx: 1, weapon_mask: 0b11111, ..WeaponDeclaration::hold(0) };
        let b = Board::new_flat(16, 24);
        let size: Vec<_> = (0..5).map(|w| largest_group(&b, &a, &t, &d, w)).collect();
        assert_eq!(size, [2, 5, 8, 5, 15]);
        assert_eq!(of(&b, &a, &t, &d, 0b11111).collect::<Vec<_>>(), [4, 2, 1, 3, 0]);
        assert_eq!(of(&b, &a, &t, &d, 0b01001).collect::<Vec<_>>(), [3, 0], "only the declared weapons");
    }

    /// Pellets of an LB-X come last, its slug by its full weight.
    #[test]
    fn cluster_rounds_last() {
        let (mut a, t) = (unit(0, 9), unit(1, 5));
        a.add_weapon(WeaponType::LB10X, LOC_RT, false).unwrap();
        a.add_weapon(WeaponType::SRM6, LOC_LT, false).unwrap();
        a.add_weapon(WeaponType::LB10XSlug, LOC_RA, false).unwrap();
        let d = WeaponDeclaration { target_idx: 1, weapon_mask: 0b111, ..WeaponDeclaration::hold(0) };
        assert_eq!(of(&Board::new_flat(16, 24), &a, &t, &d, 0b111).collect::<Vec<_>>(), [2, 1, 0]);
    }
}
