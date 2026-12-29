//! Movement orders for charges (Core pp.76-78).
use crate::combat::{GameState, PhysicalDeclaration, PhysicalKind};
use crate::hex::{rotate_facing, Board, Coord};
use crate::mech::{Mech, MoveMode};
use crate::movement::step_mp_on;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeStep {
    Forward,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeError {
    InvalidUnit,
    Unavailable,
    TargetNotReady,
    AlreadyTargeted,
    Blocked,
    WrongApproach,
    InsufficientMp,
    UnsupportedTerrain,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChargeOrder {
    pub target_idx: usize,
    pub target_pos: Coord,
    /// The target lay prone at the declaration.
    pub target_prone: bool,
    pub mp_spent: u8,
    pub(crate) target_id: u8,
    pub(crate) resolved: bool,
    /// A death from above (Core pp.79-81) rather than a charge.
    pub dfa: bool,
    /// The hex the attacker declared from, adjacent to the target.
    pub from: Coord,
    /// Core pp.78-79: an automatic miss, still pending until the Physical Attack Phase resolves it.
    pub forced_miss: bool,
    /// Cancelled before the Physical Attack Phase; the unit may make another physical attack.
    pub cancelled: bool,
    /// Place of the declaration in the Movement Phase, from 1; 0 if not recorded.
    pub seq: u8,
}

impl GameState {
    /// Use instead of apply_move for a charging unit. Supply only the approach, not the step into the target's hex;
    /// it may be empty if already adjacent and facing the target. Covers dry level ground without boosters.
    pub fn declare_charge(
        &mut self,
        attacker_idx: usize,
        target_idx: usize,
        approach: &[ChargeStep],
    ) -> Result<(), ChargeError> {
        use ChargeError::*;
        let a = self.mechs.get(attacker_idx).ok_or(InvalidUnit)?;
        let t = self.mechs.get(target_idx).ok_or(InvalidUnit)?;
        if a.team == t.team || !a.alive || !t.alive {
            return Err(InvalidUnit);
        }
        if a.moved_this_turn
            || a.charge.is_some()
            || a.prone
            || a.is_immobile()
            || a.has_destroyed_gyro()
        {
            return Err(Unavailable);
        }
        if t.prone || t.charge.is_some() || (!t.moved_this_turn && !t.is_immobile()) {
            return Err(TargetNotReady);
        }
        if self
            .mechs
            .iter()
            .any(|m| m.charge.is_some_and(|c| c.target_idx == target_idx))
        {
            return Err(AlreadyTargeted);
        }
        let board = &self.board;
        let occupied = |pos| {
            self.mechs
                .iter()
                .enumerate()
                .any(|(i, m)| i != attacker_idx && m.pos == pos && crate::displace::occupies_ground(m))
        };
        let mut pos = a.pos;
        let mut facing = a.facing;
        let mut mp = 0u16;
        let mut distance = 0u8;
        let max_level = if a.has_hip_or_leg_level_restriction() {
            1
        } else {
            2
        };
        let budget = u16::from(a.effective_run_mp());
        if !board.in_bounds(pos) || !board.in_bounds(t.pos) || board.get(pos).water > 0 {
            return Err(UnsupportedTerrain);
        }
        // The final step is part of the same MP budget, but the unit keeps its previous position for the ranged
        // phase.
        for (n, step) in approach
            .iter()
            .copied()
            .chain([ChargeStep::Forward])
            .enumerate()
        {
            match step {
                ChargeStep::Left | ChargeStep::Right => {
                    facing = rotate_facing(facing, if step == ChargeStep::Left { -1 } else { 1 });
                    mp += 1;
                }
                ChargeStep::Forward => {
                    let next = pos.neighbor(facing);
                    let final_step = n == approach.len();
                    if final_step && next != t.pos {
                        return Err(WrongApproach);
                    }
                    if !board.in_bounds(next) || (!final_step && occupied(next)) {
                        return Err(Blocked);
                    }
                    let from = board.get(pos);
                    let to = board.get(next);
                    if to.water > 0
                        || (final_step && from.floor_elevation() != crate::bld6::floor(board, t))
                    {
                        return Err(UnsupportedTerrain);
                    }
                    mp += u16::from(step_mp_on(board, pos, next, max_level).ok_or(Blocked)?);
                    if !final_step {
                        pos = next;
                    }
                    distance = distance.checked_add(1).ok_or(InsufficientMp)?;
                }
            }
            if mp > budget {
                return Err(InsufficientMp);
            }
        }
        let beyond = t.pos.neighbor(facing);
        if !board.in_bounds(beyond)
            || occupied(beyond)
            || board.get(beyond).water > 0
            || board.get(beyond).floor_elevation() != crate::bld6::floor(board, t)
        {
            return Err(UnsupportedTerrain);
        }
        let order = ChargeOrder {
            target_idx,
            target_id: t.id,
            target_pos: t.pos,
            target_prone: false,
            mp_spent: mp as u8,
            resolved: false,
            dfa: false,
            from: pos,
            forced_miss: false,
            cancelled: false,
            seq: 0,
        };
        let a = &mut self.mechs[attacker_idx];
        a.move_mode = if mp <= u16::from(a.effective_walk_mp()) {
            MoveMode::Walk
        } else {
            MoveMode::Run
        };
        a.movement_heat = crate::build6::movement_heat(a, a.move_mode, distance);
        a.hexes_moved = distance;
        a.pos = pos;
        a.facing = facing;
        a.moved_this_turn = true;
        a.used_minimum_movement = false;
        a.charge = Some(order);
        Ok(())
    }
}

pub(crate) fn declared_attack(mechs: &[Mech], attacker_idx: usize) -> Option<PhysicalDeclaration> {
    let a = &mechs[attacker_idx];
    let order = a.charge?;
    let t = mechs.get(order.target_idx)?;
    if order.resolved_or_cancelled_live() || order.forced_miss
        || !a.alive
        || a.prone
        || a.is_immobile()
        || !t.alive
        || t.prone
        || t.id != order.target_id
        || t.pos != order.target_pos
    {
        return None;
    }
    Some(PhysicalDeclaration {
        attacker_idx,
        target_idx: order.target_idx,
        kind: PhysicalKind::Charge,
        physical_twist: 0, table: crate::combat::PhysTable::Full, x6: Default::default(),
    })
}

/// Core p.76: displacement waits until all attacks have resolved.
pub(crate) fn displace(board: &mut Board, mechs: &mut [Mech], attacker: usize, target: usize) {
    let old = mechs[target].pos;
    let next = old.neighbor(mechs[attacker].facing);
    if mechs[target].alive {
        if !board.in_bounds(next) || board.get(next).impassable
            || mechs.iter().any(|m| m.pos == next && crate::displace::occupies_ground(m)) {
            return;
        }
        mechs[target].pos = next;
    }
    if mechs[attacker].alive {
        mechs[attacker].pos = old;
    }
}
