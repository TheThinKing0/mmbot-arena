//! Clan Mek mortars on the stock sheets. See MekMortarWeapon,
//! MekMortarHandler and ComputeToHit (TO:AUE p.136).
use crate::mech::*;

#[inline]
pub const fn mortar(w: WeaponType) -> bool {
    matches!(w, WeaponType::ClanMortar4 | WeaponType::ClanMortar8)
}

pub const fn row(w: WeaponType) -> WeaponSpec {
    let (name, rack, heat, slots, shots) = match w {
        WeaponType::ClanMortar4 => ("Clan Mek Mortar-4", 4, 5, 2, 6),
        WeaponType::ClanMortar8 => ("Clan Mek Mortar-8", 8, 10, 3, 4),
        _ => panic!("not a mortar"),
    };
    let mut s = base_spec(name, WeaponClass::Missile, heat, 2, 6, 7, 14, 21, slots);
    s.is_clan = true;
    s.indirect = true;
    s.uses_ammo = true;
    s.ammo_per_ton = shots;
    s.cluster_rack = rack;
    s.cluster_group = 2; // separate location for each shaped charge
    s
}

pub fn ready(a: &Mech) -> bool {
    (0..a.num_weapons as usize).any(|w| mortar(a.weapons[w].wtype) && a.weapon_ready(w))
}

/// The unspotted alternative retains mortars only. In a mixed volley
/// withdrawing a spotter still withdraws every ordinary indirect launcher.
pub fn required(a: &Mech, mask: u32) -> u32 {
    let mut bits = mask;
    let mut needed = mask;
    while bits != 0 {
        let w = bits.trailing_zeros() as usize;
        if w < a.num_weapons as usize && mortar(a.weapons[w].wtype) { needed &= !(1 << w); }
        bits &= bits - 1;
    }
    needed
}

pub fn carried(kind: Munition) -> bool {
    use Munition::*;
    matches!(kind, MortarAirburst | MortarPersonnel | MortarFlare | MortarGuided | MortarSmoke)
}

pub const LOADS: [(&str, Munition); 6] = [
    ("sc", Munition::Standard), ("ab", Munition::MortarAirburst),
    ("ap", Munition::MortarPersonnel), ("fl", Munition::MortarFlare),
    ("sg", Munition::MortarGuided), ("sm", Munition::MortarSmoke),
];
