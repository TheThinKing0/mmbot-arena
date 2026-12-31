// Wire6.java and X6.java supply the equipment state and declarations for this snapshot.
// Only requests carrying WIRE6 receive extended answers.
use bot_sim::unit_file::Item;
use bot_sim::x6::Named as _;

/// Every admitted item must specify whether a snapshot needs equipment rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wire6 {
    /// The base rows carry the full state (slots, armour, bins).
    Fixed,
    /// Its state is in the v6 rows: played only in a request that has them.
    Rows,
}

fn wire6_item(item: Item) -> Wire6 {
    use Wire6::*;
    match item {
        Item::AdvancedSinks | Item::PulseModule | Item::EmergencyCoolant => Rows,
        Item::VehicularGear => Fixed,
        Item::IndustrialMek => Rows,
        Item::CarriedOnly | Item::TripleStrengthMyomer | Item::XxlEngine | Item::HeavyDutyGyro | Item::ProtoMechAutocannon
        | Item::AngelEcm | Item::Thunderbolt | Item::Torpedo | Item::ErFlamer | Item::HeavyFlamer | Item::Apollo | Item::ReactiveArmour
        | Item::PartialWing | Item::SuperCooledMyomer | Item::Rifle | Item::ChemicalLaser | Item::OtherPlasmaRifle
        | Item::ActuatorEnhancement | Item::Talons | Item::UnloadedWorkGear | Item::ExtendedFuelTank | Item::MekBPrimitivePpc => Fixed,
        Item::RotaryAutocannon | Item::StealthArmour | Item::SignatureSystem | Item::RocketLauncher | Item::OneShotLauncher
        | Item::MachineGunArray | Item::Magshot | Item::SilverBulletGauss | Item::SpecialStructure | Item::SpecialArmour
        | Item::CoolantPod | Item::RadicalHeatSinks | Item::PpcCapacitor | Item::LaserAms | Item::BombastLaser | Item::MPod
        | Item::Apds | Item::BlueShield | Item::Vibroblade | Item::Shield | Item::Narc | Item::INarc | Item::Quad | Item::QuadTurret => Rows,
        Item::TsempAndTaser | Item::ShortRangeEw | Item::LocalTurret | Item::MekMortar | Item::ImprovedAtm => Rows,
        Item::DroneControl | Item::InterfaceCockpit | Item::VehicleFlamerGun => Fixed,
        Item::ExternalArmour | Item::Patchwork => Rows,
        Item::DonorSections | Item::LaserEnhancement | Item::C3Sensors | Item::RamPlate | Item::RiscOverride => Fixed,
        Item::ArrowIV | Item::ArtilleryCannon | Item::ArmouredComponent | Item::HarJel | Item::Lance | Item::Spikes | Item::SpecialMunition | Item::MekBWeapons | Item::MekBPrototypes | Item::MekBTools | Item::MekBMovement => Rows,
    }
}

fn wire6_items(items: &[Item]) -> bool {
    items.iter().any(|&i| bot_sim::unit_file::admitted(i) && wire6_item(i) == Wire6::Rows)
}

// ---- the request ----

/// Takes a row of the v6 wire out of the request. What main's reader knows of a widened row goes to `meta` in main's form
/// and in its place; the rest goes to `six`. False: the row is main's own, untouched.
fn wire6_take(t: &[&str], meta: &mut Vec<Vec<String>>, six: &mut Vec<Vec<String>>) -> R<bool> {
    let row = |f: &[&str]| f.iter().map(|s| s.to_string()).collect::<Vec<String>>();
    match (t[0], t.len()) {
        // IVSPOT id [x y]: a unit of ours that spots a hex for an Arrow IV; without the hex, one that this client does not know.
        ("IV6" | "IVNOW", _) | ("IVSPOT", 2 | 4) | ("IVHEX1", 6) | ("IVLOCK1", 4) => six.push(row(t)),
        ("WIRE6", 2) if t[1] == "2" => six.push(row(t)),
        ("WIRE6", _) => return Err("another version of the v6 rows".into()),
        // SIDE with four fields is v6's chosen sight line; main's SIDE, of a deployment, has two.
        ("INIT1" | "CONSOLE1" | "MINE" | "MINER" | "C3V1" | "C3E1" | "C3" | "X6" | "DECL6" | "POSE" | "PAVED" | "JUNGLE" | "BLD" | "SPAN" | "BSIGHT" | "STEP" | "TAGD" | "SIGHT" | "DISPLACE", _) | ("SIDE", 4) => six.push(row(t)),
        // Core pp.78,194,196. Keep the legacy geometry in main's decoder. Bind
        // the weapon to this accepted action, regardless of which side proposed it.
        ("CDORDER", 9) => {
            meta.push(row(&t[..8]));
            six.push(row(&["CDORDER", t[2], t[8]]));
        }
        // WARM id outside magma total [movement in that total]
        ("WARM", 5 | 6) => {
            meta.push(row(&t[..4]));
            let mut own = row(&t[..2]);
            own.extend(row(&t[4..]));
            six.push(own);
        }
        ("XSPOT", 6) if t[2] == "H" => meta.push(row(t)),
        // XHEX id loc:slot x y secondary twist kind [mode actor [line spotLine]]
        ("XHEX", 12) => {
            meta.push(row(&t[..7]));
            six.push(row(&["XHEX",t[1],t[2],t[7],t[8],t[9],t[10],t[11]]));
        }
        ("XHEX", 10) => {
            meta.push(row(&t[..7]));
            six.push(row(&["XHEX",t[1],t[2],t[7],t[8],t[9]]));
        }
        ("XHEX", 8) => {
            meta.push(row(&t[..7]));
            six.push(row(&["XHEX", t[1], t[2], t[7]]));
        }
        // The same, indirect at a structure: the unit that spots it.
        ("XHEX", 9) => {
            meta.push(row(&t[..7]));
            six.push(row(&["XHEX", t[1], t[2], t[7], t[8]]));
        }
        // Loads from 128 are v6's: 128 + munition + 32 x form.
        ("ROUNDS" | "LOAD", 3) => {
            let named = |e: &&str| e.rsplit_once(':').and_then(|x| x.1.parse::<u16>().ok()).is_some_and(|n| n >= 128);
            let (new, old): (Vec<&str>, Vec<&str>) = t[2].split(',').partition(named);
            if new.is_empty() {
                return Ok(false);
            }
            if !old.is_empty() {
                meta.push(row(&[t[0], t[1], old.join(",").as_str()]));
            }
            six.push(row(&[t[0], t[1], new.join(",").as_str()]));
        }
        // PDECL id target kind twist marked: `On` behind a name is an active vibroblade; the leg of a kick; a quad's mule kick.
        // A target `x,y` is the structure in that hex: main's row then names the attacker itself, as the simulator does.
        ("PDECL", 6) => {
            // KickLeft and KickRight are native BOT2, even before the header.
            if !t[2].contains(',') && matches!(t[3], "KickLeft" | "KickRight") {
                meta.push(row(t));
                return Ok(true);
            }
            let (kind, active) = t[3].strip_suffix("On").map_or((t[3], "0"), |k| (k, "1"));
            let leg = match kind {
                "KickLeft" | "MuleLeft" => "1",
                "KickRight" | "MuleRight" => "2",
                _ => "0",
            };
            let place = t[2].contains(',').then_some(t[2]);
            if active == "0" && leg == "0" && place.is_none() {
                return Ok(false);
            }
            let nth = meta.iter().filter(|r| r[0] == "PDECL").count().to_string();
            meta.push(row(&[t[0], t[1], if place.is_some() { t[1] } else { t[2] }, kind, t[4], t[5]]));
            let mut more = vec!["PDECL", nth.as_str(), active, leg];
            more.extend(place);
            six.push(row(&more));
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Requires the matching generated v6 bridge. The STRUCTURES bit is still
/// checked by bldwire6 on every structure row.
const WIRE6_STRUCTURES: bool = true;

/// Core p.133. A collapse may leave its mover standing, even when it removed
/// the last building. The simulator uses the paid window itself in that
/// case. No synthetic building table is needed.
fn wire6_continuation(b: &Board, six: &[Vec<String>], at: Coord, paid: u8, kind: &str) -> bool {
    WIRE6_STRUCTURES && kind == "MOVE" && paid > 0 && b.in_bounds(at)
        && b.switches.on(bot_sim::equipment_switches::STRUCTURES)
        && six.iter().any(|r| r[0] == "WIRE6")
        && (b.has_bld() || !b.hexes.iter().any(|h| h.building_class != 0))
}

/// Core pp.53, 134. Check the actual path, including each bridge choice,
/// instead of finding another path to the same coordinates on a different floor.
fn wire6_ground_end(b: &Board, m: &Mech, mv: &MoveCandidate) -> bool {
    let steps = bot_sim::bldmove6::stages(b, m, mv);
    steps.last().map_or((m.pos, m.x6().stand), |s| (s.hex, s.stand)) == (mv.dest, mv.x6().stand)
}

/// The gate, then `wire6_lay`.
fn wire6_board(six: &[Vec<String>], b: &mut Board) -> R<()> {
    if !WIRE6_STRUCTURES && six.iter().any(|r| matches!(r[0].as_str(), "BLD" | "SPAN" | "BSIGHT")) {
        return Err("a board with buildings or bridges is not played by the live bot yet".into());
    }
    wire6_lay(six, b)
}

/// The reader of structures, after the HEX rows and before the units. BLD and SPAN rows need the switch STRUCTURES:
/// without it the request is refused. Once one is there every building of a HEX row must have its BLD row, and every bridge its span,
/// so that no rule meets half a structure; a request without any is release 0.1.3's, its HEX rows read as there. PAVED is read under ROADS, JUNGLE under AVALANCHE; else a road and heavy jungle are release
/// 0.1.3's.
fn wire6_lay(six: &[Vec<String>], b: &mut Board) -> R<()> {
    use bot_sim::bld6::BRIDGE;
    use bot_sim::equipment_switches::{AVALANCHE, ROADS, STRUCTURES};
    for r in six.iter().filter(|r| matches!(r[0].as_str(), "BLD" | "SPAN" | "BSIGHT")) {
        bot_sim::bldwire6::read(&r.join("\t"), b)?;
    }
    fn place(b: &Board, r: &[String]) -> R<Coord> {
        let [_, x, y, ..] = r else { return Err("a ground row without its hex".into()) };
        let c = Coord::new(number(x)?, number(y)?);
        if b.in_bounds(c) { Ok(c) } else { Err(format!("{} off the board", r[0])) }
    }
    let (width, len) = (b.width as usize, b.hexes.len());
    let every = || (0..len).map(|i| Coord::new((i % width) as i16, (i / width) as i16));
    if b.switches.on(ROADS) && !six.is_empty() {
        // A dirt road has no row: it leads nowhere as pavement (Core p.53).
        for c in every() {
            if b.get(c).road {
                b.set_exits(c, 0);
            }
        }
        for r in six.iter().filter(|r| r[0] == "PAVED") {
            let c = place(b, r)?;
            let exits: u8 = number(r.get(3).ok_or("PAVED exits")?)?;
            if exits > 63 || r.len() != 4 || !b.get(c).road {
                return Err("PAVED row".into());
            }
            b.set_exits(c, exits);
        }
    }
    if b.switches.on(AVALANCHE) {
        for r in six.iter().filter(|r| r[0] == "JUNGLE") {
            let c = place(b, r)?;
            b.set_jungle(c);
        }
    }
    if !b.switches.on(STRUCTURES) || !six.iter().any(|r| matches!(r[0].as_str(), "BLD" | "SPAN" | "BSIGHT")) {
        return Ok(());
    }
    for c in every() {
        let (h, s) = (b.get(c), b.bld(c));
        let bridge = s.class != 0 && s.kind == BRIDGE;
        if (h.building_class != 0) != (s.class != 0 && !bridge) {
            return Err(format!("the HEX and BLD rows of {},{} do not agree on a building", c.x, c.y));
        }
        if i16::from(h.elevation) + i16::from(s.levels.max(s.deck)) > 120 {
            return Err(format!("the structure at {},{} is too high", c.x, c.y));
        }
        if bridge && s.deck == 0 && h.water == 0 && h.ice.is_none() {
            return Err(format!("the bridge at {},{} lies on the ground: a road (Core p.53)", c.x, c.y));
        }
        let of = |k: usize| b.spans().get(k).is_some_and(|x| x.original.contains(&c) && !x.destroyed.contains(&c));
        if bridge && !of(s.span.into()) || !bridge && (0..b.spans().len()).any(of) {
            return Err(format!("the SPAN and BLD rows of {},{} do not agree on a bridge", c.x, c.y));
        }
    }
    Ok(())
}

/// Where the X6 row says that the unit stands, `MechX6::stand`: Java takes it from the unit's elevation, which no row of main has.
fn wire6_stand(six: &[Vec<String>], id: i32) -> R<u8> {
    let row = six.iter().find(|r| r[0] == "X6" && r.get(1).and_then(|v| v.parse::<i32>().ok()) == Some(id));
    row.and_then(|r| r.iter().find_map(|f| f.strip_prefix("stand="))).map_or(Ok(0), |v| number(v))
}

/// Two units in one hex that do not stand in one place: one on the roof or deck, one below.
fn wire6_apart(six: &[Vec<String>], b: &Board, hex: Coord, one: i32, other: i32) -> bool {
    if !b.has_bld() {
        return false;
    }
    let (Ok(x), Ok(y)) = (wire6_stand(six, one), wire6_stand(six, other)) else { return false };
    !bot_sim::bld6::same_place(b, (hex, x), (hex, y))
}

fn wire6_read_snapshot(s: &mut Snap, needed: bool) -> R<()> {
    if s.units.iter().any(bot_sim::area6::armed) && !s.six.iter().any(|r|r[0]=="WIRE6" && r.get(1).is_some_and(|v|v=="2")) {
        return Err("cannon requires WIRE6 version 2".into());
    }
    if s.six.is_empty() {
        if matches!(s.kind.as_str(), "STEP" | "TAG" | "SIGHT" | "DISPLACE") {
            return Err("v6 request without WIRE6".into());
        }
        if needed {
            return Err("a design with new equipment needs the rows of the v6 wire (-Dqueen.x6=true)".into());
        }
        if !bot_sim::unit_file::ADMITTED.is_empty() {
            imported_movement_heat(&mut s.units);
        }
        return Ok(());
    }
    if !s.six.iter().any(|r| r[0] == "WIRE6") {
        return Err("v6 rows without WIRE6".into());
    }
    let six = std::mem::take(&mut s.six);
    let read = wire6_rows(s, &six, needed);
    s.six = six;
    read
}

// Core pp.204–205, 209. Damage masks, WINDOW and any X6 overrides must all be in place.
fn imported_movement_heat(units: &mut [Mech]) {
    for m in units.iter_mut().filter(|m| m.alive) {
        let x = m.x6();
        if x.wing != 0 || x.scm != 0 || x.rhs != 0 || m.engine_type == bot_sim::mech::EngineType::XXL {
            m.movement_heat = bot_sim::build6::movement_heat(m, m.move_mode, m.hexes_moved);
        }
    }
}

/// The IVSPOT rows as spot orders.
fn arrow_spots6(s: &Snap) -> R<Vec<bot_sim::target6::SpotOrder>> {
    use bot_sim::target6::Target;
    let mut out: Vec<bot_sim::target6::SpotOrder> = vec![];
    for r in s.six.iter().filter(|r| r[0] == "IVSPOT") {
        let i = actor_index(&s.ids, &r[1])?;
        if s.units[i].team != 0 || out.iter().any(|x| x.0 == i) { return Err("IVSPOT unit".into()); }
        out.push((i, if r.len() == 2 { Target::Unknown } else {
            let at = Coord::new(number(&r[2])?, number(&r[3])?);
            if !s.b.in_bounds(at) { return Err("IVSPOT hex".into()); }
            Target::Clear(at)
        }));
    }
    Ok(out)
}

fn wire6_rows(s: &mut Snap, six: &[Vec<String>], needed: bool) -> R<()> {
    // The bot has side zero in Snap. Keep redacted records in six for
    // the second-sample check. A policy never reconstructs an enemy hex.
    if six.iter().any(|r| matches!(r[0].as_str(),"IV6"|"IVNOW")) {
        s.b.incoming = bot_sim::arrow6::wire::read(six, s.round.try_into().map_err(|_| "flight round")?,
            &s.ids, &s.units, &s.b, bot_sim::arrow6::wire::Audience::Side(0))?;
    }
    for row in six.iter().filter(|r| matches!(r[0].as_str(),"IVHEX1"|"IVLOCK1")) {
        let at = bot_sim::hex::Coord::new(number(&row[1])?, number(&row[2])?);
        if !bot_sim::arrow_payload::enabled() || !s.b.in_bounds(at) { return Err("Arrow payload position".into()); }
        if row[0] == "IVLOCK1" {
            s.b.arrow_locks.push((0,at,number(&row[3])?));
        } else {
            let (smoke,fire,base): (u8,u8,u8) = (number(&row[3])?,number(&row[4])?,number(&row[5])?);
            if smoke > 3 || fire > 3 || base > 2 {return Err("Arrow payload age".into())}
            let h = s.b.get_mut(at);
            (h.smoke_iv,h.inferno_iv,h.smoke) = (smoke,fire,base);
            bot_sim::fire_smoke::set_haze(h);
        }
    }
    s.b.sight_round = s.round.max(1) as u32;
    if bot_sim::arrow_payload::enabled() {
        s.b.arrow_after = s.limit.map(|clock| clock.after);
    }
    s.b.switches = s.b.switches.for_units(&s.units, !s.b.incoming.is_empty());
    let switches = s.b.switches;
    let mut seen = HashSet::new();
    let mut gained = Vec::new();
    let mut consoles = HashSet::new();
    let mut initiative = false;
    for r in six {
        match r[0].as_str() {
            "MINER" => {
                let [_, id, player] = r.as_slice() else { return Err("MINER fields".into()) };
                if !switches.on(bot_sim::equipment_switches::MINES) { return Err("mines disabled".into()); }
                let p: i32 = number(player)?;
                let m = &mut s.units[actor_index(&s.ids, id)?];
                if p < 0 || p == i32::MAX || m.x6().mine_player != 0 { return Err("invalid MINER".into()); }
                m.x6_mut().mine_player = p as u32 + 1;
            }
            "MINE" => bot_sim::mines6::read_row(&s.b, &r.iter().map(String::as_str).collect::<Vec<_>>())?,
            "INIT1" => {
                let [_, a, b, d, e, loss] = r.as_slice() else { return Err("INIT1 fields".into()) };
                if initiative { return Err("repeated INIT1".into()); }
                initiative = true;
                let die = match (number::<i8>(d)?, number::<i8>(e)?) {
                    (-1, -1) => None,
                    (a @ 0..=6, b @ 0..=6) => Some([a as u8, b as u8]),
                    _ => return Err("INIT1 die".into()),
                };
                let mut next = bot_sim::rows::Initiative { base: [number(a)?, number(b)?], die };
                match loss.as_str() {
                    "-1" => (),
                    "0" | "1" if die.is_some() => next.after(number(loss)?),
                    _ => return Err("INIT1 loser".into()),
                }
                if bot_sim::rows::enabled() { s.b.initiative = next; }
            }
            "CONSOLE1" => {
                let [_, id, seat, g, p, hits, down, ko] = r.as_slice() else { return Err("CONSOLE1 fields".into()) };
                let i = actor_index(&s.ids, id)?;
                let [seat, g, p, hits, down, ko]: [u8; 6] =
                    [number(seat)?, number(g)?, number(p)?, number(hits)?, number(down)?, number(ko)?];
                if !consoles.insert(i) || seat > 1 || g > 12 || p > 12 || hits > 6 || down > 1 || ko > 1 {
                    return Err("CONSOLE1 invalid or repeated".into());
                }
                let m = &mut s.units[i];
                if m.alive && bot_sim::rows::enabled() {
                    if m.cockpit != bot_sim::mech::COCKPIT_CONSOLE { return Err("CONSOLE1 cockpit".into()); }
                    m.console_seat = seat != 0;
                    m.crew2 = bot_sim::equipment_rules::Warrior {
                        hits, unconscious: down != 0, ko_this_round: ko != 0, pending_con: false,
                    };
                    m.x6_mut().console_skill = [g + 1, p + 1];
                }
            }
            // X6 id 2 name=n,n ...
            "X6" => {
                if r.len() < 3 || r[2] != "2" {
                    return Err("X6 version".into());
                }
                let i = actor_index(&s.ids, &r[1])?;
                if !seen.insert(i) {
                    return Err("X6 row repeated".into());
                }
                if s.units[i].alive {
                    wire6_unit(&mut s.units[i], switches, &r[3..])?;
                }
            }
            // Core pp.102–103,204. MegaMek adds movement to this total at
            // movement end. Split only after importing all equipment damage.
            "WARM" => {
                let i = actor_index(&s.ids, &r[1])?;
                let total = number::<u32>(&r[2])?.min(255) as u8;
                let movement = r.get(3).map(|v| number::<u8>(v)).transpose()?;
                if movement.is_some_and(|v| v > total) { return Err("WARM movement exceeds total".into()); }
                gained.push((i, total, movement));
            }
            "ROUNDS" => wire6_bins(&mut s.units[actor_index(&s.ids, &r[1])?], &r[2])?,
            "LOAD" => {
                let m = &mut s.units[actor_index(&s.ids, &r[1])?];
                for gun in r[2].split(',') {
                    let (key, load) = gun.rsplit_once(':').ok_or("LOAD gun")?;
                    let Some(w) = wire6_load_mount(m, key, load)? else { continue };
                    if bot_sim::table6::one_shot(m, w) {
                        // Both seats see the declared round. Check the public sheet
                        // regardless of whether it comes before or after LOAD.
                        let field = format!("w@{}.round=", wire6_place(m, w as u8).ok_or("LOAD slot")?);
                        if six.iter().filter(|x| x[0] == "X6" && x.get(1) == r.get(1))
                            .flat_map(|x| x.iter().skip(3)).filter_map(|v| v.strip_prefix(&field))
                            .any(|v| v != load) { return Err("integral LOAD disagrees with X6".into()); }
                        wire6_integral(m, w, load, bot_sim::unit_file::admitted(Item::SpecialMunition))?;
                        continue;
                    }
                    let (form, sent) = wire6_load(load, m.weapons[w].wtype)?;
                    if mml_form(m.weapons[w].wtype) != 0 {
                        // Core p.186. loads() orders LRM before SRM, Java numbers them 1 and 2.
                        if !(1..=2).contains(&form) || !m.set_load(w, form - 1) {
                            return Err("LOAD MML form".into());
                        }
                    } else if form != 3 * usize::from(bot_sim::table6::is_torpedo(m, w)) {
                        return Err("LOAD form".into());
                    }
                    if !(0..m.num_ammo as usize).any(|i| bot_sim::fire6::bin_feeds(m, w, i)
                        && same_munition(m.ammo[i].munition, sent)) {
                        return Err("LOAD without matching rounds".into());
                    }
                }
            }
            // POSE id twist flipped: a posture taken with TAG holds in the Ranged Attack Phase (Core p.53). Without the TAG
            // step the simulator has no such posture, as in release 0.1.3.
            "POSE" => {
                let [_, id, twist, flipped] = r.as_slice() else { return Err("POSE fields".into()) };
                let mut d = bot_sim::tag6::TagShot::pass(actor_index(&s.ids, id)?);
                d.posture = if flag(flipped)? { bot_sim::combat::ARMS_REVERSED } else { number(twist)? };
                d.weapons = 1; // a posture is taken only with a shot
                if s.units[d.unit].twist_limit(d.posture)!=d.posture && d.posture != bot_sim::combat::ARMS_REVERSED {
                    return Err("POSE twist".into());
                }
                if switches.on(bot_sim::equipment_switches::TAG_STEP) {
                    bot_sim::tag6::declare(&mut s.units, &d);
                }
            }
            "CDORDER" => {
                let [_, id, value] = r.as_slice() else { return Err("CDORDER weapon fields".into()) };
                let i = actor_index(&s.ids, id)?;
                let weapon = number::<u8>(value)?;
                let m = &mut s.units[i];
                if weapon > 2 || m.charge.is_none_or(|order| order.dfa) {
                    return Err("invalid charge weapon".into());
                }
                // X6 can also describe the pending action. Check both copies, even for NONE.
                if six.iter().filter(|x| x[0] == "X6" && x.get(1) == Some(id))
                    .flat_map(|x| x.iter().skip(3)).filter_map(|x| x.strip_prefix("charge_weapon="))
                    .any(|v| v != value) {
                    return Err("charge weapon disagrees with CDORDER".into());
                }
                if weapon != m.x6().charge_weapon { m.x6_mut().charge_weapon = weapon; }
            }
            // Read with their request: `wire6_declared`, `wire6_struck`, `wire6_step`, `wire6_tag`.
            "XHEX" if r.len()==8 => {
                let i=actor_index(&s.ids,&r[1])?;
                let h=s.meta.iter().find(|h| h.len()==7 && h[0]=="XHEX" && h[1]==r[1] && h[2]==r[2])
                    .ok_or("missing XHEX coordinates")?;
                let at=Coord::new(number(&h[3])?,number(&h[4])?);
                s.b.keep_hex_side(&s.units[i],at,number(&r[6])?)?;
                if r[4]=="I" {
                    let k=actor_index(&s.ids,&r[5])?;
                    s.b.keep_hex_side(&s.units[k],at,number(&r[7])?)?;
                } else if r[7]!="0" {return Err("spot line on direct shot".into());}
            }
            "IV6" | "IVNOW" | "IVSPOT" | "IVHEX1" | "IVLOCK1" | "WIRE6" | "C3V1" | "C3E1" | "C3" | "XHEX" | "DECL6" | "PDECL" | "TAGD" | "STEP" | "SIGHT" | "DISPLACE" => {}
            // Read with the board: `wire6_board`.
            "PAVED" | "JUNGLE" | "BLD" | "SPAN" | "BSIGHT" => {}
            // A chosen side of a sight line: the choice is not built (SIDE_CHOICE, WAVE2.md decision 4).
            "SIDE" => {}
            _ => return Err("unknown v6 row".into()),
        }
    }
    for i in (0..s.units.len()).filter(|&i| s.units[i].alive).collect::<Vec<_>>() {
        use bot_sim::bld6::{BRIDGE, DECK, GROUND, INSIDE, ROOF, STANDARD, UNDER};
        let (stand, at) = (wire6_stand(six, s.ids[i])?, s.units[i].pos);
        let id = s.ids[i].to_string();
        let placed = s.units[i].walk_on == 0 && !s.meta.iter().any(|r| r[0] == "PLACE" && r.get(1) == Some(&id));
        let b = s.b.bld(at);
        let fits = match stand {
            GROUND => b.class == 0 || !placed,
            INSIDE => placed && b.class != 0 && b.kind == STANDARD,
            ROOF => placed && b.class != 0 && b.kind != BRIDGE,
            DECK | UNDER => placed && b.class != 0 && b.kind == BRIDGE,
            _ => false,
        };
        if !fits {
            return Err(format!("unit {id} stands at {stand}, which its hex does not have"));
        }
        if stand != GROUND {
            bot_sim::bldhit6::put(&mut s.units[i], (at, stand));
        }
    }
    if let Some(i) = (0..s.units.len()).find(|&i| s.units[i].alive && (needed || bot_sim::fire6::settles(&s.units[i])) && !seen.contains(&i)) {
        return Err(format!("no X6 row for unit {}", s.ids[i]));
    }
    // Resolve Java ids after UNIT/GONE and switches after X6. A knocked-out master
    // may still be named by its children. Never silently accept live links on the old rules.
    let network = bot_sim::c3net6::mixed::Network::read(&s.b, &s.ids, &s.units, six)?;
    for r in six.iter().filter(|r| r[0] == "C3") {
        if !switches.on(bot_sim::equipment_switches::C3) || !switches.on(bot_sim::equipment_switches::TAG_STEP) {
            return Err("C3 needs C3 and TAG_STEP".into());
        }
        let [_, id, net, parent, port, kind, place, off, cut, local, rear] = r.as_slice() else { return Err("C3 fields".into()) };
        let i = actor_index(&s.ids, id)?;
        if !seen.contains(&i) { return Err("C3 without X6".into()); }
        let parent = if parent == "-" { None } else {
            Some(network.resolve(&s.ids, &s.units, number(parent)?, s.units[i].team)?)
        };
        let (loc, slot) = place.split_once(':').ok_or("C3 location:slot")?;
        let chip = bot_sim::c3net6::Computer { kind: number(kind)?, loc: number(loc)?, slot: number(slot)?,
            off: flag(off)?, rear: flag(rear)? };
        let m = &mut s.units[i];
        let local = flag(local)?;
        let port: u8 = number(port)?;
        if port > 3 || parent.is_none() && port != 0 { return Err("invalid C3 port".into()); }
        let cut = flag(cut)?;
        if local && m.x6().c3_cut != cut { return Err("inconsistent C3 stealth".into()); }
        // Keep the original Mek API for scenario files. An external parent has
        // its own key above the Mek ID space and never needs a fake critical.
        let mek_parent = parent.and_then(|key| u8::try_from(key - 1).ok());
        if parent.is_some() && (local || chip.kind == bot_sim::c3net6::IMPROVED || number::<u16>(net)? == 0) {
            return Err("invalid C3 superior".into());
        }
        bot_sim::c3net6::install(m, number(net)?, mek_parent, chip, local)?;
        if !local {
            m.x6_mut().c3_parent = parent.unwrap_or(0);
            m.x6_mut().c3_port = port;
        }
        m.x6_mut().c3_cut = cut;
    }
    if !switches.on(bot_sim::equipment_switches::MINES) && s.units.iter().any(|m|
        m.ammo[..m.num_ammo as usize].iter().any(|b| b.munition.thunder() || b.munition == bot_sim::mech::Munition::ThunderIv)) {
        return Err("Thunder requires minefields".into());
    }
    if switches.on(bot_sim::equipment_switches::C3) {
        network.bind(&mut s.b, &s.units)?;
    }
    // Core pp.189, 207. The public action and the mount can describe
    // the same pending charge. Start a replay at the pre-declaration state.
    // Without a volley (PASS) there is no replay, so retain it on the mount.
    for r in six.iter().filter(|r| r[0] == "DECL6") {
        let id = r.get(1).ok_or("DECL6 fields")?;
        let m = &mut s.units[actor_index(&s.ids, id)?];
        let replay = s.meta.iter().any(|row| row[0] == "DECL" && row.get(1) == Some(id));
        for part in &r[2..] {
            if let Some(keys) = part.strip_prefix("e=") {
                for key in keys.split(',') {
                    let w = weapon_at(m, key)?;
                    if m.mount(w).charge == 2 { return Err("already charged".into()); }
                    m.x6_mut().mounts[w].charge = u8::from(!replay);
                }
            } else if let Some(value) = part.strip_prefix("q=") {
                if !replay {
                    let facing = number::<u8>(value)?;
                    if facing >= 6 || !bot_sim::quad6::has_turret(m) { return Err("DECL6 turret".into()); }
                    m.x6_mut().turret_facing = facing;
                }
            }
        }
    }
    imported_movement_heat(&mut s.units);
    for (i, total, movement) in gained {
        let m = &mut s.units[i];
        // With no itemized breakdown, retain the normal movement share
        // up to the total. The cooling decision uses the sum exactly once.
        m.movement_heat = movement.unwrap_or_else(|| m.movement_heat.min(total));
        m.weapon_heat_this_turn = total - m.movement_heat;
    }
    // The switches of ECM suites and probes changed what every unit sees.
    bot_sim::combat::refresh_pods(&s.b, &mut s.units);
    Ok(())
}

/// One X6 row into a unit fresh from its file. Java sends only what is not 0, and always the members named in `ALWAYS` for a
/// unit that carries the item. Record sheets are open (Core p.224): the rows of both sides are read alike.
// Core pp.90, 237. The view used for validating MP and PSRs defers just
// this phase's losses. Decisions still see every hit in the live X6 row.
fn wire6_tripod_views(s: &Snap, views: &mut [Option<Mech>]) -> R<()> {
    for (i,m) in s.units.iter().enumerate().filter(|(_,m)| m.alive && m.is_tripod()) {
        let pending = s.six.iter().find(|r| r[0]=="X6" && r[1].parse::<i32>()==Ok(s.ids[i]))
            .and_then(|r|r[3..].iter().find_map(|field|field.strip_prefix("cl_pending=")));
        if pending.is_none() && views[i].is_none() { continue; }
        let view=views[i].get_or_insert(*m);
        let mut cl=m.x6().center_leg;
        if let Some(data)=pending {
            let (lost,hits)=data.split_once(',').ok_or("invalid pending center leg")?;
            if flag(lost)? {cl[1]=cl[1].max(1);}
            cl[3] &= !number::<u8>(hits)?;
        }
        view.x6_mut().center_leg=cl;
        view.x6_mut().crew_down=m.x6().crew_down;
    }
    Ok(())
}

fn wire6_unit(m: &mut Mech, switches: bot_sim::equipment_switches::EquipmentSwitches, fields: &[String]) -> R<()> {
    use bot_sim::x6::{MOUNT_FCS_OFF, MOUNT_JAMMED, MOUNT_SPENT, SYS_ECM, SYS_PROBE};
    const PLAIN: [&str; 19] = ["external_cooling", "armor_half", "blue_turns", "sinks_off", "rhs", "rhs_uses", "cool_pods", "heat_order", "wing_hits", "scm_hits",
        "structure_half", "shield_da", "shield_dc", "shield_raised", "turret_facing", "turret_locked", "pods", "pods_new", "fired"];
    let file = *m.x6();
    // A design that release 0.1.3 plays keeps an empty record while no switch is on that asks a unit (S_INTERFACE.md, section 1). Of its row
    // only two things are read: the Narc pods that others put on it, and a suite or probe that is switched off.
    // A rotary gun, one-shot launcher or Bombast can have a zero record until its first use.
    let open = bot_sim::fire6::settles(m) || switches.asks();
    let turret = bot_sim::quad6::has_turret(m);
    let mut pivots = 0u32;
    let mut named: Vec<&str> = vec![];
    let (mut unjam, mut systems, mut blue_lost) = (false, None, false);
    for field in fields {
        let bad = |why: &str| format!("X6 {field}: {why}");
        let (name, text) = field.split_once('=').ok_or_else(|| bad("no value"))?;
        let values = text.split(',').map(|v| v.parse::<u64>()).collect::<Result<Vec<u64>, _>>().map_err(|_| bad("numbers expected"))?;
        if named.contains(&name) {
            return Err(bad("named twice"));
        }
        named.push(name);
        if let Some(place) = name.strip_prefix("w@") {
            // w@<location>.<slot>.<member>: a weapon by its first critical slot
            let p: Vec<&str> = place.split('.').collect();
            let [l, k, what] = p[..] else { return Err(bad("location.slot.member expected")) };
            let key = format!("{l}:{k}");
            if what == "turret1" {
                let [f @ 0..=5, lock @ 0..=1] = values[..] else { return Err(bad("turret facing,lock expected")) };
                let w = weapon_at(m, &key).map_err(|e| bad(&e))?;
                if wire6_place(m, w as u8) != Some(format!("{l}.{k}")) { return Err(bad("not the turret weapon's first slot")); }
                bot_sim::mek_turrets::read(m, w, f as u8, lock == 1, &mut pivots).map_err(bad)?;
                continue;
            }
            let [v] = values[..] else { return Err(bad("one number expected")) };
            // Core p.189. Older clients included the B-Pod's round and spent
            // bit. Both anti-infantry pods are inert slots in a Mek game.
            if what == "spent" && v <= 1 && crit_at(m, &key)? == CritSlot::AntiPersonnelPod { continue; }
            if what == "round" {
                let Some(w) = wire6_load_mount(m, &key, text).map_err(|e| bad(&e))? else { continue };
                if wire6_place(m, w as u8) != Some(format!("{l}.{k}")) { return Err(bad("not the launcher slot")); }
                wire6_integral(m, w, text, bot_sim::unit_file::admitted(Item::SpecialMunition)).map_err(|e| bad(&e))?;
                continue;
            }
            let w = weapon_at(m, &key).map_err(|e| bad(&e))?;
            if what == "pulse" && bot_sim::mek_c::enabled() {
                use bot_sim::mech::WeaponType::{Tsemp, TsempRepeating};
                let extra = match (m.weapons[w].wtype, v) {
                    (Tsemp | TsempRepeating, 1) => MOUNT_SPENT,
                    (Tsemp, 2) => MOUNT_SPENT | bot_sim::x6::MOUNT_RECHARGING,
                    _ => return Err(bad("invalid TSEMP recharge")),
                };
                m.x6_mut().mounts[w].flags |= extra;
                continue;
            }
            if !matches!(what, "jammed" | "spent" | "off" | "charge" | "guide_off" | "feed_broken") {
                return Err(bad("unknown member"));
            }
            if v > 2 || v == 2 && what != "charge" {
                return Err(bad("out of range"));
            }
            // A jammed Ultra autocannon is main's own matter: only a rotary gun can be cleared (Core p.183).
            if what == "feed_broken" {
                // Core p.191. A caseless feed may fail without a single slot hit.
                let gun = m.weapons[w].wtype;
                if !m.ammo[..m.num_ammo as usize].iter().any(|b| b.wtype == gun && b.munition == bot_sim::mech::Munition::Caseless) {
                    return Err(bad("no caseless ammunition"));
                }
                if v == 1 {
                    m.x6_mut().mounts[w].flags |= bot_sim::x6::MOUNT_FEED_BROKEN;
                }
                continue;
            }
            if what == "jammed" && v == 1 && m.weapons[w].wtype.lost_on_jam() {
                m.weapons[w].destroyed = true;
                continue;
            }
            if !open || what == "jammed" && !bot_sim::ac6::rotary(m, w) {
                continue;
            }
            let set = |flags: &mut u16, bit: u16| *flags = *flags & !bit | if v == 1 { bit } else { 0 };
            let mut x = m.x6_mut();
            match what {
                "jammed" => set(&mut x.mounts[w].flags, MOUNT_JAMMED),
                "spent" => set(&mut x.mounts[w].flags, MOUNT_SPENT),
                "guide_off" => set(&mut x.mounts[w].flags, MOUNT_FCS_OFF),
                "charge" => x.mounts[w].charge = v as u8,
                _ => x.weap_off = x.weap_off & !(1 << w) | u32::from(v == 1) << w,
            }
            continue;
        }
        match name {
            "modular1" if bot_sim::mek_c::enabled() => {
                // A plate that went with its limb is missing in MegaMek, not destroyed, and one whose slot was hit waits for the end
                // of the phase: both are still reported, and gone here.
                let lost = |m: &Mech, face: usize| bot_sim::mek_c::plate_lost(m, face);
                if values.len() != 11 || values.iter().enumerate()
                    .any(|(f, &v)| v > u64::from(bot_sim::mek_c::remaining(m, f)) && !(v <= 10 && lost(m, f))) {
                    return Err(bad("invalid modular armour"));
                }
                for (face, v) in values.into_iter().enumerate() {
                    if lost(m, face) { continue; }
                    bot_sim::mek_c::set_panel(m, face, v as u8);
                }
            }
            "nova_network" if bot_sim::mek_c::enabled() => return Err(bad("joined Nova network")),
            "emp_version" if bot_sim::mek_c::enabled() && values == [1] && bot_sim::mek_c::armed(m) => {}
            // The second version allows the four turns that a taser gives an IndustrialMek.
            "emp1" | "emp2" if bot_sim::mek_c::enabled() => {
                let [effect @ 0..=2, hits @ 0..=255, fired @ 0..=1, lock @ 0..=4, turns @ 0..=4, penalty @ 0..=2, heat @ 0..=1] = values[..]
                    else { return Err(bad("invalid EMP state")) };
                if name == "emp1" && lock.max(turns) > 3 {
                    return Err(bad("invalid EMP state"));
                }
                if (turns == 0) != (penalty == 0) || (heat != 0) != (penalty == 2) {
                    return Err(bad("inconsistent taser state"));
                }
                m.x6_mut().set_status(bot_sim::mek_c::Status {
                    tsemp_effect: effect as u8, tsemp_hits: hits as u8, tsemp_fired: fired != 0,
                    taser_lock: lock as u8, taser_turns: turns as u8,
                    taser_penalty: penalty as u8, taser_heat: heat != 0,
                });
            }
            "coolant1" if bot_sim::mek_group_d::enabled() => {
                if !bot_sim::mek_group_d::read_coolant(m, &values) { return Err(bad("invalid coolant system")); }
            }
            "cl_pending" if m.is_tripod() && matches!(values.as_slice(), [0..=1,0..=63]) => {}
            "big" if file.big_version == 1 => {
                bot_sim::big_meks::read_state(m,&values).map_err(|e|bad(e))?;
            }
            "slot_armored" => {
                if values.len() != 8 || values.iter().zip(file.slot_armored).any(|(&mask, fitted)| mask & !u64::from(fitted) != 0) {
                    return Err(bad("armour on an unarmoured slot"));
                }
                for (slot, mask) in m.x6_mut().slot_armored.iter_mut().zip(values) {
                    *slot = mask as u16;
                }
            }
            "sink_slots_off" if file.compact_sinks() || file.laser_sinks() => {
                if !bot_sim::sinks6::set_slot_masks(m, &values) {
                    return Err(bad("invalid sink slot masks"));
                }
            }
            "stalled" | "stall_new" | "thermal_shutdown" if file.drive() == bot_sim::industrial::ICE => {
                if !m.x6_mut().read_mek_a(name, &values) { return Err(bad("invalid ICE state")); }
            }
            "industrial_crit" | "levels_fallen" | "water_entry" | "water_due" if file.industrial() => {
                if !m.x6_mut().read_mek_a(name, &values) { return Err(bad("invalid industrial state")); }
            }
            "blue_lost" => {
                let [v @ 0..=1] = values[..] else { return Err(bad("boolean expected")) };
                blue_lost = v != 0;
            }
            "woke" => {
                let [v @ 0..=1] = values[..] else { return Err(bad("boolean expected")) };
                if open { m.x6_mut().woke = v != 0; }
            }
            "armor_hit_turn" => {
                let [mask @ 0..=255] = values[..] else { return Err(bad("location mask")) };
                // MegaMek records a hit by location. HarJel tests either facing (gear6::repair).
                if file.harjel != [0; 8] { m.x6_mut().armor_hit_turn = mask as u16; }
            }
            "charge_weapon" => {
                let [weapon @ 0..=2] = values[..] else { return Err(bad("charge weapon")) };
                if weapon != 0 { m.x6_mut().charge_weapon = weapon as u8; }
            }
            // A place in or on a structure: wave 2.
            "stand" => {}
            "wind_mp" => {
                let [loss @ 0..=2] = values[..] else { return Err(bad("wind movement loss")) };
                m.weather.wind_mp = loss as u8;
            }
            "wind_psr" => {
                let [wind @ 0..=5] = values[..] else { return Err(bad("wind penalty")) };
                if !switches.on(bot_sim::equipment_switches::STRUCTURES) { return Err(bad("wind without structures")); }
                if wind != 0 { m.weather.wind_psr = wind as u8; }
            }
            "sys_pending" => {
                let [bits @ 0..=255] = values[..] else { return Err(bad("pending system mask")) };
                if open { m.x6_mut().sys_pending = bits as u16; }
            }
            "sys_on" => {
                let [v] = values[..] else { return Err(bad("one number expected")) };
                systems = Some(u16::try_from(v).ok().filter(|v| *v < 256).ok_or_else(|| bad("out of range"))?);
            }
            "tracked" => {
                if values.as_slice() != [1] || !m.crits.iter().flatten().any(|s| *s == CritSlot::Track) {
                    return Err(bad("tracked mode without tracks"));
                }
                m.x6_mut().tracked = true;
            }
            "pods" | "pods_new" => {
                if !m.x6_mut().set(name, &values) {
                    return Err(bad("does not fit"));
                }
            }
            "pd" | "unjam" if !open => {}
            _ if !open && PLAIN.contains(&name) => {}
            "pd" => wire6_defence(m, &values).map_err(|e| bad(&e))?,
            "unjam" if matches!(values.as_slice(), [0] | [1]) => unjam = values == [1],
            "external_cooling" if !matches!(values.as_slice(), [0..=9]) => return Err(bad("external cooling")),
            "armor_half" if !matches!(values.as_slice(), [0..=2047]) => return Err(bad("invalid facing mask")),
            "turret_facing" if !matches!(values.as_slice(), [0..=5]) => return Err(bad("invalid facing")),
            "turret_locked" if !matches!(values.as_slice(), [0] | [1]) => return Err(bad("invalid lock")),
            "shield_raised" if !matches!(values.as_slice(), [0] | [1] | [2])
                || values[0] != 0 && file.shield_size[values[0] as usize - 1] == 0 => return Err(bad("invalid shield arm")),
            "heat_order" if !matches!(values.as_slice(), [v] if *v <= 0x83 && v & 0x0c == 0 && (*v < 4 || v & 1 != 0)) =>
                return Err(bad("invalid heat order")),
            // MegaMek counts the pods of a limb that was blown off this phase until the damage is applied. Here they are gone already.
            "cool_pods" if matches!(values.as_slice(), [v] if *v > u64::from(file.cool_pods)
                && *v <= m.crits.iter().flatten().filter(|&&s| s == CritSlot::CoolantPod).count() as u64) => {}
            _ if PLAIN.contains(&name) => {
                let fitted = match name {
                    "rhs" | "rhs_uses" => file.rhs != 0,
                    "cool_pods" => u64::from(file.cool_pods) >= values[0],
                    "wing_hits" => file.wing != 0,
                    "scm_hits" => file.scm != 0,
                    "shield_da" | "shield_dc" | "shield_raised" => file.shield_size != [0; 2],
                    "turret_facing" | "turret_locked" => turret,
                    "structure_half" => file.structure_kind != 0,
                    "armor_half" => file.armor_kind != 0,
                    _ => true,
                };
                if !fitted {
                    return Err(bad("the unit file has no such item"));
                }
                if !m.x6_mut().set(name, &values) {
                    return Err(bad("does not fit"));
                }
            }
            _ => return Err(bad("unknown member")),
        }
    }
    if bot_sim::mek_turrets::independent(m) && (0..m.num_weapons as usize)
        .any(|w| bot_sim::mek_turrets::mounted(m, w) && pivots >> w & 1 == 0) {
        return Err("X6: missing independent turret facing".into());
    }
    if file.mek_c1 & bot_sim::mek_c::PLATES != 0 && !named.contains(&"modular1") {
        return Err("X6: missing modular armour".into());
    }
    if m.crits.iter().flatten().any(|s| *s == CritSlot::EmergencyCoolant) && !named.contains(&"coolant1") {
        return Err("X6: missing coolant system".into());
    }
    if bot_sim::mek_c::armed(m) && !named.contains(&"emp_version") {
        return Err("X6: missing EMP version".into());
    }
    if file.big_version==1 && !named.contains(&"big") {return Err("missing big Mek state".into());}
    if open {
        if m.x6().stalled() { m.shutdown = true; }
        if file.harjel.iter().any(|&kind| kind >= 2) && !named.contains(&"armor_hit_turn") {
            return Err("X6: missing current-turn HarJel damage".into());
        }
        if file.slot_armored != [0; 8] && !named.contains(&"slot_armored") {
            return Err("X6: missing remaining slot armour".into());
        }
        // Members that Java always sends for a unit with the item: without them the two sides read another design.
        const ALWAYS: [&str; 5] = ["sys_on", "cool_pods", "rhs", "shield_da", "shield_dc"];
        let carried = [file.sys_fitted != 0, file.cool_pods != 0, file.rhs != 0, file.shield_size != [0; 2], file.shield_size != [0; 2]];
        if let Some(k) = (0..ALWAYS.len()).find(|&k| carried[k] && !named.contains(&ALWAYS[k])) {
            return Err(format!("X6: no {} for a unit that carries the item", ALWAYS[k]));
        }
        if unjam {
            let jammed = bot_sim::ac6::jammed(m);
            m.x6_mut().unjam = jammed;
        }
    }
    // Each system by its own question, as a step sets it: a suite or probe gets its record with its first turn off, on a
    // design of release 0.1.3 too. With the v6 rows on, the slot mask of the UNIT row no longer marks a silent suite.
    if blue_lost {
        // Core p.207. Failure can breach the mount with no critical slot hit.
        bot_sim::pd6::shield_lost(m);
        if let Some(on) = &mut systems { *on &= !bot_sim::x6::SYS_BLUE_SHIELD; }
    }
    if let Some(on) = systems {
        for bit in (0..8).map(|k| 1u16 << k) {
            let suite = bit == SYS_ECM && m.has_ecm || bit == SYS_PROBE && m.has_bap;
            if file.sys_fitted & bit != 0 || suite {
                bot_sim::steps6::Question::System(bit).set(m, u8::from(on & bit != 0));
            }
        }
    }
    Ok(())
}

/// Core p.206. Four systems in slot order, each kind, location, damage,
/// uses and power. Rows with four fields per mount use the common power bit.
fn wire6_defence(m: &mut Mech, v: &[u64]) -> R<()> {
    let width = match v.len() { 16 => 4, 20 => 5, _ => return Err("16 or 20 numbers expected".into()) };
    let mut pd = m.x6().pd;
    let mut taken = [false; 4];
    let (mut off, mut any_on) = (0u8, false);
    for sent in v.chunks(width).filter(|c| c[0] != 0) {
        let k = (0..4).find(|&k| !taken[k] && u64::from(pd[k].kind) == sent[0] && u64::from(pd[k].loc) == sent[1])
            .ok_or("the unit file has no such system there")?;
        taken[k] = true;
        if sent[2] > 1 || sent[3] > 2 {
            return Err("invalid point-defence damage or use count".into());
        }
        match sent.get(4) {
            Some(0) => off |= 1 << k,
            Some(1) => any_on = true,
            Some(_) => return Err("invalid point-defence power".into()),
            None => {}
        }
        (pd[k].destroyed, pd[k].used) = (sent[2] as u8, sent[3] as u8);
    }
    if (0..4).any(|k| pd[k].kind != 0 && !taken[k]) {
        return Err("a system of the unit file is not named".into());
    }
    m.x6_mut().pd = pd;
    m.x6_mut().pd_off = if any_on { off } else { 0 };
    Ok(())
}

/// The munition of a wire number (`X6.munition` in Java; not the simulator's own numbers).
fn wire6_munition(n: u16) -> Option<bot_sim::mech::Munition> {
    use bot_sim::mech::Munition::*;
    Some(match n {
        0 => Standard,
        1 => ArmorPiercing,
        2 => Caseless,
        3 => Flak,
        4 => Precision,
        5 => Cluster,
        6 => Acid,
        7 => Inferno,
        8 => SemiGuided,
        9 => Thunder,
        14 => Homing,
        15 => NarcExplosive,
        16 => NarcHaywire,
        17 => NarcEcm,
        18 => NarcNemesis,
        20 => ArtemisIv,
        21 => ArtemisV,
        22 => NarcEquipped,
        23 => InfernoIv,
        24 => SmokeIv,
        25 => ThunderIv,
        26 => FluidCoolant,
        27 => MortarAirburst,
        28 => MortarPersonnel,
        29 => MortarFlare,
        30 => MortarGuided,
        31 => MortarSmoke,
        _ => return None,
    })
}

fn wire6_load(load: &str, weapon: bot_sim::mech::WeaponType) -> R<(usize, bot_sim::mech::Munition)> {
    use bot_sim::mech::{Munition, WeaponType};
    // Versioned special LRM loads sit above the four old 32-code forms.
    let variant = match load {
        "256" => Some(Munition::ThunderAugmented),
        "257" => Some(Munition::ThunderInferno),
        "258" => Some(Munition::ThunderActive),
        "259" => Some(Munition::ThunderVibrabomb),
        _ => None,
    };
    if let Some(kind) = variant {
        if !bot_sim::unit_file::legal(weapon,weapon.spec().is_clan,false,kind) { return Err("invalid Thunder launcher".into()); }
        return Ok((0,kind));
    }
    let code = number::<u16>(load)?.checked_sub(128).filter(|&n| n < 128).ok_or("load number")?;
    // Core p.184. M_CLUSTER describes the only Silver Bullet round
    // (AmmoType.createISSBGaussRifleAmmo), not a selectable LB-X load.
    // Normalize at decode so ROUNDS, LOAD and declaration replay agree.
    let kind = match (weapon, wire6_munition(code % 32).ok_or("unknown munition")?) {
        (WeaponType::SilverBulletGauss, Munition::Cluster) => Munition::Standard,
        (_, kind) => kind,
    };
    if bot_sim::mek_mortars::carried(kind) && !bot_sim::mek_mortars::mortar(weapon) {
        return Err("mortar round in another launcher".into());
    }
    Ok((usize::from(code / 32), kind))
}

// An inert B-Pod has a stock label in MegaMek's inventory, but never
// a declaration or a bin in the simulator. Validate old metadata only.
fn wire6_load_mount(m: &Mech, key: &str, load: &str) -> R<Option<usize>> {
    match crit_at(m, key)? {
        CritSlot::AntiPersonnelPod if load == "128" => Ok(None),
        CritSlot::Weapon(w) if w < m.num_weapons => Ok(Some(w as usize)),
        _ => Err("not a weapon mount or stock pod".into()),
    }
}

// Core pp.37,182,186. No bin number or reload choice. ATM and MML
// forms are weapon rows, other changes are a munition on that mount.
fn wire6_integral(m: &mut Mech, w: usize, load: &str, changes: bool) -> R<()> {
    use bot_sim::mech::Munition;
    let gun = m.weapons[w].wtype;
    // Core pp.186,189. Fixed one-shots have the entire shot in the
    // weapon row. M_CLUSTER is the M-Pod's only round, not an LB-X choice.
    if gun.spec().one_shot && !gun.spec().uses_ammo {
        let stock = if gun == bot_sim::mech::WeaponType::MPod { "133" } else { "128" };
        return if load == stock { Ok(()) } else { Err("wrong fixed integral round".into()) };
    }
    let (rounds, kind) = if gun.spec().is_atm {
        let index = match load { "128" => 0, "140" => 1, "141" => 2, _ => return Err("integral ATM load".into()) };
        (gun.loads()[index], Munition::Standard)
    } else {
        let (form, kind) = wire6_load(load, gun)?;
        let rounds = if mml_form(gun) != 0 && (1..=2).contains(&form) {
            gun.loads()[form - 1]
        } else if mml_form(gun) == 0 && form == 3 * usize::from(bot_sim::table6::is_torpedo(m, w)) {
            gun
        } else { return Err("integral form".into()); };
        (rounds, kind)
    };
    if !changes && (kind != Munition::Standard || rounds != gun) {
        return Err("a changed loadout needs SpecialMunition admission".into());
    }
    let clan = if m.mixed_tech { rounds.spec().is_clan } else { m.is_clan };
    bot_sim::munition6::load_integral(m, w, rounds, kind, clan).map_err(Into::into)
}

fn mml_form(w: bot_sim::mech::WeaponType) -> usize {
    use bot_sim::mech::WeaponType::*;
    match w {
        MML3 | MML5 | MML7 | MML9 => 1,
        MML3SRM | MML5SRM | MML7SRM | MML9SRM => 2,
        _ => 0,
    }
}

fn same_munition(has: bot_sim::mech::Munition, sent: bot_sim::mech::Munition) -> bool {
    use bot_sim::mech::Munition::{NarcEquipped, Standard, Thunder, ThunderIv};
    sent == has || has == Standard && sent == NarcEquipped && !bot_sim::unit_file::admitted(Item::Narc) || has == ThunderIv && sent == Thunder
}

/// A lobby change has to be legal for the whole Mek, including the prohibition
/// on mixing caseless with other rounds. Keep this local to the import: the
/// decision board's switches (in particular random loadouts) do not change.
fn wire6_loadout(m: &mut Mech, design: &str, bins: &[&str], allow_changes: bool) -> R<()> {
    use bot_sim::{equipment_switches::{EquipmentSwitches, MUNITIONS}, munition6};
    let mut changes = vec![];
    let mut seen = 0u64;
    for row in bins {
        for bin in row.split(',') {
            let (key, load) = bin.rsplit_once(':').ok_or("ROUNDS bin")?;
            let CritSlot::Ammo(at) = crit_at(m, key)? else { return Err("ROUNDS of no bin".into()) };
            if at >= m.num_ammo || seen & (1 << at) != 0 { return Err("bad or duplicate ROUNDS bin".into()); }
            seen |= 1 << at;
            let b = m.ammo[at as usize];
            let (form, kind) = wire6_load(load, b.wtype)?;
            if (form == 3) != (m.x6().torpedo_bins >> at & 1 == 1) { return Err("ROUNDS torpedo".into()); }
            let expected = if form == 3 { 3 } else { mml_form(b.wtype) };
            if form == expected && same_munition(b.munition, kind) { continue; }
            if form == 0 && bot_sim::mek_mortars::mortar(b.wtype)
                && (kind == bot_sim::mech::Munition::Standard || bot_sim::mek_mortars::carried(kind)) {
                m.ammo[at as usize].munition = kind;
                continue;
            }
            let (l, k) = key.split_once(':').ok_or("ROUNDS place")?;
            changes.push(munition6::wire_entry(number(l)?, number(k)?, form as u16, kind).ok_or("unsupported loadout")?);
        }
    }
    if !changes.is_empty() {
        if !allow_changes { return Err("a changed loadout needs SpecialMunition admission".into()); }
        let mines = bot_sim::equipment_switches::MINES;
        let extra = if EquipmentSwitches::of_program().on(mines) { mines } else { 0 };
        munition6::load(EquipmentSwitches::of(MUNITIONS | extra), m, design, &changes.join(","))?;
        for row in bins { wire6_bins(m, row)?; }
    }
    Ok(())
}

/// Check the final load after applying lobby changes and main's legacy rows.
fn wire6_bins(m: &Mech, bins: &str) -> R<()> {
    for bin in bins.split(',') {
        let (key, load) = bin.rsplit_once(':').ok_or("ROUNDS bin")?;
        let CritSlot::Ammo(at) = crit_at(m, key)? else { return Err("ROUNDS of no bin".into()) };
        let b = m.ammo[at as usize];
        let (form, sent) = wire6_load(load, b.wtype)?;
        let expected = if m.x6().torpedo_bins >> at & 1 != 0 { 3 } else { mml_form(b.wtype) };
        if form != expected || !same_munition(b.munition, sent) {
            return Err(format!("the bin at {key} disagrees with load {load} in MegaMek"));
        }
    }
    Ok(())
}

/// DECL6 id k=loc:slot:rate,... l=loc:slot:level,... e=loc:slot,... q=facing, beside DECL: the rates of rotary guns, the levels
/// of Bombast lasers, the weapons that charge and the turret, for the declared volleys and for the shots at hexes.
// Kind 3 is Apollo saturation. Older mixed captures used 3 for Thunder
// on a different launcher family. New writers use 5 for delivery and 4 for clearance.
fn mine_hex(s: &Snap, row: &[String]) -> R<bool> {
    if row[3] != "3" { return Ok(matches!(row[3].as_str(), "4" | "5")); }
    let m = &s.units[actor_index(&s.ids, &row[1])?];
    Ok(bot_sim::mines6::launcher(m.weapons[weapon_at(m, &row[2])?].wtype).is_some())
}

fn wire6_declared(s: &Snap, shots: &mut [WeaponDeclaration], hex: &mut [bot_sim::fire_smoke::HexAttack]) -> R<()> {
    if s.six.is_empty() {
        return Ok(());
    }
    // What was declared is decided: the simulator must not add a charge to it.
    for d in shots.iter_mut() {
        let m = &s.units[d.attacker_idx];
        if d.weapon_mask | d.secondary_weapon_mask != 0 && (0..m.num_weapons as usize).any(|w| bot_sim::special6::chargeable(m, w)) {
            d.x6_mut().charge_named = true;
        }
    }
    let mut declared=HashSet::new();
    for r in &s.six {
        if r[0] == "LOAD" {
            let a = actor_index(&s.ids, &r[1])?;
            let m = &s.units[a];
            for gun in r[2].split(',') {
                let (key, load) = gun.rsplit_once(':').ok_or("LOAD gun")?;
                let Some(w) = wire6_load_mount(m, key, load)? else { continue };
                if bot_sim::table6::one_shot(m, w) { continue; }
                let (_, sent) = wire6_load(load, m.weapons[w].wtype)?;
                let kinds = bot_sim::fire6::munitions(m, w);
                if kinds.len() <= 1 { continue; }
                let bin = kinds.into_iter().find(|&k| same_munition(k, sent))
                    .and_then(|k| bot_sim::fire6::bin_of(m, w, k)).ok_or("LOAD without matching bin")?;
                if let Some(d) = shots.iter_mut().find(|d| d.attacker_idx == a && (d.weapon_mask | d.secondary_weapon_mask) >> w & 1 != 0) {
                    d.bin[w] = bin;
                }
                if let Some(h) = hex.iter_mut().find(|h| h.attacker == a && h.w_idx == w) {
                    h.x6_mut().bin = bin + 1;
                }
            }
        }
        if r[0] == "XHEX" && mine_hex(s, r)? {
            let i = actor_index(&s.ids, &r[1])?;
            let m = &s.units[i];
            let w = weapon_at(m, &r[2])?;
            let h = hex.iter_mut().find(|h| h.attacker == i && h.w_idx == w).ok_or("missing mine hex attack")?;
            if !s.b.switches.on(bot_sim::equipment_switches::MINES) { return Err("mines disabled".into()); }
            h.x6.clear_mines = r[3] == "4";
            if let Some(eye) = r.get(4) { h.x6.spotter = actor_index(&s.ids, eye)? as u8 + 1; }
            if !h.x6.clear_mines && h.x6.bin == 0 {
                if let Some(k) = bot_sim::fire6::munitions(m,w).into_iter().find(|k| k.thunder()) {
                    h.x6.bin = bot_sim::fire6::bin_of(m,w,k).ok_or("no Thunder bin")? + 1;
                }
            }
            continue;
        }
        if r[0] == "XHEX" && !matches!(r[3].as_str(),"0"|"2"|"3") {
            let a = actor_index(&s.ids, &r[1])?;
            let w = weapon_at(&s.units[a], &r[2])?;
            let shot = hex.iter_mut().find(|h| r[3] == "1" && h.attacker == a && h.w_idx == w).ok_or("XHEX kind")?;
            let kind = bot_sim::bldfire6::target_kind(&s.b, shot.hex).ok_or("a shot at a structure where none stands")?;
            shot.x6_mut().kind = kind;
            if let Some(id) = r.get(4) {
                shot.x6_mut().spotter = actor_index(&s.ids, id)? as u8 + 1;
            }
        }
        if r[0] != "DECL6" {
            continue;
        }
        let a = actor_index(&s.ids, r.get(1).ok_or("DECL6 fields")?)?;
        if !declared.insert(a) {return Err("duplicate DECL6".into());}
        let m = &s.units[a];
        let mut x = bot_sim::x6::DeclarationX6::NONE;
        for part in &r[2..] {
            let (key, values) = part.split_once('=').ok_or("DECL6 part")?;
            if key == "o" {
                if x.sequence.iter().any(|&k|k!=0) {return Err("duplicate order".into());}
                for (pos,pair) in values.split(',').enumerate() {
                    let w=weapon_at(m,pair)?;
                    if x.sequence[w]!=0 { return Err("repeated roll order mount".into()); }
                    x.sequence[w]=(pos+1) as u8;
                }
                continue;
            }
            if key == "q" {
                x.turret = number(values)?;
                if x.turret > 5 {
                    return Err("DECL6 turret".into());
                }
                continue;
            }
            for v in values.split(',') {
                let f: Vec<&str> = v.split(':').collect();
                let w = weapon_at(m, &f.get(..2).ok_or("DECL6 value")?.join(":"))?;
                match (key, &f[2..]) {
                    ("k", [n]) => x.shots[w] = number::<u8>(n).ok().filter(|n| (2..=6).contains(n)).ok_or("DECL6 rate")?,
                    ("l", [n]) => x.level[w] = number::<u8>(n).ok().filter(|n| (1..=3).contains(n)).ok_or("DECL6 level")?,
                    ("sat", []) if bot_sim::area6::apollo(m, w) => x.saturation |= 1 << w,
                    ("e", []) => (x.charge_mask, x.charge_named) = (x.charge_mask | 1 << w, true),
                    _ => return Err(format!("DECL6 {part}")),
                }
            }
        }
        // The rate and level of a gun fired at a hex belong to that shot.
        for h in hex.iter_mut().filter(|h| h.attacker == a) {
            let w = h.w_idx;
            let y = h.x6_mut();
            (y.shots, y.level) = (x.shots[w], x.level[w]);
        }
        // Without DECL the choice is already in the unit (wire6_rows).
        let Some(d) = shots.iter_mut().find(|d| d.attacker_idx == a) else { continue };
        let fired = d.weapon_mask | d.secondary_weapon_mask;
        let own=hex.iter().filter(|h| h.attacker==a).fold(fired,|mask,h|mask|(1<<h.w_idx));
        for w in 0..bot_sim::mech::MAX_WEAPONS {
            if own >> w & 1 == 0 { x.clear(w); }
            else if fired >> w & 1 == 0 { x.clear_mode(w); }
        }
        if !bot_sim::area6::armed(m) { x.sequence.fill(0); }
        x.charge_named |= d.x6().charge_named;
        x.spotter = d.x6().spotter; // the wide record's name, set from the attack packet
        x.targets = d.x6().targets;
        *d.x6_mut() = x;
    }
    // LOAD and XHEX are independent public rows. Validate only after both have arrived.
    for r in s.six.iter().filter(|r| r[0] == "XHEX") {
        if !mine_hex(s, r)? { continue; }
        let i = actor_index(&s.ids, &r[1])?;
        let m = &s.units[i];
        let w = weapon_at(m, &r[2])?;
        let h = hex.iter_mut().find(|h| h.attacker == i && h.w_idx == w).ok_or("no mine order")?;
        if bot_sim::mines6::kind(m,h).thunder() != (r[3] != "4") {
            return Err("mine order disagrees with LOAD".into());
        }
        h.x6.bin = bot_sim::fire6::announced_hex(m, h);
    }
    for row in s.six.iter().filter(|r|r[0]=="IVNOW") {
        let i=actor_index(&s.ids,&row[2])?;
        let w=weapon_at(&s.units[i],&row[3])?;
        let d=shots.iter_mut().find(|d| d.attacker_idx==i).ok_or("launch without activation")?;
        if (d.weapon_mask | d.secondary_weapon_mask | d.x6().launches)>>w&1!=0 {
            return Err("repeated launcher".into());
        }
        d.x6_mut().launches|=1<<w;
    }
    // DECL6 can precede or follow XHEX. Chassis twist stays on the wire,
    // while the simulator uses the declared turret posture for every mount.
    let mut seen = HashSet::new();
    for r in s.six.iter().filter(|r| r[0] == "XHEX") {
        let i = actor_index(&s.ids,&r[1])?;
        let m = &s.units[i];
        let w = weapon_at(m,&r[2])?;
        if !seen.insert((i,w)) || (r.len()>=6 && r[4]=="I" && !bot_sim::area6::cannon(m.weapons[w].wtype)) {
            return Err("repeated or non-cannon hex binding".into());
        }
        let h = hex.iter_mut().find(|h| h.attacker == i && h.w_idx == w).ok_or("unbound XHEX")?;
        if mine_hex(s, r)? { continue; }
        h.x6_mut().ignite=r[3]=="2";
        if r[3]=="3" {
            if !bot_sim::area6::apollo(m,w) { return Err("saturation requires Apollo".into()); }
            h.x6_mut().saturation = true;
        }
        if r.len()==4 || r[3]=="1" { continue; } // a structure: read above
        if r.len()==8 {
            h.x6_mut().line=number(&r[6])?;
            h.x6_mut().spot_line=number(&r[7])?;
        }
        h.x6_mut().spotter = match (r[4].as_str(),r[5].as_str()) {
            ("D","-1") => 0,
            ("I",id) => (actor_index(&s.ids,id)? + 1) as u8,
            _ => return Err("invalid cannon mode or spotter".into()),
        };
    }
    if !bot_sim::target6::representable(hex) { return Err("multiple spotters for one target".into()); }
    for h in hex.iter_mut() {
        if !bot_sim::area6::armed(&s.units[h.attacker]) {continue;}
        let d = shots.iter_mut().find(|d| d.attacker_idx == h.attacker).ok_or("XHEX without DECL")?;
        if h.twist != d.torso_twist { return Err("changed chassis posture".into()); }
        h.twist = d.posture();
        if d.weapon_mask | d.secondary_weapon_mask == 0 && h.x6().spotter != 0 {
            if let Some(k) = named_spotter(d) {
                if k + 1 != usize::from(h.x6().spotter) { return Err("conflicting spotters".into()); }
                set_named_spotter(d,None);
            }
        }
    }
    // The server broadcasts each mount change before the attack packet.
    // Read its exact bearings, including idle weapons in a shared turret.
    for d in shots.iter_mut() {
        let m = &s.units[d.attacker_idx];
        if bot_sim::mek_turrets::independent(m) && d.weapon_mask | d.secondary_weapon_mask != 0 {
            d.x6_mut().turret = bot_sim::mek_turrets::ORDER + m.x6().turret_facing;
        }
    }
    // DECL6 can replace the whole record, so translate SINGLE last. Ultras keep main's bit (Core p.183).
    for d in shots.iter_mut().filter(|d| d.single_mask != 0) {
        let m = &s.units[d.attacker_idx];
        for w in 0..m.num_weapons as usize {
            if d.single_mask >> w & 1 != 0 && bot_sim::ac6::rotary(m, w) {
                if d.x6().shots[w] != 0 {
                    return Err("SINGLE and DECL6 rate on the same rotary gun".into());
                }
                d.single_mask &= !(1 << w);
                d.x6_mut().shots[w] = 1;
            }
        }
    }
    // Who has fired up to now; who has not yet is expected to.
    let mut spotted = hex.to_vec();
    let quiet = |k: usize| shots.iter().any(|d| d.attacker_idx == k && d.weapon_mask | d.secondary_weapon_mask == 0) && !hex.iter().any(|h| h.attacker == k);
    bot_sim::bldfire6::note_spotters(&s.b, &s.units, &mut spotted, |k| !quiet(k));
    hex.copy_from_slice(&spotted);
    Ok(())
}

/// The record of the `nth` declared physical attack: an active vibroblade, the leg of a kick, and the structure attacked:
/// Java names its hex, the simulator the direction to it (`PhysicalX6::toward`).
fn wire6_struck(s: &Snap, nth: usize, attacker: &Mech) -> R<bot_sim::x6::PhysicalX6> {
    let mut x = bot_sim::x6::PhysicalX6::NONE;
    if let Some(kind) = s.meta.iter().filter(|r| r[0] == "PDECL").nth(nth).and_then(|r| r.get(3)) {
        x.leg = match kind.as_str() { "KickLeft" => 1, "KickRight" => 2, _ => 0 };
    }
    if let Some(r) = s.six.iter().find(|r| r[0] == "PDECL" && r[1] == nth.to_string()) {
        x.active = r[2] == "1";
        x.leg = u8::from(r[3] == "1") + 2 * u8::from(r[3] == "2");
        if let Some(place) = r.get(4) {
            let (hx, hy) = place.split_once(',').ok_or("PDECL hex")?;
            let hex = Coord::new(number(hx)?, number(hy)?);
            let dir = (0..6u8).find(|&d| attacker.pos.neighbor(d) == hex).ok_or("a physical attack on a structure that is not adjacent")?;
            if bot_sim::bldfire6::target_kind(&s.b, hex).is_none() {
                return Err("a physical attack on a structure where none stands".into());
            }
            x.toward = 1 + dir;
            // `bldhit6::points`: a quad's kick at a structure takes the leg that can, a biped's names it.
            x.leg = if attacker.is_quad() { 0 } else { number(&r[3])? };
        }
    }
    Ok(x)
}

// ---- the answers ----

/// The v6 part of a FIRE or PASS answer, in the form `Wire6.Answer` takes: BIN for an announced munition and for a gun fired
/// at a hex, SINGLE or `k` for every rotary gun, the kind as sixth part of XHEX, the spotter of an indirect shot at a structure as
/// seventh, and the last field
/// `V6 k=eq:rate,...;l=eq:level,...;e=eq,...;q=facing`. A unit without new state gets main's line back as it is.
fn wire6_fire(s: &Snap, i: usize, d: &WeaponDeclaration, map: &[Option<u32>], reply: String) -> R<String> {
    let m = &s.units[i];
    let structures: Vec<usize> = bot_sim::alternating_turns::hex_attacks().iter().filter(|a| a.attacker == i && a.x6().kind != 0).map(|a| a.w_idx).collect();
    if d.x6().sequence.iter().any(|&rank| rank != 0) {
        return Err("explicit roll order cannot be submitted on FIRE".into());
    }
    if s.six.is_empty() || !(bot_sim::fire6::settles(m) || bot_sim::area6::armed(m) || m.weapons[..m.num_weapons as usize].iter().any(|w|bot_sim::arrow6::launcher(w.wtype))) && structures.is_empty() {
        return Ok(reply);
    }
    let eq = |w: usize| map.get(w).copied().flatten().map(|e| e.to_string()).ok_or_else(|| format!("MegaMek gave no equipment number for weapon {w}"));
    let bin_at = |bin: u8| -> R<String> {
        let loc = m.ammo.get(bin as usize).ok_or("unknown ammo bin")?.loc as usize;
        let slot = m.crits[loc].iter().position(|&c| c == CritSlot::Ammo(bin)).ok_or("unmapped ammo bin")?;
        Ok(format!("{loc}:{slot}"))
    };
    let mut fired = d.weapon_mask | d.secondary_weapon_mask;
    let announced = bot_sim::fire6::announced(m, d);
    let (mut bins, mut single, mut rates, mut levels) = (vec![], vec![], vec![], vec![]);
    for w in (0..m.num_weapons as usize).filter(|w| fired >> w & 1 == 1) {
        if announced[w] != bot_sim::combat::BIN_AUTO {
            bins.push(format!("{}:{}", eq(w)?, bin_at(announced[w])?));
        }
        // A rotary gun needs `k` or SINGLE (Wire6.Answer.setMode).
        if bot_sim::ac6::rotary(m, w) {
            match bot_sim::ac6::shots(m, w, d) {
                0 | 1 => single.push(eq(w)?),
                n => rates.push(format!("{}:{n}", eq(w)?)),
            }
        }
        if d.x6().level[w] != 0 {
            levels.push(format!("{}:{}", eq(w)?, d.x6().level[w]));
        }
    }
    for a in bot_sim::alternating_turns::hex_attacks().iter().filter(|a| a.attacker == i) {
        let (w, x) = (a.w_idx, *a.x6());
        fired |= 1 << w;
        if x.bin != 0 {
            bins.push(format!("{}:{}", eq(w)?, bin_at(x.bin - 1)?));
        }
        if bot_sim::ac6::rotary(m, w) && x.shots != 1 {
            rates.push(format!("{}:{}", eq(w)?, if x.shots == 0 { bot_sim::ac6::MAX_RATE } else { x.shots }));
        } else if x.shots == 1 {
            single.push(eq(w)?);
        }
        if x.level != 0 {
            levels.push(format!("{}:{}", eq(w)?, x.level));
        }
    }
    // An admitted launch uses the same solution calculator as the host. A policy
    // may withhold unsafe fire. The external bin remains on the private BIN row.
    let mut launches=vec![];
    for o in bot_sim::artillery_plan::arrows(&s.b, &s.units, d) {
        launches.push(format!("{}:{}:{}:{}:{}",eq(o.mount)?,o.aim.x,o.aim.y,o.spotter.map_or(-1,|k|s.ids[k]),u8::from(o.second)));
        bins.push(format!("{}:{}",eq(o.mount)?,bin_at(o.bin as u8)?));
    }
    let reply=if !launches.is_empty() && reply.starts_with("PASS\t") {
        format!("FIRE\t{}\t{}\t-1\t-",s.ids[i],d.torso_twist)
    } else { reply };
    // Main's line: the fixed fields, then pairs of a name and a list, which Java takes from the end in any order.
    let tokens: Vec<&str> = reply.split('\t').collect();
    let cut = tokens.iter().position(|t| matches!(*t, "SPOT" | "SINGLE" | "AIM" | "BIN" | "XHEX")).unwrap_or(tokens.len());
    let mut out: Vec<String> = tokens[..cut].iter().map(|t| t.to_string()).collect();
    let mut pairs: Vec<(String, String)> = tokens[cut..].chunks(2).map(|c| (c[0].to_string(), c.get(1).copied().unwrap_or("").to_string())).collect();
    for (key, more) in [("BIN", bins), ("SINGLE", single)] {
        // One entry for each weapon: main's own stands.
        let first = |e: &str| e.split(':').next().unwrap_or("").to_string();
        for e in more {
            match pairs.iter_mut().find(|p| p.0 == key) {
                Some(p) if p.1.split(',').any(|old| first(old) == first(&e)) => {}
                Some(p) => p.1 += &format!(",{e}"),
                None => pairs.push((key.to_string(), e)),
            }
        }
    }
    for p in pairs.iter_mut().filter(|p| p.0 == "XHEX" && p.1.split(':').count() == 5) {
        // Java's 1 is any structure in the hex, a bridge too.
        let at = structures.iter().any(|&w| eq(w).is_ok_and(|e| p.1.split(':').next() == Some(e.as_str())));
        p.1 += if at { ":1" } else { ":0" };
        let spotter = bot_sim::alternating_turns::hex_attacks().iter().filter(|a| a.attacker == i && a.x6().spotter != 0)
            .find(|a| eq(a.w_idx).is_ok_and(|e| p.1.split(':').next() == Some(e.as_str()))).map(|a| usize::from(a.x6().spotter) - 1);
        if let Some(k) = spotter {
            p.1 += &format!(":{}", s.ids[k]);
        }
    }
    let mut six = vec![];
    for (key, list) in [("k", rates), ("l", levels), ("a",launches)] {
        if !list.is_empty() {
            six.push(format!("{key}={}", list.join(",")));
        }
    }
    let charged = (0..m.num_weapons as usize).filter(|w| d.x6().charge_mask >> w & 1 == 1).map(eq).collect::<R<Vec<String>>>()?;
    if !charged.is_empty() {
        six.push(format!("e={}", charged.join(",")));
    }
    // Core pp.61,205. A locked turret keeps its facing, even on PASS.
    if bot_sim::quad6::has_turret(m) && m.x6().turret_locked == 0 {
        six.push(format!("q={}", d.x6().turret));
    }
    if bot_sim::mek_turrets::independent(m) {
        let mut turns = Vec::new();
        for w in 0..m.num_weapons as usize {
            if fired >> w & 1 != 0 && bot_sim::mek_turrets::mounted(m, w) && !bot_sim::mek_turrets::locked(m, w) {
                turns.push(format!("{}:{}", eq(w)?, bot_sim::mek_turrets::ordered(m, d, w)));
            }
        }
        if !turns.is_empty() { six.push(format!("t={}", turns.join(","))); }
    }
    for (key, list) in pairs {
        out.extend([key, list]);
    }
    if !six.is_empty() {
        out.push(format!("V6 {}", six.join(";")));
    }
    Ok(out.join("\t"))
}

/// The entries into buildings that fail on purpose (Core p.133), as Java counts them: bit = letter of the route. The simulator
/// counts entries (`RunPath::fails`). Climbing is indexed separately by hex entered.
fn wire6_failing(s: &Snap, i: usize, mv: &MoveCandidate) -> R<u64> {
    let fails = mv.run_path.fails() & !u16::from(wire6_edge_failure(s, i, mv));
    if fails == 0 {
        return Ok(0);
    }
    let m = &s.units[i];
    let on = if m.walk_on == 0 { *m } else {
        let (mut u, e) = bot_sim::map_entry::at_origin_beside(&s.b, m, mv, &s.units).ok_or("missing entry hex")?;
        bot_sim::bldhit6::put(&mut u, (e, bot_sim::bldmove6::edge_stand(&s.b, e, mv)));
        u
    };
    let steps = bot_sim::bldmove6::stages(&s.b, &on, mv);
    let (raw, back) = mv.run_path.fields();
    // `S` and its turns stand before the steps (`routes`).
    let (first, lead) = if mv.attempt_stand { (2u32, 1 + turns(on.facing, (raw & 7) as u8 % 6).len()) } else { (0, 0) };
    let (mut known, mut mask) = (0u16, 0u64);
    for x in &steps {
        let Some(k) = x.entry.filter(|&k| k < 16 && fails >> k & 1 != 0) else { continue };
        // The letter of the step is the last one that begins at its MP or before it.
        // A tripod's turn of several facings is as many letters (`wire6_path`).
        let last = u32::from(x.slot).min(u32::from(bot_sim::movement::RunPath::MAX_MP) - 1);
        let letters = lead + (first..=last).map(|n| match raw >> (2 * n) & 3 {
            0 => 0,
            2 | 3 if back >> n & 1 == 0 => mv.run_path.turn_size(n) as usize,
            _ => 1,
        }).sum::<usize>();
        if letters == 0 || letters > 63 {
            return Err("a failed entry that no letter of the route shows".into());
        }
        known |= 1 << k;
        mask |= 1 << (letters - 1);
    }
    // The entry hex of a walk onto the map is no letter.
    if known == fails { Ok(mask) } else { Err("a failed entry that the route does not show".into()) }
}

/// DEPLOY precedes the first letter, so it has its own failure bit.
fn wire6_edge_failure(s: &Snap, i: usize, mv: &MoveCandidate) -> bool {
    let m = &s.units[i];
    mv.run_path.fails() & 1 != 0 && m.walk_on != 0
        && bot_sim::map_entry::at_origin(&s.b, m, mv).is_some_and(|(_, e)|
            bot_sim::bldmove6::forced_edge(&s.b, e, mv))
}

/// Core pp.53, 132–134. Java checks the surface after each translation.
/// A jump sets climb mode once, before START_JUMP, even on deployment.
fn wire6_surfaces(s: &Snap, i: usize, mv: &MoveCandidate, parts: &mut Vec<String>) -> R<()> {
    let mut m = s.units[i];
    if mv.mode == MoveMode::Stationary { return Ok(()); }
    let target = mv.run_path.attack().map(|(_, t)| s.units.get(t)
        .map(|u| u.x6().stand).ok_or("missing physical target")).transpose()?;
    if mv.mode == MoveMode::Jump {
        // For DFA the candidate ends at the approach hex. Java adds the target last.
        let stand = target.unwrap_or(mv.x6().stand);
        if stand != 0 { parts.push(format!("j={stand}")); }
        return Ok(());
    }
    if m.walk_on != 0 {
        let (mut at, e) = bot_sim::map_entry::at_origin_beside(&s.b, &m, mv, &s.units).ok_or("missing entry hex")?;
        let stand = bot_sim::bldmove6::edge_stand(&s.b, e, mv);
        if stand != 0 { parts.push(format!("e={stand}")); }
        if wire6_edge_failure(s, i, mv) { parts.push("a=1".into()); }
        bot_sim::bldhit6::put(&mut at, (e, stand));
        m = at;
    }
    let floors: String = bot_sim::bldmove6::stages(&s.b, &m, mv).iter().map(|x| x.stand)
        .chain(target).map(|v| char::from(b'0' + v)).collect();
    if floors.bytes().any(|v| v != b'0') { parts.push(format!("g={floors}")); }
    Ok(())
}

/// Optional V6 MOVE field. Equipment choices precede the surface and entry
/// fields documented in WIRE.md. The deliberate failure mask is hexadecimal.
fn wire6_move(s: &Snap, i: usize, mv: &MoveCandidate) -> R<String> {
    let x = *mv.x6();
    let mut parts = vec![];
    if x.unjam {
        parts.push("u=1".to_string());
    }
    if x.charge_weapon != 0 {
        parts.push(format!("w={}", x.charge_weapon));
    }
    if s.b.has_bld() {
        if mv.run_path.careful() { parts.push("c=1".into()); }
        wire6_surfaces(s, i, mv, &mut parts)?;
        let fails = wire6_failing(s, i, mv)?;
        if fails != 0 {
            parts.push(format!("f={fails:x}"));
        }
    }
    Ok(if parts.is_empty() { String::new() } else { format!("\tV6 {}", parts.join(";")) })
}

/// The route of a quad's move with a lateral shift (Core p.238): Q forward left, W forward right, Z back left, X back right.
/// `None` for every other move. In `RunPath` a shift is a turn whose own bit of the second field is set; a backward one has
/// the next MP's bit too.
fn wire6_path(m: &Mech, mv: &MoveCandidate) -> Option<String> {
    if !m.is_quad() && !m.is_tripod() {
        return None;
    }
    let (raw, back) = mv.run_path.fields();
    let code = |k: u32| raw >> (2 * k) & 3;
    let first = if mv.attempt_stand { 2 } else { 0 };
    if !m.is_tripod() && !(first..u32::from(bot_sim::movement::RunPath::MAX_MP)).any(|k| code(k) >= 2 && back >> k & 1 == 1) {
        return None;
    }
    let mut s = if mv.attempt_stand { format!("S{}", turns(m.facing, (raw & 7) as u8 % 6)) } else { String::new() };
    for k in first..u32::from(bot_sim::movement::RunPath::MAX_MP) {
        let (marked, rear) = (back >> k & 1 == 1, back >> (k + 1) & 1 == 1);
        match (code(k), marked) {
            (1, backward) => s.push(if backward { 'B' } else { 'F' }),
            (2, false) => for _ in 0..mv.run_path.turn_size(k) {s.push('L')},
            (3, false) => for _ in 0..mv.run_path.turn_size(k) {s.push('R')},
            (2, true) => s.push(if rear { 'Z' } else { 'Q' }),
            (3, true) => s.push(if rear { 'X' } else { 'W' }),
            _ => {}
        }
    }
    Some(s)
}

/// The PHYS answer for what main's names cannot say: a kick by its leg (a quad never says `KickEither`), a quad's mule kick,
/// an active vibroblade (`On` behind the name), the blades extended in a punch (`V6 x=left.right`). `None`: main's line.
fn wire6_strike(s: &Snap, roster: &[Mech], choice: PhysicalDeclaration, marked: bool) -> Option<R<String>> {
    let a = roster.get(choice.attacker_idx)?;
    let x = *choice.x6();
    if x.toward != 0 {
        return Some(wire6_raze(s, a, choice, marked));
    }
    // Biped kicks use the same named leg and proof on both wires.
    if s.six.is_empty() || !a.is_quad() && (choice.kind == PhysicalKind::Kick || x == bot_sim::x6::PhysicalX6::NONE) {
        return None;
    }
    let (actor, target) = (s.ids[choice.attacker_idx], *s.ids.get(choice.target_idx)?);
    let twist = choice.physical_twist;
    let line = |kind: &str, six: &str| Some(Ok(format!("PHYS\t{actor}\t{target}\t{kind}\t{twist}\t{}{six}", u8::from(marked))));
    match choice.kind {
        PhysicalKind::Kick | PhysicalKind::MuleKick => {
            let t = roster.get(choice.target_idx)?;
            let named: Option<usize> = match x.leg {
                1 => Some(0),
                2 => Some(1),
                _ => None,
            };
            // The leg named, else the first that can kick, as `quad6::kicking_leg` takes it.
            let Some(side) = named.into_iter().chain([0, 1]).find(|&k| bot_sim::combat::kick_to_hit_with_leg(&s.b, a, t, k).is_some()) else {
                return Some(Err("no leg can kick".into()));
            };
            if marked {
                return Some(Err("a kick cannot change the torso twist".into()));
            }
            line(match (choice.kind == PhysicalKind::MuleKick, side) {
                (false, 0) => "KickLeft",
                (false, _) => "KickRight",
                (true, 0) => "MuleLeft",
                (true, _) => "MuleRight",
            }, "")
        }
        PhysicalKind::MeleeLeft | PhysicalKind::MeleeRight if x.active => {
            let arm = if choice.kind == PhysicalKind::MeleeLeft { "WeaponLeft" } else { "WeaponRight" };
            let table = if choice.table == bot_sim::combat::PhysTable::Full { String::new() } else { format!("{:?}", choice.table) };
            line(&format!("{arm}{table}On"), "")
        }
        PhysicalKind::PunchLeft | PhysicalKind::PunchRight | PhysicalKind::PunchBoth if x.extend != [0; 2] => {
            let kind = match choice.kind {
                PhysicalKind::PunchLeft => "PunchLeft",
                PhysicalKind::PunchRight => "PunchRight",
                _ => "PunchBoth",
            };
            line(kind, &format!("\tV6 x={}.{}", x.extend[0], x.extend[1]))
        }
        _ => None,
    }
}

/// The PHYS answer for an attack on a structure: its hex `x,y` stands in the place of the target's id. It hits by itself, so no
/// target number follows.
fn wire6_raze(s: &Snap, a: &Mech, choice: PhysicalDeclaration, marked: bool) -> R<String> {
    let (hex, kind) = wire6_blow(&s.b, a, choice, marked)?;
    Ok(format!("PHYS\t{}\t{},{}\t{kind}\t{}\t{}", s.ids[choice.attacker_idx], hex.x, hex.y, choice.physical_twist, u8::from(marked)))
}

/// The hex of the structure and the name of the blow, or why it cannot be made. The game runner `play` asks this too.
fn wire6_blow(board: &Board, a: &Mech, choice: PhysicalDeclaration, marked: bool) -> R<(Coord, String)> {
    let points = |d: &PhysicalDeclaration| bot_sim::bldhit6::points(board, a, d);
    let hex = choice.x6().structure(a.pos).ok_or("no direction to the structure")?;
    if points(&choice).is_none() {
        return Err("the attack on the structure cannot be made".into());
    }
    if marked && matches!(choice.kind, PhysicalKind::Kick | PhysicalKind::MuleKick) {
        return Err("a kick cannot change the torso twist".into());
    }
    let free = |fired: [bool; 2]| fired.iter().position(|f| !f).ok_or("no leg can kick");
    let on = if choice.x6().active { "On" } else { "" };
    let kind = match choice.kind {
        // A quad's front legs stand in the arm places.
        PhysicalKind::Kick if a.is_quad() => ["KickLeft", "KickRight"][free(a.arm_fired_this_turn)?].to_string(),
        PhysicalKind::Kick => {
            let named = choice.x6().leg;
            let can = |leg: u8| {
                let mut d = choice;
                d.x6_mut().leg = leg;
                (named == 0 || named == leg) && points(&d).is_some()
            };
            if can(1) { "KickLeft" } else if can(2) { "KickRight" } else { return Err("no leg can kick".into()) }.to_string()
        }
        PhysicalKind::MuleKick => ["MuleLeft", "MuleRight"][free(a.leg_fired_this_turn)?].to_string(),
        PhysicalKind::PunchLeft => "PunchLeft".to_string(),
        PhysicalKind::PunchRight => "PunchRight".to_string(),
        PhysicalKind::PunchBoth => "PunchBoth".to_string(),
        PhysicalKind::MeleeLeft => format!("WeaponLeft{on}"),
        PhysicalKind::MeleeRight => format!("WeaponRight{on}"),
        PhysicalKind::Club => "FoundClub".to_string(),
        _ => return Err("an attack that no structure takes".into()),
    };
    Ok((hex, kind))
}

// ---- requests of the v6 wire alone: the bot decides in `bot_turn::switches` and `bot_turn::tag` ----

fn wire6_request(s: &Snap) -> R<String> {
    match s.kind.as_str() {
        "STEP" => Ok(wire6_step(s)),
        "TAG" => wire6_tag(s),
        // Java then takes MegaMek's own side or hex.
        _ => Err("the sight line and the displacement are wave 2: not ported".into()),
    }
}

fn wire6_place(m: &Mech, w: u8) -> Option<String> {
    (0..8).find_map(|l| m.crits[l].iter().position(|&c| c == CritSlot::Weapon(w)).map(|k| format!("{l}.{k}")))
}

fn wire6_state(s: &Snap) -> PublicState {
    PublicState { board: s.b.clone(), mechs: s.units.clone(), order: vec![], focus: [None; 2] }
}

// Read the same step for displacement timing and for the order itself.
fn wire6_step_name(six: &[Vec<String>]) -> Option<&str> {
    let mut rows = six.iter().filter(|r| r[0] == "STEP");
    let [_, name] = rows.next()?.as_slice() else { return None };
    rows.next().is_none().then_some(name.as_str())
}

/// STEP <name>: what the side's units switch now. The answer: `STEP`, then `id:question=answer;...` for each unit that
/// changes something: `s<bit>` a system, `w<loc.slot>` a weapon's power, `k` heat sinks off, `c<loc.slot>` a charge, `r` the
/// raised shield, `o` the heat order, `g<loc.slot>` the Artemis system (Wire6.order). It never refuses: a step it cannot
/// read, or an answer without a form, changes nothing, and `STEP` alone is always legal.
fn wire6_step(s: &Snap) -> String {
    use bot_sim::steps6::{Question, Step};
    use bot_sim::x6::SYS_ECM;
    let step = match wire6_step_name(&s.six) {
        Some("Start") => Step::Start,
        Some("Movement") => Step::Movement,
        Some("Ranged") => Step::Ranged,
        Some("Physical") => Step::Physical,
        Some("Heat") => Step::Heat,
        Some("End") => Step::End,
        _ => return "STEP".into(),
    };
    let mut said: Vec<(usize, Vec<String>)> = vec![];
    let owned = bot_sim::alternating_turns::in_seat((0..s.units.len())
        .filter(|&i| s.units[i].team == 0 && s.units[i].alive && !s.units[i].ally).collect());
    // The order of a turn whose attack phases had no report was never taken back: MegaMek's modes stay.
    let reset = |i: usize| s.units[i].x6().heat_order != 0 && bot_sim::steps6::eligible(&s.units[i], Question::HeatOrder);
    if step == Step::Movement {
        said.extend(owned.iter().copied().filter(|&i| reset(i)).map(|i| (i, vec!["o=0".to_string()])));
    }
    // The loser of Initiative is not sent: it orders the two sides, and only one side answers here.
    let answers = role(&s.policy).ok().and_then(|role| super::bot_turn::switches(&wire6_state(s), step, 0, 0, role).ok()).unwrap_or_default();
    for (i, q, v) in answers {
        if !owned.contains(&i) { continue; }
        let text = match q {
            // A suite with its probe is one item in MegaMek, switched by the suite's bit.
            Question::System(bit) if bit & SYS_ECM != 0 => Some(format!("s{SYS_ECM}={v}")),
            Question::System(bit) if bit.count_ones() == 1 => Some(format!("s{bit}={v}")),
            Question::System(_) => None,
            Question::Defence(k) => {
                let m = &s.units[i];
                let loc = m.x6().pd[k as usize].loc as usize;
                m.crits[loc].iter().position(|&slot| slot == CritSlot::PointDefence(k))
                    .map(|slot| format!("p{loc}.{slot}={v}"))
            }
            Question::Weapon(w) => wire6_place(&s.units[i], w).map(|p| format!("w{p}={v}")),
            Question::Sinks => Some(format!("k={v}")),
            Question::Charge(w) => wire6_place(&s.units[i], w).map(|p| format!("c{p}={v}")),
            Question::Shield => Some(format!("r={v}")),
            Question::Computer(port) => {
                let p = bot_sim::c3net6::place(&s.units[i], port);
                Some(format!("n{}.{}={v}", p / 12, p % 12))
            }
            Question::Guidance(w) => wire6_place(&s.units[i], w).map(|p| format!("g{p}={v}")),
            Question::HeatOrder => Some(format!("o={v}")),
        };
        let Some(text) = text else { continue };
        match said.iter_mut().find(|x| x.0 == i) {
            Some(x) => x.1.push(text),
            None => said.push((i, vec![text])),
        }
    }
    // Queue an explicit keep or exchange before the host enters END. A later
    // report may reverse a provisional order. Never answer for another seat.
    if step == Step::Heat && bot_sim::rows::enabled() {
        for &i in &owned {
            let m = &s.units[i];
            if m.x6().console_skill != [0, 0] && !m.pilot_unconscious && m.pilot_hits < 6
                && bot_sim::equipment_rules::has_console(m) && !m.crew2.unconscious {
                let order = format!("swap1={}", u8::from(bot_sim::equipment_rules::swap_roles(m)));
                if let Some((_, list)) = said.iter_mut().find(|(k, _)| *k == i) { list.push(order); }
                else { said.push((i, vec![order])); }
            }
        }
    }
    // A later report can remove the last pod or damage the radical sinks.
    // The earlier order would otherwise remain latched on the server.
    if step == Step::Heat {
        for i in owned {
            if reset(i) && !said.iter().any(|(k, _)| *k == i) {
                said.push((i, vec!["o=0".into()]));
            }
        }
    }
    said.iter().fold(String::from("STEP"), |out, (i, list)| out + &format!("\t{}:{}", s.ids[*i], list.join(";")))
}

/// TAG (Core p.53): one unit of the pool, `TAG id twist flipped places target`, or `PASS id`. TAGD id twist flipped places
/// target: the TAG turns declared before it. With the step on it never refuses: whatever it cannot read or say is a pass of
/// a unit of the pool, which is always legal. With the step off it refuses, and Java lets MegaMek's own bot fire the TAGs,
/// as in release 0.1.3.
fn wire6_tag(s: &Snap) -> R<String> {
    use bot_sim::tag6::TagShot;
    if !s.b.switches.on(bot_sim::equipment_switches::TAG_STEP) {
        return Err("the TAG step is off".into());
    }
    let pass = |i: usize| -> R<String> { Ok(format!("PASS\t{}", s.ids[i])) };
    let Ok(Some(pool)) = turn_pool(s) else { return pass(s.actor) };
    let made = || -> R<Vec<TagShot>> {
        let mut made = vec![];
        for r in s.six.iter().filter(|r| r[0] == "TAGD") {
            let [_, id, twist, flipped, places, target] = r.as_slice() else { return Err("TAGD fields".into()) };
            let unit = actor_index(&s.ids, id)?;
            let mut d = TagShot::pass(unit);
            d.posture = if flag(flipped)? { bot_sim::combat::ARMS_REVERSED } else { number(twist)? };
            if places != "-" {
                for p in places.split(',') {
                    d.weapons |= 1 << weapon_at(&s.units[unit], p)?;
                }
                d.target = actor_index(&s.ids, target)?;
            }
            made.push(d);
        }
        Ok(made)
    };
    let Ok(made) = made() else { return pass(pool[0]) };
    let shot = role(&s.policy).ok().and_then(|role| super::bot_turn::tag(&wire6_state(s), &made, &pool, role).ok()).flatten();
    let Some(d) = shot.filter(|d| pool.contains(&d.unit)) else { return pass(pool[0]) };
    let reversed = d.posture == bot_sim::combat::ARMS_REVERSED;
    // A turret turned with TAG has no form on the wire.
    if d.weapons == 0 && d.posture == 0 || !reversed && s.units[d.unit].twist_limit(d.posture)!=d.posture {
        return pass(d.unit);
    }
    let me = &s.units[d.unit];
    let places: Option<Vec<String>> = (0..me.num_weapons).filter(|w| d.weapons >> w & 1 == 1).map(|w| wire6_place(me, w).map(|p| p.replace('.', ":"))).collect();
    let (Some(places), Some(target)) = (places, s.ids.get(d.target)) else { return pass(d.unit) };
    let (places, target) = if places.is_empty() { ("-".to_string(), -1) } else { (places.join(","), *target) };
    Ok(format!("TAG\t{}\t{}\t{}\t{places}\t{target}", s.ids[d.unit], if reversed { 0 } else { d.posture }, u8::from(reversed)))
}

// ---- checks: the rows as text into a unit, and back. ----

#[cfg(test)]
mod wire6_checks {
    use super::*;
    use bot_sim::equipment_switches::EquipmentSwitches;
    use bot_sim::x6::*;

    fn wire6_read(s: &mut Snap) -> R<()> {
        wire6_read_snapshot(s, false)
    }

    fn fields(text: &str) -> Vec<String> {
        text.split('\t').map(str::to_string).collect()
    }

    /// A unit with a weapon in the first slot of each arm, and the record that `make` gives its file.
    fn unit(make: impl FnOnce(&mut MechX6)) -> Mech {
        let mut m = Mech::from_template(0, 0, 0);
        (m.crits[LOC_LA][0], m.crits[LOC_RA][0]) = (CritSlot::Weapon(0), CritSlot::Weapon(1));
        m.num_weapons = m.num_weapons.max(2);
        let mut x = MechX6::NONE;
        make(&mut x);
        *m.x6_mut() = x;
        m
    }

    fn read(m: &mut Mech, row: &str) -> R<()> {
        wire6_unit(m, EquipmentSwitches::NONE, &fields(row))
    }

    #[test]
    fn mek_c_effects_require_a_capable_wire() {
        let mut m = unit(|_| {});
        let row = "emp1=1,1,0,0,3,2,1";
        if !bot_sim::mek_c::enabled() {
            assert!(read(&mut m, row).is_err());
            return;
        }
        read(&mut m, row).unwrap();
        assert_eq!(bot_sim::mek_c::fire_mod(&m), 4);
        assert!(m.x6().status().taser_heat);
        assert!(read(&mut m, "emp1=1,0,0,0,0,2,1").is_err());
        // Four turns, which a taser gives only to an IndustrialMek, come under the row's second version.
        assert!(read(&mut m, "emp1=0,0,0,4,0,0,0").is_err() && read(&mut m, "emp1=0,0,0,0,4,2,1").is_err());
        read(&mut m, "emp2=0,0,0,4,0,0,0").unwrap();
        assert_eq!(m.x6().status().taser_lock, 4);
        read(&mut m, "emp2=1,1,0,3,4,2,1").unwrap();
        let s = m.x6().status();
        assert_eq!((s.taser_lock, s.taser_turns, s.taser_penalty), (3, 4, 2));
        assert!(read(&mut m, "emp2=0,0,0,5,0,0,0").is_err());
        read(&mut m, row).unwrap();
        assert!(read(&mut m, "w@4.0.pulse=1").is_err());
        m.weapons[0].wtype = bot_sim::mech::WeaponType::Tsemp;
        assert!(read(&mut m, "w@4.0.pulse=2").is_err());
        read(&mut m, "emp_version=1\tw@4.0.pulse=2").unwrap();
        assert!(!m.weapon_ready(0));
        bot_sim::mek_c::next_round(&mut m);
        assert!(m.weapon_ready(0));
        m.weapons[0].wtype = bot_sim::mech::WeaponType::TsempOneShot;
        read(&mut m, "emp_version=1\tw@4.0.spent=1").unwrap();
        bot_sim::mek_c::next_round(&mut m);
        assert!(!m.weapon_ready(0));
        assert!(read(&mut m, "emp_version=1\tw@4.0.pulse=2").is_err());
    }

    #[test]
    fn mek_a_read_the_two_shutdown_causes_and_deferred_events() {
        let mut m = unit(|x| { x.set_industrial(true); x.set_drive(bot_sim::industrial::ICE); });
        read(&mut m, "stalled=1\tstall_new=1\tthermal_shutdown=1\tindustrial_crit=1\tlevels_fallen=2\twater_entry=1\twater_due=1").unwrap();
        let x = m.x6();
        assert!(m.shutdown && x.stalled() && x.stall_new() && x.thermal_shutdown());
        assert!(x.industrial_crit() && x.levels_fallen() == 2 && x.water_entry() && x.water_due());
        assert!(read(&mut unit(|_| {}), "stalled=1").is_err());
        assert!(read(&mut unit(|x| x.set_industrial(true)), "water_due=2").is_err());
    }

    #[test]
    fn mek_a_individual_sink_switch_overrides_the_bulk_order() {
        let mut m = unit(|x| x.set_compact_sinks(true));
        m.double_heat_sinks = false;
        m.active_heat_sinks = 9;
        m.crits[LOC_LA][0] = CritSlot::CompactPair;
        m.crit_counts[LOC_LA] = 1;
        read(&mut m, "sinks_off=1\tsink_slots_off=0,0,0,0,1,0,0,0").unwrap();
        assert_eq!(m.sink_cooling(), 8);
        assert!(read(&mut m, "sink_slots_off=0,0,0,0,4096,0,0,0").is_err());
    }

    include!("wire27_checks.rs");
    include!("bld_agree.rs");
    include!("wire26_checks.rs");
    include!("wire25_checks.rs");
    include!("wire6_review.rs");
    include!("wire6_roundtrip.rs");
    include!("wire6_matrix.rs");

    /// Each member of the X6 row: the text, the item the file must have fitted, and the member as read.
    #[test]
    fn every_member_of_the_x6_row_reaches_its_field() {
        type Case = (&'static str, fn(&mut MechX6), fn(&MechX6) -> bool);
        let cases: [Case; 21] = [
            ("sys_on=1", |x| x.sys_fitted = SYS_STEALTH | SYS_ECM, |x| x.sys_on == SYS_STEALTH),
            ("sys_on=80", |x| x.sys_fitted = SYS_BLUE_SHIELD | SYS_POINT_DEFENCE, |x| x.sys_on == SYS_BLUE_SHIELD),
            ("blue_turns=3", |x| x.gyro_kind = 1, |x| x.blue_turns == 3),
            ("sinks_off=4", |x| x.gyro_kind = 1, |x| x.sinks_off == 4),
            ("rhs=2\trhs_uses=3\tfired=1", |x| x.rhs = 1, |x| (x.rhs, x.rhs_uses, x.fired) == (2, 3, true)),
            ("cool_pods=1\theat_order=19", |x| x.cool_pods = 2, |x| (x.cool_pods, x.heat_order) == (1, 19)),
            ("wing_hits=2", |x| x.wing = 1, |x| x.wing_hits == 2),
            ("scm_hits=1", |x| x.scm = 1, |x| x.scm_hits == 1),
            ("structure_half=6", |x| x.structure_kind = 2, |x| x.structure_half == 6),
            ("armor_half=129", |x| x.armor_kind = ARMOR_KIND_HARDENED, |x| x.armor_half == 129),
            ("pods=0,1,0,0,0,0,0,4", |x| x.gyro_kind = 1, |x| x.pods[1] == 1 && x.pods[7] == 4),
            ("pods_new=8,0,0,0,0,0,0,0", |x| x.gyro_kind = 1, |x| x.pods_new[0] == 8),
            ("shield_da=3,0\tshield_dc=11,0\tshield_raised=1", |x| x.shield_size = [2, 0], |x| (x.shield_da, x.shield_dc, x.shield_raised) == ([3, 0], [11, 0], 1)),
            ("w@4.0.jammed=1", |x| x.gyro_kind = 1, |x| x.mounts[0].flags & MOUNT_JAMMED == 0), // no rotary gun: main's matter
            ("w@4.0.spent=1", |x| x.mounts[0].flags = MOUNT_ONE_SHOT, |x| x.mounts[0].flags == MOUNT_ONE_SHOT | MOUNT_SPENT),
            ("w@5.0.off=1", |x| x.gyro_kind = 1, |x| x.weap_off == 2),
            ("w@5.0.charge=2", |x| x.mounts[1].flags = MOUNT_CAPACITOR, |x| x.mounts[1].charge == 2),
            ("w@4.0.guide_off=1", |x| x.gyro_kind = 1, |x| x.mounts[0].flags == MOUNT_FCS_OFF),
            ("pd=1,2,0,1,2,3,1,0,0,0,0,0,0,0,0,0", |x| (x.pd[0], x.pd[1]) = (PointDefence { kind: 2, loc: 3, destroyed: 0, used: 0 }, PointDefence { kind: 1, loc: 2, destroyed: 0, used: 0 }),
                |x| (x.pd[0].destroyed, x.pd[0].used, x.pd[1].destroyed, x.pd[1].used) == (1, 0, 0, 1)),
            ("unjam=1", |x| x.gyro_kind = 1, |x| x.unjam == 0), // nothing is jammed
            ("stand=2", |x| x.gyro_kind = 1, |x| x.gyro_kind == 1),
        ];
        for (row, make, holds) in cases {
            let mut m = unit(make);
            read(&mut m, row).unwrap_or_else(|e| panic!("{row}: {e}"));
            assert!(holds(m.x6()), "{row}: {:?}", m.x6());
        }
    }

    #[test]
    fn a_member_without_its_item_or_out_of_range_is_refused() {
        for row in ["rhs=1", "wing_hits=1", "scm_hits=1", "shield_raised=1", "turret_facing=2", "structure_half=1", "armor_half=1", "cool_pods=1",
            "nothing=1", "w@4.0.nothing=1", "w@4.1.off=1", "sys_on=999", "pods=1", "fired=2", "w@4.0.charge=3", "sys_on=1\tsys_on=1"] {
            let mut m = unit(|x| x.gyro_kind = 1);
            assert!(read(&mut m, row).is_err(), "{row}");
        }
        // Java always names these for a unit that carries the item.
        for make in [(|x| x.sys_fitted = SYS_STEALTH) as fn(&mut MechX6), |x| x.cool_pods = 1, |x| x.rhs = 1, |x| x.shield_size = [1, 0]] {
            assert!(read(&mut unit(make), "blue_turns=1").is_err());
        }
    }

    /// A design of release 0.1.3 keeps an empty record whatever its row says, but for the pods that others put on it.
    #[test]
    fn a_released_design_keeps_an_empty_record() {
        let mut m = unit(|_| {});
        read(&mut m, "sys_on=192\tsinks_off=2\tw@4.0.off=1\tw@5.0.jammed=1\theat_order=1\tstand=1").unwrap();
        assert!(m.x6_empty());
        assert_eq!(m, unit(|_| {}));
        read(&mut m, "pods=0,0,1,0,0,0,0,0").unwrap();
        assert_eq!(m.x6().pods[2], 1);
    }

    /// A suite gets its record with its first turn off, as a step sets it (`Question::System`); switched on it has none.
    #[test]
    fn a_suite_switched_off_gets_its_record() {
        let mut m = unit(|_| {});
        (m.crits[LOC_LA][1], m.has_ecm) = (CritSlot::ECM, true);
        read(&mut m, "sys_on=64").unwrap();
        assert!(m.x6_empty());
        read(&mut m, "sys_on=0").unwrap();
        assert_eq!((m.x6().sys_fitted, m.x6().sys_on, m.crit_hit[LOC_LA][1]), (SYS_ECM, 0, false));
    }

    #[test]
    fn widened_rows_are_split_into_mains_row_and_the_v6_part() {
        let take = |line: &str| {
            let (mut meta, mut six) = (vec![fields("PDECL\t1\t2\tPush\t0\t0")], vec![]);
            let t: Vec<&str> = line.split('\t').collect();
            let taken = wire6_take(&t, &mut meta, &mut six).unwrap();
            (taken, meta[1..].iter().map(|r| r.join(" ")).collect::<Vec<_>>().join("|"), six.iter().map(|r| r.join(" ")).collect::<Vec<_>>().join("|"))
        };
        let both = |meta: &str, six: &str| (true, meta.to_string(), six.to_string());
        let mains = (false, String::new(), String::new());
        assert_eq!(take("WIRE6\t2"), both("", "WIRE6 2"));
        assert_eq!(take("MINE\t2\t3\t1\t8\t3"), both("", "MINE 2 3 1 8 3"));
        assert_eq!(take("X6\t7\t2\tsys_on=1"), both("", "X6 7 2 sys_on=1"));
        assert_eq!(take("WARM\t7\t3\t0\t12"), both("WARM 7 3 0", "WARM 7 12"));
        assert_eq!(take("WARM\t7\t3\t0"), mains);
        assert_eq!(take("XHEX\t7\t4:0\t3\t5\t0\t1\t0"), both("XHEX 7 4:0 3 5 0 1", "XHEX 7 4:0 0"));
        assert_eq!(take("XHEX\t7\t4:0\t3\t5\t0\t1"), mains);
        assert_eq!(take("ROUNDS\t7\t2:3:1,3:4:135,3:5:0"), both("ROUNDS 7 2:3:1,3:5:0", "ROUNDS 7 3:4:135"));
        assert_eq!(take("LOAD\t7\t4:0:129"), both("", "LOAD 7 4:0:129"));
        assert_eq!(take("ROUNDS\t7\t2:3:1"), mains);
        assert_eq!(take("PDECL\t7\t8\tWeaponLeftPunchOn\t0\t0"), both("PDECL 7 8 WeaponLeftPunch 0 0", "PDECL 1 1 0"));
        assert_eq!(take("PDECL\t7\t8\tMuleRight\t0\t0"), both("PDECL 7 8 MuleRight 0 0", "PDECL 1 0 2"));
        assert_eq!(take("PDECL\t7\t8\tPunchLeft\t0\t0"), mains);
        assert_eq!(take("PDECL\t7\t1,0\tPunchLeft\t0\t0"), both("PDECL 7 7 PunchLeft 0 0", "PDECL 1 0 0 1,0"));
        // Main's SIDE, of a deployment, has two fields; v6's chosen sight line four.
        assert_eq!(take("SIDE\t1"), mains);
        assert_eq!(take("SIDE\t7\t8\t3,4;3,5"), both("", "SIDE 7 8 3,4;3,5"));
        assert_eq!(take("STEP\tHeat"), both("", "STEP Heat"));
        assert_eq!(take("TAGD\t7\t1\t0\t4:0\t8"), both("", "TAGD 7 1 0 4:0 8"));
        assert_eq!(take("DECL\t7\t0\t8\t4:0\t-1\t-\t-\t-\t-1"), mains);
        let t = ["WIRE6", "1"];
        assert!(wire6_take(&t, &mut vec![], &mut vec![]).is_err());
    }

    fn snap(kind: &str, units: Vec<Mech>, meta: &[&str], six: &[&str]) -> Snap {
        let ids = (0..units.len() as i32).map(|i| 7 + i).collect();
        Snap { victory_rows: vec![], contacts: vec![], targets: None, kind: kind.into(), policy: "queen".into(), round: 1, quiet: 0, limit: None, actor: 0, b: Board::new_flat(8, 8), units, ids,
            meta: meta.iter().map(|r| fields(r)).collect(), six: six.iter().map(|r| fields(r)).collect() }
    }

    /// A LAM in fighter form is a contact. A Mek with fewer guns than it stayed behind its hill for good, whatever the fighter had left.
    #[test]
    fn a_crippled_contact_is_not_hidden_from() {
        let mut units = pair(|_| {});
        units[1].team = 0;
        units[1].id = 1;
        let mut s = snap("MOVE", units, &[], &[]);
        for y in 0..8 { s.b.get_mut(Coord::new(5, y)).elevation = 5; }
        let end = |x, y, facing| MoveCandidate { dest: Coord::new(x, y), facing, mode: MoveMode::Stationary, hexes_moved: 0, mp_spent: 0, heat: 0,
            attempt_stand: false, end_prone: false, entered_water: false, run_path: Default::default(), boost: 0, x6: Default::default() };
        let (open, hidden) = (end(3, 6, 0), end(7, 3, 5));
        let ours: u32 = s.units.iter().map(|m| u32::from(m.total_armor()) + u32::from(m.total_internal())).sum();
        for (points, hides) in [("0".to_string(), true), ((2 * ours).to_string(), true), ((ours / 10).to_string(), false)] {
            let row = format!("CONTACT\t3\t1\t3\t3\t1\t20:6:12:18\t{points}");
            s.contacts = vec![mixed_contact(&s.b, &row.split('\t').collect::<Vec<_>>()).unwrap()];
            let score = |m| contact_score(&s, m, None, loss_weight(&s));
            assert_eq!(score(&hidden) < score(&open), hides, "{points} of {ours}");
        }
    }

    #[test]
    fn public_action_rows_distinguish_an_empty_packet_from_a_filtered_order() {
        let mut s = snap("FIRE", pair(|_| {}), &["PHASE\t1\t1\t0\t1", "USED\t0\t1", "POOL\t7",
            "TURNS\t1\t0", "DECL\t8\t0\t-1\t-\t-1\t-\t-\t-\t-1"], &[]);
        let seen = |s: &Snap| capture(s).unwrap().shots[0].x6().public_action;
        assert!(!seen(&s));
        s.meta.push(fields("XACT1\t8"));
        assert!(seen(&s));
        s.meta.pop();
        s.meta.push(fields("MIXED_GAME\t1"));
        assert!(seen(&s)); // rc2 named the actor but lost the LRM row
        s.meta[4] = fields("DECL\t8\t0\t7\t4:0\t-1\t-\t-\t-\t-1");
        s.meta.push(fields("XACT1\t8\t105\t7\t2"));
        let d = capture(&s).unwrap().shots[0];
        assert_eq!((d.weapon_mask, d.x6().outside_target, d.x6().outside_mod), (1, 1, 2));
        s.meta.push(fields("XACT1\t8"));
        assert!(capture(&s).is_err());
    }

    #[test]
    fn a_public_arrow_launch_at_a_hex_keeps_our_turn() {
        for mixed in [false, true] {
            let mut s = snap("FIRE", pair(|_| {}), &["PHASE\t1\t1\t0\t1", "USED\t0\t1", "POOL\t7",
                "TURNS\t1\t0", "DECL\t8\t0\t-1\t-\t-1\t-\t-\t-\t-1", "XACT1\t8"], &[]);
            if mixed { s.meta.push(fields("MIXED_GAME\t1")); }
            s.six.push(fields("IVNOW\t1\t8\t4:0"));
            let d = capture(&s).unwrap().shots[0];
            assert_eq!((d.x6().launches, d.x6().public_action), (1, false));
            s.meta[4] = fields("DECL\t8\t1\t-1\t-\t-1\t-\t-\t-\t-1");
            assert!(capture(&s).is_err());
        }
    }

    #[test]
    fn integral_load_uses_design_base() {
        for clan in [false,true] {
            for mixed in [false,true] {
                let mut m = unit(|x| x.mounts[0].flags = MOUNT_ONE_SHOT);
                m.is_clan = clan;
                m.mixed_tech = mixed;
                m.weapons[0].wtype = bot_sim::mech::WeaponType::ClanLRM10;
                assert_eq!(wire6_integral(&mut m, 0, "149", true).is_ok(), clan || mixed);
                assert!(wire6_integral(&mut m, 0, "128", true).is_ok());
            }
        }
    }

    #[test]
    fn public_apollo_hex_survives_with_and_without_a_cannon() {
        // Council caches these settings on first use. Give the test a fresh
        // process with main()'s release values, never mutate parallel tests.
        if std::env::var_os("APOLLO_ROLE_CHILD").is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact","bridge::wire6_checks::public_apollo_hex_survives_with_and_without_a_cannon",
                       "--test-threads=1"])
                .env("APOLLO_ROLE_CHILD","1").env("BOT_THREADS","1")
                .env("BOT_COUNCIL_FIRE_ROUNDS","1").env("BOT_COUNCIL_FIRE_LEAF","1")
                .env("BOT_COUNCIL_MODEL","1").env("BOT_COUNCIL_FIRE_SEEDS","8")
                .env("BOT_COUNCIL_CHEAP_OTHERS","1").env("BOT_FIRE_MARGIN","0.05")
                .output().unwrap();
            assert!(status.status.success(), "{} {}", String::from_utf8_lossy(&status.stdout), String::from_utf8_lossy(&status.stderr));
            return;
        }
        use bot_sim::mech::{EngineType, LOC_CT, LOC_LT, LOC_RT, WeaponType::*};
        use bot_sim::equipment_rules::BinPolicy;
        use bot_sim::rng::Rng;
        for cannon in [false,true] {
            let mut a = Mech::new_empty(1,1,0,"Apollo",80,1000,false,EngineType::Standard,false,4,0,20,
                [40;11],[true;2],[true;2]);
            a.add_weapon(MRM30, LOC_RT, false);
            a.weapons[0].has_apollo = true;
            a.add_ammo(MRM30,LOC_LT,8);
            a.gunnery = 0;
            a.pos = Coord::new(6,13);
            if cannon {
                a.add_weapon(ThumperCannon,LOC_CT,false);
                a.add_ammo(ThumperCannon,LOC_LT,2);
            }
            let mut t = Mech::from_template(0,0,0);
            t.pos = Coord::new(6,10);
            t.facing = 3;
            let mut defender = t;
            defender.id = 2;
            defender.add_ams(LOC_CT,false);
            defender.add_ammo(ISAMSAmmo,LOC_LT,1);
            defender.count_ams_ammo();
            let mut s = snap("FIRE",vec![t,a,defender],&["PHASE\t12\t1\t0\t1","TURNS\t1\t0\t0",
                "USED\t0\t1","POOL\t7\t9","DECL\t8\t0\t-1\t-\t-1\t-\t-\t-\t-1"],&["WIRE6\t2"]);
            s.b = Board::new_flat(16,20);
            let row = ["XHEX","8","3:0","6","10","0","0","3","D","-1","0","0"];
            assert!(wire6_take(&row[..if cannon {12} else {8}],&mut s.meta,&mut s.six).unwrap());
            let earlier = capture(&s).unwrap();
            let binding = phase_history::bind_public(&s.b,&s.units,earlier.public()).unwrap();
            let now = capture(&s).unwrap();
            let mut units = s.units.clone();
            let p = phase_history::import_public(&s.b,&mut units,&binding,now.public()).unwrap().into_prefix();
            let h = p.hex_attacks()[0];
            assert!(h.x6().saturation);
            let mut clear = h;
            clear.x6_mut().saturation = false;
            let tn = |order| bot_sim::fire_smoke::planned_hex(&s.b,&a,order,None).unwrap();
            assert_eq!(tn(&h),tn(&clear)+4);
            let mut dealt = false;
            for seed in 1..20 {
                let mut roster = units.clone();
                phase_history::resolve_first(&s.b,&mut roster,&p,&[],[BinPolicy::Drain;2],&mut Rng::new(seed));
                assert_eq!(roster[1].weapon_heat_this_turn,10);
                assert_eq!(roster[2].ams_shots_this_turn,1);
                assert_eq!(roster[0].damage_taken_this_phase,roster[2].damage_taken_this_phase);
                dealt |= roster[0].damage_taken_this_phase>0;
            }
            assert!(dealt);
            let state = PublicState {board:s.b.clone(),mechs:units,order:vec![],focus:[Some(1),None]};
            for role in [12,17] {
                let (_,next) = crate::bot_turn::proposal(&state,&p,0,role,415).unwrap();
                assert!(matches!(next.attacker_idx,0|2));
            }
            s.units[1].weapons[0].has_apollo = false;
            assert!(capture(&s).is_err());
        }
    }

    #[test]
    fn allied_cannon_has_a_public_load_but_no_private_bin() {
        if std::env::var_os("BOT_STABILITY").is_none() {
            assert!(std::process::Command::new(std::env::current_exe().unwrap())
                .env("BOT_STABILITY", "1").arg("allied_cannon_has_a_public_load").status().unwrap().success());
            return;
        }
        use bot_sim::mech::{WeaponType::SniperCannon, LOC_LT};
        let mut units = pair(|_| {});
        let mut target = units[1].clone();
        target.id = 2;
        target.pos = Coord::new(3, 0);
        units.push(target);
        let a = &mut units[1];
        a.team = 0;
        a.id = 1;
        a.facing = 0;
        a.gunnery = 4;
        a.weapons[0].wtype = SniperCannon;
        a.num_ammo = 0;
        a.crit_counts[LOC_LT] = 0;
        a.add_ammo(SniperCannon, LOC_LT, 2);
        for hex in [true, false] {
            let mut rows = vec!["PHASE\t1\t1\t0\t0","USED\t1\t0","POOL\t7"];
            if hex {
                rows.extend(["DECL\t8\t0\t-1\t-\t-1\t-\t-\t-\t-1","XHEX\t8\t4:0\t3\t0\t0\t0"]);
            } else {
                rows.push("DECL\t8\t0\t9\t4:0\t-1\t-\t-\t-\t-1");
            }
            for ally in [false,true] {
                units[1].ally = ally;
                let s = snap("FIRE", units.clone(), &rows, &[]);
                let c = capture(&s).unwrap();
                let mut roster = s.units.clone();
                let binding = phase_history::bind_public(&s.b, &roster, c.public()).unwrap();
                let imported = phase_history::import_public(&s.b, &mut roster, &binding, c.public()).unwrap();
                let restored = phase_history::restore_own_bins(&imported,&roster,&c.own);
                assert_eq!(restored.is_ok(), ally, "hex={hex}, ally={ally}, error={:?}", restored.err());
            }
        }
    }

    #[test]
    fn cannon_hex_bin_round_trip() {
        use bot_sim::mech::{WeaponType::SniperCannon, LOC_LT};
        let mut units = pair(|_| {});
        let a = &mut units[1];
        a.team = 0;
        a.id = 1;
        a.facing = 0;
        a.gunnery = 4;
        a.weapons[0].wtype = SniperCannon;
        a.num_ammo = 0;
        a.crit_counts[LOC_LT] = 0;
        a.add_ammo(SniperCannon, LOC_LT, 2);
        let s = snap("FIRE", units, &["PHASE\t1\t1\t0\t0", "USED\t1\t0", "POOL\t7",
            "DECL\t8\t0\t-1\t-\t-1\t-\t-\t-\t-1", "XHEX\t8\t4:0\t3\t0\t0\t0",
            "OWNBIN\t8\t4:0\t2:1"], &[]);
        let c = capture(&s).unwrap();
        assert_eq!(c.hex[0].x6().bin, 0); // public record never carries a private bin
        let mut roster = s.units.clone();
        let binding = phase_history::bind_public(&s.b, &roster, c.public()).unwrap();
        let imported = phase_history::import_public(&s.b, &mut roster, &binding, c.public()).unwrap();
        assert!(phase_history::restore_own_bins(&imported,&roster,&c.own).is_err());
        let own = phase_history::restore_own_bins_with_hex(&imported, &roster, &c.own, &c.own_hex).unwrap();
        let mut changed=s;
        changed.meta.last_mut().unwrap()[3]="2:0".into();
        let next=capture(&changed).unwrap();
        assert_eq!(next.own,c.own);
        assert_ne!(next.own_hex,c.own_hex);
        assert_eq!(own.hex_attacks()[0].x6().bin, 2);
        assert_eq!(own.declared()[0].bin[0], bot_sim::combat::BIN_AUTO);
    }

    #[test]
    fn cannon_hex_indirect_binding_is_not_dropped() {
        let mut six=vec![];
        let mut meta=vec![];
        let row=["XHEX","7","4:0","3","2","0","0","0","I","8"];
        assert!(wire6_take(&row,&mut meta,&mut six).unwrap());
        assert_eq!(meta[0],fields("XHEX\t7\t4:0\t3\t2\t0\t0"));
        assert_eq!(six[0],fields("XHEX\t7\t4:0\t0\tI\t8"));
    }

    #[test]
    fn cannon_turret_hex_uses_posture() {
        let mut units=pair(|_| {});
        let m=&mut units[0];
        m.pos=Coord::new(2,4);
        m.facing=0;
        m.weapons[0].wtype=bot_sim::mech::WeaponType::ThumperCannon;
        m.weapons[0].loc=bot_sim::mech::LOC_RT as u8;
        m.add_ammo(bot_sim::mech::WeaponType::ThumperCannon,bot_sim::mech::LOC_LT,1);
        m.x6_mut().entity_kind=QUAD;
        m.x6_mut().mounts[0].flags |= MOUNT_QUAD_TURRET;
        let mut s=snap("FIRE",units,&[], &["WIRE6\t2","DECL6\t7\tq=1"]);
        let mut d=[WeaponDeclaration::hold(0)];
        let mut h=[bot_sim::fire_smoke::HexAttack{attacker:0,w_idx:0,hex:Coord::new(6,4),twist:0,secondary:false,x6:Default::default()}];
        wire6_declared(&s,&mut d,&mut h).unwrap();
        assert_eq!((d[0].torso_twist,h[0].twist),(0,9));
        let ok=|a:&Mech|bot_sim::fire_smoke::hex_to_hit(&s.b,a,0,h[0].hex,h[0].twist,false).is_some();
        let mut m=s.units[0];
        assert!(ok(&m));
        m.x6_mut().turret_locked=1;
        assert!(!ok(&m));
        m.x6_mut().mounts[0].flags=0;
        assert!(!ok(&m));
        s.six[1]=fields("DECL6\t7\tq=6");
        assert!(wire6_declared(&s,&mut d,&mut h).is_err());
    }

    #[test]
    fn cannon_opponent_hex_survives_both_snapshots_and_both_release_roles() {
        // Council caches these settings on first use. Give the test a fresh
        // process with main()'s release values, never mutate parallel tests.
        if std::env::var_os("CANNON_ROLE_CHILD").is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact","bridge::wire6_checks::cannon_opponent_hex_survives_both_snapshots_and_both_release_roles",
                       "--test-threads=1"])
                .env("CANNON_ROLE_CHILD","1").env("BOT_THREADS","1")
                .env("BOT_COUNCIL_FIRE_ROUNDS","1").env("BOT_COUNCIL_FIRE_LEAF","1")
                .env("BOT_COUNCIL_MODEL","1").env("BOT_COUNCIL_FIRE_SEEDS","8")
                .env("BOT_COUNCIL_CHEAP_OTHERS","1").env("BOT_FIRE_MARGIN","0.05")
                .output().unwrap();
            assert!(status.status.success());
            return;
        }
        // Core pp.62,70,183: no search for a replacement spotter.
        use bot_sim::mech::{EngineType,LOC_LT,LOC_RT,WeaponType};
        let mut a = Mech::new_empty(1,1,0,"Sniper",80,1000,false,EngineType::Standard,false,4,0,20,
            [40;11],[true;2],[true;2]);
        a.add_weapon(WeaponType::SniperCannon, LOC_RT, false);
        a.add_ammo(WeaponType::SniperCannon, LOC_LT, 1);
        a.pos = Coord::new(6,14);
        let mut t = Mech::from_template(0,0,0);
        t.pos = Coord::new(6,10);
        let mut spot = Mech::from_template(2,1,0);
        spot.pos = Coord::new(6,7);
        spot.facing = 3;
        let mut s = snap("FIRE",vec![t,a,spot],&["PHASE\t12\t1\t0\t1","TURNS\t1\t0\t1",
            "USED\t0\t1","POOL\t7","DECL\t8\t0\t-1\t-\t-1\t-\t-\t-\t-1"],&["WIRE6\t2"]);
        s.b = Board::new_flat(16,20);
        s.b.get_mut(Coord::new(6,12)).elevation=5;
        let row = ["XHEX","8","3:0","6","10","0","0","0","I","9"];
        assert!(wire6_take(&row,&mut s.meta,&mut s.six).unwrap());
        let read = |s:&Snap| -> R<_> {
            let earlier=capture(s)?;
            let binding=phase_history::bind_public(&s.b,&s.units,earlier.public())?;
            let now=capture(s)?;
            let mut units=s.units.clone();
            let imported=phase_history::import_public(&s.b,&mut units,&binding,now.public())?;
            let prefix=phase_history::restore_own_bins(&imported,&units,&now.own)?;
            Ok((PublicState { board:s.b.clone(), mechs:units, order:vec![], focus:[Some(2),None] },prefix))
        };
        let (state,p)=read(&s).unwrap();
        assert_eq!(p.hex_attacks()[0].x6().spotter,3);
        for role in [12,17] {
            let (_,shot)=crate::bot_turn::proposal(&state,&p,0,role,415).unwrap();
            assert_eq!(shot.attacker_idx,0);
        }
        s.b.get_mut(Coord::new(6,12)).elevation=0;
        assert!(read(&s).is_err());
        s.b.get_mut(Coord::new(6,12)).elevation=5;
        s.six.pop();
        assert!(read(&s).is_err());
    }

    #[test]
    fn r4_pre_cut_turret_bytes() {
        // Literal BOT-FA01/X6, q=2, chassis byte 0 on the hex.
        let bytes: &[u8] = &[
            66,79,84,45,70,65,48,49,1,1,1,1,1,1,1,1,1,1,1,1,1,1,
            1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,0,0,0,
            0,0,0,0,0,0,1,0,255,1,0,0,0,0,0,0,0,0,0,0,0,255,
            255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,
            255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,0,0,1,0,1,
            0,0,2,0,2,0,88,54,5,0,0,0,0,0,0,0,0,0,0,0,0,0,
            0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
            0,0,0,0,0,0,0,0,0,2,1,0,2,
        ];
        use crate::private_action::{decode, Context};
        let c=Context{identity:[1;32],round:1,ordinal:0,side:0};
        let (d,e)=decode(c,bytes).unwrap();
        assert_eq!((d.posture(),e.hex[0].twist,e.hex[0].x6().bin),(10,10,1));
    }

    #[test]
    fn r4_typed_xspot_and_roll_sequence_are_recognised() {
        let mut meta=vec![];
        let mut six=vec![];
        let row=["XSPOT","7","H","clear","6","10"];
        assert!(wire6_take(&row,&mut meta,&mut six).unwrap());
        let mut s=snap("FIRE",pair(|_|{}),&[],&["WIRE6\t2","DECL6\t7\to=4:0,5:0"]);
        let mut d=WeaponDeclaration::hold(0);
        d.weapon_mask=3;
        d.target_idx=1;
        wire6_declared(&s,&mut [d],&mut []).unwrap();
        s.six[1]=fields("DECL6\t7\to=4:0,4:0");
        assert!(wire6_declared(&s,&mut [d],&mut []).is_err());
    }

    #[test]
    fn r4_private_record_keeps_type_order_and_both_lines() {
        use crate::private_action::{decode,encode,Context,Extras};
        use bot_sim::target6::Target;
        let c=Context {identity:[2;32],round:2,ordinal:1,side:1};
        let mut d=WeaponDeclaration::hold(0);
        d.target_idx=1;
        d.weapon_mask=1;
        d.x6_mut().sequence[..2].copy_from_slice(&[2,1]);
        let at=Coord::new(6,10);
        let h=bot_sim::fire_smoke::HexAttack{attacker:0,w_idx:1,hex:at,twist:0,secondary:false,
            x6:HexAttackX6{spotter:3,line:1,spot_line:2,ignite:true,..Default::default()}};
        for t in [Target::Clear(at),Target::Ignite(at),Target::Unknown,Target::Unit(1)] {
            let e=Extras{hex:vec![h],tree:false,standalone:Some(t)};
            let record=encode(c,&d,&e).unwrap();
            assert_eq!(decode(c,&record),Ok((d,e)));
            assert!(decode(c,&record[..record.len()-1]).is_err());
        }
    }

    #[test]
    fn r4_two_snapshots_bind_standalone_hex_and_shot() {
        use bot_sim::mech::{EngineType,LOC_LT,LOC_RT,WeaponType};
        use bot_sim::target6::Target;
        let mut a=Mech::new_empty(1,1,0,"Sniper",80,1000,false,EngineType::Standard,false,4,0,20,
            [40;11],[true;2],[true;2]);
        a.add_weapon(WeaponType::SniperCannon,LOC_RT,false);
        a.add_ammo(WeaponType::SniperCannon,LOC_LT,1);
        a.pos=Coord::new(6,14);
        let mut t=Mech::from_template(0,0,0);
        t.pos=Coord::new(6,10);
        let mut spot=Mech::from_template(2,1,0);
        spot.pos=Coord::new(6,7);
        let view=|kind:&str| {
            let mut s=snap("FIRE",vec![t,a,spot],&["PHASE\t12\t1\t0\t1","TURNS\t1\t1\t0",
                "USED\t0\t2","POOL\t7","DECL\t9\t0\t-1\t-\t-1\t-\t-\t-\t-1",
                "DECL\t8\t0\t-1\t-\t-1\t-\t-\t-\t-1"],&["WIRE6\t2","DECL6\t8\to=3:0"]);
            s.b=Board::new_flat(16,20);
            s.b.get_mut(Coord::new(6,12)).elevation=5;
            for row in [&["XSPOT","9","H",kind,"6","10"][..],
                        &["XHEX","8","3:0","6","10","0","0","0","I","9","0","0"][..]] {
                assert!(wire6_take(row,&mut s.meta,&mut s.six).unwrap());
            }
            s
        };
        let first=view("clear");
        let one=capture(&first).unwrap();
        let key=phase_history::bind_public(&first.b,&first.units,one.public()).unwrap();
        let mut second=view("clear");
        let two=capture(&second).unwrap();
        let p=phase_history::import_public(&second.b,&mut second.units,&key,two.public()).unwrap();
        assert_eq!(p.standalone_spotters(),&[(2,Target::Clear(t.pos))]);
        assert_eq!(p.declared()[1].x6().sequence[0],1);
        assert_eq!(p.hex_attacks()[0].binding().unwrap().spotter,2);
        phase_history::with_prefix(&second.b,&p,|| {
            let saved=crate::private_action::Extras::committed(2);
            assert_eq!(saved.standalone,Some(Target::Clear(t.pos)));
            assert_eq!(phase_history::capture_prefix(&second.units,0).standalone_spotters(),p.standalone_spotters());
        });
        let mut stale=view("ignite");
        let other=capture(&stale).unwrap();
        assert!(phase_history::import_public(&stale.b,&mut stale.units,&key,other.public()).is_err());
    }

    fn pair(make: fn(&mut MechX6)) -> Vec<Mech> {
        let (mut a, mut t) = (unit(make), unit(|_| {}));
        (t.team, t.pos) = (1, Coord::new(3, 3));
        a.pos = Coord::new(1, 1);
        vec![a, t]
    }

    #[test]
    fn observers_agree_after_tie_loss_cap_and_reversal() {
        if !bot_sim::rows::enabled() { return; }
        use bot_sim::rng::Rng;
        let seed = (0..5000).find(|&seed| {
            let mut r = Rng::new(seed);
            r.roll_2d6() == r.roll_2d6() + 5 && r.roll_2d6() > r.roll_2d6() + 5
        }).unwrap();
        for (seat, row) in [(0,"INIT1\t0\t3\t0\t1\t1"),(1,"INIT1\t3\t0\t1\t0\t0")] {
            let mut s = snap("MOVE", pair(|_| {}), &[&format!("MOVECTX\t{seat}\t1"), "SLOTS\t1"],
                &["WIRE6\t2","X6\t7\t2","X6\t8\t2",row]);
            wire6_read_snapshot(&mut s, true).unwrap();
            let (state, _) = movement_state(&s).unwrap();
            assert_eq!(state.mechs[0].team, seat);
            let mut init = state.board.initiative;
            assert_eq!((init.base,init.die),([0,3],Some([0,2])));
            let mut dice = Rng::new(seed);
            assert_eq!(init.roll(&mut dice),(1,0));
            assert_eq!(init.die,Some([0,3]));
            let mut expected = Rng::new(seed);
            for _ in 0..4 { expected.roll_2d6(); }
            assert_eq!(dice.next_u64(),expected.next_u64());
            for _ in 0..5 { init.after(1); }
            assert_eq!(init.die,Some([0,6]));
            init.after(0);
            assert_eq!(init.die,Some([1,0]));
        }
    }

    #[test]
    fn rows_keep_the_host_order_and_queue_only_our_console() {
        let mut units = pair(|_| {});
        for m in &mut units {
            m.cockpit = bot_sim::mech::COCKPIT_CONSOLE;
            m.gunnery = 5;
            m.piloting = 6;
        }
        let mut s = snap("STEP", units, &[], &["WIRE6\t2", "X6\t7\t2", "X6\t8\t2", "STEP\tHeat",
            "INIT1\t3\t0\t1\t0\t0", "CONSOLE1\t7\t1\t2\t3\t1\t0\t0", "CONSOLE1\t8\t0\t1\t2\t0\t0\t0"]);
        wire6_read_snapshot(&mut s, true).unwrap();
        if bot_sim::rows::enabled() {
            assert_eq!(s.b.initiative.die, Some([2, 0]));
            assert_eq!(s.b.initiative.base, [3, 0]);
            assert_eq!(absolute_board(&s, 0).initiative, s.b.initiative);
            let other = absolute_board(&s, 1).initiative;
            assert_eq!(other.base, [0, 3]);
            assert_eq!(other.die, Some([0, 2]));
            assert!(s.units[0].console_seat);
            assert_eq!(wire6_step(&s), "STEP\t7:swap1=1");
            s.units[0].crew2.unconscious = true;
            assert_eq!(wire6_step(&s), "STEP");
        } else {
            assert_eq!(s.b.initiative, Default::default());
            assert_eq!(wire6_step(&s), "STEP");
        }
        s.six.push(fields("INIT1\t0\t0\t7\t0\t0"));
        assert!(wire6_read_snapshot(&mut s, true).is_err());
    }

    #[test]
    fn equipment_requirements_belong_to_one_snapshot() {
        let mut plain = snap("FIRE", pair(|_| {}), &[], &[]);
        assert!(wire6_read_snapshot(&mut plain, wire6_items(&[Item::Quad])).is_err());
        wire6_read_snapshot(&mut plain, wire6_items(&[Item::Talons])).unwrap();
        let mut extended = snap("FIRE", pair(|_| {}), &[], &["WIRE6\t2", "X6\t7\t2"]);
        assert_eq!(wire6_read_snapshot(&mut extended, true).unwrap_err(), "no X6 row for unit 8");
        extended.six.push(fields("X6\t8\t2"));
        wire6_read_snapshot(&mut extended, true).unwrap();
    }

    #[test]
    fn explicit_narc_rounds_override_plain_bins() {
        use bot_sim::mech::{AmmoBin, Munition, WeaponType};
        let mut m = unit(|_| {});
        m.is_clan = false;
        m.num_ammo = 1;
        m.crit_counts[LOC_LA] = 3;
        m.crits[LOC_LA][2] = CritSlot::Ammo(0);
        m.ammo[0] = AmmoBin { loc: LOC_LA as u8, wtype: WeaponType::LRM15, shots: 8, destroyed: false, munition: Munition::Standard };
        wire6_loadout(&mut m, "", &["4:2:150"], true).unwrap();
        assert_eq!(m.ammo[0].munition, Munition::NarcEquipped);
    }

    #[test]
    fn c3_ground_rows_use_full_ids_and_real_mounts() {
        use bot_sim::{c3net6, ecm6, equipment_switches::{C3, TAG_STEP}, mech::WeaponType};
        let rows = ["WIRE6\t2", "X6\t7\t2", "X6\t8\t2",
            "C3\t7\t1\t90017\t1\t1\t3:0\t0\t0\t0\t0",
            "C3V1\t90017\t0\t1\t-1\t0\t4\t6\t0\t0\t0\t0\t23:2:0\t22:5:0"];
        let make = || {
            let mut s = snap("FIRE",pair(|_|{}),&[],&rows);
            s.b = Board::new_flat(24,24);
            s.b.switches = EquipmentSwitches::of(C3 | TAG_STEP);
            s.units[0].crits[3][0] = CritSlot::C3Slave;
            s.units[0].pos = Coord::new(4,20);
            s.units[1].pos = Coord::new(4,4);
            s
        };
        let price = |s: &Snap| {
            let flags = ecm6::pair(&s.b,&s.units,&s.units[0],&s.units[1]);
            c3net6::range(WeaponType::PPC,16,false,false,flags).unwrap()
        };
        let mut s = make();
        wire6_read(&mut s).unwrap();
        assert_eq!(price(&s),0);
        for m in &mut s.units { m.team ^= 1; }
        assert_eq!(price(&s),0);
        s.b.get_mut(Coord::new(4,5)).elevation = 5;
        assert_eq!(price(&s),4);
        for (col,value) in [(10,"1"),(11,"1"),(12,"23:2:4"),(13,"22:5:2"),(13,"22:5:1"),(13,"22:5:8")] {
            let mut disabled = make();
            disabled.six[4][col] = value.into();
            wire6_read(&mut disabled).unwrap();
            assert_eq!(price(&disabled),4);
        }
        for (col,value) in [(1,"7"),(2,"1"),(3,"0"),(4,"7"),(5,"5"),(12,"22:2:0"),(13,"22:1:0"),(13,"22:5:16")] {
            let mut bad = make();
            bad.six[4][col] = value.into();
            assert!(wire6_read(&mut bad).is_err(),"{col} {value}");
        }
        let mut off = make();
        off.b.switches = EquipmentSwitches::NONE;
        assert!(wire6_read(&mut off).is_err());
    }

    // check_mixed.ps1 writes the host's public wire and WeaponAttackAction rolls.
    #[test]
    fn c3_drawn_host_attacks() {
        use bot_sim::{c3net6, combat, equipment_switches::{C3,TAG_STEP}, mech::*, unit::{EntityId,Pose}};
        let Some(path) = std::env::var_os("C3_HOST_DRAWS") else { return };
        let file = std::fs::read_to_string(path).unwrap();
        let mut counts = [0;9];
        let mut shots = 0;
        let mut failed = 0;
        for case in file.split("CASE\t").skip(1) {
            let mut lines = case.lines();
            let header = fields(lines.next().unwrap());
            let event = header[1].parse::<usize>().unwrap();
            counts[event] += 1;
            let mut s = snap("FIRE",vec![],&[],&["WIRE6\t2"]);
            s.b = Board::new_flat(32,34);
            s.b.switches = EquipmentSwitches::of(C3 | TAG_STEP);
            if header[2] == "1" {
                for y in 5..=12 { s.b.get_mut(Coord::new(15,y)).elevation = 3; }
            }
            let mut attacks = vec![];
            for line in lines {
                let f: Vec<_> = line.split('\t').collect();
                match f[0] {
                    "MEK" => {
                        let id = number::<u8>(f[1]).unwrap();
                        let mut m = Mech::new_empty(id,number(f[2]).unwrap(),0,"C3",50,1000,false,EngineType::Standard,
                            false,5,0,10,[20;11],[true;2],[true;2]);
                        m.pos = Coord::new(number(f[3]).unwrap(),number(f[4]).unwrap());
                        m.shutdown = flag(f[5]).unwrap();
                        m.facing = 0;
                        m.gunnery = 4;
                        if id == 21 { m.add_weapon(WeaponType::PPC,LOC_RA,false).unwrap(); }
                        m.crits[LOC_RT][..6].fill(CritSlot::C3);
                        m.crit_counts[LOC_RT] = 6;
                        s.ids.push(id.into());
                        s.units.push(m);
                        s.six.push(fields(&format!("X6\t{id}\t2")));
                    }
                    "SHOT" => attacks.push(f),
                    _ => assert!(wire6_take(&f,&mut vec![],&mut s.six).unwrap()),
                }
            }
            wire6_read(&mut s).unwrap_or_else(|e| panic!("{case}: {e}"));
            let target = actor_index(&s.ids,"90").unwrap();
            assert_eq!(attacks.len(),2);
            for shot in attacks {
                let expected = number::<i32>(shot[3]).unwrap();
                let actual = if shot[1] == "21" {
                    let a = actor_index(&s.ids,"21").unwrap();
                    combat::weapon_to_hit_full(&s.b,&s.units,a,target,0,0,false).unwrap().0
                } else {
                    let from = Pose { hex: Some(Coord::new(16,number(shot[2]).unwrap())), ..Pose::default() };
                    let to = c3net6::mixed::mek_pose(&s.b,&s.units[target]);
                    let pair = c3net6::mixed::pair(&s.b,&s.units,None,EntityId(812),from,to);
                    4 + c3net6::range(WeaponType::PPC,from.hex.unwrap().distance(to.hex.unwrap()),false,false,pair).unwrap()
                };
                shots += 1;
                if actual != expected {
                    failed += 1;
                    if failed <= 6 { eprintln!("case {case} shooter {} host {expected} native {actual}",shot[1]); }
                }
            }
        }
        assert_eq!(counts,[36;9]);
        assert_eq!(shots,648);
        eprintln!("288 mixed networks plus 36 recoveries, {shots} rolls, {failed} differences");
        assert_eq!(failed,0);
    }

    #[test]
    fn c3_wire_ids_switches_and_tag_mount_round_trip() {
        use bot_sim::equipment_switches::{C3, TAG_STEP};
        let rows = ["WIRE6\t2", "X6\t7\t2", "X6\t8\t2",
            "C3\t7\t42\t-\t0\t2\t2:3\t0\t1\t0\t0", "C3\t8\t42\t7\t0\t1\t3:0\t1\t0\t0\t0"];
        let make = || {
            let mut s = snap("TAG", pair(|_| {}), &[], &rows);
            s.units[0].crits[2][3..8].fill(CritSlot::C3);
            s.units[1].crits[3][0] = CritSlot::C3Slave;
            s.units[1].team = 0;
            s.units[1].id = 1;
            s.b.switches = EquipmentSwitches::of(C3 | TAG_STEP);
            s
        };
        let mut s = make();
        let mut six = vec![];
        assert!(wire6_take(&rows[3].split('\t').collect::<Vec<_>>(), &mut vec![], &mut six).unwrap());
        assert_eq!(six[0], s.six[3]);
        wire6_read(&mut s).unwrap();
        bot_sim::c3net6::validate(&s.units).unwrap();
        let m = &s.units[0];
        let w = weapon_at(m, "2:3").unwrap();
        assert_eq!(wire6_place(m, w as u8).as_deref(), Some("2.3"));
        assert!(m.weapons[w].wtype.is_tag() && m.x6().c3_cut);
        assert_eq!((s.units[1].x6().c3_net, s.units[1].x6().c3_parent, s.units[1].x6().c3_off), (42, 1, true));
        let mut mixed = make();
        mixed.six[3][5] = "3".into();
        assert!(wire6_read(&mut mixed).is_err(), "C3i cannot control a slave");
        let mut disabled = make();
        disabled.b.switches = EquipmentSwitches::NONE;
        assert!(wire6_read(&mut disabled).is_err());
        for (column, value) in [(3, "8"), (3, "9"), (4, "6"), (6, "3:12"), (7, "2")] {
            let mut bad = make();
            bad.six[4][column] = value.into();
            assert!(wire6_read(&mut bad).is_err());
        }
    }

    #[test]
    fn two_launchers_keep_their_declared_munitions_in_either_row_order() {
        use bot_sim::mech::{AmmoBin, Munition, WeaponType};
        // Current Thunder deliveries are kind 5. Before Apollo orders, captures used 3.
        for (reverse, delivery) in [(false, "3"), (true, "3"), (false, "5"), (true, "5")] {
            let mut units = pair(|_| {});
            let m = &mut units[0];
            m.num_ammo = 2;
            m.is_clan = false;
            m.crit_counts[LOC_LA] = 4;
            for k in 0..2 {
                m.weapons[k].wtype = WeaponType::LRM15;
                m.crits[LOC_LA][2+k] = CritSlot::Ammo(k as u8);
                let kind = if (k == 0) == reverse { Munition::Thunder } else { Munition::Standard };
                m.ammo[k] = AmmoBin { loc: LOC_LA as u8, wtype: WeaponType::LRM15, shots: 8, destroyed: false, munition: kind };
            }
            let laid = format!("XHEX\t7\t5:0\t{delivery}");
            let mut rows = ["LOAD\t7\t4:0:128,5:0:137", "XHEX\t7\t4:0\t4", &laid];
            if reverse { rows.reverse(); }
            let mut s = snap("FIRE", units, &[], &rows);
            s.b.switches = EquipmentSwitches::of(bot_sim::equipment_switches::MINES);
            let mut hex = [0, 1].map(|w_idx| bot_sim::fire_smoke::HexAttack {
                attacker: 0, w_idx, hex: Coord::new(2, 2), secondary: false, twist: 0, x6: Default::default()
            });
            wire6_declared(&s, &mut [], &mut hex).unwrap();
            assert!(hex[0].x6.clear_mines && !hex[1].x6.clear_mines);
            assert!(!hex[1].x6.saturation);
            assert_eq!(bot_sim::mines6::kind(&s.units[0], &hex[0]), Munition::Standard);
            assert_eq!(bot_sim::mines6::kind(&s.units[0], &hex[1]), Munition::Thunder);
        }
    }

    #[test]
    fn visible_fields_round_trip_without_merging() {
        let rows = ["WIRE6\t2", "MINE\t1\t51\t2\t3\t17\t0\t8\t3\t0", "MINE\t1\t52\t2\t3\t22\t1\t9\t1\t1"];
        let mut s = snap("MOVE", pair(|_| {}), &[], &rows);
        assert!(wire6_read(&mut s).is_err());
        s.b.switches = EquipmentSwitches::of(bot_sim::equipment_switches::MINES);
        wire6_read(&mut s).unwrap();
        assert_eq!(s.b.mines.visible(0).iter().map(|f| f.row()).collect::<Vec<_>>(), rows[1..]);
        for bad in ["MINE", "MINE\t8\t1\t1\t8\t2", "MINE\t2\t1\t1\t9\t3"] {
            assert!(wire6_read(&mut snap("MOVE", pair(|_| {}), &[], &[rows[0], bad])).is_err());
        }
    }

    #[test]
    fn the_rows_of_a_request_reach_the_units() {
        let mut s = snap("FIRE", pair(|x| x.rhs = 1), &[], &["WIRE6\t2", "X6\t7\t2\trhs=1\trhs_uses=2", "X6\t8\t2", "WARM\t7\t9", "PAVED\t1\t1\t63"]);
        wire6_read(&mut s).unwrap();
        assert_eq!((s.units[0].x6().rhs_uses, s.units[0].weapon_heat_this_turn, s.units[1].x6_empty()), (2, 9, true));
        assert_eq!(s.six.len(), 5);
        // A unit with a record and no row; rows without their version; a row twice; another version of the row.
        for six in [&["WIRE6\t2", "X6\t8\t2"][..], &["X6\t7\t2\trhs=1"], &["WIRE6\t2", "X6\t7\t2\trhs=1", "X6\t7\t2\trhs=1"], &["WIRE6\t2", "X6\t7\t1\trhs=1"]] {
            assert!(wire6_read(&mut snap("FIRE", pair(|x| x.rhs = 1), &[], six)).is_err(), "{six:?}");
        }
    }

    /// The other half of the guarantee: a request without v6 rows leaves every unit as main's reader made it.
    #[test]
    fn a_request_without_v6_rows_changes_nothing() {
        let mut s = snap("FIRE", pair(|_| {}), &[], &[]);
        let before = s.units.clone();
        wire6_read(&mut s).unwrap();
        assert!(s.units == before && s.six.is_empty());
        let mut shots = vec![WeaponDeclaration::hold(0)];
        wire6_declared(&s, &mut shots, &mut []).unwrap();
        assert!(shots[0] == WeaponDeclaration::hold(0) && shots[0].x6_empty());
        assert_eq!(wire6_struck(&s, 0, &s.units[0]), Ok(PhysicalX6::NONE));
    }

    #[test]
    fn the_rows_beside_a_declaration_reach_its_record() {
        let s = snap("FIRE", pair(|x| x.gyro_kind = 1), &[], &["WIRE6\t2", "DECL6\t7\tk=4:0:5\tl=5:0:2\te=5:0\tq=3", "PDECL\t0\t1\t0"]);
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 1);
        let mut shots = vec![d];
        let mut hex = vec![bot_sim::fire_smoke::HexAttack { attacker: 0, w_idx: 1, hex: Coord::new(2, 2), secondary: false, twist: 0, x6: Default::default() }];
        wire6_declared(&s, &mut shots, &mut hex).unwrap();
        let x = *shots[0].x6();
        // Weapon 1 fired at the hex: its level is that shot's, and the volley keeps only what weapon 0 fired.
        assert_eq!((x.shots[0], x.level[1], x.charge_mask, x.charge_named, x.turret), (5, 0, 2, true, 3));
        assert_eq!((hex[0].x6().shots, hex[0].x6().level), (0, 2));
        assert_eq!(wire6_struck(&s, 0, &s.units[0]), Ok(PhysicalX6 { active: true, ..PhysicalX6::NONE }));
        for bad in ["DECL6\t7\tk=4:0:7", "DECL6\t7\tl=4:0:4", "DECL6\t7\tq=6", "DECL6\t7\tz=4:0", "DECL6\t9\tq=1", "XHEX\t7\t4:0\t1"] {
            assert!(wire6_declared(&snap("FIRE", pair(|_| {}), &[], &["WIRE6\t2", bad]), &mut [d], &mut []).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_bin_of_another_load_than_the_files_is_refused() {
        let mut m = unit(|_| {});
        m.crits[LOC_LA][2] = CritSlot::Ammo(0);
        m.num_ammo = m.num_ammo.max(1);
        m.ammo[0].wtype = bot_sim::mech::WeaponType::LRM15;
        assert!(wire6_bins(&m, "4:2:137").is_err());
        m.ammo[0].munition = bot_sim::mech::Munition::Thunder;
        wire6_bins(&m, "4:2:137").unwrap();
        m.ammo[0].munition = bot_sim::mech::Munition::ArtemisIv;
        // 128 + 20: Java's number of Artemis-capable missiles, not the simulator's.
        assert!(wire6_bins(&mut m, "4:2:148").is_ok());
        assert!(wire6_bins(&mut m, "4:2:135").is_err() && wire6_bins(&mut m, "4:2:244").is_err() && wire6_bins(&mut m, "4:0:148").is_err());
        m.ammo[0].munition = bot_sim::mech::Munition::Standard;
        assert_eq!(wire6_bins(&m, "4:2:150").is_ok(), !bot_sim::unit_file::admitted(Item::Narc));
        assert!(wire6_bins(&m, "4:2:148").is_err());
    }

    #[test]
    fn a_move_names_its_unjam_and_a_quad_its_shifts() {
        let mut mv = MoveCandidate { dest: Coord::new(1, 1), facing: 0, mode: MoveMode::Walk, hexes_moved: 0, mp_spent: 0, heat: 1,
            attempt_stand: false, end_prone: false, entered_water: false, run_path: Default::default(), boost: 0, x6: Default::default() };
        let s = snap("MOVE", pair(|_| {}), &[], &[]);
        assert_eq!(wire6_move(&s, 0, &mv), Ok(String::new()));
        let mut quad = unit(|x| x.entity_kind = QUAD);
        quad.pos = Coord::new(4, 4);
        assert_eq!(wire6_path(&quad, &mv), None);
        let mut moves = Vec::new();
        bot_sim::movement::with_scratch(|scratch| bot_sim::movement::enumerate_moves(
            &Board::new_flat(9, 9), &[quad], 0, scratch, &mut moves));
        for (side, code) in [(5, "Q"), (1, "W"), (4, "Z"), (2, "X")] {
            let dest = quad.pos.neighbor((quad.facing + side) % 6);
            let shift = moves.iter().find(|c| c.mode == MoveMode::Walk && c.mp_spent == 2
                && c.dest == dest && c.facing == quad.facing).unwrap();
            assert_eq!(wire6_path(&quad, shift).as_deref(), Some(code));
        }
        mv.x6_mut().unjam = true;
        mv.x6_mut().charge_weapon = 2;
        assert_eq!(wire6_move(&s, 0, &mv), Ok("\tV6 u=1;w=2".into()));
    }

    /// STEP in, the answer out, as text. A coolant pod is always ordered or not ordered at the Heat step; a roster of
    /// released designs is asked nothing; a step that cannot be read changes nothing.
    #[test]
    fn a_step_request_gets_a_legal_answer() {
        let step = |make: fn(&mut MechX6), row: &str| wire6_step(&snap("STEP", pair(make), &[], &["WIRE6\t2", row]));
        let heat = step(|x| x.cool_pods = 1, "STEP\tHeat");
        assert!(heat.starts_with("STEP\t7:o=") && heat.matches('\t').count() == 1, "{heat}");
        assert_eq!(step(|x| (x.cool_pods, x.heat_order) = (1, 1), "STEP\tMovement"), "STEP\t7:o=0");
        assert_eq!(step(|_| {}, "STEP\tHeat"), "STEP");
        assert_eq!(step(|x| x.cool_pods = 1, "STEP\tNoon"), "STEP");
        assert_eq!(wire6_step(&snap("STEP", pair(|x| x.cool_pods = 1), &[], &["WIRE6\t2"])), "STEP");
    }

    /// TAG in, the answer out, as text: without a TAG in the pool the unit passes; a row that cannot be read is a pass too;
    /// with the step off the request is refused, and MegaMek's own bot fires.
    #[test]
    fn a_tag_request_gets_a_legal_answer() {
        let ask = |on: bool, meta: &[&str], six: &[&str]| {
            let mut s = snap("TAG", pair(|_| {}), meta, six);
            s.b.switches = EquipmentSwitches::of(if on { bot_sim::equipment_switches::TAG_STEP } else { 0 });
            wire6_tag(&s)
        };
        assert_eq!(ask(true, &["POOL\t7"], &["WIRE6\t2"]), Ok("PASS\t7".to_string()));
        assert_eq!(ask(true, &["POOL\t7"], &["WIRE6\t2", "TAGD\t8\t0\t0\t9:9\t7"]), Ok("PASS\t7".to_string()));
        assert_eq!(ask(true, &[], &["WIRE6\t2"]), Ok("PASS\t7".to_string()));
        assert!(ask(false, &["POOL\t7"], &["WIRE6\t2"]).is_err());
    }

    /// An Arrow IV launcher in the game switches the TAG step on, and nothing else does.
    #[test]
    fn only_an_arrow_game_has_the_tag_step() {
        for gun in [None, Some(bot_sim::mech::WeaponType::ClanArrowIV), Some(bot_sim::mech::WeaponType::LongTomCannon)] {
            let mut ms = pair(|_| {});
            if let Some(gun) = gun { ms[1].weapons[0].wtype = gun; }
            let mut s = snap("MOVE", ms, &[], &["WIRE6\t2", "X6\t7\t2", "X6\t8\t2"]);
            wire6_read(&mut s).unwrap();
            assert_eq!(s.b.switches.on(bot_sim::equipment_switches::TAG_STEP), gun == Some(bot_sim::mech::WeaponType::ClanArrowIV));
        }
    }

    #[test]
    fn four_targets_round_trip_through_the_public_record() {
        let mut ms = vec![unit(|_|{}); 5];
        ms[1].team = 1;
        ms[1].num_weapons = 4;
        ms[1].crit_counts[LOC_LT] = 4;
        for w in 0..4 { ms[1].crits[LOC_LT][w] = CritSlot::Weapon(w as u8); }
        let s = snap("FIRE",ms,&["PHASE\t9\t1\t0\t1","USED\t0\t1","POOL\t7",
            "DECL\t8\t0\t7\t2:0\tT1:9,10,11\t2:1;2:2;2:3\t-\t-\t-1"],&[]);
        let h = capture(&s).unwrap();
        let d = &h.shots[0];
        assert!(d.valid_groups(5));
        assert_eq!(d.groups(&s.units).iter().map(|g| (g.0,g.1)).collect::<Vec<_>>(),
                   vec![(0,1),(2,2),(3,4),(4,8)]);
        let reply = fire_line(&s, &s.units[1], 1, d, &[Some(1),Some(2),Some(3),Some(4)], &[]).unwrap();
        assert_eq!(reply,"FIRE\t8\t0\t7\t1\t9\t2\t10\t3\t11\t4");
    }

    #[test]
    fn four_targets_round_trip_through_the_private_record() {
        use crate::private_action::{decode, encode, Context, Extras};
        let c = Context { identity: [1; 32], round: 1, ordinal: 0, side: 0 };
        let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, secondary_target_idx: Some(2),
            secondary_weapon_mask: 14, ..WeaponDeclaration::hold(0) };
        d.set_extra(2, 2, 3);
        d.set_extra(3, 3, 4);
        let data = encode(c, &d, &Extras::default()).unwrap();
        assert_eq!(decode(c, &data), Ok((d, Extras::default())));
        assert!(decode(c, &data[..data.len()-1]).is_err());
    }

    #[test]
    fn tornado_mp_before_run_and_outside_the_piloting_penalty() {
        let mut s = snap("MOVE", pair(|_| {}), &[], &["WIRE6\t2", "X6\t7\t2\twind_mp=2"]);
        read_items(&mut s).unwrap();
        wire6_read(&mut s).unwrap();
        let m = &mut s.units[0];
        m.base_walk = 2;
        assert_eq!((m.effective_walk_mp(), m.effective_run_mp()), (0, 0));
        m.base_walk = 5;
        assert_eq!((m.effective_walk_mp(), m.effective_run_mp()), (3, 5));
        assert_eq!(s.units[1].weather.wind_mp, 0);
    }

    /// Core p.121: the unit that the bots plan with has no wind inside a building, and has it on the roof.
    #[test]
    fn wind_stops_at_the_wall_of_the_request() {
        for (stand, wind) in [(bot_sim::bld6::INSIDE, 0), (bot_sim::bld6::ROOF, 1)] {
            let mut s = snap("MOVE", pair(|_| {}), &["WEATHER\t0\t0\t0\t0\t1\t0\t0\tC1\t1\t0"], &["WIRE6\t2", "X6\t7\t2\twind_psr=1", "X6\t8\t2\twind_psr=1"]);
            if !s.b.switches.on(bot_sim::equipment_switches::STRUCTURES) { return; }
            s.units[0].x6_mut().stand = stand;
            read_items(&mut s).unwrap();
            wire6_read(&mut s).unwrap();
            assert_eq!((s.units[0].weather_psr(), s.units[0].in_wind(), s.units[1].weather_psr()), (wind, wind == 1, 1));
        }
    }

    #[test]
    fn weather_suffix_keeps_the_hosts_numbers() {
        for (row,wind,extreme) in [
            ("WEATHER\t0\t0\t0\t0\t1\t0\t1\tC1\t1\t0",true,0),
            ("WEATHER\t0\t0\t0\t0\t0\t4\t1\tC1\t0\t-2",false,-2),
            ("WEATHER\t0\t0\t0\t0\t0\t-6\t0\tC1\t0\t3",false,3),
        ] {
            let mut s = snap("MOVE",pair(|_|{}),&[row],&[]);
            read_items(&mut s).unwrap();
            for m in s.units {
                assert_eq!((m.weather.core_wind,m.weather.extreme,m.weather.cooling),(wind,extreme,-2*extreme));
                assert_eq!(m.weather.shots,[0;4]);
            }
        }
    }

    /// The private record of a declaration: main's bytes for a record of release 0.1.3, and a tail that brings the rates, the
    /// turret and the hex shot's bin and level back.
    #[test]
    fn mek_b_record_offsets_and_wide_masks() {
        use crate::private_action::{decode, encode, Context, Extras};
        let c = Context { identity: [1; 32], round: 1, ordinal: 0, side: 0 };
        let mut d = WeaponDeclaration::hold(0);
        d.target_idx = 1;
        d.weapon_mask = 1;
        let mut old = b"BOT-FA01".to_vec();
        old.extend([1; 32]);
        old.extend(1u32.to_le_bytes());
        old.extend([0; 5]);
        old.extend([0, 1, 0, 255]);
        old.extend(1u32.to_le_bytes());
        old.extend([0; 8]);
        old.extend([bot_sim::combat::AIM_NONE; 20]);
        old.extend([bot_sim::combat::BIN_AUTO; 20]);
        old.extend([0; 3]);
        assert_eq!(decode(c, &old), Ok((d, Extras::default())));
        if !bot_sim::mek_b_records::wide() {
            assert_eq!(encode(c, &d, &Extras::default()).unwrap(), old);
            return;
        }
        d.weapon_mask |= 1 << 27;
        d.single_mask |= 1 << 27;
        d.bin[27] = 15;
        bot_sim::spotter_plan::set_named(&mut d, Some(5));
        d.x6_mut().level[27] = 2;
        let bytes = encode(c, &d, &Extras::default()).unwrap();
        assert!(bytes.starts_with(b"BOT-FA02"));
        assert_eq!(decode(c, &bytes), Ok((d, Extras::default())));
        assert!(decode(c, &bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn a_private_record_carries_the_records() {
        use crate::private_action::{decode, encode, Context, Extras};
        let c = Context { identity: [1; 32], round: 1, ordinal: 0, side: 0 };
        let mut d = WeaponDeclaration::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 1);
        let plain = encode(c, &d, &Extras::default()).unwrap();
        assert_eq!(decode(c, &plain), Ok((d, Extras::default())));
        let mut x = d;
        {
            let mut r = x.x6_mut();
            r.shots[0] = 5;
            r.turret = 2;
        }
        let shot = bot_sim::fire_smoke::HexAttack { attacker: 0, w_idx: 1, hex: Coord::new(2, 2), secondary: false, twist: x.posture(),
            x6: HexAttackX6 { bin: 1, shots: 0, level: 2, ..Default::default() } };
        let e = Extras { hex: vec![shot], tree: false, standalone: None };
        let bytes = encode(c, &x, &e).unwrap();
        assert_eq!(bytes.len(), plain.len() + 8 + 2 + 2 * bot_sim::mek_b_records::weapons() + 6 + 3);
        assert_eq!(decode(c, &bytes), Ok((x, e.clone())));
        let mut spotted = e.clone();
        spotted.hex[0].x6_mut().spotter = 3;
        let roundtrip = encode(c, &x, &spotted).unwrap();
        assert_eq!(decode(c, &roundtrip), Ok((x, spotted)));
        assert!(decode(c, &bytes[..bytes.len() - 1]).is_err());
        // A shot at a structure: one byte more for each shot, behind the bytes of a shot at the hex, which have none.
        for kind in [bot_sim::bldfire6::AT_BUILDING, bot_sim::bldfire6::AT_BRIDGE] {
            let mut at = e.clone();
            at.hex[0].x6_mut().kind = kind;
            let long = encode(c, &x, &at).unwrap();
            assert_eq!((&long[..bytes.len()], &long[bytes.len()..]), (&bytes[..], &[kind][..]));
            assert_eq!(decode(c, &long), Ok((x, at)));
        }
        assert!(decode(c, &[&bytes[..], &[3]].concat()).is_err(), "no such kind");
    }

    // ---- structures ----

    fn board(switches: u32, buildings: &[(i16, i16, u8)]) -> Board {
        let mut b = Board::new_flat(8, 8);
        b.switches = EquipmentSwitches::of(switches);
        for &(x, y, class) in buildings {
            b.get_mut(Coord::new(x, y)).building_class = class;
        }
        b
    }

    fn rows(text: &[&str]) -> Vec<Vec<String>> {
        text.iter().map(|r| fields(r)).collect()
    }

    const HOUSE: &str = "BLD\t1\t1 0 3 0 1 0 0 0 0";
    const BRIDGES: [&str; 3] = ["BLD\t1\t4 4 3 2 0 2 0 0 0 9", "BLD\t1\t4 5 3 2 0 2 0 0 0", "SPAN\t1\t0\t4,4;4,5;4,6\t4,6"];

    /// Decision 5 of WAVE2.md: structures are read under STRUCTURES alone; otherwise the request is refused.
    #[test]
    fn structures_are_read_under_their_switch_or_refused() {
        use bot_sim::equipment_switches::STRUCTURES;
        let all = [&[HOUSE][..], &BRIDGES[..]].concat();
        for &row in &all {
            let e = wire6_lay(&rows(&[row]), &mut board(0, &[(1, 0, 2)])).unwrap_err();
            assert!(e.contains("not played"), "{row}: {e}");
        }
        let mut b = board(STRUCTURES, &[(1, 0, 2)]);
        wire6_lay(&rows(&all), &mut b).unwrap();
        assert_eq!(bot_sim::bldwire6::rows(&b), all, "the rows come back");
        assert!(b.has_bld());
        // Without rows a board stays release 0.1.3's, with the switch too, and so does the building of its HEX row.
        for six in [vec![], vec!["WIRE6\t2"]] {
            let mut b = board(STRUCTURES, &[(1, 0, 2)]);
            wire6_lay(&rows(&six), &mut b).unwrap();
            assert!(!b.has_records() && b.get(Coord::new(1, 0)).building_class == 2);
        }
    }

    /// Both the live reader and the file reader require the structure switch.
    #[test]
    fn the_live_bot_requires_the_structure_switch() {
        use bot_sim::equipment_switches::STRUCTURES;
        for switches in [0, STRUCTURES] {
            for set in [vec!["WIRE6\t2", HOUSE], vec!["WIRE6\t2", HOUSE, BRIDGES[0], BRIDGES[1], BRIDGES[2]]] {
                assert_eq!(wire6_board(&rows(&set), &mut board(switches, &[(1, 0, 2)])).is_ok(), switches == STRUCTURES);
            }
            assert_eq!(wire6_board(&rows(&BRIDGES), &mut board(switches, &[])).is_ok(), switches != 0);
            let mut b = board(switches, &[]);
            assert!(wire6_board(&rows(&["WIRE6\t2"]), &mut b).is_ok() && !b.has_records());
        }
    }

    #[test]
    fn last_collapse_keeps_the_paid_movement_window_only() {
        use bot_sim::equipment_switches::STRUCTURES;
        let mut s = built("MOVE", (1, 2), "", &[]);
        let at = s.units[0].pos;
        let six = rows(&["WIRE6\t2"]);
        let b = board(STRUCTURES, &[]);
        assert!(!wire6_continuation(&b, &six, at, 0, "MOVE"));
        assert!(!wire6_continuation(&b, &[], at, 2, "MOVE"));
        assert!(!wire6_continuation(&b, &six, at, 2, "FIRE"));
        assert!(!wire6_continuation(&board(STRUCTURES, &[(1, 0, 2)]), &six, at, 2, "MOVE"),
            "a surviving HEX building without its BLD is not a last collapse");
        assert!(!wire6_continuation(&board(0, &[]), &six, at, 2, "MOVE"));
        assert!(!b.has_records());
        // Core p.133: the last building fell. No BLD row or invented obstacle.
        let row = fields("WINDOW\t7\t1\t1\t2\t0\t0");
        read_window(&b, &six, "MOVE", 7, &mut s.units[0], &row).unwrap();
        assert!(bot_sim::bldwire6::rows(&b).is_empty());
        assert!(!b.has_bld());
        let m = s.units[0];
        assert_eq!((m.mwin.unwrap().paid, m.move_mode, m.hexes_moved, m.movement_heat), (2, MoveMode::Walk, 1, 1));
        assert!(read_window(&b, &six, "MOVE", 8, &mut m.clone(), &row).is_err());
        let plain = board(0, &[]);
        assert!(read_window(&plain, &[], "MOVE", 7, &mut m.clone(), &row).is_err());
        let mut down = m;
        down.prone = true;
        read_window(&plain, &[], "MOVE", 7, &mut down, &row).unwrap();
        assert!(!plain.has_bld(), "p.51: an ordinary fall needs no table");
        let mut menu = vec![];
        bot_sim::movement::with_scratch(|x| bot_sim::movement::enumerate_moves(&b, &s.units, 0, x, &mut menu));
        assert!(menu.iter().any(|mv| mv.mp_spent == 2 && routes(&b, &s.units, 0, mv) == ["H"]));
        assert!(menu.iter().any(|mv| mv.mp_spent == 3 && routes(&b, &s.units, 0, mv) == ["F"]));
    }

    #[test]
    fn a_level_two_bridge_has_two_routes_for_a_standing_mek() {
        use bot_sim::bld6::{DECK, UNDER};
        // p.53: LOS 2 fits below a Level 2 deck. The deck costs 1+2 MP,
        // the ground underneath 1. The same F must select different levels.
        let mut s = built("MOVE", (4, 6), "", &[]);
        wire6_read(&mut s).unwrap();
        let mut menu = vec![];
        bot_sim::movement::with_scratch(|x| bot_sim::movement::enumerate_moves(&s.b, &s.units, 0, x, &mut menu));
        for (stand, mp, field) in [(UNDER, 1, "g=4"), (DECK, 3, "g=3")] {
            let mv = menu.iter().find(|mv| mv.dest == Coord::new(4, 5) && mv.mode == MoveMode::Walk
                && mv.x6().stand == stand && mv.facing == 0 && mv.mp_spent == mp && !mv.end_prone).unwrap();
            assert_eq!(routes(&s.b, &s.units, 0, mv), ["F"]);
            let mut parts = vec![];
            wire6_surfaces(&s, 0, mv, &mut parts).unwrap();
            assert_eq!(parts, [field]);
            let mut wrong = *mv;
            wrong.x6_mut().stand = if stand == UNDER { DECK } else { UNDER };
            assert!(routes(&s.b, &s.units, 0, &wrong).is_empty());
        }
    }

    #[test]
    fn a_roof_walk_never_turns_into_ground_entry() {
        use bot_sim::bld6::{ROOF, INSIDE};
        let mut s = built("MOVE", (1, 1), "\tstand=2", &[]);
        let here = Coord::new(1, 1);
        *s.b.bld_mut(here) = s.b.bld(Coord::new(1, 0));
        s.b.get_mut(here).building_class = 2;
        wire6_read(&mut s).unwrap();
        let mut menu = vec![];
        bot_sim::movement::with_scratch(|x| bot_sim::movement::enumerate_moves(&s.b, &s.units, 0, x, &mut menu));
        let mut mv = *menu.iter().find(|mv| mv.dest == Coord::new(1, 0) && mv.mode == MoveMode::Walk
            && mv.mp_spent == 1 && !mv.end_prone).expect("p.134: 1 MP along the roof");
        assert_eq!(mv.x6().stand, ROOF);
        assert_eq!(routes(&s.b, &s.units, 0, &mv), ["F"]);
        let mut parts = vec![];
        wire6_surfaces(&s, 0, &mv, &mut parts).unwrap();
        assert_eq!(parts, ["g=2"]);
        mv.x6_mut().stand = INSIDE;
        assert!(routes(&s.b, &s.units, 0, &mv).is_empty());
    }

    #[test]
    fn a_jump_uses_roofs_and_cannot_leave_through_a_structure() {
        use bot_sim::bld6::*;
        let mut s = built("MOVE", (4, 6), "", &[]);
        fn wire6_jump_level(b: &Board, m: &Mech, mv: &MoveCandidate, at: Coord) -> Option<i32> {
            let flat = if mv.x6().stand == UNDER {
                bot_sim::bldmove6::jump_board_under(b, m, mv.dest)?
            } else {
                bot_sim::bldmove6::jump_board(b, m)?
            };
            Some(i32::from(flat.get(at).floor_elevation()))
        }
        let m = &mut s.units[0];
        let deck = Coord::new(4, 5);
        let mut mv = MoveCandidate { mode: MoveMode::Jump, dest: deck, facing: 0, hexes_moved: 1, mp_spent: 1,
            attempt_stand: false, end_prone: false, entered_water: false, heat: 3, boost: 0,
            run_path: Default::default(), x6: Default::default() };
        mv.x6_mut().stand = DECK;
        assert_eq!(wire6_jump_level(&s.b, m, &mv, deck), Some(2));
        mv.x6_mut().stand = UNDER;
        assert_eq!(wire6_jump_level(&s.b, m, &mv, deck), Some(0));
        let house = Coord::new(1, 0);
        assert_eq!(wire6_jump_level(&s.b, m, &mv, house), Some(1));
        s.b.bld_mut(house).class = CIVILIAN;
        assert_eq!(wire6_jump_level(&s.b, m, &mv, house), Some(0));
        // p.132: no structure, including a bridge, as the first hex from inside.
        stand_on(m, INSIDE);
        assert_eq!(wire6_jump_level(&s.b, m, &mv, deck), None);
        assert!(jump_routes(&s.b, &s.units, 0, &mv, 3).is_empty());
    }

    #[test]
    fn half_a_structure_is_refused() {
        use bot_sim::equipment_switches::STRUCTURES;
        let read = |text: &[&str], hex: &[(i16, i16, u8)]| wire6_lay(&rows(text), &mut board(STRUCTURES, hex));
        assert!(read(&[HOUSE], &[(1, 0, 2), (3, 0, 2)]).is_err(), "a building of the HEX row without BLD");
        assert!(read(&[HOUSE], &[]).is_err(), "BLD without a building");
        assert!(read(&[HOUSE, HOUSE], &[(1, 0, 2)]).is_err(), "twice");
        assert!(read(&BRIDGES[..2], &[]).is_err(), "a bridge without its span");
        assert!(read(&[BRIDGES[0], BRIDGES[2]], &[]).is_err(), "a hex of the span without a bridge");
        for bad in ["BLD\t1\t9 0 3 0 1 0 0 0 0", "BLD\t1\t1 0 7 0 1 0 0 0 0", "BLD\t1\t1 0 3 0 99 0 0 0 0", "BLD\t1\t1 0 3 0 1 0 0 0 0 9", "BLD\t2\t1 0 3 0 1 0 0 0 0", "BLD"] {
            assert!(read(&[bad], &[(1, 0, 2)]).is_err(), "{bad}");
        }
        for bad in ["SPAN\t1\t1\t4,4\t", "SPAN\t1\t0\t\t", "SPAN\t1\t0\t4,4\t4,5", "SPAN\t1\t0\t9,9\t9,9"] {
            assert!(read(&[bad], &[]).is_err(), "{bad}");
        }
        assert!(read(&["BLD\t1\t4 4 3 2 0 0 0 0 0", "SPAN\t1\t0\t4,4\t"], &[]).is_err(), "a bridge on the ground");
    }

    #[test]
    fn paved_roads_and_jungle_have_their_switches() {
        use bot_sim::equipment_switches::{AVALANCHE, ROADS};
        let text = rows(&["WIRE6\t2", "PAVED\t1\t1\t9", "JUNGLE\t3\t3"]);
        let read = |switches: u32| {
            let mut b = board(switches, &[]);
            b.get_mut(Coord::new(1, 1)).road = true;
            b.get_mut(Coord::new(2, 2)).road = true;
            wire6_lay(&text, &mut b).unwrap();
            b
        };
        assert!(!read(0).has_records(), "as release 0.1.3");
        let b = read(ROADS);
        assert_eq!([(1, 1), (2, 2), (5, 5)].map(|(x, y)| b.site(Coord::new(x, y)).exits), [9, 0, 0], "a dirt road has no row");
        assert!(!b.is_jungle(Coord::new(3, 3)) && read(AVALANCHE).is_jungle(Coord::new(3, 3)));
        assert!(wire6_lay(&rows(&["PAVED\t1\t1\t9"]), &mut board(ROADS, &[])).is_err(), "no road there");
        assert!(wire6_lay(&rows(&["PAVED\t1"]), &mut board(ROADS, &[])).is_err());
    }

    /// A request with structures: unit 7 beside or in the house or at the bridge, unit 8 far away.
    fn built(kind: &str, at: (i16, i16), stand: &str, more: &[&str]) -> Snap {
        let mut units = pair(|_| {});
        (units[0].pos, units[0].facing) = (Coord::new(at.0, at.1), 0);
        units[1].pos = Coord::new(6, 6);
        let own = format!("X6\t7\t2{stand}");
        let six = [&["WIRE6\t2", own.as_str(), "X6\t8\t2", HOUSE][..], &BRIDGES[..], more].concat();
        let mut s = snap(kind, units, &[], &six);
        s.b = board(bot_sim::equipment_switches::STRUCTURES, &[(1, 0, 2)]);
        wire6_lay(&s.six, &mut s.b).unwrap();
        s
    }

    #[test]
    fn a_unit_stands_where_its_row_says() {
        use bot_sim::bld6::{DECK, GROUND, INSIDE, ROOF, UNDER};
        for (at, stand, want) in [((1, 1), "", GROUND), ((1, 0), "\tstand=1", INSIDE), ((1, 0), "\tstand=2", ROOF), ((4, 4), "\tstand=3", DECK), ((4, 4), "\tstand=4", UNDER)] {
            let mut s = built("FIRE", at, stand, &[]);
            wire6_read(&mut s).unwrap();
            assert_eq!((s.units[0].x6().stand, s.units[0].x6_empty()), (want, want == GROUND));
        }
        for (at, stand) in [((1, 1), "\tstand=1"), ((1, 0), ""), ((1, 0), "\tstand=3"), ((4, 4), "\tstand=2"), ((1, 0), "\tstand=9")] {
            assert!(wire6_read(&mut built("FIRE", at, stand, &[])).is_err(), "{at:?} {stand}");
        }
        // Two units in one hex: on the deck and under it, not both on it.
        let s = built("FIRE", (4, 4), "\tstand=3", &[]);
        let three = rows(&["X6\t7\t2\tstand=3", "X6\t8\t2\tstand=4", "X6\t9\t2\tstand=3"]);
        assert!(wire6_apart(&three, &s.b, Coord::new(4, 4), 7, 8) && !wire6_apart(&three, &s.b, Coord::new(4, 4), 7, 9));
        assert!(!wire6_apart(&three, &board(0, &[]), Coord::new(4, 4), 7, 8), "one place on a plain board");
    }

    /// Java names the hex of the structure, the simulator the direction to it: read, and written back as it came.
    #[test]
    fn a_physical_attack_on_a_structure_comes_back_as_its_hex() {
        for (kind, leg) in [("KickLeft", 1), ("KickRight", 2)] {
            let line = format!("PDECL\t7\t1,0\t{kind}\t0\t0");
            let (mut meta, mut six) = (vec![], vec![]);
            assert!(wire6_take(&line.split('\t').collect::<Vec<_>>(), &mut meta, &mut six).unwrap());
            assert_eq!(meta, rows(&[format!("PDECL\t7\t7\t{kind}\t0\t0").as_str()]));
            let mut s = built("PHYS", (1, 1), "", &[]);
            wire6_read(&mut s).unwrap();
            s.six.extend(six);
            let x = wire6_struck(&s, 0, &s.units[0]).unwrap();
            assert_eq!((x.toward, x.leg), (1, leg));
            let d = PhysicalDeclaration { attacker_idx: 0, target_idx: 0, kind: PhysicalKind::Kick, physical_twist: 0, table: bot_sim::combat::PhysTable::Full, x6: x };
            assert_eq!(wire6_strike(&s, &s.units, d, false), Some(Ok(line.replace("PDECL", "PHYS"))));
        }
        for bad in ["PDECL\t0\t0\t0\t5,5", "PDECL\t0\t0\t0\t1,2", "PDECL\t0\t0\t0\t1"] {
            let s = built("PHYS", (1, 1), "", &[bad]);
            assert!(wire6_struck(&s, 0, &s.units[0]).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_shot_at_a_structure_has_its_kind() {
        let s = built("FIRE", (1, 1), "", &["XHEX\t7\t4:0\t1"]);
        for (x, y, kind) in [(1, 0, Some(bot_sim::bldfire6::AT_BUILDING)), (4, 4, Some(bot_sim::bldfire6::AT_BRIDGE)), (5, 5, None)] {
            let mut hex = [bot_sim::fire_smoke::HexAttack { attacker: 0, w_idx: 0, hex: Coord::new(x, y), secondary: false, twist: 0, x6: Default::default() }];
            let read = wire6_declared(&s, &mut [], &mut hex);
            assert_eq!(read.ok().map(|_| hex[0].x6().kind), kind);
        }
    }

    /// p.133: entries that fail on purpose, by the letter of the route; careful entry.
    #[test]
    fn a_move_into_a_building_names_its_failed_entry() {
        let mut s = built("MOVE", (1, 2), "", &[]);
        wire6_read(&mut s).unwrap();
        // The template is a light 'Mech, and a Medium building lets in medium ones and heavier (pp.132-133).
        s.units[0].tonnage = 50;
        let mut out = vec![];
        bot_sim::movement::with_scratch(|x| bot_sim::movement::enumerate_moves(&s.b, &s.units, 0, x, &mut out));
        let failed: Vec<_> = out.iter().filter(|c| c.dest == Coord::new(1, 0) && c.run_path.fails() != 0).collect();
        assert!(!failed.is_empty(), "p.133");
        assert!(failed.iter().any(|c| c.run_path.fails().count_ones() == 1));
        for mv in failed {
            let route = &routes(&s.b, &s.units, 0, mv)[0];
            let mask = wire6_failing(&s, 0, mv).unwrap();
            // One letter for each failed entry: with 8 MP a path can leave the building and enter it again.
            assert_eq!(mask.count_ones(), mv.run_path.fails().count_ones(), "{route} {mask:x}");
            assert!((0..64).filter(|k| mask >> k & 1 != 0).all(|k| matches!(route.as_bytes()[k], b'F' | b'B')), "{route} {mask:x}");
            let fields = wire6_move(&s, 0, mv).unwrap();
            {
                assert!(fields.starts_with("\tV6 g=") && fields.ends_with(&format!(";f={mask:x}")));
            }
        }
        let mut careful = *out.iter().find(|c| c.run_path.fails() == 0 && c.dest == Coord::new(1, 1)).unwrap();
        careful.run_path = careful.run_path.with_care();
        assert_eq!(wire6_move(&s, 0, &careful), Ok({ "\tV6 c=1" }.to_string()));
    }

    #[test]
    fn a_walk_on_can_fail_the_entry_before_the_first_route_letter() {
        let mut s = built("MOVE", (1, 2), "", &[]);
        wire6_read(&mut s).unwrap();
        s.units[0].walk_on = 1; // north edge
        s.units[0].tonnage = 50;
        let mut menu = vec![];
        bot_sim::movement::with_scratch(|x| bot_sim::movement::enumerate_moves(&s.b, &s.units, 0, x, &mut menu));
        let mv = menu.iter().find(|c| c.dest == Coord::new(1, 0) && c.hexes_moved == 1
            && c.run_path.fails() == 1 && !c.end_prone).expect("forced entry at the edge");
        assert_eq!(routes(&s.b, &s.units, 0, mv), [format!("E1.0.{}:", mv.facing)]);
        assert_eq!(wire6_failing(&s, 0, mv), Ok(0));
        let mut parts = vec![];
        wire6_surfaces(&s, 0, mv, &mut parts).unwrap();
        assert_eq!(parts, ["e=1", "a=1"]);
        assert_eq!(wire6_move(&s, 0, mv).unwrap(), "\tV6 e=1;a=1");
    }

    #[test]
    fn paths_to_both_faces_of_the_same_bridge() {
        use bot_sim::bld6::{DECK, UNDER};
        let mut s = built("MOVE", (4, 6), "", &[]);
        wire6_read(&mut s).unwrap();
        let mut menu = vec![];
        bot_sim::movement::with_scratch(|x| bot_sim::movement::enumerate_moves(&s.b, &s.units, 0, x, &mut menu));
        for (stand, tag) in [(DECK, "3"), (UNDER, "4")] {
            let step = menu.iter().find(|c| c.dest == Coord::new(4, 5) && c.hexes_moved == 1
                && c.mode == MoveMode::Walk && c.x6().stand == stand && c.facing == 0).expect("adjacent crossing");
            assert_eq!(routes(&s.b, &s.units, 0, step), ["F"]);
            let mut parts = vec![];
            wire6_surfaces(&s, 0, step, &mut parts).unwrap();
            assert_eq!(parts, [format!("g={tag}")]);
            let jump = MoveCandidate { mode: MoveMode::Jump, run_path: Default::default(), ..*step };
            parts.clear();
            wire6_surfaces(&s, 0, &jump, &mut parts).unwrap();
            assert_eq!(parts, [format!("j={tag}")]);
        }
    }

    #[test]
    fn a_displaced_dfa_target_keeps_the_original_order_until_landing() {
        let mut units = pair(|_| {});
        units[0].moved_this_turn = true;
        units[0].move_mode = MoveMode::Jump;
        units[0].facing = 0;
        units[1].id = 1;
        let mut s = snap("FIRE", units, &["CDORDER\t1\t7\t8\t1\t3\t1\t0"], &[]);
        let wait = s.units[0].pos;
        for physical in [true, false] {
            s.units[0].charge = None;
            read_charge_orders(&s.b, &s.ids, &s.meta, &mut s.units, physical).unwrap();
        }
        assert_eq!(s.units[0].charge.unwrap().target_pos, Coord::new(1, 0));
        bot_sim::charge_dfa::settle_before_physical(&mut s.b, &mut s.units, &mut bot_sim::rng::Rng::new(1));
        assert_eq!(s.units[0].pos, wait);
        // It fails in the Physical Attack Phase; until then it is in the air (ruling of 28 December 2026).
        assert!(bot_sim::charge_dfa::airborne(&s.units[0]));
    }

    #[test]
    fn a_standing_window_needs_a_paid_v6_move_even_without_bld_rows() {
        use bot_sim::equipment_switches::STRUCTURES;
        let attempt = |bit, version, paid, prone| {
            let mut m = unit(|_| {});
            m.prone = prone;
            let six = if version { rows(&["WIRE6\t2"]) } else { vec![] };
            read_window(&board(bit, &[]), &six, "MOVE", 7, &mut m,
                &fields(&format!("WINDOW\t7\t1\t2\t{paid}\t0\t1"))).map(|_| m.mwin.unwrap().paid)
        };
        assert_eq!(attempt(STRUCTURES, true, 3, false), Ok(3));
        assert!(attempt(STRUCTURES, true, 0, false).is_err());
        assert!(attempt(0, true, 3, false).is_err());
        assert!(attempt(STRUCTURES, false, 3, false).is_err());
        assert_eq!(attempt(0, false, 3, true), Ok(3));
        // A standing continuation must not erase the XXL walking heat from the equipment reader.
        let mut m = unit(|_| {});
        m.engine_type = bot_sim::mech::EngineType::XXL;
        let six = rows(&["WIRE6\t2"]);
        let window = fields("WINDOW\t7\t1\t2\t3\t0\t1");
        let b = board(STRUCTURES, &[]);
        assert!(read_window(&b, &six, "FIRE", 7, &mut m, &window).is_err());
        read_window(&b, &six, "MOVE", 7, &mut m, &window).unwrap();
        assert_eq!(m.movement_heat, 4);
    }

    /// p.133: a unit that still stands after its entry brought the building down may end its move there, or drop there.
    #[test]
    fn a_move_that_goes_on_after_a_collapse_may_end_in_place() {
        let mut s = built("MOVE", (1, 2), "", &[]);
        wire6_read(&mut s).unwrap();
        let m = &mut s.units[0];
        (m.move_mode, m.hexes_moved, m.movement_heat, m.moved_this_turn) = (MoveMode::Walk, 2, 1, true);
        m.mwin = Some(bot_sim::move_window::MoveWindow { paid: 3, backward: false, entered: 0 });
        let (pos, facing) = (m.pos, m.facing);
        let mut out = vec![];
        bot_sim::movement::with_scratch(|x| bot_sim::movement::enumerate_moves(&s.b, &s.units, 0, x, &mut out));
        let stop = *out.iter().find(|c| c.mp_spent == 3 && !c.end_prone).expect("the stop");
        assert_eq!((stop.dest, stop.facing, stop.mode), (pos, facing, MoveMode::Walk));
        assert_eq!(routes(&s.b, &s.units, 0, &stop), ["H"]);
        assert_eq!(wire6_move(&s, 0, &stop), Ok(String::new()));
        let drop = MoveCandidate { mp_spent: 4, end_prone: true, ..stop };
        assert_eq!(routes(&s.b, &s.units, 0, &drop), ["P"]);
        assert!(out.len() > 1, "it may also go on");
        for mv in &out {
            assert!(!routes(&s.b, &s.units, 0, mv).is_empty(), "{mv:?}");
        }
        // A new snapshot may have no BLD rows left. It must still offer
        // the same stop, drop, and paths with the remaining MP.
        let plain = board(bot_sim::equipment_switches::STRUCTURES, &[]);
        assert!(!plain.has_records());
        bot_sim::movement::with_scratch(|x| bot_sim::movement::enumerate_moves(&plain, &s.units, 0, x, &mut out));
        assert!(out.iter().any(|c| !c.end_prone && c.mp_spent == 3 && !c.attempt_stand));
        assert!(out.iter().all(|c| !c.attempt_stand));
        assert_eq!(routes(&plain, &s.units, 0, &stop), ["H"]);
        assert_eq!(routes(&plain, &s.units, 0, &drop), ["P"]);
        // A legacy request still has no such window.
        assert!(routes(&board(0, &[]), &s.units, 0, &stop).is_empty());
    }

    /// Main's records with either header stay as they are, byte for byte, and artillery's marked forms return whole in both widths.
    #[test]
    fn private_records_of_both_widths_and_every_form() {
        use crate::private_action::{decode, encode, Context, Extras};
        use bot_sim::target6::Target;
        let wide = bot_sim::mek_b_records::wide();
        if !wide {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["private_records_of_both_widths_and_every_form", "--test-threads=1"]).env("BOT_MEK_B_WIDE", "1").output().unwrap();
            assert!(child.status.success(), "{}", String::from_utf8_lossy(&child.stdout));
        }
        let c = Context { identity: [7; 32], round: 3, ordinal: 2, side: 1 };
        // Main's bytes, written out: a volley on a named spotter, a turned quad turret, a charge and a shot at a hex.
        let main_bytes = |wide: bool, tail: bool| {
            let n = if wide { 28 } else { 20 };
            let mut b = if wide { b"BOT-FA02".to_vec() } else { b"BOT-FA01".to_vec() };
            b.extend([7; 32]);
            b.extend(3u32.to_le_bytes());
            b.extend(2u32.to_le_bytes());
            b.extend([1, 0, 1, 0, 255]);
            b.extend(5u32.to_le_bytes());
            b.extend(0u32.to_le_bytes());
            b.extend((4u32 | if wide { 0 } else { 3 << 24 }).to_le_bytes());
            if wide { b.push(3); }
            let mut aim = vec![bot_sim::combat::AIM_NONE; n];
            let mut bin = vec![bot_sim::combat::BIN_AUTO; n];
            (aim[0], bin[2]) = (4, 1);
            b.extend(aim);
            b.extend(bin);
            b.extend([0, 0, 1]);
            b.extend([0, 1, 0, 0, 9, 0, 11, 0]);
            // A wide record holds its spotter in the equipment record, so main writes the tail behind it.
            if tail || wide {
                let (mut shots, mut level) = (vec![0; n], vec![0; n]);
                if tail { (shots[2], level[0]) = (3, 2); }
                b.extend(b"X6");
                b.extend(shots);
                b.extend(level);
                b.extend(if tail { 16u32 } else { 0 }.to_le_bytes());
                b.extend(if tail { [1, 2, 6, 0, 1] } else { [0; 5] });
            }
            b
        };
        for (old, tail) in [(false, false), (false, true), (true, false), (true, true)] {
            let bytes = main_bytes(old, tail);
            if old && !wide {
                assert!(decode(c, &bytes).is_err());
                continue;
            }
            let (d, e) = decode(c, &bytes).unwrap();
            assert_eq!((d.weapon_mask, d.single_mask & 0xffffff, d.bin[2], d.aim[0]), (5, 4, 1, 4));
            assert_eq!(bot_sim::spotter_plan::named(&d), Some(2));
            assert_eq!((d.x6().launches, d.x6().saturation, e.standalone), (0, 0, None));
            assert_eq!(e.hex[0].twist, d.posture());
            if tail { assert_eq!((d.x6().shots[2], d.x6().level[0], d.x6().charge_mask, d.x6().turret, e.hex[0].x6().bin), (3, 2, 16, 2, 6)); }
            if old == wide { assert_eq!(encode(c, &d, &e).unwrap(), bytes); }
        }
        // An untyped spot order is main's flag alone.
        let e = Extras { standalone: Some(Target::Unknown), ..Default::default() };
        let hold = WeaponDeclaration::hold(0);
        let bytes = encode(c, &hold, &e).unwrap();
        assert_eq!(bytes.len(), 49 + 16 + usize::from(wide) + 2 * bot_sim::mek_b_records::weapons() + 3);
        assert_eq!(decode(c, &bytes), Ok((hold, e)));

        // Every combination of artillery's parts, beside main's; a wide record also uses its last mounts.
        let at = Coord::new(9, 11);
        let last = bot_sim::mek_b_records::weapons() - 1;
        for bits in 0..64u32 {
            let on = |b: u32| bits >> b & 1 != 0;
            for kind in [None, Some(Target::Unknown), Some(Target::Unit(4)), Some(Target::Clear(at)), Some(Target::Ignite(at))] {
                let mut d = WeaponDeclaration::hold(0);
                (d.target_idx, d.weapon_mask) = (1, 1 | 1 << last);
                d.bin[last] = (bot_sim::mek_b_records::bins() - 1) as u8;
                if on(0) { d.x6_mut().launches = 1 << (last - 1); }
                if on(1) { d.x6_mut().saturation = 1 << last; }
                if on(2) {
                    let mut x = d.x6_mut();
                    (x.sequence[0], x.sequence[last], x.sequence[3]) = (3, 1, 2);
                }
                if on(3) { bot_sim::spotter_plan::set_named(&mut d, Some(2)); }
                if on(4) {
                    let mut x = d.x6_mut();
                    (x.turret, x.level[last]) = (3, 1);
                }
                let mut h = bot_sim::fire_smoke::HexAttack { attacker: 0, w_idx: 3, hex: at, secondary: true, twist: d.posture(), x6: Default::default() };
                if on(5) { h.x6 = HexAttackX6 { bin: 2, shots: 0, level: 1, spotter: 3, ..Default::default() }; }
                let mut e = Extras { hex: vec![h], tree: false, standalone: kind };
                for lines in [0, 1, 2] {
                    if lines == 1 { (e.hex[0].x6.line, e.hex[0].x6.ignite) = (2, true); }
                    if lines == 2 { e.hex[0].x6.ignite = false; e.hex[0].x6.saturation = true; }
                    let bytes = encode(c, &d, &e).unwrap();
                    assert_eq!(decode(c, &bytes), Ok((d, e.clone())), "{bits} {kind:?} {lines}");
                    if bytes.len() > 49 + 16 + usize::from(wide) + 2 * (last + 1) + 3 + 8 { assert!(decode(c, &bytes[..bytes.len() - 1]).is_err()); }
                }
            }
        }
        if !wide {
            let mut d = WeaponDeclaration::hold(0);
            d.x6_mut().launches = 1 << 20;
            assert!(encode(c, &d, &Extras::default()).is_err());
        }
    }

    #[test]
    fn arrow_flight_wire_rejects_foreign_grids_and_stale_rounds() {
        let mut ms = pair(|_| {});
        for m in &mut ms { m.weapons[0].wtype = bot_sim::mech::WeaponType::ClanArrowIV; }
        let own = "IV6\t1\t7\t4:0\thoming\t2\t1\t2\t20\t0\t0\t4\t0\t4";
        let enemy = "IV6\t1\t8\t4:0\tstandard";
        let mut s = snap("FIRE", ms, &[], &["WIRE6\t2", own, enemy,"X6\t7\t2","X6\t8\t2"]);
        s.b = Board::new_flat(12,32);
        wire6_read(&mut s).unwrap();
        s.round = 2;
        assert!(wire6_read(&mut s).is_err());
        s.round = 1;
        s.six[2] = fields(&own.replacen("\t7\t", "\t8\t", 1));
        assert!(wire6_read(&mut s).is_err());
    }

    #[test]
    fn arrow_spotters_come_from_the_client() {
        use bot_sim::target6::Target;
        let spots = |rows: &[&str]| {
            let mut s = snap("FIRE", pair(|_| {}), &[], &["WIRE6\t2", "X6\t7\t2", "X6\t8\t2"]);
            s.b = Board::new_flat(12, 32);
            for row in rows {
                assert!(wire6_take(&row.split('\t').collect::<Vec<_>>(), &mut s.meta, &mut s.six).unwrap());
            }
            wire6_read(&mut s).and_then(|_| arrow_spots6(&s))
        };
        assert_eq!(spots(&["IVSPOT\t7\t4\t9"]).unwrap(), [(0, Target::Clear(Coord::new(4, 9)))]);
        assert_eq!(spots(&["IVSPOT\t7"]).unwrap(), [(0, Target::Unknown)]);
        for bad in [&["IVSPOT\t8"][..], &["IVSPOT\t7", "IVSPOT\t7"], &["IVSPOT\t7\t40\t9"]] { assert!(spots(bad).is_err(), "{bad:?}"); }
    }

    #[test]
    fn systems_and_fire_options_return_on_the_wire() {
        for bit in [SYS_STEALTH, SYS_NULL, SYS_VOID, SYS_CHAMELEON, SYS_BLUE_SHIELD, SYS_POINT_DEFENCE] {
            let mut m = unit(|x| x.sys_fitted = bit);
            read(&mut m, &format!("sys_on={bit}")).unwrap();
            assert_ne!(m.x6().sys_on & bit, 0);
        }
        let mut units = pair(|x| {
            x.entity_kind = QUAD;
            x.mounts[1].flags = MOUNT_QUAD_TURRET;
            x.mounts[2].flags = MOUNT_CAPACITOR;
        });
        units[0].num_weapons = 3;
        units[0].weapons[0].wtype = bot_sim::mech::WeaponType::RAC5;
        units[0].num_ammo = 1;
        units[0].ammo[0] = bot_sim::mech::AmmoBin { loc: LOC_LA as u8, wtype: bot_sim::mech::WeaponType::RAC5,
            shots: 20, destroyed: false, munition: bot_sim::mech::Munition::Standard };
        units[0].crits[LOC_LA][3] = CritSlot::Ammo(0);
        units[0].crit_counts[LOC_LA] = 4;
        units[0].weapons[1].wtype = bot_sim::mech::WeaponType::BombastLaser;
        units[0].crits[LOC_LA][2] = CritSlot::Weapon(2);
        let s = snap("FIRE", units, &[], &["WIRE6\t2", "DECL6\t7\tk=4:0:4\tl=5:0:2\te=4:2\tq=3"]);
        let mut d = WeaponDeclaration::hold(0);
        (d.weapon_mask, d.target_idx) = (3, 1);
        wire6_declared(&s, std::slice::from_mut(&mut d), &mut []).unwrap();
        assert_eq!((d.x6().shots[0], d.x6().level[1], d.x6().charge_mask, d.x6().turret), (4, 2, 4, 3));
        let reply = wire6_fire(&s, 0, &d, &[Some(11), Some(12), Some(13)], "FIRE".into()).unwrap();
        assert_eq!(reply, "FIRE\tV6 k=11:4;l=12:2;e=13;q=3");
    }

    #[test]
    fn first_use_on_a_design_with_an_empty_record() {
        use bot_sim::mech::WeaponType::*;
        for gun in [RocketLauncher10, MPod] {
            let mut m = unit(|_| {});
            m.weapons[0].wtype = gun;
            read(&mut m, "w@4.0.spent=1").unwrap();
            assert_ne!(m.mount(0).flags & MOUNT_SPENT, 0, "{gun:?}");
        }
        for gun in [MGArray, Magshot, SilverBulletGauss] {
            let mut m = unit(|_| {});
            m.weapons[0].wtype = gun;
            read(&mut m, "w@4.0.off=1").unwrap();
            assert_eq!(m.x6().weap_off, 1, "{gun:?}");
        }
        let mut m = unit(|_| {});
        m.weapons[0].wtype = RAC5;
        read(&mut m, "w@4.0.jammed=1\tunjam=1").unwrap();
        assert_eq!(m.x6().unjam, 1);
        let mut m = unit(|_| {});
        m.weapons[0].wtype = BombastLaser;
        read(&mut m, "w@4.0.charge=2").unwrap();
        assert_eq!(m.mount(0).charge, 2);
    }

    #[test]
    fn remaining_armour_hits_and_charge_choices() {
        for choice in 0..=2 {
            let mut m = unit(|x| {
                x.slot_armored[2] = 9;
                x.harjel[2] = 2;
                x.spikes = 4;
            });
            read(&mut m, &format!("slot_armored=0,0,8,0,0,0,0,0\tarmor_hit_turn=4\tcharge_weapon={choice}")).unwrap();
            assert_eq!((m.x6().slot_armored[2], m.x6().armor_hit_turn, m.x6().charge_weapon), (8, 4, choice));
            assert!(bot_sim::gear6::absorbs(&mut m, 2, 3));
            assert!(!bot_sim::gear6::absorbs(&mut m, 2, 0));
            m.armor[2] -= 2;
            bot_sim::gear6::repair(std::slice::from_mut(&mut m));
            assert_eq!(m.armor[2], m.max_armor[2]);
        }
        let plated = || unit(|x| x.slot_armored[2] = 1);
        for bad in ["charge_weapon=3", "slot_armored=0,0,2,0,0,0,0,0", "slot_armored=0", "armor_hit_turn=256", "sys_on=0"] {
            assert!(read(&mut plated(), bad).is_err(), "{bad}");
        }
        let mut m = plated();
        read(&mut m, "slot_armored=0,0,0,0,0,0,0,0").unwrap();
        assert_eq!(m.x6().slot_armored, [0; 8]);
    }

    #[test]
    fn seat_owns_both_reset_and_step_orders() {
        let mut units = pair(|x| { x.cool_pods = 1; x.heat_order = 1; });
        units.push(units[0]);
        let mut s = snap("STEP", units, &["SEAT\t7", "ALLY\t9"], &["WIRE6\t2", "STEP\tMovement"]);
        read_seat(&s.ids, &s.meta, &mut s.units).unwrap();
        let reset = wire6_step(&s);
        s.six[1] = fields("STEP\tHeat");
        let order = wire6_step(&s);
        bot_sim::alternating_turns::set_seat(None);
        assert_eq!(reset, "STEP\t7:o=0");
        assert!(order.starts_with("STEP\t7:o=") && !order.contains("9:"), "{order}");
        assert_eq!(wire6_step(&s), order); // ALLY still excludes 9 without a seat mask
    }

    #[test]
    fn public_load_and_broken_feed() {
        use bot_sim::mech::{AmmoBin, Munition, WeaponType};
        let mut units = pair(|_| {});
        let m = &mut units[0];
        m.weapons[0].wtype = WeaponType::AC10;
        m.num_ammo = 2;
        m.is_clan = false;
        m.crit_counts[LOC_LA] = 4;
        for i in 0..2 {
            m.crits[LOC_LA][2+i] = CritSlot::Ammo(i as u8);
            m.ammo[i] = AmmoBin { loc: LOC_LA as u8, wtype: WeaponType::AC10, shots: 10, destroyed: false, munition: Munition::Standard };
        }
        let design = include_str!("wire6.rs");
        let mut broken = *m;
        let caseless = ["4:2:130,4:3:130"];
        assert!(wire6_loadout(&mut broken, design, &caseless, false).is_err());
        wire6_loadout(&mut broken, design, &caseless, true).unwrap();
        assert_eq!(broken.ammo[0].shots, 20);
        read(&mut broken, "w@4.0.feed_broken=1").unwrap();
        assert_ne!(broken.x6().mounts[0].flags & MOUNT_FEED_BROKEN, 0);
        wire6_loadout(m, design, &["4:2:132"], true).unwrap();
        assert_eq!(m.ammo[0].shots, 6);
        assert!(read(m, "w@4.0.feed_broken=1").is_err());
        for (code, expected) in [(128, 1), (132, 0)] {
            let mut s = snap("FIRE", units.clone(), &[], &["WIRE6\t2", "X6\t7\t2", "X6\t8\t2", "ROUNDS\t7\t4:2:132,4:3:128"]);
            s.six.push(fields(&format!("LOAD\t7\t4:0:{code}")));
            wire6_read(&mut s).unwrap();
            let mut d = WeaponDeclaration::hold(0);
            (d.target_idx, d.weapon_mask) = (1, 1);
            wire6_declared(&s, std::slice::from_mut(&mut d), &mut []).unwrap();
            assert_eq!(d.bin[0], expected);
            assert_eq!(bot_sim::fire6::announced(&s.units[0], &d), d.bin);
            let reply = wire6_fire(&s, 0, &d, &[Some(44)], "FIRE".into()).unwrap();
            assert_eq!(reply, format!("FIRE\tBIN\t44:4:{}", 2 + expected));
        }
    }

    #[test]
    fn quad_and_rotary_answers() {
        let mut units = pair(|x| {
            x.entity_kind = QUAD;
            x.mounts[1].flags = MOUNT_QUAD_TURRET;
        });
        units[0].weapons[0].wtype = bot_sim::mech::WeaponType::RAC5;
        units[0].facing = 0;
        units[1].pos = Coord::new(1, 2);
        let mut s = snap("PHYS", units, &[], &["WIRE6\t2", "X6\t7\t2\tturret_facing=3\tturret_locked=1\tw@4.0.jammed=1\tunjam=1", "X6\t8\t2", "PDECL\t0\t0\t2"]);
        wire6_read(&mut s).unwrap();
        let x = s.units[0].x6();
        assert_eq!((x.turret_facing, x.turret_locked, x.unjam), (3, 1, 1));
        let mut kick = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::MuleKick, physical_twist: 0,
            table: bot_sim::combat::PhysTable::Full, x6: wire6_struck(&s, 0, &s.units[0]).unwrap() };
        assert_eq!(bot_sim::quad6::kick_kind(&s.units[0], &s.units[1]), kick.kind);
        assert_eq!(kick.x6().leg, 2);
        s.units[0].x6_mut().unjam = 0;
        assert!(kick_leg(&s.b, &s.units, kick).is_ok());
        assert_eq!(wire6_strike(&s, &s.units, kick, false).unwrap().unwrap(), "PHYS\t7\t8\tMuleRight\t0\t0");
        kick.kind = PhysicalKind::MeleeLeft;
        kick.x6 = PhysicalX6 { active: true, ..PhysicalX6::NONE };
        assert_eq!(wire6_strike(&s, &s.units, kick, false).unwrap().unwrap(), "PHYS\t7\t8\tWeaponLeftOn\t0\t0");
    }

    #[test]
    fn admission_on_both_wires() {
        use bot_sim::unit_file::{active_admission, new_items, parse, unrecorded, ADMITTED};
        assert_eq!((ADMITTED.len(), active_admission().len()), (48, 77));
        assert_eq!(ADMITTED.iter().filter(|&&i| wire6_item(i) == Wire6::Rows).count(), 29);
        let root = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
        let mut files = vec![];
        walk(&root, &root, &mut files).unwrap();
        files.sort();
        let (mut base, mut fixed, mut total) = (0, 0, 0);
        let mut rows = String::new();
        let mut refused = String::new();
        for (rel, _, _) in &files {
            let raw = fs::read(root.join(rel)).unwrap();
            let text = String::from_utf8_lossy(&raw);
            let items = new_items(&text);
            let m = match parse(&text, 0, 0) {
                Ok(m) => m,
                Err(why) => {
                    if items.iter().any(|i| matches!(i, Item::ArmouredComponent | Item::HarJel | Item::Lance | Item::Spikes | Item::SpecialMunition)) {
                        refused.push_str(&format!("{rel}\t{items:?}\t{}\n", why.join(", ")));
                    }
                    continue;
                }
            };
            assert!(unrecorded(&text, &m, active_admission()).is_empty(), "{rel}");
            let actual = mtf::parse_mtf_file(root.join(rel), 0, 0).unwrap_or_else(|e| panic!("{rel}: {e}"));
            assert!(unrecorded(&text, &actual, active_admission()).is_empty(), "{rel}");
            total += 1;
            if items.is_empty() { base += 1; }
            let needed: Vec<_> = items.iter().filter(|&&i| wire6_item(i) == Wire6::Rows).map(|i| format!("{i:?}")).collect();
            if needed.is_empty() { fixed += 1; }
            assert_eq!(wire6_items(&items), !needed.is_empty(), "{rel}");
            let bv = bot_sim::battle_value::Design::parse(&text).ok().map(|d| d.live_value(&m)).unwrap_or(u32::from(m.bv));
            rows.push_str(&format!("{rel}\t{bv}\t{}\n", needed.join(",")));
        }
        eprintln!("files {}, base {base}, fixed {fixed}, all {total}", files.len());
        if let Some(output) = env::var_os("WIRE24_POOL") {
            fs::write(PathBuf::from(&output).with_extension("refused.tsv"), refused).unwrap();
            fs::write(output, rows).unwrap();
        }
        assert_eq!((files.len(), base, fixed, total), (4305, 2701, 2999, 4258));
    }

    #[test]
    fn art4_prone_filter_preserves_surviving_rank_and_private_link() {
        use bot_sim::mech::{WeaponType::ThumperCannon,LOC_LT};
        for linked in [false,true] {
            let mut units=pair(|_|{});
            units.push(unit(|_|{}));
            units[2].team=1;
            let m=&mut units[1];
            m.team=0;
            m.prone=true;
            m.weapons[0].wtype=ThumperCannon;
            m.weapons[0].loc=LOC_RA as u8;
            m.weapons[1].loc=LOC_LA as u8;
            m.num_ammo=0;
            m.crit_counts[LOC_LT]=0;
            m.add_ammo(ThumperCannon,LOC_LT,1);
            let mut rows=vec!["PHASE\t1\t1\t0\t0","USED\t1\t0","POOL\t7",
                "DECL\t8\t0\t9\t4:0,5:0\t-1\t-\t-\t-\t-1"];
            if linked { rows.push("OWNBIN\t8\t4:0\t2:0"); }
            let s=snap("FIRE",units,&rows,&["WIRE6\t2","DECL6\t8\to=4:0,5:0"]);
            let c=capture(&s).unwrap();
            assert_eq!(c.shots[0].weapon_mask,1);
            assert_eq!(c.shots[0].x6().sequence[..2],[1,0]);
            assert_eq!(c.own[0].bin[0],if linked {0}else{bot_sim::combat::BIN_AUTO});
        }
    }

    #[test]
    fn art4_no_silent_order_loss_and_no_legacy_cannon_header() {
        let mut s=snap("FIRE",pair(|_|{}),&[],&[]);
        s.units[0].weapons[0].wtype=bot_sim::mech::WeaponType::SniperCannon;
        assert_eq!(wire6_item(Item::ArtilleryCannon),Wire6::Rows);
        let mut d=WeaponDeclaration::hold(0);
        d.x6_mut().sequence[0]=1;
        assert!(wire6_fire(&s,0,&d,&[],String::new()).is_err());
        assert!(wire6_read(&mut s).is_err());
    }

    #[test]
    fn every_item_has_its_answer_and_none_is_admitted_without_it() {
        assert!(!wire6_items(&[]));
        for item in [Item::ArmouredComponent, Item::HarJel, Item::Lance, Item::Spikes, Item::SpecialMunition, Item::Shield] {
            assert_eq!(wire6_item(item), Wire6::Rows);
        }
        assert_eq!(wire6_item(Item::XxlEngine), Wire6::Fixed);
    }
}
