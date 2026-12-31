use crate::blk::Blk;
use crate::unit::*;

#[derive(Debug)]
pub struct Design<'a> {
    pub chassis: &'a str,
    pub model: &'a str,
    pub tech: &'a str,
    pub kg: u32,
    pub cruise: u16,
    pub engine: u16,
    pub extra_seats: u16,
    pub trailer: bool,
    pub no_controls: bool,
    pub body: Body,
    /// BLKTankFile load order. Keep mount suffixes for the equipment resolver.
    pub equipment: Vec<(Location, &'a str)>,
}

/// The live actor uses the server's resolved equipment, bin links and crew (Compute.getFullCrewSize).
/// Do not guess at alias matches, implicit CASE, ammo capacities, drone or specialist crew from names.
pub fn read<'a>(b: &Blk<'a>) -> Result<Design<'a>, String> {
    let flight = b.one("unittype")?.eq_ignore_ascii_case("vtol");
    if !flight && !b.one("unittype")?.eq_ignore_ascii_case("tank") {
        return Err("not a combat tank".into());
    }
    let (drive, limit) = if flight {
        if !b.one("motion_type")?.eq_ignore_ascii_case("vtol") {
            return Err("invalid VTOL drive".into());
        }
        // BLKVTOLFile uses five or six faces even on heavier designs.
        (None, u16::MAX)
    } else {
        match &*b.one("motion_type")?.to_ascii_lowercase() {
            "tracked" => (Some(Drive::Tracked), 100),
            "wheeled" => (Some(Drive::Wheeled), 80),
            "hover" => (Some(Drive::Hover), 50),
            _ => return Err("other movement".into()),
        }
    };
    let tons: f64 = b.one("tonnage")?.parse().map_err(|_| "invalid mass")?;
    if !(tons > 0. && tons.is_finite()) {
        return Err("invalid mass".into());
    }
    if tons > limit as f64 {
        return Err("extra hull faces".into());
    }
    let kg = (tons * 1000.).round() as u32;
    let internal = kg.div_ceil(10000) as u16;
    let optional = |key| {
        if b.get(key).is_some() {
            b.number(key)
        } else {
            Ok(0)
        }
    };
    let armor_type = optional("armor_type")?;
    let sections: Vec<_> = b
        .get("armor")
        .ok_or("missing armor")?
        .iter()
        .map(|a| {
            let armor = a.parse().map_err(|_| "invalid armor")?;
            Ok::<_, String>(Section {
                armor,
                max_armor: armor,
                internal,
                max_internal: internal,
                armor_type,
                ..Section::default()
            })
        })
        .collect::<Result<_, _>>()?;
    if !((4 + usize::from(flight))..=6).contains(&sections.len()) {
        return Err("wrong armor count".into());
    }
    let turret = |i: usize| {
        sections.get(i).map(|s| Turret {
            section: s.clone(),
            ..Turret::default()
        })
    };
    let v = Vehicle {
        front: sections[0].clone(),
        right: sections[1].clone(),
        left: sections[2].clone(),
        rear: sections[3].clone(),
        turret: turret(if flight { 5 } else { 4 }),
        turret2: if flight { None } else { turret(5) },
        ..Vehicle::default()
    };
    let mut equipment = Vec::new();
    use Location::{Body as Hull, Front, Left, Rear, Right, Turret as Primary, Turret2};
    for (loc, name, allowed) in [
        (Front, "front", true),
        (Right, "right", true),
        (Left, "left", true),
        (Rear, "rear", true),
        (Hull, "body", flight),
        (Location::Rotor, "rotor", flight),
        (Primary, "turret", sections.len() == 5 + usize::from(flight)),
        (Primary, "rear turret", !flight && sections.len() == 6),
        (Turret2, "front turret", !flight && sections.len() == 6),
        (Hull, "body", !flight),
    ] {
        if loc == Hull && !allowed {
            continue;
        }
        let items = b.get(&format!("{name} equipment")).unwrap_or_default();
        if !allowed && !items.is_empty() {
            return Err("mount on absent turret".into());
        }
        equipment.extend(items.iter().map(|&item| (loc, item)));
    }
    Ok(Design {
        chassis: b.one("name")?,
        model: match b.get("model") {
            None | Some([]) => "",
            _ => b.one("model")?,
        },
        tech: b.one("type")?,
        kg,
        cruise: b.number("cruiseMP")?,
        engine: optional("engine_type")?,
        extra_seats: optional("extra_seats")?,
        trailer: b.get("trailer").is_some(),
        no_controls: b.get("hasnocontrolsystems").is_some(),
        body: match drive {
            Some(d) => Body::Ground(d, v),
            None => Body::Vtol(
                v,
                Flight {
                    rotor: sections[4].clone(),
                    ..Flight::default()
                },
            ),
        },
        equipment,
    })
}
