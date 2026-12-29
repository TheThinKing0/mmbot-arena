//! Composite and reinforced structure (Core pp.90-91, 96-97, 205, 207).
use crate::armour6::HitClass;
use crate::mech::*;

pub const COMPOSITE: u8 = 1;
pub const REINFORCED: u8 = 2;

#[inline]
fn kind(m: &Mech) -> u8 {
    m.x6().structure_kind
}

/// The unit's phase damage is the pips marked off, not the points of the hit (Core pp.96, 111 note 1, 205).
#[inline]
pub fn counts_pips(m: &Mech) -> bool {
    let x = m.x6();
    x.structure_kind != 0 || x.armor_kind != 0
}

pub const fn facing(loc: usize, rear: bool) -> usize {
    match loc {
        LOC_CT if rear => ARMOR_CTR,
        LOC_LT if rear => ARMOR_LTR,
        LOC_RT if rear => ARMOR_RTR,
        _ => loc,
    }
}

/// Where the last point of composite structure is shared (Core p.205).
fn exposed_next(m: &Mech, loc: usize, rear: bool, blast: bool) -> Option<usize> {
    if blast && (m.has_case[loc] || m.has_case_ii[loc]) {
        return None;
    }
    let mut next = inward_location(loc)?;
    while m.internal[next] == 0 {
        next = inward_location(next)?;
    }
    (blast || m.armor[facing(next, rear)] == 0).then_some(next)
}

/// `points` that reach the structure of `loc`, as the same loss on standard structure: the pips that fall while the
/// location survives, else its pips plus the points left over. `capped`: an explosion cap has just cut the points.
/// For composite structure the `structure_half` bit is the share already taken of the next point.
#[inline]
pub fn convert(m: &mut Mech, loc: usize, points: u32, rear: bool, blast: bool, capped: bool) -> u32 {
    if m.x6().structure_kind == 0 { points } else { convert_kind(m, loc, points, rear, blast, capped) }
}

fn convert_kind(m: &mut Mech, loc: usize, points: u32, rear: bool, blast: bool, capped: bool) -> u32 {
    let pips = u32::from(m.internal[loc]);
    if points == 0 || pips == 0 {
        return points;
    }
    let was = m.x6().structure_half;
    let bit = 1u8 << loc;
    let half = u32::from(was & bit != 0);
    let mut halves = was & !bit;
    let hurt = match kind(m) {
        COMPOSITE => {
            let hurt = 2 * points - if capped { 0 } else { half };
            if hurt < pips {
                hurt
            } else {
                let over = hurt - pips;
                let shared = if over % 2 == 1 { exposed_next(m, loc, rear, blast) } else { None };
                if let Some(next) = shared {
                    halves |= 1 << next;
                }
                pips + over / 2 + u32::from(shared.is_some())
            }
        }
        REINFORCED => {
            let capacity = 2 * pips - half;
            if points >= capacity {
                pips + points - capacity
            } else {
                let rest = capacity - points;
                if rest % 2 == 1 {
                    halves |= bit;
                }
                pips - rest.div_ceil(2)
            }
        }
        _ => return points,
    };
    // Written once, and only when it differs: each other value is another record.
    if halves != was {
        m.x6_mut().structure_half = halves;
    }
    hurt
}

/// `convert` for a hit, with the pips counted as phase damage.
#[inline]
pub fn strike(m: &mut Mech, loc: usize, points: u32, rear: bool) -> u32 {
    let hurt = convert(m, loc, points, rear, false, false);
    let pips = hurt.min(u32::from(m.internal[loc]));
    tally(m, pips);
    hurt
}

#[inline]
pub fn tally(m: &mut Mech, pips: u32) {
    if counts_pips(m) {
        m.damage_taken_this_phase = m.damage_taken_this_phase.saturating_add(pips as u16);
    }
}

/// A hit of `points` on `loc` as the points that would do the same to standard armour and structure there.
#[inline]
pub fn standard_points(m: &Mech, loc: usize, rear: bool, points: u32, hit: HitClass) -> u32 {
    if !counts_pips(m) {
        return points;
    }
    let mut copy = *m;
    let face = facing(loc, rear);
    let points = crate::armour6::strike(&mut copy, face, points, hit, &mut false, &mut 0);
    let armor = u32::from(copy.armor[face]);
    if points <= armor { points } else { armor + convert(&mut copy, loc, points - armor, rear, false, false) }
}

/// Core pp.91, 205: -1 on every critical hit check of a unit with reinforced structure.
#[inline]
pub fn check_mod(m: &Mech) -> i32 {
    2 * i32::from(m.x6().industrial()) - i32::from(kind(m) == REINFORCED)
}

// ---- Bots ------------------------------------------------------------------------------------------------------

/// Points of damage that destroy the structure of `loc`.
#[inline]
pub fn structure_points(m: &Mech, loc: usize) -> f32 {
    let pips = m.structure_at(loc);
    if m.x6().structure_kind == 0 {
        return f32::from(pips);
    }
    match kind(m) {
        COMPOSITE => f32::from(pips.div_ceil(2)),
        REINFORCED if pips > 0 => 2.0 * f32::from(pips) - f32::from(m.x6().structure_half >> loc & 1),
        _ => f32::from(pips),
    }
}

/// `Mech::total_internal` in points of damage.
#[inline]
pub fn total_structure_points(m: &Mech) -> f32 {
    if counts_pips(m) { (0..8).map(|l| structure_points(m, l)).sum() } else { m.total_internal() as f32 }
}

/// Armour and structure pips an explosion of `points` in `loc` costs, everything lost with a destroyed location
/// included; critical hits are left out.
pub fn blast_cost(m: &Mech, loc: usize, points: u32) -> f32 {
    let mut m = *m;
    let everything = crate::displace::remaining_points(&m);
    let cap = |m: &Mech, l: usize| if m.has_case_ii[l] { 1 } else if m.has_case[l] { 10 } else { 20 };
    let (mut at, mut left, mut lost) = (loc, points, 0.0);
    let mut over = false;
    loop {
        let cased = m.has_case[at] || m.has_case_ii[at];
        if m.internal[at] == 0 {
            match inward_location(at).filter(|_| !cased) {
                Some(next) => at = next,
                None => return lost,
            }
            continue;
        }
        let excess = left.saturating_sub(cap(&m, at));
        over = excess > 0 || over && !cased;
        left -= excess;
        let hurt = convert(&mut m, at, left, false, true, excess > 0);
        let pips = u32::from(m.internal[at]);
        if hurt < pips {
            let vent = if !over { 0 } else { m.armor[facing(at, true)] };
            return lost + hurt as f32 + f32::from(if cased { vent.min(excess.min(10) as u8) } else { vent });
        }
        let engine = m.slot_width(m.engine_type.side_torso_engine_hits());
        let fatal = match at {
            LOC_CT => true,
            LOC_HD => !m.torso_cockpit(),
            LOC_LT | LOC_RT => m.engine_hits.saturating_add(engine) >= m.engine_limit(),
            _ => false,
        };
        if fatal {
            return everything;
        }
        let mut gone = |l: usize| {
            lost += f32::from(m.internal[l]) + f32::from(m.armor[l]);
            m.internal[l] = 0;
            m.armor[l] = 0;
        };
        gone(at);
        match at {
            LOC_LT => gone(LOC_LA),
            LOC_RT => gone(LOC_RA),
            _ => {}
        }
        if matches!(at, LOC_LT | LOC_RT) {
            lost += f32::from(m.armor[facing(at, true)]);
        }
        left = hurt - pips;
        if cased || left == 0 {
            return lost;
        }
    }
}

/// How much the ammunition explosion that heat would cause costs, beside the same explosion in standard structure. 1 for a
/// unit with standard structure.
pub fn heat_blast_share(m: &Mech) -> f32 {
    if m.x6().structure_kind == 0 {
        return 1.0;
    }
    let Some(b) = crate::combat::heat_explosion_bin(m) else { return 1.0 };
    let bin = &m.ammo[b];
    let (loc, points) = (usize::from(bin.loc), u32::from(bin.shots) * crate::fire6::explosion_per_shot(bin));
    let mut plain = *m;
    {
        let mut x = plain.x6_mut();
        x.structure_kind = 0;
        x.structure_half = 0;
    }
    blast_cost(m, loc, points) / blast_cost(&plain, loc, points).max(1.0)
}
