//! Apply resolved packets. No Mek transfer, conventional infantry multiplier or
//! heat conversion at this stage. Special armour must be resolved upstream.
use crate::other_targets;
use crate::unit::*;

#[derive(Clone, Copy, Debug)]
pub enum Packet {
    Normal,
    Fragmentation,
    Nonpenetrating,
    Flechette,
    NailRivet { bar: u8 },
}
#[derive(Clone, Copy, Debug)]
pub enum Impact {
    Direct(u8),
    Area,
}

/// TWDamageManager.damageBA and manageDamageTypeReports. Each cluster group
/// has its own location. A critical destroys its allocated suit.
pub fn hit(u: &mut OtherUnit, impact: Impact, kind: Packet, points: u32) -> Option<u32> {
    let Body::BattleArmor(s) = &u.body else {
        return None;
    };
    if !u.alive || u.doomed {
        return None;
    }
    let mask = super::survivors(s);
    let targets = match impact {
        Impact::Area => mask,
        Impact::Direct(n) => 1u8 << (other_targets::suit(s, n)? - 1),
    };
    let mut removed = 0;
    for n in 1..=6 {
        if targets & (1 << (n - 1)) == 0 {
            continue;
        }
        let loc = Location::Suit(n);
        let value = match kind {
            Packet::Fragmentation | Packet::Nonpenetrating => 0,
            Packet::Flechette => points / 2,
            Packet::NailRivet { bar } if bar >= 5 && u.body.section(loc)?.armor > 0 => 0,
            _ => points,
        };
        removed += other_targets::damage(&mut u.body, loc, value, false)?;
    }
    if let Body::BattleArmor(s) = &u.body {
        u.doomed = super::survivors(s) == 0
    }
    Some(removed)
}

#[derive(Debug, Clone, Copy)]
pub enum Detach {
    Voluntary,
    HostDestroyed,
    Captured,
    Drowned,
    Jump { mp_used: u16 },
    Fall { suit: u8, roll: u8 },
    BrushOff { suit: u8, points: u16 },
}

/// TWGameManager clears unloaded and done only on a destroyed ground host.
/// A fall inflicts one 2d6 group. A successful jump dislodgement hits every suit.
pub fn dislodge(
    state: &mut MixedState,
    rider: EntityId,
    host: EntityId,
    landing: Pose,
    cause: Detach,
) -> Option<u32> {
    let index = state.others.iter().position(|u| u.id == rider)?;
    let Body::BattleArmor(s) = &state.others[index].body else {
        return None;
    };
    let group = match cause {
        Detach::Fall { suit, roll } => {
            if !(2..=12).contains(&roll) {
                return None;
            }
            Some((other_targets::suit(s, suit)?, u32::from(roll)))
        }
        Detach::BrushOff { suit, points } => {
            Some((other_targets::suit(s, suit)?, u32::from(points)))
        }
        _ => None,
    };
    let each = if let Detach::Jump { mp_used } = cause {
        u32::from(mp_used)
    } else {
        0
    };
    let applied = super::release(state, rider, host, landing, each)?;
    let u = &mut state.others[index];
    match cause {
        Detach::HostDestroyed => u.mobility.moved = false,
        Detach::Drowned | Detach::Captured => {
            u.alive = false;
            u.pose.hex = None;
        }
        _ => {}
    }
    if let Some((n, p)) = group {
        return hit(u, Impact::Direct(n), Packet::Normal, p);
    }
    if let Body::BattleArmor(s) = &u.body {
        u.doomed = super::survivors(s) == 0
    }
    Some(applied)
}
