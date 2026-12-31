//! Apply a *validated* menu order to a cloned branch. Hit groups are resolved
//! separately by other_targets::resolve. A charge stops before the victim until
//! physical resolution. No implicit advance on a miss (Core p.78).
use super::rules::{allowed, can_fire, rotate};
use crate::unit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shot {
    pub weapon: EquipmentId,
    pub bin: Option<EquipmentId>,
    pub rounds: u32,
}

pub fn move_to(
    u: &OtherUnit,
    to: Pose,
    mode: Travel,
    mp: u16,
    distance: u16,
) -> Result<OtherUnit, &'static str> {
    let mut next = u.clone();
    let Body::Ground(_, v) = &mut next.body else {
        return Err("not ground");
    };
    if !matches!(mode, Travel::Stationary | Travel::Cruise | Travel::Flank)
        || to.facing >= 6
        || to.hex.is_none()
        || !next.alive
        || next.doomed
        || v.crew.dead
        || to.height != next.pose.height
        || mode == Travel::Flank && v.crew.stunned_turns > 0
        || (v.motive.immobilised || v.engine_hit || mode == Travel::Stationary)
            && (mp > 0 || to != u.pose || distance > 0)
    {
        return Err("invalid ground endpoint");
    }
    rotate(v, u.pose.facing, to.facing);
    next.pose = to;
    next.mobility.mp_spent = mp;
    next.mobility.hexes_moved = distance;
    next.mobility.mode = mode;
    next.mobility.moved = true;
    Ok(next)
}

pub fn fire(
    u: &OtherUnit,
    facings: [Option<u8>; 2],
    shots: &[Shot],
) -> Result<OtherUnit, &'static str> {
    let mut next = u.clone();
    let v = match &mut next.body {
        Body::Ground(_, v) => v,
        Body::Vtol(v, f) if !f.crashed_this_turn && !f.pending_crash => v,
        _ => return Err("unavailable shooter"),
    };
    if !can_fire(v) || !u.alive || u.doomed {
        return Err("unavailable shooter");
    }
    for (turret, face) in [&mut v.turret, &mut v.turret2].into_iter().zip(facings) {
        match (turret, face) {
            (Some(t), Some(f)) if allowed(t, f) => t.facing = f,
            (None, None) => {}
            _ => return Err("invalid bearing"),
        }
    }
    for shot in shots {
        let m = next
            .mounts
            .iter_mut()
            .find(|m| m.id == shot.weapon)
            .ok_or("unknown weapon")?;
        if m.spent
            || m.fired
            || m.state.disabled
            || m.state.jammed
            || m.state.destroyed
            || m.bin != shot.bin
        {
            return Err("unavailable weapon");
        }
        if let Some(bin) = m.bin {
            let stock = next
                .bins
                .iter_mut()
                .find(|b| b.id == bin)
                .ok_or("unknown ammunition")?;
            if shot.rounds == 0
                || stock.state.destroyed
                || stock.state.disabled
                || stock.state.jammed
            {
                return Err("unavailable ammunition");
            }
            stock.rounds = stock
                .rounds
                .checked_sub(shot.rounds)
                .ok_or("overdrawn bin")?;
        } else if shot.rounds != 0 {
            return Err("bin missing");
        }
        m.fired = true;
    }
    Ok(next)
}

/// Ordinary, unmodified ground mobility. Call after damage, before the next move.
pub fn apply_pending(u: &mut OtherUnit) -> Result<(), &'static str> {
    let Body::Ground(_, v) = &mut u.body else {
        return Err("not ground");
    };
    v.motive.immobilised |= v.motive.pending_immobilisation;
    v.motive.pending_immobilisation = false;
    u.mobility.current_mp = if v.engine_hit || v.motive.immobilised {
        0
    } else {
        u.mobility.base_mp.saturating_sub(v.motive.mp_loss)
    };
    if u.doomed || v.crew.dead {
        u.alive = false;
    }
    Ok(())
}
