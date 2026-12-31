// Evaluation of a forecast post-movement position. Declarations and phase seeds are held fixed when alternatives are
// compared.
use move_planner::{PublicState, ShotOrders};
use bot_sim::{
    bot::choose_physical_declaration,
    combat::{
        apply_move, find_indirect_spotter_mod, kick_to_hit, melee_to_hit_on,
        prob_2d6, punch_to_hit_with_twist, resolve_heat_phase_on, resolve_physical_phase,
        resolve_weapon_phase, weapon_to_hit_full, weapon_to_hit_precomputed, PhysicalDeclaration,
        PhysicalKind, WeaponDeclaration,
    },
    hex::Board,
    los::{hit_arc, Arc},
    mech::{
        expected_cluster_hits, Mech, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_LA, LOC_LT,
        LOC_RA, LOC_RT,
    },
    movement::{enumerate_moves, with_scratch},
    rng::Rng,
    steps6,
};

use bot_sim::keyed_dice::evaluation_stream as stream;

/// Resolve joint orders, then choose physical attacks from the post-fire state. The orders were made after the steps before the
/// volley (`PublicState::before_fire`), whose loser of the Initiative this is too.
fn resolve(board: &mut Board, mechs: &mut [Mech], orders: &[WeaponDeclaration], seed: u64, rep: usize) {
    let loser = (seed & 1) as u8;
    resolve_weapon_phase(board, mechs, orders, &mut stream(seed, rep, 0));
    steps6::before_physical(board, mechs, loser, &mut steps6::Shared);
    let phys: Vec<_> = mechs
        .iter()
        .enumerate()
        .filter(|(_, m)| m.alive)
        .map(|(i, _)| choose_physical_declaration(board, mechs, i))
        .collect();
    resolve_physical_phase(board, mechs, &phys, &mut stream(seed, rep, 1));
    steps6::before_heat(board, mechs, loser, &mut steps6::Shared);
    resolve_heat_phase_on(board, mechs, &mut stream(seed, rep, 2));
    for m in mechs {
        m.arm_fired_this_turn = [false; 2];
        m.damage_taken_this_phase = 0;
    }
}

/// Armour + structure toward one enemy, over the front maximum for every facing. Losses enter as the share of live
/// output kept.
fn reserve(unit: &Mech, arc: Arc) -> f64 {
    let mut armor = unit.armor;
    if arc == Arc::Rear {
        for (front, rear) in [
            (LOC_CT, ARMOR_CTR),
            (LOC_LT, ARMOR_LTR),
            (LOC_RT, ARMOR_RTR),
        ] {
            armor[front] = armor[rear];
        }
    }
    // 2d6 location weights in HD,CT,LT,RT,LA,RA,LL,RL order. Rear hits use the rear torso armour.
    let weights = [
        [1, 7, 5, 5, 5, 5, 4, 4],
        [1, 5, 4, 7, 3, 7, 2, 7],
        [1, 5, 7, 4, 7, 3, 7, 2],
        [1, 7, 5, 5, 5, 5, 4, 4],
    ][arc as usize];
    let mut current = 0u32;
    let mut maximum = 0u32;
    for (i, w) in weights.into_iter().enumerate() {
        current += w * (armor[i] as u32 + unit.internal[i] as u32);
        maximum += w * (unit.max_armor[i] as u32 + unit.max_internal[i] as u32);
    }
    (current as f64 / maximum.max(1) as f64).min(1.)
}

/// Next-volley estimate: one target per volley, one torso twist, finite ammunition, heat-producing output scaled by
/// the sustainable cooling fraction.
fn output(cache: &mut Approaches, projected: bool, board: &Board, mechs: &[Mech], i: usize) -> f64 {
    let a = &mechs[i];
    if !a.alive || a.pilot_unconscious || a.shutdown {
        return 0.;
    }
    let hex = bot_sim::bldbridge6::underfoot(board, a);
    let water = hex.water;
    let bonus = if water >= 2 || water == 1 && a.prone {
        a.deep_water_cooling()
    } else if water == 1 {
        bot_sim::direct::leg_sinks_in_water(a)
    } else {
        bot_sim::ground::snow_cooling(hex, a)
    };
    let net = (a.base_cooling() as f64 + bonus as f64
        - f64::from(a.engine_heat())
        - if a.stealth_active { 10. } else { 0. }
        - a.movement_heat as f64)
        .max(0.);

                cache.volleys.resize_with(2 * mechs.len(), volley::Volley::default);
                let volley = &mut cache.volleys[2*i + projected as usize];
                volley.prepare(a, net, mechs.len());
                let mut best = 0f64;
    for (j, b) in mechs
        .iter()
        .enumerate()
        .filter(|(_, b)| b.alive && b.team != a.team)
    {
        let dist = a.pos.distance(b.pos);
        let armor = reserve(a, hit_arc(a.pos, a.facing, b.pos));
        let kick = kick_to_hit(board, a, b)
            .map(|tn| prob_2d6(tn) as f64 * a.kick_damage() as f64)
            .unwrap_or(0.);
        best = best.max(armor * kick);
        let los = bot_sim::los::unit_los(board, a, b);
        let spot = if los.has_los {
            None
        } else {
            find_indirect_spotter_mod(board, mechs, i, j)
        };
        if !los.has_los && spot.is_none() {
            continue;
        }
        let pair = bot_sim::c3net6::forecast(board, mechs, a, b, false);
        let a = if los.has_los { bot_sim::loads::at_range(a, dist, pair) } else { std::borrow::Cow::Borrowed(a) };
        let a = &*a;
        let ecm = if bot_sim::c3net6::linked(a) { pair } else { bot_sim::guidance::ecm_counts(board, mechs, a, b).into() };
        let guided = los.has_los && !bot_sim::guidance::jammed(board, mechs, a, b);

                let key = volley::Target::new(board,a,b,los,spot,ecm,guided);
                if let Some((old,power)) = volley.targets[j] {
                    if old == key {
                        best = best.max(armor * power);
                        continue;
                    }
                }
                let mut power = 0f64;
                for twist in -1..=1 {
            let (mut heat, mut free, mut hot) = (0f64, 0f64, 0f64);
            let mut heats = bot_sim::heat_worth::Heats::on(board, b);
            let mut prone_arm = None;
            let mut ammo = *a;
            for w in 0..a.num_weapons as usize {
                let Some((tn, _, _)) =
                    weapon_to_hit_precomputed(board, a, b, w, twist, false, los, spot, ecm)
                else {
                    continue;
                };
                let weapon = a.weapons[w];
                let loc = weapon.limb();
                if a.prone
                    && (loc == LOC_LA || loc == LOC_RA)
                    && *prone_arm.get_or_insert(loc) != loc
                {
                    continue;
                }
                let kind = weapon.wtype;
                let spec = kind.spec();
                let mut rounds = spec.max_shots.max(1);
                if spec.uses_ammo {
                    rounds = rounds.min(ammo.ammo_for(kind).min(u8::MAX as u16) as u8);
                    if rounds == 0 {
                        continue;
                    }
                    for _ in 0..rounds {
                        assert!(ammo.consume_ammo(kind));
                    }
                }
                let damage = if spec.max_shots > 1 {
                    let hits = if rounds == 1 {
                        1.
                    } else {
                        expected_cluster_hits(rounds, 0)
                    };
                    hits * kind.damage_at_range(dist) as f32
                } else {
                    let hits = weapon.direct_cluster_mod(guided);
                    kind.expected_damage_on_hit_with_mod(bot_sim::combat::damage_distance(board, a, w, b), hits)
                };
                let success = prob_2d6(tn) as f64;
                let value = damage as f64 * success + f64::from(heats.add(kind, success as f32));
                if spec.heat == 0 {
                    free += value;
                } else {
                    hot += value;
                    heat += f64::from(spec.heat)
                        * f64::from(rounds)
                        * if spec.is_streak { success } else { 1. };
                }
            }
            let duty = if heat > net { net / heat } else { 1. };

                power = power.max(free + hot * duty);
            }
            volley.targets[j] = Some((key,power));
            best = best.max(armor * power);
    }
    best
}

/// If no output is possible from here, try one legal approach to the nearest opponent, with occupancy fixed.
fn capability(cache: &mut Approaches, board: &mut Board, units: &mut [Mech], i: usize, seed: u64, rep: usize) -> f64 {
    let unit = units[i];
    if !unit.alive || unit.shutdown || unit.pilot_unconscious {
        return 0.;
    }
    let now = output(cache, false, board, units, i);
    if now > 0. && !unit.prone {
        return now;
    }
    let Some(enemy) = units
        .iter()
        .filter(|m| m.alive && m.team != unit.team)
        .min_by_key(|m| m.pos.distance(unit.pos))
        .map(|m| m.pos)
    else {
        return now;
    };
    let Some(next) = cache.pick(board, units, i, enemy) else { return now; };
    let mut branch = units.to_vec();
    // Only this unit's branch: what its approach breaks still stands for the next one.
    bot_sim::mines6::trial(board, unit.team, |board| {
        apply_move(board, &mut branch, i, next, &mut stream(seed, rep, 3 + i));
        now.max(output(cache, true, board, &branch, i))
    })
}

fn balance(cache: &mut Approaches, board: &mut Board, units: &mut [Mech], team: u8, seed: u64, rep: usize) -> f64 {
    let alive = |side: u8| units.iter().any(|m| m.alive && m.team == side);
    match (alive(team), alive(1 - team)) {
        (true, false) => return 1.,
        (false, true) => return -1.,
        (false, false) => return 0.,
        _ => {}
    }
    let mut score = [0.; 2];
    for i in 0..units.len() {
        let side = units[i].team as usize;
        score[side] += capability(cache, board, units, i, seed, rep);
    }
    let t = team as usize;
    // One point of regularization keeps all live positions inside (-1,1).
    (score[t] - score[1 - t]) / (1. + score[0] + score[1])
}

/// `state` is lent to change: its own board is the one the repetitions are played on, so none is copied for them. On a board without
/// structures no rule changes it; on one with them each repetition is a trial (`bld6::on_trial`). It comes back as it was.
pub fn score_orders(
    state: &mut PublicState,
    team: u8,
    orders: &ShotOrders,
    seed: u64,
    n: usize,
) -> f64 {
    assert!(team < 2 && n > 0 && state.order.is_empty());
    let sorted = orders.sorted();
    let PublicState { board, mechs, .. } = state;
    let mut units = mechs.clone();
    let mut sum = 0.;
    let mut cache = Approaches::default();
    for rep in 0..n {
        let _dice = bot_sim::keyed_dice::vote_rep(rep);
        units.copy_from_slice(mechs);
        if board.has_bld() || board.mines.active() {
            cache = Approaches::default(); // its keys do not name the structures, which each repetition breaks anew
        }
        sum += bot_sim::mines6::trial(board, team, |board| {
            resolve(board, &mut units, &sorted, seed, rep);
            balance(&mut cache, board, &mut units, team, seed, rep)
        });
    }
    sum / n as f64
}

/// Higher favours team; the other side's score has the opposite sign.
pub fn evaluate_after_moves(state: &mut PublicState, team: u8, seed: u64, n: usize) -> f64 {
    let mut ready = state.before_fire(seed);
    let state = ready.as_mut().unwrap_or(state);
    let orders = ShotOrders::queen(state);
    score_orders(state, team, &orders, seed, n)
}

#[cfg(test)]
fn original_output(board: &Board, mechs: &[Mech], i: usize) -> f64 {
    let a = &mechs[i];
    if !a.alive || a.pilot_unconscious || a.shutdown {
        return 0.;
    }
    let hex = bot_sim::bldbridge6::underfoot(board, a);
    let water = hex.water;
    let bonus = if water >= 2 || water == 1 && a.prone {
        a.deep_water_cooling()
    } else if water == 1 {
        bot_sim::direct::leg_sinks_in_water(a)
    } else {
        bot_sim::ground::snow_cooling(hex, a)
    };
    let net = (a.base_cooling() as f64 + bonus as f64
        - f64::from(a.engine_heat())
        - if a.stealth_active { 10. } else { 0. }
        - a.movement_heat as f64)
        .max(0.);
    let mut best = 0f64;
    for (j, b) in mechs
        .iter()
        .enumerate()
        .filter(|(_, b)| b.alive && b.team != a.team)
    {
        let dist = a.pos.distance(b.pos);
        let armor = reserve(a, hit_arc(a.pos, a.facing, b.pos));
        let kick = kick_to_hit(board, a, b)
            .map(|tn| prob_2d6(tn) as f64 * a.kick_damage() as f64)
            .unwrap_or(0.);
        best = best.max(armor * kick);
        let los = bot_sim::los::unit_los(board, a, b);
        let spot = if los.has_los {
            None
        } else {
            find_indirect_spotter_mod(board, mechs, i, j)
        };
        if !los.has_los && spot.is_none() {
            continue;
        }
        let pair = bot_sim::c3net6::forecast(board, mechs, a, b, false);
        let a = if los.has_los { bot_sim::loads::at_range(a, dist, pair) } else { std::borrow::Cow::Borrowed(a) };
        let a = &*a;
        let ecm = if bot_sim::c3net6::linked(a) { pair } else { bot_sim::guidance::ecm_counts(board, mechs, a, b).into() };
        let guided = los.has_los && !bot_sim::guidance::jammed(board, mechs, a, b);
        for twist in -1..=1 {
            let (mut heat, mut free, mut hot) = (0f64, 0f64, 0f64);
            let mut heats = bot_sim::heat_worth::Heats::on(board, b);
            let mut prone_arm = None;
            let mut ammo = *a;
            for w in 0..a.num_weapons as usize {
                let Some((tn, _, _)) =
                    weapon_to_hit_precomputed(board, a, b, w, twist, false, los, spot, ecm)
                else {
                    continue;
                };
                let weapon = a.weapons[w];
                let loc = weapon.limb();
                if a.prone
                    && (loc == LOC_LA || loc == LOC_RA)
                    && *prone_arm.get_or_insert(loc) != loc
                {
                    continue;
                }
                let kind = weapon.wtype;
                let spec = kind.spec();
                let mut rounds = spec.max_shots.max(1);
                if spec.uses_ammo {
                    rounds = rounds.min(ammo.ammo_for(kind).min(u8::MAX as u16) as u8);
                    if rounds == 0 {
                        continue;
                    }
                    for _ in 0..rounds {
                        assert!(ammo.consume_ammo(kind));
                    }
                }
                let damage = if spec.max_shots > 1 {
                    let hits = if rounds == 1 {
                        1.
                    } else {
                        expected_cluster_hits(rounds, 0)
                    };
                    hits * kind.damage_at_range(dist) as f32
                } else {
                    let hits = weapon.direct_cluster_mod(guided);
                    kind.expected_damage_on_hit_with_mod(bot_sim::combat::damage_distance(board, a, w, b), hits)
                };
                let success = prob_2d6(tn) as f64;
                let value = damage as f64 * success + f64::from(heats.add(kind, success as f32));
                if spec.heat == 0 {
                    free += value;
                } else {
                    hot += value;
                    heat += f64::from(spec.heat)
                        * f64::from(rounds)
                        * if spec.is_streak { success } else { 1. };
                }
            }
            let duty = if heat > net { net / heat } else { 1. };
            best = best.max(armor * (free + hot * duty));
        }
    }
    best
}

fn launch_mp(mech: &Mech, origin: Hex) -> u8 {
    let jump = mech.effective_jump_mp();
    if jump == 0 || origin.water == 0 {
        return jump;
    }
    if origin.water >= 2 {
        return 0;
    }
    let mut usable = jump;
    for leg in [LOC_LL, LOC_RL] {
        usable = usable.saturating_sub(mech.working_jets(leg));
    }
    usable
}

#[test]
fn evaluator_streams_do_not_overlap() {
    let mut seen = std::collections::HashSet::new();
    for rep in 0..3 {
        for phase in 0..3 + bot_sim::mech::MOST_UNITS {
            assert!(seen.insert(stream(42, rep, phase).next_u64()), "{rep} {phase}");
        }
    }
}
