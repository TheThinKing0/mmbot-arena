//! Shots that a weapon's row alone does not describe: another munition in the bin, a rate, a declared level, a round held back.
//!
//! A load with a row of its own (LB-X, ATM, MML) is the gun's type, as `loads` has it. What the bins of one type can differ in
//! is the munition (Core pp.190-193): it lies on the bin, and a shot has the munition of the bin it draws from. A caller that
//! asks for another load puts it in the gun of a copy, one that asks for another munition takes `firing` or `with_munition`.
//! A weapon that is `plain` never comes here: its shot is the one of release 0.1.3.
//! No dice are rolled here. Expected values leave out later scarcity and critical hits.
use std::borrow::Cow;

use crate::combat::{damage_distance, WeaponDeclaration, BIN_AUTO};
use crate::ecm6::EcmFlags;
use crate::equipment_rules;
use crate::hex::Board;
use crate::mech::*;

// ---- which weapons ----

/// The rounds of this munition do something that the weapon's row does not say. Artemis missiles do not: see `guidance`.
#[inline]
pub const fn alters(m: Munition) -> bool {
    !matches!(m, Munition::Standard | Munition::Cluster | Munition::ArtemisIv | Munition::ArtemisV | Munition::Other)
}

/// Some bin holds such rounds or torpedoes, or a launcher with Artemis has other missiles too: the bins of one type are not all
/// alike.
#[inline]
pub fn special(m: &Mech) -> bool {
    m.x6().torpedo_bins != 0 || m.ammo[..m.num_ammo as usize].iter().any(|b| alters(b.munition))
        || !m.x6_empty() && (0..m.num_weapons as usize).any(|w| mixed(m, w) || m.mount(w).flags >> crate::x6::INTEGRAL_SHIFT != 0)
}

#[inline]
fn mixed(m: &Mech, w: usize) -> bool {
    m.mount(w).flags & MOUNT_MIXED_BINS != 0
}

/// Notes the launchers with Artemis whose bins, those of an MML's other load included, hold missiles of more than one kind. Called
/// once, when the bins are loaded, so that an empty or destroyed bin still counts. A record sheet of release 0.1.3 never has
/// such bins (`guidance::link` refuses it), and a unit without a loadout never comes here.
pub fn mark_mixed(m: &mut Mech) {
    for w in 0..m.num_weapons as usize {
        if crate::table6::one_shot(m, w) { continue; }
        let gun = m.weapons[w];
        let mut kinds = (0..m.num_ammo as usize)
            .filter(|&i| (m.ammo[i].wtype == gun.wtype || gun.wtype.loads().contains(&m.ammo[i].wtype))
                && (m.x6().torpedo_bins >> i & 1 == 1) == crate::table6::is_torpedo(m, w))
            .map(|i| m.ammo[i].munition);
        let several = gun.guided() && kinds.next().is_some_and(|first| kinds.any(|k| k != first));
        if several != mixed(m, w) {
            m.x6_mut().mounts[w].flags ^= MOUNT_MIXED_BINS;
        }
    }
}

/// Weapon `w` fires as release 0.1.3 has it: a weapon of that release without new state, on a unit without such bins.
#[inline]
pub fn plain(m: &Mech, w: usize) -> bool {
    let wt = m.weapons[w].wtype;
    m.x6_empty() && (wt as u8) < WeaponType::ProtoAC2 as u8 && !crate::ac6::is_rotary(wt) && !crate::narc6::is_launcher(wt)
        && !(wt.spec().uses_ammo && special(m))
}

// ---- bins and munitions ----

/// Bin `i` can supply weapon `w` now. A torpedo launcher takes torpedoes and nothing else.
pub fn bin_feeds(m: &Mech, w: usize, i: usize) -> bool {
    crate::table6::draws_ammo(m, w) && equipment_rules::bin_usable(m, crate::table6::ammo_type(m, w), i)
        && (m.x6().torpedo_bins >> i & 1 == 1) == crate::table6::is_torpedo(m, w)
}

/// The bin a shot of weapon `w` draws from first: `bin` if it can, else the one that is drained first.
fn first_bin(m: &Mech, w: usize, bin: u8) -> Option<usize> {
    if bin != BIN_AUTO && bin_feeds(m, w, bin as usize) {
        return Some(bin as usize);
    }
    let order = equipment_rules::megamek_bin_order(m, crate::table6::ammo_type(m, w));
    let linked = order.iter().copied().find(|&i| bin_feeds(m, w, i));
    if !crate::game_rules::on(crate::game_rules::PLAYER_CHOICES) {
        return linked;
    }
    order.into_iter().filter(|&i| bin_feeds(m, w, i)).min_by_key(|&i| equipment_rules::drain_key(m, i, linked))
}

/// The munition that weapon `w` fires if the shot names `bin`, or none (`BIN_AUTO`).
pub fn munition(m: &Mech, w: usize, bin: u8) -> Munition {
    if crate::table6::one_shot(m, w) { return crate::munition6::integral(m, w); }
    if !m.weapons[w].wtype.spec().uses_ammo || !special(m) {
        return Munition::Standard;
    }
    first_bin(m, w, bin).map_or(Munition::Standard, |i| m.ammo[i].munition)
}

/// What lies in the bin that weapon `w` draws from, Artemis missiles by their own name.
pub fn drawn(m: &Mech, w: usize, bin: u8) -> Munition {
    if crate::table6::one_shot(m, w) { return crate::munition6::integral(m, w); }
    first_bin(m, w, bin).map_or(Munition::Standard, |i| m.ammo[i].munition)
}

/// The munitions weapon `w` can fire now, the one it fires unless a bin is named first. Empty without a round, or for a
/// weapon without ammunition.
pub fn munitions(m: &Mech, w: usize) -> Vec<Munition> {
    if crate::table6::one_shot(m, w) && m.weapons[w].wtype.spec().uses_ammo && m.mount(w).flags & MOUNT_SPENT == 0 {
        return vec![crate::munition6::integral(m, w)];
    }
    if !crate::table6::draws_ammo(m, w) {
        return vec![];
    }
    let mut out: Vec<Munition> = first_bin(m, w, BIN_AUTO).map(|i| m.ammo[i].munition).into_iter().collect();
    for i in (0..m.num_ammo as usize).filter(|&i| bin_feeds(m, w, i)) {
        if !out.contains(&m.ammo[i].munition) {
            out.push(m.ammo[i].munition);
        }
    }
    out
}

/// The bin to name for a shot of weapon `w` with this munition.
pub fn bin_of(m: &Mech, w: usize, munition: Munition) -> Option<u8> {
    first_bin(&with_munition(m, w, munition), w, BIN_AUTO).map(|i| i as u8)
}

/// Rounds that weapon `w` can draw on, of every munition.
pub fn rounds(m: &Mech, w: usize) -> u16 {
    (0..m.num_ammo as usize).filter(|&i| bin_feeds(m, w, i)).fold(0u16, |n, i| n.saturating_add(m.ammo[i].shots))
}

/// Rounds of one munition that weapon `w` can draw on. A burst does not go on with another one (Core p.72; E3-R3).
pub fn rounds_of(m: &Mech, w: usize, munition: Munition) -> u16 {
    (0..m.num_ammo as usize).filter(|&i| m.ammo[i].munition == munition && bin_feeds(m, w, i))
        .fold(0u16, |n, i| n.saturating_add(m.ammo[i].shots))
}

/// `m` with no other rounds than these for weapon `w`: every function then judges the shot with them.
pub fn with_munition(m: &Mech, w: usize, munition: Munition) -> Mech {
    let mut only = *m;
    for i in 0..m.num_ammo as usize {
        if m.ammo[i].munition != munition && bin_feeds(m, w, i) {
            only.ammo[i].shots = 0;
        }
    }
    only
}

/// The units as weapon `w` of unit `i` fires with the declared `bin`. Borrowed unless the weapon has bins of several munitions.
pub fn firing(mechs: &[Mech], i: usize, w: usize, bin: u8) -> Cow<'_, [Mech]> {
    let m = &mechs[i];
    if !special(m) || munitions(m, w).len() < 2 {
        return mechs.into();
    }
    let mut out = mechs.to_vec();
    out[i] = with_munition(m, w, munition(m, w, bin));
    out.into()
}

// ---- the shot ----

/// The values of one shot with a munition: `spec` is the weapon's row changed for it.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub munition: Munition,
    pub spec: WeaponSpec,
    /// A targeting computer helps (Core p.200).
    pub computer: bool,
    /// Rounds of a burst.
    pub rate: u8,
    /// Taken off the target's movement modifier, which does not fall below 0 (Core p.192).
    pub tmm_cut: i32,
    /// Modifier of the armour-piercing check, 0 for none (Core p.191).
    pub ap: i32,
}

/// The one table of munitions. Fire control never guides these missiles: it needs its own (Core p.197).
pub fn shot_profile(wtype: WeaponType, munition: Munition) -> Shot {
    let mut s = wtype.spec();
    let mut computer = wtype.uses_targeting_computer();
    if crate::narc6::is_launcher(wtype) {
        // Core p.250: type M.
        s.class = WeaponClass::Missile;
        set_damage(&mut s, crate::narc6::pod_damage(wtype, munition));
    }
    // Core pp.191-192.
    let (mut tmm_cut, mut ap) = (0, 0);
    match munition {
        Munition::Precision => tmm_cut = 2,
        Munition::ArmorPiercing => ap = match s.damage { 2 => -3, 4 | 5 => -2, _ => -1 },
        Munition::Flak => {
            (s.cluster_rack, s.cluster_group, s.cluster_by_bracket) = (s.damage, 5, [s.damage; 3]);
            set_damage(&mut s, 1);
            computer = false;
        }
        // Two points of heat a missile.
        Munition::Inferno => {
            set_damage(&mut s, 0);
            s.target_heat = crate::munition6::INFERNO_HEAT;
        }
        Munition::Acid => s.cluster_mod -= 1,
        _ => {}
    }
    Shot { munition, spec: s, computer, rate: s.max_shots, tmm_cut, ap }
}

fn set_damage(s: &mut WeaponSpec, damage: u8) {
    s.damage = damage;
    s.damage_by_bracket = [damage; 3];
}

/// The shot of weapon `w` with this munition, whether it has rounds of it or not.
pub fn shot(m: &Mech, w: usize, munition: Munition) -> Shot {
    shot_profile(m.weapons[w].wtype, munition)
}

/// The shot of weapon `w` from `bin` where the row does not describe it: a munition that `alters`, a Narc or iNarc pod, or
/// ordinary missiles in a launcher that has Artemis missiles as well. `None`: use the row.
#[inline]
pub fn altered(m: &Mech, w: usize, bin: u8) -> Option<Shot> {
    let gun = &m.weapons[w];
    if !gun.wtype.spec().uses_ammo {
        return None;
    }
    if crate::narc6::is_launcher(gun.wtype) {
        return Some(shot(m, w, munition(m, w, bin)));
    }
    if special(m) {
        let now = munition(m, w, bin);
        if alters(now) {
            return Some(shot(m, w, now));
        }
    }
    unguided(m, w, bin).then(|| shot(m, w, Munition::Standard))
}

/// A guided launcher with bins of several kinds fires from one without the missiles of its own system (Core pp.192, 197). The bin
/// that supplies the shot decides, not what the others have left.
fn unguided(m: &Mech, w: usize, bin: u8) -> bool {
    let gun = &m.weapons[w];
    let own = if gun.artemis_v { Munition::ArtemisV } else { Munition::ArtemisIv };
    mixed(m, w) && gun.guided() && first_bin(m, w, bin).is_some_and(|i| m.ammo[i].munition != own)
}

/// `altered` can be true of some weapon of the unit.
#[inline]
pub fn may_alter(m: &Mech) -> bool {
    // Guidance alone does not alter the row. The mixed bins checked by
    // unguided() are already included in special().
    m.weapons[..m.num_weapons as usize].iter().any(|w| crate::narc6::is_launcher(w.wtype)) || special(m)
}

/// The weapon's row, changed for the munition it fires from `bin`.
#[inline]
pub fn spec(m: &Mech, w: usize, bin: u8) -> WeaponSpec {
    altered(m, w, bin).map_or_else(|| m.weapons[w].wtype.spec(), |s| s.spec)
}

/// Weapon `w` can fire indirectly: no Streak LRMs and no torpedoes (Core p.187).
#[inline]
pub fn may_fire_indirectly(m: &Mech, w: usize) -> bool {
    let s = m.weapons[w].wtype.spec();
    (s.is_lrm || s.indirect) && !crate::table6::is_torpedo(m, w)
}

impl Shot {
    /// What the munition itself does to the target number, beside `spec.to_hit_mod`.
    pub fn to_hit_mod(&self, target: &Mech) -> i32 {
        -target.tmm().clamp(0, self.tmm_cut)
    }

    /// Modifier to the Cluster Hits roll, without AMS.
    pub fn cluster_mod(&self, target: &Mech, indirect: bool, ecm: EcmFlags) -> i32 {
        i32::from(self.spec.cluster_mod) + crate::narc6::cluster_mod(target, self.munition, indirect, ecm)
            + crate::munition6::seeker(self, indirect, ecm)
    }

    /// Expected damage of a hit, or its worth in points of damage.
    pub fn on_hit(&self, target: &Mech, indirect: bool, ecm: EcmFlags) -> f32 {
        if self.munition.thunder() { return 0.; }
        let s = &self.spec;
        let each = f32::from(s.damage);
        if s.cluster_rack == 0 {
            if s.max_shots > 1 { expected_cluster_hits(self.rate, 0) * each } else { each * crate::table6::passes(s, target) }
        } else {
            crate::munition6::worth(self, target, expected_cluster_hits(s.cluster_rack, self.cluster_mod(target, indirect, ecm)), each)
        }
    }

    /// The automatic AMS choice's value of an incoming flight (`Compute.getExpectedDamage`; E3-R1). MegaMek ranks an inferno
    /// missile as the SRM it is.
    pub fn threat(&self) -> f32 {
        let s = &self.spec;
        let hits = if s.cluster_rack == 0 { 1.0 } else { expected_cluster_hits(s.cluster_rack, i32::from(s.cluster_mod)) };
        hits * if self.munition == Munition::Inferno { 2.0 } else { f32::from(s.damage) }
    }
}

/// Base damage of one round of `b` when the bin explodes (Core p.186).
#[inline]
pub fn explosion_per_shot(b: &AmmoBin) -> u32 {
    if crate::narc6::is_launcher(b.wtype) {
        return crate::narc6::bin_damage(b);
    }
    // An inferno bin blows up as standard SRMs do (Core p.192). No other munition changes the damage of a round.
    b.wtype.ammo_explosion_dmg_per_shot()
}

// ---- expected damage: the one question of every calculator ----

/// Worth of a hit by weapon `w` of `a` on `t`, special armour and point defence of `t` counted. `None`: a weapon of release
/// 0.1.3 at a target without new equipment, for which the caller keeps its own expression. `rate`: rounds of a burst, 0 for the
/// full one. The heat of a plasma weapon is not in it: `heat_worth::Heats`.
pub fn on_hit(board: &Board, a: &Mech, t: &Mech, w: usize, rate: u8, indirect: bool, ecm: impl Into<EcmFlags>) -> Option<f32> {
    let ecm: EcmFlags = ecm.into();
    let wt = a.weapons[w].wtype;
    if let Some(value) = crate::mek_c::on_hit(wt, a, t) { return Some(value); }
    if plain(a, w) && t.x6_empty() && !(ecm.breaks_streak() && wt.spec().is_streak) {
        return None;
    }
    let hit = match altered(a, w, BIN_AUTO) {
        Some(mut s) => {
            if rate != 0 {
                s.rate = rate;
            }
            if s.ap != 0 && crate::ap_worth::on() {
                let points = u32::from(s.spec.damage);
                return Some(s.on_hit(t, indirect, ecm) * crate::armour6::piercing_worth(t, s.ap, points) + crate::ap_worth::check(board, a, t, s.ap, points));
            }
            if s.munition == Munition::Inferno && board.in_bounds(t.pos) {
                let mut heated = *t;
                heated.outside_heat = crate::fire_smoke::outside_parts(board, t).0;
                s.on_hit(&heated, indirect, ecm)
            } else {
                s.on_hit(t, indirect, ecm)
            }
        }
        None => crate::table6::expected(board, a, w, t, rate, indirect, ecm),
    };
    Some(hit * crate::armour6::weapon_worth(t, wt, a.pos.distance(t.pos)))
}

/// `on_hit`, or the expression of release 0.1.3 for the weapons it leaves out.
#[allow(clippy::too_many_arguments)]
pub fn expected(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech, w: usize, rate: u8, indirect: bool) -> f32 {
    let wt = a.weapons[w].wtype;
    let same = plain(a, w) && t.x6_empty() && !(wt.spec().is_streak && crate::ecm6::angels(mechs));
    let ecm = if same { EcmFlags::NONE } else { crate::ecm6::pair(board, mechs, a, t) };
    on_hit(board, a, t, w, rate, indirect, ecm).unwrap_or_else(|| {
        wt.expected_damage_on_hit_with_mod(damage_distance(board, a, w, t), crate::guidance::cluster_mod(board, mechs, a, w, t, indirect))
    })
}

/// Expected damage of a hit where no target is known, at `dist` or at short range; 0 out of range. `None` for a `plain` weapon.
pub fn potential(m: &Mech, w: usize, dist: Option<i32>) -> Option<f32> {
    if plain(m, w) {
        return None;
    }
    let wt = m.weapons[w].wtype;
    let d = dist.unwrap_or(wt.spec().short_range.max(1));
    if wt.range_modifier(d).is_none() {
        return Some(0.0);
    }
    Some(match altered(m, w, BIN_AUTO) {
        Some(s) => s.on_hit(m, false, EcmFlags::NONE),
        None => crate::table6::potential(m, w, d),
    })
}

// ---- a volley ----

/// Rounds that a volley has set aside so far, by ammunition type, munition and torpedo form (Core p.187).
#[derive(Clone, Default)]
pub struct Volley(Vec<(WeaponType, Munition, bool, u16)>);
impl Volley {
    fn held(&self, m: &Mech, w: usize, kind: Munition) -> u16 {
        let key = (crate::table6::ammo_type(m, w), kind, crate::table6::is_torpedo(m, w));
        self.0.iter().filter(|p| (p.0, p.1, p.2) == key).map(|p| p.3).sum()
    }

    /// Rounds still free for weapon `w` as it fires from `bin`.
    pub fn free(&self, m: &Mech, w: usize, bin: u8) -> u16 {
        let kind = munition(m, w, bin);
        let have = if special(m) { rounds_of(m, w, kind) } else { rounds(m, w) };
        have.saturating_sub(self.held(m, w, kind))
    }

    pub fn take(&mut self, m: &Mech, w: usize, bin: u8, rounds: u16) {
        self.0.push((crate::table6::ammo_type(m, w), munition(m, w, bin), crate::table6::is_torpedo(m, w), rounds));
    }
}

/// Target of weapon `w` in `d`, and whether it takes the +1 of a second target: the one in the front arc is the first (Core
/// p.64), whatever the declaration calls it. As `combat::resolve_fire`.
pub fn aimed_at(mechs: &[Mech], d: &WeaponDeclaration, w: usize) -> (usize, bool) {
    let first = d.weapon_mask >> w & 1 == 1;
    if d.has_more() && w < crate::mech::MAX_WEAPONS {
        let target = if first { d.target_idx } else { d.secondary_for(w).unwrap_or(d.target_idx) };
        return (target, crate::stealth6::is_secondary(mechs, d, target));
    }
    let Some(s) = d.secondary_target_idx.filter(|&s| s != d.target_idx && d.secondary_weapon_mask & !d.weapon_mask != 0) else {
        return (d.target_idx, false);
    };
    let a = &mechs[d.attacker_idx];
    let front = |t: usize| crate::mek_turrets::front(a, d, mechs[t].pos);
    let swapped = d.weapon_mask != 0 && mechs[d.target_idx].alive && mechs[s].alive && !front(d.target_idx) && front(s);
    if first { (d.target_idx, swapped) } else { (s, !swapped) }
}

/// The unit has something that `settle` names.
#[inline]
pub fn settles(m: &Mech) -> bool {
    if !m.x6_empty() { return true; }
    let guns = &m.weapons[..m.num_weapons as usize];
    // Same test as !plain, but inspect the bins at most once for the whole unit.
    guns.iter().any(|g| g.wtype as u8 >= WeaponType::ProtoAC2 as u8 || crate::ac6::is_rotary(g.wtype)
        || crate::narc6::is_launcher(g.wtype)) || special(m) && guns.iter().any(|g| g.wtype.spec().uses_ammo)
}

/// Drops the choices of `d` that `check_with` and `special6::check` refuse: a rate, a level or a charge named for a weapon that does
/// not fire, that fires instead, or that has no such choice.
fn forget(m: &Mech, d: &mut WeaponDeclaration) {
    let fired = d.weapon_mask | d.secondary_weapon_mask;
    let mut x = *d.x6();
    x.saturation &= fired;
    for w in 0..MAX_WEAPONS {
        let known = w < m.num_weapons as usize;
        let fires = known && fired >> w & 1 == 1;
        x.shots[w] = if fires && crate::ac6::rotary(m, w) { x.shots[w].min(crate::ac6::MAX_RATE) } else { 0 };
        x.level[w] = if fires { x.level[w].min(crate::special6::most_levels(m, w)) } else { 0 };
        if x.charge_mask >> w & 1 == 1 && (fires || !known || !crate::special6::chargeable(m, w)) {
            x.charge_mask &= !(1 << w);
        }
    }
    *d.x6_mut() = x;
}

/// Completes a declaration: the level of a Bombast laser, the weapons that charge, the rate of each rotary autocannon, and
/// the bin of each weapon whose bins hold several munitions, so that no shot changes its munition when an earlier one has
/// emptied a bin. What is named stands. Of the munitions it takes the one that is fired without a name, or the next with a
/// free round; the choice by value is the bots'. A weapon of these left without a round is withdrawn.
pub fn settle(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration) {
    let m = &mechs[d.attacker_idx];
    if !d.x6_empty() {
        forget(m, d);
    }
    if !settles(m) {
        return;
    }
    crate::mek_turrets::settle(mechs, d);
    crate::special6::settle(board, mechs, d);
    // A proposal may carry stale links even on an unfired mount. OS has no bin (Core pp.182, 186).
    for w in 0..m.num_weapons as usize {
        if d.bin[w] != BIN_AUTO && crate::table6::one_shot(m, w) { d.bin[w] = BIN_AUTO; }
    }
    let mixed = special(m);
    let mut volley = Volley::default();
    let mut withdrawn = 0u32;
    let fired = d.weapon_mask | d.secondary_weapon_mask;
    for w in (0..m.num_weapons as usize).filter(|&w| fired >> w & 1 == 1) {
        if !crate::table6::draws_ammo(m, w) || !mixed && plain(m, w) {
            continue;
        }
        if mixed && d.bin[w] != BIN_AUTO && !bin_feeds(m, w, d.bin[w] as usize) {
            d.bin[w] = BIN_AUTO;
        }
        if mixed && d.bin[w] == BIN_AUTO {
            let kinds = munitions(m, w);
            if kinds.len() > 1 {
                let bins = kinds.into_iter().filter(|&k| !k.thunder()).filter_map(|k| bin_of(m, w, k));
                if let Some(b) = bins.into_iter().find(|&b| volley.free(m, w, b) > 0) {
                    d.bin[w] = b;
                }
            }
        }
        let free = volley.free(m, w, d.bin[w]);
        if free == 0 || mixed && munition(m, w, d.bin[w]).thunder() {
            withdrawn |= 1 << w;
            continue;
        }
        if crate::ac6::rotary(m, w) {
            let (t, second) = aimed_at(mechs, d, w);
            let units = firing(mechs, d.attacker_idx, w, d.bin[w]);
            let tn = crate::combat::weapon_to_hit_full(board, &units, d.attacker_idx, t, w, d.posture(), second).map_or(12, |x| x.0);
            crate::ac6::settle(board, m, d, w, tn, free, crate::ac6::HEAT_CAP);
        } else if free < u16::from(crate::ac6::shots(m, w, d)) && crate::combat::is_rapid_fire(&m.weapons[w].wtype.spec()) {
            d.single_mask |= 1 << w;
        }
        // An array fires all its guns or none.
        let asked = u16::from(crate::ac6::shots(m, w, d));
        if asked > free {
            withdrawn |= 1 << w;
            continue;
        }
        volley.take(m, w, d.bin[w], asked);
    }
    if withdrawn != 0 {
        let spotter = crate::spotter_plan::named(d);
        *d = crate::spotter_plan::withdraw_weapons(*d, withdrawn);
        if d.weapon_mask != 0 {
            crate::spotter_plan::set_named(d, spotter);
        }
    }
}

/// After the bins were declared by the rounds left: a weapon with several munitions keeps that of the bin named in `named`.
pub fn keep_munitions(m: &Mech, d: &mut WeaponDeclaration, named: &[u8; MAX_WEAPONS]) {
    if !special(m) {
        return;
    }
    for w in 0..m.num_weapons as usize {
        if named[w] != BIN_AUTO && bin_feeds(m, w, named[w] as usize) && munition(m, w, named[w]) != munition(m, w, d.bin[w]) {
            d.bin[w] = named[w];
        }
    }
}

/// Core pp.56, 190. One canonical representative per public munition, independent of the private link.
fn public_bin(m: &Mech, w: usize, bin: u8) -> Option<u8> {
    if munitions(m, w).len() < 2 { return None; }
    bin_of(m, w, munition(m, w, bin))
}

/// HexAttack uses one-based bins, zero for automatic, including attacks made only to light woods (p.123).
pub fn announced_hex(m: &Mech, h: &crate::fire_smoke::HexAttack) -> u8 {
    let bin = h.x6().bin.checked_sub(1).unwrap_or(BIN_AUTO);
    public_bin(m, h.w_idx, bin).map_or(0, |i| i + 1)
}

/// The bins of `d` as every player knows them. The munition of a shot is announced (Core pp.56, 190), its bin is not: a weapon with
/// several munitions names the first bin that would supply the one it fires, every other weapon none.
pub fn announced(m: &Mech, d: &WeaponDeclaration) -> [u8; MAX_WEAPONS] {
    let mut out = crate::combat::NO_BIN;
    if special(m) {
        let fired = d.weapon_mask | d.secondary_weapon_mask;
        for w in (0..m.num_weapons as usize).filter(|&w| fired >> w & 1 == 1) {
            if let Some(bin) = public_bin(m, w, d.bin[w]) {
                out[w] = bin;
            }
        }
    }
    out
}

/// `settle` for a whole volley; `None` when no shooter has anything to name.
pub fn settle_all(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> Option<Vec<WeaponDeclaration>> {
    if !decls.iter().any(|d| settles(&mechs[d.attacker_idx])) {
        return None;
    }
    let mut out = decls.to_vec();
    out.iter_mut().for_each(|d| settle(board, mechs, d));
    Some(out)
}

/// A shot at a hex as declared: its weapon, bin (`BIN_AUTO` for none) and rate (0 where there is none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexShot {
    pub w: usize,
    pub bin: u8,
    pub shots: u8,
}
impl HexShot {
    /// From the members of `HexAttackX6`: the bin is 1 + the value, 0 for none named; 0 shots is the full rate.
    pub fn declared(m: &Mech, w: usize, bin: u8, shots: u8) -> Self {
        let bin = bin.checked_sub(1).unwrap_or(BIN_AUTO);
        let full = if shots == 0 && w < m.num_weapons as usize && crate::ac6::rotary(m, w) {
            rounds_of(m, w, munition(m, w, bin)).min(u16::from(crate::ac6::MAX_RATE)) as u8
        } else {
            shots
        };
        Self { w, bin, shots: full }
    }
}

/// Every rotary autocannon that fires names a rate, a named bin feeds its weapon, and no munition is promised beyond its
/// rounds, over both targets and the hex shots (Core pp.61, 72). A bin or a rate named for nothing is refused.
pub fn check_with(m: &Mech, d: &WeaponDeclaration, hex: &[HexShot]) -> Result<(), &'static str> {
    if !settles(m) {
        return if d.x6().shots == [0; MAX_WEAPONS] && hex.iter().all(|x| x.shots == 0) { Ok(()) } else { Err("rate on a weapon that has none") };
    }
    // One volley with the hex shots among the weapons: the same rules hold for them.
    let mut all = *d;
    for x in hex {
        if x.w >= m.num_weapons as usize || (all.weapon_mask | all.secondary_weapon_mask) >> x.w & 1 == 1 {
            return Err("invalid or repeated hex weapon");
        }
        all.weapon_mask |= 1 << x.w;
        all.x6_mut().shots[x.w] = x.shots;
        all.bin[x.w] = x.bin;
    }
    let fired = all.weapon_mask | all.secondary_weapon_mask;
    let mut volley = Volley::default();
    for w in 0..MAX_WEAPONS {
        crate::ac6::check(m, w, fired >> w & 1 == 1, &all)?;
        if w < m.num_weapons as usize && all.bin[w] != BIN_AUTO && crate::table6::one_shot(m, w) {
            return Err("a one-shot launcher has no external bin");
        }
        if w >= m.num_weapons as usize || fired >> w & 1 == 0 || !crate::table6::draws_ammo(m, w) || !special(m) {
            continue;
        }
        if all.bin[w] != BIN_AUTO && !bin_feeds(m, w, all.bin[w] as usize) {
            return Err("the bin does not feed the weapon");
        }
        if (d.weapon_mask | d.secondary_weapon_mask) >> w & 1 != 0 && munition(m, w, all.bin[w]).thunder() {
            return Err("Thunder targets only a hex");
        }
        let spent = u16::from(crate::ac6::shots(m, w, &all));
        if volley.free(m, w, all.bin[w]) < spent {
            return Err(crate::phase_history::OVERCOMMITTED);
        }
        volley.take(m, w, all.bin[w], spent);
    }
    Ok(())
}

/// Takes one round for weapon `w`; `None` where main's own draw does it, on a unit whose bins of a type are all alike.
/// `start` is the unit before the volley. The named bin supplies it while it can, then a bin with the same munition, never
/// another one (Core pp.72, 190; E3-R3).
pub fn draw(m: &mut Mech, start: &Mech, w: usize, bin: u8, committed: bool) -> Option<bool> {
    if !special(start) {
        return None;
    }
    let Some(first) = first_bin(start, w, bin) else { return Some(false) };
    let kind = start.ammo[first].munition;
    let named = bin != BIN_AUTO && first == bin as usize;
    let fits = |m: &Mech, i: usize| m.ammo[i].munition == kind && bin_feeds(m, w, i);
    let pick = if named && fits(m, first) {
        Some(first)
    } else {
        let order = equipment_rules::megamek_bin_order(m, crate::table6::ammo_type(m, w));
        let linked = order.iter().copied().find(|&i| fits(m, i));
        if named && committed || !crate::game_rules::on(crate::game_rules::PLAYER_CHOICES) {
            linked
        } else {
            order.into_iter().filter(|&i| fits(m, i)).min_by_key(|&i| equipment_rules::drain_key(m, i, linked))
        }
    };
    if let Some(i) = pick {
        m.ammo[i].shots -= 1;
    }
    Some(pick.is_some())
}

/// Takes the rounds of one shot at a hex, all of one munition, `bin` first; returns how many there were.
pub fn draw_burst(m: &mut Mech, w: usize, bin: u8, shots: u8) -> u8 {
    let start = *m;
    draw_burst_from(m, &start, w, bin, shots)
}

/// Core pp.72, 190. Earlier shots can empty a bin. Its declared load is
/// determined from the same pre-volley shooter as the effects of this shot.
pub(crate) fn draw_burst_from(m: &mut Mech, start: &Mech, w: usize, bin: u8, shots: u8) -> u8 {
    // Core pp.123, 182, 186. Even an Inferno ignition shot spends the
    // launcher's own round. Check the live mount before looking for bins.
    if crate::table6::one_shot(m, w) {
        if shots == 0 || m.mount(w).flags & MOUNT_SPENT != 0 { return 0; }
        crate::table6::spend(m, w);
        return 1;
    }
    let kind = crate::table6::ammo_type(start, w);
    (0..shots).take_while(|_| draw(m, start, w, bin, true).unwrap_or_else(|| m.consume_ammo_from(kind, bin))).count() as u8
}
