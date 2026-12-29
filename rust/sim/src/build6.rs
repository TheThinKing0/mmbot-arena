//! XXL engine, triple-strength myomer and heavy-duty gyro (Core pp.45, 90, 98, 102, 204-205).
use crate::mech::*;
use crate::movement::MoveCandidate;

#[inline]
fn xxl(m: &Mech) -> bool {
    m.engine_type == EngineType::XXL
}

/// The unit's movement heat differs from a standard 'Mech's.
#[inline]
fn own_heat(m: &Mech) -> bool {
    m.x6().industrial() || xxl(m) || crate::cooling6::own_heat(m)
}

/// Heat of a whole move (Core pp.44-45, 102, 204).
pub fn movement_heat(m: &Mech, mode: MoveMode, hexes: u8) -> u8 {
    if m.x6().industrial() && matches!(mode, MoveMode::Walk | MoveMode::Run) { return u8::from(crate::mek_group_d::coolant_damaged(m)); }
    if mode != MoveMode::Jump && crate::cooling6::cooled_myomer(m) {
        return crate::cooling6::moving_heat(m, mode);
    }
    // Core p.204: the wing's own Jumping MP makes no heat.
    let hexes = hexes.saturating_sub(crate::cooling6::wing_mp(m));
    let heat = match mode {
        MoveMode::Stationary => 2 * u8::from(xxl(m)),
        MoveMode::Walk => 1 + 3 * u8::from(xxl(m)),
        MoveMode::Run => 2 + 4 * u8::from(xxl(m)),
        // Core p.45: an XXL engine and improved jets cancel out, the minimum of 3 included.
        MoveMode::Jump if xxl(m) && m.improved_jets => hexes.max(3),
        MoveMode::Jump if xxl(m) => (2 * hexes).max(6),
        MoveMode::Jump => m.jump_heat(hexes),
    };
    heat + crate::cooling6::moving_heat(m, mode)
}

/// The menus write a standard 'Mech's heat.
pub(crate) fn heat_menu(m: &Mech, out: &mut [MoveCandidate]) {
    if own_heat(m) {
        for c in out {
            c.heat = movement_heat(m, c.mode, c.hexes_moved);
        }
    }
}

/// Movement heat in the Heat Phase. A unit without a move this turn stands; reading E6-R1: also when shut down or immobile.
pub(crate) fn heat_phase_movement(m: &Mech) -> u8 {
    if m.move_mode == MoveMode::Stationary && own_heat(m) { movement_heat(m, MoveMode::Stationary, 0) } else { m.movement_heat }
}

// ---- myomer ----

/// Walking MP on one leg: base 1 (Core p.90), then heat and, by reading E6-R6, active myomer.
pub(crate) fn one_leg_walk(m: &Mech) -> u8 {
    let bonus = if m.tsm_active() { 2 } else { 0 };
    (1 + bonus - i32::from(m.heat_mp_penalty()) - crate::mek_c::walk_loss(m)).max(0) as u8
}

/// What `heat` more points this turn are worth to active myomer next turn; `without` is the end heat without them.
pub fn myomer_gain(m: &Mech, without: i32, heat: i32, distance: i32) -> f32 {
    if !m.has_tsm {
        return 0.0;
    }
    crate::sinks6::myomer_points(m, without + heat, distance) - crate::sinks6::myomer_points(m, without, distance)
}

// ---- heavy-duty gyro ----

impl Mech {
    /// Core p.204: a heavy-duty gyro's damage forces no roll after a run.
    #[inline]
    pub fn gyro_forces_running_psr(&self) -> bool {
        self.gyro_hits > 0 && self.x6().gyro_kind != 1
    }

    /// Modifier, beyond the unit's own +1 a hit, of the rolls made at once when a jump ends with a damaged heavy-duty gyro: +2 in all,
    /// whatever the number of hits (Core pp.98, 110, 111). Reading E6-R4: the roll for landing in water comes after them and keeps +1 a hit.
    #[inline]
    pub fn gyro_landing_mod(&self) -> i32 {
        if self.x6().gyro_kind == 1 && self.gyro_hits > 0 { 2 - i32::from(self.gyro_hits) } else { 0 }
    }
}

/// A new gyro hit forces a roll at the end of the phase.
#[inline]
pub(crate) fn new_gyro_roll(m: &Mech, before: &Mech) -> bool {
    m.gyro_hits > before.gyro_hits && m.x6().gyro_kind != 1
}
