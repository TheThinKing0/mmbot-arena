//! The last Meks for 0.2 (group D): RISC Laser Pulse Module, RISC Emergency Coolant System, and gear that is carried and
//! not used. None of it is in Core; the two RISC items follow MegaMek's code, named at each rule. BOT_MEKS_D=0 refuses it.
use crate::combat::{prob_2d6, AimedShot, WeaponDeclaration, AIM_NONE};
use crate::hex::Board;
use crate::mech::*;
use crate::rng::Rng;
use crate::unit_file::{new, Builder, Item, Part};
use WeaponType::*;

#[cfg(test)]
#[path = "mek_group_d_checks.rs"]
mod checks;

pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::mek_groups::on("BOT_MEKS_D"))
}

pub(super) const ITEMS: &[Item] = &[Item::PulseModule, Item::EmergencyCoolant, Item::VehicularGear];

pub(super) fn register(b: &mut Builder) {
    b.add(new(Item::PulseModule), "~risclaserpulsemodule", Part::Slot(CritSlot::PulseModule(UNLINKED)));
    b.add(new(Item::EmergencyCoolant), "~riscemergencycoolantsystem", Part::EmergencyCoolant);
    // None of these explodes in MegaMek: MiscType leaves `explosive` false, VehicularGrenadeLauncherWeapon sets it so, and the
    // one grenade is no bin with a slot. The launcher's facing is written behind its name (Mek.getCriticalSlotText).
    b.add(new(Item::VehicularGear), "~vehicularminedispenser clvehicularminedispenser \
        ~vehiculargrenadelauncher ~vehiculargrenadelauncherfr ~vehiculargrenadelauncherrr ~vehiculargrenadelauncherrl ~vehiculargrenadelauncherfl \
        clvehiculargrenadelauncher clvehiculargrenadelauncherfr clvehiculargrenadelauncherrr clvehiculargrenadelauncherrl clvehiculargrenadelauncherfl \
        ~chaffpod ~boobytrap lightbridgelayer mediumbridgelayer heavybridgelayer", Part::Slot(CritSlot::Inert));
}

// ---- RISC Laser Pulse Module ----

/// A module whose laser is not found yet.
const UNLINKED: u8 = u8::MAX;
/// The bit of a launcher's silent Artemis system, which a laser never has. Never infer the weapon from it.
const PULSE_MODULE: u16 = MOUNT_FCS_OFF;
/// `DeclarationX6::level` of a laser with a module: 0 not chosen, 1 the ordinary beam, 2 pulses.
pub const BEAM: u8 = 1;
pub const PULSES: u8 = 2;
/// WeaponMounted.laserEnhancedHeat, LaserWeapon.getToHitModifier, Mounted.getExplosionDamage.
const MORE_HEAT: u8 = 2;
const EASIER: i32 = 2;
const MODULE_BLAST: u32 = 2;

/// WeaponType.F_RISC_LASER_PULSE_COMPATIBLE: the Inner Sphere's standard and extended-range lasers.
const fn compatible(w: WeaponType) -> bool {
    matches!(w, SmallLaser | MediumLaser | LargeLaser | ERSmallLaser | ERMediumLaser | ERLargeLaser | PrototypeERLarge)
}

/// The laser has a module that works.
#[inline]
pub fn pulses(m: &Mech, w: usize) -> bool {
    m.mount(w).flags & PULSE_MODULE != 0 && compatible(m.weapons[w].wtype)
}

/// The shot declared with this level uses the module.
#[inline]
pub fn pulsed(m: &Mech, w: usize, level: u8) -> bool {
    level == PULSES && pulses(m, w)
}

pub(crate) fn level_mod(m: &Mech, w: usize, level: u8) -> i32 {
    if pulsed(m, w, level) { -EASIER } else { 0 }
}

pub(crate) fn more_heat(m: &Mech, w: usize, level: u8) -> u8 {
    if pulsed(m, w, level) { MORE_HEAT } else { 0 }
}

/// MekFileParser.findEnhancementTarget: the nearest laser before it in its location that has none yet, else the first one there.
pub(super) fn link(m: &mut Mech, faults: &mut Vec<String>) {
    for loc in 0..8 {
        for k in 0..m.crit_counts[loc] as usize {
            if m.crits[loc][k] != CritSlot::PulseModule(UNLINKED) { continue; }
            let free = |j: usize| match m.crits[loc][j] {
                CritSlot::Weapon(w) if compatible(m.weapons[w as usize].wtype) && !pulses(m, w as usize) => Some(w),
                _ => None,
            };
            let Some(w) = (0..k).rev().chain(k + 1..12).find_map(free) else {
                faults.push("RISC laser pulse module without a laser".into());
                continue;
            };
            m.crits[loc][k] = CritSlot::PulseModule(w);
            fit_module(m, w as usize);
        }
    }
}

pub fn fit_module(m: &mut Mech, w: usize) { m.x6_mut().mounts[w].flags |= PULSE_MODULE; }

pub(crate) fn module_lost(m: &mut Mech, w: usize) {
    m.x6_mut().mounts[w].flags &= !PULSE_MODULE;
}

/// EquipmentType.isExplosive: a module explodes only while its laser works.
pub(crate) fn module_explodes(m: &Mech, w: usize) -> bool {
    !m.weapons[w].destroyed && !m.hull_breached(m.weapons[w].loc as usize)
}

/// TWGameManager.explodeEquipment for a module: the laser is lost with its first whole slot, its MechWarrior is hurt, and two
/// points strike the structure without a critical check.
pub(crate) fn module_blast(board: &Board, m: &mut Mech, w: usize, immediate: bool, rng: &mut Rng) {
    if !module_explodes(m, w) { return; }
    let loc = m.weapons[w].loc as usize;
    m.weapons[w].destroyed = true;
    if let Some(k) = (0..12).find(|&k| m.crits[loc][k] == CritSlot::Weapon(w as u8) && !m.crit_hit[loc][k]) {
        m.crit_hit[loc][k] = true;
    }
    crate::combat::internal_explosion(board, m, loc, MODULE_BLAST, immediate, true, rng);
}

/// PulseLaserWeaponHandler.doChecks: on a natural 2 the module explodes; the shot itself goes on.
#[inline]
pub(crate) fn check_shot(board: &Board, m: &mut Mech, w: usize, level: u8, roll: i32, rng: &mut Rng) {
    if roll == 2 && pulsed(m, w, level) { module_blast(board, m, w, false, rng); }
}

/// Turns that a laser would still have been fired. Untuned.
const LASTS: f32 = 4.0;

/// What pulses risk, in points of damage: one shot in 36 loses the laser, two points of structure and a point of health.
pub(crate) fn pulse_risk(m: &Mech, w: usize) -> f32 {
    (LASTS * 0.5 * f32::from(m.weapons[w].wtype.spec().damage) + 2.0 * MODULE_BLAST as f32 + 2.0) / 36.0
}

/// The level of a shot that names none: pulses where the better chance to hit is worth their heat and the risk. A computer's aim
/// at a unit that can move needs the ordinary beam (Compute.allowAimedShotWith).
pub(crate) fn beam_or_pulses(board: &Board, mechs: &[Mech], d: &WeaponDeclaration, w: usize) -> u8 {
    let m = &mechs[d.attacker_idx];
    let (t, second) = crate::fire6::aimed_at(mechs, d, w);
    let target = &mechs[t];
    if d.aim[w] != AIM_NONE && !target.is_immobile() { return BEAM; }
    let Some((tn, cover, indirect)) = crate::combat::weapon_to_hit_full(board, mechs, d.attacker_idx, t, w, d.posture(), second) else { return BEAM };
    let tn = match crate::combat::aimed_shot(board, m, target, w, d.aim[w], 1, tn, cover, indirect) {
        AimedShot::At(_, tn) => tn,
        AimedShot::None if d.aim[w] == AIM_NONE => tn,
        _ => return BEAM,
    };
    let dist = m.pos.distance(target.pos);
    let wt = m.weapons[w].wtype;
    let points = f32::from(wt.damage_at_range(dist)) * crate::armour6::weapon_worth(target, wt, dist);
    let heat = crate::heat6::end_heat(board, m, d) as i32;
    let price = |h: i32| crate::special6::heat_cost(carried(m, h) as f32);
    let gain = (prob_2d6(tn - EASIER) - prob_2d6(tn)) * points;
    if gain > price(heat + i32::from(MORE_HEAT)) - price(heat) + pulse_risk(m, w) { PULSES } else { BEAM }
}

// ---- RISC Emergency Coolant System ----
//
// MegaMek gives no order for it: TWGameManager.resolveEmergencyCoolantSystem starts it by itself in the End Phase of every unit
// above 13 heat, after the rolls against shutdown and explosion. What a pilot decides is whether to end the turn that hot.

/// Bits of `MechX6::mek_c2`: works, then three bits of level, used in the turn before, and damaged.
const WORKS: u8 = 1 << 2;
const LEVEL: u8 = 7 << 3;
const WENT_UP: u8 = 1 << 6;
const DAMAGED: u8 = 1 << 7;
pub(crate) const COOLANT: u8 = WORKS | LEVEL | WENT_UP | DAMAGED;
/// Above this the system starts.
const STARTS: i32 = 13;
/// Mek.EMERGENCY_COOLANT_SYSTEM_FAILURE, by the level.
const NEEDS: [u8; 5] = [3, 5, 7, 10, 13];
const COOLS: i32 = 6;
pub(crate) const COOLANT_BLAST: u32 = 5;

#[inline]
pub fn coolant_works(m: &Mech) -> bool { m.x6().mek_c2 & WORKS != 0 }

/// It failed or was hit: a point of heat more for every movement and for every turn with a shot (Mek.getWalkHeat, HeatResolver).
#[inline]
pub fn coolant_damaged(m: &Mech) -> bool { m.x6().mek_c2 & DAMAGED != 0 }

pub fn coolant_level(m: &Mech) -> u8 { (m.x6().mek_c2 & LEVEL) >> 3 }

pub fn fit_coolant(m: &mut Mech) { m.x6_mut().mek_c2 |= WORKS; }

fn write(m: &mut Mech, level: u8, went_up: bool) {
    let mut x = m.x6_mut();
    x.mek_c2 = x.mek_c2 & !(LEVEL | WENT_UP) | level.min(4) << 3 | if went_up { WENT_UP } else { 0 };
}

/// X6 `coolant1`: works, level, used in the turn before, used in this End Phase, damaged. False if it does not fit.
pub fn read_coolant(m: &mut Mech, values: &[u64]) -> bool {
    let &[works @ 0..=1, level @ 0..=6, went_up @ 0..=1, used @ 0..=1, damaged @ 0..=1] = values else { return false };
    if !m.crits.iter().flatten().any(|s| *s == CritSlot::EmergencyCoolant) { return false; }
    let mut x = m.x6_mut();
    x.mek_c2 = x.mek_c2 & !(WORKS | DAMAGED) | if works == 1 { WORKS } else { 0 } | if damaged == 1 { DAMAGED } else { 0 };
    drop(x);
    write(m, (level + used) as u8, went_up + used != 0);
    true
}

/// Its location is gone or flooded: no more cooling, and no leak.
pub(crate) fn coolant_lost(m: &mut Mech) {
    if coolant_works(m) { m.x6_mut().mek_c2 &= !WORKS; }
}

/// A critical hit (TWGameManager.applyEquipmentCritical): the points of its explosion. One that failed before is hit already.
pub(crate) fn coolant_hit(m: &mut Mech) -> u32 {
    let blast = if coolant_works(m) { COOLANT_BLAST } else { 0 };
    let mut x = m.x6_mut();
    x.mek_c2 = x.mek_c2 & !WORKS | DAMAGED;
    blast
}

/// The End Phase (Mek.doRISCEmergencyCoolantCheckFor), and at once the count for the next turn (Mek.newRound): nothing asks for
/// the level in between. Lost with the roll: the system, and the first engine slot in its location, else in the next one inward.
pub(crate) fn end_phase(board: &Board, mechs: &mut [Mech], rng: &mut Rng) {
    for m in mechs.iter_mut().filter(|m| m.x6().mek_c2 & (WORKS | LEVEL) != 0) {
        let level = coolant_level(m);
        if !(m.alive && coolant_works(m) && i32::from(m.heat) > STARTS) {
            write(m, level.saturating_sub(1 + u8::from(m.x6().mek_c2 & WENT_UP != 0)), false);
            continue;
        }
        let over = i32::from(rng.roll_2d6()) - i32::from(NEEDS[level.min(4) as usize]);
        write(m, level + 1, true);
        if over >= 0 {
            m.heat = (i32::from(m.heat) - COOLS - over).max(0) as i16;
            continue;
        }
        let mut x = m.x6_mut();
        x.mek_c2 = x.mek_c2 & !WORKS | DAMAGED;
        drop(x);
        let Some(home) = (0..8).find(|&l| m.crits[l].contains(&CritSlot::EmergencyCoolant)) else { continue };
        let engine = |m: &Mech, l: usize| (0..12).find(|&k| m.crits[l][k] == CritSlot::Engine && !m.crit_hit[l][k]).map(|k| (l, k));
        let slot = engine(m, home).or_else(|| inward_location(home).and_then(|l| engine(m, l)));
        if let Some((l, k)) = slot { crate::combat::apply_single_crit(board, m, l, k, false, rng); }
    }
}

/// The heat that a turn which ends at `heat` leaves for the next one, on average, for the price of heat. A failure counts as the
/// heat of an engine hit and of the leak over two turns; as far more where that hit destroys the unit.
#[inline]
pub fn carried(m: &Mech, heat: i32) -> i32 {
    if heat <= STARTS || !coolant_works(m) { heat } else { carried_far(m, heat) }
}

#[inline(never)]
fn carried_far(m: &Mech, heat: i32) -> i32 {
    let need = i32::from(NEEDS[coolant_level(m).min(4) as usize]);
    // The sum of the chances of each higher roll is the mean margin times the chance of success.
    let cooled = COOLS as f32 * prob_2d6(need) + (need + 1..=12).map(prob_2d6).sum::<f32>();
    let hurt = if m.engine_hits + 1 >= m.engine_limit() { 60.0 } else { 12.0 };
    (heat as f32 - cooled + hurt * (1.0 - prob_2d6(need))).round().max(0.0) as i32
}
