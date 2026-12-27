// One stream per decision, computed before dispatching any candidate. Take only
// projected fields. In particular no host order, player IDs, hidden ammunition
// links, simulation RNG, round counter, previous choices or wall clock.
use super::PublicState;
use bot_sim::{keyed_dice::mix, phase_history::Prefix};
use std::hash::{DefaultHasher, Hash, Hasher};

pub fn refresh(seed: u64, state: &PublicState, prefix: &Prefix) -> u64 {
    let mut h = DefaultHasher::new();
    let board = &state.board;
    (board.width, board.height, &board.hexes).hash(&mut h);
    // The movement input has already canonicalized unplayed slots. In fire
    // the order is empty and Prefix contains only the observer's commitments
    // and public actions, including the count of turns already taken.
    (&state.order, state.focus[prefix.observer() as usize]).hash(&mut h);
    format!("{prefix:?}").hash(&mut h);
    for m in &state.mechs {
        (
            m.team,
            m.ally,
            m.pos,
            m.facing,
            m.alive,
            m.prone,
            m.shutdown,
            m.heat,
            m.pilot_hits,
            m.pilot_unconscious,
            m.gunnery,
            m.piloting,
        )
            .hash(&mut h);
        (
            m.armor,
            m.internal,
            m.crit_hit,
            m.active_jump_jets,
            m.active_heat_sinks,
            m.moved_this_turn,
            m.move_mode as u8,
            m.hexes_moved,
            m.movement_heat,
            m.run_only,
        )
            .hash(&mut h);
        format!("{:?}{:?}{:?}{:?}", m.mwin, m.charge, m.boosters, m.weather).hash(&mut h);
        for w in &m.weapons[..m.num_weapons as usize] {
            (w.loc, w.rear_mounted, w.destroyed, w.ac_damaged).hash(&mut h);
        }
    }
    mix(seed, h.finish())
}
