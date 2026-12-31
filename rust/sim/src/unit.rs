//! Shared sheet vocabulary for mixed positions. See docs/core-rulebook/UNIT_MODEL.md.
//! No legacy Mech, GameState or request grows when these types are compiled.
use crate::hex::Coord;
use crate::mech::Mech;

/// Server identity, independent of a compact Mek slot or a place in the turn list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntityId(pub i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EquipmentId(pub u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnitOptions {
    pub tacops_vehicle_effective: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Mek,
    Ground,
    Vtol,
    BattleArmor,
    Infantry,
}

#[derive(Clone, Copy)]
pub enum Unit<'a> {
    Mek(EntityId, &'a Mech),
    Other(&'a OtherUnit),
}

impl<'a> Unit<'a> {
    pub fn id(self) -> EntityId {
        match self {
            Self::Mek(id, _) => id,
            Self::Other(u) => u.id,
        }
    }

    pub fn kind(self) -> UnitKind {
        match self {
            Self::Mek(..) => UnitKind::Mek,
            Self::Other(u) => u.body.kind(),
        }
    }

    pub fn mek(self) -> Option<&'a Mech> {
        match self {
            Self::Mek(_, m) => Some(m),
            Self::Other(_) => None,
        }
    }

    pub fn team(self) -> u8 {
        match self {
            Self::Mek(_, m) => m.team,
            Self::Other(u) => u.team,
        }
    }

    pub fn hex(self) -> Option<Coord> {
        match self {
            Self::Mek(_, m) => Some(m.pos),
            Self::Other(u) => u.pose.hex,
        }
    }

    pub fn facing(self) -> u8 {
        match self {
            Self::Mek(_, m) => m.facing,
            Self::Other(u) => u.pose.facing,
        }
    }

    pub fn alive(self) -> bool {
        match self {
            Self::Mek(_, m) => m.alive,
            Self::Other(u) => u.alive,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pose {
    pub hex: Option<Coord>,
    pub facing: u8,
    /// Signed levels relative to the hex surface, including over water.
    pub elevation: i16,
    /// MegaMek height above occupied base. Zero is a real height.
    pub height: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drive {
    Tracked,
    Wheeled,
    Hover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Travel {
    Stationary,
    Walk,
    Run,
    Jump,
    Cruise,
    Flank,
    VtolWalk,
    VtolRun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mobility {
    pub base_mp: u16,
    pub current_mp: u16,
    pub jump_mp: u16,
    pub mode: Travel,
    pub mp_spent: u16,
    pub hexes_moved: u16,
    pub moved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherUnit {
    pub id: EntityId,
    pub owner: i32,
    pub team: u8,
    pub design: String,
    pub mass_kg: u32,
    pub gunnery: u8,
    pub piloting: Option<u8>,
    pub pose: Pose,
    pub mobility: Mobility,
    pub alive: bool,
    pub doomed: bool,
    pub mounts: Vec<Mount>,
    pub bins: Vec<Bin>,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Ground(Drive, Vehicle),
    Vtol(Vehicle, Flight),
    BattleArmor(Squad),
    Infantry(Platoon),
}

/// These are semantic names, never raw wire tags or offsets into Mech::armor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Mek { internal: u8, rear: bool },
    Body,
    Front,
    Right,
    Left,
    Rear,
    Turret,
    Turret2,
    Rotor,
    Squad,
    Suit(u8),
    Platoon,
}

impl Body {
    pub fn kind(&self) -> UnitKind {
        match self {
            Self::Ground(..) => UnitKind::Ground,
            Self::Vtol(..) => UnitKind::Vtol,
            Self::BattleArmor(_) => UnitKind::BattleArmor,
            Self::Infantry(_) => UnitKind::Infantry,
        }
    }

    pub fn vehicle(&self) -> Option<&Vehicle> {
        match self {
            Self::Ground(_, v) | Self::Vtol(v, _) => Some(v),
            _ => None,
        }
    }

    /// Resolve a server location against the actual sheet, including optional turrets.
    pub fn location(&self, index: u8) -> Option<Location> {
        use Location::*;
        match self {
            Self::BattleArmor(s) => match index {
                0 => Some(Squad),
                1..=6 if usize::from(index) <= s.suits.len() => Some(Suit(index)),
                _ => None,
            },
            Self::Infantry(_) => (index == 0).then_some(Platoon),
            Self::Ground(_, v) | Self::Vtol(v, _) => {
                let first = if matches!(self, Self::Vtol(..)) { 6 } else { 5 };
                match index {
                    0 => Some(Body),
                    1 => Some(Front),
                    2 => Some(Right),
                    3 => Some(Left),
                    4 => Some(Rear),
                    5 if first == 6 => Some(Rotor),
                    n if n == first => v.turret.as_ref().map(|_| Turret),
                    n if n == first + 1 => v.turret2.as_ref().map(|_| Turret2),
                    _ => None,
                }
            }
        }
    }

    pub fn section(&self, location: Location) -> Option<&Section> {
        match (self, location) {
            (Self::Vtol(_, flight), Location::Rotor) => Some(&flight.rotor),
            (Self::BattleArmor(s), Location::Suit(n @ 1..=6)) => {
                s.suits.get(usize::from(n - 1)).map(|s| &s.section)
            }
            _ => {
                let v = self.vehicle()?;
                Some(match location {
                    Location::Body => &v.body,
                    Location::Front => &v.front,
                    Location::Right => &v.right,
                    Location::Left => &v.left,
                    Location::Rear => &v.rear,
                    Location::Turret => &v.turret.as_ref()?.section,
                    Location::Turret2 => &v.turret2.as_ref()?.section,
                    _ => return None,
                })
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    pub max_armor: u16,
    pub armor: u16,
    pub armor_type: u16,
    pub max_internal: u16,
    pub internal: u16,
    pub breached: bool,
    pub burning: bool,
    pub destroyed: bool,
    pub pending_destruction: bool,
    pub stabiliser_hit: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turret {
    pub section: Section,
    pub facing: u8,
    pub locked: bool,
    pub jammed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Motive {
    pub mp_loss: u16,
    pub check_modifier: i16,
    pub minor: bool,
    pub moderate: bool,
    pub heavy: bool,
    pub pending_immobilisation: bool,
    pub immobilised: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crew {
    pub hits: u8,
    pub stunned_turns: u16,
    pub driver_hit: bool,
    pub commander_hit: bool,
    pub casualties: u16,
    pub dead: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vehicle {
    pub body: Section,
    pub front: Section,
    pub right: Section,
    pub left: Section,
    pub rear: Section,
    pub turret: Option<Turret>,
    pub turret2: Option<Turret>,
    pub motive: Motive,
    pub crew: Crew,
    pub engine_hit: bool,
    pub sensor_hits: u8,
    pub hull_down: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flight {
    pub rotor: Section,
    pub airborne: bool,
    pub pending_crash: bool,
    pub crashed_this_turn: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suit {
    pub section: Section,
    pub disabled_rounds: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Squad {
    /// Never compact on a casualty. Index zero describes trooper one.
    pub suits: Vec<Suit>,
    pub shooting_strength: u8,
    pub anti_mek: bool,
    pub movement: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Platoon {
    pub initial_men: u16,
    pub men: u16,
    pub shooting_strength: u16,
    pub armor: String,
    pub damage_divisor: (u32, u32),
    pub mechanised: bool,
    pub dug_in: u8,
    pub taking_cover: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EquipmentState {
    pub hits: u8,
    pub jammed: bool,
    pub disabled: bool,
    pub destroyed: bool,
    pub pending_destruction: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    pub id: EquipmentId,
    pub design: String,
    pub location: Location,
    pub mount_position: Option<u8>,
    pub suit_mask: u8,
    pub mode: String,
    pub bin: Option<EquipmentId>,
    pub spent: bool,
    pub fired: bool,
    pub state: EquipmentState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bin {
    /// LOC_NONE ammunition is integral to its unique launcher. Location is the
    /// launcher's section for attribution only, never an independent ammo slot.
    pub built_in: bool,
    pub id: EquipmentId,
    pub design: String,
    pub location: Location,
    pub rounds: u32,
    pub state: EquipmentState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Bay(u32),
    Grips(u32),
    Clamps(u32),
    Swarm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub rider: EntityId,
    pub host: EntityId,
    pub connection: Connection,
    pub since_round: u32,
    pub since_phase: String,
    /// Host location and exposed suit mask.
    pub exposure: Vec<(Location, u8)>,
    pub blocked: Vec<EquipmentId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MixedState {
    pub options: UnitOptions,
    pub others: Vec<OtherUnit>,
    pub links: Vec<Attachment>,
}

impl MixedState {
    pub fn attachment(&self, rider: EntityId) -> Option<&Attachment> {
        self.links.iter().find(|link| link.rider == rider)
    }

    /// Structural check after reading all rows. Legality and capacity belong to the lanes.
    pub fn validate(&self, mek_ids: &[EntityId]) -> Result<(), &'static str> {
        // These are server IDs, never indices into the fixed-size Mek simulator.
        let mut ids = std::collections::HashSet::new();
        for id in mek_ids
            .iter()
            .copied()
            .chain(self.others.iter().map(|u| u.id))
        {
            if id.0 < 0 || !ids.insert(id) {
                return Err("invalid or duplicate unit id");
            }
        }
        for u in &self.others {
            if u.pose.facing >= 6 {
                return Err("invalid facing");
            }
            let mask = match &u.body {
                Body::BattleArmor(s) => {
                    if !(1..=6).contains(&s.suits.len())
                        || usize::from(s.shooting_strength) > s.suits.len()
                    {
                        return Err("invalid squad size or strength");
                    }
                    (1u8 << s.suits.len()) - 1
                }
                Body::Infantry(p)
                    if p.men > p.initial_men
                        || p.shooting_strength > p.initial_men
                        || p.damage_divisor.0 == 0
                        || p.damage_divisor.1 == 0 =>
                {
                    return Err("invalid platoon")
                }
                _ => 0,
            };
            if let Some(v) = u.body.vehicle() {
                if v.turret2.is_some() && v.turret.is_none()
                    || [&v.turret, &v.turret2]
                        .into_iter()
                        .flatten()
                        .any(|t| t.facing >= 6)
                {
                    return Err("invalid turret");
                }
            }
            let mut equipment = Vec::new();
            for (id, loc) in u
                .bins
                .iter()
                .map(|b| (b.id, b.location))
                .chain(u.mounts.iter().map(|m| (m.id, m.location)))
            {
                if equipment.contains(&id) || !(0..=7).any(|n| u.body.location(n) == Some(loc)) {
                    return Err("duplicate equipment or invalid location");
                }
                equipment.push(id);
            }
            for b in u.bins.iter().filter(|b| b.built_in) {
                let mut links=u.mounts.iter().filter(|m| m.bin==Some(b.id));
                if links.next().map(|m|m.location)!=Some(b.location) || links.next().is_some() {
                    return Err("built-in bin needs one matching launcher");
                }
            }
            for m in &u.mounts {
                if m.suit_mask & !mask != 0
                    || m.bin.is_some_and(|id| !u.bins.iter().any(|b| b.id == id))
                {
                    return Err("invalid suit mask or bin reference");
                }
            }
        }
        for (i, link) in self.links.iter().enumerate() {
            if !ids.contains(&link.rider) || !ids.contains(&link.host) {
                return Err("unresolved attachment");
            }
            if self.links[..i].iter().any(|l| l.rider == link.rider) {
                return Err("multiple hosts");
            }
            let mut id = link.host;
            for _ in 0..ids.len() {
                if id == link.rider {
                    return Err("attachment cycle");
                }
                let Some(next) = self.attachment(id) else {
                    break;
                };
                id = next.host;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turret_and_rotor_indices_do_not_alias() {
        let mut vehicle = Vehicle::default();
        let ground = Body::Ground(Drive::Tracked, vehicle.clone());
        assert_eq!(ground.location(5), None);
        vehicle.turret = Some(Turret::default());
        vehicle.turret2 = Some(Turret::default());
        let ground = Body::Ground(Drive::Hover, vehicle.clone());
        let air = Body::Vtol(vehicle, Flight::default());
        assert_eq!(ground.location(5), Some(Location::Turret));
        assert_eq!(ground.location(6), Some(Location::Turret2));
        assert_eq!(ground.location(7), None);
        assert_eq!(air.location(5), Some(Location::Rotor));
        assert_eq!(air.location(6), Some(Location::Turret));
        assert_eq!(air.location(7), Some(Location::Turret2));
        assert!(air.section(Location::Rotor).is_some());
        assert!(ground.section(Location::Rotor).is_none());
    }

    #[test]
    fn suit_numbers_survive_casualties() {
        let mut suits = vec![Suit::default(); 4];
        suits[0].section.destroyed = true;
        suits[1].section.armor = 7;
        let ba = Body::BattleArmor(Squad {
            suits,
            shooting_strength: 4,
            anti_mek: true,
            movement: "jump".into(),
        });
        assert_eq!(ba.location(0), Some(Location::Squad));
        assert_eq!(ba.location(5), None);
        assert!(ba.section(Location::Suit(0)).is_none());
        assert_eq!(ba.section(ba.location(2).unwrap()).unwrap().armor, 7);
    }

    #[test]
    fn links_use_full_ids_and_are_local_to_the_branch() {
        let ids = [EntityId(1), EntityId(257)];
        let mut state = MixedState::default();
        assert!(state.validate(&[ids[0], ids[0]]).is_err());
        state.links.push(Attachment {
            rider: ids[1],
            host: ids[0],
            connection: Connection::Swarm,
            since_round: 2,
            since_phase: "physical".into(),
            exposure: vec![],
            blocked: vec![],
        });
        assert!(state.validate(&ids[..1]).is_err());
        assert!(state.validate(&ids).is_ok());
        let mut branch = state.clone();
        branch.links.push(branch.links[0].clone());
        assert!(branch.validate(&ids).is_err());
        branch.links[1].rider = ids[0];
        branch.links[1].host = ids[1];
        assert_eq!(branch.validate(&ids), Err("attachment cycle"));
        assert_eq!(state.links.len(), 1);
    }

    #[test]
    fn mek_view_borrows_existing_sheet() {
        let m = Mech::new_empty(
            1,
            0,
            0,
            "test",
            50,
            0,
            false,
            crate::mech::EngineType::Standard,
            false,
            5,
            0,
            10,
            [0; 11],
            [true; 2],
            [true; 2],
        );
        let u = Unit::Mek(EntityId(501), &m);
        assert_eq!(u.id(), EntityId(501));
        assert_eq!(u.kind(), UnitKind::Mek);
        assert!(std::ptr::eq(u.mek().unwrap(), &m));
        assert_eq!(u.hex(), Some(m.pos));
        assert_eq!(u.team(), m.team);
        assert_eq!(u.facing(), m.facing);
        assert_eq!(u.alive(), m.alive);
    }
}
