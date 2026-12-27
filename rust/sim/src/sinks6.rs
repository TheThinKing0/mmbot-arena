//! Heat sinks switched off (`SINKS_OFF`; Core p.103). Reading E6-R2: a choice of every unit. Reading E6-R3: a number only; the
//! sinks go off in MegaMek's order, the engine's first, then the last mounted location backward.
use crate::combat::prob_2d6;
use crate::mech::*;

/// MegaMek reads the locations of a unit file from the last to the first and mounts the engine's sinks after them
/// (`MtfFile`: `parseCrits`, then `addEngineSinks`); `setActiveSinksNextRound` switches on from the front of that list.
const MOUNT_ORDER: [usize; 8] = [LOC_LL, LOC_RL, LOC_LA, LOC_RA, LOC_LT, LOC_RT, LOC_CT, LOC_HD];

/// Working sinks with slots in `loc`, all before slot `end`.
fn mounted(m: &Mech, loc: usize, end: usize) -> u8 {
    if m.internal[loc] == 0 || m.hull_breached(loc) || m.leg_flooded(loc) {
        return 0;
    }
    let slots: Vec<usize> = (0..m.crit_counts[loc] as usize).filter(|&k| m.crits[loc][k] == CritSlot::HeatSink).collect();
    let sinks = slots.chunks(m.slots_per_sink() as usize);
    sinks.filter(|s| s.iter().all(|&k| k < end && !m.crit_hit[loc][k])).count() as u8
}

fn leg_sinks_on(m: &Mech) -> u8 {
    m.leg_heat_sinks.min(m.active_heat_sinks.saturating_sub(m.x6().sinks_off))
}

/// Points that submerged sinks add at `depth`, at most 6 (Core p.103). `sinks_off`: the board's switch `SINKS_OFF` is on. Then only
/// sinks that are on count, each for as much again as it cools.
#[inline]
pub fn water_bonus(m: &Mech, depth: u8, sinks_off: bool) -> u8 {
    if sinks_off {
        water_here(m, depth)
    } else if depth >= 2 || (m.prone && depth >= 1) {
        m.active_heat_sinks.min(6)
    } else if depth == 1 {
        m.submerged_leg_sink_cooling()
    } else {
        0
    }
}

/// Points that the hex of `m` adds to its cooling in the Heat Phase: water, or snow.
pub(crate) fn cooling_around(board: &crate::hex::Board, m: &Mech) -> u8 {
    let hex = board.get(m.pos);
    if hex.water > 0 {
        water_bonus(m, hex.water, board.switches.on(crate::equipment_switches::SINKS_OFF))
    } else {
        crate::ground::snow_cooling(hex, m)
    }
}

#[inline(never)]
fn water_here(m: &Mech, depth: u8) -> u8 {
    let points = if m.double_heat_sinks { 2 } else { 1 };
    let wet = if depth >= 2 || (m.prone && depth >= 1) {
        m.active_heat_sinks.saturating_sub(m.x6().sinks_off)
    } else if depth == 1 {
        leg_sinks_on(m)
    } else {
        0
    };
    wet.saturating_mul(points).min(6)
}

/// The sink with a slot at `slot` is lost; called before the count of working sinks falls.
pub(crate) fn lost(m: &mut Mech, loc: usize, slot: usize) {
    if m.x6().sinks_off == 0 {
        return;
    }
    let before: u8 = MOUNT_ORDER.iter().take_while(|&&l| l != loc).map(|&l| mounted(m, l, usize::MAX)).sum();
    let rank = before + mounted(m, loc, slot);
    if rank >= m.active_heat_sinks.saturating_sub(m.x6().sinks_off) {
        m.x6_mut().sinks_off -= 1;
    }
}

// ---- calculator: no dice; the points are untuned ----

/// Cost of ending a turn at this heat (Core pp.104-107), in points of damage.
pub fn heat_points(m: &Mech, heat: i32) -> f32 {
    let missed = |steps: &[(i32, i32)]| steps.iter().find(|s| heat >= s.0).map_or(0.0, |s| 1.0 - prob_2d6(s.1));
    let mp = (heat / 5).clamp(0, 5) as f32;
    let aim = [8, 13, 17, 24].iter().filter(|&&h| heat >= h).count() as f32;
    let shutdown = missed(&[(30, 13), (26, 10), (22, 8), (18, 6), (14, 4)]);
    let ammunition = if m.has_live_ammo() { missed(&[(28, 8), (23, 6), (19, 4)]) } else { 0.0 };
    mp + 2.5 * aim + 20.0 * shutdown + 30.0 * ammunition
}

/// Gain of triple-strength myomer after a turn that ends at this heat (Core p.205), the heat's own cost apart.
pub fn myomer_points(m: &Mech, heat: i32, distance: i32) -> f32 {
    if !m.has_tsm || heat < 9 {
        return 0.0;
    }
    let reach = if distance <= i32::from(m.effective_run_mp()) + 2 { 1.0 } else { 0.25 };
    4.0 + reach * 0.4 * f32::from(m.tonnage.div_ceil(5))
}

/// Value of the next turn with `off` sinks switched off: the heat reached, myomer, and the fire the sinks would have cooled.
pub fn off_value(mechs: &[Mech], i: usize, off: u8) -> f32 {
    let m = &mechs[i];
    let distance = mechs.iter().filter(|e| e.alive && e.team != m.team).map(|e| e.pos.distance(m.pos)).min().unwrap_or(99);
    let reach = distance - i32::from(m.effective_run_mp());
    let fire: i32 = (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)).map(|w| m.weapons[w].wtype.spec())
        .filter(|s| i32::from(s.long_range) >= reach).map(|s| i32::from(s.heat) * i32::from(s.max_shots.max(1))).sum();
    let mode = if m.is_immobile() { MoveMode::Stationary } else { MoveMode::Run };
    let base = i32::from(m.heat) + i32::from(crate::build6::movement_heat(m, mode, 0)) + 5 * i32::from(m.engine_hits)
        + if m.stealth_active { 10 } else { 0 } + i32::from(crate::stealth6::heat(m));
    let per_sink = if m.double_heat_sinks { 2 } else { 1 };
    let sinks_on = |off: u8| per_sink * i32::from(m.active_heat_sinks.saturating_sub(off));
    let wing = i32::from(m.base_cooling()) - sinks_on(m.x6().sinks_off);
    let turn = |off: u8| {
        let cooling = sinks_on(off) + wing;
        let fired = fire.min((13 + cooling - base).max(0));
        (fired, (base + fired - cooling).max(0))
    };
    let (most, (fired, heat)) = (turn(0).0, turn(off));
    myomer_points(m, heat, distance) - heat_points(m, heat) - (most - fired) as f32 - 0.01 * f32::from(off)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_sink_is_the_one_that_was_hit() {
        let mut m = Mech::from_template(0, 0, 1);
        m.crits.iter_mut().flatten().filter(|s| **s == CritSlot::HeatSink).for_each(|s| *s = CritSlot::Inert);
        (m.active_heat_sinks, m.leg_heat_sinks) = (10, 0);
        for (loc, n) in [(LOC_LA, 1), (LOC_LT, 1), (LOC_RL, 2)] {
            m.add_heat_sinks(loc, n);
        }
        let hit = |m: &mut Mech, loc: usize| {
            let k = (0..12).find(|&k| m.crits[loc][k] == CritSlot::HeatSink && !m.crit_hit[loc][k]).unwrap();
            m.hit_sink_slot(loc, k);
            (m.active_heat_sinks, m.x6().sinks_off)
        };
        // Mount order: right leg, left arm, left torso, then six in the engine.
        m.x6_mut().sinks_off = 7;
        assert_eq!(hit(&mut m, LOC_LA), (9, 7), "a sink that was on");
        assert_eq!(hit(&mut m, LOC_RL), (8, 7));
        assert_eq!(hit(&mut m, LOC_RL), (7, 7));
        assert_eq!(hit(&mut m, LOC_LT), (6, 6), "a sink that was off");
    }
}
