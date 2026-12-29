//! Quad 'Mechs (Core pp.238-239). The front legs use the arm locations; `MechX6::front_leg` holds their damage.
use crate::combat::{
    contact_modifier, kick_to_hit, kick_to_hit_with_leg, roll_kick_location,
    roll_on, roll_punch_location, Contact, PhysTable, PhysicalKind, WeaponDeclaration,
    ARMS_REVERSED,
};
use crate::hex::{Board, Coord};
use crate::los::{firing_arc, relative_arc, Arc};
use crate::mech::{
    CritSlot, Mech, MountedWeapon, LOC_CT, LOC_HD, LOC_LA, LOC_LL, LOC_LT, LOC_RA, LOC_RL, LOC_RT, MOUNT_QUAD_TURRET,
};
use crate::movement::RunPath;
use crate::rng::Rng;
use crate::x6::DeclarationX6;

/// Front right, front left, rear right, rear left: the order in which the first hip hit is the ignored one.
pub const LEGS: [usize; 4] = [LOC_RA, LOC_LA, LOC_RL, LOC_LL];
const BIPED_LEGS: [usize; 2] = [LOC_LL, LOC_RL];

pub fn legs(m: &Mech) -> &'static [usize] {
    if m.is_tripod() { &[LOC_LL, LOC_RL, crate::big_meks::CL] } else if m.is_quad() { &LEGS } else { &BIPED_LEGS }
}

const fn side(loc: usize) -> usize {
    (loc == LOC_RA || loc == LOC_RL) as usize
}

/// Actuator damage of one leg.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Leg {
    pub hip: bool,
    /// Upper and lower leg.
    pub actuators: u8,
    pub foot: bool,
}

pub fn leg(m: &Mech, loc: usize) -> Leg {
    if loc==crate::big_meks::CL { return m.center_damage(); }
    let k = side(loc);
    if matches!(loc, LOC_LA | LOC_RA) {
        let f = m.x6().front_leg[k];
        Leg { hip: f.hip != 0, actuators: f.actuators, foot: f.foot != 0 }
    } else {
        Leg { hip: m.leg_hip_hit[k], actuators: m.leg_upper_lower_hits[k], foot: m.leg_foot_hit[k] }
    }
}

pub(crate) fn hit_front_leg(m: &mut Mech, loc: usize, slot: CritSlot) {
    let mut x = m.x6_mut();
    let f = &mut x.front_leg[side(loc)];
    match slot {
        CritSlot::Hip => f.hip = 1,
        CritSlot::UpperLeg | CritSlot::LowerLeg => f.actuators = f.actuators.saturating_add(1),
        CritSlot::Foot => f.foot = 1,
        _ => unreachable!("not a leg actuator"),
    }
}

pub(crate) fn front_leg_flooded(m: &Mech, loc: usize) -> bool {
    m.is_quad() && matches!(loc, LOC_LA | LOC_RA) && m.x6().front_leg[side(loc)].flooded != 0
}

pub(crate) fn set_flooded(m: &mut Mech, loc: usize) {
    if loc==crate::big_meks::CL { m.x6_mut().center_leg[4]=1; return; }
    if matches!(loc, LOC_LA | LOC_RA) {
        m.x6_mut().front_leg[side(loc)].flooded = 1;
    } else {
        m.leg_breached[side(loc)] = true;
    }
}

pub fn legs_lost(m: &Mech) -> usize {
    legs(m).iter().filter(|&&l| m.leg_unusable(l)).count()
}

/// Usable legs, each with its damage, in the order of `LEGS`.
fn usable(m: &Mech) -> impl Iterator<Item = (usize, Leg)> + '_ {
    LEGS.into_iter().filter(move |&l| !m.leg_unusable(l)).map(move |l| (l, leg(m, l)))
}

/// Hips hit in usable legs.
pub fn hips(m: &Mech) -> usize {
    usable(m).filter(|(_, l)| l.hip).count()
}

/// The hip hit without effect: the first in the order of `LEGS` (Core p.238). Reading Q-R6: also after the loss of a leg or
/// two. With three lost the quad is a biped with one leg, and the last hip counts.
fn spared_hip(m: &Mech) -> Option<usize> {
    if legs_lost(m) >= 3 { None } else { usable(m).find(|(_, l)| l.hip).map(|(loc, _)| loc) }
}

/// Hip hits with the effects of a biped's; two lost legs count as one (Core p.238).
pub fn hip_effects(m: &Mech) -> usize {
    hips(m) - usize::from(spared_hip(m).is_some()) + usize::from(legs_lost(m) == 2)
}

/// Core pp.47, 238.
pub(crate) fn level_restricted(m: &Mech) -> bool {
    legs_lost(m) >= 3 || hip_effects(m) > 0
}

/// Core pp.90, 99, 238.
pub(crate) fn walk_mp(m: &Mech) -> u8 {
    let lost = legs_lost(m);
    if lost == 4 {
        return 0;
    }
    let mut mp = if lost == 3 {
        1
    } else {
        let actuators: i32 = usable(m).map(|(_, l)| i32::from(l.actuators) + i32::from(l.foot)).sum();
        i32::from(m.base_walk) - i32::from(lost > 0) - hip_effects(m) as i32 - actuators
    };
    mp = mp.max(1) - i32::from(m.heat_mp_penalty()) - crate::mek_c::walk_loss(m);
    if m.tsm_active() {
        mp += 2;
    }
    mp.max(0) as u8
}

/// Legs' part of every piloting roll's modifier (Core pp.110, 238, 239, erratum E32).
pub(crate) fn psr_mod(m: &Mech) -> i32 {
    let actuators: i32 = usable(m).map(|(_, l)| i32::from(l.actuators)).sum();
    let base = match legs_lost(m) {
        0 => -2,
        1 | 2 => 1,
        _ => 4,
    };
    base + hip_effects(m) as i32 + actuators
}

/// Core pp.45, 238.
pub(crate) fn running_checks(m: &Mech) -> u8 {
    (usize::from(legs_lost(m) >= 3) + hip_effects(m)) as u8
}

/// Core pp.50, 238: one per leg with damage.
pub(crate) fn landing_checks(m: &Mech) -> u8 {
    let ignored = spared_hip(m);
    let damaged = usable(m).filter(|&(loc, l)| l.hip && Some(loc) != ignored || l.actuators > 0 || l.foot).count();
    (usize::from(legs_lost(m) >= 2) + damaged) as u8
}

/// Q-R1, as MegaMek: with three legs lost it may not try to stand.
pub(crate) fn can_stand(m: &Mech) -> bool {
    legs_lost(m) < 3 && !m.has_destroyed_gyro()
}

/// A front leg must not have fired to kick, the other may (Core p.81): of the front-leg weapons in `mask` those of the leg
/// that gives up less, if both fire.
pub fn leg_to_spare(m: &Mech, mask: u32) -> u32 {
    let of = |leg: usize| (0..m.num_weapons as usize).filter(|&w| mask >> w & 1 != 0 && m.weapons[w].limb() == leg).fold(0u32, |a, w| a | 1 << w);
    let worth = |set: u32| -> f32 {
        (0..m.num_weapons as usize).filter(|&w| set >> w & 1 != 0).map(|w| m.weapons[w].wtype.expected_damage_on_hit()).sum()
    };
    let (left, right) = (of(LOC_LA), of(LOC_RA));
    if left == 0 || right == 0 { mask } else if worth(left) <= worth(right) { left } else { right }
}

/// Core p.238: no roll to stand with four legs.
pub fn stands_without_roll(m: &Mech) -> bool {
    m.is_quad() && legs_lost(m) == 0
}

/// A usable leg without armour: it floods wherever it is under water (Core p.127).
pub fn bare_leg(m: &Mech) -> bool {
    legs(m).iter().any(|&l| m.leg_armor(l) == 0 && !m.leg_unusable(l))
}

/// Piloting rolls the injuries of an attack phase force, for the legs; `None`: a leg was lost and the unit falls
/// (Core pp.110, 238). `landing`: a landed death from above, whose landing rolls count here, one per leg at most.
pub fn attack_checks(m: &Mech, before: &Mech, landing: bool) -> Option<usize> {
    if LEGS.iter().any(|&l| m.leg_unusable(l) && !before.leg_unusable(l)) {
        return None;
    }
    let ignored = spared_hip(m);
    let had_hip = usable(m).any(|(loc, _)| leg(before, loc).hip);
    let mut n = usize::from(landing && legs_lost(m) >= 2);
    for (loc, now) in usable(m) {
        let old = leg(before, loc);
        let new_hip = now.hip && !old.hip && (had_hip || Some(loc) != ignored);
        let damaged = now.hip && Some(loc) != ignored || now.actuators > 0 || now.foot;
        n += usize::from(new_hip || now.actuators > old.actuators || landing && damaged);
    }
    Some(n)
}

/// Core p.239, Quad 'Mech Punch Location Table: (location, rear).
pub fn punch_location(t: &Mech, arc: Arc, rng: &mut Rng) -> (usize, bool) {
    loop {
        let hit = if t.is_quad() {
            (contact_row(true, arc)[usize::from(rng.d6()) - 1], arc == Arc::Rear)
        } else {
            roll_punch_location(arc, rng)
        };
        if !crate::combat::reroll_head(t, hit.0) { return hit; }
    }
}

/// Core p.239, Quad 'Mech Kick Location Table.
pub fn kick_location(t: &Mech, arc: Arc, rng: &mut Rng) -> usize {
    if !t.is_quad() {
        return crate::big_meks::reroll(t,arc,roll_kick_location(arc,rng),rng);
    }
    let (low, high) = match arc {
        Arc::Front => (LOC_RA, LOC_LA),
        Arc::Rear => (LOC_RL, LOC_LL),
        Arc::Left => (LOC_LA, LOC_LL),
        Arc::Right => (LOC_RA, LOC_RL),
    };
    if rng.d6() <= 3 { low } else { high }
}

pub fn kick_with_facing(t: &Mech, arc: Arc, rng: &mut Rng) -> (usize, bool) {
    (kick_location(t, arc, rng), arc == Arc::Rear)
}

/// `roll_physical_location` on the tables of `t`'s kind.
pub fn physical_location(board: &Board, t: &Mech, table: PhysTable, arc: Arc, rng: &mut Rng) -> (usize, bool, bool) {
    match table {
        PhysTable::Kick => (kick_location(t, arc, rng), arc == Arc::Rear, false),
        PhysTable::Punch => {
            let (loc, rear) = punch_location(t, arc, rng);
            (loc, rear, false)
        }
        PhysTable::Full => roll_on(board, t, arc, rng),
        PhysTable::FullRear => roll_on(board, t, Arc::Rear, rng),
    }
}

/// Share of the Hit Location Table that strikes the legs of `t`.
pub fn leg_hit_frac(t: &Mech, arc: Arc) -> f32 {
    if !t.is_quad() {
        return crate::combat::leg_hit_frac(arc);
    }
    match arc {
        Arc::Front | Arc::Rear => 18.0 / 36.0,
        Arc::Left | Arc::Right => 19.0 / 36.0,
    }
}

/// Core p.238: a quad standing in Depth 1 has cover against physical attacks from above the water, the Punch
/// Location Table included. Not on a deck or a roof above that water.
pub fn water_cover(board: &Board, t: &Mech) -> bool {
    t.is_quad() && !t.prone && crate::bldsight6::water(board, t) == 1
}

/// Core p.238: prone with four legs and four hips it fires as if standing.
pub fn prone_free(m: &Mech) -> bool {
    m.is_quad() && legs_lost(m) == 0 && hips(m) == 0
}

/// A biped's prone fire (Core p.67): one arm props, and its weapons are silent.
pub fn props_on_arm(m: &Mech) -> bool {
    m.prone && !m.is_quad() && !m.tripod_props()
}

/// May a prone quad fire `w`? Reading Q-R5: propped on a leg, it fires no leg-mounted weapon, whichever leg props.
pub(crate) fn prone_may_fire(m: &Mech, w: &MountedWeapon) -> bool {
    prone_free(m) || legs_lost(m) < 3 && !m.is_leg(w.loc as usize) && !w.second_loc().is_some_and(|l| m.is_leg(l))
}

/// The location whose arc `w` has: a front leg has a leg's (Core p.60).
pub fn arc_location(m: &Mech, w: &MountedWeapon) -> usize {
    if m.is_leg(w.loc as usize) { LOC_LL } else { w.loc as usize }
}

/// Every value of `WeaponDeclaration::torso_twist` open to `m`.
pub fn twists(m: &Mech) -> &'static [i8] {
    if m.is_quad() {
        turret_postures(m)
    } else if m.prone {
        &[0]
    } else if m.is_tripod() {
        if m.can_reverse_arms() { &[0,-1,1,-2,2,3,ARMS_REVERSED] } else { &[0,-1,1,-2,2,3] }
    } else if m.can_reverse_arms() {
        &[0, -1, 1, ARMS_REVERSED]
    } else {
        &[0, -1, 1]
    }
}

/// The end that can kick `t`: front (true) or rear, a mule kick. A quad kicks nothing beside it (Core p.238).
fn kicking_end(a: &Mech, t: &Mech) -> Option<bool> {
    match relative_arc(a.pos, a.facing, t.pos) {
        Arc::Front => Some(true),
        Arc::Rear => Some(false),
        _ => None,
    }
}

const fn pair(front: bool) -> [usize; 2] {
    if front { [LOC_LA, LOC_RA] } else { [LOC_LL, LOC_RL] }
}

/// Target number of a quad's kick with leg `side` (0 left, 1 right) of the end that faces `t` (Core pp.81, 238). Only
/// that end's hips and actuators count (reading Q-R2); a mule kick needs both front legs.
pub(crate) fn quad_kick_to_hit(board: &Board, a: &Mech, t: &Mech, side: usize) -> Option<i32> {
    let front = kicking_end(a, t)?;
    let fired = if front { a.arm_fired_this_turn } else { a.leg_fired_this_turn };
    let legs = pair(front);
    if fired[side] || crate::melee6::barred(a, legs[side])
        || legs.iter().any(|&l| a.leg_unusable(l) || leg(a, l).hip)
        || !front && pair(true).iter().any(|&l| a.leg_unusable(l))
    {
        return None;
    }
    let (from, to) = (crate::bld6::floor(board, a), crate::bld6::floor(board, t));
    if to != from && (t.prone || to != from - 1) {
        return None;
    }
    let actuators: i32 = legs.iter().map(|&l| leg(a, l)).map(|l| 2 * i32::from(l.actuators) + i32::from(l.foot)).sum();
    let tn = i32::from(a.piloting) + a.sensor_physical_mod() + a.industrial_attack_mod() + i32::from(crate::mek_c::modular(a)) - 1
        + a.attacker_move_mod()
        + i32::from(a.spotting && !crate::attack_rules::on(crate::attack_rules::SPOTTING_FREE_PHYSICAL))
        + actuators
        + t.tmm() - if t.prone { 2 } else { 0 }
        + contact_modifier(board, a, t, Contact::Kick)?
        + crate::probe::target_cover(board, a, t)
        + crate::bldhit6::contact_mod(board, a, t, PhysTable::Kick)
        + crate::gear6::legs_mod(a);
    if tn > 12 && !crate::game_rules::physical_no_cap() { None } else { Some(tn) }
}

/// Damage of `a`'s kick at `t`, in the arc `t` is in (Core pp.81, 238).
pub fn kick_damage(a: &Mech, t: &Mech) -> u8 {
    if !a.is_quad() {
        return a.kick_damage();
    }
    let fired = if kicking_end(a, t) == Some(true) { a.arm_fired_this_turn } else { a.leg_fired_this_turn };
    kick_with(a, t, usize::from(fired[0]))
}

/// The same for a quad's leg on `side`. Core p.81: a mule kick needs both rear talons. Reading E7-R6: talons, then myomer.
pub fn kick_with(a: &Mech, t: &Mech, side: usize) -> u8 {
    let Some(front) = kicking_end(a, t) else { return 0 };
    let legs = pair(front).map(|l| leg(a, l));
    if legs.iter().any(|l| l.hip) {
        return 0;
    }
    let talons = if front { crate::melee6::talon(a, side + 2) } else { (0..2).all(|k| crate::melee6::talon(a, k)) };
    let base = if talons { (3 * (a.tonnage / 5)).div_ceil(2) } else { a.tonnage / 5 };
    let base = base.saturating_mul(if a.physical_tsm() { 2 } else { 1 });
    let halvings: u8 = legs.iter().map(|l| l.actuators).sum();
    (base >> halvings.min(7)).max(1)
}

/// The kind that declares `a`'s kick at `t`.
pub fn kick_kind(a: &Mech, t: &Mech) -> PhysicalKind {
    if a.is_quad() && kicking_end(a, t) == Some(false) { PhysicalKind::MuleKick } else { PhysicalKind::Kick }
}

/// Target number of a declared kick; `None` too if `kind` is not the kick of the arc `t` is in.
pub fn declared_kick(board: &Board, a: &Mech, t: &Mech, kind: PhysicalKind) -> Option<i32> {
    if kind == kick_kind(a, t) { kick_to_hit(board, a, t) } else { None }
}

/// The leg that kicks: the first that did not fire this turn.
pub fn kicking_leg(board: &Board, a: &Mech, t: &Mech) -> Option<usize> {
    let side = (0..2).find(|&k| kick_to_hit_with_leg(board, a, t, k).is_some())?;
    Some(pair(a.is_quad() && kicking_end(a, t) == Some(true))[side])
}

/// The location of the kicking leg on `side`.
pub(crate) fn kicking_loc(a: &Mech, t: &Mech, side: usize) -> usize {
    pair(a.is_quad() && kicking_end(a, t) == Some(true))[side]
}

/// The six results of `punch_location` or `kick_location` against a quad.
pub(crate) fn contact_row(punch: bool, arc: Arc) -> [usize; 6] {
    if punch {
        return match arc {
            Arc::Front => [LOC_RA, LOC_RT, LOC_CT, LOC_LT, LOC_LA, LOC_HD],
            Arc::Rear => [LOC_RL, LOC_RT, LOC_CT, LOC_LT, LOC_LL, LOC_HD],
            Arc::Left => [LOC_LT, LOC_LT, LOC_CT, LOC_LA, LOC_LL, LOC_HD],
            Arc::Right => [LOC_RT, LOC_RT, LOC_CT, LOC_RA, LOC_RL, LOC_HD],
        };
    }
    let (low, high) = match arc {
        Arc::Front => (LOC_RA, LOC_LA),
        Arc::Rear => (LOC_RL, LOC_LL),
        Arc::Left => (LOC_LA, LOC_LL),
        Arc::Right => (LOC_RA, LOC_RL),
    };
    [low, low, low, high, high, high]
}

/// A lateral shift: into a neighbouring hex that lies neither ahead nor behind, with the facing kept (Core p.238).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    /// Hexsides clockwise from the facing to the hex entered.
    side: u8,
    /// Backward movement: walking only.
    pub back: bool,
}

impl Shift {
    /// MP beyond the cost of the hex.
    pub const EXTRA: u8 = 1;

    pub(crate) fn extend(self, path: RunPath, mp: usize) -> RunPath {
        path.shift(mp, self.side > 3, self.back)
    }

    pub fn to(self, from: Coord, facing: u8) -> Coord {
        from.neighbor((facing + self.side) % 6)
    }
}

const SHIFTS: [Shift; 4] =
    [Shift { side: 5, back: false }, Shift { side: 1, back: false }, Shift { side: 4, back: true }, Shift { side: 2, back: true }];

/// Core p.238: lateral shifts need four legs.
pub fn can_shift(m: &Mech) -> bool {
    (m.is_quad() || m.is_tripod()) && legs_lost(m) == 0
}

/// The lateral shifts open to `m`: two forward, then two backward; none for a biped. A ground search asks once, before its loop,
/// and tries them after the steps ahead and behind that every 'Mech has.
pub fn shifts(m: &Mech) -> &'static [Shift] {
    if can_shift(m) { &SHIFTS } else { &[] }
}

/// The same, forward and backward apart.
pub(crate) fn shifts_apart(m: &Mech) -> (&'static [Shift], &'static [Shift]) {
    let all = shifts(m);
    all.split_at(all.len() / 2)
}

// ---- quad turret (Core pp.61, 64, 205) ----

/// A turret turned `f` hexsides clockwise from the unit's facing (1-5) is the twist argument `TURRET + f`.
pub const TURRET: i8 = 8;
static POSTURES: [i8; 6] = [0, TURRET + 1, TURRET + 2, TURRET + 3, TURRET + 4, TURRET + 5];

pub fn has_turret(m: &Mech) -> bool {
    m.is_quad() && !crate::mek_turrets::independent(m) && (0..m.num_weapons as usize).any(|w| m.mount(w).flags & MOUNT_QUAD_TURRET != 0)
}

/// Reading QT-R1: a prone quad may turn its turret; p.62 bars only torso twists.
fn turret_postures(m: &Mech) -> &'static [i8] {
    if !has_turret(m) {
        return &POSTURES[..1];
    }
    if m.x6().turret_locked != 0 {
        let f = m.x6().turret_facing as usize % 6;
        return &POSTURES[f..=f];
    }
    &POSTURES
}

/// The posture in which the turret stands now.
pub(crate) fn turret_posture(m: &Mech) -> &'static [i8] {
    let f = m.x6().turret_facing as usize % 6;
    &POSTURES[f..=f]
}

fn turret_facing(m: &Mech, posture: i8) -> u8 {
    if !has_turret(m) {
        0
    } else if m.x6().turret_locked != 0 {
        m.x6().turret_facing
    } else if (TURRET + 1..TURRET + 6).contains(&posture) {
        (posture - TURRET) as u8
    } else {
        0
    }
}

/// The facing whose arcs weapon `w` has.
pub(crate) fn weapon_facing(m: &Mech, w: usize, posture: i8) -> u8 {
    if m.mount(w).flags & MOUNT_QUAD_TURRET != 0 { (m.facing + turret_facing(m, posture)) % 6 } else { m.facing }
}

/// Is `to` in the forward arc for the choice of the primary target? The turret's arc counts as one (p.64).
pub fn in_forward_arc(m: &Mech, posture: i8, to: Coord) -> bool {
    let twist = if m.prone || m.is_quad() || posture == ARMS_REVERSED { 0 } else { posture };
    let turret = turret_facing(m, posture);
    firing_arc(m.pos, m.facing, twist, to) == Arc::Front
        || turret != 0 && relative_arc(m.pos, (m.facing + turret) % 6, to) == Arc::Front
        || crate::mek_turrets::independent(m) && crate::mek_turrets::in_arc(m, twist, m.x6().turret_facing, to)
}

pub(crate) fn turn_turret(m: &mut Mech, posture: i8) {
    if has_turret(m) {
        m.x6_mut().turret_facing = turret_facing(m, posture);
    }
}

/// Between the turns an unlocked turret turns forward; a unit that declares nothing leaves it there.
pub(crate) fn rest_turret(m: &mut Mech) {
    if m.x6().turret_facing != 0 && m.x6().turret_locked == 0 {
        m.x6_mut().turret_facing = 0;
    }
}

/// `WeaponDeclaration::torso_twist` and `x6` of a posture.
pub fn declared(posture: i8) -> (i8, DeclarationX6) {
    if posture > TURRET {
        (0, DeclarationX6 { turret: (posture - TURRET) as u8, ..DeclarationX6::NONE })
    } else {
        (posture, DeclarationX6::NONE)
    }
}

impl WeaponDeclaration {
    /// The twist argument of the to-hit functions: torso twist, `ARMS_REVERSED`, or a turned turret.
    pub fn posture(&self) -> i8 {
        match (self.x6().turret, self.torso_twist) {
            (0 | crate::mek_turrets::ORDER..=221, twist) => twist,
            (f, 0) => TURRET + f as i8,
            _ => i8::MAX,
        }
    }

    pub fn set_posture(&mut self, posture: i8) {
        let (twist, x6) = declared(posture);
        self.torso_twist = twist;
        if self.x6().turret >= crate::mek_turrets::ORDER && x6.turret == 0 { return; }
        if self.x6().turret != x6.turret {
            self.x6_mut().turret = x6.turret;
        }
    }
}
