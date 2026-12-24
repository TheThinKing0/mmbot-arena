//! Which location each weapon aims at when the target is immobile (Core p.70): the volley that is worth most in expected
//! damage, the chance of a kill this turn and what else it takes from the target. No dice.
use crate::aiming::{part, shares};
use crate::bot::AimPlan;
use crate::combat::{aimed_shot, is_rapid_fire, prob_2d6, rapid_fire_shots, weapon_to_hit_full, AimedShot, NO_AIM};
use crate::hex::Board;
use crate::los::Arc;
use crate::mech::{
    inward_location, CritSlot, Mech, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_HD, LOC_LL, LOC_LT, LOC_RL, LOC_RT,
};

/// What the aims are chosen for, in points of damage: a kill, and all the damage that one still needs. In duels with a target that stands still for a turn, 100 and 50 killed at once twice as often at short range
/// as release 0.1, and needed the fewest volleys of the weights tried.
const KILL: f32 = 100.0;
const PROGRESS: f32 = 50.0;
/// A leg, all the target's guns, and the last leg: without it the target stays immobile, for aimed shots every turn.
const LEG: f32 = 10.0;
const GUNS: f32 = 10.0;
const LAST_LEG: f32 = 40.0;
/// Expected critical hits of one roll (Core p.86): one on 8-9, two on 10-11, three on 12.
pub(crate) const HITS_PER_ROLL: f32 = (9.0 + 2.0 * 5.0 + 3.0) / 36.0;

/// BOT_AIM_CHOICE=0 turns it off: the aim of release 0.1 (`bot::plan_aim`). This one is better against a target within a few
/// hexes and as good elsewhere.
fn wanted() -> bool {
    !std::env::var("BOT_AIM_CHOICE").is_ok_and(|v| v == "0")
}
thread_local! {
    static ON: std::cell::Cell<bool> = std::cell::Cell::new(wanted());
}
pub fn on() -> bool {
    ON.with(|c| c.get())
}
/// Another setting on this thread, for tests and comparisons.
pub fn set_on(v: bool) {
    ON.with(|c| c.set(v));
}

/// One way to fire a weapon: its aim, its load, and what may land: (chance, points, chance of each location).
#[derive(Clone)]
struct Way {
    aim: Option<usize>,
    switched: bool,
    single: bool,
    damage: f32,
    groups: Vec<(f32, u8, [f32; 8])>,
}

/// What the target's locations hold.
struct Place {
    armor: usize,
    left: usize,
    /// Its loss destroys the target.
    lethal: bool,
    /// Worth of its loss, if it is not lethal.
    worth: f32,
    /// Of one critical hit here: the chance that it kills at once, and that it is on the engine.
    fatal: f32,
    engine: f32,
}

/// Whether the loss of `l` destroys `t`.
pub(crate) fn lethal(t: &Mech, l: usize) -> bool {
    let sides = t.engine_type.side_torso_engine_hits();
    match l {
        LOC_CT => true,
        LOC_HD => !t.torso_cockpit(),
        LOC_LT | LOC_RT => sides > 0 && t.engine_hits.saturating_add(sides) >= 3,
        _ => false,
    }
}

/// The part of an explosion in `l` that reaches the structure (Core pp.96-97).
pub(crate) fn blast(t: &Mech, l: usize, points: u32) -> u32 {
    points.min(if t.has_case_ii[l] { 1 } else if t.has_case[l] { 10 } else { 20 })
}

/// Whether an explosion of `points` in `l` destroys the target.
pub(crate) fn blast_kills(t: &Mech, l: usize, points: u32) -> bool {
    let (mut l, mut rest) = (l, blast(t, l, points));
    loop {
        if rest < u32::from(t.internal[l]) {
            return false;
        }
        if lethal(t, l) {
            return true;
        }
        rest -= u32::from(t.internal[l]);
        match inward_location(l) {
            Some(next) if !t.has_case[l] && !t.has_case_ii[l] => l = next,
            _ => return false,
        }
    }
}

fn places(t: &Mech, arc: Arc) -> [Option<Place>; 8] {
    let lethal = |l: usize| lethal(t, l);
    std::array::from_fn(|l| {
        if t.internal[l] == 0 {
            return None;
        }
        let armor = usize::from(t.armor[match l {
            LOC_CT if arc == Arc::Rear => ARMOR_CTR,
            LOC_LT if arc == Arc::Rear => ARMOR_LTR,
            LOC_RT if arc == Arc::Rear => ARMOR_RTR,
            _ => l,
        }]);
        let (mut slots, mut fatal, mut engine) = (0.0f32, 0.0, 0.0);
        for k in (0..t.crit_counts[l] as usize).filter(|&k| !t.crit_hit[l][k] && t.crits[l][k] != CritSlot::Empty) {
            slots += 1.0;
            match t.crits[l][k] {
                CritSlot::Engine => engine += 1.0,
                CritSlot::Cockpit => fatal += 1.0,
                CritSlot::Ammo(b) => {
                    let b = t.ammo[b as usize];
                    let points = u32::from(b.shots) * b.wtype.ammo_explosion_dmg_per_shot();
                    if !b.destroyed && points > 0 && blast_kills(t, l, points) {
                        fatal += 1.0;
                    }
                }
                _ => {}
            }
        }
        // A flooded leg already carries nothing.
        let leg = match l {
            LOC_LL | LOC_RL if t.leg_unusable(l) => Some(0.0),
            LOC_LL | LOC_RL => Some(if t.leg_unusable(LOC_LL + LOC_RL - l) { LAST_LEG } else { LEG }),
            _ => None,
        };
        Some(Place {
            armor,
            // The sixth injury kills the MechWarrior.
            left: if l == LOC_HD && lethal(l) && t.pilot_hits >= 5 { 1 } else { armor + usize::from(t.internal[l]) },
            lethal: lethal(l),
            worth: if lethal(l) { 0.0 } else { leg.unwrap_or_else(|| GUNS * part(t, l)) },
            fatal: fatal / slots.max(1.0),
            engine: engine / slots.max(1.0),
        })
    })
}

/// Chance of `n` or more events of which `mean` are expected.
fn at_least(n: u8, mean: f32) -> f32 {
    let (mut term, mut below) = ((-mean).exp(), 0.0);
    for k in 0..n {
        below += term;
        term *= mean / f32::from(k + 1);
    }
    (1.0 - below).max(0.0)
}

/// What a volley does beside its damage: the chance of a kill, else the share of a kill's damage that it does, and losses.
fn outcome(volley: &[&Way], places: &[Option<Place>; 8], engine_hits: u8) -> [f32; 3] {
    let (mut lives, mut progress, mut losses) = (1.0f32, 0.0f32, 0.0f32);
    for (l, place) in places.iter().enumerate() {
        let Some(p) = place else { continue };
        // Chance of each amount of damage here, the last entry for all that destroy the location.
        let mut chance = [0.0f32; 256];
        chance[0] = 1.0;
        let (mut top, mut mean, mut rolls) = (0usize, 0.0f32, 0.0f32);
        for (hit, points, on) in volley.iter().flat_map(|w| &w.groups) {
            let (q, d) = (hit * on[l], usize::from(*points));
            if q <= 0.0 || d == 0 {
                continue;
            }
            mean += q * d as f32;
            for k in (0..=top.min(p.left - 1)).rev() {
                let c = chance[k] * q;
                chance[k] -= c;
                chance[(k + d).min(p.left)] += c;
                if k + d > p.armor {
                    rolls += c;
                }
            }
            top = (top + d).min(p.left);
        }
        let gone = chance[p.left];
        let hits = rolls * HITS_PER_ROLL;
        let by_hits = at_least(1, hits * p.fatal).max(at_least(3u8.saturating_sub(engine_hits).max(1), hits * p.engine));
        if p.lethal {
            lives *= 1.0 - gone;
            progress = progress.max((mean / p.left as f32).min(1.0));
        } else {
            losses += p.worth * gone;
        }
        lives *= 1.0 - by_hits;
    }
    [1.0 - lives, lives * progress, lives * losses]
}

/// The aims for the weapons of `mask`; each weapon may have its own, an LB-X autocannon may change its load for it, and an
/// Ultra autocannon may give up its second shot. `k` weighs expected damage. `None`: the ordinary volley is worth as much.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    board: &Board, mechs: &[Mech], a_idx: usize, t_idx: usize, twist: i8, secondary: bool, mask: u32, single_mask: u32, k: f32,
) -> Option<AimPlan> {
    let (a, t) = (&mechs[a_idx], &mechs[t_idx]);
    if mask == 0 || !t.alive || !t.is_immobile() {
        return None;
    }
    let arc = crate::los::combat_arc(board, a, t);
    let table = shares(arc);
    let other = crate::lbx::guns(&crate::lbx::other_loads(a, t, arc));
    let switched = crate::lbx::switched(mechs, a_idx, other);
    let mut guns: Vec<(usize, Vec<Way>)> = vec![];
    for w in (0..a.num_weapons as usize).filter(|w| mask >> w & 1 == 1) {
        let mut ways: Vec<Way> = vec![];
        for turn in 0..=(other >> w & 1) as usize {
            let mechs = if turn == 0 { mechs } else { &switched[..] };
            let a = &mechs[a_idx];
            let Some((tn, cover, indirect)) = weapon_to_hit_full(board, mechs, a_idx, t_idx, w, twist, secondary) else {
                continue;
            };
            let wt = a.weapons[w].wtype;
            let spec = wt.spec();
            let rapid = is_rapid_fire(&spec);
            let double = rapid && single_mask >> w & 1 == 0 && a.ammo_for(wt) >= 2;
            let full = wt.expected_damage_on_hit_with_mod(crate::combat::damage_distance(board, a, w, t),
                crate::guidance::cluster_mod(board, mechs, a, w, t, indirect));
            let one = wt.damage_at_range(crate::combat::damage_distance(board, a, w, t));
            // (chance beside a hit, points) of what one attack deals.
            let parts: Vec<(f32, u8)> = if spec.cluster_rack > 0 {
                let size = f32::from(one) * f32::from(spec.cluster_group.max(1));
                let (n, last) = ((full / size) as usize, full % size);
                let whole = std::iter::repeat_n((1.0, size as u8), n);
                whole.chain((last > 0.0).then_some((last / size, size as u8))).collect()
            } else if double {
                vec![(1.0, one), (full / f32::from(one) - 1.0, one)]
            } else if rapid || spec.max_shots <= 1 {
                vec![(1.0, one)]
            } else {
                vec![(full / f32::from(one) / f32::from(spec.max_shots), one); usize::from(spec.max_shots)]
            };
            let wet = crate::combat::strikes_wet_legs(board, a, t, w);
            let leg = |l: usize| matches!(l, LOC_LL | LOC_RL);
            let plain: [f32; 8] = std::array::from_fn(|l| match (leg(l), wet, cover) {
                (true, true, _) => 0.5,
                (false, true, _) | (true, _, true) => 0.0,
                _ => table[l],
            });
            let lands: f32 = plain.iter().sum();
            let sum = |p: &[(f32, u8)]| p.iter().map(|x| x.0 * f32::from(x.1)).sum::<f32>();
            let hit = prob_2d6(tn);
            ways.push(Way { aim: None, switched: turn == 1, single: false, damage: hit * lands * sum(&parts),
                groups: parts.iter().map(|&(c, d)| (hit * c, d, plain)).collect() });
            if !rapid && rapid_fire_shots(a, w, single_mask >> w & 1 == 1) != 1 {
                continue; // Core p.70: only a single shot can be aimed
            }
            for loc in 0..8 {
                let AimedShot::At(_, tn) = aimed_shot(board, a, t, w, loc as u8, 1, tn, cover, indirect) else { continue };
                let hit = prob_2d6(tn);
                let on = std::array::from_fn(|l| 0.5 * plain[l] / lands + 0.5 * f32::from(l == loc));
                ways.push(Way { aim: Some(loc), switched: turn == 1, single: double, damage: hit * f32::from(one), groups: vec![(hit, one, on)] });
            }
        }
        if !ways.is_empty() {
            guns.push((w, ways));
        }
    }
    if guns.iter().all(|g| g.1.iter().all(|w| w.aim.is_none())) {
        return None;
    }
    let places = places(t, arc);
    let value = |pick: &[usize]| {
        let volley: Vec<&Way> = guns.iter().zip(pick).map(|(g, &i)| &g.1[i]).collect();
        let damage = volley.iter().map(|w| w.damage).sum::<f32>();
        let [kill, progress, losses] = outcome(&volley, &places, t.engine_hits);
        // Between targets the planners weigh a kill as `queen_bot::expected_kill_bonus` does.
        (k * damage + KILL * kill + PROGRESS * progress + losses, damage, 7.5 * kill + 4.0 * progress * progress)
    };
    let plain = vec![0usize; guns.len()];
    let base = value(&plain);
    let mut best = (base, plain);
    // All weapons at one location, the best of these improved weapon by weapon.
    for loc in 0..8 {
        let pick: Vec<usize> = guns.iter().map(|g| g.1.iter().position(|w| w.aim == Some(loc)).unwrap_or(0)).collect();
        let v = value(&pick);
        if v.0 > best.0.0 {
            best = (v, pick);
        }
    }
    let (mut now, mut pick) = best;
    for _ in 0..2 {
        let before = now.0;
        for g in 0..guns.len() {
            let mut kept = pick[g];
            for way in 0..guns[g].1.len() {
                pick[g] = way;
                let v = value(&pick);
                if v.0 > now.0 {
                    (now, kept) = (v, way);
                }
            }
            pick[g] = kept;
        }
        if now.0 == before {
            break;
        }
    }
    if pick.iter().all(|&i| i == 0) {
        return None;
    }
    // Damage given up for a better chance of a kill does not make the target worth less.
    let mut plan = AimPlan { aim: NO_AIM, single_mask, edmg_delta: (now.1 - base.1).max(0.0), kill_bonus: now.2, heat_saved: 0, switched: 0 };
    for ((w, ways), &i) in guns.iter().zip(&pick) {
        let way = &ways[i];
        if let Some(loc) = way.aim {
            crate::los::count_rule(crate::los::RULE_AIMED_SHOT);
            plan.aim[*w] = loc as u8;
        }
        if way.single {
            plan.single_mask |= 1 << w;
            plan.heat_saved += a.weapons[*w].wtype.spec().heat;
        }
        plan.switched |= u32::from(way.switched) << w;
    }
    Some(plan)
}
