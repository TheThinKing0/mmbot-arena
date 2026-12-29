//! Core p.95: a roll of 2 keeps one through-armor check and moves the hit to a fresh location roll.
use crate::los::Arc;
use crate::mech::{Mech, LOC_CT, LOC_HD, LOC_LT, LOC_RT};

/// Adjust the damage distribution of a full-table hit. `on` already excludes locations that strike cover.
/// Return the joint probability of a hit and a through-armor check at each location.
pub(crate) fn redistribute(on: &mut [f32; 8], target: &Mech, arc: Arc) -> [f32; 8] {
    let torso = match arc { Arc::Left => LOC_LT, Arc::Right => LOC_RT, _ => LOC_CT };
    let headless = crate::combat::reroll_head(target, LOC_HD);
    let head = if headless { std::mem::take(&mut on[LOC_HD]) } else { 0.0 };
    let eligible: f32 = on.iter().sum();
    // The first roll excludes a destroyed head. The second excludes cover as well.
    let first_two = 1.0 / (36.0 * (1.0 - head));
    let tac = on.map(|p| p * first_two / eligible);
    for (p, q) in on.iter_mut().zip(tac) {
        *p = *p / (1.0 - head) + q;
    }
    on[torso] -= first_two;
    tac
}
