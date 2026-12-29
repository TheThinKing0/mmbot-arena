//! Industrial equipment on a Mek, following ClubAttackAction and the stock handlers.
use crate::mech::{Mech, MeleeWeapon, LOC_LA, LOC_LT, LOC_RA, LOC_RT};
use std::sync::OnceLock;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::mek_groups::on("BOT_MEK_B_TOOLS"))
}

pub(crate) fn movement_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::mek_groups::on("BOT_MEK_B_MOVEMENT"))
}

impl MeleeWeapon {
    pub fn is_industrial(self) -> bool {
        (self as u8) >= Self::Chainsaw as u8
    }

    pub(crate) fn tool_damage(self, tsm: bool) -> u8 {
        use MeleeWeapon::*;
        match self {
            Chainsaw | RockCutter | SpotWelder => 5,
            MiningDrill => 4,
            DualSaw => 7,
            Combine | ChainWhip => 3,
            PileDriver => 10,
            Backhoe => if tsm { 12 } else { 6 },
            WreckingBall => 8,
            Flail => 9,
            _ => unreachable!("non-tool damage"),
        }
    }

    pub(crate) fn tool_modifier(self) -> i32 {
        use MeleeWeapon::*;
        match self {
            PileDriver => 2,
            Backhoe | RockCutter | WreckingBall => 1,
            Chainsaw | DualSaw | Flail => 0,
            MiningDrill | SpotWelder => -1,
            Combine | ChainWhip => -2,
            _ => unreachable!("non-tool modifier"),
        }
    }
}

impl Mech {
    /// Entity.isEligibleForPhysical grants a turn for clearing woods or jungle
    /// even without an adjacent enemy. It checks the current secondary facing,
    /// including a twist already made, and ignores whether that arm fired.
    pub(crate) fn saw_turn(&self, board: &crate::hex::Board) -> bool {
        use MeleeWeapon::{Chainsaw, DualSaw};
        for side in 0..2 {
            if !matches!(self.melee_weapon[side], Chainsaw | DualSaw) { continue; }
            let loc = self.swing_location(side);
            if self.internal[loc] == 0 || self.hull_breached(loc) || !board.in_bounds(self.pos) {
                continue;
            }
            if board.get(self.pos).woods != 0 { return true; }
            let rear = self.x6().rear_tools & (1 << side) != 0;
            if (0..6).any(|direction| {
                let pos = self.pos.neighbor(direction);
                board.in_bounds(pos) && board.get(pos).woods != 0
                    && crate::los::weapon_in_arc(self.pos, self.facing, self.torso_twist, loc, rear, pos)
            }) {
                return true;
            }
        }
        false
    }

    pub fn has_mechanical_jump(&self) -> bool {
        self.x6().jump_booster != 0
    }

    pub(crate) fn tracked_walk(&self) -> u8 {
        let legs = crate::quad6::legs(self);
        let working = legs.iter().filter(|&&loc| {
            self.internal[loc] > 0 && !self.hull_breached(loc)
                && self.crits[loc].iter().enumerate().any(|(k, &slot)| {
                    slot == crate::mech::CritSlot::Track && !self.crit_hit[loc][k]
                })
        }).count();
        let walk = (usize::from(self.base_walk) * working / legs.len()) as u8;
        walk.saturating_sub(self.heat_mp_penalty()).saturating_sub(crate::melee6::walk_loss(self))
    }

    /// The same left/right declaration can select a tool on a torso where
    /// the design has no physical weapon in the corresponding arm.
    pub fn swing_location(&self, side: usize) -> usize {
        if self.x6().torso_tools & (1 << side) != 0 {
            [LOC_LT, LOC_RT][side]
        } else {
            [LOC_LA, LOC_RA][side]
        }
    }

    /// Mek.hasActiveTSM() includes industrial myomer for melee damage,
    /// while the walking bonus and the whip trip use only combat TSM.
    pub(crate) fn physical_tsm(&self) -> bool {
        self.tsm_active() || self.x6().industrial_tsm
    }

    pub(crate) fn industrial_attack_mod(&self) -> i32 {
        2 * i32::from(self.x6().industrial_tsm)
    }
}
