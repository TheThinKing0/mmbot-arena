//! Active probes (Core pp.124, 196-197, 201). In play they do one thing: the attacker's probe takes the target number
//! modifiers of smoke in hexes within its range away. Line of sight stays as it is.

use crate::combat::is_under_enemy_ecm;
use crate::hex::{Board, Hex};
use crate::los::LosResult;
use crate::mech::{CritSlot, Mech, LOC_LL, LOC_RL};

/// Range of a Bloodhound, which only an Angel ECM suite jams (Core p.197).
pub const BLOODHOUND: u8 = 8;

/// Notes for every unit with a probe whether hostile ECM jams it where it stands. Called with `combat::refresh_pods`.
pub(crate) fn refresh(board: &Board, mechs: &mut [Mech]) {
    for i in 0..mechs.len() {
        if mechs[i].probe_range != 0 && mechs[i].probe_range != BLOODHOUND {
            mechs[i].probe_jammed = is_under_enemy_ecm(board, mechs, mechs[i].team, mechs[i].pos);
        }
    }
}

/// Range of the working probe of `m`, 0 without one.
pub fn range(m: &Mech) -> i32 {
    if m.probe_range == 0 || !m.has_bap || m.probe_jammed || m.shutdown {
        return 0;
    }
    let slot = if m.probe_in_suite { CritSlot::ECM } else { CritSlot::BAP };
    if [LOC_LL, LOC_RL].into_iter().any(|l| m.leg_flooded(l) && m.crits[l].contains(&slot)) {
        return 0;
    }
    i32::from(m.probe_range)
}

/// Low Visibility (Core p.121) for a ranged attack at `dist` hexes: +1, unless the sensor check of this turn or an active probe
/// in range ignores it.
#[inline]
pub(crate) fn low_visibility(a: &Mech, dist: i32) -> i32 {
    i32::from(a.obscured == 1 && dist > range(a))
}

/// The sensor check of the next Ranged Attack Phase (Core pp.113, 121): Piloting, +2 with one sensor hit; none without sensors,
/// shut down or unconscious.
pub(crate) fn sensor_checks(mechs: &mut [Mech], rng: &mut crate::rng::Rng) {
    for m in mechs.iter_mut().filter(|m| m.alive && m.obscured > 0) {
        m.obscured = if m.sensor_hits < 2 && !m.shutdown && !m.pilot_unconscious && rng.roll_2d6() >= m.piloting + 2 * m.sensor_hits { 2 } else { 1 };
    }
}

/// Smoke points in the hex of target `t`: foliage takes none of the hex's two points for a 'Mech that rises above it.
fn smoke_at(board: &Board, t: &Mech) -> i32 {
    let h = board.get(t.pos);
    if h.above_foliage(t.prone) { i32::from(h.haze) } else { smoke(h) }
}

/// The points that smoke adds to the woods of a hex.
pub(crate) fn smoke(h: Hex) -> i32 {
    i32::from(h.cover()) - i32::from(h.woods.min(2))
}

/// What the probe of `a` takes off the terrain modifier of a ranged attack from above water. The line of an indirect
/// attack is the spotter's: see `spotter_relief`.
pub(crate) fn relief(board: &Board, a: &Mech, t: &Mech, los: &LosResult, indirect: bool) -> i32 {
    let range = range(a);
    if range == 0 {
        return 0;
    }
    let hex = if a.pos.distance(t.pos) <= range && !crate::charge_dfa::airborne(t) { smoke_at(board, t) } else { 0 };
    if indirect {
        return hex;
    }
    let between = i32::from(los.intervening_light) + 2 * i32::from(los.intervening_heavy);
    let line = if between == 0 { 0 } else { crate::los::smoke_on_line(board, a, t, a.pos, range).min(between) };
    hex.min(i32::from(los.target_woods)) + line
}

/// The same for the line from the spotter `s` to the target `t` of an indirect attack by `a`: the probe and its range are
/// those of the attacker.
pub fn spotter_relief(board: &Board, a: &Mech, s: &Mech, t: &Mech) -> i32 {
    match range(a) {
        0 => 0,
        r => crate::los::smoke_on_line(board, s, t, a.pos, r),
    }
}

/// Terrain modifier of a physical attack: that of the target's hex.
pub(crate) fn target_cover(board: &Board, a: &Mech, t: &Mech) -> i32 {
    i32::from(board.get(t.pos).shelter(t.prone)) - 2 * i32::from(t.stuck) - if range(a) == 0 { 0 } else { smoke_at(board, t) }
}
