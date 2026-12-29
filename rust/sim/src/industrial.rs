//! Industrial Meks and non-fusion power plants. Rules outside Core follow
//! Mek, MovePathHandler and TWGameManager in the release build.
use crate::combat::{checks_after_hits, roll_critical_check_mod, roll_on};
use crate::hex::{Board, Coord};
use crate::los::Arc;
use crate::mech::{Mech, LOC_CT};
use crate::rng::Rng;
use crate::terrain6::Land;

pub const ICE: u8 = 1;
pub const FUEL_CELL: u8 = 2;
pub const FISSION: u8 = 3;

/// Fixed, versioned record. Three spare bytes in MechX6 keep the size of
/// the multi-million-copy search state independent of optional equipment.
/// The wire names the events separately. The recorder keeps these bytes.
macro_rules! flag {
    ($read:ident, $write:ident, $index:literal, $bit:literal) => {
        #[inline]
        pub fn $read(&self) -> bool {
            self.mek_a_v1[$index] & (1 << $bit) != 0
        }
        pub fn $write(&mut self, value: bool) {
            let byte = &mut self.mek_a_v1[$index];
            *byte = (*byte & !(1 << $bit)) | (u8::from(value) << $bit);
        }
    };
}

impl crate::x6::MechX6 {
    flag!(laser_sinks, set_laser_sinks, 0, 0);
    flag!(compact_sinks, set_compact_sinks, 0, 1);
    flag!(industrial, set_industrial, 0, 2);
    flag!(commercial, set_commercial, 0, 3);
    flag!(sealed, set_sealed, 1, 0);
    flag!(stalled, set_stalled, 1, 1);
    flag!(stall_new, set_stall_new, 1, 2);
    flag!(thermal_shutdown, set_thermal_shutdown, 1, 3);
    flag!(industrial_crit, set_industrial_crit, 1, 4);
    flag!(water_entry, set_water_entry, 1, 5);
    flag!(water_due, set_water_due, 1, 6);
    flag!(individual_sinks, set_individual_sinks, 1, 7);

    #[inline]
    pub fn drive(&self) -> u8 { (self.mek_a_v1[0] >> 4) & 3 }
    pub fn set_drive(&mut self, drive: u8) {
        self.mek_a_v1[0] = (self.mek_a_v1[0] & !0x30) | (drive << 4);
    }
    pub fn industrial_fire(&self) -> u8 { self.mek_a_v1[0] >> 6 }
    fn set_industrial_fire(&mut self, penalty: u8) {
        self.mek_a_v1[0] = (self.mek_a_v1[0] & 0x3f) | (penalty << 6);
    }
    pub fn levels_fallen(&self) -> u8 { self.mek_a_v1[2] }
    pub fn set_levels_fallen(&mut self, levels: u8) { self.mek_a_v1[2] = levels; }

    pub fn read_mek_a(&mut self, name: &str, values: &[u64]) -> bool {
        let [value] = values else { return false };
        if name == "levels_fallen" {
            let Ok(levels) = u8::try_from(*value) else { return false };
            self.set_levels_fallen(levels);
            return true;
        }
        if *value > 1 { return false; }
        let on = *value != 0;
        match name {
            "stalled" => self.set_stalled(on),
            "stall_new" => self.set_stall_new(on),
            "thermal_shutdown" => self.set_thermal_shutdown(on),
            "industrial_crit" => self.set_industrial_crit(on),
            "water_entry" => self.set_water_entry(on),
            "water_due" => self.set_water_due(on),
            _ => return false,
        }
        true
    }
}

pub(crate) fn configure(m: &mut Mech, structure: &str, armor: &str, cockpit: &str, engine: &str, sealed: bool) {
    let mut x = m.x6_mut();
    x.set_industrial(matches!(structure, "isindustrial" | "clanindustrial" | "industrial"));
    x.set_commercial(armor == "commercial");
    x.set_drive(match engine {
        "iceengine" | "internalcombustionengine" => ICE,
        "fuelcellengine" => FUEL_CELL,
        "fissionengine" => FISSION,
        _ => 0,
    });
    let fire = match cockpit {
        "primitiveindustrialcockpit" => 2,
        "industrialcockpit" => 1,
        "primitivecockpit" if x.industrial() => 1,
        _ => 0,
    };
    x.set_industrial_fire(fire);
    let protected = x.industrial() && sealed;
    x.set_sealed(protected);
}

impl Mech {
    /// Engine hits affect cooling forecasts only on fusion power plants.
    #[inline]
    pub fn engine_heat(&self) -> u8 {
        if self.x6().drive() == 0 { self.engine_hits * 5 } else { 0 }
    }
}

/// Non-fusion plants roll on each engine hit. No adjacent blast or ejection.
pub(crate) fn engine_hit(m: &mut Mech, loc: usize, rng: &mut Rng) {
    m.record_engine_damage(loc, false);
    if m.x6().drive() != 0 && rng.roll_2d6() >= explosion_target(m.engine_hits) {
        m.alive = false;
        m.internal[LOC_CT] = 0;
        m.pilot_hits = 6;
        m.pending_con_roll = false;
    }
}

fn explosion_target(hits: u8) -> u8 {
    match hits { 0 => 13, 1 => 10, 2 => 7, _ => 4 }
}

fn piloting(m: &Mech, rng: &mut Rng) -> bool {
    let roll = rng.roll_2d6();
    m.alive && !m.pilot_unconscious && m.pilot_hits < 6 && roll >= m.piloting
}

/// Keep the aggregate shutdown bit used by existing callers. The heat
/// phase and restart check also need the independent thermal state.
pub(crate) fn failed_psr(m: &mut Mech, rng: &mut Rng) {
    if m.x6().drive() != ICE || crate::fall_risk::watching() { return; }
    // The stall roll comes between the failed roll and its fall: an avalanche still belongs to the failed one (Core p.125).
    let cause = crate::terrain6::failed_roll(m, rng);
    let runs = piloting(m, rng);
    if cause != 0 { crate::terrain6::blame(m, cause, rng); }
    if runs { return; }
    if !m.x6().stalled() {
        let thermal = m.shutdown;
        m.x6_mut().set_thermal_shutdown(thermal);
    }
    m.x6_mut().set_stalled(true);
    m.x6_mut().set_stall_new(true);
    m.shutdown = true;
}

pub(crate) fn check(board: &Board, m: &mut Mech, pos: Coord, event: i32, rng: &mut Rng) -> bool {
    let pass = crate::combat::roll_psr_at(board, m, pos, event, rng);
    if !pass { failed_psr(m, rng); }
    pass
}

pub(crate) fn water_check(board: &Board, m: &mut Mech, pos: Coord, rng: &mut Rng) -> bool {
    let pass = crate::ground::roll_into_water(board, m, pos, rng);
    if !pass { failed_psr(m, rng); }
    pass
}

pub(crate) fn physical_hit(m: &mut Mech) {
    if m.x6().industrial() { m.x6_mut().set_industrial_crit(true); }
}

pub(crate) fn fell(m: &mut Mech, height: u8) {
    if m.x6().industrial() {
        let mut x = m.x6_mut();
        x.set_industrial_crit(true);
        x.set_levels_fallen(height.saturating_add(1));
    }
}

/// The same risk applies to a simulated move and to the planner's destination.
pub(crate) fn drowning(m: &Mech, depth: u8, prone: bool) -> bool {
    let x = m.x6();
    x.industrial() && (!x.sealed() || x.drive() == ICE) && (depth >= 2 || depth == 1 && prone)
}

/// An unsealed IndustrialMek (or any industrial ICE) gets the following
/// Movement Phase to leave the water. TW p.52, TM p.216.
pub(crate) fn moved(board: &Board, m: &mut Mech) {
    let x = m.x6();
    if !x.industrial() || x.sealed() && x.drive() != ICE || !board.in_bounds(m.pos) { return; }
    let depth = crate::bldsight6::water(board, m);
    let wet = drowning(m, depth, m.prone);
    let mut x = m.x6_mut();
    x.set_water_entry(wet);
    if !wet { x.set_water_due(false); }
}

pub(crate) fn finish_heat(m: &mut Mech) {
    if m.x6().stalled() {
        let thermal = m.shutdown;
        m.x6_mut().set_thermal_shutdown(thermal);
        m.shutdown = true;
    }
}

/// TWGameManager.checkForIndustrialEndOfTurn, in server order. A second
/// physical hit does not add another roll. The last fall supplies the modifier.
pub(crate) fn end_phase(land: &mut Land, mechs: &mut [Mech], rng: &mut Rng) {
    for m in mechs.iter_mut().filter(|m| m.alive && m.x6().industrial()) {
        if m.x6().water_due() { m.alive = false; }
        let wet = m.x6().water_entry();
        m.x6_mut().set_water_due(wet);
    }
    for m in mechs.iter_mut().filter(|m| m.alive && m.x6().stalled()) {
        if !m.x6().stall_new() && piloting(m, rng) {
            m.shutdown = m.x6().thermal_shutdown();
            let mut x = m.x6_mut();
            x.set_stalled(false);
            x.set_thermal_shutdown(false);
        }
    }
    for i in 0..mechs.len() {
        let board = land.board();
        let m = &mut mechs[i];
        if !m.alive || !m.x6().industrial_crit() { continue; }
        let before = *m;
        let (loc, _, _) = roll_on(board, m, Arc::Front, rng);
        roll_critical_check_mod(board, m, loc, i32::from(before.x6().levels_fallen()), false, rng);
        checks_after_hits(board, m, &before, rng);
        land.settle(mechs, i, false, rng);
    }
    for m in mechs.iter_mut().filter(|m| m.x6().industrial_crit() || m.x6().stall_new()) {
        let mut x = m.x6_mut();
        x.set_industrial_crit(false);
        x.set_levels_fallen(0);
        x.set_stall_new(false);
    }
}
