//! Talons, lances, vibroblades, spikes and shields, and a retractable blade in a punch (Core pp.79-82, 194-196): rules, menu and
//! the bots' calculator. The other physical weapons, claws and clubs are played by `combat` and chosen by `bot`; this module
//! takes a pair of units over only when one of them carries something of its own (`concerned`), or when the target stands half hidden
//! in a Level 1 building, which takes the hits on its legs (p.136).
use crate::armour6::{HitClass, Source};
use crate::combat::{
    apply_committed_hit_from, apply_damage_from, contact_damage, contact_modifier, contact_modifier_on, destroy_location, is_location_submerged,
    kick_to_hit_with_leg, late_check, loss_check, melee_to_hit_on, physical_table, prob_2d6, punch_to_hit_with_twist, roll_critical_check,
    Contact, PhysTable, PhysicalChecks, PhysicalDeclaration, PhysicalKind,
};
use crate::equipment_switches::{AVALANCHE, BLADE_IN_PUNCH};
use crate::hex::Board;
use crate::los::{combat_arc, Arc};
use crate::mech::{
    inward_location, CritSlot, Mech, MeleeWeapon, ARMOR_KIND_ABA, LOC_CT, LOC_HD, LOC_LA, LOC_LL, LOC_LT, LOC_RA, LOC_RL, LOC_RT,
};
use crate::movement::MoveCandidate;
use crate::rng::Rng;
use crate::steps6::Step;
use crate::x6::{MoveX6, PhysicalX6};

/// `MechX6::charge_weapon`, `MoveX6::charge_weapon`.
pub const CHARGE_LANCE: u8 = 1;
pub const CHARGE_SPIKES: u8 = 2;

const PHYSICAL: HitClass = HitClass::of(Source::Physical);
const ARM: [usize; 2] = [LOC_LA, LOC_RA];

/// The weapon built into `arm` is one of this module: a lance or a vibroblade.
#[inline]
pub fn armed(m: &Mech, arm: usize) -> bool {
    m.melee_weapon[arm] == MeleeWeapon::Lance || vibroblade(m.melee_weapon[arm]).is_some()
}

/// Core p.196: a destroyed foot actuator destroys the talons too.
pub fn talon(m: &Mech, leg: usize) -> bool {
    let side = leg & 1;
    if m.x6().talon[side] & (1 << (leg >> 1)) == 0 {
        return false;
    }
    if leg < 2 {
        return !m.leg_foot_hit[side] && !m.leg_unusable(LOC_LL + side);
    }
    let front = m.x6().front_leg[side];
    front.foot == 0 && front.flooded == 0 && m.internal[ARM[side]] > 0
}

fn has_weapon(m: &Mech, arm: usize, w: MeleeWeapon) -> bool {
    m.melee_weapon[arm] == w && m.internal[ARM[arm]] > 0 && !m.hull_breached(ARM[arm])
}

/// Core p.195: a punch with `arm` may extend the blade.
fn may_extend(board: &Board, m: &Mech, arm: usize) -> bool {
    has_weapon(m, arm, MeleeWeapon::RetractableBlade) && board.switches.on(BLADE_IN_PUNCH)
}

fn lances(m: &Mech) -> usize {
    (0..2).filter(|&k| has_weapon(m, k, MeleeWeapon::Lance)).count()
}

/// Core p.196: spikes work on in a breached location, not in a destroyed one.
pub fn spiked(m: &Mech, loc: usize) -> bool {
    loc!=crate::big_meks::CL && m.x6().spikes & (1 << loc) != 0 && m.internal[loc] > 0
}

fn torso_spikes(m: &Mech) -> usize {
    [LOC_CT, LOC_LT, LOC_RT].into_iter().filter(|&l| spiked(m, l)).count()
}

/// The unit's own attacks are played and chosen here.
fn carrier(m: &Mech) -> bool {
    m.x6().talon != [0; 2] || armed(m, 0) || armed(m, 1)
}

fn concerned(board: &Board, a: &Mech, t: &Mech) -> bool {
    a.x6().big_version!=0 || t.x6().big_version!=0 || carrier(a) || t.x6().spikes != 0 || t.x6().shield_size != [0; 2] || a.x6().shield_size != [0; 2] || (0..2).any(|k| may_extend(board, a, k))
}

// ---- shields (Core pp.195-196) ---------------------------------------------------------------

const SIDE_TORSO: [usize; 2] = [LOC_LT, LOC_RT];

/// The shield on `arm` still absorbs damage; a hull breach of the arm does not matter.
pub fn shield(m: &Mech, arm: usize) -> bool {
    m.x6().shield_size[arm] != 0 && m.x6().shield_da[arm] > 0 && m.x6().shield_dc[arm] > 0 && m.internal[ARM[arm]] > 0
}

fn raised_covers(arm: usize, loc: usize) -> bool {
    loc == LOC_CT || loc == ARM[arm] || loc == SIDE_TORSO[arm] || loc == LOC_LL + arm
}

/// The arm whose shield takes a hit on `loc`. Hits on the rear always pass.
fn guard(m: &Mech, loc: usize, rear: bool) -> Option<usize> {
    if rear {
        return None;
    }
    (0..2).find(|&k| shield(m, k) && (loc == ARM[k] || usize::from(m.x6().shield_raised) == k + 1 && raised_covers(k, loc)))
}

pub(crate) fn guards_location(m: &Mech, loc: usize, rear: bool) -> bool {
    guard(m, standing_loc(m, loc), rear).is_some()
}

/// Armour-piercing effects stop at a shield.
pub fn stops_piercing(m: &Mech, loc: usize, rear: bool) -> bool {
    guards_location(m, loc, rear)
}

fn wear(m: &mut Mech, arm: usize, da: u8, dc: u8) {
    let mut x = m.x6_mut();
    x.shield_da[arm] = x.shield_da[arm].saturating_sub(da);
    x.shield_dc[arm] = x.shield_dc[arm].saturating_sub(dc);
}

/// Core pp.195-196. Charge DC once per protected location actually reached,
/// skipping missing locations. Return the damage left for armour and structure.
pub(crate) fn past_shield(m: &mut Mech, loc: usize, rear: bool, points: u32) -> u32 {
    if points > 0 {
        if let Some(arm) = guard(m, standing_loc(m, loc), rear) {
            wear(m, arm, 0, 1);
            return points.saturating_sub(u32::from(m.x6().shield_da[arm]));
        }
    }
    points
}

/// `combat::apply_committed_hit_from` for damage from outside, the unit's own falls and mines excepted. The shield takes its DA
/// off first, those points count for no piloting roll, and each hit costs 1 DC. Reading E7-R13: a through-armour result
/// stays with the points that pass; only a floating critical hit, an optional rule (p.95), goes to the shield.
#[allow(clippy::too_many_arguments)]
pub(crate) fn external_hit(board: &Board, m: &mut Mech, loc: usize, rear: bool, points: u32, hit: HitClass, tac: bool, cover: bool,
    immediate: bool, rng: &mut Rng) {
    if points == 0 || cover && m.is_leg(loc) { return; }
    let mut hit = hit;
    let mut points = points;
    let mut tac = tac;
    if m.x6().shield_size != [0; 2] {
        let floating_guard = if board.floating_crits && tac && m.alive { guard(m, standing_loc(m, loc), rear) } else { None };
        points = past_shield(m, loc, rear, points);
        if let Some(arm) = floating_guard {
            // Core p.196: critical damage goes to the shield as though its slots were hit.
            let hits = match rng.roll_2d6() {
                8..=9 => 1,
                10..=11 => 2,
                12 => 3,
                _ => 0,
            };
            wear(m, arm, hits, 5 * hits);
            tac = false;
        }
        if points == 0 { return; }
        hit.shield_on_transfer = true;
    }
    apply_committed_hit_from(board, m, loc, rear, points, hit, tac, cover, immediate, rng);
}

/// One group of the damage from a 'Mech that fell on `m`: an external source (Core p.195), so a shield counts.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dropped_on(board: &Board, m: &mut Mech, loc: usize, rear: bool, points: u32, hit: HitClass, tac: bool, immediate: bool,
    rng: &mut Rng) {
    if m.x6().shield_size == [0; 2] {
        apply_damage_from(board, m, loc, rear, points, hit, tac, false, immediate, rng);
    } else {
        external_hit(board, m, loc, rear, points, hit, tac, false, immediate, rng);
    }
}

/// A raised shield bars attacks with the limbs it covers.
#[inline]
pub fn barred(m: &Mech, loc: usize) -> bool {
    m.x6().shield_raised != 0 && raised_covers(usize::from(m.x6().shield_raised) - 1, loc)
}

/// The same for weapons, rear-mounted ones excepted.
#[inline]
pub fn weapon_barred(m: &Mech, w: &crate::mech::MountedWeapon) -> bool {
    m.x6().shield_raised != 0 && !w.rear_mounted && (barred(m, usize::from(w.loc)) || w.second_loc().is_some_and(|l| barred(m, l)))
}

/// Every anti-missile system that could engage lies behind the raised shield; one that faces the rear does not (Core p.195).
/// Ordinary systems count before laser systems.
pub fn ams_barred(m: &Mech) -> bool {
    if m.x6().shield_raised == 0 {
        return false;
    }
    if m.has_ams() && m.ams_ammo > 0 {
        return !m.ams.iter().any(|x| m.ams_works(x) && (x.rear || !barred(m, x.loc.into())));
    }
    !crate::special6::laser(m).is_some_and(|p| !barred(m, p.loc.into()))
}

/// Core p.206: a system engages attacks from the arc of its location.
pub fn ams_covers(m: &Mech, from: crate::hex::Coord) -> bool {
    if m.has_ams() && m.ams_ammo > 0 {
        return crate::equipment_rules::ams_covering(m, from) != 0;
    }
    crate::special6::laser(m).is_some_and(|p| {
        let loc = usize::from(p.loc);
        let arc = if m.is_leg(loc) { LOC_LL } else { loc };
        !barred(m, loc) && crate::los::weapon_in_arc(m.pos, m.facing, m.torso_twist, arc, false, from)
    })
}

/// Core p.195 table: a working medium or large shield costs 1 MP, not below a base Walking MP of 1.
pub fn walk_loss(m: &Mech) -> u8 {
    if m.x6().shield_size == [0; 2] {
        return 0;
    }
    let n = (0..2).filter(|&k| m.x6().shield_size[k] >= 2 && shield(m, k)).count() as u8;
    n.min(m.base_walk.saturating_sub(1))
}

/// A large shield bars jumping. Stock MegaMek takes 1 Jumping MP for a medium one; the page says only "-1 MP".
pub fn jump_mp(m: &Mech, jump: u8) -> u8 {
    if m.x6().shield_size == [0; 2] {
        return jump;
    }
    let count = |size: u8| (0..2).filter(|&k| m.x6().shield_size[k] == size && shield(m, k)).count() as u8;
    if count(3) > 0 { 0 } else { jump.saturating_sub(count(2)) }
}

/// The unit is asked about its shields at the start of every phase (Core p.195), in the air for a death from above too
/// (reading E7-R9).
pub fn may_raise(m: &Mech) -> bool {
    (shield(m, 0) || shield(m, 1)) && m.alive && !m.shutdown && !m.pilot_unconscious
}

/// Every shield is lowered at the end of its phase.
pub fn lower_shields(mechs: &mut [Mech]) {
    for m in mechs.iter_mut().filter(|m| m.x6().shield_raised != 0) {
        m.x6_mut().shield_raised = 0;
    }
}

// ---- rules ----------------------------------------------------------------------------------

/// Punch damage before myomer and actuators: a claw's (Core p.194), or the fist's with the bash of a shield (p.196).
pub fn punch_base(m: &Mech, arm: usize) -> u8 {
    if m.claw[arm] { m.tonnage.div_ceil(7) } else { m.tonnage.div_ceil(10) + m.x6().shield_size[arm] }
}

/// Core pp.81, 87-88. Reading E7-R6, as MegaMek: talons x1.5 rounded normally, then myomer doubles, then the actuators.
pub fn kick_damage(m: &Mech, leg: usize) -> u32 {
    if m.leg_hip_hit[0] || m.leg_hip_hit[1] || m.center_damage().hip {
        return 0;
    }
    let mut d = u32::from(m.tonnage / 5);
    if talon(m, leg) {
        d = (3 * d + 1) / 2;
    }
    if m.physical_tsm() {
        d *= 2;
    }
    (d >> (m.leg_upper_lower_hits[0] + m.leg_upper_lower_hits[1] + m.center_damage().actuators).min(8)).max(1)
}

/// Core p.80: both talons multiply the rounded damage by 1.5, rounded up; myomer does not count (p.196).
pub fn dfa_damage(m: &Mech) -> u32 {
    let d = crate::charge_dfa::dfa_damage(m.tonnage);
    if (0..4).filter(|&leg| talon(m, leg)).count() >= 2 { (3 * d).div_ceil(2) } else { d }
}

/// Core pp.196, 250: damage and heat of an activated vibroblade.
fn vibroblade(w: MeleeWeapon) -> Option<(u32, u8)> {
    match w {
        MeleeWeapon::VibroSmall => Some((7, 3)),
        MeleeWeapon::VibroMedium => Some((10, 5)),
        MeleeWeapon::VibroLarge => Some((14, 7)),
        _ => None,
    }
}

pub fn vibro_heat(w: MeleeWeapon) -> u8 {
    vibroblade(w).map_or(0, |v| v.1)
}

/// Points of one hit of a lance or vibroblade, which may be activated.
pub fn weapon_damage(m: &Mech, w: MeleeWeapon, active: bool) -> u32 {
    let tons = u32::from(m.tonnage);
    let vibro = vibroblade(w).map_or(0, |v| v.0);
    if active && vibro > 0 {
        return vibro;
    }
    let base = match w {
        MeleeWeapon::Lance => tons.div_ceil(5),
        _ if vibro > 0 => (tons.div_ceil(10) + 1).min(vibro),
        _ => 0,
    };
    if m.physical_tsm() { 2 * base } else { base }
}

/// Points of a declared swing of any weapon.
pub(crate) fn swing_points(a: &Mech, d: &PhysicalDeclaration, place: usize) -> u32 {
    if d.x6().active { weapon_damage(a, a.melee_weapon[place], true) } else { a.melee_damage(place).into() }
}

/// The table a declared swing rolls on: the one it calls, else that of the levels (Core p.77).
fn swing_table(board: &Board, a: &Mech, t: &Mech, d: &PhysicalDeclaration) -> PhysTable {
    if d.table == PhysTable::Full { physical_table(board, a, t, d.kind) } else { d.table }
}

fn punches(kind: PhysicalKind, arm: usize) -> bool {
    match kind {
        PhysicalKind::PunchBoth => true,
        PhysicalKind::PunchLeft => arm == 0,
        PhysicalKind::PunchRight => arm == 1,
        _ => false,
    }
}

/// Target number of a declared swing of a weapon or club.
pub fn declared_to_hit(board: &Board, a: &Mech, t: &Mech, d: &PhysicalDeclaration) -> Option<i32> {
    melee_to_hit_on(board, a, t, d.kind.weapon()?, d.physical_twist, d.table)
}

fn kicks(kind: PhysicalKind) -> bool {
    matches!(kind, PhysicalKind::Kick | PhysicalKind::MuleKick)
}

pub(crate) fn kick_points(a: &Mech, t: &Mech, leg: usize) -> u32 {
    if a.is_quad() { crate::quad6::kick_with(a, t, leg).into() } else { kick_damage(a, leg) }
}

/// The leg that kicks: the one named (1 left, 2 right), else the first that can.
fn kick_leg(board: &Board, a: &Mech, t: &Mech, named: u8) -> Option<usize> {
    let can = |leg: usize| kick_to_hit_with_leg(board, a, t, leg).is_some();
    (0..2).find(|&leg| (named == 0 || usize::from(named) == leg + 1) && can(leg))
}

/// Refuses a declaration that names a choice its unit does not have. The table called is judged by the target number.
pub fn check(board: &Board, a: &Mech, t: &Mech, d: &PhysicalDeclaration) -> Result<(), &'static str> {
    let (x, none) = (*d.x6(), PhysicalX6::NONE);
    if x == none {
        return Ok(());
    }
    let ok = match d.kind {
        PhysicalKind::Kick | PhysicalKind::MuleKick => x == PhysicalX6 { leg: x.leg, ..none } && kick_leg(board, a, t, x.leg).is_some(),
        PhysicalKind::PunchLeft | PhysicalKind::PunchRight | PhysicalKind::PunchBoth => {
            x == PhysicalX6 { extend: x.extend, ..none } && (0..2).all(|k| x.extend[k] == 0 || punches(d.kind, k) && may_extend(board, a, k))
        }
        PhysicalKind::MeleeLeft | PhysicalKind::MeleeRight => {
            x == PhysicalX6 { active: true, ..none } && d.kind.weapon().is_some_and(|k| vibroblade(a.melee_weapon[k]).is_some())
        }
        _ => false,
    };
    if ok { Ok(()) } else { Err("physical attack names a choice the unit does not have") }
}

// ---- resolution -----------------------------------------------------------------------------

struct Hit {
    /// Where the damage landed, after any transfer from a lost location.
    loc: usize,
    rear: bool,
    /// It cost armour and nothing else.
    only_armor: bool,
    damaged: bool,
    /// A shield took the hit.
    guarded: bool,
    /// The building around the target took it (Core p.136).
    building: bool,
}

fn facing(loc: usize, rear: bool) -> usize {
    if rear && matches!(loc, LOC_CT | LOC_LT | LOC_RT) { loc + 7 } else { loc }
}

pub(crate) fn standing_loc(m: &Mech, mut loc: usize) -> usize {
    if loc==crate::big_meks::CL {return if m.x6().center_leg[1]==0 {LOC_CT} else {loc};}
    while m.internal[loc] == 0 {
        match inward_location(loc) {
            Some(l) => loc = l,
            None => break,
        }
    }
    loc
}

#[allow(clippy::too_many_arguments)]
fn land(board: &Board, mechs: &mut [Mech], victim: usize, loc: usize, rear: bool, points: u32, tac: bool, rng: &mut Rng) -> Hit {
    let m = &mut mechs[victim];
    let at = standing_loc(m, loc);
    let guarded = guard(m, at, rear).is_some();
    let face = facing(at, rear);
    let state = |m: &Mech| if at==crate::big_meks::CL {
        ((m.x6().center_leg[0],0),(m.x6().center_leg[1],0))
    } else {((m.armor[face], m.x6().armor_half >> face & 1), (m.internal[at], m.x6().structure_half >> at & 1))};
    let before = state(m);
    external_hit(board, m, loc, rear, points, PHYSICAL, tac, false, false, rng);
    let after = state(m);
    Hit { loc: at, rear, damaged: before != after, only_armor: before.0 != after.0 && before.1 == after.1, guarded, building: false }
}

/// Core p.196: spikes take 4 points off a physical attack, down to 1, before water and armour count.
fn blunt(t: &Mech, loc: usize, points: u32) -> u32 {
    if points > 0 && spiked(t, standing_loc(t, loc)) { points.saturating_sub(4).max(1) } else { points }
}

/// A leg in partial cover, where `contact_damage` lets the hit do nothing.
fn covered(t: &Mech, loc: usize, cover: i32, table: PhysTable) -> bool {
    cover > 0 && table != PhysTable::Kick && t.is_leg(loc)
}

/// Core p.196: 2 points back to the limbs that struck a spiked location, shared among them (reading E7-R3: the
/// attacker's own spikes do not help; a claw is a physical weapon and takes none).
fn prick(board: &Board, a: &mut Mech, limbs: &[usize], rng: &mut Rng) {
    for &loc in limbs {
        external_hit(board, a, loc, false, 2 / limbs.len() as u32, PHYSICAL, false, false, false, rng);
    }
}

/// One hit of a kick, punch, club or weapon. Core p.196: the 2 points for a spiked location come "in addition", so they do not
/// ask what water or ferro-lamellor armour leaves of the hit; a leg in partial cover is not struck at all.
#[allow(clippy::too_many_arguments)]
fn strike(board: &Board, mechs: &mut [Mech], d: &PhysicalDeclaration, t: &Mech, arc: Arc, table: PhysTable, cover: i32, points: u32,
    limbs: &[usize], ledger: &mut crate::bldfire6::Ledger, rng: &mut Rng) -> Hit {
    let live = &mechs[d.target_idx];
    let (loc, rear, tac) = crate::quad6::physical_location(board, live, table, arc, rng);
    if crate::bldhit6::strikes_building(board, t, table, loc) {
        ledger.add(d.attacker_idx, t.pos, points);
        return Hit { loc, rear, damaged: false, only_armor: false, guarded: false, building: true };
    }
    crate::industrial::physical_hit(&mut mechs[d.target_idx]);
    let live = &mechs[d.target_idx];
    let struck = points > 0 && !covered(t, loc, cover, table);
    let at = standing_loc(live, loc);
    let points = contact_damage(board, live, loc, blunt(t, at, points), cover, table == PhysTable::Kick);
    if struck && spiked(t, at) {
        prick(board, &mut mechs[d.attacker_idx], limbs, rng);
    }
    let hit = land(board, mechs, d.target_idx, loc, rear, points, tac, rng);
    mechs[d.attacker_idx].total_damage_dealt += points;
    hit
}

/// Core p.201: ablative armour cancels the check.
fn lance_bites(t: &Mech) -> bool {
    crate::armour6::kind(t) != ARMOR_KIND_ABA
}

/// Core p.194: a lance's armour-piercing check: one point of internal structure and a critical check.
fn pierce(board: &Board, m: &mut Mech, hit: &Hit, tn: u8, rng: &mut Rng) {
    if hit.loc==crate::big_meks::CL {
        if m.alive && m.x6().center_leg[1]!=0 && rng.roll_2d6()>=tn {
            m.damage_taken_this_phase=m.damage_taken_this_phase.saturating_add(1);
            m.x6_mut().center_leg[1]-=1;
            crate::big_meks::center_check(m,0,rng);
        }
        return;
    }
    if !m.alive || m.internal[hit.loc] == 0 || rng.roll_2d6() < tn {
        return;
    }
    if !crate::struct6::counts_pips(m) {
        m.damage_taken_this_phase = m.damage_taken_this_phase.saturating_add(1);
    }
    // Core p.205: composite structure loses two pips, reinforced structure half of one. The last pip of a composite location
    // shares the point with bare composite structure behind it: `strike` returns 1 more, and the next location takes that.
    let (mut loc, mut points) = (hit.loc, 1);
    while points > 0 && m.alive && m.internal[loc] > 0 {
        let pips = crate::struct6::strike(m, loc, points, hit.rear);
        let left = u32::from(m.internal[loc]);
        if pips < left {
            m.internal[loc] -= pips as u8;
            roll_critical_check(board, m, loc, false, rng);
            return;
        }
        loss_check(board, m, loc, false, rng);
        destroy_location(m, loc);
        points = pips - left;
        loc = standing_loc(m, loc);
    }
}

/// Core p.195: the blade extended by a punch that hit: a critical check where it struck, then 1D6, 1 destroys the blade.
/// MegaMek's order: after the punch's own damage. Reading E7-R8: a location the punch destroyed takes the check too.
fn extend_blade(board: &Board, mechs: &mut [Mech], d: &PhysicalDeclaration, arm: usize, hit: &Hit, rng: &mut Rng) {
    let t = &mut mechs[d.target_idx];
    if t.internal[hit.loc] > 0 {
        roll_critical_check(board, t, hit.loc, false, rng);
    } else {
        late_check(board, t, hit.loc, rng);
    }
    if rng.d6() == 1 {
        let a = &mut mechs[d.attacker_idx];
        let loc = ARM[arm];
        let slot = CritSlot::Melee(arm as u8);
        if let Some(k) = (0..usize::from(a.crit_counts[loc])).find(|&k| a.crits[loc][k] == slot && !a.crit_hit[loc][k]) {
            a.crit_hit[loc][k] = true;
        }
        a.melee_weapon[arm] = MeleeWeapon::None;
    }
}

/// Resolves a kick, punch or swing of a pair this module is concerned with; false leaves it to `physical_inner`.
/// `a` and `t` are the units at the start of the phase, `rolls` the dice rolled in advance.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve(board: &Board, mechs: &mut [Mech], a: &Mech, t: &Mech, d: &PhysicalDeclaration, arc: Arc, rolls: Option<[i32; 2]>,
    checks: &mut [PhysicalChecks], ledger: &mut crate::bldfire6::Ledger, rng: &mut Rng) -> bool {
    let punch = punches(d.kind, 0) || punches(d.kind, 1);
    let tool = d.kind.weapon().is_some_and(|arm| a.melee_weapon[arm].is_industrial());
    if !(kicks(d.kind) || punch || d.kind.weapon().is_some())
        || !tool && !concerned(board, a, t) && *d.x6() == PhysicalX6::NONE && !crate::bldhit6::half_hidden(board, t) {
        return false;
    }
    let roll = |i: usize, rng: &mut Rng| rolls.map_or_else(|| i32::from(rng.roll_2d6()), |v| v[i]);
    if kicks(d.kind) {
        let Some(leg) = kick_leg(board, a, t, d.x6().leg) else { return true };
        let Some(tn) = kick_to_hit_with_leg(board, a, t, leg).filter(|_| crate::quad6::kick_kind(a, t) == d.kind) else { return true };
        if roll(0, rng) < tn {
            checks[d.attacker_idx].add(0);
            return true;
        }
        let table = physical_table(board, a, t, d.kind);
        let cover = contact_modifier(board, a, t, Contact::Kick).unwrap_or(0);
        let hit = strike(board, mechs, d, t, arc, table, cover, kick_points(a, t, leg), &[crate::quad6::kicking_loc(a, t, leg)], ledger, rng);
        if !hit.building {
            checks[d.target_idx].add(0);
        }
    } else if let Some(place) = d.kind.weapon() {
        let Some(tn) = declared_to_hit(board, a, t, d) else { return true };
        let w = a.melee_weapon[place];
        if d.x6().active {
            let m = &mut mechs[d.attacker_idx];
            m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(vibro_heat(w));
        }
        let attack = roll(0, rng);
        if attack == 2 && matches!(w, MeleeWeapon::Flail | MeleeWeapon::WreckingBall) {
            let own = PhysicalDeclaration { target_idx: d.attacker_idx, ..*d };
            let points = swing_points(a, d, place).div_ceil(2);
            strike(board, mechs, &own, a, Arc::Front, PhysTable::Full, 0, points, &[], ledger, rng);
            checks[d.attacker_idx].add(0);
            return true;
        }
        if attack < tn { return true; }
        let table = swing_table(board, a, t, d);
        let cover = contact_modifier_on(board, a, t, Contact::Weapon, d.table).unwrap_or(0);
        let hit = strike(board, mechs, d, t, arc, table, cover, swing_points(a, d, place), &[], ledger, rng);
        if w == MeleeWeapon::ChainWhip && !hit.building && hit.damaged && !hit.guarded && t.is_leg(hit.loc)
            && mechs[d.target_idx].structure_at(hit.loc) > 0
            && i32::from(rng.roll_2d6()) >= tn - 2 * i32::from(a.tsm_active()) {
            checks[d.target_idx].add(3);
        }
        if d.kind == PhysicalKind::Club && !hit.building {
            checks[d.target_idx].add(0);
        }
        if w == MeleeWeapon::TreeClub {
            mechs[d.attacker_idx].melee_weapon[place] = MeleeWeapon::None;
        }
        if w == MeleeWeapon::Lance && hit.only_armor && lance_bites(t) && !hit.guarded {
            pierce(board, &mut mechs[d.target_idx], &hit, 9, rng);
        }
    } else {
        for arm in (0..2).filter(|&arm| punches(d.kind, arm)) {
            let Some(tn) = punch_to_hit_with_twist(board, a, t, arm, d.physical_twist) else { continue };
            if roll(arm, rng) < tn {
                continue;
            }
            let table = physical_table(board, a, t, d.kind);
            let cover = contact_modifier(board, a, t, Contact::Punch).unwrap_or(0);
            let limb = [ARM[arm]];
            let limbs = if a.claw[arm] { &[][..] } else { &limb[..] };
            let hit = strike(board, mechs, d, t, arc, table, cover, u32::from(a.punch_damage(arm)), limbs, ledger, rng);
            if !hit.building && hit.loc!=crate::big_meks::CL && d.x6().extend[arm] & (1 << hit.loc) != 0 && may_extend(board, a, arm) {
                extend_blade(board, mechs, d, arm, &hit, rng);
            }
        }
    }
    true
}

/// Core pp.83, 196; stock MegaMek: a push touches a location of the Punch Location Table; spikes there cost each arm 1.
pub(crate) fn push(board: &Board, mechs: &mut [Mech], t: &Mech, d: &PhysicalDeclaration, arc: Arc, rng: &mut Rng) {
    if t.x6().spikes == 0 {
        return;
    }
    let (loc, _, _) = crate::quad6::physical_location(board, &mechs[d.target_idx], PhysTable::Punch, arc, rng);
    if spiked(t, standing_loc(&mechs[d.target_idx], loc)) {
        prick(board, &mut mechs[d.attacker_idx], &ARM, rng);
    }
}

/// Damage groups of a charge or death from above (Core p.87); submerged locations take half (p.77).
#[allow(clippy::too_many_arguments)]
fn groups(board: &Board, mechs: &mut [Mech], victim: usize, phase: &Mech, points: u32, arc: Arc, table: PhysTable, charging: bool,
    mut cover_ledger: Option<(usize, &mut crate::bldfire6::Ledger)>, rng: &mut Rng, mut after: impl FnMut(&mut [Mech], &Hit, usize, bool, &mut Rng)) {
    let mut left = points;
    let mut n = 0;
    // As `combat::cd_groups`: leg hits on a quad in Depth 1 from above do nothing (reading Q-R7).
    let cover = table == PhysTable::Punch && crate::quad6::water_cover(board, &mechs[victim]);
    while left > 0 && mechs[victim].alive {
        let mut group = left.min(5);
        left -= group;
        let mut at = crate::quad6::physical_location(board, &mechs[victim], table, arc, rng);
        let raised = usize::from(mechs[victim].x6().shield_raised);
        if charging && raised != 0 && shield(&mechs[victim], raised - 1) {
            at = (ARM[raised - 1], false, false);
        }
        let (loc, rear, tac) = at;
        // A DFA ignores terrain modifiers, but its rolled leg hits still strike
        // a Level 1 building (pp.80, 136, 239). Charges bypass cover entirely.
        if let Some((attacker, ledger)) = &mut cover_ledger {
            if crate::bldhit6::strikes_building(board, phase, table, loc) {
                ledger.add(*attacker, phase.pos, group);
                n += 1;
                continue;
            }
        }
        if cover && mechs[victim].is_leg(loc) {
            n += 1;
            continue;
        }
        // Core pp.77, 86-89, 196. Use the living location, but the phase's
        // protection. A spent cluster keeps protecting and cannot break twice.
        let at = standing_loc(&mechs[victim], loc);
        let spikes = spiked(phase, at);
        group = blunt(phase, at, group);
        if is_location_submerged(board, &mechs[victim], at) {
            group /= 2;
        }
        let hit = land(board, mechs, victim, loc, rear, group, tac, rng);
        // A target pricks even through zero damage. The charger's own
        // cluster risks breaking only on actual loss, including half marks.
        after(mechs, &hit, n, spikes && (!charging || hit.damaged), rng);
        n += 1;
    }
}

/// Core pp.78, 194: the damage of a charge that hit with a declared weapon; the charger's own groups first, as MegaMek.
#[allow(clippy::too_many_arguments)]
pub(crate) fn charge(board: &Board, mechs: &mut [Mech], a: &Mech, t: &Mech, d: &PhysicalDeclaration, arc: Arc, dealt: u32,
    rng: &mut Rng) -> bool {
    let weapon = a.x6().charge_weapon;
    let checks = if weapon == CHARGE_LANCE { lances(a) } else { 0 };
    let plain = a.x6().spikes | t.x6().spikes == 0 && a.x6().shield_size == [0; 2] && t.x6().shield_size == [0; 2];
    if checks == 0 && plain {
        return false;
    }
    let (charger, target) = (d.attacker_idx, d.target_idx);
    let dealt = dealt + if weapon == CHARGE_SPIKES { 2 * torso_spikes(a) as u32 } else { 0 };
    let own = crate::mek_c::charge_taken(a, t);
    groups(board, mechs, charger, a, own, Arc::Front, PhysTable::Full, true, None, rng, |mechs, hit, _, spikes, rng| {
        if spikes && weapon == CHARGE_SPIKES && spiked(&mechs[charger], hit.loc) && rng.d6() == 1 {
            break_spikes(&mut mechs[charger], hit.loc);
        }
    });
    groups(board, mechs, target, t, dealt, arc, physical_table(board,a,t,PhysicalKind::Charge), false, None, rng, |mechs, hit, n, spikes, rng| {
        if spikes {
            prick(board, &mut mechs[charger], &[LOC_CT], rng);
        }
        for _ in 0..checks {
            if n == 0 && !hit.guarded && lance_bites(&mechs[target]) && mechs[target].armor[facing(hit.loc, hit.rear)] > 0 {
                pierce(board, &mut mechs[target], hit, 5, rng);
            }
        }
    });
    mechs[charger].total_damage_dealt += dealt;
    true
}

/// Core pp.80, 196: a death from above on a spiked target; false leaves the damage to the caller.
#[allow(clippy::too_many_arguments)]
pub(crate) fn death_from_above(board: &Board, mechs: &mut [Mech], t: &Mech, d: &PhysicalDeclaration, arc: Arc, table: PhysTable, dealt: u32,
    ledger: &mut crate::bldfire6::Ledger, rng: &mut Rng) -> bool {
    if !crate::bldhit6::half_hidden(board, t) && t.x6().spikes == 0 && t.x6().shield_size == [0; 2] {
        return false;
    }
    let attacker = d.attacker_idx;
    groups(board, mechs, d.target_idx, t, dealt, arc, table, false, Some((attacker, ledger)), rng, |mechs, _, _, spikes, rng| {
        if spikes {
            prick(board, &mut mechs[attacker], &[LOC_LL, LOC_RL], rng);
        }
    });
    true
}

/// Core p.196: a cluster of spikes used in a charge breaks.
fn break_spikes(m: &mut Mech, loc: usize) {
    m.x6_mut().spikes &= !(1 << loc);
    if let Some(k) = (0..usize::from(m.crit_counts[loc])).find(|&k| m.crits[loc][k] == CritSlot::Spikes(loc as u8) && !m.crit_hit[loc][k]) {
        m.crit_hit[loc][k] = true;
    }
}

/// Effects of a critical hit on this module's slots; true if the slot is one of them. Core p.196: actuator hits wear the
/// shield on their arm too.
pub fn crit(m: &mut Mech, loc: usize, slot: CritSlot) -> bool {
    if let Some(arm) = (0..2).find(|&k| ARM[k] == loc && m.x6().shield_size[k] != 0) {
        match slot {
            CritSlot::Shield(_) => wear(m, arm, 1, 5),
            CritSlot::Shoulder => wear(m, arm, 2, 2),
            CritSlot::UpperArm | CritSlot::LowerArm | CritSlot::Hand => wear(m, arm, 1, 1),
            _ => {}
        }
    }
    match slot {
        CritSlot::Shield(_) => {}
        CritSlot::Claw(arm) => m.claw[usize::from(arm)] = false,
        CritSlot::Talon(leg) => m.x6_mut().talon[usize::from(leg & 1)] &= !(1 << (leg >> 1)),
        CritSlot::Spikes(loc) => m.x6_mut().spikes &= !(1 << loc),
        _ => return false,
    }
    true
}

// ---- menu -----------------------------------------------------------------------------------

/// Core p.78: the weapon a charge uses is named when it is declared: the entry just added again, once per weapon.
pub fn charge_entries(m: &Mech, out: &mut Vec<MoveCandidate>) {
    let entry = out[out.len() - 1];
    for (charge_weapon, n) in [(CHARGE_LANCE, lances(m)), (CHARGE_SPIKES, torso_spikes(m))] {
        if n > 0 {
            out.push(MoveCandidate { x6: MoveX6 { charge_weapon, ..*entry.x6() }, ..entry });
        }
    }
}

/// Every kick, punch and swing of `a` at `t`, with the choices each one offers. A punch with a blade is listed plain and,
/// where extending pays, with the locations it should be extended at (reading E7-R1).
pub fn options(board: &Board, a: &Mech, t: &Mech, i: usize, ti: usize) -> Vec<PhysicalDeclaration> {
    let entry = |kind: PhysicalKind, physical_twist: i8| {
        PhysicalDeclaration { attacker_idx: i, target_idx: ti, kind, physical_twist, table: PhysTable::Full, x6: PhysicalX6::NONE }
    };
    let mut out = Vec::new();
    let legs = [0, 1].map(|leg| kick_to_hit_with_leg(board, a, t, leg).is_some());
    let kick = entry(crate::quad6::kick_kind(a, t), a.torso_twist);
    // Spikes on the target hurt the leg that kicks, so which leg it is matters then too.
    if legs == [true; 2] && (kick_points(a, t, 0) != kick_points(a, t, 1) || t.x6().spikes != 0) {
        out.extend([1, 2].map(|leg| PhysicalDeclaration { x6: PhysicalX6 { leg, ..PhysicalX6::NONE }, ..kick }));
    } else if legs != [false; 2] {
        out.push(kick);
    }
    let twists = if a.twisted_in_weapon_phase || a.arms_reversed { vec![a.torso_twist] } else { a.physical_twists().to_vec() };
    for tw in twists {
        if a.is_tripod() && tw!=a.torso_twist {
            let mut turned=*a;
            turned.torso_twist=tw;
            if crate::combat::kick_to_hit(board,&turned,t).is_some() {
                out.push(entry(PhysicalKind::Kick,tw));
            }
        }
        for (arm, kind) in [PhysicalKind::MeleeLeft, PhysicalKind::MeleeRight].into_iter().enumerate() {
            for table in [PhysTable::Full, PhysTable::Punch, PhysTable::Kick] {
                let d = PhysicalDeclaration { table, ..entry(kind, tw) };
                if declared_to_hit(board, a, t, &d).is_some() {
                    out.push(d);
                    if vibroblade(a.melee_weapon[arm]).is_some() {
                        out.push(PhysicalDeclaration { x6: PhysicalX6 { active: true, ..PhysicalX6::NONE }, ..d });
                    }
                }
            }
        }
        if crate::phase_history::found_club_tn(board, a, t, tw).is_some() {
            out.push(entry(PhysicalKind::Club, tw));
        }
        let arms = [0, 1].map(|arm| punch_to_hit_with_twist(board, a, t, arm, tw).is_some());
        for kind in [PhysicalKind::PunchBoth, PhysicalKind::PunchLeft, PhysicalKind::PunchRight] {
            if (0..2).any(|k| punches(kind, k) && !arms[k]) {
                continue;
            }
            out.push(entry(kind, tw));
            let extend = [0, 1].map(|k| if punches(kind, k) { blade_mask(board, a, t, k) } else { 0 });
            if extend != [0; 2] {
                out.push(PhysicalDeclaration { x6: PhysicalX6 { extend, ..PhysicalX6::NONE }, ..entry(kind, tw) });
            }
        }
    }
    out
}

// ---- calculator: damage points, no dice; the weights are untuned -------------------------------

/// What forcing a standing target to roll is worth, as `bot::best_physical`.
const ROLL: f32 = 2.5;
/// Critical hits of one check: one on 8-9, two on 10-11, three on 12.
const CRITS: f32 = 22.0 / 36.0;
const SPIKES_WORTH: f32 = 4.0;

/// Visits every result of a location table: location, rear, chance, through-armour result.
pub fn each_location(t: &Mech, table: PhysTable, arc: Arc, mut f: impl FnMut(usize, bool, f32, bool)) {
    let arc = if table == PhysTable::FullRear { Arc::Rear } else { arc };
    let rear = arc == Arc::Rear;
    let mut f=|loc,rear,p:f32,tac| {
        if t.is_tripod() && t.is_leg(loc) {
            for die in 1..=6 {f(crate::big_meks::leg(arc,die),rear,p/6.0,tac);}
        } else { f(loc,rear,p,tac); }
    };
    if matches!(table, PhysTable::Full | PhysTable::FullRear) {
        let row: [usize; 11] = match arc {
            Arc::Front | Arc::Rear => [LOC_CT, LOC_RA, LOC_RA, LOC_RL, LOC_RT, LOC_CT, LOC_LT, LOC_LL, LOC_LA, LOC_LA, LOC_HD],
            Arc::Left => [LOC_LT, LOC_LL, LOC_LA, LOC_LA, LOC_LL, LOC_LT, LOC_CT, LOC_RT, LOC_RA, LOC_RL, LOC_HD],
            Arc::Right => [LOC_RT, LOC_RL, LOC_RA, LOC_RA, LOC_RL, LOC_RT, LOC_CT, LOC_LT, LOC_LA, LOC_LL, LOC_HD],
        };
        let total = if crate::combat::reroll_head(t, LOC_HD) { 35.0 } else { 36.0 };
        for (k, loc) in row.into_iter().enumerate() {
            if crate::combat::reroll_head(t, loc) { continue; }
            f(loc, rear, (6 - k.abs_diff(5)) as f32 / total, k == 0);
        }
        return;
    }
    let row: [usize; 6] = if t.is_quad() {
        crate::quad6::contact_row(table == PhysTable::Punch, arc)
    } else { match (table, arc) {
        (PhysTable::Punch, Arc::Left) => [LOC_LT, LOC_LT, LOC_CT, LOC_LA, LOC_LA, LOC_HD],
        (PhysTable::Punch, Arc::Right) => [LOC_RT, LOC_RT, LOC_CT, LOC_RA, LOC_RA, LOC_HD],
        (PhysTable::Punch, _) => [LOC_RA, LOC_RT, LOC_CT, LOC_LT, LOC_LA, LOC_HD],
        (_, Arc::Left) => [LOC_LL; 6],
        (_, Arc::Right) => [LOC_RL; 6],
        _ => [LOC_RL, LOC_RL, LOC_RL, LOC_LL, LOC_LL, LOC_LL],
    } };
    let total = if table == PhysTable::Punch && crate::combat::reroll_head(t, LOC_HD) { 5.0 } else { 6.0 };
    for loc in row {
        if crate::combat::reroll_head(t, loc) { continue; }
        f(loc, rear, 1.0 / total, false);
    }
}

/// Mean worth of one critical hit in `loc`.
fn crit_worth(t: &Mech, loc: usize) -> f32 {
    if loc==crate::big_meks::CL {
        let cl=t.x6().center_leg;
        let open=cl[6]&!cl[3];
        return 2.0 + 2.0*f32::from(open&1)/open.count_ones().max(1) as f32;
    }
    let (mut sum, mut n) = (0.0f32, 0.0f32);
    for k in 0..usize::from(t.crit_counts[loc]) {
        if t.crit_hit[loc][k] || t.crits[loc][k] == CritSlot::Empty {
            continue;
        }
        n += 1.0;
        sum += match t.crits[loc][k] {
            CritSlot::Cockpit => 30.0,
            CritSlot::Engine | CritSlot::Gyro => 10.0,
            CritSlot::Ammo(b) => {
                let b = t.ammo[usize::from(b)];
                if b.destroyed { 0.0 } else { (u32::from(b.shots) * b.wtype.ammo_explosion_dmg_per_shot()).min(20) as f32 }
            }
            CritSlot::Weapon(w) => {
                let w = t.weapons[usize::from(w)];
                if w.destroyed { 0.0 } else { w.wtype.expected_damage_on_hit() }
            }
            CritSlot::Sensors | CritSlot::Hip | CritSlot::Shoulder => 4.0,
            _ => 2.0,
        };
    }
    if n == 0.0 { 0.0 } else { sum / n }
}

pub(crate) fn loss_worth(t: &Mech, loc: usize) -> f32 {
    match loc {
        LOC_HD if t.torso_cockpit() => 5.0,
        LOC_HD | LOC_CT => 30.0,
        LOC_LT | LOC_RT if t.engine_hits + t.slot_width(t.engine_type.side_torso_engine_hits()) >= t.engine_limit() => 30.0,
        LOC_LT | LOC_RT => 12.0,
        LOC_LL | LOC_RL | crate::big_meks::CL => 10.0,
        _ => 5.0,
    }
}

/// What a physical hit of `points` does to the armour facing it: (pips lost, points that go inside).
fn through_armor(t: &Mech, loc: usize, rear: bool, points: u32) -> (u32, u32) {
    use crate::armour6::{absorb, kind};
    let face = facing(loc, rear);
    let half = loc!=crate::big_meks::CL && t.x6().armor_half >> face & 1 != 0;
    let armor=if loc==crate::big_meks::CL {t.leg_armor(loc)} else {t.armor[face]};
    let (lost, inside, _) = absorb(kind(t), PHYSICAL, u32::from(armor), half, points);
    (lost, inside)
}

/// Points that a physical hit costs a location: its pips of armour, halves of a hardened one too, and what goes inside in
/// pips of structure.
fn points_lost(t: &Mech, loc: usize, rear: bool, points: u32) -> f32 {
    use crate::armour6::{absorb, kind};
    let face = facing(loc, rear);
    let half = loc!=crate::big_meks::CL && t.x6().armor_half >> face & 1 != 0;
    let armor=if loc==crate::big_meks::CL {t.leg_armor(loc)} else {t.armor[face]};
    let (lost, inside, left) = absorb(kind(t), PHYSICAL, u32::from(armor), half, points);
    let halves = 0.5 * (f32::from(u8::from(left)) - f32::from(u8::from(half)));
    lost as f32 + halves + inside as f32 * f32::from(t.structure_at(loc)) / crate::struct6::structure_points(t, loc).max(0.5)
}

/// Worth of `points` on `loc`, special armour and structure counted.
fn hit_worth(t: &Mech, loc: usize, rear: bool, points: u32, tac: bool) -> f32 {
    let loc = standing_loc(t, loc);
    let (_, inside) = through_armor(t, loc, rear, points);
    let holds = crate::struct6::structure_points(t, loc).max(0.5);
    let mut v = points_lost(t, loc, rear, points);
    if inside > 0 {
        v += CRITS * crit_worth(t, loc);
    }
    if inside as f32 >= holds {
        v += loss_worth(t, loc);
    }
    if tac && points > 0 {
        v += CRITS * crit_worth(t, loc);
    }
    v
}

/// Expected worth of one hit of `points` on `table`, with `more` added per location (given the points that arrive).
#[allow(clippy::too_many_arguments)]
fn table_worth(board: &Board, t: &Mech, arc: Arc, table: PhysTable, cover: i32, points: u32, pricked: bool,
    more: impl Fn(usize, bool, u32) -> f32) -> f32 {
    let mut v = 0.0;
    each_location(t, table, arc, |loc, rear, p, tac| {
        if crate::bldhit6::strikes_building(board, t, table, loc) {
            v += p * crate::bldhit6::raze_worth(board, t, points);
            return;
        }
        let struck = contact_damage(board, t, loc, blunt(t, loc, points), cover, table == PhysTable::Kick);
        let block = guard(t, standing_loc(t, loc), rear).map(|k| u32::from(t.x6().shield_da[k]));
        let n = struck.saturating_sub(block.unwrap_or(0));
        let heavy = if n >= 20 && !t.prone { ROLL } else { 0.0 };
        let back = if pricked && points > 0 && !covered(t, loc, cover, table) && spiked(t, standing_loc(t, loc)) { 2.0 } else { 0.0 };
        v += p * (hit_worth(t, loc, rear, n, tac) + more(loc, rear, n) + heavy - back);
    });
    v
}

/// Worth of a lance's armour-piercing check that succeeds on `loc`.
fn pierce_worth(t: &Mech, loc: usize) -> f32 {
    1.0 + CRITS * crit_worth(t, standing_loc(t, loc))
}

fn blade_worth(a: &Mech, t: &Mech, arm: usize, loc: usize) -> f32 {
    CRITS * crit_worth(t, loc) - f32::from(a.melee_damage(arm)) / 6.0
}

/// Locations where extending the blade beats the 1 in 6 chance of losing it.
pub fn blade_mask(board: &Board, a: &Mech, t: &Mech, arm: usize) -> u8 {
    if !may_extend(board, a, arm) {
        return 0;
    }
    let mut mask = 0;
    each_location(t, physical_table(board, a, t, PhysicalKind::PunchBoth), combat_arc(board, a, t), |loc, _, _, _| {
        let loc = standing_loc(t, loc);
        if loc!=crate::big_meks::CL && blade_worth(a, t, arm, loc) > 0.0 {
            mask |= 1u8 << loc;
        }
    });
    mask
}

/// Chance that a hit reaches the target and not the building around it.
fn exposed(board: &Board, t: &Mech, table: PhysTable, arc: Arc) -> f32 {
    if !crate::bldhit6::half_hidden(board, t) {
        return 1.0;
    }
    let mut v = 0.0;
    each_location(t, table, arc, |loc, _, p, _| v += if crate::bldhit6::strikes_building(board, t, table, loc) { 0.0 } else { p });
    v
}

/// Expected worth of the declaration in the damage points of `bot::best_physical`; 0 for one that cannot be made.
pub fn value(board: &Board, a: &Mech, t: &Mech, d: &PhysicalDeclaration) -> f32 {
    let arc = combat_arc(board, a, t);
    let topple = if t.prone { 0.0 } else { ROLL };
    if kicks(d.kind) {
        let mut turned=*a;
        if a.is_tripod() && !a.twisted_in_weapon_phase {turned.torso_twist=d.physical_twist;}
        let a=&turned;
        let Some(leg) = kick_leg(board, a, t, d.x6().leg) else { return 0.0 };
        let p = prob_2d6(kick_to_hit_with_leg(board, a, t, leg).unwrap_or(13));
        let table = physical_table(board, a, t, d.kind);
        let cover = contact_modifier(board, a, t, Contact::Kick).unwrap_or(0);
        let slide = if board.switches.on(AVALANCHE) { crate::terrain6::kick_gain(board, a, t, p) } else { 0.0 };
        return p * (table_worth(board, t, arc, table, cover, kick_points(a, t, leg), true, |_, _, _| 0.0) + topple * exposed(board, t, table, arc))
            - (1.0 - p) * crate::armour6::fall(a, f32::from(a.fall_damage())) * 0.35 + slide;
    }
    if let Some(place) = d.kind.weapon() {
        let Some(tn) = declared_to_hit(board, a, t, d) else { return 0.0 };
        let w = a.melee_weapon[place];
        let cover = contact_modifier_on(board, a, t, Contact::Weapon, d.table).unwrap_or(0);
        let more = |loc: usize, rear: bool, n: u32| {
            let (lost, inside) = through_armor(t, standing_loc(t, loc), rear, n);
            let checked = w == MeleeWeapon::Lance && lost > 0 && inside == 0 && lance_bites(t) && !stops_piercing(t, loc, rear);
            if checked { prob_2d6(9) * pierce_worth(t, loc) } else { 0.0 }
        };
        let table = swing_table(board, a, t, d);
        let hit = table_worth(board, t, arc, table, cover, swing_points(a, d, place), false, more);
        let heat = if d.x6().active { heat_cost(board, a, vibro_heat(w)) } else { 0.0 };
        if matches!(w, MeleeWeapon::WreckingBall | MeleeWeapon::Flail) {
            let self_hit = swing_points(a, d, place).div_ceil(2) as f32;
            return prob_2d6(tn.max(3)) * hit - (self_hit + ROLL) / 36.0;
        }
        return prob_2d6(tn) * (hit + if d.kind == PhysicalKind::Club { topple * exposed(board, t, table, arc) } else { 0.0 }) - heat;
    }
    let mut v = 0.0;
    for arm in 0..2 {
        if !punches(d.kind, arm) {
            continue;
        }
        let p = prob_2d6(punch_to_hit_with_twist(board, a, t, arm, d.physical_twist).unwrap_or(13));
        let table = physical_table(board, a, t, d.kind);
        let cover = contact_modifier(board, a, t, Contact::Punch).unwrap_or(0);
        let more = |loc: usize, _: bool, _: u32| {
            let at = standing_loc(t, loc);
            if at!=crate::big_meks::CL && d.x6().extend[arm] & (1 << at) != 0 { blade_worth(a, t, arm, at) } else { 0.0 }
        };
        v += p * table_worth(board, t, arc, table, cover, u32::from(a.punch_damage(arm)), !a.claw[arm], more);
    }
    v
}

/// What `extra` points of heat cost the unit this turn: slower and less accurate next turn, shutdown, ammunition.
pub(crate) fn heat_cost(board: &Board, m: &Mech, extra: u8) -> f32 {
    let base = i32::from(m.heat) + i32::from(m.movement_heat) + i32::from(m.x6().bin_heat) + i32::from(m.weapon_heat_this_turn) + i32::from(crate::fire_smoke::outside_due(board, m))
        + i32::from(m.engine_heat()) + if m.stealth_active { 10 } else { 0 } + i32::from(crate::stealth6::heat(m)) - i32::from(m.base_cooling())
        - i32::from(crate::terrain6::snow_cooling(board, m));
    let cost = |heat: i32| {
        // Myomer wants its 9 points of heat.
        let slow = (heat.max(0) - if m.has_tsm { 9 } else { 4 }).max(0) as f32 * 0.6;
        let shutdown = if heat >= 30 { 1.0 } else if heat >= 14 { 1.0 - prob_2d6(4 + 2 * ((heat - 14) / 4)) } else { 0.0 };
        let blast = if heat >= 19 && m.has_live_ammo() { 1.0 - prob_2d6(4 + 2 * ((heat - 19) / 4).min(2)) } else { 0.0 };
        slow + 15.0 * shutdown + 25.0 * blast
    };
    cost(base + i32::from(extra)) - cost(base)
}

fn targets(mechs: &[Mech], a: &Mech) -> Vec<usize> {
    (0..mechs.len()).filter(|&t| {
        let m = &mechs[t];
        m.alive && m.team != a.team && !crate::charge_dfa::airborne(m) && m.pos.distance(a.pos) == 1
    }).collect()
}

/// This module chooses for the unit: a pair of `concerned`, or a target half hidden in a Level 1 building.
pub fn concerns(board: &Board, mechs: &[Mech], i: usize) -> bool {
    targets(mechs, &mechs[i]).into_iter().any(|t| concerned(board, &mechs[i], &mechs[t]) || crate::bldhit6::half_hidden(board, &mechs[t]))
}

/// The physical chooser of every bot for a unit this module concerns.
pub(crate) fn choose(board: &Board, mechs: &[Mech], i: usize, prefix: Option<&crate::phase_history::PhysicalPrefix>) -> (PhysicalDeclaration, f32) {
    let a = &mechs[i];
    let hold = PhysicalDeclaration {
        attacker_idx: i, target_idx: i, kind: PhysicalKind::None, physical_twist: a.torso_twist, table: PhysTable::Full, x6: PhysicalX6::NONE,
    };
    let mut best = (hold, 0.0f32);
    for t in targets(mechs, a) {
        for d in options(board, a, &mechs[t], i, t) {
            let v = value(board, a, &mechs[t], &d);
            if v > best.1 {
                best = (d, v);
            }
        }
        let charged = crate::charge_dfa::targeted(mechs, t);
        if charged || !crate::move_rules::on(crate::move_rules::PUSHES) {
            continue;
        }
        let push = match prefix {
            None => crate::displace::push_to_hit(board, a, &mechs[t]),
            Some(p) => crate::phase_history::push_to_hit_after(board, mechs, p, i, t),
        };
        if let Some(tn) = push {
            let v = prob_2d6(tn) * crate::displace::push_value(board, mechs, i, t);
            if v > best.1 {
                best = (PhysicalDeclaration { target_idx: t, kind: PhysicalKind::Push, ..hold }, v);
            }
        }
    }
    best
}

/// Worth of the best attack of `a` on `t`, if this module concerns the pair.
fn best_value(board: &Board, a: &Mech, t: &Mech) -> Option<f32> {
    if !concerned(board, a, t) && !crate::bldhit6::half_hidden(board, t) {
        return None;
    }
    Some(options(board, a, t, 0, 1).iter().map(|d| value(board, a, t, d)).fold(0.0, f32::max))
}

/// The move search's forecast of its own attack: raises `best` and returns true, or leaves the pair to the caller.
pub fn outgoing(board: &Board, a: &Mech, t: &Mech, best: &mut f32) -> bool {
    let Some(v) = best_value(board, a, t) else { return false };
    *best = best.max(v);
    true
}

/// The same for an enemy's attack: `kick` is the caller's forecast of a plain kick.
pub fn threat(board: &Board, a: &Mech, t: &Mech, kick: Option<f32>) -> Option<f32> {
    match best_value(board, a, t) {
        Some(v) if v > 0.0 => Some(v),
        Some(_) => None,
        None => kick,
    }
}

/// `equipment_rules::best_physical` for a unit that carries this module's items.
pub fn finder_value(board: &Board, mechs: &[Mech], m: &Mech) -> Option<f32> {
    if !carrier(m) {
        return None;
    }
    Some(targets(mechs, m).into_iter().filter_map(|t| best_value(board, m, &mechs[t])).fold(0.0, f32::max))
}

/// Expected points that the 5-point groups of a charge or death from above cost `m`, and the groups that strike spikes:
/// `groups` without dice, armour as it stands. `charging`: a charger's raised shield takes them all.
fn groups_worth(board: &Board, m: &Mech, points: u32, arc: Arc, table: PhysTable, charging: bool) -> (f32, f32) {
    let raised = usize::from(m.x6().shield_raised);
    let cover = table == PhysTable::Punch && (crate::quad6::water_cover(board, m) || crate::bldhit6::half_hidden(board, m));
    let (mut loss, mut struck) = (0.0, 0.0);
    for n in 0..points.div_ceil(5) {
        let mut group = |loc: usize, rear: bool, p: f32| {
            if cover && m.is_leg(loc) {
                return;
            }
            let at = standing_loc(m, loc);
            let mut left = blunt(m, loc, (points - 5 * n).min(5));
            if is_location_submerged(board, m, at) {
                left /= 2;
            }
            if spiked(m, at) && (!charging || left > 0 && !crate::armour6::nullified(m, at, rear, left, PHYSICAL)) {
                struck += p;
            }
            if let Some(k) = guard(m, at, rear).filter(|&k| n < u32::from(m.x6().shield_dc[k])) {
                left = left.saturating_sub(m.x6().shield_da[k].into());
            }
            loss += p * points_lost(m, at, rear, left);
        };
        if charging && raised != 0 && shield(m, raised - 1) {
            group(ARM[raised - 1], false, 1.0);
        } else {
            each_location(m, table, arc, |loc, rear, p, _| group(loc, rear, p));
        }
    }
    (loss, struck)
}

/// A charge or death from above of `a`, from where it stands, that does `points` to `t`: expected points with the lance's
/// check, and the groups that strike spikes.
fn blow(board: &Board, a: &Mech, t: &Mech, points: u32, charge: bool, weapon: u8) -> (f32, f32) {
    let arc = combat_arc(board, a, t);
    let table = if charge { physical_table(board,a,t,PhysicalKind::Charge) } else if t.prone { PhysTable::FullRear } else { PhysTable::Punch };
    let points = points + if weapon == CHARGE_SPIKES { 2 * torso_spikes(a) as u32 } else { 0 };
    let (mut dealt, struck) = groups_worth(board, t, points, arc, table, false);
    if weapon == CHARGE_LANCE && lance_bites(t) {
        each_location(t, table, arc, |loc, rear, p, _| {
            let at = standing_loc(t, loc);
            let first = blunt(t, loc, points.min(5)) / if is_location_submerged(board, t, at) { 2 } else { 1 };
            if guard(t, at, rear).is_none() && through_armor(t, at, rear, first).0 < u32::from(t.armor[facing(at, rear)]) {
                dealt += p * lances(a) as f32 * prob_2d6(5) * pierce_worth(t, loc);
            }
        });
    }
    (dealt, struck)
}

/// The groups of a charge or death from above meet spikes or a shield, or the charge has a weapon.
fn blow_concerned(a: &Mech, t: &Mech, weapon: u8) -> bool {
    weapon != 0 || a.x6().spikes | t.x6().spikes != 0 || a.x6().shield_size != [0; 2] || t.x6().shield_size != [0; 2]
}

/// The forecast of a charge or death from above that hits, where this module's items have a part in it: the damage that
/// `charge` and `death_from_above` do, in the pips and structure it costs.
pub fn forecast(board: &Board, a: &Mech, t: &Mech, cand: &MoveCandidate, f: &mut crate::charge_dfa::Forecast) {
    let weapon = cand.x6().charge_weapon;
    if !blow_concerned(a, t, weapon) && !(f.kind == crate::charge_dfa::DFA && t.is_quad() && crate::bldhit6::half_hidden(board, t)) {
        return;
    }
    let mut from = *a;
    from.pos = cand.dest;
    let charge = f.kind == crate::charge_dfa::CHARGE;
    let points = if charge { crate::mek_c::charge_dealt(a, cand.hexes_moved) } else { dfa_damage(a) };
    let (dealt, struck) = blow(board, &from, t, points, charge, weapon);
    f.dealt = dealt;
    if charge {
        let (own, used) = groups_worth(board, &from, crate::mek_c::charge_taken(a, t), Arc::Front, PhysTable::Full, true);
        f.taken_hit = own + if weapon == CHARGE_SPIKES { used * SPIKES_WORTH / 6.0 } else { 0.0 };
    }
    f.taken_hit += 2.0 * struck;
}

/// Expected points of the charge or death from above that `a`, which has yet to move, could make at `t`, with the weapon
/// that does most; `None`: nothing here has a part in it.
pub fn danger(board: &Board, a: &Mech, t: &Mech, points: u32, charge: bool) -> Option<f32> {
    [(0, true), (CHARGE_LANCE, charge && lances(a) > 0), (CHARGE_SPIKES, charge && torso_spikes(a) > 0)].into_iter()
        .filter(|&(w, has)| has && blow_concerned(a, t, w))
        .map(|(w, _)| blow(board, a, t, points, charge, w).0)
        .reduce(f32::max)
}

/// What raising shield `k` (1 left, 2 right) saves unit `i` in the phase, less what the attacks it bars were worth.
pub fn raise_ev(step: Step, board: &Board, mechs: &[Mech], i: usize, k: u8) -> f32 {
    if k == 0 || step == Step::Movement {
        return if k == 0 { 0.0 } else { -1.0 };
    }
    let me = mechs[i];
    let mut then = mechs.to_vec();
    then[i].x6_mut().shield_raised = k;
    let up = then[i];
    let arm = usize::from(k) - 1;
    let da = f32::from(me.x6().shield_da[arm]);
    let foes: Vec<usize> = (0..mechs.len()).filter(|&e| {
        let m = &mechs[e];
        m.alive && m.team != me.team && !m.shutdown && !m.pilot_unconscious
    }).collect();
    // Chance that a hit from `e` is one the shield takes only when raised.
    let share = |e: &Mech| {
        let mut s = 0.0;
        each_location(&me, PhysTable::Full, combat_arc(board, e, &me), |loc, rear, p, _| {
            let loc = standing_loc(&me, loc);
            if guard(&up, loc, rear).is_some() && guard(&me, loc, rear).is_none() {
                s += p;
            }
        });
        s
    };
    let (mut saved, mut lost) = (0.0f32, 0.0f32);
    if step == Step::Ranged {
        let mut hits = 0.0f32;
        // An AMS behind the raised shield is silent (p.195): the largest salvo it would have thinned.
        let silent = crate::special6::ams_ready(&me) && ams_barred(&up) && !ams_barred(&me);
        let mut screen = 0.0f32;
        for &e in &foes {
            let enemy = &mechs[e];
            let (_, mask, _, twist) = crate::bot::best_salvo_vs_target_full(board, mechs, e, None, i, None, 13, None);
            let part = share(enemy);
            for w in 0..usize::from(enemy.num_weapons) {
                if mask & (1 << w) == 0 {
                    continue;
                }
                let Some((tn, _)) = crate::combat::direct_in(board, mechs, enemy, &me, w, twist, false) else { continue };
                let kind = enemy.weapons[w].wtype;
                let spec = kind.spec();
                let range = enemy.pos.distance(me.pos);
                let on_hit = kind.expected_damage_on_hit_with_mod(range, i32::from(spec.cluster_mod));
                if silent && spec.class == crate::mech::WeaponClass::Missile {
                    let thinned = kind.expected_damage_on_hit_with_mod(range, i32::from(spec.cluster_mod) - 4);
                    screen = screen.max(prob_2d6(tn) * (on_hit - thinned));
                }
                let group = if spec.cluster_rack > 0 { f32::from(spec.cluster_group.max(1)) } else { 1.0 };
                let each = group * f32::from(kind.damage_at_range(range).max(1));
                let groups = prob_2d6(tn) * part * on_hit / each;
                hits += groups;
                saved += groups * da.min(each);
            }
        }
        // The capacity ends the protection.
        saved *= (f32::from(me.x6().shield_dc[arm]) / hits.max(1.0)).min(1.0);
        let volley = |m: &Mech| foes.iter().map(|&e| {
            crate::bot::best_salvo_vs_target_full(board, mechs, i, Some(m), e, None, 13, None).0
        }).fold(0.0, f32::max);
        if me.charge.is_none() {
            lost = volley(&me) - volley(&up);
        }
        lost += screen;
    } else {
        for t in targets(mechs, &me) {
            let e = &mechs[t];
            if e.prone || e.shutdown || e.pilot_unconscious {
                continue;
            }
            let worst = |m: &Mech| options(board, e, m, t, i).iter().map(|d| value(board, e, m, d)).fold(0.0, f32::max);
            saved += (worst(&me) - worst(&up)).max(0.0);
        }
        for a in mechs {
            let Some(o) = crate::charge_dfa::pending(a).filter(|o| !o.forced_miss && o.target_idx == i && !crate::charge_dfa::target_left(o, &me)) else { continue };
            let points = if o.dfa { dfa_damage(a) } else { crate::mek_c::charge_dealt(a, a.hexes_moved) };
            saved += 0.6 * share(a) * points.div_ceil(5) as f32 * da.min(5.0);
        }
        match crate::charge_dfa::pending(&me) {
            // Neither a DFA nor an automatic miss deals charge damage to the shield.
            Some(o) if o.dfa || o.forced_miss => {}
            // The charger's own damage lands on the shield.
            Some(o) => saved += 0.6 * crate::mek_c::charge_taken(&me, &mechs[o.target_idx]).div_ceil(5) as f32 * da.min(5.0),
            None => lost = crate::bot::best_physical(board, mechs, i).1 - crate::bot::best_physical(board, &then, i).1,
        }
    }
    // Half a point for the wear.
    saved - lost - 0.5
}
