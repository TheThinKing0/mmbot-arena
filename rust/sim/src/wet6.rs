//! Attacks under water (Core pp.62, 67, 70, 127): the Kick Location Table of a quad and its shares. The rules are main's
//! (`combat::strikes_wet_legs`, `los::leaves_the_water`, Core patches 0273 and 0274).
use crate::combat::{reroll_head, roll_on_with_cover};
use crate::hex::Board;
use crate::los::Arc;
use crate::mech::*;
use crate::rng::Rng;

/// As `combat::strikes_wet_legs`, with the weapon before the target.
pub fn strikes_legs(board: &Board, a: &Mech, w: usize, t: &Mech) -> bool {
    crate::combat::strikes_wet_legs(board, a, t, w)
}

/// `combat::roll_aimed_location` for any target: a quad has four legs and its own Kick Location Table.
pub fn aimed_location(board: &Board, t: &Mech, arc: Arc, aim: usize, partial_cover: bool, legs_only: bool, rng: &mut Rng) -> (usize, bool, bool) {
    // Core pp.70, 90. An absent head sends the hit to the ordinary
    // table. There is no second attempt to aim.
    if rng.d6() >= 4 && !reroll_head(t, aim) {
        return (crate::big_meks::reroll(t,arc,aim,rng), arc == Arc::Rear, false);
    }
    if legs_only {
        return (crate::quad6::kick_location(t, arc, rng), arc == Arc::Rear, false);
    }
    loop {
        let hit = roll_on_with_cover(board, t, arc, partial_cover && !t.is_leg(aim), rng);
        if !(partial_cover && t.is_leg(hit.0)) || t.is_leg(aim) {
            return hit;
        }
    }
}

/// Chance of each location on the Kick Location Table (`quad6::kick_location`).
pub fn kick_shares(t: &Mech, arc: Arc) -> [f32; 8] {
    let pair = match (t.is_quad(), arc) {
        (false, Arc::Left) => [LOC_LL, LOC_LL],
        (false, Arc::Right) => [LOC_RL, LOC_RL],
        (false, _) | (true, Arc::Rear) => [LOC_LL, LOC_RL],
        (true, Arc::Front) => [LOC_LA, LOC_RA],
        (true, Arc::Left) => [LOC_LA, LOC_LL],
        (true, Arc::Right) => [LOC_RA, LOC_RL],
    };
    let mut s = [0.0; 8];
    pair.into_iter().for_each(|l| s[l] += 0.5);
    s
}
