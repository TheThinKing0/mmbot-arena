//! BLKBattleArmorFile order. File names are aliases, never server equipment IDs.
//! Live loadout, burden, clamps and anti-Mek attacks come from the resolved Java sheet.
use crate::blk::Blk;
use crate::unit::{Location, Section, Squad, Suit};

#[derive(Debug, PartialEq)]
pub struct Item<'a> {
    pub name: &'a str,
    pub location: Location,
    pub position: Option<u8>,
    pub dwp: bool,
    pub ap: bool,
    pub support: bool,
    pub shots: Option<u16>,
    pub size: Option<f64>,
}

impl<'a> Item<'a> {
    fn read(line: &'a str, location: Location) -> Result<Self, String> {
        let mut tokens = line.split(':');
        let name = tokens.next().unwrap_or_default().trim();
        if name.is_empty() {
            return Err("empty equipment name".into());
        }
        let mut item = Self {
            name,
            location,
            position: None,
            dwp: false,
            ap: false,
            support: false,
            shots: None,
            size: None,
        };
        while let Some(tag) = tokens.next() {
            match tag {
                "Body" | "RA" | "LA" | "TU" if item.position.is_none() => {
                    item.position = Some(match tag {
                        "Body" => 0,
                        "RA" => 1,
                        "LA" => 2,
                        _ => 3,
                    })
                }
                "DWP" if !item.dwp => item.dwp = true,
                "APM" if !item.ap => item.ap = true,
                "SSWM" if !item.support => item.support = true,
                "SIZE" if item.size.is_none() => {
                    item.size = Some(
                        tokens
                            .next()
                            .and_then(|s| s.parse::<f64>().ok())
                            .filter(|v| v.is_finite() && *v > 0.)
                            .ok_or("bad size")?,
                    )
                }
                t if t.starts_with("Shots") && item.shots.is_none() => {
                    item.shots = Some(
                        t[5..]
                            .strip_suffix('#')
                            .and_then(|s| s.parse().ok())
                            .filter(|n| *n > 0)
                            .ok_or("bad shots")?,
                    )
                }
                _ => return Err(format!("unexpected BA mount suffix {tag}")),
            }
        }
        Ok(item)
    }
}

#[derive(Debug)]
pub struct Design<'a> {
    pub name: &'a str,
    pub model: &'a str,
    pub tech: &'a str,
    pub movement: &'a str,
    pub walk: u16,
    pub jump: u16,
    pub weight_class: u16,
    pub quad: bool,
    pub exoskeleton: bool,
    pub turret: Option<&'a str>,
    pub suits: Vec<Suit>,
    pub items: Vec<Item<'a>>,
    pub slotless: &'a [&'a str],
}

impl Design<'_> {
    pub fn squad(&self, resolved_anti_mek: bool) -> Squad {
        Squad {
            suits: self.suits.clone(),
            shooting_strength: self.suits.len() as u8,
            anti_mek: resolved_anti_mek,
            movement: self.movement.to_owned(),
        }
    }
    pub fn ground(&self) -> bool {
        matches!(self.movement, "Jump" | "Leg")
    }
    pub fn anti_mek_slots(&self, position: u8) -> u8 {
        match position {
            1 | 2 => 1,
            0 | 3 if self.quad => 4,
            0 | 3 => 2,
            _ => 0,
        }
    }
    pub fn ap_slots(&self, position: u8, has_anti_mek_gun: bool) -> u8 {
        match position {
            1 | 2 => 2 - u8::from(has_anti_mek_gun),
            0 if self.quad => 4,
            0 => 2,
            _ => 0,
        }
    }
}

pub fn read<'a>(b: &'a Blk<'a>) -> Result<Design<'a>, String> {
    if !b.one("unittype")?.eq_ignore_ascii_case("BattleArmor") {
        return Err("not Battle Armor".into());
    }
    let count = b.number("trooper count")?;
    let weight_class = b.number("weightclass")?;
    if !(1..=6).contains(&count) || weight_class > 4 {
        return Err("bad suit count or class".into());
    }
    let quad = match b.one("chassis")?.to_ascii_lowercase().as_str() {
        "biped" => false,
        "quad" => true,
        _ => return Err("bad chassis".into()),
    };
    let movement = match b.one("motion_type")?.to_ascii_lowercase().as_str() {
        "leg" => "Leg",
        "jump" => "Jump",
        "vtol" => "VTOL",
        "umu" => "UMU",
        _ => return Err("bad movement".into()),
    };
    let armor = b.number("armor")?;
    let section = Section {
        armor,
        max_armor: armor,
        armor_type: b.number("armor_type")?,
        internal: 1,
        max_internal: 1,
        ..Default::default()
    };
    let mut items = Vec::new();
    if b.get("point equipment").is_some() && b.get("squad equipment").is_some() {
        return Err("two squad blocks".into());
    }
    for &line in b
        .get("point equipment")
        .or_else(|| b.get("squad equipment"))
        .unwrap_or_default()
    {
        items.push(Item::read(line, Location::Squad)?);
    }
    for n in 1..=6 {
        for &line in b.get(&format!("trooper {n} equipment")).unwrap_or_default() {
            if n > count {
                return Err("equipment on absent suit".into());
            }
            items.push(Item::read(line, Location::Suit(n as u8))?);
        }
    }
    Ok(Design {
        name: b.one("name")?,
        model: b
            .get("model")
            .and_then(|v| v.first())
            .copied()
            .unwrap_or(""),
        tech: b.one("type")?,
        movement,
        walk: b.number("cruisemp")?,
        jump: if b.get("jumpingmp").is_some() {
            b.number("jumpingmp")?
        } else {
            0
        },
        weight_class,
        quad,
        exoskeleton: b
            .get("exoskeleton")
            .is_some_and(|s| s.len() == 1 && s[0].eq_ignore_ascii_case("true")),
        turret: b.get("turret").map(|_| b.one("turret")).transpose()?,
        suits: vec![
            Suit {
                section,
                disabled_rounds: 0
            };
            count as usize
        ],
        items,
        slotless: b.get("slotless_equipment").unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mounts_and_bins() {
        let m = Item::read("Launcher:RA:SSWM:DWP", Location::Squad).unwrap();
        assert!(m.support && m.dwp && m.position == Some(1));
        assert_eq!(
            Item::read("Ammo:Body:Shots4#", Location::Suit(4))
                .unwrap()
                .shots,
            Some(4)
        );
        for bad in ["X:RA:LA", "Ammo:Shots0#", "X:SIZE:NaN", "X:arm"] {
            assert!(Item::read(bad, Location::Squad).is_err());
        }
    }
}
