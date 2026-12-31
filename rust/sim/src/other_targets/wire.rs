//! UNITS 1 target profile. Strict order also makes the complete snapshot a stable cache key.
use crate::{hex::Coord, unit::*, unit_wire::UnitWire};
use std::str::FromStr;
type Result<T> = std::result::Result<T, &'static str>;
struct Row<'a>(std::str::Split<'a, char>);
impl<'a> Row<'a> {
    fn raw(&mut self) -> Result<&'a str> {
        self.0.next().ok_or("short sheet row")
    }
    fn field(&mut self, key: &str) -> Result<&'a str> {
        let (k, v) = self.raw()?.split_once('=').ok_or("unnamed field")?;
        if k != key {
            return Err("wrong sheet field");
        }
        Ok(v)
    }
    fn num<T: FromStr>(&mut self, key: &str) -> Result<T> {
        self.field(key)?.parse().map_err(|_| "invalid sheet number")
    }
    fn flag(&mut self, key: &str) -> Result<bool> {
        match self.field(key)? {
            "0" => Ok(false),
            "1" => Ok(true),
            _ => Err("invalid sheet flag"),
        }
    }
    fn text(&mut self, key: &str) -> Result<String> {
        let s = self.field(key)?;
        if !s.is_ascii() || s.len() % 2 != 0 || s.len() > 8192 {
            return Err("invalid hex text");
        }
        let bytes = (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| "hex text"))
            .collect::<Result<Vec<_>>>()?;
        String::from_utf8(bytes).map_err(|_| "invalid sheet encoding")
    }
    fn equipment(&mut self) -> Result<EquipmentState> {
        Ok(EquipmentState {
            hits: self.num("hits")?,
            jammed: self.flag("jam")?,
            disabled: self.flag("disabled")?,
            destroyed: self.flag("dead")?,
            pending_destruction: self.flag("pending")?,
        })
    }
    fn section(&mut self) -> Result<Section> {
        let s = Section {
            max_armor: self.num("oa")?,
            armor: self.num("a")?,
            armor_type: self.num("type")?,
            max_internal: self.num("oi")?,
            internal: self.num("i")?,
            breached: self.flag("breach")?,
            burning: self.flag("fire")?,
            destroyed: self.flag("dead")?,
            pending_destruction: self.flag("pending")?,
            stabiliser_hit: self.flag("stab")?,
        };
        if s.armor > s.max_armor || s.internal > s.max_internal {
            return Err("overfilled section");
        }
        Ok(s)
    }
    fn vehicle(&mut self) -> Result<Vehicle> {
        let n: u8 = self.num("turrets")?;
        if n > 2 {
            return Err("turret count");
        }
        Ok(Vehicle {
            turret: (n > 0).then(Turret::default),
            turret2: (n == 2).then(Turret::default),
            motive: Motive {
                mp_loss: self.num("loss")?,
                check_modifier: self.num("penalty")?,
                minor: self.flag("minor")?,
                moderate: self.flag("moderate")?,
                heavy: self.flag("heavy")?,
                pending_immobilisation: self.flag("stopping")?,
                immobilised: self.flag("stopped")?,
            },
            crew: Crew {
                hits: self.num("hits")?,
                stunned_turns: self.num("stun")?,
                driver_hit: self.flag("driver")?,
                commander_hit: self.flag("commander")?,
                casualties: self.num("casualties")?,
                dead: self.flag("killed")?,
            },
            engine_hit: self.flag("engine")?,
            sensor_hits: self.num("sensors")?,
            hull_down: self.flag("hull")?,
            ..Vehicle::default()
        })
    }
    fn unit(&mut self, id: EntityId) -> Result<OtherUnit> {
        let kind = self.raw()?;
        let owner = self.num("owner")?;
        let team = self.num("team")?;
        let design = self.text("design")?;
        let mass_kg = self.num("kg")?;
        let gunnery = self.num("gun")?;
        let piloting = match self.field("pilot")? {
            "-" => None,
            n => Some(n.parse().map_err(|_| "piloting")?),
        };
        let x = self.num("x")?;
        let y = self.num("y")?;
        if x < 0 || y < 0 || design.is_empty() || team > 1 {
            return Err("invalid visible unit");
        }
        let pose = Pose {
            hex: Some(Coord::new(x, y)),
            facing: self.num("face")?,
            elevation: self.num("elev")?,
            height: self.num("height")?,
        };
        let mobility = Mobility {
            base_mp: self.num("base")?,
            current_mp: self.num("mp")?,
            jump_mp: self.num("jump")?,
            mode: match self.field("travel")? {
                "MOVE_NONE" => Travel::Stationary,
                "MOVE_JUMP" => Travel::Jump,
                "MOVE_WALK" | "MOVE_SUBMARINE_WALK" if kind == "ground" => Travel::Cruise,
                "MOVE_RUN" | "MOVE_SPRINT" | "MOVE_SKID" | "MOVE_SUBMARINE_RUN" if kind == "ground" => Travel::Flank,
                "MOVE_WALK" | "MOVE_SUBMARINE_WALK" => Travel::Walk,
                "MOVE_RUN" | "MOVE_SPRINT" | "MOVE_SKID" | "MOVE_SUBMARINE_RUN" => Travel::Run,
                "MOVE_VTOL_WALK" => Travel::VtolWalk,
                "MOVE_VTOL_RUN" | "MOVE_VTOL_SPRINT" => Travel::VtolRun,
                _ => return Err("movement type"),
            },
            mp_spent: self.num("spent")?,
            hexes_moved: self.num("delta")?,
            moved: self.flag("moved")?,
        };
        let body = match kind {
            "ground" => Body::Ground(
                match self.field("drive")? {
                    // Turrets that never move, ships and rail cars roll on the motive table as tracked vehicles do.
                    "TRACKED" | "NONE" | "NAVAL" | "SUBMARINE" | "RAIL" | "MAGLEV" => Drive::Tracked,
                    "HOVER" | "HYDROFOIL" | "WIGE" => Drive::Hover,
                    "WHEELED" => Drive::Wheeled,
                    _ => return Err("drive"),
                },
                self.vehicle()?,
            ),
            "vtol" => Body::Vtol(
                self.vehicle()?,
                Flight {
                    airborne: self.flag("air")?,
                    crashed_this_turn: self.0.clone().next() == Some("crashed1=1") && self.flag("crashed1")?,
                    ..Flight::default()
                },
            ),
            "ba" => {
                let n: usize = self.num("suits")?;
                if !(1..=6).contains(&n) {
                    return Err("invalid suit count");
                }
                Body::BattleArmor(Squad {
                    suits: vec![Suit::default(); n],
                    shooting_strength: self.num("strength")?,
                    anti_mek: self.flag("anti")?,
                    movement: self.text("movement")?,
                })
            }
            "infantry" => Body::Infantry(Platoon {
                initial_men: self.num("initial")?,
                men: self.num("men")?,
                shooting_strength: self.num("strength")?,
                armor: self.text("armor")?,
                damage_divisor: (self.num("num")?, self.num("den")?),
                mechanised: self.flag("mech")?,
                dug_in: self.num("dug")?,
                taking_cover: self.flag("cover")?,
            }),
            _ => return Err("unsupported target"),
        };
        Ok(OtherUnit {
            id,
            owner,
            team,
            design,
            mass_kg,
            gunnery,
            piloting,
            pose,
            mobility,
            body,
            alive: true,
            doomed: false,
            mounts: vec![],
            bins: vec![],
        })
    }
}

pub fn read(raw: &str, mek_ids: &[EntityId]) -> Result<MixedState> {
    let mut lines = raw.lines();
    let options = UnitWire::V1.read(lines.next())?.ok_or("missing UNITS")?;
    let mut state = MixedState {
        options,
        ..MixedState::default()
    };
    let mut remaining = (0usize, 0usize, 0usize);
    let mut next = 0;
    for line in lines {
        let mut row = Row(line.split('\t'));
        let tag = row.raw()?;
        let id = EntityId(row.raw()?.parse().map_err(|_| "bad unit id")?);
        if tag == "U1" {
            if remaining != (0, 0, 0) {
                return Err("missing sheet rows");
            }
            let u = row.unit(id)?;
            next = if matches!(u.body, Body::BattleArmor(_)) {
                1
            } else {
                0
            };
            let sections = (next..=7)
                .filter(|&i| u.body.location(i).is_some() && !matches!(u.body, Body::Infantry(_)))
                .count();
            remaining = (sections, row.num("weapons")?, row.num("bins")?);
            if remaining.1 > 1024 || remaining.2 > 1024 {
                return Err("sheet limit");
            }
            state.others.push(u);
        } else {
            let u = state
                .others
                .last_mut()
                .filter(|u| u.id == id)
                .ok_or("orphan sheet row")?;
            let key: u32 = row.raw()?.parse().map_err(|_| "invalid subkey")?;
            match tag {
                "L1" if remaining.0 > 0 && key == u32::from(next) => {
                    let loc = u.body.location(next).ok_or("location")?;
                    let section = row.section()?;
                    match (&mut u.body, loc) {
                        (Body::Ground(_, v) | Body::Vtol(v, _), Location::Body) => v.body = section,
                        (
                            Body::Ground(_, v) | Body::Vtol(v, _),
                            Location::Turret | Location::Turret2,
                        ) => {
                            let t = if loc == Location::Turret {
                                &mut v.turret
                            } else {
                                &mut v.turret2
                            };
                            *t = Some(Turret {
                                section,
                                facing: row.num("face")?,
                                locked: row.flag("lock")?,
                                jammed: row.flag("jam")?,
                            });
                        }
                        (Body::BattleArmor(s), Location::Suit(n)) => {
                            s.suits[n as usize - 1] = Suit {
                                section,
                                disabled_rounds: row.num("disabled")?,
                            };
                        }
                        (b, _) => *super::section_mut(b, loc).ok_or("missing section")? = section,
                    }
                    next += 1;
                    remaining.0 -= 1;
                }
                "W1" if remaining.0 == 0 && remaining.1 > 0 => {
                    let location = u.body.location(row.num("loc")?).ok_or("weapon location")?;
                    let design = row.text("design")?;
                    let mode = row.text("mode")?;
                    let mount_position = match row.field("mount")? {
                        "-" => None,
                        n => Some(n.parse().map_err(|_| "mount")?),
                    };
                    let suit_mask = row.num("mask")?;
                    let bin = match row.field("bin")? {
                        "-" => None,
                        n => Some(EquipmentId(n.parse().map_err(|_| "bin")?)),
                    };
                    u.mounts.push(Mount {
                        id: EquipmentId(key),
                        location,
                        design,
                        mode,
                        mount_position,
                        suit_mask,
                        bin,
                        spent: row.flag("spent")?,
                        fired: row.flag("fired")?,
                        state: row.equipment()?,
                    });
                    remaining.1 -= 1;
                }
                "B1" if remaining.0 == 0 && remaining.1 == 0 && remaining.2 > 0 => {
                    let index: i16 = row.num("loc")?;
                    let built_in = index == -1;
                    let location = if built_in {
                        if !row.flag("builtin")? {
                            return Err("unmarked integral ammo");
                        }
                        u.mounts.iter().find(|m| m.bin == Some(EquipmentId(key)))
                            .ok_or("unlinked integral ammo")?.location
                    } else {
                        u.body.location(u8::try_from(index).map_err(|_| "bin location")?)
                            .ok_or("bin location")?
                    };
                    u.bins.push(Bin {
                        id: EquipmentId(key),
                        built_in,
                        location,
                        design: row.text("design")?,
                        rounds: row.num("rounds")?,
                        state: row.equipment()?,
                    });
                    remaining.2 -= 1;
                }
                "A1" if remaining == (0, 0, 0)
                    && matches!(u.body, Body::BattleArmor(_) | Body::Infantry(_)) =>
                {
                    if row.field("kind")? != "swarm" {
                        return Err("unsupported link");
                    }
                    state.links.push(Attachment {
                        rider: id,
                        host: EntityId(i32::try_from(key).map_err(|_| "host id")?),
                        connection: Connection::Swarm,
                        since_round: row.num("round")?,
                        since_phase: row.text("phase")?,
                        exposure: vec![],
                        blocked: vec![],
                    });
                }
                _ => return Err("unsupported or misplaced sheet row"),
            }
        }
        if row.0.next().is_some() {
            return Err("trailing sheet field");
        }
    }
    if remaining != (0, 0, 0) || state.others.is_empty() {
        return Err("incomplete sheets");
    }
    state.validate(mek_ids)?;
    Ok(state)
}
