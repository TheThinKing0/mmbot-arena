//! Mek-only electromagnetic weapons. See TSEMPHandler, TaserEffects.MEK,
//! Entity.newRound and HeatResolver in the patched game.
use crate::combat::{apply_internal_explosion, prob_2d6};
use crate::hex::Board;
use crate::mech::*;
use crate::rng::Rng;
use crate::x6::{MOUNT_RECHARGING, MOUNT_SPENT};
use WeaponType::{MekTaser, Tsemp, TsempOneShot, TsempRepeating};

#[cfg(test)]
#[path = "mek_c_checks.rs"]
mod checks;

/// The parser and bridge agree on this process-wide setting. With 0 old files
/// keep the old refusal text.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::mek_groups::on("BOT_MEKS_C"))
}

pub const fn tsemp(w: WeaponType) -> bool {
    matches!(w, Tsemp | TsempOneShot | TsempRepeating)
}

pub(crate) const fn row(w: WeaponType) -> WeaponSpec {
    let mut s = match w {
        MekTaser => {
            let mut gun = base_spec("Mek Taser", WeaponClass::Ballistic, 6, 1, 0, 1, 2, 4, 3);
            gun.to_hit_mod = 1;
            gun.uses_ammo = true;
            gun.ammo_per_ton = 5;
            gun
        }
        Tsemp | TsempOneShot | TsempRepeating => {
            let (name, slots) = match w {
                TsempOneShot => ("TSEMP One-Shot", 3),
                TsempRepeating => ("TSEMP Repeating Cannon", 7),
                _ => ("TSEMP Cannon", 5),
            };
            let mut gun = base_spec(name, WeaponClass::Energy, 10, 0, 0, 5, 10, 15, slots);
            gun.one_shot = matches!(w, TsempOneShot);
            gun
        }
        _ => panic!("unexpected electromagnetic weapon"),
    };
    // CoreRulesExplosions uses twice the occupied slots (Core p.96).
    s.explosive = true;
    s
}

pub fn armed(m: &Mech) -> bool {
    m.weapons[..m.num_weapons as usize].iter().any(|g| tsemp(g.wtype) || g.wtype == MekTaser)
}

/// The three spare bytes in the X6 record hold the v1 status word and
/// patchwork mask. A panel's remaining points live in its own critical slot.
/// Bits 0..1 effect, 2 fired, 3..5 hits (only four prior hits matter),
/// 6..7 lock, 8..9 interference turns (each of the two has a third bit in `mek_c2`, for the four turns of an IndustrialMek), 10..11 penalty, 12 RISC override.
/// For Mek targets the +2 penalty always carries heat, BA's +1 never does.
/// Bits 13..15 record the drone OS, chain drape and modular protection.
pub const OVERRIDE: u16 = 1 << 12;
pub const DRONE: u16 = 1 << 13;
pub const DRAPE: u16 = 1 << 14;
pub const PLATES: u16 = 1 << 15;

#[derive(Default, Copy, Clone)]
pub struct Status {
    pub tsemp_effect: u8,
    pub tsemp_fired: bool,
    pub tsemp_hits: u8,
    pub taser_lock: u8,
    pub taser_turns: u8,
    pub taser_penalty: u8,
    pub taser_heat: bool,
}

impl MechX6 {
    #[inline]
    pub fn status(&self) -> Status {
        let (bits, high) = (self.mek_c1, self.mek_c2);
        Status {
            tsemp_effect: (bits & 3) as u8,
            tsemp_fired: bits & 4 != 0,
            tsemp_hits: ((bits >> 3) & 7) as u8,
            taser_lock: ((bits >> 6) & 3) as u8 | (high & 1) << 2,
            taser_turns: ((bits >> 8) & 3) as u8 | (high & 2) << 1,
            taser_penalty: ((bits >> 10) & 3) as u8,
            taser_heat: (bits >> 10) & 3 == 2,
        }
    }

    pub fn set_status(&mut self, s: Status) {
        self.mek_c1 = (self.mek_c1 & (OVERRIDE | DRONE | DRAPE | PLATES)) | u16::from(s.tsemp_effect)
            | (u16::from(s.tsemp_fired) << 2) | (u16::from(s.tsemp_hits.min(4)) << 3)
            | (u16::from(s.taser_lock & 3) << 6) | (u16::from(s.taser_turns & 3) << 8)
            | (u16::from(s.taser_penalty) << 10);
        self.mek_c2 = self.mek_c2 & crate::mek_group_d::COOLANT | s.taser_lock >> 2 & 1 | (s.taser_turns >> 2 & 1) << 1;
    }

    pub fn drone_os(&self) -> bool { self.mek_c1 & DRONE != 0 }
    pub fn drape(&self) -> bool { self.mek_c1 & DRAPE != 0 }
}

pub fn locked(m: &Mech) -> bool {
    m.x6().status().tsemp_effect == 2 || m.x6().status().taser_lock > 0
}

pub fn disrupted(m: &Mech) -> bool {
    locked(m) || m.x6().status().tsemp_effect != 0 || m.x6().status().taser_turns != 0
}

#[inline]
pub fn fire_mod(m: &Mech) -> i32 {
    i32::from(m.x6().status().taser_penalty) + 2 * i32::from(m.x6().status().tsemp_effect == 1)
}

/// Called even on a miss. Only the repeating version can fail on the attack roll.
pub fn fired(board: &Board, m: &mut Mech, w: usize, roll: i32, rng: &mut Rng) -> bool {
    let gun = m.weapons[w];
    {
        let mut x = m.x6().status();
        x.tsemp_fired = true;
        x.tsemp_effect = x.tsemp_effect.max(1);
        let mut record = m.x6_mut();
        record.set_status(x);
        record.mounts[w].flags |= MOUNT_SPENT;
    }
    if gun.wtype != TsempRepeating || roll != 2 {
        return false;
    }
    burst(board, m, w, rng);
    true
}

fn burst(board: &Board, m: &mut Mech, w: usize, rng: &mut Rng) {
    let loc = m.weapons[w].loc as usize;
    m.weapons[w].destroyed = true;
    for (k, &slot) in m.crits[loc].iter().enumerate() {
        if slot == CritSlot::Weapon(w as u8) {
            m.crit_hit[loc][k] = true;
        }
    }
    apply_internal_explosion(board, m, loc, crate::table6::blast(m, w), false, rng);
}

/// TSEMPHandler: earlier hits, a heavy target, an internal combustion engine, and an IndustrialMek's own two numbers, both
/// one below those of a BattleMek.
fn pulse_bonus(m: &Mech) -> i32 {
    let x = m.x6();
    i32::from(x.status().tsemp_hits.min(4)) - 2 * i32::from(m.tonnage >= 100)
        + i32::from(x.industrial()) - i32::from(x.drive() == crate::industrial::ICE)
}

fn pulse_roll(m: &mut Mech, dice: u8) {
    let roll = i32::from(dice) + pulse_bonus(m);
    let immune = m.tonnage >= 200;
    let mut x = m.x6().status();
    x.tsemp_hits = x.tsemp_hits.saturating_add(1);
    if !immune && roll >= 7 {
        x.tsemp_effect = x.tsemp_effect.max(if roll >= 9 { 2 } else { 1 });
    }
    m.x6_mut().set_status(x);
    if locked(m) { m.shutdown = true; }
}

pub fn pulse(m: &mut Mech, rng: &mut Rng) {
    let dice = if m.tonnage >= 200 { 0 } else { rng.roll_2d6() };
    pulse_roll(m, dice);
}

/// Read before the damage, including a last rear pip (Core pp.201-202).
pub fn protection(m: &Mech, loc: usize, rear: bool) -> u8 {
    let (pips, kind) = crate::armour6::struck(m, loc, rear);
    if pips == 0 { 0 } else { kind }
}

fn taser_bonus(kind: u8) -> Option<i32> {
    match kind {
        ARMOR_KIND_ABA | ARMOR_KIND_REACTIVE | ARMOR_KIND_HARDENED | ARMOR_KIND_FERRO_LAMELLOR => None,
        ARMOR_KIND_REFLECTIVE => Some(2),
        ARMOR_KIND_IMPACT_RESISTANT => Some(1),
        _ => Some(0),
    }
}

/// TaserEffects.MEK: the roll that shuts a Mek down, and the turns that either effect lasts.
fn taser_numbers(m: &Mech) -> (i32, u8) {
    if m.x6().industrial() { (8, 4) } else { (11, 3) }
}

fn taser_roll(m: &mut Mech, roll: i32) {
    let mut x = m.x6().status();
    let (need, turns) = taser_numbers(m);
    if roll >= need {
        m.shutdown = true;
        x.taser_lock = turns;
    } else {
        x.taser_turns = turns;
        x.taser_penalty = 2;
        x.taser_heat = true;
    }
    m.x6_mut().set_status(x);
}

pub fn taser(m: &mut Mech, kind: u8, rng: &mut Rng) {
    if let Some(bonus) = taser_bonus(kind) {
        taser_roll(m, i32::from(rng.roll_2d6()) + bonus);
    }
}

/// Entity.newRound removes a startup lock, not the shutdown itself. A heat
/// phase must still restart the Mek. Standard cannon recharge is per mount.
pub fn next_round(m: &mut Mech) {
    if m.x6_empty() { return; }
    let s = m.x6().status();
    let active = s.tsemp_fired || s.tsemp_hits != 0;
    if active || disrupted(m) {
        let mut x = s;
        if x.tsemp_effect == 2 || !active { x.tsemp_effect = 0; }
        x.tsemp_hits = 0;
        x.tsemp_fired = false;
        x.taser_lock = x.taser_lock.saturating_sub(1);
        x.taser_turns = x.taser_turns.saturating_sub(1);
        if x.taser_turns == 0 {
            x.taser_penalty = 0;
            x.taser_heat = false;
        }
        m.x6_mut().set_status(x);
    }
    for w in 0..m.num_weapons as usize {
        let flags = m.mount(w).flags;
        if flags & MOUNT_SPENT == 0 { continue; }
        match m.weapons[w].wtype {
            Tsemp if flags & MOUNT_RECHARGING == 0 => m.x6_mut().mounts[w].flags |= MOUNT_RECHARGING,
            Tsemp | TsempRepeating => m.x6_mut().mounts[w].flags &= !(MOUNT_RECHARGING | MOUNT_SPENT),
            _ => {}
        }
    }
}

/// Untuned damage equivalents for the shared salvo evaluator. Estimate lost
/// attacks from the actual target's available fire, with less value for a
/// refresh. The normal heat and ammunition prices are applied by the caller.
pub fn on_hit(w: WeaponType, a: &Mech, t: &Mech) -> Option<f32> {
    if !tsemp(w) && w != MekTaser { return None; }
    let fire = |m: &Mech| (0..m.num_weapons as usize).filter(|&i| m.weapon_ready(i))
        .map(|i| m.weapons[i].wtype.expected_damage_on_hit()).sum::<f32>().min(50.0);
    let denial = if t.shutdown { 0.0 } else { 5.0 + fire(t) * 0.5 };
    if w == MekTaser {
        if t.tonnage > 100 { return Some(0.0); }
        let (need, lasts) = taser_numbers(t);
        let mut effect = 0.0;
        let mut count = 0;
        for loc in 0..8 {
            if t.internal[loc] == 0 { continue; }
            count += 1;
            if let Some(b) = taser_bonus(protection(t, loc, false)) {
                let p = prob_2d6(need - b);
                let turns = f32::from(lasts.saturating_sub(t.x6().status().taser_turns));
                effect += f32::from(lasts) * p * denial + (1.0 - p) * turns * (0.25 * denial + 1.5);
            }
        }
        return Some(1.0 + effect / count.max(1) as f32);
    }
    let p = prob_2d6(9 - pulse_bonus(t));
    let interference = prob_2d6(7 - pulse_bonus(t)) - p;
    let feedback = if a.x6().status().tsemp_effect == 0 { 0.08 * fire(a) } else { 0.0 };
    let risk = if w == TsempRepeating { 14.0 / 36.0 } else { 0.0 };
    Some((denial * (p + 0.3 * interference) - feedback - risk).max(0.0))
}

pub fn nova_heat(m: &Mech) -> i32 {
    if m.x6().ecm_kind == ECM_NOVA && crate::ecm6::suite_works(m) { 2 } else { 0 }
}

/// HeatResolver charges an active Nova two heat. Price the next turn's
/// coverage and probe relief against crossing heat penalties. No network
/// benefit is assumed for the independent suites accepted by this reader.
pub fn nova_value(board: &Board, ms: &[Mech], i: usize, v: u8) -> f32 {
    use crate::steps6::Question;
    if v == 0 { return 0.0; }
    let mut m = ms[i];
    let bit = if m.probe_in_suite { crate::ecm6::SYS_WATCHDOG } else { SYS_ECM };
    Question::System(bit).set(&mut m, 1);
    let escort = crate::ecm6::cover_value(board, ms, i, &m);
    let mut probe = 0.0_f32;
    let mut jams = 0.0_f32;
    for e in ms.iter().filter(|e| e.alive && e.team != m.team && !e.shutdown && e.walk_on == 0) {
        if m.pos.distance(e.pos) <= crate::probe::range(&m)
            && (m.obscured == 1 || board.get(e.pos).haze != 0) {
            probe = 2.0;
        }
        if crate::ecm6::reaches_unit(board, &m, e.team, &m) {
            let guided = e.weapons[..e.num_weapons as usize].iter()
                .filter(|g| !g.destroyed && (g.has_artemis_iv || g.artemis_v || g.wtype.spec().is_atm))
                .count();
            jams = jams.max(guided as f32);
        }
    }
    let heat = m.heat;
    m.heat += 2;
    let hot = m.heat_mp_penalty() as i32 + m.heat_fire_mod();
    m.heat = heat;
    let cost = hot - m.heat_mp_penalty() as i32 - m.heat_fire_mod();
    escort + probe + jams + 0.25 - cost as f32 * 2.0 - (heat.max(0) as f32 * 0.08)
}

/// Entity.hasModularArmor and Mek.hasChainDrape each charge once per Mek.
#[inline]
pub fn modular(m: &Mech) -> bool {
    m.x6().mek_c1 & PLATES != 0
}

#[inline]
pub fn walk_loss(m: &Mech) -> i32 {
    i32::from(modular(m)) + i32::from(m.x6().drape())
}

/// Modular(face * 11 + pips). The face is retained even at zero so a
/// later snapshot cannot refill an exhausted plate or move it to the rear.
pub fn panel_slot(face: usize, pips: u8) -> CritSlot {
    CritSlot::Modular(face as u8 * 11 + pips)
}

fn panel(m: &Mech, face: usize) -> Option<(usize, usize, u8)> {
    let loc = if face >= ARMOR_CTR { face - ARMOR_CTR + LOC_CT } else { face };
    m.crits[loc].iter().enumerate().find_map(|(k, c)| match *c {
        CritSlot::Modular(n) if usize::from(n / 11) == face => Some((loc, k, n % 11)),
        _ => None,
    })
}

/// The facing had a plate, and its slot or its whole location is gone.
pub fn plate_lost(m: &Mech, face: usize) -> bool {
    panel(m, face).is_some_and(|(loc, k, _)| m.crit_hit[loc][k] || m.internal[loc] == 0)
}

pub fn remaining(m: &Mech, face: usize) -> u8 {
    if !modular(m) { return 0; }
    panel(m, face).map_or(0, |(_, _, n)| n)
}

pub fn set_panel(m: &mut Mech, face: usize, pips: u8) {
    if let Some((loc, k, _)) = panel(m, face) {
        m.crits[loc][k] = panel_slot(face, pips);
        if pips == 0 {
            m.crit_hit[loc][k] = true;
            if !m.crits.iter().flatten().any(|c| matches!(c, CritSlot::Modular(n) if n % 11 != 0)) {
                m.x6_mut().mek_c1 &= !PLATES;
            }
        }
    }
}

/// TWDamageManager counts absorption for the damage PSR. Standard sheets
/// count the whole shot up front. Special sheets count each layer here.
pub fn absorb(m: &mut Mech, face: usize, damage: u32) -> u32 {
    let n = remaining(m, face);
    let taken = damage.min(u32::from(n));
    if taken != 0 {
        set_panel(m, face, n - taken as u8);
        crate::struct6::tally(m, taken);
    }
    damage - taken
}

const LOCATIONS: [&str; 8] = ["hd", "ct", "lt", "rt", "la", "ra", "ll", "rl"];

/// Import only ordinary and endo-steel donor sections with matching legs.
/// Refuse mixed jet thrust instead of treating a fraction as a whole jet.
pub fn donors(m: &mut Mech, head: &std::collections::HashMap<String, String>) -> Result<(), &'static str> {
    let mut parts = [("", 0u8); 8];
    for (loc, name) in LOCATIONS.iter().enumerate() {
        let entry = head.get(&format!("{name} structure")).ok_or("missing donor section")?;
        let (kind, tons) = entry.rsplit_once(':').unwrap_or((&head["structure"], entry.as_str()));
        let tons = tons.parse::<u8>().map_err(|_| "invalid donor tonnage")?;
        if !(10..=100).contains(&tons) || tons % 5 != 0 || !matches!(kind.to_ascii_lowercase().as_str(),
            "standard" | "is standard" | "clan standard" | "is endo steel" | "clan endo steel") {
            return Err("unsupported donor section");
        }
        parts[loc] = (kind, tons);
        m.internal[loc] = internal_structure_for_tonnage(tons)[loc];
    }
    if parts[LOC_CT].1 != m.tonnage || parts[LOC_LL] != parts[LOC_RL] ||
        m.base_jump != 0 && parts.iter().any(|p| p.1 != m.tonnage) {
        return Err("mismatched legs, centre torso or jump jets");
    }
    m.max_internal = m.internal;
    Ok(())
}

/// The stock mixed sheets combine standard protection with one special type.
/// A rear torso uses the same material as its front.
pub fn patchwork(m: &mut Mech, head: &std::collections::HashMap<String, String>) -> Result<(), &'static str> {
    let mut reactive = 0u8;
    for (loc, name) in LOCATIONS.iter().enumerate() {
        let (kind, points) = head.get(&format!("{name} armor")).and_then(|s| s.rsplit_once(':'))
            .ok_or("missing patchwork facing")?;
        let value = points.parse::<u8>().map_err(|_| "invalid patchwork armour")?;
        m.armor[loc] = value;
        m.max_armor[loc] = value;
        let kind = match kind.to_ascii_lowercase().as_str() {
            "is standard(inner sphere)" | "clan standard(clan)" | "is ferro-fibrous(inner sphere)"
                | "clan ferro-fibrous(clan)" => continue,
            // Heavy industrial armour is standard armour (`industrial::configure`).
            "is heavy industrial(inner sphere)" if crate::mek_group_d::enabled() => continue,
            "is reflective(inner sphere)" if crate::mek_group_d::enabled() => ARMOR_KIND_REFLECTIVE,
            "is reactive(inner sphere)" => ARMOR_KIND_REACTIVE,
            "is hardened(inner sphere)" => ARMOR_KIND_HARDENED,
            _ => return Err("unknown patchwork material"),
        };
        let mut x = m.x6_mut();
        // Reactive armour beside another kind is known by its slots: `armour6::at`.
        if kind == ARMOR_KIND_REACTIVE && crate::mek_group_d::enabled() { reactive |= 1 << loc; continue; }
        if x.armor_kind != 0 && x.armor_kind != kind { return Err("multiple special armour types"); }
        x.armor_kind = kind;
        x.patchwork |= 1 << loc;
    }
    if m.x6().armor_kind == 0 && reactive != 0 {
        let mut x = m.x6_mut();
        x.armor_kind = ARMOR_KIND_REACTIVE;
        x.patchwork = reactive;
    }
    Ok(())
}

/// Mount bit 7 is type-specific. A laser never uses TSEMP recharge.
/// Never infer the weapon type from this bit.
pub const INSULATED: u16 = MOUNT_RECHARGING;

#[inline]
pub fn insulated(m: &Mech, w: usize) -> bool {
    m.mount(w).flags & INSULATED != 0 && m.weapons[w].wtype != Tsemp
}

#[inline]
pub fn insulated_spec(m: &Mech, w: usize, mut s: WeaponSpec) -> WeaponSpec {
    if insulated(m, w) { s.heat = s.heat.saturating_sub(1).max(1); }
    s
}

/// MekFileParser.findEnhancementTarget. The stock files each have one
/// insulator per laser. Decline a stacked or split link before guessing.
pub fn link_insulators(m: &mut Mech, faults: &mut Vec<String>) {
    for loc in 0..8 {
        for k in 0..m.crit_counts[loc] as usize {
            if m.crits[loc][k] != CritSlot::Insulator(u8::MAX) { continue; }
            let owner = (0..k).rev().chain(k+1..12).find_map(|j| {
                let CritSlot::Weapon(id) = m.crits[loc][j] else { return None };
                let g = m.weapons[id as usize];
                g.wtype.spec().name.contains("Laser").then_some(id)
            });
            let Some(id) = owner else {
                faults.push("laser insulator without a laser".into());
                continue;
            };
            let w = id as usize;
            if insulated(m, w) || m.weapons[w].loc2.is_some() {
                faults.push("stacked or split laser insulator".into());
                continue;
            }
            m.crits[loc][k] = CritSlot::Insulator(id);
            m.x6_mut().mounts[w].flags |= INSULATED;
        }
    }
}

/// EnergyWeaponHandler.checkInsulator: a natural 2, then 8+, hits the
/// first hittable laser slot. The declared shot still resolves. The RISC
/// hyper laser instead bursts on 2 or 3 and the shot is lost.
#[inline]
pub fn check_shot(board: &Board, m: &mut Mech, w: usize, roll: i32, rng: &mut Rng) -> bool {
    let gun = m.weapons[w];
    if tsemp(gun.wtype) { return fired(board, m, w, roll, rng); }
    if roll == 2 && insulated(m, w) && rng.roll_2d6() >= 8 {
        let loc = gun.loc as usize;
        if let Some(k) = (0..12).find(|&k| m.crits[loc][k] == CritSlot::Weapon(w as u8) && !m.crit_hit[loc][k]) {
            crate::combat::apply_single_crit(board, m, loc, k, false, rng);
        }
    }
    if gun.wtype == WeaponType::RiscHyperLaser && (2..=3).contains(&roll) {
        burst(board, m, w, rng);
        return true;
    }
    false
}

/// One spreadable plate. A hit on any of its three slots stops the bonus.
pub fn ram_plate(m: &Mech) -> bool {
    m.is_quad() && [LOC_CT, LOC_LT, LOC_RT].iter().all(|&l| {
        m.internal[l] != 0 && !m.hull_breached(l) && m.crits[l].iter().enumerate()
            .any(|(k, s)| *s == CritSlot::RamPlate && !m.crit_hit[l][k])
    })
}

/// TWGameManager.resolveChargeDamage applies the two factors to the rounded
/// Core p.78 results, before dividing damage into groups.
pub fn charge_dealt(a: &Mech, hexes: u8) -> u32 {
    let base = crate::charge_dfa::charge_damage(a.tonnage, hexes);
    if ram_plate(a) { (base * 3).div_ceil(2) } else { base }
}

pub fn charge_taken(a: &Mech, t: &Mech) -> u32 {
    let base = crate::charge_dfa::charge_self_damage(t.tonnage);
    if ram_plate(a) { base / 2 } else { base }
}

/// HeatResolver checks the kit only for an active pilot avoiding shutdown.
/// A natural two also hits the first available CT engine slots, including
/// at 14 heat when the modified avoidance roll actually succeeds.
pub fn override_check(board: &Board, m: &mut Mech, tn: u8, roll: u8, rng: &mut Rng) {
    m.shutdown = roll + 2 < tn;
    if roll == 2 { override_hits(board, m, rng.roll_2d6(), rng); }
}

pub fn override_hits(board: &Board, m: &mut Mech, roll: u8, rng: &mut Rng) {
    let mut hits = match roll { 12 => 4, 10..=11 => 3, 8..=9 => 2, _ => 1 };
    for k in 0..12 {
        if m.crits[LOC_CT][k] == CritSlot::Engine && !m.crit_hit[LOC_CT][k] {
            crate::combat::apply_single_crit(board, m, LOC_CT, k, false, rng);
            hits -= 1;
            if hits == 0 { break; }
        }
    }
}

#[inline]
pub fn shutdown_risk(m: &Mech, heat: i32) -> f32 {
    if m.x6().mek_c1 & OVERRIDE == 0 || !(14..30).contains(&heat) {
        return crate::heat_worth::shutdown_for(m, heat);
    }
    1.0 - prob_2d6(2 + 2 * ((heat - 14) / 4) + i32::from(m.weather.extreme))
}
