//! Loadouts: what a side puts into its ammunition bins before the game (Core pp.37, 190), and which munition a bin may hold.
//!
//! A start file names a unit as `<design file>|<location>.<slot>=<munition>[/h],...`: the slot is the bin's critical slot,
//! counted from 0; `/h` is a half load. Without the suffix the record sheet stands.
use crate::mech::*;
use crate::combat::WeaponDeclaration;
use crate::ecm6::EcmFlags;
use crate::equipment_switches::{EquipmentSwitches, MUNITIONS};
use crate::fire_smoke::HexAttack;
use crate::x6::HexAttackX6;
use crate::fire6::Shot;
use crate::hex::{Board, Coord};
use crate::los::{Arc, LosResult};
use crate::rng::Rng;
use crate::fire6;
use crate::terrain6::Land;
/// Unlike slot-name lookup, a loadout knows the base required by E26.
/// A Clan bin in an edited pure IS file does not change the sheet's base.
fn legal(w: WeaponType, clan: bool, torpedo: bool, kind: Munition) -> bool {
    (kind != Munition::ArtemisV || clan) && crate::unit_file::legal(w, clan, torpedo, kind)
}
pub use crate::unit_file::bin_rounds as shots;

const LOCATIONS: [&str; 8] = ["HD", "CT", "LT", "RT", "LA", "RA", "LL", "RL"];

/// Word in a start file, place of the load in `WeaponType::loads` (`ANY` where the word does not say), munition.
const WORDS: &[(&str, u8, Munition)] = &[
    ("standard", ANY, Munition::Standard),
    ("inferno-iv", ANY, Munition::InfernoIv),
    ("smoke-iv", ANY, Munition::SmokeIv),
    ("homing", ANY, Munition::Homing),
    ("coolant", ANY, Munition::FluidCoolant),
    ("ap", ANY, Munition::ArmorPiercing),
    ("caseless", ANY, Munition::Caseless),
    ("flak", ANY, Munition::Flak),
    ("precision", ANY, Munition::Precision),
    ("cluster", 1, Munition::Cluster),
    ("inferno", ANY, Munition::Inferno),
    ("acid", ANY, Munition::Acid),
    ("semi-guided", ANY, Munition::SemiGuided),
    ("thunder", ANY, Munition::Thunder),
    ("thunder-iv", ANY, Munition::ThunderIv),
    ("thunder-augmented", ANY, Munition::ThunderAugmented),
    ("thunder-active", ANY, Munition::ThunderActive),
    ("thunder-inferno", ANY, Munition::ThunderInferno),
    ("thunder-vibrabomb", ANY, Munition::ThunderVibrabomb),
    ("artemis", ANY, Munition::ArtemisIv),
    ("artemis-v", ANY, Munition::ArtemisV),
    ("narc", ANY, Munition::NarcEquipped),
    ("narc-explosive", ANY, Munition::NarcExplosive),
    ("inarc-haywire", ANY, Munition::NarcHaywire),
    ("inarc-ecm", ANY, Munition::NarcEcm),
    ("inarc-nemesis", ANY, Munition::NarcNemesis),
    ("er", 1, Munition::Standard),
    ("he", 2, Munition::Standard),
    ("lrm", 0, Munition::Standard),
    ("lrm-semi-guided", 0, Munition::SemiGuided),
    ("lrm-artemis", 0, Munition::ArtemisIv),
    ("lrm-narc", 0, Munition::NarcEquipped),
    ("srm", 1, Munition::Standard),
    ("srm-inferno", 1, Munition::Inferno),
    ("srm-acid", 1, Munition::Acid),
    ("srm-artemis", 1, Munition::ArtemisIv),
    ("srm-narc", 1, Munition::NarcEquipped),
];
const ANY: u8 = u8::MAX;

/// Turn a public bin description into the same checked loadout used by the
/// scenario reader. Form 3 (torpedoes) is fixed by the design, like form 0.
pub fn wire_entry(loc: usize, slot: usize, form: u16, kind: Munition) -> Option<String> {
    let location = LOCATIONS.get(loc)?;
    let word = WORDS.iter().find(|&&(word, place, munition)| {
        munition == kind && match form {
            0 | 3 => place == ANY,
            1 => word.starts_with("lrm"),
            2 => word.starts_with("srm"),
            _ => false,
        }
    })?.0;
    Some(format!("{location}.{slot}={word}"))
}

// Core pp.182,186,192–194. Form lives in the launcher's weapon type.
// A slotless round has neither an ammunition count nor an explosion location.
const INTEGRAL: &[Munition] = &[
    Munition::Standard, Munition::Inferno, Munition::Acid, Munition::SemiGuided,
    Munition::NarcEquipped, Munition::ArtemisIv, Munition::ArtemisV,
    Munition::NarcExplosive, Munition::NarcEcm, Munition::NarcHaywire, Munition::NarcNemesis,
];
const _: () = assert!(INTEGRAL.len() <= 1 << (16 - crate::x6::INTEGRAL_SHIFT));

#[inline]
pub fn integral(m: &Mech, w: usize) -> Munition {
    INTEGRAL[usize::from(m.mount(w).flags >> crate::x6::INTEGRAL_SHIFT)]
}

pub fn load_integral(m: &mut Mech, w: usize, rounds: WeaponType, kind: Munition, clan: bool) -> Result<(), &'static str> {
    use crate::x6::INTEGRAL_SHIFT;
    let gun = m.weapons[w].wtype;
    if !crate::table6::one_shot(m, w) || gun != rounds && !gun.loads().contains(&rounds)
        || !legal(rounds, clan, crate::table6::is_torpedo(m, w), kind) {
        return Err("invalid integral round");
    }
    let index = INTEGRAL.iter().position(|&k| k == kind).ok_or("unsupported integral munition")?;
    m.weapons[w].wtype = rounds;
    let flags = m.mount(w).flags & ((1 << INTEGRAL_SHIFT) - 1);
    m.x6_mut().mounts[w].flags = flags | (index as u16) << INTEGRAL_SHIFT;
    crate::guidance::refresh(m, w);
    Ok(())
}

/// What a bin of `wtype` holds under this word: the type of its rounds. `None` if the weapon has no such load. An MML needs one
/// of the words that say LRM or SRM, an ATM and an LB-X autocannon take "standard" for the first of their loads.
fn rounds_of_word(wtype: WeaponType, word: &str, place: u8) -> Option<WeaponType> {
    let all = wtype.loads();
    let mml = is_mml(wtype);
    if mml != (word.starts_with("lrm") || word.starts_with("srm")) || matches!(word, "er" | "he") && !wtype.spec().is_atm
        || all.is_empty() && place != ANY {
        return None;
    }
    match (all.is_empty(), place) {
        (true, _) => Some(wtype),
        (false, ANY) => Some(all[0]),
        (false, k) => all.get(usize::from(k)).copied(),
    }
}

fn is_mml(w: WeaponType) -> bool {
    use WeaponType::*;
    matches!(w, MML3 | MML5 | MML7 | MML9 | MML3SRM | MML5SRM | MML7SRM | MML9SRM)
}

pub(crate) fn weapon_clan(m: &Mech, mixed: bool, w: WeaponType) -> bool {
    if mixed { w.spec().is_clan } else { m.is_clan }
}

/// Both MTF readers accept the historical Artemis-capable slot names without
/// going through the alternate-load chooser. Check E26 before linking an FCS.
pub(crate) fn finish_import(design: &str, m: &mut Mech, faults: &mut Vec<String>) {
    m.mixed_tech = is_mixed(design);
    for bin in &m.ammo[..m.num_ammo as usize] {
        if bin.munition == Munition::ArtemisV
            && (!bin.wtype.spec().is_clan || !weapon_clan(m, m.mixed_tech, bin.wtype))
        {
            faults.push("Artemis V ammunition needs a Clan launcher and a Clan or mixed sheet".into());
        }
    }
    crate::unit_file::normalize_narc_bins(design, m);
    crate::guidance::link(m, faults);
}

fn is_mixed(design: &str) -> bool {
    design.lines().filter_map(|l| l.split_once(':')).any(|(k, v)| {
        k.trim().eq_ignore_ascii_case("techbase") && v.to_lowercase().contains("mixed")
    })
}

/// `design file|loadout` of a start file, the loadout empty when there is none.
pub fn split_entry(entry: &str) -> (&str, &str) {
    entry.split_once('|').unwrap_or((entry, ""))
}

/// The unit of `design` (the text of its file) with `loadout`.
pub fn parse(sw: EquipmentSwitches, design: &str, loadout: &str, id: u8, team: u8) -> Result<Mech, String> {
    let mut m = crate::mtf::parse_mtf_str(design, id, team).map_err(|e| e.message)?;
    apply(sw, &mut m, is_mixed(design), loadout)?;
    Ok(m)
}

/// `apply` for a unit already read from `design`.
pub fn load(sw: EquipmentSwitches, m: &mut Mech, design: &str, loadout: &str) -> Result<(), String> {
    apply(sw, m, is_mixed(design), loadout)
}

/// What the units of `m`'s side and its enemies make useful.
pub fn side_of(mechs: &[Mech], team: u8) -> Side {
    let own = |ask: &dyn Fn(&Mech) -> bool| mechs.iter().any(|m| m.team == team && ask(m));
    let hurt = [ARMOR_KIND_BALLISTIC_REINFORCED, ARMOR_KIND_FERRO_LAMELLOR, ARMOR_KIND_REFLECTIVE, ARMOR_KIND_REACTIVE];
    Side {
        tag: own(&|m| m.has_tag),
        narc: own(&|m| m.weapons[..m.num_weapons as usize].iter().any(|w| crate::narc6::is_launcher(w.wtype))),
        special_armour: mechs.iter().any(|m| m.team != team && hurt.contains(&m.x6().armor_kind)),
    }
}

/// Loads the bins of a fresh unit. An error leaves nothing to play: a loadout is legal as a whole or refused.
pub fn apply(sw: EquipmentSwitches, m: &mut Mech, mixed: bool, loadout: &str) -> Result<(), String> {
    if loadout.is_empty() {
        return Ok(());
    }
    if !sw.on(MUNITIONS) {
        return Err("a loadout needs the switch MUNITIONS".into());
    }
    let mut done = 0u32;
    let mut launchers = 0u32;
    for entry in loadout.split(',') {
        let bad = |why: &str| format!("loadout entry {entry:?}: {why}");
        let (place, what) = entry.split_once('=').ok_or_else(|| bad("no '='"))?;
        let (loc, slot) = place.split_once('.').ok_or_else(|| bad("no slot"))?;
        let loc = LOCATIONS.iter().position(|l| *l == loc).ok_or_else(|| bad("unknown location"))?;
        let slot: usize = slot.parse().map_err(|_| bad("slot is no number"))?;
        let at = m.crits[loc][..m.crit_counts[loc] as usize].get(slot).copied();
        if let Some(CritSlot::Weapon(w)) = at {
            let w = usize::from(w);
            if launchers >> w & 1 != 0 { return Err(bad("launcher named twice")); }
            launchers |= 1 << w;
            let &(_, load, kind) = WORDS.iter().find(|x| x.0 == what).ok_or_else(|| bad("unknown integral munition"))?;
            let rounds = rounds_of_word(m.weapons[w].wtype, what, load).ok_or_else(|| bad("no such load"))?;
            load_integral(m, w, rounds, kind, weapon_clan(m, mixed, rounds)).map_err(bad)?;
            continue;
        }
        let Some(CritSlot::Ammo(i)) = at else {
            return Err(bad("no ammunition there"));
        };
        let i = i as usize;
        if done >> i & 1 == 1 {
            return Err(bad("bin named twice"));
        }
        done |= 1 << i;
        let (word, half_load) = what.strip_suffix("/h").map_or((what, false), |w| (w, true));
        if word.starts_with("thunder") && !sw.on(crate::equipment_switches::MINES) { return Err(bad("mines disabled")); }
        let &(_, load, munition) = WORDS.iter().find(|x| x.0 == word).ok_or_else(|| bad("unknown munition"))?;
        let b = m.ammo[i];
        let torpedoes = m.x6().torpedo_bins >> i & 1 == 1;
        let wtype = rounds_of_word(b.wtype, word, load).ok_or_else(|| bad("the weapon has no such load"))?;
        let thunder_iv = munition == Munition::ThunderIv && crate::arrow6::launcher(wtype) && !torpedoes
            && sw.on(crate::equipment_switches::MINES);
        if !thunder_iv && !legal(wtype, weapon_clan(m, mixed, wtype), torpedoes, munition) {
            return Err(bad("the weapon cannot use it"));
        }
        let per_ton = |w: WeaponType| u32::from(w.spec().ammo_per_ton.max(1));
        // A bin that the design file itself loads with another count of rounds is one of an autocannon, so of one ton.
        let filed = if shots(100, false, b.munition) == 100 { u32::from(b.shots) } else { per_ton(b.wtype) };
        let base = filed * per_ton(wtype) / per_ton(b.wtype);
        m.ammo[i] = AmmoBin { wtype, shots: shots(base as u16, half_load, munition), munition, ..b };
        if half_load {
            m.x6_mut().half_bins |= 1 << i;
        }
    }
    mixed_caseless(m)?;
    // Core p.197: without missiles of its own a fire control does nothing.
    for w in 0..m.num_weapons as usize {
        crate::guidance::refresh(m, w);
    }
    fire6::mark_mixed(m);
    m.settle_loads();
    m.count_ams_ammo();
    Ok(())
}

/// A gun that fires caseless rounds can fire nothing else (Core p.192), and the bins feed every gun of their type.
pub(crate) fn mixed_caseless(m: &Mech) -> Result<(), String> {
    let bins = &m.ammo[..m.num_ammo as usize];
    for b in bins.iter().filter(|b| b.munition == Munition::Caseless) {
        if bins.iter().any(|o| o.wtype == b.wtype && o.munition != Munition::Caseless) {
            return Err(format!("{}: caseless and other ammunition", b.wtype.spec().name));
        }
    }
    Ok(())
}

/// What makes some munitions useful at all.
#[derive(Clone, Copy, Debug, Default)]
pub struct Side {
    pub tag: bool,
    pub narc: bool,
    /// The enemy has armour that acid missiles hurt more.
    pub special_armour: bool,
}

/// The rates of the loadout draw (Q5a, reading A with both additions), in one place.
pub mod rates {
    /// Scenarios in which every bin stays as the record sheet says.
    pub const ALL_STANDARD: f32 = 0.5;
    pub const ONLY_BIN: f32 = 0.15;
    pub const FURTHER_BIN: f32 = 0.5;
    /// M-R4: half loads are played but not drawn.
    pub const HALF_LOAD: f32 = 0.0;
}

/// Whether the draw of one scenario touches the bins at all. Its own stream: the game's dice do not move.
pub fn scenario_draws(seed: u64) -> bool {
    Rng::new(seed ^ STREAM).next_f32() >= rates::ALL_STANDARD
}
const STREAM: u64 = 0x6c6f_6164_6f75_7421;

/// A random loadout of `m`, as the text for the start file; empty where nothing changes. Mirror games give both units of a
/// pair the same text. Stages that are off, and munitions that cannot help, are never drawn.
pub fn draw(sw: EquipmentSwitches, m: &Mech, design: &str, side: Side, seed: u64) -> String {
    let mut rng = Rng::new(seed ^ STREAM.rotate_left(17) ^ u64::from(m.id) << 56);
    let mixed = is_mixed(design);
    let bins = &m.ammo[..m.num_ammo as usize];
    let mut out: Vec<String> = vec![];
    let mut seen: Vec<WeaponType> = vec![];
    for (i, b) in bins.iter().enumerate() {
        let first = !seen.contains(&b.wtype);
        seen.push(b.wtype);
        let several = bins.iter().filter(|o| o.wtype == b.wtype).count() > 1;
        let rate = if first && !several { rates::ONLY_BIN } else if first { 0.0 } else { rates::FURTHER_BIN };
        let (change, half) = (rng.next_f32() < rate, rng.next_f32() < rates::HALF_LOAD);
        let torpedoes = m.x6().torpedo_bins >> i & 1 == 1;
        let choices: Vec<&str> = WORDS.iter().filter(|x| {
            let munition = x.2;
            let Some(wtype) = rounds_of_word(b.wtype, x.0, x.1) else { return false };
            (wtype, munition) != (b.wtype, b.munition) && x.0 != "standard" && sw.on(MUNITIONS) && !torpedoes
                && legal(wtype, weapon_clan(m, mixed, wtype), false, munition)
                && helps(m, b.wtype, munition, side)
                // Caseless rounds would have to fill every bin of the type.
                && (munition != Munition::Caseless || !several)
        }).map(|x| x.0).collect();
        // Drawn whether or not it is used, so that one bin's choice does not move the next bin's.
        let k = rng.gen_range(choices.len().max(1));
        let word = if change && !choices.is_empty() { Some(choices[k]) } else { None };
        if word.is_none() && !half {
            continue;
        }
        let loc = b.loc as usize;
        let Some(slot) = m.crits[loc].iter().position(|c| *c == CritSlot::Ammo(i as u8)) else { continue };
        let Some(word) = word.or_else(|| WORDS.iter().find(|x| x.2 == b.munition && rounds_of_word(b.wtype, x.0, x.1) == Some(b.wtype)).map(|x| x.0)) else { continue };
        out.push(format!("{}.{slot}={word}{}", LOCATIONS[loc], if half { "/h" } else { "" }));
    }
    out.join(",")
}

fn helps(m: &Mech, wtype: WeaponType, munition: Munition, side: Side) -> bool {
    let guns = || m.weapons[..m.num_weapons as usize].iter().filter(|w| w.wtype == wtype || w.wtype.loads().contains(&wtype));
    match munition {
        Munition::ArtemisIv => guns().any(|w| w.has_artemis_iv),
        Munition::ArtemisV => guns().any(|w| w.artemis_v),
        Munition::NarcEquipped => side.narc,
        Munition::SemiGuided => side.tag,
        // Explicit loads only. Keep random pre-game loads independent of minefield support.
        k if k.thunder() || k == Munition::ThunderIv => false,
        Munition::Acid => side.special_armour,
        _ => true,
    }
}

// Armour-piercing shells and caseless rounds (Core pp.191-192).

fn facing(loc: usize, rear: bool) -> usize {
    match (rear, loc) {
        (true, LOC_CT) => ARMOR_CTR,
        (true, LOC_LT) => ARMOR_LTR,
        (true, LOC_RT) => ARMOR_RTR,
        _ => loc,
    }
}

/// How a hit of this shot meets special armour.
pub fn hit_class(wtype: WeaponType, s: Option<&Shot>) -> crate::armour6::HitClass {
    crate::armour6::HitClass { ap: s.map_or(0, |s| s.ap as i8), acid: s.is_some_and(|s| s.munition == Munition::Acid), ..crate::armour6::HitClass::weapon(wtype) }
}

/// For the bots: these armours give no protection from armour-piercing shells and stop the extra check.
pub fn stops_ap(target: &Mech) -> bool {
    matches!(target.x6().armor_kind, ARMOR_KIND_ABA | ARMOR_KIND_BALLISTIC_REINFORCED | ARMOR_KIND_HARDENED)
}

/// The check of a shell that has damaged armour only. `before` is the target before the hit on `loc`; a location lost
/// earlier passes the hit on, a location this hit destroys ends the matter (E28).
pub fn ap_check(board: &Board, target: &mut Mech, before: &Mech, mut loc: usize, rear: bool, ap: i32, rng: &mut Rng) {
    if loc==crate::big_meks::CL && before.structure_at(loc)>0 {
        if before.structure_at(loc)==target.structure_at(loc) && before.leg_armor(loc)>target.leg_armor(loc)
            && crate::armour6::ap_check(before,loc,rear) {crate::big_meks::center_check(target,ap,rng);}
        return;
    }
    while before.structure_at(loc) == 0 {
        match inward_location(loc) {
            Some(l) => loc = l,
            None => return,
        }
    }
    let side = facing(loc, rear);
    if target.internal[loc] != before.internal[loc] || target.armor[side] >= before.armor[side] || !crate::armour6::ap_check(before, loc, rear)
        || crate::melee6::stops_piercing(before, loc, rear) {
        return;
    }
    // A casualty of the same phase keeps its record of hits, as in `apply_committed_hit`.
    let alive = std::mem::replace(&mut target.alive, true);
    crate::combat::roll_critical_check_mod(board, target, loc, ap, false, rng);
    target.alive &= alive;
}

fn caseless(s: Option<&Shot>) -> bool {
    s.is_some_and(|s| s.munition == Munition::Caseless)
}

/// F2-R1: the attack roll of a shot that cannot hit is made where the feed can break on it.
pub fn rolls_for_feed(s: Option<&Shot>) -> bool {
    caseless(s)
}

/// Caseless rounds on an attack roll of 2: the shot misses, the gun is useless for the rest of the game, and a critical
/// check strikes the gun's own slots from the top. No explosion, no harm to the MechWarrior; a 12 in a limb takes three
/// slots, not the limb (M-R6).
pub fn feed_breaks(m: &mut Mech, w: usize, s: Option<&Shot>, roll: i32, rng: &mut Rng) -> bool {
    if roll != 2 || !caseless(s) {
        return false;
    }
    m.x6_mut().mounts[w].flags |= MOUNT_FEED_BROKEN;
    // Core pp.90, 191-192, 205, 207. Unlike MASC this self-hit uses the
    // structure modifier. The feed is lost even if no slot is hit.
    let hits = match i32::from(rng.roll_2d6()) + crate::struct6::check_mod(m) {
        ..=7 => 0,
        8 | 9 => 1,
        10 | 11 => 2,
        _ => 3,
    };
    let x = m.weapons[w];
    for _ in 0..hits {
        // One slot takes two hits (Core p.183).
        let spare = x.wtype.spec().crit_slots == 1 && !m.weapons[w].ac_damaged;
        if !spare {
            let place = [Some(x.loc as usize), x.second_loc()].into_iter().flatten().find_map(|l| {
                (0..m.crit_counts[l] as usize).find(|&k| m.crits[l][k] == CritSlot::Weapon(w as u8) && !m.crit_hit[l][k]).map(|k| (l, k))
            });
            let Some((l, k)) = place else { break };
            m.crit_hit[l][k] = true;
        }
        if m.weapons[w].ac_damaged {
            m.weapons[w].destroyed = true;
        }
        m.weapons[w].ac_damaged = true;
    }
    true
}

// Inferno, acid and semi-guided missiles (Core pp.107, 192-193).

/// Heat of one inferno missile, on its target and in an exploding bin.
pub const INFERNO_HEAT: u8 = 2;
/// Missiles in one phase that light a hex, counted apart from heat (Core p.123).
const IGNITE_MISSILES: u8 = 4;
/// Most heat an exploding inferno bin gives its own unit.
const BIN_HEAT_CAP: u16 = 30;

/// Cluster modifier of semi-guided missiles: -1, or +2 at a tagged target, direct fire only (E30). `ecm` says whether a friend of
/// the shooter has hit the target with TAG this turn.
pub fn seeker(s: &Shot, indirect: bool, ecm: EcmFlags) -> i32 {
    match (s.munition == Munition::SemiGuided, ecm.tagged(), indirect) {
        (false, ..) => 0,
        (_, false, _) => -1,
        (_, true, false) => 2,
        (_, true, true) => 0,
    }
}

/// Terrain modifier and partial cover for semi-guided missiles at a tagged target. Direct: cover counts only from water and from
/// the building the target is in (p.193), and what the target's own hex adds falls by 2 (F2-R3: not the woods between). Indirect:
/// the +1 of indirect fire and kept cover are all that is left. `cleared`: what an active probe has taken off the points of the
/// target's hex already.
#[allow(clippy::too_many_arguments)]
pub fn guided_terrain(s: &Shot, board: &Board, target: &Mech, los: &LosResult, terrain: i32, cleared: i32, cover: bool, indirect: bool, ecm: EcmFlags) -> (i32, bool) {
    if s.munition != Munition::SemiGuided || !ecm.tagged() {
        return (terrain, cover);
    }
    if indirect {
        return (1 + i32::from(cover), cover);
    }
    let kept = cover && (!target.prone && crate::combat::water_under(board, target) == 1 || crate::bldsight6::half_hidden_unit(board, target));
    let own = i32::from(los.target_woods) - cleared + i32::from(kept) + crate::bldsight6::hidden_mod(board, target);
    (terrain - i32::from(cover && !kept) - own.min(2), kept)
}

fn acid_burns(target: &Mech) -> bool {
    matches!(target.x6().armor_kind, ARMOR_KIND_BALLISTIC_REINFORCED | ARMOR_KIND_FERRO_LAMELLOR | ARMOR_KIND_REFLECTIVE | ARMOR_KIND_REACTIVE)
}

/// Damage of one missile group on `loc`: an acid missile takes 3 points off the armours it eats while 3 are left.
pub fn missile_damage(s: Option<&Shot>, target: &Mech, loc: usize, rear: bool, group: u32) -> u32 {
    if !s.is_some_and(|s| s.munition == Munition::Acid) {
        return group;
    }
    // A lost location passes the hit on.
    let mut at = loc;
    while target.internal[at] == 0 {
        match inward_location(at) {
            Some(l) => at = l,
            None => return group,
        }
    }
    crate::armour6::acid_damage(target, at, rear)
}

pub fn burns(s: Option<&Shot>) -> bool {
    s.is_some_and(|s| s.munition == Munition::Inferno)
}

/// Core p.192 E29. Roll per missile only for partial cover or heat-dissipating armour.
pub fn burn(board: &Board, target: &mut Mech, hits: u8, cover: bool, arc: Arc, rng: &mut Rng) -> bool {
    let mut leg = false;
    let locate = cover || target.x6().armor_kind == ARMOR_KIND_HEAT_DISSIPATING;
    for _ in 0..hits {
        if locate {
            let (loc, rear, _) = crate::combat::roll_on_with_cover(board, target, arc, cover, rng);
            leg |= target.is_leg(loc);
            if cover && target.is_leg(loc) || crate::armour6::dissipates(target, loc, rear) {
                continue;
            }
        }
        if crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) {
            target.outside_heat = target.outside_heat.saturating_add(INFERNO_HEAT);
        } else {
            target.heat += i16::from(INFERNO_HEAT);
        }
    }
    leg
}

thread_local! {
    /// Inferno missiles that struck each hex in this Ranged Attack Phase.
    static HEXES: std::cell::RefCell<Vec<(Coord, u8)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn clear_hexes() {
    HEXES.with(|h| h.borrow_mut().clear());
}

pub fn strike_hex(hex: Coord, missiles: u8) {
    HEXES.with(|h| {
        let mut h = h.borrow_mut();
        match h.iter_mut().find(|x| x.0 == hex) {
            Some(x) => x.1 = x.1.saturating_add(missiles),
            None => h.push((hex, missiles)),
        }
    });
}

/// End of the phase: the hexes that enough missiles struck.
pub fn hexes_lit() -> Vec<Coord> {
    HEXES.with(|h| std::mem::take(&mut *h.borrow_mut())).into_iter().filter(|x| x.1 >= IGNITE_MISSILES).map(|x| x.0).collect()
}

/// The shot of a declared hex attack.
pub(crate) fn hex_shot(m: &Mech, a: &HexAttack) -> Option<Shot> {
    fire6::altered(m, a.w_idx, fire6::HexShot::declared(m, a.w_idx, a.x6().bin, a.x6().shots).bin)
}

/// The hex shot `a` fires inferno missiles (Core p.123).
pub fn burns_hex(m: &Mech, a: &HexAttack) -> bool {
    a.w_idx < m.num_weapons as usize && burns(hex_shot(m, a).as_ref())
}

/// Missiles that strike the hex.
pub fn hex_hits(m: &Mech, a: &HexAttack, rng: &mut Rng) -> u8 {
    let spec = hex_shot(m, a).map_or_else(|| m.weapons[a.w_idx].wtype.spec(), |s| s.spec);
    cluster_hits(spec.cluster_rack, i32::from(rng.roll_2d6()) + i32::from(spec.cluster_mod))
}

/// Chance of 0, 1, 2, 3 or at least 4 missiles in the hex after launchers with these racks and chances to hit.
fn strikes(shots: &[(u8, f32)]) -> [f32; 5] {
    const WAYS: [f32; 11] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0];
    let mut at = [1.0, 0.0, 0.0, 0.0, 0.0];
    for &(rack, p) in shots {
        let mut next = at.map(|x| x * (1.0 - p));
        for (k, ways) in WAYS.iter().enumerate() {
            let n = usize::from(cluster_hits(rack, k as i32 + 2));
            for (have, chance) in at.iter().enumerate() {
                next[(have + n).min(4)] += chance * p * ways / 36.0;
            }
        }
        at = next;
    }
    at
}

/// The bots' choice to light an enemy's hex with inferno missiles instead of firing them, or the launcher's other load, at a
/// 'Mech: the chance of a fire times the heat it gives while the enemy stays, less what the launchers give up. Fire that friends have
/// declared at the hex counts. `None` where it is not worth it. `spots`: the unit spots, +1 to its shots.
pub fn choose_hex(board: &Board, mechs: &[Mech], d: &WeaponDeclaration, made: &[HexAttack], spots: bool) -> Option<(WeaponDeclaration, Vec<HexAttack>)> {
    let i = d.attacker_idx;
    let m = &mechs[i];
    if !has_inferno_shot(m) || !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) || m.prone || d.secondary_target_idx.is_some() {
        return None;
    }
    let posture = d.posture();
    let limit = 12 - i32::from(spots);
    let fired = d.weapon_mask;
    let mut best: Option<(f32, WeaponDeclaration, Vec<HexAttack>)> = None;
    for e in mechs.iter().filter(|e| e.alive && e.team != m.team && board.in_bounds(e.pos)) {
        let hex = e.pos;
        if !crate::fire_smoke::lightable(board, hex) || mechs.iter().any(|f| f.alive && f.team == m.team && f.pos == hex) {
            continue;
        }
        let gain: f32 = mechs.iter().filter(|o| o.alive && o.team != m.team && o.pos == hex)
            .map(|o| f32::from(crate::fire_smoke::BURN_HEAT) * crate::fire_smoke::expected_stay(o)).sum();
        let chance = |u: &Mech, a: &HexAttack, spare: i32| {
            let rack = u.weapons[a.w_idx].wtype.spec().cluster_rack;
            crate::fire_smoke::hex_to_hit_in(board, mechs, u, a.w_idx, a.hex, a.twist, a.secondary).filter(|&tn| tn <= spare).map(|tn| (rack, crate::combat::prob_2d6(tn)))
        };
        let friends: Vec<(u8, f32)> = made.iter().filter(|a| a.hex == hex && burns_hex(&mechs[a.attacker], a))
            .filter_map(|a| chance(&mechs[a.attacker], a, 12)).collect();
        let before = strikes(&friends)[4];
        // Launchers with a live inferno load: chance to hit, what the weapon gives up, its heat if it was held.
        let mut open: Vec<(HexAttack, (u8, f32), f32)> = vec![];
        for w in (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)) {
            let kinds = fire6::munitions(m, w);
            if !kinds.contains(&Munition::Inferno) {
                continue;
            }
            let others = fired & !(1u32 << w) != 0;
            let bin = if kinds.len() > 1 { fire6::bin_of(m, w, Munition::Inferno).map_or(0, |b| b + 1) } else { 0 };
            let x6 = HexAttackX6 { bin, ignite:crate::area6::armed(m), ..Default::default() };
            let a = HexAttack { attacker: i, w_idx: w, hex, secondary: others, twist: posture, x6 };
            let Some(hit) = chance(m, &a, limit) else { continue };
            let cost = if fired >> w & 1 == 1 {
                let units = fire6::firing(mechs, i, w, d.bin[w]);
                crate::combat::weapon_to_hit_full(board, &units, i, d.target_idx, w, posture, false).map_or(0.0, |(tn, _, indirect)|
                    crate::combat::prob_2d6(tn) * fire6::expected(board, &units, &units[i], &units[d.target_idx], w, 0, indirect))
            } else {
                0.0
            };
            open.push((a, hit, cost));
        }
        open.sort_by(|a, b| (b.1.1 - 0.1 * b.2).total_cmp(&(a.1.1 - 0.1 * a.2)));
        for n in 1..=open.len() {
            let set = &open[..n];
            let bits = set.iter().fold(0u32, |b, x| b | 1 << x.0.w_idx);
            let rest = fired & !bits;
            let front = |c: Coord| crate::mek_turrets::front(m, d, c);
            if rest != 0 && front(hex) && !front(mechs[d.target_idx].pos) {
                continue;
            }
            let mut left = crate::spotter_plan::withdraw_weapons(*d, bits & fired);
            left.set_posture(posture);
            let mine: Vec<HexAttack> = set.iter().map(|x| HexAttack { secondary: rest != 0, ..x.0 }).collect();
            let added: i32 = set.iter().filter(|x| fired >> x.0.w_idx & 1 == 0).map(|x| i32::from(m.weapons[x.0.w_idx].wtype.spec().heat)).sum();
            if added > 0 && crate::heat6::end_heat(board, m, d) + added > heat_cap(m, crate::ac6::HEAT_CAP) || crate::phase_history::check_volley(m, &left, &mine).is_err() {
                continue;
            }
            let all: Vec<(u8, f32)> = friends.iter().copied().chain(set.iter().map(|x| x.1)).collect();
            let value = (strikes(&all)[4] - before) * gain - set.iter().map(|x| x.2).sum::<f32>();
            if value > 0.0 && best.as_ref().is_none_or(|b| value > b.0) {
                best = Some((value, left, mine));
            }
        }
    }
    best.map(|(_, left, mine)| (left, mine))
}

/// Heat that bin `b` gives its own unit when it explodes; no outside heat (Core p.192).
pub fn bin_heat(b: &AmmoBin) -> u8 {
    if b.munition == Munition::InfernoIv { return (b.shots * 10).min(BIN_HEAT_CAP) as u8; }
    if b.munition != Munition::Inferno {
        return 0;
    }
    (b.shots * u16::from(b.wtype.spec().cluster_rack) * u16::from(INFERNO_HEAT)).min(BIN_HEAT_CAP) as u8
}

/// Inferno ammunition in a live bin or integral to a one-shot launcher.
pub fn has_inferno_shot(m: &Mech) -> bool {
    live_inferno(m) || !m.x6_empty() && (0..m.num_weapons as usize).any(|w| integral(m, w) == Munition::Inferno)
}

pub fn live_inferno(m: &Mech) -> bool {
    m.ammo[..m.num_ammo as usize].iter().any(|b| matches!(b.munition, Munition::Inferno | Munition::InfernoIv) && !b.destroyed && b.shots > 0)
}

/// Inferno Ammo Explosion Table (Core p.192).
pub const fn inferno_tn(heat: i16) -> Option<u8> {
    match heat {
        28.. => Some(12),
        23.. => Some(10),
        19.. => Some(8),
        14.. => Some(6),
        10.. => Some(4),
        _ => None,
    }
}

/// The inferno bins' own Avoid Roll, after the shutdown roll and before the ordinary one (F2-R4). `before_heat` and `both` as in
/// `combat::heat_ammo_roll`.
pub(crate) fn inferno_rolls(land: &mut Land, mechs: &mut [Mech], i: usize, before_heat: i16, both: bool, rng: &mut Rng) {
    let m = &mechs[i];
    if !m.alive || !live_inferno(m) {
        return;
    }
    let Some(tn) = inferno_tn(m.heat).filter(|tn| Some(*tn) != inferno_tn(before_heat)) else { return };
    if rng.roll_2d6() >= m.weather.avoid(tn) {
        return;
    }
    // The bin with the most damage a round, then the most rounds, as the ordinary roll picks.
    let mut best: Option<(u32, u16, usize)> = None;
    for k in crate::combat::heat_ammo_order(m) {
        let b = &m.ammo[k];
        if !matches!(b.munition, Munition::Inferno | Munition::InfernoIv) || b.destroyed || b.shots == 0 {
            continue;
        }
        let rack = fire6::explosion_per_shot(b);
        if best.is_none_or(|x| (rack, b.shots) > (x.0, x.1)) {
            best = Some((rack, b.shots, k));
        }
    }
    if let Some((.., k)) = best {
        crate::combat::heat_explosion(land, mechs, i, k, both, rng);
    }
}

/// The heat of an inferno bin that exploded in the Heat Phase acts at once: shutdown and explosion rolls again where it
/// passes a further threshold (Core p.107). `held`: `bin_heat` before the explosion.
pub(crate) fn own_heat_acts(land: &mut Land, mechs: &mut [Mech], i: usize, held: u8, both: bool, rng: &mut Rng) {
    let m = &mut mechs[i];
    let own = m.x6().bin_heat.saturating_sub(held);
    if own == 0 {
        return;
    }
    m.x6_mut().bin_heat = held;
    let old = m.heat;
    m.heat += i16::from(own);
    if !m.alive {
        return;
    }
    let tn = crate::combat::shutdown_tn(m.heat);
    if let Some(tn) = tn.filter(|_| !m.shutdown && tn != crate::combat::shutdown_tn(old)) {
        m.shutdown = tn >= 99 || m.pilot_unconscious || rng.roll_2d6() < m.weather.avoid(tn);
    }
    inferno_rolls(land, mechs, i, old, both, rng);
    if both && mechs[i].alive {
        crate::combat::heat_ammo_roll(land, mechs, i, old, true, rng);
    }
}

/// Expected worth of `hits` missiles that deal `each`, in points of damage. Heat counts up to the 15 points a turn, a point
/// for half a point of damage on a cool target and a full one near shutdown.
pub fn worth(s: &Shot, target: &Mech, hits: f32, each: f32) -> f32 {
    match s.munition {
        Munition::Inferno => {
            if crate::armour6::fireproof(target) { return 0.0; }
            let room = f32::from(crate::fire_smoke::outside_room(target).saturating_sub(target.outside_heat));
            let warm = (f32::from(target.heat.max(0)) + f32::from(target.movement_heat) + f32::from(target.x6().bin_heat)) / 14.0;
            (hits * f32::from(INFERNO_HEAT)).min(room) * (0.5 + 0.5 * warm.min(1.0))
        }
        Munition::Acid if acid_burns(target) => hits * 3.0,
        _ => hits * each,
    }
}

/// The target as the next inferno launcher of the side should see it: with the heat that this volley and the side's public
/// declarations already promise.
pub fn with_promised_heat(mechs: &[Mech], d: &WeaponDeclaration, t: usize) -> Mech {
    let mut target = mechs[t];
    let team = mechs[d.attacker_idx].team;
    let made = crate::alternating_turns::declared();
    let mut heat = 0.0;
    for x in made.iter().filter(|x| x.attacker_idx != d.attacker_idx && mechs[x.attacker_idx].team == team).chain([d]) {
        let a = &mechs[x.attacker_idx];
        if !has_inferno_shot(a) {
            continue;
        }
        for w in 0..a.num_weapons as usize {
            let aimed = if x.weapon_mask >> w & 1 == 1 { Some(x.target_idx) }
                else if x.secondary_weapon_mask >> w & 1 == 1 { x.secondary_for(w) } else { None };
            if aimed == Some(t) && fire6::munition(a, w, x.bin[w]) == Munition::Inferno {
                // Three shots in five hit.
                heat += 0.6 * f32::from(INFERNO_HEAT) * expected_cluster_hits(a.weapons[w].wtype.spec().cluster_rack, 0);
            }
        }
    }
    target.outside_heat = target.outside_heat.saturating_add(heat as u8);
    target
}

/// Core pp.72, 190-193. Price the open bins of a bot's volley, leaving explicit choices
/// alone. Use the chosen MML form and the heat already promised to each target. Ties
/// keep the normal drain order. Narc pods and Nemesis diversions are planned next.
pub(crate) fn plan_loads(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration) {
    let i = d.attacker_idx;
    let shooter = &mechs[i];
    let alternate = |kind: Munition| matches!(kind, Munition::ArmorPiercing | Munition::Precision | Munition::Flak
        | Munition::Caseless | Munition::Inferno | Munition::Acid | Munition::SemiGuided);
    if !shooter.ammo[..shooter.num_ammo as usize].iter().any(|b| alternate(b.munition)) { return; }
    let loaded = crate::loads::switched(mechs, i, d.other_load);
    let a = &loaded[i];
    let fired = d.weapon_mask | d.secondary_weapon_mask;
    let mut used = fire6::Volley::default();
    let mut pending = *d;
    pending.weapon_mask = 0;
    pending.secondary_weapon_mask = 0;
    for w in 0..a.num_weapons as usize {
        let bit = 1 << w;
        if fired & bit == 0 || !crate::table6::draws_ammo(a, w) { continue; }
        let kinds = fire6::munitions(a, w);
        if d.bin[w] == crate::combat::BIN_AUTO && kinds.len() > 1 && kinds.iter().any(|&kind| alternate(kind)) {
            let (t, second) = fire6::aimed_at(&loaded, d, w);
            let target = with_promised_heat(&loaded, &pending, t);
            let mut best = -1.0;
            for kind in kinds {
                let Some(bin) = fire6::bin_of(a, w, kind) else { continue };
                if used.free(a, w, bin) == 0 { continue; }
                let view = fire6::firing(&loaded, i, w, bin);
                let Some((tn, cover, indirect)) = crate::combat::weapon_to_hit_full(board, &view, i, t, w, d.posture(), second) else { continue };
                if d.aim[w] != crate::combat::AIM_NONE && !matches!(crate::combat::declared_aim(
                    board, &view[i], &target, w, d.aim[w], 1, tn, cover, indirect), crate::combat::AimedShot::At(..)) { continue; }
                let value = crate::combat::prob_2d6(tn) * fire6::expected(board, &view, &view[i], &target, w, 0, indirect);
                if value > best {
                    best = value;
                    d.bin[w] = bin;
                }
            }
        }
        used.take(a, w, d.bin[w], crate::ac6::shots(a, w, d).into());
        pending.bin[w] = d.bin[w];
        pending.weapon_mask |= d.weapon_mask & bit;
        pending.secondary_weapon_mask |= d.secondary_weapon_mask & bit;
    }
}

/// The planners' heat cap for a unit with live inferno bins, which can explode from heat 10 (MegaMek's bots stop at 9
/// instead of 13).
pub fn heat_cap(m: &Mech, cap: i32) -> i32 {
    if live_inferno(m) { cap - 4 } else { cap }
}
