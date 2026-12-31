//! Stealth armour, Null-Signature, Void-Signature and Chameleon LPS (Core pp.64, 202, 209). No dice.
use crate::combat::{prob_2d6, WeaponDeclaration};
use crate::ecm6::{self, EcmFlags};
use crate::hex::Board;
use crate::mech::*;
use crate::steps6::Question;

const ALL: u16 = SYS_STEALTH | SYS_NULL | SYS_VOID | SYS_CHAMELEON;

/// Switched-on systems that function now: not on a shut-down unit, not beside an active Blue Shield (p.207), stealth
/// armour and Void-Signature only with a working ECM suite.
#[inline]
pub fn active(m: &Mech) -> u16 {
    let on = m.x6().sys_on & m.x6().sys_fitted & ALL;
    if on == 0 || !m.alive || m.shutdown || crate::pd6::shield_active(m) {
        return 0;
    }
    if ecm6::suite_works(m) { on } else { on & !(SYS_STEALTH | SYS_VOID) }
}

/// Its ECM field does not reach others. A Chameleon LPS leaves it alone.
#[inline]
pub fn silences(m: &Mech) -> bool {
    active(m) & (SYS_STEALTH | SYS_NULL | SYS_VOID) != 0
}

/// Its own probe is off and its own missiles are guided as if inside a hostile field (pp.202, 209).
#[inline]
pub fn self_jam(m: &Mech) -> bool {
    active(m) & (SYS_STEALTH | SYS_VOID) != 0
}

/// Core p.64: cannot be a secondary target.
#[inline]
pub fn no_secondary(target: &Mech) -> bool {
    active(target) & SYS_STEALTH != 0
}

/// 0 short, 1 medium, 2 long; the minimum range is no band. An energy weapon under water counts one band higher (p.127).
pub fn band(w: WeaponType, dist: i32, under_water: bool) -> i32 {
    let s = w.spec();
    let at = i32::from(dist > s.short_range) + i32::from(dist > s.med_range);
    if under_water && w.is_energy() { (at + 1).min(2) } else { at }
}

fn void_mod(t: &Mech) -> i32 {
    match t.hexes_moved {
        0 if t.move_mode == MoveMode::Stationary => 3,
        0..=2 => 2,
        3..=5 => 1,
        _ => 0,
    }
}

/// Stealth modifier of a shot at `t`. Chameleon LPS and Null-Signature add up (p.209).
#[inline]
pub fn target_mod(t: &Mech, band: i32) -> i32 {
    let on = active(t);
    if on == 0 {
        return 0;
    }
    // Void-Signature alone, as MegaMek: p.209 adds the LPS to Null-Signature only.
    if on & SYS_VOID != 0 {
        return void_mod(t);
    }
    let by_band = |bit: u16| if on & bit != 0 { band } else { 0 };
    let armour = by_band(SYS_STEALTH).max(by_band(SYS_NULL));
    if on & SYS_STEALTH != 0 {
        // No design has both.
        armour.max(by_band(SYS_CHAMELEON))
    } else {
        armour + by_band(SYS_CHAMELEON)
    }
}

/// +1 on the shots of a unit with Void-Signature active.
#[inline]
pub fn own_mod(a: &Mech) -> i32 {
    i32::from(active(a) & SYS_VOID != 0)
}

/// Heat points a turn (p.102).
#[inline]
pub fn heat(m: &Mech) -> u8 {
    let on = active(m);
    [(SYS_STEALTH, 10), (SYS_NULL, 10), (SYS_VOID, 10), (SYS_CHAMELEON, 6)].iter().filter(|s| on & s.0 != 0).map(|s| s.1).sum()
}

/// One slot of a system other than stealth armour is gone, and the system with it (p.209).
pub fn slot_lost(m: &mut Mech, slot: CritSlot) {
    if let CritSlot::StealthSystem(bit) = slot {
        let mut x = m.x6_mut();
        x.sys_fitted &= !u16::from(bit);
        x.sys_on &= !u16::from(bit);
    }
}

/// Undestroyed systems with a switch. Stealth armour and Void-Signature need an undestroyed suite. Stealth armour cannot be
/// on while the suite is off (as MegaMek): `Question::options` then leaves it only the answer off.
pub fn switches(m: &Mech) -> Vec<u16> {
    [SYS_STEALTH, SYS_NULL, SYS_VOID, SYS_CHAMELEON].into_iter()
        .filter(|&b| m.x6().sys_fitted & b != 0 && (m.has_ecm || b & (SYS_STEALTH | SYS_VOID) == 0)).collect()
}

/// `t`, one of the two targets of `d`, counts as the secondary one: a target in the front arc is the primary one, whatever
/// the order they are named in (Core p.64).
pub fn is_secondary(mechs: &[Mech], d: &WeaponDeclaration, t: usize) -> bool {
    if d.has_more() { return d.groups(mechs).iter().any(|g| g.0 == t && g.2); }
    let Some(s) = d.secondary_target_idx.filter(|&s| s != d.target_idx) else { return false };
    if d.weapon_mask == 0 || d.secondary_weapon_mask & !d.weapon_mask == 0 {
        return false;
    }
    let a = &mechs[d.attacker_idx];
    (t == s) != (!crate::mek_turrets::front(a, d, mechs[d.target_idx].pos) && crate::mek_turrets::front(a, d, mechs[s].pos))
}

/// On: every shot at a secondary target pays its +1 in the value of a volley, in any arc, and a turret counts as it will turn
/// (Core p.64). `BOT_SECOND_TARGET=0` for games recorded before 28 December 2026.
pub fn true_roles() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::mek_groups::on("BOT_SECOND_TARGET"))
}

fn swaps(mechs: &[Mech], i: usize, posture: i8, first: usize, first_mask: u32, second: usize) -> bool {
    let a = &mechs[i];
    let (one, two) = (mechs[first].pos, mechs[second].pos);
    if crate::mek_turrets::independent(a) && true_roles() {
        // The turrets turn as they will when the volley is declared, every gun that is left for the second target included.
        let guns = (0..a.num_weapons as usize).filter(|&w| a.weapon_ready(w)).fold(0, |all, w| all | 1u32 << w);
        let mut d = WeaponDeclaration { target_idx: first, torso_twist: posture, weapon_mask: first_mask,
            secondary_target_idx: Some(second), secondary_weapon_mask: guns & !first_mask, ..WeaponDeclaration::hold(i) };
        crate::mek_turrets::settle(mechs, &mut d);
        return !crate::mek_turrets::front(a, &d, one) && crate::mek_turrets::front(a, &d, two);
    }
    let front = |t| crate::quad6::in_forward_arc(a, posture, t);
    !front(one) && front(two)
}

/// `t` cannot be shot at in the role that `d` gives it.
pub fn split_refused(mechs: &[Mech], d: &WeaponDeclaration, t: usize) -> bool {
    no_secondary(&mechs[t]) && is_secondary(mechs, d, t)
}

/// The declared role of a target in active stealth armour is its true one; for others `named` stands, as before.
pub fn role(mechs: &[Mech], d: &WeaponDeclaration, t: usize, named: bool) -> bool {
    if no_secondary(&mechs[t]) { is_secondary(mechs, d, t) } else { named }
}

/// How the split search may add `second` to a volley at `first`: `None` not at all, else whether `second` is asked as a
/// secondary target. `first_mask`: the guns that fire at `first`.
pub fn split_role(mechs: &[Mech], i: usize, posture: i8, first: usize, first_mask: u32, second: usize) -> Option<bool> {
    if !no_secondary(&mechs[first]) && !no_secondary(&mechs[second]) {
        return Some(true);
    }
    let swapped = swaps(mechs, i, posture, first, first_mask, second);
    let (first, second) = (&mechs[first], &mechs[second]);
    (!no_secondary(if swapped { first } else { second })).then_some(!swapped)
}

/// Before a volley is published: a split that turns active stealth armour into the secondary target loses its second target.
pub fn settle_split(mechs: &[Mech], d: &mut WeaponDeclaration) {
    let Some(s) = d.secondary_target_idx else { return };
    if split_refused(mechs, d, d.target_idx) || split_refused(mechs, d, s) {
        let spotter = crate::spotter_plan::named(d);
        *d = crate::spotter_plan::withdraw_weapons(*d, d.secondary_weapon_mask & !d.weapon_mask);
        crate::spotter_plan::set_named(d, spotter);
    }
}

// ---- calculator ----

/// Untuned: the movement of both sides in a forecast of next turn's fire.
const MOVES: i32 = 2;
/// Expected damage of `a`'s ready weapons on `t` at `dist`, next turn. `(damage, heat)`.
fn volley(a: &Mech, t: &Mech, dist: i32, ecm: EcmFlags) -> (f32, f32) {
    let mut sum = (0.0, 0.0);
    for w in (0..a.num_weapons as usize).filter(|&w| a.weapon_ready(w)) {
        let wt = a.weapons[w].wtype;
        let shot = crate::fire6::altered(a, w, crate::combat::BIN_AUTO);
        let spec = shot.map_or_else(|| wt.spec(), |s| s.spec);
        let Some(range) = crate::c3net6::range(wt, dist, false, false, ecm) else { continue };
        let hit = shot.map_or_else(|| crate::table6::hit_at(a, w, t, dist, false, 0, false, ecm), |s| s.on_hit(t, false, ecm));
        let tn = i32::from(a.gunnery) + MOVES + 1 + range + i32::from(spec.to_hit_mod)
            + target_mod(t, band(wt, dist, false)) + own_mod(a);
        sum.0 += prob_2d6(tn) * hit;
        sum.1 += f32::from(spec.heat) * f32::from(spec.max_shots.max(1));
    }
    sum
}

/// What next turn is worth to `m`, a copy of `mechs[i]` with its switches set: fire taken, own fire cut by heat or lost
/// guidance, cover given to friends. Points of damage, untuned.
fn next_turn(board: &Board, mechs: &[Mech], i: usize, m: &Mech) -> f32 {
    let friends = mechs.iter().filter(|f| f.alive && f.team == m.team).count().max(1) as f32;
    let foes: Vec<&Mech> = mechs.iter().filter(|e| e.alive && e.team != m.team).collect();
    if foes.is_empty() {
        return 0.0;
    }
    let own = if self_jam(m) { ecm6::JAMMED_SHOOTER } else { EcmFlags::NONE };
    // Void-Signature: a unit that uses it stands still or walks.
    let mut still = *m;
    (still.hexes_moved, still.move_mode) = (2, MoveMode::Walk);
    let (mut taken, mut best, mut heat_of_best) = (0.0f32, 0.0f32, 0.0f32);
    for e in &foes {
        let now = m.pos.distance(e.pos);
        let ranges = [(now - 6).max(1), (now - 2).max(1), now + 2];
        let incoming = crate::c3net6::forecast(board, mechs, e, &still, false);
        let outgoing = crate::c3net6::forecast(board, mechs, m, e, own);
        for d in ranges {
            taken += volley(e, &still, d, incoming).0 / (3.0 * friends);
            let (dmg, heat) = volley(m, e, d, outgoing);
            if dmg > best {
                (best, heat_of_best) = (dmg, heat);
            }
        }
    }
    // The share of the volley that is worth its heat, by the bots' own price of an end-of-turn heat.
    let start = i32::from(m.heat) + i32::from(m.engine_heat()) + MOVES + i32::from(heat(m)) - i32::from(m.base_cooling())
        - i32::from(crate::terrain6::snow_cooling(board, m));
    let ammo = if m.has_live_ammo() { crate::struct6::heat_blast_share(m) } else { 0.0 };
    let weights = crate::queen_planner::PlannerConfig::default().w;
    let kept = (0..=4)
        .map(|q| {
            let share = q as f32 / 4.0;
            let end = start + (heat_of_best * share).round() as i32;
            best * share - crate::queen_planner::heat_cost(m, &weights, end, ammo)
        })
        .fold(f32::NEG_INFINITY, f32::max);
    kept - taken + ecm6::cover_value(board, mechs, i, m)
}

/// Value of answer `on` for the system `bit` in the switch step: with the best answers to the questions that still follow,
/// so that systems which add up are judged together.
pub fn switch_value(board: &Board, mechs: &[Mech], i: usize, bit: u16, on: u8) -> f32 {
    let later = switches(&mechs[i]).into_iter().filter(|&b| b > bit).fold(0, |a, b| a | b);
    let mut m = mechs[i];
    Question::System(bit).set(&mut m, on);
    m.shutdown = false;
    let fixed = m.x6().sys_on & !later;
    let mut best = f32::NEG_INFINITY;
    let mut set = later;
    loop {
        m.x6_mut().sys_on = fixed | set;
        best = best.max(next_turn(board, mechs, i, &m));
        if set == 0 {
            return best;
        }
        set = (set - 1) & later;
    }
}
