//! Under `HEX_SHOTS` any weapon may fire at an empty hex, to gain heat or spend ammunition (Core p.56).
use crate::combat::{prob_2d6, rapid_fire_shots, WeaponDeclaration};
use crate::fire_smoke::{hex_to_hit_in, ignitable, HexAttack};
use crate::hex::{Board, Coord};
use crate::mech::{Mech, WeaponType, LOC_CT, LOC_LA, LOC_LL, LOC_RA, LOC_RL};
use crate::rng::Rng;
use crate::table6::{ammo_type, draws_ammo, one_shot, spend};
use crate::equipment_switches::{EquipmentSwitches, HEX_SHOTS};
use crate::{fire6::HexShot, x6::HexAttackX6};

/// May this weapon attack a hex?
#[inline]
pub fn hex_weapon(sw: EquipmentSwitches, w: WeaponType) -> bool {
    crate::area6::cannon(w) || crate::special6::igniter(sw, w) || sw.on(HEX_SHOTS) && !w.is_tag() && !crate::arrow6::launcher(w) && w != WeaponType::MekTaser
}

/// Rounds of a shot at a hex, its own bin first and all of one munition; returns how many there were.
pub(crate) fn take_rounds(m: &mut Mech, before: &Mech, a: &HexAttack, shots: u8) -> u8 {
    let bin = HexShot::declared(before, a.w_idx, a.x6().bin, a.x6().shots).bin;
    crate::fire6::draw_burst_from(m, before, a.w_idx, bin, shots)
}

/// Shots of a declared attack on a hex: 0 stands for the weapon's full rate.
fn rate(m: &Mech, a: &HexAttack) -> u8 {
    let w = a.w_idx;
    if crate::ac6::rotary(m, w) {
        return HexShot::declared(m, w, a.x6().bin, a.x6().shots).shots;
    }
    let full = rapid_fire_shots(m, w, false);
    if a.x6().shots == 0 { full } else { full.min(a.x6().shots) }
}

/// The hex shot as `fire6::check_with` counts it. Its rate and level go into `all`, the unit's whole volley.
pub fn order(m: &Mech, a: &HexAttack, all: &mut WeaponDeclaration) -> Result<HexShot, &'static str> {
    let w = a.w_idx;
    let mut x = HexShot::declared(m, w, a.x6().bin, a.x6().shots);
    if crate::ac6::rotary(m, w) {
        all.x6_mut().shots[w] = x.shots;
    } else {
        if a.x6().shots > m.weapons[w].wtype.spec().max_shots.max(1) {
            return Err("invalid hex rate");
        }
        x.shots = 0;
        if a.x6().shots == 1 {
            all.single_mask |= 1 << w;
        }
    }
    if a.x6().level != 0 {
        all.x6_mut().level[w] = a.x6().level;
    }
    Ok(x)
}

/// Resolves the shot of a weapon that heats nothing: its heat, ammunition, arm or leg and attack roll. `before`: the unit as
/// the phase began, since the shot may already have emptied its capacitor.
pub fn fire_on(board: &Board, m: &mut Mech, before: &Mech, a: &HexAttack, tn: i32, rng: &mut Rng) {
    let w = a.w_idx;
    let weapon = m.weapons[w];
    let spec = crate::special6::declared(before, w, a.x6().level);
    let munition = crate::munition6::hex_shot(before, a);
    let mut shots = 1;
    if spec.is_streak {
        if i32::from(rng.roll_2d6()) < tn {
            crate::combat::streak_unlocked(m, weapon.limb());
            return;
        }
        if draws_ammo(m, w) && take_rounds(m, before, a, 1) == 0 {
            return;
        }
    } else if draws_ammo(m, w) {
        let full = rate(before, a);
        shots = take_rounds(m, before, a, full);
        if shots == 0 {
            return;
        }
    }
    spend(m, w);
    crate::mek_b_weapons::extra_heat(m, w, rng);
    crate::special6::discharge(m, w);
    m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(spec.heat.saturating_mul(shots));
    crate::cooling6::note_shot(m);
    match weapon.limb() {
        LOC_LA => m.arm_fired_this_turn[0] = true,
        LOC_RA => m.arm_fired_this_turn[1] = true,
        l @ (LOC_LL | LOC_RL) => m.leg_fired_this_turn[usize::from(l == LOC_RL)] = true,
        _ => {}
    }
    if !spec.is_streak {
        let roll = i32::from(rng.roll_2d6());
        crate::mek_c::check_shot(board, m, w, roll, rng);
        if crate::mek_b_weapons::misfire(board, m, w, roll, rng) { return; }
        if crate::ac6::rolls_for_jam(m, w, shots) {
            crate::ac6::jam(m, w, roll, shots);
        }
        // Core p.191: a caseless feed breaks on the attack roll, whatever the target.
        crate::munition6::feed_breaks(m, w, munition.as_ref(), roll, rng);
    }
}

/// Heat at the end of this turn if `d` is all the unit fires, before the floor at 0.
pub(crate) fn end_heat(board: &Board, m: &Mech, d: &WeaponDeclaration) -> i32 {
    let fired: i32 = (0..m.num_weapons as usize)
        .filter(|&w| (d.weapon_mask | d.secondary_weapon_mask) & (1u32 << w) != 0)
        .map(|w| i32::from(crate::special6::declared(m, w, d.x6().level[w]).heat) * i32::from(crate::ac6::shots(m, w, d)))
        .sum();
    let held = i32::from(crate::special6::charge_heat(m)) - (0..m.num_weapons as usize)
        .filter(|&w| (d.weapon_mask | d.secondary_weapon_mask) & (1u32 << w) != 0 && m.mount(w).flags & crate::mech::MOUNT_CAPACITOR != 0 && m.mount(w).charge == 2)
        .count() as i32 * 5
        + (0..m.num_weapons as usize)
            .filter(|&w| d.x6().charge_mask >> w & 1 != 0 && m.mount(w).flags & crate::mech::MOUNT_CAPACITOR != 0)
            .count() as i32 * 5;
    let rhs = i32::from(m.x6().rhs == crate::cooling6::RHS_DESTROYED && (d.weapon_mask | d.secondary_weapon_mask) != 0);
    let leak = i32::from(crate::mek_group_d::coolant_damaged(m) && (d.weapon_mask | d.secondary_weapon_mask) != 0);
    crate::cooling6::balance(board, m, crate::fire_smoke::outside(board, m).0, fired + held + rhs + leak)
}

/// One way to fire a weapon at a hex.
#[derive(Clone, Copy)]
struct Way {
    /// Place in the list of free weapons.
    k: usize,
    x6: HexAttackX6,
    heat: usize,
    gain: f32,
}

/// Every munition and rate of the weapon; the plain full rate first.
fn ways(m: &Mech, k: usize, w: usize) -> Vec<Way> {
    let x = &m.weapons[w];
    let spec = x.wtype.spec();
    let kinds = crate::fire6::munitions(m, w);
    let bins: Vec<u8> = if kinds.len() > 1 {
        kinds.into_iter().filter_map(|k| crate::fire6::bin_of(m, w, k)).map(|b| b + 1).collect()
    } else {
        vec![0]
    };
    let levels = if crate::special6::bombast(m, w) && m.mount(w).charge != 2 { 1..=3u8 } else { 0..=0 };
    let mut out = Vec::new();
    for bin in bins {
        if crate::fire6::munition(m, w, bin.checked_sub(1).unwrap_or(crate::combat::BIN_AUTO)).thunder() { continue; }
        let rates: Vec<u8> = if crate::ac6::rotary(m, w) {
            (1..=HexShot::declared(m, w, bin, 0).shots).rev().collect()
        } else if rapid_fire_shots(m, w, false) > 1 && !crate::table6::is_array(x.wtype) {
            vec![0, 1]
        } else {
            vec![0]
        };
        for shots in rates {
            let n = if shots == 0 { rapid_fire_shots(m, w, false) } else { shots };
            for level in levels.clone() {
                let x6 = HexAttackX6 { bin, shots, level, ..Default::default() };
                let heat = usize::from(spec.heat + 3 * level.saturating_sub(1)) * usize::from(n);
                out.push(Way { k, x6, heat, gain: dump_gain(m, w, bin, n) });
            }
        }
    }
    out
}

/// Triple-strength myomer works from this heat (Core p.205); from 13 the attack modifier is worse.
const TSM_HEAT: i32 = 9;
const TSM_TOP: i32 = 12;
/// Chance that an ammunition bin is hit in the rest of the game, and the volleys a gun still fires. Untuned.
const BIN_HIT: f32 = 0.05;
const VOLLEYS_LEFT: u32 = 12;

/// What reaching heat 9 is worth next turn, in damage points: 1 MP net, and the doubled damage of a kick at even odds if an
/// enemy can be reached, less what +1 to hit costs the unit's own fire. Untuned.
fn tsm_gain(mechs: &[Mech], m: &Mech) -> f32 {
    let reach = i32::from(m.effective_walk_mp()) * 3 / 2 + 2;
    let near = mechs.iter().any(|e| e.alive && e.team != m.team && e.pos.distance(m.pos) <= reach);
    if !near {
        return 0.0;
    }
    let fire: f32 = (0..m.num_weapons as usize)
        .filter(|&w| m.weapon_ready(w))
        .map(|w| m.weapons[w].wtype.expected_damage_on_hit())
        .sum();
    1.0 + f32::from(m.tonnage) / 5.0 * 0.5 - fire * (prob_2d6(7) - prob_2d6(8)) * 0.5
}

/// What spending `shots` rounds of `w` now is worth, from a named bin (1 + its place) or any (0): the smaller explosion of its
/// bin, less the damage those rounds would do.
fn dump_gain(m: &Mech, w: usize, bin: u8, shots: u8) -> f32 {
    let wt = m.weapons[w].wtype;
    let spec = wt.spec();
    if one_shot(m, w) {
        return -wt.expected_damage_on_hit() * 0.4;
    }
    if !spec.uses_ammo {
        return 0.0;
    }
    let guns = (0..m.num_weapons as usize).filter(|&i| m.weapons[i].wtype == wt && m.weapon_ready(i)).count() as u32;
    let wt = ammo_type(m, w);
    let shots = u32::from(shots);
    let named = bin.checked_sub(1);
    let left = named.map_or_else(|| m.ammo_for(wt), |b| crate::fire6::rounds_of(m, w, crate::fire6::munition(m, w, b)));
    if u32::from(left) <= VOLLEYS_LEFT * guns * shots {
        return -wt.expected_damage_on_hit() * 0.4;
    }
    let Some(b) = named.map_or_else(|| m.megamek_ammo_bin(wt), |b| Some(b.into())) else { return 0.0 };
    let bin = m.ammo[b];
    let loc = bin.loc as usize;
    let cap = u32::from(m.internal[loc]) + if m.has_case[loc] || loc == LOC_CT { 0 } else { u32::from(m.internal[LOC_CT]) };
    let blast = |n: u32| (n * wt.ammo_explosion_dmg_per_shot()).min(cap);
    let now = u32::from(bin.shots);
    BIN_HIT * (blast(now) - blast(now.saturating_sub(shots))) as f32
}

/// The unit's shots at one empty hex, added to its volley `d`: empty unless the calculator finds a gain. `spotter`: an ally
/// names this unit, whose first shot would then cost that ally +1 (Core p.70). No dice.
pub fn choose(board: &Board, mechs: &[Mech], d: &WeaponDeclaration, spotter: bool) -> Vec<HexAttack> {
    if let Some(order) = crate::mines6::choose(board, mechs, d, spotter) { return vec![order]; }
    let mut all = Vec::new();
    loop {
        let more = choose_hex(board, mechs, d, spotter, &all);
        if more.is_empty() {
            return all;
        }
        all.extend(more);
    }
}

/// The best hex beside the shots already `taken`.
fn choose_hex(board: &Board, mechs: &[Mech], d: &WeaponDeclaration, spotter: bool, taken: &[HexAttack]) -> Vec<HexAttack> {
    if !board.switches.on(HEX_SHOTS) {
        return Vec::new();
    }
    let i = d.attacker_idx;
    let m = &mechs[i];
    let mask = d.weapon_mask | d.secondary_weapon_mask;
    if !m.alive || m.shutdown || m.pilot_unconscious || m.charge.is_some() || m.sensors_blind()
        || spotter && mask == 0
    {
        return Vec::new();
    }
    let fired: i32 = taken.iter().map(|a| i32::from(m.weapons[a.w_idx].wtype.spec().heat + 3 * a.x6().level.saturating_sub(1)) * i32::from(rate(m, a))).sum();
    let end = end_heat(board, m, d) + fired;
    let mask = taken.iter().fold(mask, |b, a| b | 1 << a.w_idx);
    let warm = if m.has_tsm && end < TSM_HEAT { tsm_gain(mechs, m) } else { 0.0 };
    let free: Vec<usize> = (0..m.num_weapons as usize)
        .filter(|&w| (mask | d.x6().charge_mask) & (1u32 << w) == 0 && !crate::area6::cannon(m.weapons[w].wtype)
            && hex_weapon(board.switches, m.weapons[w].wtype) && m.weapon_ready(w))
        .collect();
    let all: Vec<Way> = free.iter().enumerate().flat_map(|(k, &w)| ways(m, k, w)).collect();
    if warm <= 0.0 && all.iter().all(|x| x.gain <= 0.0) {
        return Vec::new();
    }

    let front = |c: Coord| crate::mek_turrets::front(m, d, c);
    // One of the targets is in the forward arc already, or it must be the primary one (Core p.64).
    let led = d.weapon_mask != 0 && front(mechs[d.target_idx].pos) || d.secondary_target_idx.is_some_and(|t| front(mechs[t].pos))
        || d.weapon_mask == 0 && taken.first().is_some_and(|a| front(a.hex));
    let lost = physical_loss(board, mechs, d, taken);
    let mut best: (f32, Vec<HexAttack>) = (0.0, Vec::new());
    let mut seen: Vec<u32> = Vec::new();
    for dx in -3i16..=3 {
        for dy in -3i16..=3 {
            let c = Coord::new(m.pos.x + dx, m.pos.y + dy);
            if !board.in_bounds(c) || !(1..=3).contains(&m.pos.distance(c)) || ignitable(board.get(c)) || crate::bldburn6::owns_hex(board, c)
                || mechs.iter().any(|u| u.alive && u.pos == c)
                || taken.iter().any(|a| a.hex == c) || mask != 0 && front(c) && !led
            {
                continue;
            }
            // Core p.70: a unit that spots shoots at +1.
            let limit = 12 - i32::from(spotter);
            let usable: Vec<usize> = (0..free.len())
                .filter(|&k| hex_to_hit_in(board, mechs, m, free[k], c, d.posture(), mask != 0).is_some_and(|tn| tn <= limit))
                .collect();
            let bits = usable.iter().fold(0u32, |b, &k| b | 1 << k);
            if bits == 0 || seen.contains(&bits) {
                continue;
            }
            seen.push(bits);
            let attack = |k: usize| HexAttack { attacker: i, w_idx: free[k], hex: c, secondary: mask != 0, twist: d.posture(), x6: Default::default() };
            // The weapons that reach the hex, in every way of firing them.
            let open: Vec<usize> = (0..all.len()).filter(|&n| {
                let (k, x6) = (all[n].k, all[n].x6);
                let harder = crate::special6::level_mod(m, free[k], x6.level);
                usable.contains(&k) && (harder == 0
                    || hex_to_hit_in(board, mechs, m, free[k], c, attack(k).twist, mask != 0).is_some_and(|tn| tn + harder <= limit))
            }).collect();
            let mut consider = |set: &[usize], value: f32| {
                if value <= best.0 {
                    return;
                }
                let shots: Vec<HexAttack> = set.iter().map(|&n| HexAttack { x6: all[n].x6, ..attack(all[n].k) }).collect();
                let volley = [taken, &shots[..]].concat();
                if crate::phase_history::check_volley(m, d, &volley).is_err() {
                    return;
                }
                let value = value + lost - physical_loss(board, mechs, d, &volley);
                if value > best.0 {
                    best = (value, shots);
                }
            };
            // Per heat gained, the set with the largest sum of dump gains, each weapon in one way at most.
            let mut sets: Vec<Option<(f32, Vec<usize>)>> = vec![None; 41];
            sets[0] = Some((0.0, Vec::new()));
            for k in 0..free.len() {
                for from in (0..=40usize).rev() {
                    let Some((g, s)) = sets[from].clone() else { continue };
                    if s.iter().any(|&n| all[n].k == k) {
                        continue;
                    }
                    for &n in open.iter().filter(|&&n| all[n].k == k && from + all[n].heat <= 40) {
                        let new = g + all[n].gain;
                        let to = &mut sets[from + all[n].heat];
                        if to.as_ref().is_none_or(|(old, _)| new > *old) {
                            let mut with = s.clone();
                            with.push(n);
                            *to = Some((new, with));
                        }
                    }
                }
            }
            for (h, set) in sets.iter().enumerate() {
                let Some((g, s)) = set else { continue };
                let heat = end + h as i32;
                if s.is_empty() || heat > TSM_TOP {
                    continue;
                }
                let warms = warm > 0.0 && heat >= TSM_HEAT;
                // Heat that wakes no myomer must stay below the first step of the heat scale.
                if warms || heat < 5 || h == 0 {
                    // The price of each shot is only a tie-break towards fewer of them.
                    consider(s, g + if warms { warm } else { 0.0 } - 0.01 * s.len() as f32);
                }
            }
        }
    }
    best.1
}

/// What the arms and legs of `shots` take from the unit's best physical attack this turn.
fn physical_loss(board: &Board, mechs: &[Mech], d: &WeaponDeclaration, shots: &[HexAttack]) -> f32 {
    let i = d.attacker_idx;
    if !mechs.iter().any(|e| e.alive && e.team != mechs[i].team && e.pos.distance(mechs[i].pos) <= 1) {
        return 0.0;
    }
    let mut fired = mechs.to_vec();
    let mark = |u: &mut Mech, w: usize| match u.weapons[w].limb() {
        LOC_LA => u.arm_fired_this_turn[0] = true,
        LOC_RA => u.arm_fired_this_turn[1] = true,
        l @ (LOC_LL | LOC_RL) => u.leg_fired_this_turn[usize::from(l == LOC_RL)] = true,
        _ => {}
    };
    for w in 0..mechs[i].num_weapons as usize {
        if (d.weapon_mask | d.secondary_weapon_mask) & (1u32 << w) != 0 {
            mark(&mut fired[i], w);
        }
    }
    let before = crate::bot::best_physical(board, &fired, i).1;
    for a in shots {
        mark(&mut fired[i], a.w_idx);
    }
    (before - crate::bot::best_physical(board, &fired, i).1).max(0.0)
}

/// Outside alternating play: every unit's choice at once, beside the flamers' hexes already in `out`.
pub fn add(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration], out: &mut Vec<HexAttack>) {
    if !board.switches.on(HEX_SHOTS) && !board.switches.on(crate::equipment_switches::MINES) {
        return;
    }
    for d in decls {
        let i = d.attacker_idx;
        if out.iter().any(|a| a.attacker == i) {
            continue;
        }
        let spotter = decls.iter().any(|x| crate::spotter_plan::named(x) == Some(i));
        out.extend(choose(board, mechs, d, spotter));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equipment_switches::SINKS_OFF;
    use crate::mech::EngineType;

    /// The forecast cools as the Heat Phase does: double sinks in the legs twice, snow, sinks that are off not.
    #[test]
    fn the_forecast_has_the_cooling_of_the_hex() {
        let mut b = Board::new_flat(4, 4);
        let mut m = Mech::new_empty(0, 0, 0, "heat", 55, 1000, false, EngineType::Standard, true, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
        m.pos = Coord::new(1, 1);
        m.leg_heat_sinks = 2;
        let d = WeaponDeclaration::hold(0);
        let dry = end_heat(&b, &m, &d);
        b.get_mut(m.pos).water = 1;
        assert_eq!(dry - end_heat(&b, &m, &d), 4);
        b.switches = EquipmentSwitches::of(SINKS_OFF);
        m.x6_mut().sinks_off = m.active_heat_sinks - 1;
        let off = end_heat(&b, &m, &d);
        b.get_mut(m.pos).water = 0;
        assert_eq!(end_heat(&b, &m, &d) - off, 2, "one leg sink is on");
        b.get_mut(m.pos).snow = true;
        assert_eq!(end_heat(&b, &m, &d) - off, 2 - 2, "a point for each leg in snow");
    }
}
