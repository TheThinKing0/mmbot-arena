//! Weapons whose critical slots lie in two locations (Core pp.60, 62, 67, 76, 96).
//!
//! The torso half keeps the weapon's place, so it has the torso's arc (Core p.60). Between the centre torso and a side
//! torso the arcs are the same. A critical hit on either half, or the loss of either location, takes the weapon: the
//! slots of both locations name it.

use crate::mech::{CritSlot, Mech, MountedWeapon, LOC_CT, LOC_LA, LOC_LT, LOC_RA, LOC_RT};

impl MountedWeapon {
    /// The arm the weapon counts as mounted in: its own, or that of a weapon split between an arm and a torso (Core
    /// p.76).
    pub const fn arm(&self) -> Option<usize> {
        match (self.loc as usize, self.loc2) {
            (l @ (LOC_LA | LOC_RA), _) => Some(l),
            (_, Some(l)) if matches!(l.get() as usize, LOC_LA | LOC_RA) => Some(l.get() as usize),
            _ => None,
        }
    }

    /// That arm, or else the weapon's location.
    pub const fn limb(&self) -> usize {
        match self.arm() {
            Some(arm) => arm,
            None => self.loc as usize,
        }
    }
}

/// Joins the halves of split weapons, which the slot reader has mounted as two weapons. Returns the places that fell out, in order.
pub(crate) fn join(m: &mut Mech) -> Vec<usize> {
    let mut gone = vec![];
    let mut a = 0;
    while a < m.num_weapons as usize {
        if let Some(b) = (a + 1..m.num_weapons as usize).find(|&b| halves(m, a, b)) {
            m.weapons[a].loc2 = std::num::NonZeroU8::new(m.weapons[b].loc);
            for s in m.crits.iter_mut().flatten() {
                if let CritSlot::Weapon(i) = s {
                    if *i as usize == b {
                        *i = a as u8;
                    } else if *i as usize > b {
                        *i -= 1;
                    }
                }
            }
            let last = m.num_weapons as usize - 1;
            m.weapons[b..=last].rotate_left(1);
            m.weapons[last].destroyed = true;
            m.num_weapons -= 1;
            gone.push(b);
        }
        a += 1;
    }
    gone
}

fn slots(m: &Mech, w: usize) -> usize {
    m.crits.iter().flatten().filter(|&&c| c == CritSlot::Weapon(w as u8)).count()
}

fn halves(m: &Mech, a: usize, b: usize) -> bool {
    let (x, y) = (m.weapons[a], m.weapons[b]);
    x.wtype == y.wtype
        && x.rear_mounted == y.rear_mounted
        && matches!(
            (x.loc as usize, y.loc as usize),
            (LOC_CT, LOC_LT | LOC_RT) | (LOC_LT, LOC_LA) | (LOC_RT, LOC_RA)
        )
        && slots(m, a) + slots(m, b) == m.slot_width(x.wtype.spec().crit_slots) as usize
}
