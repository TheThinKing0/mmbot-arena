//! Reads the structures of a `.board` file: class, kind, levels and bridges (Core pp.53, 130-131). Only under the switch
//! `STRUCTURES`: without it the reader does nothing, and the board is read as release 0.1.3 reads it.
use crate::bld6::{BRIDGE, CASTLE_BRIAN, CIVILIAN, HARDENED, HEAVY, LIGHT, MEDIUM, STANDARD, WALL};
use crate::equipment_switches::{EquipmentSwitches, STRUCTURES};
use crate::hex::{opposite_facing, Board, Coord, Hex};
use crate::x6::{Bld, Span};

/// The terrain names that `Loader::token` takes under `STRUCTURES`, for a program that checks a board file before it reads it.
pub const TOKENS: [&str; 12] = ["building", "bldg_elev", "bldg_cf", "bldg_core_class", "bldg_class", "bridge", "bridge_elev", "bridge_cf",
    "bldg_armor", "bldg_basement_type", "bldg_base_collapsed", "bldg_fluff"];

/// The structure tokens of one hex, as written.
#[derive(Default)]
struct Tokens {
    building: Option<i32>,
    levels: Option<i32>,
    factor: Option<i32>,
    marker: i32,
    shape: i32,
    /// Type and exits; no exits means every neighbouring bridge hex.
    bridge: Option<(i32, Option<u8>)>,
    deck: Option<i32>,
}

pub struct Loader {
    on: bool,
    now: Tokens,
    bridges: Vec<(Coord, Option<u8>)>,
    /// The records met, written by `finish`: the first of them makes the board's table.
    found: Vec<(Coord, Bld)>,
}

/// Ruling C13: a board wall has no class, so its construction factor decides.
pub fn wall_class(factor: i32) -> u8 {
    match factor {
        ..=15 => LIGHT,
        16..=40 => MEDIUM,
        41..=90 => HEAVY,
        _ => HARDENED,
    }
}

/// Ruling C12: types 1 to 4 are Light to Hardened, the marker makes one civilian or a Castle Brian.
pub fn building_class(kind: i32, marker: i32) -> Option<u8> {
    match (kind, marker) {
        (1..=4, 0) => Some(kind as u8 + 1),
        (1..=4, 1) => Some(CIVILIAN),
        (1..=4, 2) => Some(CASTLE_BRIAN),
        _ => None,
    }
}

/// BLD-N4: a bridge's class is its type value, Medium if undefined (Core p.53). A type above 4 names no class: Medium too.
pub fn bridge_class(kind: i32) -> u8 {
    match kind {
        1..=4 => kind as u8 + 1,
        _ => MEDIUM,
    }
}

impl Loader {
    pub fn new(switches: EquipmentSwitches) -> Self {
        Self { on: switches.on(STRUCTURES), now: Tokens::default(), bridges: Vec::new(), found: Vec::new() }
    }

    pub fn token(&mut self, token: &str) -> Result<(), String> {
        if !self.on {
            return Ok(());
        }
        let mut f = token.split(':');
        let name = f.next().unwrap_or("");
        if !["building", "bldg", "bridge", "fuel_tank"].iter().any(|p| name.starts_with(p)) {
            return Ok(());
        }
        let bad = || format!("structure token {token}");
        let value: i32 = f.next().unwrap_or("").parse().map_err(|_| bad())?;
        let exits = f.next().map(|x| x.parse::<u8>().map_err(|_| bad())).transpose()?;
        let t = &mut self.now;
        match name {
            "building" => t.building = Some(value),
            "bldg_elev" => t.levels = Some(value),
            "bldg_cf" => t.factor = Some(value),
            "bldg_core_class" => t.marker = value,
            "bldg_class" => t.shape = value,
            "bridge" => t.bridge = Some((value, exits)),
            "bridge_elev" => t.deck = Some(value),
            // Core has no basements, no armour and no construction factor (pp.130-137).
            "bldg_armor" | "bldg_basement_type" | "bldg_base_collapsed" | "bldg_fluff" | "bridge_cf" => {}
            _ => return Err(format!("{} is not played", bad())),
        }
        Ok(())
    }

    /// The hex's other terrain is already in `h`.
    pub fn hex(&mut self, c: Coord, h: &mut Hex) -> Result<(), String> {
        let t = std::mem::take(&mut self.now);
        if t.building.is_none() && t.bridge.is_none() {
            return Ok(());
        }
        let level = |v: Option<i32>, low: i32, what: &str| match v {
            Some(v) if (low..=60).contains(&v) => Ok(v as u8),
            Some(v) => Err(format!("{what} {v}")),
            None => Err(format!("no {what}")),
        };
        if let Some(kind) = t.building {
            if t.bridge.is_some() {
                return Err("a building and a bridge in one hex".into());
            }
            if h.water > 0 || h.ice.is_some() {
                return Err("a building in water or on ice".into());
            }
            // BLD-N5 (owner, 22 Dec): MegaMek's hangar (1) and fortress (2) are the Core building of their type. A gun
            // emplacement (3) is a Turret hex, which is a wall (Core p.131).
            if !(0..=3).contains(&t.shape) {
                return Err(format!("building shape {} is not played", t.shape));
            }
            let levels = level(t.levels, 1, "building level")?;
            let (class, kind) = if kind == 5 {
                (wall_class(t.factor.ok_or("a wall without construction factor")?), WALL)
            } else {
                let class = building_class(kind, t.marker);
                (class.ok_or_else(|| format!("building type {kind} with marker {}", t.marker))?, if t.shape == 3 { WALL } else { STANDARD })
            };
            self.found.push((c, Bld { class, kind, levels, ..Bld::default() }));
        } else if let Some((kind, exits)) = t.bridge {
            let class = bridge_class(kind);
            let deck = level(t.deck, 0, "bridge level")?;
            // Core p.53: a bridge crosses water or lower ground; on the ground itself it is a road.
            if deck == 0 && h.water == 0 && h.ice.is_none() {
                h.road = true;
                return Ok(());
            }
            self.found.push((c, Bld { class, kind: BRIDGE, deck, exits: exits.unwrap_or(0) & 63, ..Bld::default() }));
            self.bridges.push((c, exits));
        }
        Ok(())
    }

    /// Joins the bridge hexes that lead into each other.
    pub fn finish(self, board: &mut Board) -> Result<(), String> {
        for &(c, b) in &self.found {
            *board.bld_mut(c) = b;
        }
        let at = |c: Coord| self.bridges.iter().position(|b| b.0 == c);
        let leads = |i: usize, dir: u8| self.bridges[i].1.is_none_or(|e| e >> dir & 1 == 1);
        let mut seen = vec![false; self.bridges.len()];
        for first in 0..seen.len() {
            if seen[first] {
                continue;
            }
            let span = u8::try_from(board.spans().len()).map_err(|_| "more than 256 bridges")?;
            let mut hexes = vec![];
            let mut open = vec![first];
            seen[first] = true;
            while let Some(i) = open.pop() {
                let c = self.bridges[i].0;
                board.bld_mut(c).span = span;
                hexes.push(c);
                for dir in 0..6u8 {
                    let Some(j) = at(c.neighbor(dir)) else { continue };
                    if !seen[j] && (leads(i, dir) || leads(j, opposite_facing(dir))) {
                        seen[j] = true;
                        open.push(j);
                    }
                }
            }
            hexes.sort_by_key(|c| (c.y, c.x));
            board.spans_mut().push(Span { original: hexes, destroyed: vec![] });
        }
        Ok(())
    }
}

#[test]
fn the_reader_takes_the_names_it_lists() {
    for name in TOKENS {
        assert_eq!(Loader::new(EquipmentSwitches::of(STRUCTURES)).token(&format!("{name}:1")), Ok(()), "{name}");
    }
    assert!(Loader::new(EquipmentSwitches::of(STRUCTURES)).token("fuel_tank:1").is_err());
}

/// The class table by name, for tables and tests.
pub fn class_name(class: u8) -> &'static str {
    ["none", "civilian", "light", "medium", "heavy", "hardened", "castle_brian"][class as usize]
}
