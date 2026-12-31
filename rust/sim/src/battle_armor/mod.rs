//! Full-sheet squad actions. The server supplies the legal menu and the dice.
//! Incoming shot and area packets use other_targets so the two seats agree.
pub mod design;
pub mod orders;
pub mod resolve;
pub mod riding;
use crate::{other_targets, unit::*};

pub fn survivors(s: &Squad) -> u8 {
    (1..=6)
        .filter_map(|i| other_targets::suit(s, i))
        .fold(0, |m, n| m | (1 << (n - 1)))
}

/// BattleArmor.applyDamage. Dead suits keep their location numbers. Losses in
/// this phase affect hit allocation immediately and shooting at the boundary.
pub fn settle(state: &mut MixedState) {
    for u in &mut state.others {
        let Body::BattleArmor(s) = &mut u.body else {
            continue;
        };
        for suit in &mut s.suits {
            let a = &mut suit.section;
            if a.pending_destruction || a.internal == 0 {
                a.pending_destruction = false;
                a.destroyed = true;
                a.internal = 0;
                a.armor = 0;
            }
        }
        let live = survivors(s);
        s.shooting_strength = s
            .suits
            .iter()
            .enumerate()
            .filter(|(i, t)| live & (1 << i) != 0 && t.disabled_rounds == 0)
            .count() as u8;
        for w in &mut u.mounts {
            if w.suit_mask != 0 && w.suit_mask & live == 0 {
                w.state.destroyed = true;
            }
        }
        if live == 0 || u.doomed {
            u.alive = false;
            u.doomed = false;
            u.pose.hex = None;
            state.links.retain(|a| a.rider != u.id && a.host != u.id);
        }
    }
}

/// WeaponHandler.calcHits, ordinary squad guns only. Support and individual
/// mounts roll one attack. Missile launchers have their own rack calculation.
pub fn gun_hits(s: &Squad, location: Location, support: bool, roll: i32) -> Option<u8> {
    if !(2..=12).contains(&roll) {
        return None;
    }
    match location {
        Location::Squad if s.shooting_strength == 0 => Some(0),
        Location::Squad if support => Some(u8::from(survivors(s) & 1 != 0)),
        Location::Squad if s.shooting_strength == 1 => Some(1),
        Location::Squad if s.shooting_strength <= 6 => {
            Some(crate::mech::cluster_hits(s.shooting_strength, roll))
        }
        Location::Suit(n) if (1..=s.suits.len() as u8).contains(&n) => {
            Some(u8::from(!s.suits[n as usize - 1].section.destroyed))
        }
        _ => None,
    }
}

/// Compute base only. Effective distance, assault claws, target posture and
/// shared anti-Mek modifiers are applied by the legal menu, never twice.
pub fn anti_base(s: &Squad, pilot: u8, swarm: bool) -> Option<u16> {
    let n = s.shooting_strength;
    if !s.anti_mek || !(1..=6).contains(&n) {
        return None;
    }
    let penalty = if swarm {
        if n >= 4 {
            2
        } else {
            5
        }
    } else {
        [0, 7, 5, 2, 0, 0, 0][n as usize]
    };
    Some(u16::from(pilot) + penalty)
}

#[derive(Debug, PartialEq)]
pub struct LegHit {
    pub right: bool,
    pub points: u16,
    pub critical_modifier: i8,
}

/// LegAttackHandler redirects an absent leg and calls criticalEntity even
/// if armour stopped all damage. The caller resolves the Mek hit and critical.
pub fn leg_hit(
    right: bool,
    missing: bool,
    hardened_at_destination: bool,
    size: u8,
    claws: u8,
    booster: bool,
    implant: bool,
    tro: bool,
) -> LegHit {
    LegHit {
        right: right ^ missing,
        points: 4
            + u16::from(claws)
            + u16::from(size) * (2 * u16::from(booster) + u16::from(implant)),
        critical_modifier: i8::from(tro) - 2 * i8::from(hardened_at_destination),
    }
}

/// Resolve a successful SwarmAttackHandler after earlier declarations. A
/// destroyed host or a second squad arriving first cancels this attachment.
pub fn attach(state: &mut MixedState, rider: EntityId, host: Unit<'_>, round: u32) -> bool {
    if !host.alive()
        || matches!(host, Unit::Other(h) if h.doomed)
        || host.id() == rider
        || host.hex().is_none()
        || !matches!(host.kind(), UnitKind::Mek | UnitKind::Ground)
        || state
            .links
            .iter()
            .any(|l| l.rider == rider || (l.host == host.id() && l.connection == Connection::Swarm))
    {
        return false;
    }
    let Some(u) = state.others.iter().find(|u| u.id == rider) else {
        return false;
    };
    if !u.alive
        || u.doomed
        || u.team == host.team()
        || u.pose.hex != host.hex()
        || !matches!(&u.body,Body::BattleArmor(s) if s.anti_mek && s.shooting_strength>0)
    {
        return false;
    }
    state.links.push(Attachment {
        rider,
        host: host.id(),
        connection: Connection::Swarm,
        since_round: round,
        since_phase: "FIRING".into(),
        blocked: vec![],
        exposure: vec![],
    });
    true
}

pub fn follow(state: &mut MixedState, host: EntityId, hex: crate::hex::Coord, elevation: i16) {
    for link in &state.links {
        if link.host == host && link.connection == Connection::Swarm {
            if let Some(u) = state.others.iter_mut().find(|u| u.id == link.rider) {
                u.pose.hex = Some(hex);
                u.pose.elevation = elevation;
            }
        }
    }
}

/// Voluntary release has no damage. For forced release the host resolver
/// supplies the actual per-trooper packet after the dislodgement roll.
fn release(
    state: &mut MixedState,
    rider: EntityId,
    host: EntityId,
    drop: Pose,
    points: u32,
) -> Option<u32> {
    let index = state
        .links
        .iter()
        .position(|a| a.rider == rider && a.host == host && a.connection == Connection::Swarm)?;
    let u = state.others.iter_mut().find(|u| u.id == rider)?;
    let Body::BattleArmor(s) = &mut u.body else {
        return None;
    };
    state.links.remove(index);
    u.pose = drop;
    u.mobility.moved = true;
    Some(other_targets::area_ba(s, points))
}

#[cfg(test)]
mod tests {
    use super::*;
    pub fn squad() -> Squad {
        let section = Section {
            max_armor: 4,
            armor: 4,
            internal: 1,
            max_internal: 1,
            ..Default::default()
        };
        Squad {
            suits: vec![
                Suit {
                    section,
                    disabled_rounds: 0
                };
                4
            ],
            shooting_strength: 4,
            anti_mek: true,
            movement: "INF_JUMP".into(),
        }
    }
    #[test]
    fn no_transfer_and_phase_strength() {
        let mut b = Body::BattleArmor(squad());
        assert_eq!(
            other_targets::damage(&mut b, Location::Suit(2), 30, false),
            Some(5)
        );
        let Body::BattleArmor(s) = &mut b else {
            unreachable!()
        };
        assert_eq!(survivors(s), 0b1101);
        assert_eq!(gun_hits(s, Location::Squad, false, 12), Some(4));
        assert_eq!(gun_hits(s, Location::Squad, true, 12), Some(1));
        assert_eq!(other_targets::area_ba(s, 4), 12);
        assert_eq!(survivors(s), 0b1101);
        assert_eq!(other_targets::area_ba(s, 1), 3);
        assert_eq!(survivors(s), 0);
    }
    #[test]
    fn anti_mek() {
        let mut s = squad();
        for (n, leg, swarm) in [(1, 12, 10), (2, 10, 10), (3, 7, 10), (4, 5, 7)] {
            s.shooting_strength = n;
            assert_eq!(anti_base(&s, 5, false), Some(leg));
            assert_eq!(anti_base(&s, 5, true), Some(swarm));
        }
        assert_eq!(
            leg_hit(true, true, true, 4, 1, true, false, false),
            LegHit {
                right: false,
                points: 13,
                critical_modifier: -2
            }
        );
    }
}
