//! A unit file for a 'Mech that the table does not read, such as a LAM on its legs: the same armour, structure, heat, systems and known
//! equipment in the same slots. What the table does not know becomes a slot that can be hit and does nothing, and a weapon it does not know
//! the known weapon without ammunition that comes nearest to its damage and ranges. Nothing here is for a unit of the bot's own to command.
use super::*;

/// A weapon aboard as MegaMek describes it.
#[derive(Clone, Debug)]
pub struct Gun {
    /// Its name in the unit file.
    pub name: String,
    pub damage: f32,
    /// Short, medium and long range.
    pub ranges: [i32; 3],
    pub slots: usize,
}

/// Headers that say nothing of the unit in play. Without them the file fits into one reply. The list of weapons goes too, and its count with it.
const TALK: [&str; 26] = ["generator", "uuid", "refitfromuuid", "mul id", "mul2_id", "source", "published", "role", "availability", "missionroles",
    "faction", "quirk", "weaponquirk", "overview", "capabilities", "deployment", "history", "manufacturer", "primaryfactory", "systemmanufacturer",
    "systemmode", "notes", "fluffimage", "imagefile", "icon", "weapons"];
const INERT: &str = "Searchlight";
const GUNS: [&str; 9] = ["ISSmallLaser", "ISMediumLaser", "CLERMediumLaser", "ISLargeLaser", "CLERLargeLaser", "ISPPC", "ISERPPC", "ISHeavyPPC", "CLERPPC"];

fn letters(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

/// A slot line without the number that tells split mounts apart, and the letters of its item without any mark.
fn bare(line: &str) -> (&str, String) {
    let line = line.rsplit_once('#').filter(|(_, n)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())).map_or(line, |x| x.0).trim();
    let mut name = line.to_lowercase();
    if let Some(i) = name.find(":size:") { name.truncate(i); }
    for mark in ["(omnipod)", "(split)", "(armored)", "(r)", "(t)", "(fl)", "(fr)", "(rl)", "(rr)"] { name = name.replace(mark, ""); }
    (line, letters(&name))
}

/// The weapon of `GUNS` that comes nearest and fits into `room` slots.
fn nearest(gun: &Gun, room: usize) -> Option<(&'static str, usize)> {
    let worth = |damage: f32, bracket: Option<i32>| bracket.map_or(0., |m| damage * (8 - m).max(0) as f32);
    let theirs = |d: i32| worth(gun.damage, gun.ranges.iter().position(|&r| d <= r).map(|k| 2 * k as i32));
    GUNS.iter().filter_map(|name| {
        let Part::Weapon(w) = lookup(name).part else { return None };
        let slots = w.spec().crit_slots as usize;
        let off: f32 = (1..=30).map(|d| (worth(w.expected_damage_on_hit_with_mod(d, 0), w.range_modifier(d)) - theirs(d)).abs()).sum();
        (slots <= room).then_some((off, *name, slots))
    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, name, slots)| (name, slots))
}

/// `depth` 0 replaces only what the table refuses, 1 every item of a release after 0.1.3, 2 all but the systems and the guns.
fn rewrite(content: &str, guns: &[Gun], depth: u8) -> String {
    let items = active_admission();
    let passes = |class: Class| match depth { 0 => played(class, items), _ => class == Modelled };
    let mut out = String::new();
    // The location, the line in it, and the rest of the present run of a gun: its name, the stand-in's name, slots to come.
    let (mut at, mut k): (Option<usize>, usize) = (None, 0);
    let mut centre = false;
    let mut run: Option<(String, &'static str, usize)> = None;
    // Slots of each unknown gun still to be passed, in whatever location they lie.
    let mut rest: HashMap<String, usize> = HashMap::new();
    let mut heavy = false;
    let lines: Vec<&str> = content.lines().map(str::trim).collect();
    for (row, &line) in lines.iter().enumerate() {
        if line.is_empty() {
            (at, centre, run) = (None, false, None);
            out += "\n";
            continue;
        }
        if line.starts_with('#') { continue; }
        let header = location_header(line).or_else(|| quad_leg(line));
        if header.is_some() || line.eq_ignore_ascii_case("Center Leg:") {
            (at, k, run, centre) = (header, 0, None, header.is_none());
            out += line;
            out += "\n";
            continue;
        }
        if at.is_none() && !centre {
            let Some((key, val)) = line.split_once(':') else { continue };
            let (low, val) = (key.trim().to_lowercase(), val.trim());
            if TALK.contains(&low.as_str()) { continue; }
            let word = header_word(val);
            let count: String = val.chars().take_while(char::is_ascii_digit).collect();
            heavy |= low == "mass" && val.parse::<u16>().is_ok_and(|n| n > 100);
            let big = low == "mass" || low == "cl armor" || word.starts_with("superheavy") || word.starts_with("tripod")
                || low == "config" && word.starts_with("quad") && !word.starts_with("quadvee");
            let new = match low.as_str() {
                _ if big || passes(header_class(&low, val)) => val.to_string(),
                "config" => if word.starts_with("quad") { "Quad" } else { "Biped" }.into(),
                "engine" => format!("{count} Fusion Engine"),
                "myomer" => "Standard".into(),
                "armor" => "Standard(Inner Sphere)".into(),
                "structure" => "IS Standard".into(),
                "gyro" => "Standard Gyro".into(),
                "cockpit" => "Standard Cockpit".into(),
                "heat sinks" => format!("{count} {}", if word.contains("double") || word == "laser" { "IS Double" } else { "Single" }),
                k if k.ends_with(" armor") => {
                    let n = val.rsplit(|c: char| !c.is_ascii_digit()).find(|s| !s.is_empty());
                    n.unwrap_or("0").into()
                }
                _ => continue,
            };
            out += &format!("{}:{new}\n", key.trim());
            continue;
        }
        let place = k;
        k += 1;
        let (plain, name) = bare(line);
        if let Some((of, stand_in, more)) = run.as_mut().filter(|r| r.0 == name && r.2 > 0) {
            *more -= 1;
            *rest.entry(of.clone()).or_default() -= 1;
            out += stand_in;
            out += "\n";
            continue;
        }
        run = None;
        let gun = guns.iter().find(|g| letters(&g.name) == name);
        let item = lookup(plain);
        let system = matches!(item.part, Part::Slot(CritSlot::Engine | CritSlot::Gyro | CritSlot::Cockpit | CritSlot::LifeSupport | CritSlot::Sensors
            | CritSlot::Shoulder | CritSlot::UpperArm | CritSlot::LowerArm | CritSlot::Hand | CritSlot::Hip | CritSlot::UpperLeg
            | CritSlot::LowerLeg | CritSlot::Foot));
        let twin = heavy && line.split_once('|').is_some_and(|(a, b)| a.trim() == b.trim() && matches!(lookup(a).part, Part::Ammo { .. }));
        // A QuadVee's second seat stands in the head's fourth slot.
        let second_seat = item.part == Part::Slot(CritSlot::Cockpit) && at == Some(LOC_HD) && place == 3 && content.contains("QuadVee");
        // A guest's Arrow IV is a gun like the full-size pieces: which rounds it has, and whether Princess Fixed launches them, is not ours to foresee.
        let launcher = matches!(item.part, Part::Weapon(w) if crate::arrow6::launcher(w));
        let keep = no_item(line) || !second_seat && !launcher && (system || twin && depth < 2
            || if depth < 2 { passes(item.class) } else { matches!(item.part, Part::Sink) && item.class == Modelled });
        if keep {
            out += plain;
        } else if centre {
            out += "-Empty-";
        } else if let Some(gun) = gun.filter(|g| g.damage > 0. && rest.get(&name).copied().unwrap_or(0) == 0) {
            // One stand-in for each mount: its other slots, here or in the next location, do nothing.
            let room = lines[row..].iter().take_while(|l| bare(l).1 == name).count().min(gun.slots.max(1));
            match nearest(gun, room) {
                Some((stand_in, slots)) => {
                    rest.insert(name.clone(), gun.slots.max(1) - 1);
                    run = Some((name, stand_in, slots - 1));
                    out += stand_in;
                }
                None => out += INERT,
            }
        } else {
            if let Some(n) = rest.get_mut(&name) { *n = n.saturating_sub(1); }
            out += INERT;
        }
        out += "\n";
    }
    out
}

/// The unit file, or why there is none.
pub fn design(content: &str, guns: &[Gun]) -> Result<String, String> {
    let mut why = String::new();
    for depth in 0..3 {
        let text = rewrite(content, guns, depth);
        match crate::mtf::parse_mtf_str(&text, 0, 0) {
            Ok(m) => match &unrecorded(&text, &m, active_admission())[..] {
                [] => return Ok(text),
                left => why = left.join(", "),
            },
            Err(e) => why = e.to_string(),
        }
    }
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every file that the table refuses has a stand-in with its armour, its structure and its slots in their places.
    #[test]
    fn every_refused_file_has_a_stand_in() {
        fn walk(folder: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for f in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()) {
                if f.is_dir() { walk(&f, out) } else if f.extension().is_some_and(|x| x == "mtf") { out.push(f) }
            }
        }
        let mut paths = vec![];
        walk(std::path::Path::new(&std::env::var("BOT_TEST_MEKS").unwrap()), &mut paths);
        let (mut made, mut failed) = (0, vec![]);
        for path in paths {
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            if parse(&text, 0, 0).is_ok() { continue; }
            let long_tom = Gun { name: "ISLongTom".into(), damage: 25., ranges: [7, 12, 17], slots: 30 };
            match design(&text, &[long_tom]) {
                Ok(new) => {
                    let m = crate::mtf::parse_mtf_str(&new, 0, 0).unwrap();
                    let sum = |s: &str| sections(s).0.iter().filter(|(k, _)| k.ends_with(" armor"))
                        .map(|(_, v)| v.rsplit(':').next().unwrap().trim().parse::<u32>().unwrap()).sum::<u32>();
                    assert_eq!(m.max_armor.iter().map(|&a| u32::from(a)).sum::<u32>() + u32::from(m.x6().center_leg[2]), sum(&text), "{path:?}");
                    for (old, new) in sections(&text).1.iter().zip(sections(&new).1) {
                        assert_eq!(old.len(), new.len(), "{path:?}");
                        assert!(old.iter().zip(new).all(|(a, b)| no_item(a) == no_item(b)), "{path:?}");
                    }
                    made += 1;
                }
                Err(why) => failed.push(format!("{path:?}: {why}")),
            }
        }
        assert_eq!(failed, [""; 0]);
        assert!(made > 40, "{made}"); // 47 with every group on
    }

    #[test]
    fn an_unknown_gun_is_a_plain_threat() {
        let gun = Gun { name: "ISFoo".into(), damage: 10., ranges: [7, 14, 23], slots: 4 };
        assert_eq!(nearest(&gun, 4), Some(("ISERPPC", 3)));
        assert_eq!(nearest(&gun, 0), None);
        let text = "Config:Biped\nRight Torso:\nISFoo (Split)\nISFoo (Split)\n\nLeft Torso:\nISFoo (Split)#1\nISFoo (Split)#1\nFoo Counter\n";
        let new = rewrite(&text.replace("Right Torso", "\nRight Torso"), &[gun], 0);
        assert!(new.contains("Right Torso:\nCLERLargeLaser\nSearchlight\n\nLeft Torso:\nSearchlight\nSearchlight\nSearchlight\n"), "{new}");
    }
}
