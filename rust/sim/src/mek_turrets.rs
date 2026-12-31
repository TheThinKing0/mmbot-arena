//! Head and shoulder turrets (Core pp.61, 64, TO:AUE p.159).
//! MegaMek sends one offset per gun. TurretFacingDialog moves the guns
//! in a location together. Offsets compose with the secondary facing.
//! The three base-six digits fit in the existing facing byte. On these
//! designs turret_locked holds the fitted and locked location masks.
use crate::combat::{WeaponDeclaration, ARMS_REVERSED};
use crate::hex::Coord;
use crate::los::{relative_arc, Arc};
use crate::mech::*;

const PRESENT: u8 = 128;
const CHOSEN: u8 = 64;
const LOCS: [usize; 3] = [LOC_HD, LOC_LT, LOC_RT];
const SCALE: [u8; 3] = [1, 6, 36];
/// Values 0 through 5 belong to the old quad turret order.
pub const ORDER: u8 = 6;

#[inline]
pub fn independent(m: &Mech) -> bool {
    m.x6().turret_locked & PRESENT != 0
}

#[inline]
pub fn mounted(m: &Mech, w: usize) -> bool {
    independent(m) && m.mount(w).flags & MOUNT_QUAD_TURRET != 0
}

fn index(loc: usize) -> Option<usize> {
    LOCS.iter().position(|&l| l == loc)
}

fn group(m: &Mech, w: usize) -> usize {
    index(m.weapons[w].loc as usize).expect("validated turret location")
}

fn digit(code: u8, i: usize) -> u8 {
    code / SCALE[i] % 6
}

fn set(code: &mut u8, i: usize, v: u8) {
    *code = *code - digit(*code, i) * SCALE[i] + v * SCALE[i];
}

pub fn locked(m: &Mech, w: usize) -> bool {
    m.x6().turret_locked & (8 << group(m, w)) != 0
}

pub fn offset(m: &Mech, w: usize) -> u8 {
    digit(m.x6().turret_facing, group(m, w))
}

pub fn install(m: &mut Mech) -> Result<(), &'static str> {
    let mut fitted = 0;
    for loc in 0..8 {
        for slot in m.crits[loc] {
            let pos = match slot {
                CritSlot::HeadTurret if loc == LOC_CT => 0,
                CritSlot::ShoulderTurret if matches!(loc, LOC_LT | LOC_RT) => index(loc).unwrap(),
                CritSlot::HeadTurret | CritSlot::ShoulderTurret => return Err("misplaced turret"),
                _ => continue,
            };
            if fitted & (1 << pos) != 0 { return Err("duplicate turret"); }
            fitted |= 1 << pos;
        }
    }
    if fitted == 0 { return Ok(()); }
    if m.crits.iter().flatten().any(|s| *s == CritSlot::QuadTurret) { return Err("mixed quad and independent turrets"); }
    let mut guns = 0;
    for w in 0..m.num_weapons as usize {
        if m.mount(w).flags & MOUNT_QUAD_TURRET == 0 { continue; }
        let gun = m.weapons[w];
        let i = index(gun.loc as usize).ok_or("invalid turret weapon location")?;
        if gun.rear_mounted || gun.loc2.is_some() || gun.wtype.is_tag() { return Err("unsupported turret mounting"); }
        guns |= 1 << i;
    }
    if fitted != guns { return Err("turret and mounted weapons disagree"); }
    m.x6_mut().turret_locked = PRESENT | fitted;
    Ok(())
}

pub fn read(m: &mut Mech, w: usize, f: u8, lock: bool, seen: &mut u32) -> Result<(), &'static str> {
    if f > 5 || !mounted(m, w) || *seen >> w & 1 != 0 { return Err("bad turret mount or facing"); }
    let i = group(m, w);
    for other in 0..m.num_weapons as usize {
        if *seen >> other & 1 != 0 && i == group(m, other) && (offset(m, other), locked(m, other)) != (f, lock) {
            return Err("two facings for one turret");
        }
    }
    *seen |= 1 << w;
    let mut x = m.x6_mut();
    set(&mut x.turret_facing, i, f);
    x.turret_locked = (x.turret_locked & !(8 << i)) | (u8::from(lock) << (i + 3));
    Ok(())
}

pub fn lock(m: &mut Mech, loc: usize) {
    // ServerHelper.isTurretTurnRefused looks for a damaged turret in
    // the weapon's location. A head drive in CT does not match HD.
    if let Some(i) = index(loc) { m.x6_mut().turret_locked |= 8 << i; }
}

fn torso(m: &Mech, twist: i8) -> u8 {
    let turn = if m.prone || m.is_quad() || twist == ARMS_REVERSED { 0 } else { twist.clamp(-1, 1) };
    (m.facing as i8 + turn).rem_euclid(6) as u8
}

fn covers(m: &Mech, twist: i8, f: u8, to: Coord) -> bool {
    relative_arc(m.pos, (torso(m, twist) + f) % 6, to) == Arc::Front
}

/// Before declaration, an unlocked turret can bear on any single
/// target. After declaration the chosen arc applies to every shot.
pub fn can_bear(m: &Mech, w: usize, twist: i8, to: Coord) -> bool {
    (!locked(m, w) && m.x6().turret_locked & CHOSEN == 0) || covers(m, twist, offset(m, w), to)
}

/// Where the gun looks now, for an arc that is saved at the shot.
pub(crate) fn weapon_facing(m: &Mech, w: usize, twist: i8) -> u8 {
    (torso(m, twist) + offset(m, w)) % 6
}

pub fn in_current_arc(m: &Mech, w: usize, twist: i8, to: Coord) -> bool {
    covers(m, twist, offset(m, w), to)
}

pub fn in_arc(m: &Mech, twist: i8, code: u8, to: Coord) -> bool {
    (0..m.num_weapons as usize).any(|w| mounted(m, w) && !m.weapons[w].destroyed
        && covers(m, twist, digit(code, group(m, w)), to))
}

pub fn front(m: &Mech, d: &WeaponDeclaration, to: Coord) -> bool {
    if !independent(m) { return crate::quad6::in_forward_arc(m, d.posture(), to); }
    let code = d.x6().turret.checked_sub(ORDER).unwrap_or(m.x6().turret_facing);
    covers(m, d.posture(), 0, to) || in_arc(m, d.posture(), code, to)
}

/// Choose each bearing from the evaluated volley. Prefer one which
/// preserves both targets. When they cannot share an arc keep the more
/// valuable bundle of shots. A tie leaves the existing bearing alone.
pub fn settle(ms: &[Mech], d: &mut WeaponDeclaration) {
    settle_targets(ms, d, &[]);
}

/// Hex proposals arrive after the unit volley. A head or shoulder can
/// point only one way. Never trade an existing shot for an incompatible
/// extra shot, and never change a published declaration.
pub(crate) fn settle_targets(ms: &[Mech], d: &mut WeaponDeclaration, hex: &[crate::fire_smoke::HexAttack]) -> bool {
    let m = &ms[d.attacker_idx];
    if !independent(m) { return true; }
    let mut code = m.x6().turret_facing;
    let mut lost = 0;
    for i in 0..3 {
        if m.x6().turret_locked & (1 << i) == 0 { continue; }
        let old = digit(code, i);
        let mut best = (old, -1.0, 0);
        for step in 0..6 {
            if step != 0 && m.x6().turret_locked & (8 << i) != 0 { break; }
            let f = (old + step) % 6;
            let mut score = 0.0;
            let mut missed = 0;
            for w in 0..m.num_weapons as usize {
                if !mounted(m, w) || group(m, w) != i { continue; }
                let target = if d.weapon_mask >> w & 1 != 0 { ms.get(d.target_idx).map(|t| t.pos) }
                    else if d.secondary_weapon_mask >> w & 1 != 0 { d.secondary_for(w).and_then(|t| ms.get(t)).map(|t| t.pos) }
                    else { hex.iter().find(|h| h.w_idx == w).map(|h| h.hex) };
                let Some(to) = target else { continue };
                if covers(m, d.posture(), f, to) {
                    let wt = m.weapons[w].wtype;
                    score += wt.expected_damage_on_hit_with_mod(m.pos.distance(to), 0).max(0.1);
                } else { missed |= 1 << w; }
            }
            if !hex.is_empty() && missed == 0 { best = (f, score, 0); break; }
            if score > best.1 { best = (f, score, missed); }
        }
        set(&mut code, i, best.0);
        lost |= best.2;
    }
    if lost != 0 && !hex.is_empty() { return false; }
    if lost != 0 { *d = crate::spotter_plan::withdraw_weapons(*d, lost); }
    d.x6_mut().turret = if d.weapon_mask | d.secondary_weapon_mask == 0 && hex.is_empty() { 0 } else { ORDER + code };
    true
}

pub fn ordered(m: &Mech, d: &WeaponDeclaration, w: usize) -> u8 {
    digit(d.x6().turret.checked_sub(ORDER).unwrap_or(m.x6().turret_facing), group(m, w))
}

pub fn apply(m: &mut Mech, d: &WeaponDeclaration, fixed: bool) {
    if !independent(m) { return; }
    let mut x = m.x6_mut();
    if let Some(code) = d.x6().turret.checked_sub(ORDER) { x.turret_facing = code; }
    if fixed { x.turret_locked |= CHOSEN; }
}
