// Start files. One entry a line, `#` begins a comment:
//
//     board boards/Deserts/16x17 Mines 1.board
//     unit 1  hex 0307  facing SE  gunnery 4  piloting 5  bv 1234  file mekfiles/meks/3039u/Sentinel STN-3KB.mtf
//
// With the rule switch MUNITIONS (`BOT_EQUIPMENT_RULES`, 32) a loadout may follow the file: `file <path>|LT.3=precision`; see
// `munition6.rs`.
// With the rule switch STRUCTURES (1024) the board may have buildings, walls and bridges; without it such a board is refused.
// The number after `unit` is the side, 1 or 2. Paths are relative to MegaMek's data folder; a board may also lie beside
// the start file. `bv` is the battle value MegaMek shows for the unit with that pilot.
use super::*;
use bot_sim::{equipment_switches::EquipmentSwitches, munition6};

pub const FACINGS: [&str; 6] = ["N", "NE", "SE", "S", "SW", "NW"];

pub struct Start { pub name: String, pub state: PublicState, pub designs: std::sync::Arc<Vec<Option<bot_sim::battle_value::Design>>>,
    /// Each unit's file and its loadout.
    pub texts: Vec<(String, String)> }

impl Start {
    /// The start with loadouts drawn for the units that have none in the file. Half of all seeds leave every bin as it is.
    pub fn drawn(&self, seed: u64) -> R<PublicState> {
        let mut s = self.state.clone();
        let sw = s.board.switches;
        if !sw.on(bot_sim::equipment_switches::MUNITIONS) { return Err("drawn loadouts need the rule switch MUNITIONS (BOT_EQUIPMENT_RULES, 32)".into()); }
        if !munition6::scenario_draws(seed) { return Ok(s); }
        let sides = [0, 1].map(|t| munition6::side_of(&s.mechs, t));
        for (m, (text, given)) in s.mechs.iter_mut().zip(&self.texts) {
            if !given.is_empty() { continue; }
            let loadout = munition6::draw(sw, m, text, sides[m.team as usize], seed);
            munition6::load(sw, m, text, &loadout).map_err(|e| format!("{}: {e}", m.name()))?;
        }
        Ok(s)
    }
}

pub fn load(path: &Path, data: &Path) -> R<Start> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_stem().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let (mut board, mut mechs, mut designs, mut texts) = (None, vec![], vec![], vec![]);
    for (n, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        let at = |e: String| format!("{} line {}: {e}", path.display(), n + 1);
        if line.is_empty() || line.starts_with('#') { continue; }
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match word {
            "board" if board.is_none() => {
                let beside = path.with_file_name(rest.trim());
                let file = data.join(rest.trim());
                board = Some(read_board(if file.is_file() { &file } else { &beside }).map_err(at)?);
            }
            "unit" => {
                if mechs.len() >= 16 { return Err(at("more than 16 units".into())); }
                let (rest, loadout) = munition6::split_entry(rest);
                let mut m = read_unit(rest, data, &mechs).map_err(at)?;
                let text = text_of(rest, data).unwrap_or_default();
                munition6::load(EquipmentSwitches::of_program().for_units(std::slice::from_ref(&m), false), &mut m, &text, loadout.trim()).map_err(at)?;
                mechs.push(m);
                designs.push(bot_sim::battle_value::Design::parse(&text).ok());
                texts.push((text, loadout.trim().to_string()));
            }
            _ => return Err(at(format!("expected one `board` line and `unit` lines, found `{word}`"))),
        }
    }
    let mut board = board.ok_or_else(|| format!("{}: no board", path.display()))?;
    board.switches = board.switches.for_units(&mechs, false);
    let mut state = PublicState { board, mechs, order: vec![], focus: [None; 2] };
    let whole = |e: &str| format!("{}: {e}", path.display());
    if !alive(&state, 0) || !alive(&state, 1) { return Err(whole("each side needs a unit")); }
    if let Some(i) = state.mechs.iter().position(|m| !state.board.in_bounds(m.pos)) {
        return Err(whole(&format!("{} is not on the board", label(&state, i))));
    }
    bot_sim::bldfall6::stand_placed(&state.board, &mut state.mechs);
    if overlap(&state) { return Err(whole("two units in one hex")); }
    state.validate().map_err(|e| whole(&e))?;
    Ok(Start { name, state, designs: std::sync::Arc::new(designs), texts })
}

/// The unit's file, from which its Battle Value is worked out during the game too.
fn text_of(text: &str, data: &Path) -> Option<String> {
    let (_, file) = text.split_once(" file ")?;
    let bytes = fs::read(data.join(file.trim())).ok()?;
    Some(bytes.iter().map(|&b| b as char).collect())
}

fn read_board(path: &Path) -> R<Board> {
    let text = fs::read(path).map_err(|e| format!("board {}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&text);
    board_of(&text, EquipmentSwitches::of_program())
}

/// The board of a file's text. With STRUCTURES its buildings, walls and bridges stand on it.
pub fn board_of(text: &str, switches: EquipmentSwitches) -> R<Board> {
    if let Some(terrain) = unknown_terrain(text, switches) { return Err(format!("the board has {terrain}, which the bots do not know")); }
    Board::from_megamek_board_str_under(text, switches)
}

/// The first terrain in a board file that the bots do not know. The lobby of the MegaMek package refuses the same, and
/// structures always.
fn unknown_terrain(text: &str, switches: EquipmentSwitches) -> Option<String> {
    for line in text.lines().filter(|l| l.trim_start().starts_with("hex ")) {
        for token in line.split('"').nth(1).unwrap_or("").split(';').map(str::trim).filter(|t| !t.is_empty()) {
            let mut parts = token.split(':');
            let name = parts.next().unwrap_or("");
            let level: i32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
            let known = match name {
                "woods" | "smoke" | "fire" => level <= 2,
                "foliage_elev" => level == 2,
                "rough" => level <= 1,
                "water" | "pavement" | "road" | "ice" | "arms" | "legs" | "fluff" | "road_fluff" | "ground_fluff" | "water_fluff"
                    | "incline_top" | "incline_bottom" | "incline_high_top" | "incline_high_bottom" | "deployment_zone" => true,
                _ => switches.on(bot_sim::equipment_switches::STRUCTURES) && bot_sim::bldload6::TOKENS.contains(&name),
            };
            if !known { return Some(format!("`{token}`")); }
        }
    }
    None
}

fn read_unit(text: &str, data: &Path, before: &[Mech]) -> R<Mech> {
    let (fields, file) = text.split_once(" file ").ok_or("a unit needs `file` and its path at the end of the line")?;
    let words: Vec<_> = fields.split_whitespace().collect();
    let side = match words.first() { Some(&"1") => 0u8, Some(&"2") => 1, _ => return Err("the side must be 1 or 2".into()) };
    if words.len() != 11 { return Err("a unit needs hex, facing, gunnery, piloting, bv and file".into()); }
    let field = |key: &str| words[1..].chunks(2).find(|w| w[0] == key).map(|w| w[1]).ok_or(format!("the unit has no `{key}`"));
    // The numbers MegaMek's league games give: 101, 102, ... and 201, 202, ...
    let id = 100 * (side + 1) + 1 + before.iter().filter(|m| m.team == side).count() as u8;
    let path = data.join(file.trim());
    let mut m = design(&path, id, side).map_err(|e| format!("{}: {e}", file.trim()))?;
    (m.gunnery, m.piloting) = (number(field("gunnery")?)?, number(field("piloting")?)?);
    if m.gunnery > 8 || m.piloting > 8 { return Err("gunnery and piloting go from 0 to 8".into()); }
    m.bv = match field("bv")? {
        "auto" if EquipmentSwitches::of_program().on(bot_sim::equipment_switches::STRUCTURES) => {
            let design = bot_sim::battle_value::Design::parse(&text_of(text, data).ok_or("missing unit file")?)
                .map_err(|_| "cannot compute the starting battle value")?;
            design.live_value(&m).try_into().map_err(|_| "starting battle value too large")?
        }
        value => number(value)?,
    };
    let hex = field("hex")?;
    if hex.len() < 4 || hex.len() % 2 != 0 || !hex.is_ascii() { return Err(format!("`{hex}` is not a hex number like 0307")); }
    let (x, y) = hex.split_at(hex.len() / 2);
    m.pos = Coord::new(number::<i16>(x)? - 1, number::<i16>(y)? - 1);
    let facing = field("facing")?;
    m.facing = FACINGS.iter().position(|f| *f == facing).ok_or(format!("`{facing}` is not one of {}", FACINGS.join(" ")))? as u8;
    Ok(m)
}

/// A unit file, refused if it carries anything the simulator does not model.
pub fn design(path: &Path, id: u8, side: u8) -> R<Mech> {
    let m = mtf::parse_mtf_file(path, id, side).map_err(|e| e.to_string())?;
    let missing = unmodelled(path, &m);
    if missing.is_empty() { Ok(m) } else { Err(format!("not supported: {}", missing.join(", "))) }
}

#[test]
fn the_value_of_a_whole_unit_is_the_one_megamek_shows() {
    let meks = PathBuf::from(env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    let data = meks.parent().and_then(Path::parent).unwrap();
    let mut units = 0;
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let starts = [package.join("starts"), package.join("play/starts")].into_iter().find(|p| p.is_dir()).unwrap();
    for file in fs::read_dir(starts).unwrap() {
        let start = load(&file.unwrap().path(), data).unwrap();
        for (m, design) in start.state.mechs.iter().zip(start.designs.iter()) {
            assert_eq!(design.as_ref().unwrap().live_value(m), u32::from(m.bv), "{} in {}", m.name(), start.name);
            units += 1;
        }
    }
    assert!(units >= 20);
}

#[test]
fn sixteen_meks_have_distinct_ids() {
    let meks = PathBuf::from(env::var("BOT_TEST_MEKS").unwrap());
    let data = meks.parent().unwrap().parent().unwrap();
    let path = env::temp_dir().join(format!("large-start-{}.txt", std::process::id()));
    let mut text = String::from("board boards/GrassLands/16x17 Grasslands Open Terrain 2.board\n");
    for i in 1..=16 {
        let side = if i <= 10 { 1 } else { 2 };
        text.push_str(&format!("unit {side} hex {i:02}01 facing S gunnery 4 piloting 5 bv 1605 file mekfiles/meks/3039u/Awesome AWS-8Q.mtf\n"));
    }
    fs::write(&path, text).unwrap();
    let state = load(&path, data).unwrap().state;
    assert_eq!(state.mechs.iter().map(|m| m.id).collect::<std::collections::HashSet<_>>().len(), 16);
}
