//! Actuator enhancement systems, armoured slots, HarJel (Core pp.127, 206-208).
use crate::hex::Board;
use crate::mech::*;
use crate::rng::Rng;

const ARMS: u8 = 1 << LOC_LA | 1 << LOC_RA;
const LEGS: u8 = 1 << LOC_LL | 1 << LOC_RL;

// ---- Actuator enhancement (AES), Core p.206 ----------------------------------------------------------------------
// `x6().aes` keeps the bit of a limb while its system works.

#[inline]
fn aes(m: &Mech, limbs: u8) -> bool {
    m.x6().aes & limbs == limbs
        && (0..8).all(|l| limbs >> l & 1 == 0 || m.internal[l] > 0 && !m.hull_breached(l) && !m.leg_flooded(l))
}

/// Physical attacks with the arm at `loc`.
#[inline]
pub fn arm_mod(m: &Mech, loc: usize) -> i32 {
    -i32::from(m.x6().aes != 0 && matches!(loc, LOC_LA | LOC_RA) && !m.is_quad() && aes(m, 1 << loc))
}

/// Attacks that need both arms: clubs, pushes.
#[inline]
pub fn both_arms_mod(m: &Mech) -> i32 {
    -i32::from(m.x6().aes != 0 && aes(m, ARMS))
}

/// Ranged attacks; a weapon split between an arm and a torso gains nothing.
#[inline]
pub fn fire_mod(m: &Mech, w: &MountedWeapon) -> i32 {
    if w.loc2.is_some() { 0 } else { arm_mod(m, usize::from(w.loc)) }
}

/// Kicks and charges.
#[inline]
pub fn legs_mod(m: &Mech) -> i32 {
    -i32::from(m.x6().aes != 0 && aes(m, if m.is_quad() { ARMS | LEGS } else { LEGS }))
}

#[inline]
pub fn psr_mod(m: &Mech) -> i32 {
    2 * legs_mod(m)
}

pub fn aes_lost(m: &mut Mech, loc: usize) {
    m.x6_mut().aes &= !(1 << loc);
}

// ---- Armoured slots, Core p.207 ----------------------------------------------------------------------------------
// `x6().slot_armored` keeps the bit of a slot until its armour is gone.

/// A critical hit from a critical hit check strikes the slot: true if its armour takes it. Hits that a component deals to
/// itself do not ask.
#[inline]
pub fn absorbs(m: &mut Mech, loc: usize, slot: usize) -> bool {
    let bit = 1u16 << slot;
    if m.x6().slot_armored[loc] & bit == 0 {
        return false;
    }
    m.x6_mut().slot_armored[loc] &= !bit;
    true
}

/// A result of 12 on a limb: true if an armoured shoulder or hip takes it instead.
#[inline]
pub fn joint_holds(m: &mut Mech, loc: usize) -> bool {
    matches!(loc, LOC_LA | LOC_RA | LOC_LL | LOC_RL) && matches!(m.crits[loc][0], CritSlot::Shoulder | CritSlot::Hip)
        && !m.crit_hit[loc][0] && absorbs(m, loc, 0)
}

// ---- HarJel, Core p.208 ------------------------------------------------------------------------------------------
// `x6().harjel` is 0 once the slot is lost.

#[inline]
fn harjel(m: &Mech, loc: usize) -> u8 {
    m.x6().harjel[loc]
}

/// The hull breach check of an armoured location that took damage under water (Core p.127: 2-4).
#[inline]
pub fn breaches(m: &Mech, loc: usize, rng: &mut Rng) -> bool {
    match harjel(m, loc) {
        1 => false,
        2 | 3 => rng.roll_2d6() <= 2,
        _ => rng.roll_2d6() <= 4,
    }
}

/// Marks a facing that lost `pips` this turn.
#[inline]
pub fn armor_hit(m: &mut Mech, face: usize, pips: u32) {
    let x = m.x6();
    if pips > 0 && x.harjel != [0; 8] && x.armor_hit_turn & 1 << face == 0 {
        m.x6_mut().armor_hit_turn |= 1 << face;
    }
}

/// A critical hit on the HarJel slot. HarJel: the location floods. HarJel II, III: one more critical hit check.
pub fn harjel_hit(board: &Board, m: &mut Mech, loc: usize, immediate: bool, rng: &mut Rng) {
    // Put back before the match: the change would else hold the unit through it.
    let kind = std::mem::take(&mut m.x6_mut().harjel[loc]);
    match kind {
        1 => crate::combat::breach(board, m, loc, immediate, rng),
        2 | 3 => crate::combat::roll_critical_check(board, m, loc, immediate, rng),
        _ => {}
    }
}

const REPAIR: [u8; 4] = [0, 0, 2, 4];

/// End Phase: HarJel II and III put back 2 or 4 points in each location whose armour was damaged this turn, split evenly
/// between damaged facings, a bare one included. E11-R2, as MegaMek: nothing for a location stripped of all its armour.
pub fn repair(mechs: &mut [Mech]) {
    for m in mechs.iter_mut().filter(|m| m.x6().harjel != [0; 8]) {
        let damaged = std::mem::take(&mut m.x6_mut().armor_hit_turn);
        for loc in 0..8 {
            let points = REPAIR[usize::from(harjel(m, loc))];
            let back = crate::struct6::facing(loc, true);
            if points == 0 || !m.alive || m.internal[loc] == 0 || m.hull_breached(loc) || m.leg_flooded(loc)
                || damaged & (1 << loc | 1 << back) == 0 || m.armor[loc] == 0 && m.armor[back] == 0
            {
                continue;
            }
            let missing = |face: usize| m.max_armor[face].saturating_sub(m.armor[face]);
            let (front, rear) = (missing(loc), if back == loc { 0 } else { missing(back) });
            let (mut f, mut r) = (front.min(points / 2), rear.min(points / 2));
            f += (front - f).min(points - f - r);
            r += (rear - r).min(points - f - r);
            m.armor[loc] += f;
            if back != loc {
                m.armor[back] += r;
            }
        }
    }
}

/// Bots: armour points that repairs give back over a few turns of fire at the unit.
pub fn regrowth(m: &Mech) -> f32 {
    const TURNS: f32 = 3.0;
    if m.x6().harjel == [0; 8] {
        return 0.0;
    }
    let per_turn: f32 = (0..8).filter(|&l| m.internal[l] > 0 && m.armor[l] > 0)
        .map(|l| f32::from(REPAIR[usize::from(harjel(m, l))]) * crate::armour6::SHARE[l] / 36.0).sum();
    TURNS * per_turn
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Core p.207: slot armour does not stop a hit that a component deals to the unit itself (J-E11m).
    #[test]
    fn slot_armour_ignores_self_damage() {
        let mut m = Mech::new_empty(0, 0, 255, "Test", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [9; 11],
            [true; 2], [true; 2]);
        m.push_crit(LOC_LL, CritSlot::Foot);
        m.x6_mut().slot_armored[LOC_LL] = 1;
        crate::combat::apply_random_crit_in_loc(&Board::new_flat(4, 4), &mut m, LOC_LL, true, &mut Rng::new(1));
        println!("{{\"id\": \"e11d-armoured-self-damage\", \"observed\": {{\"destroyed\": {}}}}}", m.leg_foot_hit[0]);
        assert!(m.leg_foot_hit[0]);
    }
}
