//! Weapons whose rules go a little beyond their table row (Core pp.96, 107, 127, 180-187), and the power switch of Gauss
//! rifles, improved heavy lasers and machine gun arrays.
use crate::combat::prob_2d6;
use crate::hex::Board;
use crate::los::Arc;
use crate::mech::*;
use crate::rng::Rng;
use crate::ecm6::EcmFlags;
use crate::equipment_switches::{EquipmentSwitches, WEAPONS_OFF};

/// Fully under water, where energy weapons use the next range bracket "in all rules aspects" (Core p.127).
pub fn submerged(board: &Board, m: &Mech) -> bool {
    let depth = crate::combat::water_under(board, m);
    depth >= 2 || m.prone && depth >= 1
}

// ---- One-shot weapons (Core pp.107, 186) ----

pub fn one_shot(m: &Mech, w: usize) -> bool {
    m.weapons[w].wtype.spec().one_shot || m.mount(w).flags & (MOUNT_ONE_SHOT | MOUNT_IMPROVED_ONE_SHOT) != 0
}

/// Does a shot use rounds from the unit's bins?
#[inline]
pub fn draws_ammo(m: &Mech, w: usize) -> bool {
    m.weapons[w].wtype.spec().uses_ammo && !one_shot(m, w)
}

pub fn spend(m: &mut Mech, w: usize) {
    if one_shot(m, w) {
        m.x6_mut().mounts[w].flags |= MOUNT_SPENT;
    }
}

// ---- Machine gun arrays (Core p.185) ----

pub const fn is_array(w: WeaponType) -> bool {
    matches!(w, WeaponType::LightMGArray | WeaponType::MGArray | WeaponType::HeavyMGArray)
}

fn works(m: &Mech, w: usize) -> bool {
    let x = m.weapons[w];
    let whole = |loc: usize| m.internal[loc] > 0 && !m.leg_flooded(loc) && !m.hull_breached(loc);
    !x.destroyed && whole(x.loc as usize) && x.second_loc().is_none_or(whole)
}

fn guns(m: &Mech, array: usize) -> impl Iterator<Item = usize> + '_ {
    let group = m.mount(array).group;
    (0..m.num_weapons as usize).filter(move |&g| m.mount(g).group == group && !is_array(m.weapons[g].wtype) && works(m, g))
}

/// The ammunition weapon `w` fires: an array fires its guns'.
#[inline]
pub fn ammo_type(m: &Mech, w: usize) -> WeaponType {
    let wt = m.weapons[w].wtype;
    if !is_array(wt) {
        return wt.ammunition();
    }
    let group = m.mount(w).group;
    (0..m.num_weapons as usize).find(|&g| m.mount(g).group == group && !is_array(m.weapons[g].wtype)).map_or(wt, |g| m.weapons[g].wtype)
}

/// Guns of array `w` that fire together: no more than there are rounds.
pub fn array_shots(m: &Mech, w: usize) -> u8 {
    (guns(m, w).count() as u16).min(m.ammo_for(ammo_type(m, w))) as u8
}

/// Hits of an array of `guns` guns, all on one location.
pub fn array_hits(guns: u8, rng: &mut Rng) -> u8 {
    if guns <= 1 { guns } else { cluster_hits(guns, i32::from(rng.roll_2d6()) + 2) }
}

fn off(m: &Mech, w: usize) -> bool {
    m.x6().weap_off >> w & 1 != 0
}

/// The rest of `Mech::weapon_ready` for a weapon with `x6` state, or on a unit with a weapon switched off.
pub fn ready(m: &Mech, w: usize) -> bool {
    let x = m.weapons[w];
    let state = m.mount(w);
    if state.flags & MOUNT_SPENT != 0 || state.charge == 1 || off(m, w) {
        return false;
    }
    if is_array(x.wtype) {
        return array_shots(m, w) > 0;
    }
    // The guns of a linked array fire only through it.
    if state.group != 0
        && (0..m.num_weapons as usize).any(|a| is_array(m.weapons[a].wtype) && m.mount(a).group == state.group && works(m, a) && !off(m, a))
    {
        return false;
    }
    !draws_ammo(m, w) || crate::fire6::rounds(m, w) > 0
}

// ---- Component explosions (Core p.96) ----

/// Damage of the first critical hit on weapon `w`.
pub fn blast(m: &Mech, w: usize) -> u32 {
    if off(m, w) {
        return 0;
    }
    let s = m.weapons[w].wtype.spec();
    (if s.explosive { 2 * u32::from(m.slot_width(s.crit_slots)) } else { 0 }) + crate::special6::charged_blast(m, w)
}

// ---- Thunderbolts (Core pp.187, 206) ----

const fn thunderbolt(w: WeaponType) -> bool {
    matches!(w, WeaponType::Thunderbolt5 | WeaponType::Thunderbolt10 | WeaponType::Thunderbolt15 | WeaponType::Thunderbolt20)
}

/// Share of single missiles that pass the target's anti-missile system.
pub fn passes(s: &WeaponSpec, t: &Mech) -> f32 {
    let single = matches!(s.class, WeaponClass::Missile) && s.cluster_rack == 0 && s.damage >= 5;
    if single && crate::special6::ams_ready(t) && !t.shutdown && !t.pilot_unconscious { 0.5 } else { 1.0 }
}

/// May an anti-missile system engage this attack? Pods have a rule of their own: `narc6::threat`, `pd6::allot`.
pub fn interceptable(w: WeaponType) -> bool {
    !crate::mek_mortars::mortar(w) && (w.spec().cluster_rack > 0 || thunderbolt(w))
}

/// A single missile that is engaged is destroyed on 4-6, by an APDS on 1 more for each hex. One roll at the better number
/// when both engage (reading F3-R1; fix 0241).
pub fn missile_stopped(w: WeaponType, ams: bool, apds: Option<u8>, rng: &mut Rng) -> bool {
    thunderbolt(w) && single_stopped(ams, apds, rng)
}

/// The roll itself, for a Thunderbolt and for a Narc or iNarc pod (Core p.206). None if nothing engages.
pub fn single_stopped(ams: bool, apds: Option<u8>, rng: &mut Rng) -> bool {
    let need = if ams { Some(4) } else { apds.map(|d| 4 + d) };
    need.is_some_and(|n| rng.d6() >= n)
}

// ---- Torpedoes (Core p.187) ----

#[inline]
pub fn is_torpedo(m: &Mech, w: usize) -> bool {
    m.mount(w).flags & MOUNT_TORPEDO != 0
}

/// The launcher and part of the target are submerged and every hex between is water.
pub fn torpedo_runs(board: &Board, a: &Mech, t: &Mech, w: usize) -> bool {
    let wet = |c| board.get(c).water >= 1;
    if !crate::combat::is_location_submerged(board, a, a.weapons[w].loc as usize) || crate::combat::water_under(board, t) == 0 {
        return false;
    }
    let mut steps = [crate::hex::InterveningStep { primary: a.pos, alt: None }; 64];
    let steps = crate::hex::intervening_hexes(a.pos, t.pos, &mut steps);
    steps.iter().all(|s| wet(s.primary) && s.alt.is_none_or(wet))
}

/// Location of one missile group: a torpedo rerolls a location that is above water.
pub fn cluster_location(board: &Board, t: &Mech, torpedo: bool, arc: Arc, cover: bool, rng: &mut Rng) -> (usize, bool, bool) {
    loop {
        let hit = crate::combat::roll_on_with_cover(board, t, arc, cover, rng);
        if !torpedo || crate::combat::water_under(board, t) == 0 || crate::combat::is_location_submerged(board, t, hit.0) {
            return hit;
        }
    }
}

// ---- The bots' calculator ----

/// Expected damage of a hit by weapon `w` of `a` on `t`, special armour left out: for a weapon that `fire6::altered` leaves to its
/// row. `rate`: rounds of a rotary burst, 0 for the full one.
pub fn expected(board: &Board, a: &Mech, w: usize, t: &Mech, rate: u8, indirect: bool, ecm: EcmFlags) -> f32 {
    let wet = crate::combat::is_location_submerged(board, a, a.weapons[w].loc as usize);
    hit_at(a, w, t, a.pos.distance(t.pos), wet, rate, indirect, ecm)
}

/// The same at a distance that need not be the present one.
#[allow(clippy::too_many_arguments)]
pub fn hit_at(a: &Mech, w: usize, t: &Mech, dist: i32, wet: bool, rate: u8, indirect: bool, ecm: EcmFlags) -> f32 {
    let wt = a.weapons[w].wtype;
    let s = wt.spec();
    let base = if indirect && wt.improved_atm() {
        expected_cluster_hits(s.cluster_rack, 0) * f32::from(s.damage)
    } else if is_array(wt) {
        array_damage(a, w)
    } else if crate::ac6::is_rotary(wt) {
        let full = u16::from(crate::ac6::MAX_RATE).min(crate::fire6::rounds(a, w)).max(1) as u8;
        expected_cluster_hits(if rate == 0 { full } else { rate }, 0) * f32::from(s.damage)
    } else if let Some(e) = crate::special6::expected(a, w, dist) {
        e
    } else {
        wt.expected_damage_on_hit_with_mod(wt.damage_distance(dist, wet), crate::guidance::cluster_mod_in(a, w, indirect, ecm))
            * passes(&s, t) * crate::ecm6::streak_share(&s, ecm)
    };
    // Core p.190
    let base = if s.is_rifle && t.armor.iter().any(|&p| p > 0) { (base - 3.0).max(0.0) } else { base };
    (base + f32::from(crate::special6::extra(a, w, 0))) * crate::pd6::passes(t, wt)
}

fn array_damage(m: &Mech, w: usize) -> f32 {
    let n = array_shots(m, w);
    f32::from(m.weapons[w].wtype.spec().damage) * if n <= 1 { f32::from(n) } else { expected_cluster_hits(n, 2) }
}

/// Expected damage of a hit at `dist` where no target is known.
pub fn potential(m: &Mech, w: usize, dist: i32) -> f32 {
    let wt = m.weapons[w].wtype;
    if is_array(wt) {
        return array_damage(m, w);
    }
    if crate::ac6::is_rotary(wt) {
        return expected_cluster_hits(crate::ac6::MAX_RATE, 0) * f32::from(wt.spec().damage);
    }
    crate::special6::expected(m, w, dist).unwrap_or_else(|| wt.expected_damage_on_hit_with_mod(dist, i32::from(wt.spec().cluster_mod)))
        + f32::from(crate::special6::extra(m, w, 0))
}

/// Chance that a whole unit still fires a one-shot weapon it keeps, at short range. Untuned. A game has no last turn, so the
/// turns left do not enter.
const LATER: f32 = 0.5;

/// How far `a` and its weapon `w` are from being shot away: the least of the whole unit, its center torso and head, and the
/// weapon's location.
fn lasts(a: &Mech, w: usize) -> f32 {
    let left = |l: usize| {
        let max = f32::from(a.max_armor[l]) + f32::from(a.max_internal[l]);
        (f32::from(a.armor[l]) + f32::from(a.internal[l])) / max.max(1.0)
    };
    let mount = usize::from(a.weapons[w].loc);
    [LOC_CT, LOC_HD, mount].into_iter().map(left).fold(a.health_frac(), f32::min)
}

/// Is this one-shot weapon worth more kept for a closer shot, or a weapon that can charge worth more charging?
pub fn keep(a: &Mech, w: usize, tn: i32, dist: i32) -> bool {
    keep_in(a, w, tn, dist, false, EcmFlags::NONE)
}

pub(crate) fn keep_in(a: &Mech, w: usize, tn: i32, dist: i32, indirect: bool, ecm: EcmFlags) -> bool {
    if crate::special6::better_charged(a, w, tn, dist) {
        return true;
    }
    if !one_shot(a, w) {
        return false;
    }
    let far = crate::c3net6::range(a.weapons[w].wtype, dist, false, indirect, ecm).unwrap_or(0);
    prob_2d6(tn) < LATER * lasts(a, w) * prob_2d6(tn - far)
}

/// Weapons of `m` whose power its pilot may switch now (Core pp.180, 184-185; not while unconscious, p.117). Those of release
/// 0.1.3, Gauss rifles and improved heavy lasers, only under `WEAPONS_OFF`.
pub fn switches(sw: EquipmentSwitches, m: &Mech) -> u32 {
    if !m.alive || m.pilot_unconscious {
        return 0;
    }
    (0..m.num_weapons as usize)
        .filter(|&w| {
            let wt = m.weapons[w].wtype;
            let s = wt.spec();
            let new = is_array(wt) || matches!(wt, WeaponType::Magshot | WeaponType::SilverBulletGauss);
            (new || sw.on(WEAPONS_OFF) && s.explosive && (s.is_gauss || wt.is_energy()) && !crate::mek_c::tsemp(wt) && wt != WeaponType::RiscHyperLaser) && works(m, w)
        })
        .fold(0, |s, w| s | 1 << w)
}

/// Chance a turn of a critical hit in a location with and without armour. Untuned.
const HIT_ARMOURED: f32 = 0.02;
const HIT_BARE: f32 = 0.15;

/// Worth next turn, in points of damage, of weapon `w` switched on or off: its fire at the nearest enemy, less the chance
/// of its explosion. No dice.
pub fn switch_value(mechs: &[Mech], i: usize, w: usize, on: bool) -> f32 {
    switch_on_board(None, mechs, i, w, on)
}

pub(crate) fn switch_on_board(board: Option<&Board>, mechs: &[Mech], i: usize, w: usize, on: bool) -> f32 {
    let m = &mechs[i];
    let mut as_set = *m;
    let off = m.x6().weap_off & !(1 << w) | u32::from(!on) << w;
    as_set.x6_mut().weap_off = off;
    let wt = m.weapons[w].wtype;
    let spec = wt.spec();
    let reach = i32::from(m.effective_walk_mp()) * 3 / 2;
    let chance = mechs
        .iter()
        .filter(|e| e.alive && e.team != m.team)
        .filter_map(|e| {
            // The best range within one move.
            let now = e.pos.distance(m.pos).max(1);
            let dist = (now - reach).max(spec.min_range + 1).min(now);
            let pair = board.map_or(crate::ecm6::EcmFlags::NONE, |b| crate::c3net6::forecast(b, mechs, m, e, false));
            crate::c3net6::range(wt, dist, false, false, pair).map(|r| prob_2d6(i32::from(m.gunnery) + r + i32::from(spec.to_hit_mod) + 3))
        })
        .fold(0.0, f32::max);
    if is_array(wt) {
        let d = f32::from(spec.damage) * chance;
        // One location for every hit is worth about a sixth more than scattered ones. Untuned.
        return if on { d * expected_cluster_hits(array_shots(&as_set, w).max(1), 2) * 1.15 } else { d * guns(m, w).count() as f32 };
    }
    if !on {
        return 0.0;
    }
    let fire = if as_set.weapon_ready(w) { chance * wt.expected_damage_on_hit() } else { 0.0 };
    let loc = m.weapons[w].loc as usize;
    let bare = m.armor[loc] == 0 || matches!(loc, LOC_CT | LOC_LT | LOC_RT) && m.armor[loc + 7] == 0;
    let share = f32::from(m.slot_width(spec.crit_slots)) / 12.0;
    fire - if bare { HIT_BARE } else { HIT_ARMOURED } * share * blast(&as_set, w) as f32
}
