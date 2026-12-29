//! Aimed shots with a targeting computer (Core pp.70, 200-201).
use crate::bot::AimPlan;
use crate::combat::{aimed_shot, is_rapid_fire, prob_2d6, rapid_fire_shots, weapon_to_hit_full, AimedShot, NO_AIM};
use crate::hex::Board;
use crate::los::Arc;
use crate::mech::{
    Mech, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_HD, LOC_LA, LOC_LL, LOC_LT, LOC_RA, LOC_RL, LOC_RT,
};

fn linked(a: &Mech, w: usize) -> bool {
    a.has_targeting_computer && a.weapons[w].wtype.uses_targeting_computer()
}

/// Whether the bots aim at targets that can move. Off: more damage is nearly always better. BOT_AIM_MOBILE=1 turns it on.
pub fn at_mobile_targets() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BOT_AIM_MOBILE").is_ok_and(|v| v == "1"))
}

/// May the target be aimed at for its state alone: immobile, or mobile with the computer's help? The computer cannot aim at
/// a head and does not help pulse weapons to aim.
pub fn aimable(a: &Mech, t: &Mech, w: usize, loc: usize) -> bool {
    t.is_immobile() || linked(a, w) && !a.weapons[w].wtype.is_pulse() && loc != LOC_HD
}

/// What the aim adds to the ordinary target number, which holds the computer's -1 and an immobile target's -4. The head of
/// an immobile target is aimed at without the computer: +3 in place of both (Core p.200).
pub fn aim_mod(a: &Mech, t: &Mech, w: usize, loc: usize) -> i32 {
    let head = if loc == LOC_HD { 4 + 3 } else { 0 };
    if !t.is_immobile() {
        return i32::from(linked(a, w)) + 3;
    }
    if !linked(a, w) {
        return head;
    }
    head + i32::from(loc == LOC_HD || a.weapons[w].wtype.is_pulse())
}

/// A planner that scores targets by expected damage alone must not count a deliberate aim as a loss.
pub fn score_delta(a: &Mech, p: &AimPlan) -> f32 {
    if a.has_targeting_computer && at_mobile_targets() { p.edmg_delta.max(0.0) } else { p.edmg_delta }
}

/// Chance of each location on the hit table (Core p.74), in 36ths. A quad's front legs have the places of the arms.
pub(crate) fn shares(arc: Arc) -> [f32; 8] {
    let mut s = [0.0; 8];
    let set: [(usize, u8); 8] = match arc {
        Arc::Front | Arc::Rear => {
            [(LOC_HD, 1), (LOC_CT, 7), (LOC_LT, 5), (LOC_RT, 5), (LOC_LA, 5), (LOC_RA, 5), (LOC_LL, 4), (LOC_RL, 4)]
        }
        Arc::Left => {
            [(LOC_HD, 1), (LOC_CT, 5), (LOC_LT, 7), (LOC_RT, 4), (LOC_LA, 7), (LOC_RA, 3), (LOC_LL, 7), (LOC_RL, 2)]
        }
        Arc::Right => {
            [(LOC_HD, 1), (LOC_CT, 5), (LOC_RT, 7), (LOC_LT, 4), (LOC_RA, 7), (LOC_LA, 3), (LOC_RL, 7), (LOC_LL, 2)]
        }
    };
    for (l, n) in set {
        s[l] = f32::from(n) / 36.0;
    }
    s
}

#[derive(Clone, Copy)]
struct Choice {
    /// `None`: the ordinary shot at the declared rate.
    aim: Option<usize>,
    total: f32,
    on: [f32; 8],
}

/// Worth of a destroyed leg beside a kill (1.0): a fall and the lost movement. Untuned.
const LEG_WORTH: f32 = 0.5;

/// What losing `loc` costs `t`, as a share of a kill.
fn worth(t: &Mech, loc: usize) -> f32 {
    if t.is_leg(loc) { LEG_WORTH } else { part(t, loc) }
}

/// The share of its fire that `t` loses with `loc`.
pub(crate) fn part(t: &Mech, loc: usize) -> f32 {
    let arm = match loc {
        LOC_LT => LOC_LA,
        LOC_RT => LOC_RA,
        _ => loc,
    };
    let (mut here, mut all) = (0.0f32, 0.0f32);
    for w in (0..t.num_weapons as usize).filter(|&w| t.weapon_ready(w)) {
        let d = t.weapons[w].wtype.expected_damage_on_hit();
        all += d;
        let at = t.weapons[w].loc as usize;
        if at == loc || at == arm || t.weapons[w].second_loc().is_some_and(|l| l == loc || l == arm) {
            here += d;
        }
    }
    if all > 0.0 { here / all } else { 0.0 }
}

/// Aims for the weapons of `mask`, each weapon choosing for itself: a shot aimed at a mobile target is 4 harder but puts half
/// of its hits on one location. Value = `k` x expected damage + the kill bonus of `bot::plan_aim` + the same form, scaled by
/// `worth`, for limbs and side torsos. `None`: no aim is strictly better than the ordinary volley. No dice.
#[allow(clippy::too_many_arguments)]
pub fn plan_aim(
    board: &Board, mechs: &[Mech], a_idx: usize, t_idx: usize, twist: i8, secondary: bool, mask: u32, single_mask: u32, k: f32,
) -> Option<AimPlan> {
    let (a, t) = (&mechs[a_idx], &mechs[t_idx]);
    if mask == 0 || !t.alive {
        return None;
    }
    let dist = a.pos.distance(t.pos);
    let arc = crate::los::combat_arc(board, a, t);
    let (share, legs) = (shares(arc), crate::quad6::leg_hit_frac(t, arc));

    struct Shot {
        w: usize,
        double: bool,
        heat: u8,
        choices: Vec<Choice>,
    }
    let mut shots: Vec<Shot> = Vec::new();
    let mut heats = crate::heat_worth::Heats::on(board, t);
    for w in (0..a.num_weapons as usize).filter(|w| mask & (1u32 << w) != 0) {
        let Some((tn, cover, indirect)) = weapon_to_hit_full(board, mechs, a_idx, t_idx, w, twist, secondary) else {
            continue;
        };
        let wt = a.weapons[w].wtype;
        let spec = wt.spec();
        let double = is_rapid_fire(&spec) && single_mask & (1u32 << w) == 0 && a.ammo_for(wt) >= 2;
        let hit = prob_2d6(tn);
        let heat_hit = if crate::heat_worth::flamer_cover(wt, cover) { hit * (1.0 - legs) } else { hit };
        let full = crate::fire6::expected(board, mechs, a, t, w, 0, indirect)
            + heats.add(wt, heat_hit) / heat_hit.max(1e-6);
        let one = if is_rapid_fire(&spec) { f32::from(wt.damage_at_range(dist)) * crate::armour6::weapon_worth(t, wt, dist) } else { full };
        let e = prob_2d6(tn) * if double { full } else { one };
        let mut choices = vec![Choice {
            aim: None,
            total: e * if cover { 1.0 - legs } else { 1.0 },
            on: std::array::from_fn(|l| if cover && t.is_leg(l) { 0.0 } else { e * share[l] }),
        }];
        let floating = board.floating_crits.then(|| {
            let (on, _) = crate::aim_plan::lands_on(board, a, t, w, cover, &share, arc);
            let landed: f32 = on.iter().sum();
            choices[0].total = e * landed;
            choices[0].on = on.map(|p| e * p);
            on.map(|p| p / landed)
        });
        // Core p.70: only a single shot can be aimed; an Ultra AC may give up its second one.
        let single = is_rapid_fire(&spec) || rapid_fire_shots(a, w, single_mask & (1u32 << w) != 0) == 1;
        for loc in (0..8).filter(|_| single) {
            let AimedShot::At(_, tn) = aimed_shot(board, a, t, w, loc as u8, 1, tn, cover, indirect) else { continue };
            let e = prob_2d6(tn) * one;
            choices.push(Choice {
                aim: Some(loc),
                total: e,
                on: std::array::from_fn(|l| {
                    let table = if let Some(on) = floating {
                        on[l]
                    } else if !cover {
                        share[l]
                    } else if t.is_leg(l) {
                        0.0
                    } else {
                        share[l] / (1.0 - legs)
                    };
                    e * 0.5 * (table + f32::from(l == loc))
                }),
            });
        }
        shots.push(Shot { w, double, heat: spec.heat, choices });
    }
    if shots.iter().all(|s| s.choices.len() == 1) {
        return None;
    }

    let rear = |front: usize, back: usize| if arc == Arc::Rear { back } else { front };
    let left: [f32; 8] = std::array::from_fn(|l| {
        let panel = match l {
            LOC_CT => rear(LOC_CT, ARMOR_CTR),
            LOC_LT => rear(LOC_LT, ARMOR_LTR),
            LOC_RT => rear(LOC_RT, ARMOR_RTR),
            _ => l,
        };
        f32::from(t.armor[panel]) + crate::struct6::structure_points(t, l)
    });
    let st = t.engine_type.side_torso_engine_hits();
    let side = st > 0 && t.engine_hits.saturating_add(st) >= 3;
    let lethal: [bool; 8] =
        std::array::from_fn(|l| matches!(l, LOC_CT | LOC_HD) || side && matches!(l, LOC_LT | LOC_RT) && t.internal[l] > 0);
    let worth: [f32; 8] = std::array::from_fn(|l| if lethal[l] || t.internal[l] == 0 { 0.0 } else { worth(t, l) });

    // (value, expected damage, bonus)
    let value = |pick: &[usize]| {
        let (mut total, mut on) = (0.0f32, [0.0f32; 8]);
        for (s, &c) in shots.iter().zip(pick) {
            total += s.choices[c].total;
            for l in 0..8 {
                on[l] += s.choices[c].on[l];
            }
        }
        let form = |l: usize| {
            if on[l] >= left[l] { 7.5 } else { 4.0 * (on[l] / left[l].max(1.0)).clamp(0.0, 1.0).powi(2) }
        };
        let kill = (0..8).filter(|&l| lethal[l]).map(form).fold(0.0, f32::max);
        let bonus = kill + (0..8).filter(|&l| worth[l] > 0.0).map(|l| worth[l] * form(l)).sum::<f32>();
        (k * total + bonus, total, bonus)
    };

    let base_pick = vec![0usize; shots.len()];
    let base = value(&base_pick);
    let mut best = (base, base_pick);
    // From no aim and from every weapon at one location: improve weapon by weapon until nothing gains.
    for start in std::iter::once(None).chain((0..8).map(Some)) {
        let mut pick: Vec<usize> = shots
            .iter()
            .map(|s| start.and_then(|l| s.choices.iter().position(|c| c.aim == Some(l))).unwrap_or(0))
            .collect();
        if start.is_some() && pick.iter().all(|&c| c == 0) {
            continue;
        }
        let mut now = value(&pick);
        for _ in 0..3 {
            let mut changed = false;
            for i in 0..shots.len() {
                let mut kept = pick[i];
                for c in 0..shots[i].choices.len() {
                    pick[i] = c;
                    let v = value(&pick);
                    if v.0 > now.0 {
                        (now, kept, changed) = (v, c, true);
                    }
                }
                pick[i] = kept;
            }
            if !changed {
                break;
            }
        }
        if now.0 > best.0.0 {
            best = (now, pick);
        }
    }
    let (now, pick) = best;
    if pick.iter().all(|&c| c == 0) {
        return None;
    }
    crate::los::count_rule(crate::los::RULE_AIMED_SHOT);
    let mut plan = AimPlan { aim: NO_AIM, single_mask, edmg_delta: now.1 - base.1, kill_bonus: now.2, heat_saved: 0, switched: crate::loads::Reload::NONE };
    for (s, &c) in shots.iter().zip(&pick) {
        if let Some(l) = s.choices[c].aim {
            plan.aim[s.w] = l as u8;
            if s.double {
                plan.single_mask |= 1u32 << s.w;
                plan.heat_saved += s.heat;
            }
        }
    }
    Some(plan)
}
