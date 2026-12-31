//! Core pp.196, 198-200, 202, 209. Links are designated before play. Never infer a network
//! from chassis names or proximity. The roster (including a forecast shooter and target) is
//! consulted once per pair, never once per candidate weapon, twist or ammunition type.
use crate::ecm6::{self, EcmFlags};
use crate::hex::Board;
use crate::mech::*;

pub const SLAVE: u8 = 1;
pub const MASTER: u8 = 2;
pub const IMPROVED: u8 = 3;
pub const BOOSTED_SLAVE: u8 = 4;
pub const BOOSTED_MASTER: u8 = 5;

fn master(k: u8) -> bool { matches!(k, MASTER | BOOSTED_MASTER) }

/// One physical computer, addressed by first critical. A company command Mek may
/// have up to three more masters controlling its own lances. A zero network means TAG only.
#[derive(Clone, Copy, Debug)]
pub struct Computer {
    pub kind: u8,
    pub loc: usize,
    pub slot: usize,
    pub off: bool,
    pub rear: bool,
}

impl Computer {
    fn size(self, superheavy: bool) -> usize {
        let slots: usize = match self.kind { MASTER => 5, BOOSTED_MASTER => 6, IMPROVED | BOOSTED_SLAVE => 2, _ => 1 };
        // Mek.addEquipment halves the occupied slots, rounding up, on superheavies.
        if superheavy { slots.div_ceil(2) } else { slots }
    }
}

/// Inventory for an offline scenario host. Select a computer explicitly, as in
/// the lobby. This never runs while importing ordinary, unlinked designs.
pub fn computers(mtf: &str) -> Vec<Computer> {
    let superheavy = mtf.lines().filter_map(|s| s.split_once(':'))
        .any(|(key, value)| key.trim().eq_ignore_ascii_case("mass") && value.trim().parse::<u16>().is_ok_and(|n| n > 100));
    let mut out = Vec::new();
    let (mut loc, mut slot, mut left) = (None, 0, 0);
    for line in mtf.lines().map(str::trim) {
        if line.starts_with('#') { continue; }
        if line.is_empty() || crate::mtf::location_header(line).is_some() {
            (loc, slot, left) = (crate::mtf::location_header(line), 0, 0);
            continue;
        }
        let Some(loc) = loc else { continue };
        let k = slot;
        slot += 1;
        if left > 0 { left -= 1; continue; }
        let (name, rear) = crate::mtf::clean_slot_token(line);
        let kind = match name.as_str() {
            "isc3slaveunit" | "clc3slaveunit" => SLAVE,
            "isc3masterunit" | "clc3masterunit" => MASTER,
            "isc3iunit" => IMPROVED,
            "isc3boostedsystemslaveunit" => BOOSTED_SLAVE,
            "isc3masterboostedsystemunit" => BOOSTED_MASTER,
            _ => continue,
        };
        let chip = Computer { kind, loc, slot: k, rear, off: false };
        left = chip.size(superheavy) - 1;
        out.push(chip);
    }
    out
}

/// Install into the actual slots (no extra critical, no new index for an existing weapon).
/// A hit to any slot of a master also disables its TAG. Network setup is explicit even
/// for a chassis with a single computer. Parent is a Mech id, not a roster index.
pub fn install(m: &mut Mech, network: u16, parent: Option<u8>, chip: Computer, local: bool) -> Result<(), &'static str> {
    let Computer { kind, loc, slot, off, rear } = chip;
    let size = chip.size(m.is_superheavy());
    if !(SLAVE..=BOOSTED_MASTER).contains(&kind) || loc >= 8 || slot >= 12 || slot + size > 12 ||
        !m.crits[loc][slot..slot + size].iter().all(|s| matches!(s, CritSlot::C3 | CritSlot::C3Slave)) {
        return Err("C3 computer does not match its critical slots");
    }
    if network == 0 && (!master(kind) || parent.is_some()) {
        return Err("unlinked C3 row must be a standalone master");
    }
    let next = m.x6().c3_local.iter().take_while(|&&k| k != 0).count();
    if local {
        if !master(kind) || !master(m.x6().c3_kind) || next == 3 || m.x6().c3_net != network || parent.is_some() {
            return Err("invalid local C3 master");
        }
    } else if m.x6().c3_kind != 0 || kind == IMPROVED && parent.is_some() || parent == Some(m.id) {
        return Err("duplicate or invalid C3 designation");
    }
    if master(kind) {
        let n = m.num_weapons;
        if n as usize >= MAX_WEAPONS { return Err("no room for C3 TAG"); }
        let end = slot + size;
        let hit = m.crit_hit[loc][slot..end].contains(&true);
        m.weapons[n as usize] = MountedWeapon { wtype: WeaponType::TAG, loc: loc as u8, rear_mounted: rear,
            destroyed: hit || m.internal[loc] == 0 || m.hull_breached(loc), ac_damaged: false,
            has_artemis_iv: false, artemis_v: false, has_apollo: false, loc2: None };
        if off { m.x6_mut().weap_off |= 1 << n; }
        m.num_weapons += 1;
        m.has_tag = true;
        m.crits[loc][slot..end].fill(CritSlot::Weapon(n));
    }
    let place = (12 * loc + slot) as u8;
    let cut = crate::stealth6::silences(m);
    let mut x = m.x6_mut();
    if local {
        x.c3_local[next] = kind;
        x.c3_local_slot[next] = place;
        x.c3_local_off[next] = off;
    } else {
        x.c3_net = network;
        x.c3_kind = kind;
        x.c3_parent = parent.map_or(0, |id| u16::from(id) + 1);
        x.c3_slot = place;
        x.c3_off = off;
        x.c3_cut = cut;
    }
    Ok(())
}

#[inline]
pub fn linked(m: &Mech) -> bool { m.x6().c3_net != 0 }

pub(crate) fn begin(m: &mut Mech) {
    if linked(m) {
        let cut = crate::stealth6::silences(m);
        if cut != m.x6().c3_cut { m.x6_mut().c3_cut = cut; }
    }
}

fn same(a: &Mech, b: &Mech) -> bool {
    a.team == b.team && a.x6().c3_net == b.x6().c3_net
}

pub mod mixed;
use mixed::distances;

/// Validate the complete pre-game roster. Live snapshots can omit destroyed units,
/// so missing masters there silence their dependants rather than rejecting the turn.
pub fn validate(units: &[Mech]) -> Result<(), &'static str> {
    check(units, false)
}

/// A GONE row can name a missing controller. Still enforce every observable
/// capacity, type and ancestry constraint. Never promote an orphan to root.
pub fn validate_snapshot(units: &[Mech]) -> Result<(), &'static str> {
    check(units, true)
}

fn check(units: &[Mech], snapshot: bool) -> Result<(), &'static str> {
    mixed::validate_links(units, &mixed::Network::default(), snapshot)
}

pub fn place(m: &Mech, port: u8) -> u8 {
    if port == 0 { m.x6().c3_slot } else { m.x6().c3_local_slot[usize::from(port - 1)] }
}

pub fn power(m: &mut Mech, port: u8, on: bool) {
    let at = usize::from(place(m, port));
    if port == 0 { m.x6_mut().c3_off = !on; }
    else { m.x6_mut().c3_local_off[usize::from(port - 1)] = !on; }
    if let CritSlot::Weapon(w) = m.crits[at / 12][at % 12] {
        m.x6_mut().weap_off = (m.x6().weap_off & !(1 << w)) | (u32::from(!on) << w);
    }
}

fn computer(m: &Mech, port: u8) -> Option<Computer> {
    let x = m.x6();
    let (kind, place, off) = if port != 0 {
        let i = usize::from(port - 1);
        (*x.c3_local.get(i)?, x.c3_local_slot[i], x.c3_local_off[i])
    }
        else { (x.c3_kind, x.c3_slot, x.c3_off) };
    if off || kind == 0 || !m.alive || m.shutdown || m.walk_on != 0 || x.c3_cut { return None; }
    let (loc, slot) = (place as usize / 12, place as usize % 12);
    let chip = Computer { kind, loc, slot, off, rear: false };
    let size = chip.size(m.is_superheavy());
    if loc >= 8 || slot + size > 12 || m.internal[loc] == 0 || m.hull_breached(loc) || m.leg_flooded(loc) ||
        m.crit_hit[loc][slot..slot + size].contains(&true) { return None; }
    Some(chip)
}

fn submerged(b: &Board, m: &Mech, c: Computer) -> bool {
    let water = crate::combat::water_under(b, m);
    water >= 2 || water == 1 && (m.prone || m.is_leg(c.loc))
}

/// High bytes of the pair answer are the closest clear and degraded LOS distances.
/// Zero means no gain. Core weapon ranges are all below 255. LOS between friends
/// is irrelevant. A target or intervening field alone cannot degrade the network.
pub(crate) fn sightings(b: &Board, units: &[Mech], a: &Mech, t: &Mech) -> u32 {
    distances(b, units, a, t, None)
}

/// Only the 0/2/4 range modifier changes. Minimum, maximum, weapon-specific
/// modifiers, target stealth and damage use the shooter's actual distance (p.198).
#[inline]
pub fn range(w: WeaponType, d: i32, wet: bool, indirect: bool, pair: EcmFlags) -> Option<i32> {
    let own = w.range_modifier_env(d, wet)?;
    if pair.0 < 256 || indirect { return Some(own); }
    Some(own - saving(d, pair, |r| crate::stealth6::band(w, r, wet)))
}

/// Brackets are zero-based. Never borrow the observing member's minimum range.
pub fn saving(d: i32, pair: EcmFlags, band: impl Fn(i32) -> i32) -> i32 {
    let gain = |r: u32| if r == 0 { 0 } else { (band(d) - band(r as i32)).max(0) };
    let clear = gain((pair.0 >> 8) & 255);
    let degraded = gain((pair.0 >> 16) & 255);
    (2 * clear).max(degraded)
}

/// Marginal expected damage this candidate eye adds to each friend's best direct
/// shot. Remove only its sighting, never its master link. No enemy policy or orders.
pub fn eye_value(b: &Board, units: &[Mech], i: usize, eye: &Mech) -> f32 {
    if !linked(eye) || computer(eye, 0).is_none() { return 0.0; }
    let mut moved = units.to_vec();
    moved[i] = *eye;
    let mut worth = 0.0;
    for a in moved.iter().filter(|a| same(a, eye) && a.id != eye.id && a.alive && !a.shutdown && !a.pilot_unconscious && a.walk_on == 0) {
        let mut best = [0.0f32; 2];
        for t in moved.iter().filter(|t| t.alive && t.team != a.team && t.walk_on == 0) {
            let los = crate::los::combat_los(b, a, t);
            if !los.has_los { continue; }
            let pair = ecm6::pair(b, &moved, a, t);
            let without = EcmFlags((pair.0 & 255) | distances(b, &moved, a, t, Some(eye.id)));
            for (score, flags) in best.iter_mut().zip([pair, without]) {
                let damage = crate::bot::best_salvo_vs_target_precomputed(b, a, t, 13, los, None, flags).0;
                *score = score.max(damage);
            }
        }
        worth += (best[0] - best[1]).max(0.0);
    }
    worth
}

/// Keep the old caller's ECM convention exactly for an unlinked attacker.
#[inline]
pub fn forecast(b: &Board, units: &[Mech], a: &Mech, t: &Mech, old: impl Into<EcmFlags>) -> EcmFlags {
    if linked(a) { ecm6::pair(b, units, a, t) } else { old.into() }
}
