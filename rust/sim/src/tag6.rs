//! The TAG step (`TAG_STEP`) between the Movement Phase and the Ranged Attack Phase (Core pp.53, 70, 200).
use crate::combat::{prob_2d6, team_order, weapon_to_hit_full, WeaponDeclaration, ARMS_REVERSED};
use crate::hex::Board;
use crate::mech::*;
use crate::rng::Rng;
use crate::equipment_switches::{EquipmentSwitches, TAG_STEP};
use std::cell::Cell;

/// One unit's turn. Reading E10-R4, provisional: one target a turn, and every TAG that can reach it fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagShot {
    pub unit: usize,
    /// A torso twist or `ARMS_REVERSED` taken just before the shot; 0 leaves the choice to the Ranged Attack Phase.
    pub posture: i8,
    /// Mask of the TAGs fired; 0 = pass.
    pub weapons: u32,
    pub target: usize,
}

impl TagShot {
    pub const fn pass(unit: usize) -> Self {
        Self { unit, posture: 0, weapons: 0, target: unit }
    }

    fn fired(&self) -> impl Iterator<Item = usize> {
        let mask = self.weapons;
        (0..MAX_WEAPONS).filter(move |&w| mask >> w & 1 == 1)
    }
}

thread_local! {
    /// The target number of a TAG is asked for in its step. Read only for a TAG while the switch is on.
    static STEP: Cell<bool> = const { Cell::new(false) };
}
struct InStep(bool);
impl Drop for InStep {
    fn drop(&mut self) {
        STEP.with(|c| c.set(self.0));
    }
}

/// TAG belongs to its own step, not to a volley.
#[inline]
pub fn barred(sw: EquipmentSwitches, w: WeaponType) -> bool {
    w.is_tag() && sw.on(TAG_STEP) && !STEP.with(Cell::get)
}

/// Target number of the TAG `w` of unit `i` at unit `t`; `None` above 12.
pub fn to_hit(board: &Board, mechs: &[Mech], i: usize, t: usize, w: usize, posture: i8) -> Option<i32> {
    let _step = InStep(STEP.with(|c| c.replace(true)));
    let (tn, ..) = weapon_to_hit_full(board, mechs, i, t, w, posture, false)?;
    (tn <= 12).then_some(tn)
}

/// Units with a turn in the step. TAG is an attack for whatever forbids attacks (Core p.200).
pub fn takes_turn(m: &Mech) -> bool {
    m.has_tag && m.alive && !m.shutdown && !m.pilot_unconscious && m.charge.is_none() && m.walk_on == 0 && !m.sensors_blind()
        && (0..m.num_weapons as usize).any(|w| m.weapons[w].wtype.is_tag() && m.weapon_ready(w))
}

/// Every legal turn of unit `i`, the pass first.
pub fn menu(board: &Board, mechs: &[Mech], i: usize) -> Vec<TagShot> {
    let m = &mechs[i];
    let mut out = vec![TagShot::pass(i)];
    for (target, t) in mechs.iter().enumerate() {
        if !t.alive || t.team == m.team || t.walk_on != 0 {
            continue;
        }
        for &posture in crate::quad6::twists(m) {
            let weapons = (0..m.num_weapons as usize)
                .filter(|&w| m.weapons[w].wtype.is_tag() && to_hit(board, mechs, i, target, w, posture).is_some())
                .fold(0u32, |a, w| a | 1 << w);
            if weapons != 0 {
                out.push(TagShot { unit: i, posture, weapons, target });
            }
        }
    }
    out
}

/// The posture taken with TAG stands for the whole turn (Core p.53).
pub fn posture(m: &Mech) -> i8 {
    if m.arms_reversed { ARMS_REVERSED } else if crate::quad6::has_turret(m) { crate::quad6::turret_posture(m)[0] } else { m.torso_twist }
}

fn take(m: &mut Mech, posture: i8) {
    m.x6_mut().tag_used = true;
    if posture != 0 {
        m.x6_mut().tag_posture = true;
        if m.is_quad() {
            return crate::quad6::turn_turret(m, posture);
        }
        m.arms_reversed = posture == ARMS_REVERSED;
        m.torso_twist = if m.arms_reversed { 0 } else { posture };
        m.twisted_in_weapon_phase = m.torso_twist != 0;
    }
}

/// A hit: `Mech::tagged` of the shooter, as main has it.
fn designate(mechs: &mut [Mech], i: usize, t: usize) {
    mechs[i].tagged = Some(t);
}

/// The team of each turn, in order. Which of its units acts is the side's choice.
pub fn turns(mechs: &[Mech], loser: u8) -> Vec<u8> {
    team_order(mechs, loser, 1 - loser, takes_turn).into_iter().map(|i| mechs[i].team).collect()
}

/// Units of `team` still to act.
pub fn pool(mechs: &[Mech], team: u8, made: &[TagShot]) -> Vec<usize> {
    (0..mechs.len()).filter(|&i| mechs[i].team == team && takes_turn(&mechs[i]) && !made.iter().any(|d| d.unit == i)).collect()
}

/// `choose(board, mechs, made, pool)` gives the turn of one unit of the pool; earlier turns are public. An answer that is no
/// legal turn is a pass. The rolls are made when all have declared. Without the switch or a TAG on the board: no dice.
pub fn step(board: &Board, mechs: &mut [Mech], loser: u8, rng: &mut Rng,
            choose: &mut dyn FnMut(&Board, &[Mech], &[TagShot], &[usize]) -> TagShot) {
    if !board.switches.on(TAG_STEP) {
        return;
    }
    let mut made: Vec<TagShot> = vec![];
    for team in turns(mechs, loser) {
        let open = pool(mechs, team, &made);
        let Some(&first) = open.first() else { continue };
        let mut d = choose(board, mechs, &made, &open);
        if !open.contains(&d.unit) {
            d = TagShot::pass(first);
        } else if !menu(board, mechs, d.unit).contains(&d) {
            d = TagShot::pass(d.unit);
        }
        declare(mechs, &d);
        made.push(d);
    }
    resolve(board, mechs, &made, rng);
}

/// The posture is taken at once; the roll waits for `resolve`.
pub fn declare(mechs: &mut [Mech], d: &TagShot) {
    if d.weapons != 0 {
        take(&mut mechs[d.unit], d.posture);
    }
}

/// Two dice for each TAG fired, in the order of the declarations.
pub fn resolve(board: &Board, mechs: &mut [Mech], made: &[TagShot], rng: &mut Rng) {
    for d in made {
        for w in d.fired() {
            let tn = to_hit(board, mechs, d.unit, d.target, w, d.posture);
            // A TAG never fires in the volley, so its number there is free.
            crate::keyed_dice::split(rng, crate::keyed_dice::For::HitRoll, d.unit, w);
            let roll = i32::from(rng.roll_2d6());
            if tn.is_some_and(|tn| roll >= tn) {
                designate(mechs, d.unit, d.target);
            }
        }
    }
}

/// End of the turn. `Mech::tagged` is cleared by main.
#[inline]
pub fn clear(m: &mut Mech) {
    if m.x6().tag_used {
        let mut x = m.x6_mut();
        (x.tag_used, x.tag_posture) = (false, false);
    }
}

/// A TAG of `team` designated `target` this turn.
pub fn tagged(mechs: &[Mech], team: u8, target: usize) -> bool {
    mechs.iter().any(|m| m.team == team && m.tagged == Some(target))
}

// ---- spotting (Core p.70, erratum E05) ----

/// A unit whose TAG hit spots that target and no other.
#[inline]
pub fn may_spot(m: &Mech, target: usize) -> bool {
    m.tagged.is_none_or(|t| t == target)
}

// ---- Ranged Attack Phase ----

/// The twists open to a unit in the Ranged Attack Phase.
#[inline]
pub fn twists<'a>(m: &Mech, free: &'a [i8]) -> &'a [i8] {
    if !m.x6().tag_posture {
        return free;
    }
    if crate::quad6::has_turret(m) {
        return crate::quad6::turret_posture(m);
    }
    match posture(m) {
        -1 => &[-1],
        1 => &[1],
        ARMS_REVERSED => &[ARMS_REVERSED],
        _ => &[0],
    }
}

/// The posture taken with TAG stands. `mounts`: every weapon of the volley, hex attacks included. A TAG among them is refused by
/// `barred`, in the to-hit number.
pub fn check(m: &Mech, mounts: u32, twist: i8) -> Result<(), &'static str> {
    if m.x6().tag_posture && twist != posture(m) && (mounts != 0 || twist != 0) {
        return Err("posture already taken with TAG");
    }
    Ok(())
}

/// Forecast declarations made to keep the postures and to hold no TAG; `None` if nothing changes.
pub fn settle_all(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> Option<Vec<WeaponDeclaration>> {
    if !board.switches.on(TAG_STEP) {
        return None;
    }
    let tags = |m: &Mech| (0..m.num_weapons as usize).filter(|&w| barred(board.switches, m.weapons[w].wtype)).fold(0u32, |a, w| a | 1 << w);
    let legal = |d: &WeaponDeclaration| {
        let m = &mechs[d.attacker_idx];
        (d.weapon_mask | d.secondary_weapon_mask) & tags(m) == 0 && (!m.x6().tag_posture || d.posture() == posture(m))
    };
    if decls.iter().all(legal) {
        return None;
    }
    let mut out = decls.to_vec();
    for d in out.iter_mut().filter(|d| !legal(d)) {
        let m = &mechs[d.attacker_idx];
        let tags = tags(m);
        if (d.weapon_mask | d.secondary_weapon_mask) & tags != 0 {
            let spotter = crate::spotter_plan::named(d);
            *d = crate::spotter_plan::withdraw_weapons(*d, tags);
            if d.weapon_mask != 0 {
                crate::spotter_plan::set_named(d, spotter);
            }
        }
        pose(m, d);
    }
    Some(out)
}

/// A forecast that fires nothing may name no posture; a hex attack added to it needs the one taken.
pub fn pose(m: &Mech, d: &mut WeaponDeclaration) {
    if m.x6().tag_posture {
        d.set_posture(posture(m));
    }
}

/// The start of the phase forgets last turn's twist, not the one taken with TAG.
pub fn keep_postures(mechs: &mut [Mech]) {
    for m in mechs.iter_mut().filter(|m| m.x6().tag_posture) {
        m.twisted_in_weapon_phase = m.torso_twist != 0;
    }
}

// ---- calculator ----

/// Untuned: share of its own volley that the +1 of ordinary spotting costs a unit.
const OWN_POINT: f32 = 0.12;

fn fires_indirectly(m: &Mech) -> bool {
    m.alive && !m.shutdown && !m.pilot_unconscious && m.walk_on == 0
        && (0..m.num_weapons as usize).any(|w| m.weapon_ready(w) && crate::fire6::may_fire_indirectly(m, w))
}

/// Has semi-guided missiles to fire: a tagged target is easier for them, in sight or not.
fn seeks(m: &Mech) -> bool {
    m.alive && !m.shutdown && !m.pilot_unconscious && m.walk_on == 0
        && (0..m.num_weapons as usize).any(|w| m.weapon_ready(w) && crate::fire6::munitions(m, w).contains(&Munition::SemiGuided))
}

/// Expected damage of the side's next volleys, each unit at its best target.
fn side_value(board: &Board, mechs: &[Mech], team: u8) -> f32 {
    let best = |i: usize| {
        (0..mechs.len())
            .filter(|&t| mechs[t].alive && mechs[t].team != team && mechs[t].walk_on == 0)
            .map(|t| crate::bot::best_salvo_vs_target_full(board, mechs, i, None, t, None, 13, None).0)
            .fold(0.0, f32::max)
    };
    (0..mechs.len()).filter(|&i| mechs[i].alive && mechs[i].team == team && mechs[i].walk_on == 0).map(best).sum()
}

/// What the shot is worth to its side: the designation, less the fixed posture and the lost freedom to spot. No dice.
/// Nothing if no friend could use the spot and nobody has semi-guided missiles.
pub fn tag_value(board: &Board, mechs: &[Mech], d: &TagShot) -> f32 {
    let team = mechs[d.unit].team;
    let spotted = (0..mechs.len()).any(|f| {
        f != d.unit && mechs[f].team == team && fires_indirectly(&mechs[f])
            && !crate::los::combat_los(board, &mechs[f], &mechs[d.target]).has_los
    });
    let guidance = crate::artillery_plan::designation(board, mechs, team, d.target);
    if d.weapons == 0 || guidance == 0.0 && !spotted && !mechs.iter().any(|m| m.team == team && seeks(m)) {
        return 0.0;
    }
    let miss = d.fired().filter_map(|w| to_hit(board, mechs, d.unit, d.target, w, d.posture))
        .fold(1.0, |p, tn| p * (1.0 - prob_2d6(tn)));
    let mut after = mechs.to_vec();
    take(&mut after[d.unit], d.posture);
    let missed = side_value(board, &after, team);
    designate(&mut after, d.unit, d.target);
    let own = crate::bot::best_salvo_vs_target_full(board, &after, d.unit, None, d.target, None, 13, None).0;
    let hit = side_value(board, &after, team) + guidance + if spotted { OWN_POINT * own } else { 0.0 };
    miss * missed + (1.0 - miss) * hit - side_value(board, mechs, team)
}

/// `choose` for a host that hears of each turn as it is made, the live game: `mechs` as they stood before the turns `made`.
/// `None` without the switch, or if no unit of `pool` has a turn left.
pub fn next_turn(board: &Board, mechs: &[Mech], made: &[TagShot], pool: &[usize]) -> Option<TagShot> {
    if !board.switches.on(TAG_STEP) {
        return None;
    }
    let mut units = mechs.to_vec();
    made.iter().for_each(|d| declare(&mut units, d));
    let open: Vec<usize> = pool.iter().copied().filter(|&i| takes_turn(&units[i]) && !made.iter().any(|d| d.unit == i)).collect();
    (!open.is_empty()).then(|| best_shot(board, &units, &open, true))
}

/// The bots' turn, one rule for every role: the most valuable shot of the pool, else a pass.
pub fn choose(board: &Board, mechs: &[Mech], pool: &[usize]) -> TagShot {
    best_shot(board, mechs, pool, false)
}

fn best_shot(board: &Board, mechs: &[Mech], pool: &[usize], live: bool) -> TagShot {
    let mut best = (1e-3, TagShot::pass(pool[0]));
    let team = mechs[pool[0]].team;
    if crate::artillery_plan::needs_tag(board, mechs, team)
        || mechs.iter().any(|m| m.team == team && (fires_indirectly(m) || seeks(m))) {
        for mut d in pool.iter().flat_map(|&i| menu(board, mechs, i)) {
            // The live TAG row has twist and arm flip, but no turret turn.
            // A locked turret already bears at its offset without an order.
            if live && d.posture > crate::quad6::TURRET {
                if mechs[d.unit].x6().turret_locked == 0 {
                    continue;
                }
                d.posture = 0;
            }
            let v = tag_value(board, mechs, &d);
            if v > best.0 {
                best = (v, d);
            }
        }
    }
    best.1
}
