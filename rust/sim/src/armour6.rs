//! The eight special armours (Core pp.91, 201-202). A caller that deals damage names its source by the `HitClass` of
//! `combat::apply_damage_from`; `strike` turns the points of the hit into the same loss on standard armour.
use crate::hex::Board;
use crate::mech::*;
use crate::rng::Rng;
use crate::struct6::facing;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Untyped,
    Ballistic,
    Missile,
    /// Lasers, PPCs, flamers, plasma weapons.
    Energy,
    /// Physical attacks, the attacker's own damage from a charge or a death from above included.
    Physical,
    /// Falls, accidental falls from above, building collapses.
    Fall,
    Area,
    /// Artillery cannon shell, including its ring: both DB and AE (Core p.248).
    Cannon,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HitClass {
    pub source: Source,
    pub heat: bool,
    /// Armour-piercing autocannon ammunition: the modifier of its check (Core p.191), 0 for any other hit.
    pub ap: i8,
    /// Re-engineered laser (Core p.185).
    pub reengineered: bool,
    /// Acid missile (Core p.192): the caller has set its damage by `acid_damage`.
    pub acid: bool,
    pub mek_taser: bool,
    /// A shield-eligible hit stays eligible when excess goes inward.
    /// A fall on another Mek and the falling Mek's own damage differ here.
    pub shield_on_transfer: bool,
}

impl HitClass {
    pub const fn of(source: Source) -> Self {
        HitClass { source, heat: false, ap: 0, reengineered: false, acid: false, mek_taser: false, shield_on_transfer: false }
    }

    pub fn weapon(wtype: WeaponType) -> Self {
        use WeaponType::{LargeReengineeredLaser, MediumReengineeredLaser, SmallReengineeredLaser};
        let s = wtype.spec();
        HitClass {
            source: match s.class {
                WeaponClass::Energy => Source::Energy,
                WeaponClass::Ballistic if crate::area6::cannon(wtype) => Source::Cannon,
                WeaponClass::Ballistic => Source::Ballistic,
                WeaponClass::Missile => Source::Missile,
                WeaponClass::Special if crate::narc6::is_launcher(wtype) => Source::Missile, // Core p.250: type M
                WeaponClass::Special => Source::Untyped,
            },
            mek_taser: wtype == WeaponType::MekTaser,
            heat: s.is_flamer || wtype.is_plasma() || s.target_heat > 0 || s.heat_dice != HeatDice::None,
            reengineered: matches!(wtype, SmallReengineeredLaser | MediumReengineeredLaser | LargeReengineeredLaser),
            ..HitClass::default()
        }
    }
}

#[inline]
pub fn kind(m: &Mech) -> u8 {
    m.x6().armor_kind
}

#[inline]
pub fn at(m: &Mech, face: usize) -> u8 {
    let mask = m.x6().patchwork;
    let loc = if face >= ARMOR_CTR { face - ARMOR_CTR + LOC_CT } else { face };
    if mask == 0 || mask & (1 << loc) != 0 { kind(m) } else if m.crits[loc].contains(&CritSlot::Reactive) { ARMOR_KIND_REACTIVE } else { 0 }
}

/// What `points` do to a facing with `pips` left, one of them half gone if `half`: (pips lost, points for the
/// structure, a pip is half gone afterwards).
pub fn absorb(kind: u8, hit: HitClass, pips: u32, half: bool, points: u32) -> (u32, u32, bool) {
    let plain = |points: u32| (points.min(pips), points.saturating_sub(pips), false);
    if pips == 0 {
        return (0, points, false);
    }
    let two_per_pip = || {
        if points <= 2 * pips { (points.div_ceil(2), 0, false) } else { (pips, points - 2 * pips, false) }
    };
    match (kind, hit.source) {
        // TaserEffects.MEK takes a full pip even when hardened or ferro-lamellor.
        (ARMOR_KIND_HARDENED | ARMOR_KIND_FERRO_LAMELLOR, _) if hit.mek_taser => plain(points),
        // Core p.191: ablative, ballistic-reinforced and hardened armour are standard armour to it.
        (ARMOR_KIND_ABA | ARMOR_KIND_BALLISTIC_REINFORCED | ARMOR_KIND_HARDENED, _) if hit.ap != 0 => plain(points),
        (ARMOR_KIND_FERRO_LAMELLOR | ARMOR_KIND_REFLECTIVE | ARMOR_KIND_HARDENED, _) if hit.reengineered => plain(points),
        (ARMOR_KIND_BALLISTIC_REINFORCED | ARMOR_KIND_FERRO_LAMELLOR | ARMOR_KIND_REFLECTIVE | ARMOR_KIND_REACTIVE, _)
            if hit.acid => plain(points),
        (ARMOR_KIND_FERRO_LAMELLOR, _) => plain(points - points.div_ceil(5)),
        (ARMOR_KIND_HARDENED, _) => {
            let capacity = 2 * pips - u32::from(half);
            if points > capacity {
                return (pips, points - capacity, false);
            }
            let rest = capacity - points;
            (pips - rest.div_ceil(2), 0, rest % 2 == 1)
        }
        (ARMOR_KIND_BALLISTIC_REINFORCED, Source::Ballistic | Source::Missile | Source::Cannon) => two_per_pip(),
        (ARMOR_KIND_REACTIVE, Source::Missile | Source::Area | Source::Cannon) => two_per_pip(),
        (ARMOR_KIND_REFLECTIVE, Source::Energy) => two_per_pip(),
        (ARMOR_KIND_REFLECTIVE, Source::Physical | Source::Fall | Source::Area | Source::Cannon) => {
            (pips.min(2 * points), points.saturating_sub(pips.div_ceil(2)), false)
        }
        (ARMOR_KIND_IMPACT_RESISTANT, Source::Fall) => plain((points / 2).max(1)),
        (ARMOR_KIND_IMPACT_RESISTANT, Source::Physical) => plain((points - points.div_ceil(3)).max(1)),
        (ARMOR_KIND_HEAT_DISSIPATING, _) if hit.heat => plain(points.div_ceil(2)),
        _ => plain(points),
    }
}

/// Core p.202: ferro-lamellor armour reduces the hit to nothing, so it injures no MechWarrior and makes no check.
#[inline]
pub fn nullified(m: &Mech, loc: usize, rear: bool, points: u32, hit: HitClass) -> bool {
    kind(m) == ARMOR_KIND_FERRO_LAMELLOR && {
        let pips = u32::from(if loc == crate::big_meks::CL { m.leg_armor(loc) } else { m.armor[facing(loc, rear)] });
        pips > 0 && points > 0 && absorb(ARMOR_KIND_FERRO_LAMELLOR, hit, pips, false, points) == (0, 0, false)
    }
}

/// `points` on armour facing `face` as the same loss on standard armour: the pips that fall, plus the points that go on
/// to the structure. Ablative armour cancels the through-armour check, hardened armour gives it -2 (Core p.91).
#[inline]
pub fn strike(m: &mut Mech, face: usize, points: u32, hit: HitClass, tac: &mut bool, tac_mod: &mut i32) -> u32 {
    if m.x6().armor_kind == 0 { points } else { strike_kind(m, face, points, hit, tac, tac_mod) }
}

fn strike_kind(m: &mut Mech, face: usize, points: u32, hit: HitClass, tac: &mut bool, tac_mod: &mut i32) -> u32 {
    let kind = at(m, face);
    let pips = u32::from(m.armor[face]);
    if kind == 0 || pips == 0 || points == 0 {
        return points;
    }
    match kind {
        ARMOR_KIND_ABA if hit.ap == 0 => *tac = false,
        ARMOR_KIND_HARDENED if hit.ap == 0 && !hit.reengineered => *tac_mod = -2,
        _ => {}
    }
    let bit = 1u16 << face;
    let was = m.x6().armor_half;
    let (lost, inward, half) = absorb(kind, hit, pips, was & bit != 0, points);
    let halves = was & !bit | if half { bit } else { 0 };
    // Written only when it differs: each other value is another record.
    if halves != was {
        m.x6_mut().armor_half = halves;
    }
    lost + inward
}

/// The armour facing that a hit rolled on `loc` strikes: a lost location passes it inward (Core p.89).
pub(crate) fn struck(m: &Mech, mut loc: usize, rear: bool) -> (u8, u8) {
    while m.structure_at(loc) == 0 {
        match inward_location(loc) {
            Some(next) => loc = next,
            None => break,
        }
    }
    if loc == crate::big_meks::CL { return (m.leg_armor(loc), kind(m)); }
    let face = facing(loc, rear);
    (m.armor[face], at(m, face))
}

/// Whether armour-piercing ammunition that damages only armour there makes its check (Core p.191). Ask before the hit.
pub fn ap_check(m: &Mech, loc: usize, rear: bool) -> bool {
    struck(m, loc, rear).0 > 0
        && !matches!(struck(m, loc, rear).1, ARMOR_KIND_ABA | ARMOR_KIND_BALLISTIC_REINFORCED | ARMOR_KIND_HARDENED)
}

/// Damage of one acid missile (Core p.192). Ask before the hit.
pub fn acid_damage(m: &Mech, loc: usize, rear: bool) -> u32 {
    let affected = m.x6().commercial() || matches!(struck(m, loc, rear).1, ARMOR_KIND_BALLISTIC_REINFORCED | ARMOR_KIND_FERRO_LAMELLOR | ARMOR_KIND_REFLECTIVE
        | ARMOR_KIND_REACTIVE);
    if affected && struck(m, loc, rear).0 >= 3 { 3 } else { 2 }
}

/// Core p.202: the heat of a weapon that strikes heat-dissipating armour is 0. Ask before the hit.
#[inline]
pub fn dissipates(m: &Mech, loc: usize, rear: bool) -> bool {
    m.x6().armor_kind == ARMOR_KIND_HEAT_DISSIPATING && struck(m, loc, rear).0 > 0
}

/// Core p.202: any amount of heat-dissipating armour keeps out the heat of burning hexes.
#[inline]
pub fn fireproof(m: &Mech) -> bool {
    m.x6().armor_kind == ARMOR_KIND_HEAT_DISSIPATING && m.total_armor() > 0
}

/// Core p.202: hardened armour, +1 to every piloting skill roll. E11-R6 (provisional): bare locations do not end it.
#[inline]
pub fn psr_mod(m: &Mech) -> i32 {
    i32::from(m.x6().armor_kind == ARMOR_KIND_HARDENED)
}

/// Core p.202: hardened armour, -1 Running MP, boosted running included (p.45).
#[inline]
pub fn run_penalty(m: &Mech) -> u8 {
    // BipedMek.hasMPReducingHardenedArmor checks the legs specifically.
    u8::from(at(m, LOC_LL) == ARMOR_KIND_HARDENED || at(m, LOC_RL) == ARMOR_KIND_HARDENED)
}

// ---- Reactive armour slots (Core p.202) ------------------------------------------------------------------------

/// A slot that can take a critical hit. Reactive slots are inapplicable.
#[inline]
pub fn open_slot(m: &Mech, loc: usize, k: usize) -> bool {
    !m.crit_hit[loc][k] && !matches!(m.crits[loc][k], CritSlot::Empty | CritSlot::Reactive)
}

pub enum Award {
    Slot(usize),
    /// The critical hit set off the armour.
    Spent,
    /// Only reactive slots, and the armour held: the critical hit transfers.
    Transfers,
}

/// The slot one critical hit in `loc` strikes, if a reactive slot there can still go off. The armour counts while the
/// front facing has a point, as MegaMek reads it.
#[inline]
pub fn reactive_award(board: &Board, m: &mut Mech, loc: usize, immediate: bool, rng: &mut Rng) -> Option<Award> {
    if at(m, loc) != ARMOR_KIND_REACTIVE || m.armor[loc] == 0 || m.internal[loc] == 0 {
        return None;
    }
    let count = usize::from(m.crit_counts[loc]);
    if !m.crits[loc][..count].contains(&CritSlot::Reactive) {
        return None;
    }
    let ordinary = (0..count).any(|k| open_slot(m, loc, k));
    let extent = count.max(if loc == LOC_HD || m.is_leg(loc) { 6 } else { 12 });
    loop {
        let k = rng.gen_range(extent);
        if k >= count {
            continue;
        }
        if open_slot(m, loc, k) {
            return Some(Award::Slot(k));
        }
        if m.crits[loc][k] != CritSlot::Reactive {
            continue;
        }
        if rng.roll_2d6() == 2 {
            set_off(board, m, loc, immediate, rng);
            return Some(Award::Spent);
        }
        if !ordinary {
            return Some(Award::Transfers);
        }
    }
}

fn set_off(board: &Board, m: &mut Mech, loc: usize, immediate: bool, rng: &mut Rng) {
    let back = facing(loc, true);
    let pips = u32::from(m.armor[loc]) + if back == loc { 0 } else { u32::from(m.armor[back]) };
    m.armor[loc] = 0;
    m.armor[back] = 0;
    crate::struct6::tally(m, pips);
    if loc == LOC_HD && !m.torso_cockpit() {
        // As MegaMek, where Core is silent: the loss of the armour and the point of structure are two hits on the head.
        crate::combat::inflict_pilot_hits(m, 1, immediate, rng);
    }
    crate::combat::apply_damage(board, m, loc, false, 1, false, false, immediate, rng);
}

// ---- Bots ------------------------------------------------------------------------------------------------------

/// Hit Location Table shares of 36 (front), HD to RL.
pub(crate) const SHARE: [f32; 8] = [1.0, 7.0, 5.0, 5.0, 5.0, 5.0, 4.0, 4.0];

/// Expected loss per point of damage in hits of `group` points from `hit`, against 1 for standard armour.
fn worth(m: &Mech, hit: HitClass, group: u32) -> f32 {
    let kind = kind(m);
    if kind == 0 || group == 0 {
        return 1.0;
    }
    let lost_per_point = |kind: u8| {
        let (lost, ..) = absorb(kind, hit, 1000, false, group);
        if kind == ARMOR_KIND_HARDENED && hit.ap == 0 && !hit.reengineered { 0.5 } else { lost as f32 / group as f32 }
    };
    if m.x6().patchwork != 0 {
        let held = (0..8).filter(|&l| m.internal[l] > 0);
        let all: f32 = held.clone().map(|l| SHARE[l]).sum();
        if all == 0.0 { return 1.0; }
        return held.map(|l| SHARE[l] * match at(m, l) { k if k != 0 && m.armor[l] > 0 => lost_per_point(k), _ => 1.0 }).sum::<f32>() / all;
    }
    let per_point = lost_per_point(kind);
    let (mut armoured, mut all) = (0.0, 0.0);
    for loc in 0..8 {
        if m.internal[loc] > 0 {
            all += SHARE[loc];
            armoured += if m.armor[loc] > 0 && at(m, loc) != 0 { SHARE[loc] } else { 0.0 };
        }
    }
    if all == 0.0 { 1.0 } else { 1.0 + (per_point - 1.0) * armoured / all }
}

/// `weapon_worth` of one armour-piercing shell of `points`: the armours that stop its check do not blunt it (Core p.191).
pub fn piercing_worth(target: &Mech, ap: i32, points: u32) -> f32 {
    worth(target, HitClass { ap: ap as i8, ..HitClass::weapon(WeaponType::AC10) }, points)
}

/// The factor on `WeaponType::expected_damage_on_hit*` against `target`.
#[inline]
pub fn weapon_worth(target: &Mech, wtype: WeaponType, dist: i32) -> f32 {
    if target.x6().armor_kind == 0 {
        return 1.0;
    }
    let s = wtype.spec();
    if crate::area6::cannon(wtype) {
        return worth(target, HitClass::weapon(wtype), 5);
    }
    let group = if s.cluster_rack > 0 { s.cluster_group.max(1) } else { wtype.damage_at_range(dist) };
    worth(target, HitClass::weapon(wtype), u32::from(group))
}

/// Expected loss of `target` from one physical hit of `points`.
#[inline]
pub fn physical(target: &Mech, points: f32) -> f32 {
    if target.x6().armor_kind == 0 { points } else { points * worth(target, HitClass::of(Source::Physical), points as u32) }
}

/// Expected loss of `target` from the 5-point groups of a charge or a death from above.
#[inline]
pub fn physical_groups(target: &Mech, points: f32) -> f32 {
    if target.x6().armor_kind == 0 { points } else { points * worth(target, HitClass::of(Source::Physical), 5) }
}

/// Expected loss of `m` from `points` of fall damage.
#[inline]
pub fn fall(m: &Mech, points: f32) -> f32 {
    if m.x6().armor_kind == 0 { points } else { points * worth(m, HitClass::of(Source::Fall), 5) }
}
