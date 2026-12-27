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
        Item::CarriedOnly | Item::TripleStrengthMyomer | Item::XxlEngine | Item::HeavyDutyGyro | Item::ProtoMechAutocannon
        | Item::AngelEcm | Item::Thunderbolt | Item::Torpedo | Item::ErFlamer | Item::HeavyFlamer | Item::Apollo | Item::ReactiveArmour
        | Item::PartialWing | Item::SuperCooledMyomer | Item::Rifle | Item::ChemicalLaser | Item::OtherPlasmaRifle
        | Item::ActuatorEnhancement | Item::Talons => Fixed,
        Item::RotaryAutocannon | Item::StealthArmour | Item::SignatureSystem | Item::RocketLauncher | Item::OneShotLauncher
        | Item::MachineGunArray | Item::Magshot | Item::SilverBulletGauss | Item::SpecialStructure | Item::SpecialArmour
        | Item::CoolantPod | Item::RadicalHeatSinks | Item::PpcCapacitor | Item::LaserAms | Item::BombastLaser | Item::MPod
        | Item::Apds | Item::BlueShield | Item::Vibroblade | Item::Shield | Item::Narc | Item::INarc | Item::Quad | Item::QuadTurret => Rows,
        Item::ArmouredComponent | Item::HarJel | Item::Lance | Item::Spikes | Item::SpecialMunition => Rows,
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
        ("WIRE6", 2) if t[1] == "2" => six.push(row(t)),
        ("WIRE6", _) => return Err("another version of the v6 rows".into()),
        // SIDE with four fields is v6's chosen sight line; main's SIDE, of a deployment, has two.
        ("X6" | "DECL6" | "POSE" | "PAVED" | "JUNGLE" | "BLD" | "SPAN" | "STEP" | "TAGD" | "SIGHT" | "DISPLACE", _) | ("SIDE", 4) => six.push(row(t)),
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
        // XHEX id loc:slot x y secondary twist kind
        ("XHEX", 8) => {
            meta.push(row(&t[..7]));
            six.push(row(&["XHEX", t[1], t[2], t[7]]));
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
        ("PDECL", 6) => {
            // KickLeft and KickRight are native BOT2, even before the header.
            if matches!(t[3], "KickLeft" | "KickRight") {
                meta.push(row(t));
                return Ok(true);
            }
            let (kind, active) = t[3].strip_suffix("On").map_or((t[3], "0"), |k| (k, "1"));
            let leg = match kind {
                "MuleLeft" => "1",
                "MuleRight" => "2",
                _ => "0",
            };
            if active == "0" && leg == "0" {
                return Ok(false);
            }
            let nth = meta.iter().filter(|r| r[0] == "PDECL").count().to_string();
            meta.push(row(&[t[0], t[1], t[2], kind, t[4], t[5]]));
            six.push(row(&["PDECL", nth.as_str(), active, leg]));
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn wire6_read_snapshot(s: &mut Snap, needed: bool) -> R<()> {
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

// Core pp.204â€“205, 209. Damage masks, WINDOW and any X6 overrides must all be in place.
fn imported_movement_heat(units: &mut [Mech]) {
    for m in units.iter_mut().filter(|m| m.alive) {
        let x = m.x6();
        if x.wing != 0 || x.scm != 0 || x.rhs != 0 || m.engine_type == bot_sim::mech::EngineType::XXL {
            m.movement_heat = bot_sim::build6::movement_heat(m, m.move_mode, m.hexes_moved);
        }
    }
}

fn wire6_rows(s: &mut Snap, six: &[Vec<String>], needed: bool) -> R<()> {
    let switches = s.b.switches;
    let mut seen = HashSet::new();
    let mut gained = Vec::new();
    for r in six {
        match r[0].as_str() {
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
            "ROUNDS" => wire6_bins(&s.units[actor_index(&s.ids, &r[1])?], &r[2])?,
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
                if !(-1..=1).contains(&d.posture) && d.posture != bot_sim::combat::ARMS_REVERSED {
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
            "WIRE6" | "XHEX" | "DECL6" | "PDECL" | "TAGD" | "STEP" | "SIGHT" | "DISPLACE" => {}
            // Wave 2 (structures, paved roads, jungle, the side of a sight line): not read yet.
            "PAVED" | "JUNGLE" | "BLD" | "SPAN" | "SIDE" => {}
            _ => return Err("unknown v6 row".into()),
        }
    }
    if let Some(i) = (0..s.units.len()).find(|&i| s.units[i].alive && (needed || bot_sim::fire6::settles(&s.units[i])) && !seen.contains(&i)) {
        return Err(format!("no X6 row for unit {}", s.ids[i]));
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
fn wire6_unit(m: &mut Mech, switches: bot_sim::equipment_switches::EquipmentSwitches, fields: &[String]) -> R<()> {
    use bot_sim::x6::{MOUNT_FCS_OFF, MOUNT_JAMMED, MOUNT_SPENT, SYS_ECM, SYS_PROBE};
    const PLAIN: [&str; 18] = ["armor_half", "blue_turns", "sinks_off", "rhs", "rhs_uses", "cool_pods", "heat_order", "wing_hits", "scm_hits",
        "structure_half", "shield_da", "shield_dc", "shield_raised", "turret_facing", "turret_locked", "pods", "pods_new", "fired"];
    let file = *m.x6();
    // A design that release 0.1.3 plays keeps an empty record while no switch is on (S_INTERFACE.md, section 1). Of its row
    // only two things are read: the Narc pods that others put on it, and a suite or probe that is switched off.
    // A rotary gun, one-shot launcher or Bombast can have a zero record until its first use.
    let open = bot_sim::fire6::settles(m) || switches != bot_sim::equipment_switches::EquipmentSwitches::NONE;
    let turret = bot_sim::quad6::has_turret(m);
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
            let [v] = values[..] else { return Err(bad("one number expected")) };
            let key = format!("{l}:{k}");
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
            "slot_armored" => {
                if values.len() != 8 || values.iter().zip(file.slot_armored).any(|(&mask, fitted)| mask & !u64::from(fitted) != 0) {
                    return Err(bad("armour on an unarmoured slot"));
                }
                for (slot, mask) in m.x6_mut().slot_armored.iter_mut().zip(values) {
                    *slot = mask as u16;
                }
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
            "sys_pending" => {
                let [bits @ 0..=255] = values[..] else { return Err(bad("pending system mask")) };
                if open { m.x6_mut().sys_pending = bits as u16; }
            }
            "sys_on" => {
                let [v] = values[..] else { return Err(bad("one number expected")) };
                systems = Some(u16::try_from(v).ok().filter(|v| *v < 256).ok_or_else(|| bad("out of range"))?);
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
            "armor_half" if !matches!(values.as_slice(), [0..=2047]) => return Err(bad("invalid facing mask")),
            "turret_facing" if !matches!(values.as_slice(), [0..=5]) => return Err(bad("invalid facing")),
            "turret_locked" if !matches!(values.as_slice(), [0] | [1]) => return Err(bad("invalid lock")),
            "shield_raised" if !matches!(values.as_slice(), [0] | [1] | [2])
                || values[0] != 0 && file.shield_size[values[0] as usize - 1] == 0 => return Err(bad("invalid shield arm")),
            "heat_order" if !matches!(values.as_slice(), [v] if *v <= 0x83 && v & 0x0c == 0 && (*v < 4 || v & 1 != 0)) =>
                return Err(bad("invalid heat order")),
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
    if open {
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
        _ => return None,
    })
}

fn wire6_load(load: &str, weapon: bot_sim::mech::WeaponType) -> R<(usize, bot_sim::mech::Munition)> {
    use bot_sim::mech::{Munition, WeaponType};
    let code = number::<u16>(load)?.checked_sub(128).filter(|&n| n < 128).ok_or("load number")?;
    // Core p.184. M_CLUSTER describes the only Silver Bullet round
    // (AmmoType.createISSBGaussRifleAmmo), not a selectable LB-X load.
    // Normalize at decode so ROUNDS, LOAD and declaration replay agree.
    let kind = match (weapon, wire6_munition(code % 32).ok_or("unknown munition")?) {
        (WeaponType::SilverBulletGauss, Munition::Cluster) => Munition::Standard,
        (_, kind) => kind,
    };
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
    bot_sim::munition6::load_integral(m, w, rounds, kind, rounds.spec().is_clan).map_err(Into::into)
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
            let (l, k) = key.split_once(':').ok_or("ROUNDS place")?;
            changes.push(munition6::wire_entry(number(l)?, number(k)?, form as u16, kind).ok_or("unsupported loadout")?);
        }
    }
    if !changes.is_empty() {
        if !allow_changes { return Err("a changed loadout needs SpecialMunition admission".into()); }
        munition6::load(EquipmentSwitches::of(MUNITIONS), m, design, &changes.join(","))?;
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
        if r[0] == "XHEX" && r[3] != "0" {
            return Err("a shot at a building is not played yet".into());
        }
        if r[0] != "DECL6" {
            continue;
        }
        let a = actor_index(&s.ids, r.get(1).ok_or("DECL6 fields")?)?;
        let m = &s.units[a];
        let mut x = bot_sim::x6::DeclarationX6::NONE;
        for part in &r[2..] {
            let (key, values) = part.split_once('=').ok_or("DECL6 part")?;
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
        (0..bot_sim::mech::MAX_WEAPONS).filter(|w| fired >> w & 1 == 0).for_each(|w| x.clear(w));
        x.charge_named |= d.x6().charge_named;
        *d.x6_mut() = x;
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
    Ok(())
}

/// The record of the `nth` declared physical attack: an active vibroblade, and the leg of a kick (Core pp.81, 196).
fn wire6_struck(s: &Snap, nth: usize, _attacker: &Mech) -> bot_sim::x6::PhysicalX6 {
    let mut x = bot_sim::x6::PhysicalX6::NONE;
    if let Some(kind) = s.meta.iter().filter(|r| r[0] == "PDECL").nth(nth).and_then(|r| r.get(3)) {
        x.leg = match kind.as_str() { "KickLeft" => 1, "KickRight" => 2, _ => 0 };
    }
    if let Some(r) = s.six.iter().find(|r| r[0] == "PDECL" && r[1] == nth.to_string()) {
        x.active = r[2] == "1";
        x.leg = u8::from(r[3] == "1") + 2 * u8::from(r[3] == "2");
    }
    x
}

// ---- the answers ----

/// The v6 part of a FIRE or PASS answer, in the form `Wire6.Answer` takes: BIN for an announced munition and for a gun fired
/// at a hex, SINGLE or `k` for every rotary gun, the kind as sixth part of XHEX, and the last field
/// `V6 k=eq:rate,...;l=eq:level,...;e=eq,...;q=facing`. A unit without new state gets main's line back as it is.
fn wire6_fire(s: &Snap, i: usize, d: &WeaponDeclaration, map: &[Option<u32>], reply: String) -> R<String> {
    let m = &s.units[i];
    if s.six.is_empty() || !bot_sim::fire6::settles(m) {
        return Ok(reply);
    }
    let eq = |w: usize| map.get(w).copied().flatten().map(|e| e.to_string()).ok_or_else(|| format!("MegaMek gave no equipment number for weapon {w}"));
    let bin_at = |bin: u8| -> R<String> {
        let loc = m.ammo.get(bin as usize).ok_or("unknown ammo bin")?.loc as usize;
        let slot = m.crits[loc].iter().position(|&c| c == CritSlot::Ammo(bin)).ok_or("unmapped ammo bin")?;
        Ok(format!("{loc}:{slot}"))
    };
    let fired = d.weapon_mask | d.secondary_weapon_mask;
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
        p.1 += ":0";
    }
    let mut six = vec![];
    for (key, list) in [("k", rates), ("l", levels)] {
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
    for (key, list) in pairs {
        out.extend([key, list]);
    }
    if !six.is_empty() {
        out.push(format!("V6 {}", six.join(";")));
    }
    Ok(out.join("\t"))
}

/// The last field of a MOVE answer: `V6 u=1;w=<1 lance, 2 spikes>`, or nothing. `c` and `f` (entries into buildings) are wave 2.
fn wire6_move(mv: &MoveCandidate) -> String {
    let x = *mv.x6();
    let mut parts = vec![];
    if x.unjam {
        parts.push("u=1".to_string());
    }
    if x.charge_weapon != 0 {
        parts.push(format!("w={}", x.charge_weapon));
    }
    if parts.is_empty() { String::new() } else { format!("\tV6 {}", parts.join(";")) }
}

/// The route of a quad's move with a lateral shift (Core p.238): Q forward left, W forward right, Z back left, X back right.
/// `None` for every other move. In `RunPath` a shift is a turn whose own bit of the second field is set; a backward one has
/// the next MP's bit too.
fn wire6_path(m: &Mech, mv: &MoveCandidate) -> Option<String> {
    if !m.is_quad() {
        return None;
    }
    let [raw, back, ..] = run_path_fields(mv)[..] else { return None };
    let code = |k: u32| raw >> (2 * k) & 3;
    let first = if mv.attempt_stand { 2 } else { 0 };
    if !(first..32).any(|k| code(k) >= 2 && back >> k & 1 == 1) {
        return None;
    }
    let mut s = if mv.attempt_stand { format!("S{}", turns(m.facing, (raw & 7) as u8 % 6)) } else { String::new() };
    for k in first..32 {
        let (marked, rear) = (back >> k & 1 == 1, back >> (k + 1) & 1 == 1);
        match (code(k), marked) {
            (1, backward) => s.push(if backward { 'B' } else { 'F' }),
            (2, false) => s.push('L'),
            (3, false) => s.push('R'),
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
            Question::Guidance(w) => wire6_place(&s.units[i], w).map(|p| format!("g{p}={v}")),
            Question::HeatOrder => Some(format!("o={v}")),
        };
        let Some(text) = text else { continue };
        match said.iter_mut().find(|x| x.0 == i) {
            Some(x) => x.1.push(text),
            None => said.push((i, vec![text])),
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
    if d.weapons == 0 && d.posture == 0 || !reversed && !(-1..=1).contains(&d.posture) {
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

    include!("wire27_checks.rs");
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
        Snap { kind: kind.into(), policy: "queen".into(), round: 1, quiet: 0, limit: None, actor: 0, b: Board::new_flat(8, 8), units, ids,
            meta: meta.iter().map(|r| fields(r)).collect(), six: six.iter().map(|r| fields(r)).collect() }
    }

    fn pair(make: fn(&mut MechX6)) -> Vec<Mech> {
        let (mut a, mut t) = (unit(make), unit(|_| {}));
        (t.team, t.pos) = (1, Coord::new(3, 3));
        a.pos = Coord::new(1, 1);
        vec![a, t]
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
        assert_eq!(wire6_struck(&s, 0, &s.units[0]), PhysicalX6::NONE);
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
        assert_eq!(wire6_struck(&s, 0, &s.units[0]), PhysicalX6 { active: true, ..PhysicalX6::NONE });
        for bad in ["DECL6\t7\tk=4:0:7", "DECL6\t7\tl=4:0:4", "DECL6\t7\tq=6", "DECL6\t7\tz=4:0", "DECL6\t9\tq=1", "XHEX\t7\t4:0\t1"] {
            assert!(wire6_declared(&snap("FIRE", pair(|_| {}), &[], &["WIRE6\t2", bad]), &mut [d], &mut []).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_bin_of_another_load_than_the_files_is_refused() {
        let mut m = unit(|_| {});
        m.crits[LOC_LA][2] = CritSlot::Ammo(0);
        m.num_ammo = m.num_ammo.max(1);
        m.ammo[0].munition = bot_sim::mech::Munition::ArtemisIv;
        // 128 + 20: Java's number of Artemis-capable missiles, not the simulator's.
        assert!(wire6_bins(&m, "4:2:148").is_ok());
        assert!(wire6_bins(&m, "4:2:135").is_err() && wire6_bins(&m, "4:2:244").is_err() && wire6_bins(&m, "4:0:148").is_err());
        m.ammo[0].munition = bot_sim::mech::Munition::Standard;
        assert_eq!(wire6_bins(&m, "4:2:150").is_ok(), !bot_sim::unit_file::admitted(Item::Narc));
        assert!(wire6_bins(&m, "4:2:148").is_err());
    }

    #[test]
    fn a_move_names_its_unjam_and_a_quad_its_shifts() {
        let mut mv = MoveCandidate { dest: Coord::new(1, 1), facing: 0, mode: MoveMode::Walk, hexes_moved: 0, mp_spent: 0, heat: 1,
            attempt_stand: false, end_prone: false, entered_water: false, run_path: Default::default(), boost: 0, x6: Default::default() };
        assert_eq!(wire6_move(&mv), "");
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
        assert_eq!(wire6_move(&mv), "\tV6 u=1;w=2");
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

    /// The private record of a declaration: main's bytes for a record of release 0.1.3, and a tail that brings the rates, the
    /// turret and the hex shot's bin and level back.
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
        let shot = bot_sim::fire_smoke::HexAttack { attacker: 0, w_idx: 1, hex: Coord::new(2, 2), secondary: false, twist: 0,
            x6: HexAttackX6 { bin: 1, shots: 0, level: 2 } };
        let e = Extras { hex: vec![shot], tree: false, standalone: false };
        let bytes = encode(c, &x, &e).unwrap();
        assert_eq!(bytes.len(), plain.len() + 8 + 2 + 2 * bot_sim::mech::MAX_WEAPONS + 6 + 3);
        assert_eq!(decode(c, &bytes), Ok((x, e)));
        assert!(decode(c, &bytes[..bytes.len() - 1]).is_err());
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
            table: bot_sim::combat::PhysTable::Full, x6: wire6_struck(&s, 0, &s.units[0]) };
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
        use bot_sim::unit_file::{new_items, parse, unrecorded, ADMITTED};
        assert_eq!(ADMITTED.len(), 48);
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
            assert!(unrecorded(&text, &m, ADMITTED).is_empty(), "{rel}");
            let actual = mtf::parse_mtf_file(root.join(rel), 0, 0).unwrap_or_else(|e| panic!("{rel}: {e}"));
            assert!(unrecorded(&text, &actual, ADMITTED).is_empty(), "{rel}");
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
        assert_eq!((files.len(), base, fixed, total), (4305, 2692, 2973, 3787));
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
