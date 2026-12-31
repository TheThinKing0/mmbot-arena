//! Rule switches for equipment whose rules give a new choice or another result to designs and boards that were played
//! without them. Buildings and roads are on unless the program is started with `BOT_BUILDINGS=0`, which older games need to be replayed
//! (`mek_groups.rs`); the others are off without `BOT_EQUIPMENT_RULES=<mask>`. Rules of an item that no such design
//! carries need no switch: they ask the unit for the item.
//!
//! The word is a field of the board, which every rule that needs one already holds: `board.switches.on(SINKS_OFF)`. It is
//! never kept in a thread's storage, where a read takes about 25 ns on Windows. A rule that has only a unit takes the answer
//! as a parameter from its caller.

/// Core pp.180, 184: Gauss rifles and other weapons can be switched off and on.
pub const WEAPONS_OFF: u32 = 1;
/// Core p.103: heat sinks can be switched off.
pub const SINKS_OFF: u32 = 2;
/// Core pp.124, 196-197, 200: ECM suites, active probes and missile guidance can be switched off.
pub const ELECTRONICS_OFF: u32 = 4;
/// Core p.56: any weapon may fire at an empty hex.
pub const HEX_SHOTS: u32 = 8;
/// Core pp.53, 200: TAG is fired in a step of its own after the Movement Phase.
pub const TAG_STEP: u32 = 16;
/// Core pp.37, 190-193: bins hold munitions and half loads chosen before the game.
pub const MUNITIONS: u32 = 32;
// 64 is free: Minimum Movement onto the map is main's rule now, without a switch.
/// Core pp.204, 224: a unit may activate its boosters as it walks onto the map; after a failure it chooses its entry hex again.
pub const BOOSTED_WALK_ON: u32 = 128;
/// Core p.195: a retractable blade is extended in a punch.
pub const BLADE_IN_PUNCH: u32 = 512;
/// Explicit lobby links and C3 Master TAGs (Core pp.198-200).
pub const C3: u32 = 256;
/// Conventional minefields and Thunder delivery, Core pp.156, 193.
pub const MINES: u32 = 1 << 24;
/// Core pp.131-137: buildings, walls and bridges. Asked where a board is read and nowhere else: with it off a board keeps no
/// structure, as in release 0.1.3; with it on the rules ask the board (`Board::has_bld`).
pub const STRUCTURES: u32 = 1024;
/// Core p.53: a road is followed by its exits only, and woods or rough along it cost nothing more.
pub const ROADS: u32 = 2048;
/// Core p.125: enabled on snow maps unless BOT_CORE_AVALANCHE=0. Dry boards keep the fast path.
pub const AVALANCHE: u32 = 4096;
/// Core pp.122, 124: walks onto a map with sand or mud offer every path that no other to the same end beats, a drier one too.
pub const WALK_ON_PATHS: u32 = 32768;
/// Core p.56: the defender chooses the side of a sight line along a hexside. Off (owner, 18 Dec): MegaMek chooses.
pub const SIDE_CHOICE: u32 = 8192;
/// Core p.80: the attacker chooses the hex after a death from above that missed. Off (owner, 18 Dec).
pub const DFA_MISS_HEX: u32 = 16384;
const ALL: u32 = (65535 & !64) | MINES;
/// Switches that say what a board may hold, or which choice a rule of the board offers: they ask no unit anything between the
/// phases. What a structure asks there hangs on `Board::has_bld()`. `AVALANCHE` is not among them: no cheap test says whether a
/// board can slide.
const OF_THE_BOARD: u32 = STRUCTURES | ROADS | WALK_ON_PATHS | SIDE_CHOICE | DFA_MISS_HEX;

/// Optional Core choices. Keep legacy per-rule settings for replay.
pub(crate) fn rows_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BOT_ROWS").is_ok_and(|v| v == "1"))
}

const ROWS: u32 = WEAPONS_OFF | ELECTRONICS_OFF | TAG_STEP | BOOSTED_WALK_ON | BLADE_IN_PUNCH;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EquipmentSwitches(u32);

impl EquipmentSwitches {
    pub const NONE: Self = Self(0);

    /// `STRUCTURES` brings `ROADS` with it, on maps without buildings too: a building that falls on pavement leaves rubble there, and
    /// only the exits say from where a step into it is free.
    pub const fn of(mask: u32) -> Self {
        Self(mask & ALL | if mask & STRUCTURES != 0 { ROADS } else { 0 })
    }

    /// True when switch `s` is on.
    #[inline(always)]
    pub const fn on(self, s: u32) -> bool {
        self.0 & s != 0
    }

    /// True when a switch is on for which a step between the phases may ask a unit (`steps6`), whatever the board holds.
    #[inline(always)]
    pub const fn asks(self) -> bool {
        self.0 & !OF_THE_BOARD != 0
    }

    /// What the program was started with. The environment is read once; `Board::new_flat` asks, no rule does.
    pub fn of_program() -> Self {
        static START: std::sync::OnceLock<EquipmentSwitches> = std::sync::OnceLock::new();
        *START.get_or_init(|| {
            let asked = std::env::var("BOT_EQUIPMENT_RULES").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            let choices = if rows_enabled() { ROWS } else { 0 };
            Self::of(asked | choices | if crate::mek_groups::on("BOT_BUILDINGS") { STRUCTURES } else { 0 })
        })
    }

    /// Ask once at map load, before reading the heavy jungle markers. No weather
    /// inference: the host sends actual snow hexes, including on a clear day.
    pub fn with_snow(self) -> Self {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *ENABLED.get_or_init(|| crate::mek_groups::on("BOT_CORE_AVALANCHE")) {
            Self(self.0 | AVALANCHE)
        } else {
            Self(self.0 & !AVALANCHE)
        }
    }

    /// A game with an Arrow IV launcher also has the TAG step, which its homing missiles need, and its bins can be loaded with those.
    /// `flying`: a missile is in the air, whose launcher may be gone.
    pub fn for_units(self, units: &[crate::mech::Mech], flying: bool) -> Self {
        let launcher = |m: &crate::mech::Mech| m.weapons[..m.num_weapons as usize].iter().any(|w| crate::arrow6::launcher(w.wtype));
        if flying || units.iter().any(launcher) { Self::of(self.0 | TAG_STEP | MUNITIONS) } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_until_asked_but_for_buildings_and_roads() {
        assert!(!EquipmentSwitches::NONE.on(ALL) && !EquipmentSwitches::of(!ALL).on(u32::MAX));
        assert!(!EquipmentSwitches::NONE.asks() && !EquipmentSwitches::of(OF_THE_BOARD).asks());
        assert!([SINKS_OFF, AVALANCHE].iter().all(|s| EquipmentSwitches::of(OF_THE_BOARD | s).asks()));
        assert!(EquipmentSwitches::of(STRUCTURES).on(ROADS) && !EquipmentSwitches::of(ROADS).on(STRUCTURES));
        let s = EquipmentSwitches::of(SINKS_OFF);
        assert!(s.on(SINKS_OFF) && !s.on(TAG_STEP));
        let mut board = crate::hex::Board::new_flat(2, 2);
        assert!([STRUCTURES, ROADS].iter().all(|&x| board.switches.on(x)) || std::env::var_os("BOT_BUILDINGS").is_some());
        board.switches = EquipmentSwitches::NONE;
        let plain = format!("{board:?}");
        board.switches = s;
        assert!(!plain.contains("switches") && format!("{board:?}").contains("switches") && board.clone().switches == s);
    }
}
