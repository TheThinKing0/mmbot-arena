//! Rule switches for equipment whose rules give a new choice or another result to designs and boards that were played
//! without them. All off unless the program is started with `BOT_EQUIPMENT_RULES=<mask>`. Rules of an item that no such design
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
// 256 is free: shots under water are main's rule now (Core patches 0273, 0274).
/// Core p.195: a retractable blade is extended in a punch.
pub const BLADE_IN_PUNCH: u32 = 512;
const ALL: u32 = 1023 & !(64 | 256);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EquipmentSwitches(u32);

impl EquipmentSwitches {
    pub const NONE: Self = Self(0);

    pub const fn of(mask: u32) -> Self {
        Self(mask & ALL)
    }

    /// True when switch `s` is on.
    #[inline(always)]
    pub const fn on(self, s: u32) -> bool {
        self.0 & s != 0
    }

    /// What the program was started with. The environment is read once; `Board::new_flat` asks, no rule does.
    pub fn of_program() -> Self {
        static START: std::sync::OnceLock<EquipmentSwitches> = std::sync::OnceLock::new();
        *START.get_or_init(|| Self::of(std::env::var("BOT_EQUIPMENT_RULES").ok().and_then(|v| v.parse().ok()).unwrap_or(0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_until_asked() {
        assert!(!EquipmentSwitches::NONE.on(ALL) && !EquipmentSwitches::of(!ALL).on(u32::MAX));
        let s = EquipmentSwitches::of(SINKS_OFF);
        assert!(s.on(SINKS_OFF) && !s.on(TAG_STEP));
        let mut board = crate::hex::Board::new_flat(2, 2);
        let plain = format!("{board:?}");
        board.switches = s;
        assert!(!plain.contains("switches") && format!("{board:?}").contains("switches") && board.clone().switches == s);
    }
}
