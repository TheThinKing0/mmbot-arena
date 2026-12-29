//! Battle Value of a Mek in its present state, as MegaMek computes it during a game: `Entity.calculateBattleValue()`,
//! that is `MekBVCalculator` and the classes above it, with the Core rules set. Nothing in play uses it yet: `Mech::bv`
//! stays the value given at setup.
//!
//! The calculation follows MegaMek also where that is not the printed rule. Of a damaged Mek it:
//! * counts armor and structure left, and lets lost leg actuators, legs and jump jets lower the speed factors;
//! * drops a weapon at its first critical hit, an autocannon at its second (Core p.183);
//! * drops an ammunition bin only when it is empty; what is in it does not matter before;
//! * keeps the gyro, the tonnage and a destroyed Artemis system at full value;
//! * takes 5 heat off for each engine hit and loses the cooling of destroyed heat sinks.
//!
//! Two faults of MegaMek are fixed in the project's Core series, and `State::fixed` chooses: before fix 0207 a destroyed
//! explosive weapon still cost its penalty; before fix 0208 equipment on a blown-off limb or in a flooded location (ECM, probes,
//! AMS, clubs) still counted, and so did such a weapon's value in the ammunition limit.
//!
//! Left out; `Design::parse` refuses a design with one of these: C3 network bonuses do not appear in the state at all
//! (units without a network have none), the TAG bonus for homing artillery, superheavy, tripod, LAM, QuadVee and
//! FrankenMeks, patchwork armor, and the equipment that `make_tables.py` lists as REFUSED (shields, vibroblades, HarJel, modular
//! armor, turrets, hyper-velocity autocannons, RISC equipment and others). No design in the bots' pool has any of them.
//! Pilot implants are not in the state either.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::mech::{
    internal_structure_for_tonnage, CritSlot, Mech, LOC_CT, LOC_HD, LOC_LA, LOC_LL, LOC_LT, LOC_RA, LOC_RL, LOC_RT,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class { Weapon, Ammo, Misc }

/// One piece of equipment, from MegaMek's own table (`battle_value.txt`, made by arena/core-oracle/bv_live).
struct Kind {
    name: &'static str,
    class: Class,
    /// None: depends on the Mek
    bv: Option<f64>,
    explosive: bool,
    hittable: bool,
    /// weapons, with MegaMek's adjustment for BV
    heat: f64,
    rack: u32,
    ammo: &'static str,
    java: &'static str,
    crits: Option<usize>,
    spreadable: bool,
    splittable: bool,
    flags: Vec<&'static str>,
}
impl Kind {
    fn is(&self, flag: &str) -> bool { self.flags.iter().any(|f| *f == flag) }
    fn any(&self, flags: &[&str]) -> bool { flags.iter().any(|f| self.is(f)) }
}

struct Tables {
    kinds: Vec<Kind>,
    names: HashMap<(&'static str, &'static str), usize>,
}
fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let (mut kinds, mut names, mut at) = (vec![], HashMap::new(), HashMap::new());
        for line in include_str!("battle_value.txt").lines() {
            let t: Vec<&'static str> = line.split('\t').collect();
            if t[0] == "K" {
                at.insert(t[1], kinds.len());
                kinds.push(Kind {
                    name: t[1],
                    class: match t[2] { "W" => Class::Weapon, "A" => Class::Ammo, _ => Class::Misc },
                    bv: t[3].parse().ok(),
                    explosive: t[4] == "1",
                    hittable: t[5] == "1",
                    heat: t[6].parse().unwrap(),
                    rack: t[7].parse().unwrap(),
                    ammo: t[8],
                    java: t[9],
                    crits: t[10].parse().ok(),
                    spreadable: t[11] == "1",
                    splittable: t[12] == "1",
                    flags: t[13].split(' ').collect(),
                });
            } else {
                names.insert((t[1], t[2]), at[t[3]]);
            }
        }
        Tables { kinds, names }
    })
}

struct Mount {
    kind: usize,
    /// None: heat sinks in the engine, armor and the like
    loc: Option<usize>,
    loc2: Option<usize>,
    rear: bool,
    armored: bool,
    slots: Vec<(usize, usize)>,
    /// the weapon an enhancement belongs to
    linked: Option<usize>,
    /// a machine gun array's guns
    guns: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot { Free, System(System), Mount(usize) }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum System { Engine, Gyro, Other, Hip, UpperLeg, LowerLeg, Foot }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Engine { None, Fusion, Light, Xl, Xxl, Combustion, Fission, FuelCell }

/// What the calculation needs of a unit file. Locations: `[HD, CT, LT, RT, LA, RA, LL, RL]`, a quad's front legs as arms.
pub struct Design {
    quad: bool,
    tons: f64,
    walk: i32,
    engine: Engine,
    side_slots: usize,
    industrial: bool,
    structure: f64,
    armor_type: f64,
    stealth: bool,
    hardened: bool,
    gyro: f64,
    cockpit: &'static str,
    slots: [[Slot; 12]; 8],
    armored_slots: Vec<(usize, usize)>,
    mounts: Vec<Mount>,
}

/// The state of a unit, in the fields of the bridge's UNIT and PENDING rows.
#[derive(Clone, Debug)]
pub struct State {
    /// `[HD, CT, LT, RT, LA, RA, LL, RL, CT rear, LT rear, RT rear]`
    pub armor: [u8; 11],
    pub internal: [u8; 8],
    /// slots hit, one bit per slot
    pub hit: [u16; 8],
    /// of these, hits that MegaMek applies only at the end of the phase
    pub pending: [u16; 8],
    /// locations lost in this phase, one bit per location
    pub doomed: u8,
    /// flooded or breached locations
    pub breached: u8,
    /// rounds in the bin at (location, slot)
    pub shots: Vec<(u8, u8, u16)>,
    pub gunnery: u8,
    pub piloting: u8,
    /// MASC and supercharger are switched on, MegaMek's setting unless the player changes it
    pub boosters_on: bool,
    /// MegaMek with the project's Core fixes 0207 and 0208, or the releases before them
    pub fixed: bool,
}

/// The terms of the value: `((armor + structure + gyro + equipment - explosives) * target + (weapons + ammo + other + weight)
/// * speed) * cockpit`, rounded, then times the pilot's factor.
#[derive(Clone, Copy, Debug)]
pub struct Terms {
    pub armor: f64, pub structure: f64, pub gyro: f64, pub equipment: f64, pub explosives: f64,
    /// from the target movement modifier
    pub target: f64,
    /// after overheating: weapons fired beyond the heat the Mek can sink count half
    pub weapons: f64,
    pub ammo: f64, pub other: f64, pub weight: f64, pub speed: f64, pub cockpit: f64,
    pub heat_limit: i32,
}
impl Terms {
    pub fn defence(&self) -> f64 { (self.armor + self.structure + self.gyro + self.equipment - self.explosives).max(1.0) * self.target }
    pub fn offence(&self) -> f64 { (self.weapons + self.ammo + self.other + self.weight) * self.speed }
    pub fn base(&self) -> f64 { (self.defence() + self.offence()) * self.cockpit }
}

const SKILL: [[f64; 9]; 9] = [
    [2.42, 2.31, 2.21, 2.10, 1.93, 1.75, 1.68, 1.59, 1.50], [2.21, 2.11, 2.02, 1.92, 1.76, 1.60, 1.54, 1.46, 1.38],
    [1.93, 1.85, 1.76, 1.68, 1.54, 1.40, 1.35, 1.28, 1.21], [1.66, 1.58, 1.51, 1.44, 1.32, 1.20, 1.16, 1.10, 1.04],
    [1.38, 1.32, 1.26, 1.20, 1.10, 1.00, 0.95, 0.90, 0.85], [1.31, 1.19, 1.13, 1.08, 0.99, 0.90, 0.86, 0.81, 0.77],
    [1.24, 1.12, 1.07, 1.02, 0.94, 0.85, 0.81, 0.77, 0.72], [1.17, 1.06, 1.01, 0.96, 0.88, 0.80, 0.76, 0.72, 0.68],
    [1.10, 0.99, 0.95, 0.90, 0.83, 0.75, 0.71, 0.68, 0.64],
];

/// Java's Math.round
fn round(x: f64) -> f64 { (x + 0.5).floor() }
fn hexes_modifier(n: i32) -> i32 {
    match n { ..=2 => 0, 3..=4 => 1, 5..=6 => 2, 7..=9 => 3, 10..=17 => 4, 18..=24 => 5, _ => 6 }
}

fn location(line: &str) -> Option<usize> {
    Some(match line.to_ascii_lowercase().trim_end_matches(':') {
        "head" => LOC_HD, "center torso" => LOC_CT, "left torso" => LOC_LT, "right torso" => LOC_RT,
        "left arm" | "front left leg" => LOC_LA, "right arm" | "front right leg" => LOC_RA,
        "left leg" | "rear left leg" => LOC_LL, "right leg" | "rear right leg" => LOC_RL,
        _ => return None,
    })
}
fn system(name: &str) -> Option<System> {
    Some(match name.to_ascii_lowercase().as_str() {
        "fusion engine" | "engine" => System::Engine,
        "gyro" => System::Gyro,
        "life support" | "sensors" | "cockpit" | "shoulder" => System::Other,
        "hip" => System::Hip,
        "upper leg actuator" => System::UpperLeg,
        "lower leg actuator" => System::LowerLeg,
        "foot actuator" => System::Foot,
        n if n.contains("actuator") => System::Other,
        _ => return None,
    })
}
fn inner(loc: usize) -> usize {
    match loc { LOC_LT | LOC_RT => LOC_CT, LOC_LA | LOC_LL => LOC_LT, LOC_RA | LOC_RL => LOC_RT, l => l }
}
fn restrict(loc: usize) -> u8 { match loc { LOC_LA | LOC_RA => 0, LOC_LT | LOC_RT => 1, LOC_CT => 2, _ => 3 } }

struct Text { name: String, armored: bool, rear: bool }
/// A slot's text without its tags, taken off in the order of MtfFile.parseCrits.
fn slot_text(raw: &str) -> Result<Text, String> {
    let mut name = raw.trim().to_uppercase();
    if let Some((head, n)) = name.rsplit_once('#') {
        if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) { name = head.trim().to_string(); }
    }
    let mut cut = |tag: &str| {
        let found = name.strip_suffix(tag).map(|n| n.trim().to_string());
        let hit = found.is_some();
        if let Some(n) = found { name = n; }
        hit
    };
    let armored = cut("(ARMORED)");
    cut("(OMNIPOD)");
    if cut("(T)") { return Err(format!("in a turret: {raw}")); }
    let rear = cut("(R)");
    cut("(SPLIT)");
    Ok(Text { name, armored, rear })
}

impl Design {
    pub fn parse(text: &str) -> Result<Design, String> {
        let t = tables();
        let mut head: HashMap<String, String> = HashMap::new();
        let mut lines: [Vec<&str>; 8] = Default::default();
        let (mut at, mut no_slot): (Option<usize>, Vec<&str>) = (None, vec![]);
        for line in text.lines().map(str::trim) {
            if line.starts_with('#') { continue; }
            if line.is_empty() { at = None; continue; }
            if let Some(l) = location(line) { at = Some(l); continue; }
            if let Some(l) = at {
                if lines[l].len() < if matches!(l, LOC_HD | LOC_LL | LOC_RL) { 6 } else { 12 } { lines[l].push(line); }
            } else if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("nocrit") { no_slot.push(v.trim()); }
                head.entry(k.trim().to_ascii_lowercase()).or_insert(v.trim().to_string());
            }
        }
        let get = |k: &str| head.get(k).map_or("", |v| v.as_str());
        let lower = |k: &str| get(k).to_ascii_lowercase();
        let config = lower("config");
        if ["lam", "tripod", "quadvee", "frankenmek"].iter().any(|c| config.contains(c)) { return Err(format!("configuration {config}")); }
        let quad = config.contains("quad");
        let tons: u8 = get("mass").parse().map_err(|_| "mass")?;
        if tons > 100 { return Err("superheavy".into()); }
        if lower("heat sink kit").contains("risc") { return Err("RISC heat sink kit".into()); }
        if !lower("clancaseoptedoutlocs").is_empty() { return Err("opted out of Clan CASE".into()); }
        let base = lower("techbase");
        let (clan, mixed) = (base.starts_with("clan") || base.contains("clan chassis"), base.starts_with("mixed"));
        let side = if mixed { "MIX" } else if clan { "CL" } else { "IS" };

        let line = lower("engine");
        let rating: i32 = line.split_whitespace().next().and_then(|r| r.parse().ok()).ok_or("engine rating")?;
        let engine = if line.contains("xxl") { Engine::Xxl } else if line.contains("xl") { Engine::Xl }
            else if line.contains("light") { Engine::Light } else if line.contains("compact") { Engine::Fusion }
            else if line.contains("ice") || line.contains("i.c.e.") { Engine::Combustion } else if line.contains("fission") { Engine::Fission }
            else if line.contains("fuel cell") || line.contains("fuel-cell") { Engine::FuelCell } else if line.contains("none") { Engine::None }
            else { Engine::Fusion };
        let opposite = if clan { line.contains("(is)") || line.contains("inner sphere") } else { line.contains("(c)") || line.contains("clan") };
        let clan_engine = if mixed { clan != opposite } else { clan };
        let side_slots = match (engine, clan_engine) {
            (Engine::Light, _) | (Engine::Xl, true) => 2,
            (Engine::Xl, false) => 3,
            (Engine::Xxl, true) => 4,
            (Engine::Xxl, false) => 6,
            _ => 0,
        };
        let cockpit = match lower("cockpit").as_str() {
            c if c.contains("primitive industrial") => "primitive industrial",
            c if c.contains("industrial") => "industrial",
            c if c.contains("primitive") => "primitive",
            c if c.contains("small command") => "small",
            c if c.contains("small") => "small",
            c if c.contains("torso") => "torso",
            c if c.contains("interface") => "interface",
            c if c.contains("virtual reality") => "vrrp",
            _ => "standard",
        };
        let walk = if engine == Engine::None { 0 } else if cockpit.starts_with("primitive") {
            let r = f64::from(rating) / 1.2;
            if r % 5.0 != 0.0 { (r - r % 5.0 + 5.0) as i32 / i32::from(tons) } else { (r / f64::from(tons)) as i32 }
        } else { rating / i32::from(tons) };
        let structure = lower("structure");
        let armor = lower("armor");
        if armor.contains("patchwork") { return Err("patchwork armor".into()); }
        let gyro = lower("gyro");
        let mut d = Design {
            quad, tons: f64::from(tons), walk, engine, side_slots, cockpit,
            industrial: structure.contains("industrial"),
            structure: if structure.contains("industrial") || (structure.contains("composite") && !structure.contains("endo")) { 0.5 }
                else if structure.contains("reinforced") { 2.0 } else { 1.0 },
            armor_type: if armor.contains("hardened") { 2.0 }
                else if ["reactive", "reflective", "ballistic-reinforced"].iter().any(|a| armor.contains(a)) { 1.5 }
                else if armor.contains("lamellor") || armor.contains("anti-penetrative") { 1.2 }
                else if armor.contains("heat-dissipating") { 1.1 }
                else if armor.contains("commercial") { 0.5 } else { 1.0 }, // BAR 5
            stealth: armor.contains("stealth"),
            hardened: armor.contains("hardened"),
            gyro: if gyro.contains("heavy duty") { 1.0 } else if gyro.contains("none") && cockpit != "interface" { 0.0 } else { 0.5 },
            slots: [[Slot::Free; 12]; 8],
            armored_slots: vec![],
            mounts: vec![],
        };
        // MegaMek places the engine, gyro and cockpit itself and moves the rest up over empty slots.
        let mut shared: HashMap<usize, usize> = HashMap::new();
        let mut open: Vec<(usize, usize)> = vec![]; // weapons over two locations, with the slots still to come
        let kind_of = |name: &str| t.names.get(&(name, side)).copied().ok_or_else(|| format!("equipment {name}"));
        // The order of MtfFile: from the last of MegaMek's locations to the first.
        for loc in [LOC_LL, LOC_RL, LOC_LA, LOC_RA, LOC_LT, LOC_RT, LOC_CT, LOC_HD] {
            let fixed = |s: &str| {
                let s = s.trim().to_ascii_lowercase();
                matches!(s.strip_suffix("(armored)").unwrap_or(&s).trim(), "fusion engine" | "engine" | "life support" | "sensors" | "cockpit" | "gyro")
            };
            let mut rest = lines[loc].iter().filter(|s| !fixed(s) && **s != "-Empty-");
            let mut order = vec![];
            for s in &lines[loc] {
                if fixed(s) { order.push(*s) } else { order.push(rest.next().copied().unwrap_or("-Empty-")) }
            }
            for (slot, raw) in order.iter().enumerate() {
                if d.slots[loc][slot] != Slot::Free || *raw == "-Empty-" { continue; }
                let item = slot_text(raw)?;
                if let Some(s) = system(&item.name) {
                    d.slots[loc][slot] = Slot::System(s);
                    if item.armored { d.armored_slots.push((loc, slot)); }
                    continue;
                }
                let kind = kind_of(&item.name)?;
                let k = &t.kinds[kind];
                let new = |d: &mut Design| {
                    d.mounts.push(Mount { kind, loc: Some(loc), loc2: None, rear: item.rear, armored: item.armored, slots: vec![], linked: None, guns: vec![] });
                    d.mounts.len() - 1
                };
                if k.spreadable || k.is("F_TARGETING_COMPUTER") {
                    let m = *shared.entry(kind).or_insert_with(|| new(&mut d));
                    d.slots[loc][slot] = Slot::Mount(m);
                    d.mounts[m].slots.push((loc, slot));
                } else if k.splittable {
                    let near = |l: usize| l == loc || loc == inner(l) || (l == LOC_CT && loc == LOC_HD);
                    let m = match open.iter().position(|&(m, _)| d.mounts[m].kind == kind && near(d.mounts[m].loc.unwrap())) {
                        Some(i) => {
                            let m = open[i].0;
                            open[i].1 -= 1;
                            if open[i].1 == 0 { open.remove(i); }
                            let old = d.mounts[m].loc.unwrap();
                            if old != loc {
                                let (most, least) = if restrict(loc) >= restrict(old) { (loc, old) } else { (old, loc) };
                                d.mounts[m].loc = Some(most);
                                d.mounts[m].loc2 = Some(least);
                            }
                            d.mounts[m].armored = item.armored;
                            d.mounts[m].rear = item.rear;
                            m
                        }
                        None => {
                            let m = new(&mut d);
                            // As in MegaMek a one-slot weapon stays open for the next of its kind.
                            open.push((m, k.crits.unwrap_or(1).saturating_sub(1).max(1)));
                            m
                        }
                    };
                    d.slots[loc][slot] = Slot::Mount(m);
                    d.mounts[m].slots.push((loc, slot));
                } else {
                    let m = new(&mut d);
                    for s in slot..12.min(slot + k.crits.unwrap_or_else(|| variable_slots(k, &d))) {
                        d.slots[loc][s] = Slot::Mount(m);
                        d.mounts[m].slots.push((loc, s));
                    }
                }
            }
        }
        for item in no_slot {
            let (name, place) = item.rsplit_once(':').unwrap_or((item, "None"));
            let loc = ["HD", "CT", "LT", "RT", "LA", "RA", "LL", "RL"].iter().position(|l| l.eq_ignore_ascii_case(place));
            let kind = t.kinds.iter().position(|k| k.name.eq_ignore_ascii_case(name)).ok_or_else(|| format!("equipment {name}"))?;
            d.mounts.push(Mount { kind, loc, loc2: None, rear: false, armored: false, slots: vec![], linked: None, guns: vec![] });
        }
        // Heat sinks in the engine
        let sinks = lower("heat sinks");
        let total: usize = sinks.split_whitespace().next().and_then(|n| n.parse().ok()).ok_or("heat sinks")?;
        let compact = sinks.contains("compact");
        if compact && !crate::unit_file::admitted(crate::unit_file::Item::AdvancedSinks) { return Err("compact heat sinks".into()); }
        let mounted: usize = d.mounts.iter().map(|m| {
            let kind = &t.kinds[m.kind];
            if kind.is("F_COMPACT_HEAT_SINK") && kind.is("F_DOUBLE_HEAT_SINK") { 2 }
            else { usize::from(kind.any(&["F_HEAT_SINK", "F_DOUBLE_HEAT_SINK", "F_IS_DOUBLE_HEAT_SINK_PROTOTYPE"])) }
        }).sum();
        let name = if compact { "1 Compact Heat Sink" }
            else if sinks.contains("laser") { "Laser Heat Sink" } else if !sinks.contains("double") { "Heat Sink" }
            else if sinks.contains("clan") || (clan && !sinks.contains("is ") && !sinks.contains("inner sphere")) { "CLDoubleHeatSink" }
            else { "ISDoubleHeatSink" };
        if engine != Engine::None {
            let kind = t.kinds.iter().position(|k| k.name == name).unwrap();
            for _ in 0..total.saturating_sub(mounted).min((rating as usize / 25) * if compact { 2 } else { 1 }) {
                d.mounts.push(Mount { kind, loc: None, loc2: None, rear: false, armored: false, slots: vec![], linked: None, guns: vec![] });
            }
        }
        d.link(t);
        // Every Clan location with something explosive has CASE (Mek.addClanCase).
        let has_clan_case = d.mounts.iter().any(|m| t.kinds[m.kind].name == "CLCASE");
        if clan || has_clan_case {
            let kind = t.kinds.iter().position(|k| k.name == "CLCASE").unwrap();
            for loc in 0..8 {
                if !d.cased(loc) && !d.cased2(loc) && (0..d.mounts.len()).any(|i| d.explosive(i) && (d.mounts[i].loc == Some(loc) || d.mounts[i].loc2 == Some(loc))) {
                    d.mounts.push(Mount { kind, loc: Some(loc), loc2: None, rear: false, armored: false, slots: vec![], linked: None, guns: vec![] });
                }
            }
        }
        Ok(d)
    }

    fn kind(&self, i: usize) -> &'static Kind { &tables().kinds[self.mounts[i].kind] }
    fn has(&self, flag: &str) -> bool { self.mounts.iter().any(|m| tables().kinds[m.kind].is(flag)) }
    fn cased(&self, loc: usize) -> bool {
        (0..self.mounts.len()).any(|i| self.mounts[i].loc == Some(loc) && self.kind(i).any(&["F_CASE", "F_CASE_P"]))
    }
    fn cased2(&self, loc: usize) -> bool { (0..self.mounts.len()).any(|i| self.mounts[i].loc == Some(loc) && self.kind(i).is("F_CASE_II")) }
    fn is_leg(&self, loc: usize) -> bool { matches!(loc, LOC_LL | LOC_RL) || (self.quad && matches!(loc, LOC_LA | LOC_RA)) }
    fn is_arm(&self, loc: Option<usize>) -> bool { !self.quad && matches!(loc, Some(LOC_LA | LOC_RA)) }
    fn enhancements(&self, weapon: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.mounts.len()).filter(move |&e| self.mounts[e].linked == Some(weapon))
    }

    /// Artemis, Apollo, capacitors and insulators go to the nearest weapon before them (MekFileParser), arrays to their guns.
    fn link(&mut self, t: &Tables) {
        let fits = |e: &Kind, w: &Kind| w.class == Class::Weapon
            && if e.is("F_LASER_INSULATOR") { w.is("F_LASER") }
            else if e.any(&["F_ARTEMIS", "F_ARTEMIS_V", "F_ARTEMIS_PROTO"]) { w.is("F_ARTEMIS_COMPATIBLE") }
            else if e.is("F_PPC_CAPACITOR") { w.is("F_PPC") && w.is("F_PPC_CAPACITOR_COMPATIBLE") }
            else { e.is("F_APOLLO") && w.ammo == "MRM" };
        for e in 0..self.mounts.len() {
            let ek = &t.kinds[self.mounts[e].kind];
            if !ek.is("F_WEAPON_ENHANCEMENT") { continue; }
            let loc = self.mounts[e].loc.unwrap();
            let mut order: Vec<usize> = vec![];
            for s in self.slots[loc] { if let Slot::Mount(m) = s { if !order.contains(&m) { order.push(m); } } }
            let insulator = ek.is("F_LASER_INSULATOR");
            let taken = |d: &Design, w: usize| d.enhancements(w).any(|o| t.kinds[d.mounts[o].kind].is("F_LASER_INSULATOR") == insulator);
            let target = |d: &Design, w: usize| fits(ek, &t.kinds[d.mounts[w].kind]);
            let me = order.iter().position(|&m| m == e).unwrap_or(0);
            let found = order[..me].iter().rev().copied().find(|&w| target(self, w) && (insulator || !taken(self, w)))
                .or_else(|| order.iter().copied().find(|&w| target(self, w) && !taken(self, w)))
                .or_else(|| order.iter().copied().find(|&w| insulator && target(self, w)));
            self.mounts[e].linked = found;
        }
        let mut used: Vec<usize> = vec![];
        for a in 0..self.mounts.len() {
            let ak = &t.kinds[self.mounts[a].kind];
            if !ak.is("F_MGA") { continue; }
            let mut guns: Vec<usize> = vec![];
            for s in self.slots[self.mounts[a].loc.unwrap()] {
                let gun = match s { Slot::Mount(m) if t.kinds[self.mounts[m].kind].class == Class::Weapon => Some(m), _ => None };
                match gun {
                    Some(m) if !used.contains(&m) && t.kinds[self.mounts[m].kind].is("F_MG") && t.kinds[self.mounts[m].kind].rack == ak.rack => {
                        guns.push(m);
                        used.push(m);
                        if guns.len() >= 4 { break; }
                    }
                    _ => if !guns.is_empty() { break; }
                }
            }
            self.mounts[a].guns = guns;
        }
    }

    /// EquipmentType.isExplosive with the charge ignored, and the exceptions of countsAsExplosive.
    fn explosive(&self, i: usize) -> bool {
        let k = self.kind(i);
        if k.any(&["F_B_POD", "F_M_POD"]) || matches!(k.ammo, "AC" | "LAC" | "AC_IMP" | "PAC" | "AC_PRIMITIVE" | "AC_ROTARY") && k.class == Class::Weapon { return false; }
        if k.is("F_PPC_CAPACITOR") { return self.mounts[i].linked.is_some(); }
        if k.is("PPCWEAPON") { return self.enhancements(i).next().is_some(); }
        k.explosive
    }
    /// Whether an explosion in the location can reach the centre torso or a leg.
    fn exposed(&self, loc: Option<usize>) -> bool {
        let Some(loc) = loc else { return false };
        if self.cased2(loc) { return false; }
        match loc {
            LOC_LA | LOC_RA if !self.quad => !self.cased(loc) && self.exposed(Some(inner(loc))),
            LOC_LT | LOC_RT => !self.cased(loc) || self.side_slots >= 3,
            _ => true,
        }
    }

    pub fn fresh(&self, armor: [u8; 11], gunnery: u8, piloting: u8, shots: Vec<(u8, u8, u16)>) -> State {
        let mut internal = internal_structure_for_tonnage(self.tons as u8);
        if self.quad { internal[LOC_LA] = internal[LOC_LL]; internal[LOC_RA] = internal[LOC_RL]; }
        State { armor, internal, hit: [0; 8], pending: [0; 8], doomed: 0, breached: 0, shots, gunnery, piloting, boosters_on: true, fixed: true }
    }

    /// The terms of the value; `heat_limit` replaces the state's own.
    pub fn terms(&self, s: &State, heat_limit: Option<i32>) -> Terms { Calc::new(self, s).terms(heat_limit) }

    /// The Mek's Battle Value in this state.
    pub fn value(&self, s: &State) -> u32 {
        let base = round(self.terms(s, None).base());
        round(base * SKILL[usize::from(s.gunnery.min(8))][usize::from(s.piloting.min(8))]) as u32
    }
}

/// Slots of equipment whose size depends on the Mek (MiscType.getNumCriticalSlots).
fn variable_slots(k: &Kind, d: &Design) -> usize {
    let per = |t: f64| (d.tons / t).ceil() as usize;
    if k.any(&["S_HATCHET", "S_SWORD"]) { per(15.0) }
    else if k.is("S_LANCE") { per(20.0) }
    else if k.is("S_MACE") { per(10.0) }
    else if k.is("S_RETRACTABLE_BLADE") { 1 + per(20.0) }
    else if k.is("S_CLAW") { per(15.0) }
    else if k.is("F_MASC") { (round(d.tons / if k.name.starts_with("CL") { 25.0 } else { 20.0 }) as usize).max(1) }
    else if k.is("F_ACTUATOR_ENHANCEMENT_SYSTEM") { match d.tons as u8 { ..=35 => 1, 36..=55 => 2, 56..=75 => 3, _ => 4 } }
    else { 1 }
}

/// How MegaMek marks a mount.
#[derive(Clone, Copy, Default)]
struct Mark { hit: bool, destroyed: bool, missing: bool, breached: bool }
impl Mark { fn inoperable(self) -> bool { self.destroyed || self.missing || self.breached } }

struct Calc<'a> {
    d: &'a Design,
    s: &'a State,
    marks: Vec<Mark>,
    /// gone and blown off with its slots undamaged, or by a lost side torso
    blown: [bool; 8],
}

impl<'a> Calc<'a> {
    fn new(d: &'a Design, s: &'a State) -> Self {
        let mut c = Calc { d, s, marks: vec![], blown: [false; 8] };
        for l in 0..8 {
            // A destroyed location has all its slots hit; a blown-off one only those that were hit before.
            let filled = (0..12).filter(|&i| d.slots[l][i] != Slot::Free).fold(0u16, |m, i| m | 1 << i);
            c.blown[l] = s.internal[l] == 0 && s.hit[l] & filled != filled;
        }
        c.marks = (0..d.mounts.len()).map(|i| c.mark(i)).collect();
        c
    }
    fn bit(mask: u8, loc: usize) -> bool { mask >> loc & 1 != 0 }
    fn mark(&self, i: usize) -> Mark {
        let (m, k, s) = (&self.d.mounts[i], self.d.kind(i), self.s);
        let mut r = Mark { breached: m.loc.is_some_and(|l| Self::bit(s.breached, l)), ..Mark::default() };
        if !k.hittable { return r; }
        let places = m.loc.into_iter().chain(m.loc2).chain(m.slots.iter().map(|x| x.0));
        for l in places {
            if s.internal[l] > 0 { continue; }
            if self.blown[l] { r.missing = true; } else { r.hit = true; r.destroyed |= !Self::bit(s.doomed, l); }
        }
        let hits = m.slots.iter().filter(|(l, i)| s.hit[*l] >> i & 1 != 0).count();
        let applied = m.slots.iter().filter(|(l, i)| s.hit[*l] & !s.pending[*l] & 1 << i != 0).count();
        let need = if k.class == Class::Weapon && k.is("F_AC") && m.slots.len() > 1 { 2 } else { 1 };
        r.hit |= hits >= need;
        r.destroyed |= applied >= need;
        r
    }
    fn mounts(&self) -> impl Iterator<Item = (usize, &'static Kind, Mark)> + '_ {
        (0..self.marks.len()).map(|i| (i, self.d.kind(i), self.marks[i]))
    }
    fn bad(&self, loc: usize) -> bool {
        (self.s.internal[loc] == 0 && !Self::bit(self.s.doomed, loc)) || (self.d.is_leg(loc) && Self::bit(self.s.breached, loc))
    }
    /// MegaMek applies hits at the end of the phase; before, the slot still counts as good.
    fn spent(&self, loc: usize, slot: usize) -> bool {
        self.s.hit[loc] & !self.s.pending[loc] & 1 << slot != 0 || Self::bit(self.s.breached, loc)
    }
    fn lost_actuator(&self, loc: usize, part: System) -> bool {
        !(0..12).any(|i| self.d.slots[loc][i] == Slot::System(part) && !self.spent(loc, i))
    }
    fn engine_hits(&self) -> i32 {
        [LOC_CT, LOC_LT, LOC_RT].iter().map(|&l| (0..12).filter(|&i| self.d.slots[l][i] == Slot::System(System::Engine)
            && (self.s.hit[l] >> i & 1 != 0 || Self::bit(self.s.breached, l) || self.blown[l])).count() as i32).sum()
    }

    fn walk(&self) -> i32 {
        let legs: &[usize] = if self.d.quad { &[LOC_LL, LOC_RL, LOC_LA, LOC_RA] } else { &[LOC_LL, LOC_RL] };
        let gone = legs.iter().filter(|&&l| self.bad(l)).count() as i32;
        let part = |p: &[System]| legs.iter().filter(|&&l| !self.bad(l)).map(|&l| p.iter().filter(|&&x| self.lost_actuator(l, x)).count() as i32).sum::<i32>();
        let (hips, others) = (part(&[System::Hip]), part(&[System::UpperLeg, System::LowerLeg, System::Foot]));
        let mut mp = self.d.walk;
        if self.d.quad {
            mp = match gone { 0 => mp, 1 => mp - 1, 2 => mp - 2, 3 => 1, _ => 0 } - (hips - 1).max(0) - others;
            if mp <= 0 { mp = i32::from(gone < 4); }
        } else {
            if gone > 0 { mp = i32::from(gone == 1); }
            if mp > 0 { mp -= if gone == 0 { hips } else { 0 } + others; }
            if gone < 2 && mp <= 0 { mp = 1; }
        }
        // Triple-strength myomer counts as active: +2, less 1 for the heat
        let tsm = self.mounts().any(|(_, k, _)| k.is("F_TSM") && !k.is("F_PROTOTYPE"));
        if tsm && gone < if self.d.quad { 2 } else { 1 } { mp += 1; }
        mp.max(0)
    }
    fn run(&self) -> i32 {
        let walk = self.walk();
        let (mut masc, mut charger) = (false, false);
        for (_, k, m) in self.mounts() {
            if k.is("F_MASC") && !m.inoperable() && self.s.boosters_on { if k.is("S_SUPERCHARGER") { charger = true } else { masc = true } }
        }
        let run = match (masc, charger) { (true, true) => (walk * 5 + 1) / 2, (false, false) => (walk * 3 + 1) / 2, _ => walk * 2 };
        (run - i32::from(self.d.hardened)).max(0)
    }
    fn wing(&self) -> i32 {
        self.d.mounts.iter().position(|m| tables().kinds[m.kind].is("F_PARTIAL_WING")).map_or(0, |i| {
            let lost = self.d.mounts[i].slots.iter().filter(|(l, s)| matches!(*l, LOC_LT | LOC_RT) && (self.spent(*l, *s) || self.blown[*l])).count() as i32;
            (if self.d.tons <= 55.0 { 2 } else { 1 } - lost).max(0)
        })
    }
    fn jump(&self) -> i32 {
        let jets = self.mounts().filter(|(_, k, m)| k.is("F_JUMP_JET") && !m.inoperable()).count() as i32;
        if jets > 0 { jets + self.wing() } else { 0 }
    }
    fn umu(&self) -> i32 { self.mounts().filter(|(_, k, m)| k.is("F_UMU") && !m.inoperable()).count() as i32 }

    fn aes(&self, loc: Option<usize>) -> bool {
        let mut on = false;
        if !self.d.is_arm(loc) { return false; }
        for (i, k, m) in self.mounts() {
            if self.d.mounts[i].loc == loc && k.is("F_ACTUATOR_ENHANCEMENT_SYSTEM") { if m.inoperable() { return false; } on = true; }
        }
        on
    }
    fn leg_aes(&self) -> bool {
        let mut legs = 0u8;
        for (i, k, m) in self.mounts() {
            if let Some(l) = self.d.mounts[i].loc.filter(|&l| self.d.is_leg(l) && k.is("F_ACTUATOR_ENHANCEMENT_SYSTEM")) {
                if m.inoperable() { return false; }
                legs |= 1 << l;
            }
        }
        legs.count_ones() == if self.d.quad { 4 } else { 2 }
    }

    /// MiscType.getBV
    fn bv(&self, k: &Kind) -> f64 {
        if let Some(v) = k.bv { return v; }
        let up = |t: f64| (self.d.tons / t).ceil();
        let tsm = if self.mounts().any(|(_, k, m)| k.is("F_TSM") && !m.inoperable()) { 2.0 } else { 1.0 };
        let v = if k.is("S_HATCHET") { up(5.0) * 1.5 * tsm }
            else if k.is("S_SWORD") { (self.d.tons / 10.0 + 1.0).ceil() * 1.725 * tsm }
            else if k.is("S_LANCE") { up(5.0) * tsm }
            else if k.is("S_MACE") { up(4.0) * tsm }
            else if k.is("S_RETRACTABLE_BLADE") { up(10.0) * 1.725 * tsm }
            else if k.is("S_CLAW") { up(7.0) * 1.275 * tsm }
            else if k.is("F_TALON") { round((self.d.tons / 5.0).floor() * 0.5) * tsm } else { 0.0 };
        round(v * 1000.0) / 1000.0
    }
    fn capacitor(&self, weapon: usize) -> Option<f64> {
        self.d.enhancements(weapon).next().map(|e| match self.d.kind(weapon).java {
            "ISLightPPC" => 44.0, "ISPPC" => 88.0, "ISHeavyPPC" => 53.0, "ISSnubNosePPC" => 87.0, "ISERPPC" => 114.0, "CLERPPC" => 136.0,
            _ => self.bv(self.d.kind(e)),
        })
    }
    fn shots(&self, i: usize) -> u16 {
        if self.marks[i].inoperable() { return 0; }
        let at = self.d.mounts[i].slots.first().copied();
        self.s.shots.iter().find(|(l, s, _)| Some((usize::from(*l), usize::from(*s))) == at).map_or(0, |b| b.2)
    }

    /// Equipment that no longer counts. Before fix 0208 MegaMek asked only whether it was destroyed, so that what went with
    /// a blown-off limb or in a flooded location still counted.
    fn gone(&self, m: Mark) -> bool { m.destroyed || (self.s.fixed && m.inoperable()) }

    fn terms(&self, heat_limit: Option<i32>) -> Terms {
        let (run, jump, umu) = (self.run(), self.jump(), self.umu());
        let mut t = Terms { armor: 0.0, structure: 0.0, gyro: 0.0, equipment: 0.0, explosives: 0.0, target: 1.0, weapons: 0.0, ammo: 0.0,
            other: 0.0, weight: 0.0, speed: 1.0, heat_limit: heat_limit.unwrap_or_else(|| self.heat_efficiency(jump)),
            cockpit: match self.d.cockpit { "small" | "torso" => 0.95, "interface" => 1.3, "vrrp" => 1.4, _ => 1.0 } };
        self.defence(&mut t, run, jump, umu);
        self.offence(&mut t, run, jump, umu);
        t
    }

    fn defence(&self, t: &mut Terms, run: i32, jump: i32, umu: i32) {
        let (d, s) = (self.d, self.s);
        let mut armor: f64 = s.armor.iter().map(|&a| f64::from(a)).sum();
        // MekBVCalculator.addTorsoMountedCockpit; the cockpit of the VR pod does not count
        if d.cockpit == "torso" { armor += f64::from(s.armor[LOC_CT]) + f64::from(s.armor[8]); }
        t.armor = armor * d.armor_type * 2.5;
        let engine = match d.side_slots { 6.. => 0.25, 3..=5 => 0.5, 2 => 0.75, _ => 1.0 };
        t.structure = s.internal.iter().map(|&x| f64::from(x)).sum::<f64>() * 1.5 * d.structure * engine;
        t.gyro = d.tons * d.gyro;
        let mut v = 0.0;
        // Defensive equipment
        let (mut ams, mut ams_ammo) = (0.0, 0.0);
        for (i, k, m) in self.mounts() {
            if k.class == Class::Ammo {
                if matches!(k.ammo, "AMS" | "APDS") && self.shots(i) > 0 { ams_ammo += self.bv(k); }
                continue;
            }
            let counts = match k.class {
                Class::Weapon => k.any(&["F_AMS", "F_M_POD", "F_B_POD"]),
                _ => k.any(&["F_ECM", "F_BAP", "F_AP_POD", "F_CHAFF_POD", "F_SPIKES", "F_BULLDOZER", "F_MINESWEEPER",
                    "F_LIGHT_BRIDGE_LAYER", "F_MEDIUM_BRIDGE_LAYER", "F_HEAVY_BRIDGE_LAYER"]),
            };
            if self.gone(m) || !counts { continue; }
            v += self.bv(k);
            if k.is("F_AMS") && matches!(k.ammo, "AMS" | "APDS") { ams += self.bv(k); }
        }
        v += f64::min(ams, ams_ammo);
        t.equipment = v + self.armored_parts();
        // Explosive equipment. Before fix 0207 destroyed weapons kept their cost.
        for (i, k, mark) in self.mounts() {
            if s.fixed && mark.inoperable() { continue; }
            let m = &d.mounts[i];
            if m.loc.is_none() || !d.explosive(i) || (k.class == Class::Ammo && self.shots(i) == 0) { continue; }
            if !d.exposed(m.loc) && !d.exposed(m.loc2) { continue; }
            let one = match k.class {
                Class::Weapon => k.any(&["F_GAUSS", "F_TASER", "F_PPC"]) || (k.is("F_LASER") && k.is("S_IMPROVED")),
                Class::Misc => k.any(&["F_PPC_CAPACITOR", "F_JUMP_JET"]),
                Class::Ammo => k.ammo == "COOLANT_POD",
            };
            let slots = if m.loc2.is_some() { m.slots.len() } else { k.crits.unwrap_or(m.slots.len()) };
            t.explosives += if one { 1.0 } else { 15.0 } * slots as f64;
        }
        let ground = |mp: i32| hexes_modifier(mp);
        let mut target = ground(run).max(if jump > 0 { hexes_modifier(jump) + 1 } else { 0 }).max(ground(umu));
        if d.stealth || d.has("F_NULL_SIG") { target += 2; }
        if d.has("F_CHAMELEON_SHIELD") { target += 2; }
        if d.has("F_VOID_SIG") { target = match target { ..=2 => 3, 3 => 4, t => t }; }
        t.target = 1.0 + f64::from(target) / 10.0;
    }

    fn armored_parts(&self) -> f64 {
        let d = self.d;
        let mut v = 0.0;
        for (i, k, _) in self.mounts() {
            if !d.mounts[i].armored || k.is("F_PPC_CAPACITOR") { continue; }
            let (mut bv, mut slots) = (self.bv(k), d.mounts[i].slots.len() as f64);
            if let Some(c) = self.capacitor(i).filter(|_| k.is("PPCWEAPON")) { bv += c; slots += 1.0; }
            v += if bv > 0.0 { bv * 0.05 * slots } else { 5.0 * slots };
        }
        for &(l, i) in &d.armored_slots {
            v += if d.slots[l][i] == Slot::System(System::Gyro) { d.tons * d.gyro * 0.05 } else { 5.0 };
        }
        v
    }

    fn heat_efficiency(&self, jump: i32) -> i32 {
        let d = self.d;
        let (mut capacity, mut wing) = (0, false);
        for (i, k, m) in self.mounts() {
            let lost = m.missing && d.mounts[i].loc.is_some_and(|l| self.bad(l));
            if m.destroyed || m.breached || lost { continue; }
            if k.any(&["F_DOUBLE_HEAT_SINK", "F_IS_DOUBLE_HEAT_SINK_PROTOTYPE"]) { capacity += 2; }
            else if k.is("F_HEAT_SINK") { capacity += 1; }
            else if k.is("F_PARTIAL_WING") && !wing && d.mounts[i].slots.iter().any(|(l, s)| !self.spent(*l, *s)) { capacity += 3; wing = true; }
        }
        let pods = self.mounts().filter(|(_, k, _)| k.class == Class::Ammo && k.ammo == "COOLANT_POD").count() as i32;
        let sinks = self.mounts().filter(|(_, k, m)| k.any(&["F_HEAT_SINK", "F_DOUBLE_HEAT_SINK"]) && !m.destroyed && !m.breached).count() as i32;
        let mut e = 6 + capacity + (sinks * pods + 4) / 5;
        let run_heat = if d.industrial { 0 } else { match d.engine { Engine::None => 0, Engine::Xxl => 6, _ => 2 } };
        let plain = |mp: i32| if d.engine == Engine::Xxl { (mp * 2).max(6) } else { mp.max(3) };
        let mut heat = run_heat;
        if jump > 0 {
            let jet = self.mounts().find(|(_, k, _)| k.is("F_JUMP_JET")).map(|(_, k, _)| k);
            let mp = jump - self.wing();
            let up = if d.engine == Engine::None { 0 } else { match jet {
                Some(k) if k.is("S_IMPROVED") && k.is("S_PROTOTYPE") => plain(mp * 2).max(6),
                Some(k) if k.is("S_IMPROVED") => plain(mp / 2 + mp % 2),
                _ => plain(mp),
            } };
            heat = heat.max(up);
        }
        e -= heat;
        if d.stealth { e -= 10; }
        if d.has("F_CHAMELEON_SHIELD") { e -= 6; }
        if d.has("F_NULL_SIG") { e -= 10; }
        if d.has("F_VOID_SIG") { e -= 10; }
        if !matches!(d.engine, Engine::None | Engine::Combustion | Engine::FuelCell) { e -= 5 * self.engine_hits(); }
        e
    }

    fn counts_as_weapon(&self, i: usize) -> bool {
        let (k, m) = (self.d.kind(i), self.marks[i]);
        k.class == Class::Weapon && !k.any(&["F_AMS", "F_B_POD", "F_M_POD"]) && (self.bv(k) > 0.0 || k.is("F_MGA")) && !m.inoperable() && !m.hit
    }
    /// BVCalculator.processWeapon without the overheating; `swap`: the rear weapons count in full, None: undecided.
    fn weapon(&self, i: usize, swap: Option<bool>) -> f64 {
        let (d, k, m) = (self.d, self.d.kind(i), &self.d.mounts[i]);
        let mut v = if k.is("F_MGA") {
            m.guns.iter().filter(|&&g| !self.marks[g].destroyed).map(|&g| self.bv(d.kind(g))).sum::<f64>() * 0.67
        } else { self.bv(k) };
        if self.aes(m.loc) { v *= 1.25; }
        if swap.is_some_and(|s| !d.is_arm(m.loc) && s != m.rear) { v /= 2.0; }
        if k.is("F_PPC") { v += self.capacitor(i).unwrap_or(0.0); }
        let with = |flag: &str| d.enhancements(i).any(|e| d.kind(e).is(flag));
        if with("F_ARTEMIS") { v *= 1.2; } else if with("F_ARTEMIS_PROTO") { v *= 1.1; } else if with("F_ARTEMIS_V") { v *= 1.3; }
        else if with("F_APOLLO") { v *= 1.15; }
        let computer = self.mounts().find(|(_, k, _)| k.is("F_TARGETING_COMPUTER")).is_some_and(|(_, _, m)| !m.inoperable());
        if k.is("F_DIRECT_FIRE") && computer { v *= 1.25; }
        v
    }
    fn weapon_heat(&self, i: usize) -> f64 {
        let k = self.d.kind(i);
        let mut h = k.heat;
        if k.is("F_ONE_SHOT") { h /= 4.0; }
        match k.ammo { "AC_ULTRA" | "AC_ULTRA_THB" => h *= 2.0, "AC_ROTARY" => h *= 6.0, _ => {} }
        if self.d.enhancements(i).any(|e| self.d.kind(e).is("F_LASER_INSULATOR") && !self.marks[e].inoperable()) { h = (h - 1.0).max(1.0); }
        if matches!(k.ammo, "SRM_STREAK" | "LRM_STREAK" | "IATM") { h *= 0.5; }
        if k.is("F_PPC") && self.d.enhancements(i).next().is_some() { h += 5.0; }
        h
    }

    fn offence(&self, t: &mut Terms, run: i32, jump: i32, umu: i32) {
        let d = self.d;
        let armed: Vec<usize> = (0..d.mounts.len()).filter(|&i| self.counts_as_weapon(i)).collect();
        let side = |rear: bool| armed.iter().filter(|&&i| !d.is_arm(d.mounts[i].loc) && d.mounts[i].rear == rear).map(|&i| self.weapon(i, None)).sum::<f64>();
        let swap = side(false) < side(true);
        let mut list: Vec<(f64, f64)> = armed.iter().map(|&i| (self.weapon(i, Some(swap)), self.weapon_heat(i))).collect();
        // Without heat first, then by value; of equal value the cooler first
        list.sort_by(|a, b| match (a.1 == 0.0, b.1 == 0.0) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)),
        });
        let limit = f64::from(t.heat_limit);
        let (mut v, mut heat, mut over) = (0.0, 0.0, limit <= 0.0);
        for (bv, h) in list {
            heat += h;
            v += if over { bv / 2.0 } else { bv };
            over |= heat >= limit;
        }
        t.weapons = v;
        v = 0.0;
        // Ammunition, at most the value of the weapons that fire it
        let mut bins: Vec<((&str, u32), f64)> = vec![];
        let mut most: HashMap<(&str, u32), f64> = HashMap::new();
        for (i, k, m) in self.mounts() {
            let key = (k.ammo, k.rack);
            match k.class {
                Class::Ammo if self.shots(i) > 0 && !matches!(k.ammo, "AMS" | "APDS" | "SCREEN_LAUNCHER") => {
                    match bins.iter_mut().find(|b| b.0 == key) { Some(b) => b.1 += self.bv(k), None => bins.push((key, self.bv(k))) }
                }
                Class::Weapon if !self.gone(m) && !k.any(&["F_B_POD", "F_M_POD", "F_ONE_SHOT", "F_INFANTRY"]) && k.ammo != "NA"
                    && (!k.is("F_ENERGY") || matches!(k.ammo, "PLASMA" | "VEHICLE_FLAMER" | "HEAVY_FLAMER" | "CHEMICAL_LASER")) => {
                    *most.entry(key).or_insert(0.0) += self.bv(k);
                }
                _ => {}
            }
        }
        for (key, bv) in bins {
            if let Some(&cap) = most.get(&key) { v += f64::min(bv, cap); } else if key == ("COOLANT_POD", 1) { v += bv; }
        }
        t.ammo = v;
        v = 0.0;
        // Other equipment
        for (i, k, m) in self.mounts() {
            if k.class != Class::Misc || self.gone(m) { continue; }
            if k.is("F_WATCHDOG") { if self.bv(k) != 0.0 && !k.is("F_BAP") { v += 7.0; } continue; }
            if k.any(&["F_ECM", "F_AP_POD", "F_CHAFF_POD", "F_BULLDOZER", "F_BAP", "F_TARGETING_COMPUTER", "F_SPIKES", "F_MINESWEEPER",
                "F_LIGHT_BRIDGE_LAYER", "F_MEDIUM_BRIDGE_LAYER", "F_HEAVY_BRIDGE_LAYER"]) { continue; }
            let bv = self.bv(k);
            v += if k.any(&["F_CLUB", "F_HAND_WEAPON"]) && self.aes(d.mounts[i].loc) { bv * 1.25 } else { bv };
        }
        let arms = [LOC_LA, LOC_RA].iter().filter(|&&l| self.aes(Some(l))).count() as f64;
        let weight = d.tons * (1.0 + 0.1 * arms + if self.leg_aes() { if d.quad { 0.4 } else { 0.2 } } else { 0.0 });
        t.other = v;
        t.weight = if d.has("F_TSM") { weight * 1.5 } else if d.has("F_INDUSTRIAL_TSM") { weight * 1.15 } else { weight };
        let mp = run + round(f64::from(jump.max(umu)) / 2.0) as i32;
        t.speed = round((1.0 + f64::from(mp - 5) / 10.0).powf(1.2) * 100.0) / 100.0;
        if matches!(d.cockpit, "industrial" | "primitive industrial") { t.speed *= 0.9; }
    }
}

impl Design {
    /// The simulator's own Mek as a state. It must have been read from the same unit file. A limb that was blown off
    /// counts as such while it lies on the map; one picked up as a club counts as destroyed.
    pub fn state_of(&self, m: &Mech) -> State {
        let mut s = self.fresh(m.armor, m.gunnery, m.piloting, vec![]);
        s.internal = m.internal;
        for l in 0..8 {
            let blown = l >= LOC_LA && m.limbs_left[l - LOC_LA].is_some();
            if m.internal[l] == 0 && !blown { s.hit[l] = 0xfff; }
            for i in 0..12 {
                if m.crit_hit[l][i] && !blown { s.hit[l] |= 1 << i; }
                if let CritSlot::Ammo(b) = m.crits[l][i] { s.shots.push((l as u8, i as u8, m.ammo[b as usize].shots)); }
            }
            if m.hull_breached(l) || m.leg_flooded(l) { s.breached |= 1 << l; }
        }
        s
    }
    /// The live value of the simulator's Mek.
    pub fn live_value(&self, m: &Mech) -> u32 { self.value(&self.state_of(m)) }

    /// Location and slot of everything, for a comparison with MegaMek's own import: `loc:slot:name`.
    pub fn layout(&self) -> Vec<String> {
        let mut out = vec![];
        for l in 0..8 { for i in 0..12 { if let Slot::Mount(m) = self.slots[l][i] { out.push(format!("{l}:{i}:{}", self.kind(m).name)); } } }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn read(path: &str) -> String {
        let root = PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
        std::fs::read(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}")).iter().map(|&b| b as char).collect()
    }
    fn csv<T: std::str::FromStr + Default + Copy, const N: usize>(s: &str) -> [T; N] {
        let mut out = [T::default(); N];
        for (o, x) in out.iter_mut().zip(s.split(',')) { *o = x.parse().ok().unwrap(); }
        out
    }
    /// MegaMek's values, exported by arena/core-oracle/bv_live: every design the bots know, read by the simulator's own
    /// importer, and Meks in random damaged states.
    #[test]
    fn megamek_values() {
        let (mut whole, mut damaged) = (0, 0);
        for line in include_str!("battle_value_checks.txt").lines() {
            let t: Vec<&str> = line.split('\t').collect();
            let text = read(t[0]);
            let d = Design::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", t[0]));
            if t.len() == 2 {
                let m = crate::mtf::parse_mtf_str(&text, 0, 0).unwrap();
                assert_eq!((m.gunnery, m.piloting), (4, 5));
                assert_eq!(d.live_value(&m).to_string(), t[1], "{}", t[0]);
                whole += 1;
                continue;
            }
            let n = |i: usize| t[i].parse::<u8>().unwrap_or(0);
            let shots = t[11].split(',').filter(|b| *b != "-")
                .map(|b| { let v: [u16; 3] = csv(&b.replace(':', ",")); (v[0] as u8, v[1] as u8, v[2]) }).collect();
            let s = State { gunnery: n(2), piloting: n(3), armor: csv(t[5]), internal: csv(t[6]), hit: csv(t[10]), shots,
                breached: n(12), doomed: n(13), pending: csv(t[14]), boosters_on: true, fixed: true };
            assert_eq!(d.value(&s).to_string(), t[16], "{} state {}, fixed", t[0], t[1]);
            assert_eq!(d.value(&State { fixed: false, ..s }).to_string(), t[15], "{} state {}", t[0], t[1]);
            damaged += 1;
        }
        assert_eq!((whole, damaged), (2236, 400));
    }
    /// The simulator's damage lowers the value.
    #[test]
    fn follows_the_simulator() {
        let text = read("3025 CCE/Assault/Atlas AS7-A.mtf");
        let d = Design::parse(&text).unwrap();
        let mut m = crate::mtf::parse_mtf_str(&text, 0, 0).unwrap();
        let mut last = d.live_value(&m);
        assert_eq!(last, 1787);
        let mut falls = |m: &Mech| { let v = d.live_value(m); assert!(v < last, "{v} after {last}"); last = v; };
        m.armor[LOC_CT] -= 10;
        falls(&m);
        m.crit_hit[LOC_LT][3] = true; // an SRM 6
        falls(&m);
        m.internal[LOC_LL] = 0;
        falls(&m);
        m.gunnery = 5;
        falls(&m);
    }
}
