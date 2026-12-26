// Evaluation of a forecast post-movement position. Declarations and phase seeds are held fixed when alternatives are
// compared.
use move_planner::{PublicState, ShotOrders};
use bot_sim::{
    bot::choose_physical_declaration,
    combat::{
        apply_move, find_indirect_spotter_mod, kick_to_hit, melee_to_hit_on,
        prob_2d6, punch_to_hit_with_twist, resolve_heat_phase, resolve_physical_phase,
        resolve_weapon_phase, weapon_to_hit_full, weapon_to_hit_precomputed, PhysicalDeclaration,
        PhysicalKind, WeaponDeclaration,
    },
    hex::Board,
    los::{compute_los, hit_arc, Arc},
    mech::{
        expected_cluster_hits, Mech, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_LA, LOC_LT,
        LOC_RA, LOC_RT,
    },
    movement::{enumerate_moves, with_scratch},
    rng::Rng,
};

/// Independent direct hits, before armour, location and damage transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Ranged,
    Physical,
}

#[derive(Debug, Clone, Copy)]
pub struct Packet {
    pub target: usize,
    pub phase: Phase,
    pub arc: Arc,
    pub damage: u8,
    pub tn: i32,
}

/// Exact convolution for nominal damage >= 20. Bin 20 includes overflow.
pub fn threshold(packets: &[Packet], target: usize, phase: Phase) -> f64 {
    let mut p = [0.; 21];
    p[0] = 1.;
    for hit in packets
        .iter()
        .filter(|x| x.phase == phase && x.target == target)
    {
        let success = (1..=6)
            .flat_map(|a| (1..=6).map(move |b| a + b))
            .filter(|&s| s >= hit.tn)
            .count() as f64
            / 36.;
        let old = p;
        for v in &mut p {
            *v *= 1. - success;
        }
        for (d, mass) in old.into_iter().enumerate() {
            p[(d + hit.damage as usize).min(20)] += mass * success;
        }
    }
    p[20]
}

/// Independent direct shots only; clusters, shared ammunition, multi-shot and prone limits need the resolver.
pub fn direct_packets(state: &PublicState, orders: &ShotOrders) -> Option<Vec<Packet>> {
    let mut packets = vec![];
    for decl in orders.sorted() {
        let a = &state.mechs[decl.attacker_idx];
        if a.prone && (decl.weapon_mask | decl.secondary_weapon_mask) != 0 {
            return None;
        }
        for (index, mask, second) in [
            (Some(decl.target_idx), decl.weapon_mask, false),
            (
                decl.secondary_target_idx,
                decl.secondary_weapon_mask & !decl.weapon_mask,
                true,
            ),
        ] {
            if mask == 0 {
                continue;
            }
            let j = index?;
            if second && j == decl.target_idx {
                continue;
            }
            let b = &state.mechs[j];
            for i in 0..a.num_weapons as usize {
                if mask & (1u32 << i) == 0 {
                    continue;
                }
                let Some((tn, cover, indirect)) = weapon_to_hit_full(
                    &state.board,
                    &state.mechs,
                    decl.attacker_idx,
                    j,
                    i,
                    decl.torso_twist,
                    second,
                ) else {
                    continue;
                };
                let kind = a.weapons[i].wtype;
                let spec = kind.spec();
                if cover
                    || indirect
                    || spec.cluster_rack > 0
                    || spec.max_shots > 1
                    || spec.uses_ammo
                    || spec.damage == 0
                {
                    return None;
                }
                packets.push(Packet {
                    target: j,
                    phase: Phase::Ranged,
                    arc: hit_arc(b.pos, b.facing, a.pos),
                    damage: kind.damage_at_range(bot_sim::combat::damage_distance(&state.board, a, i, b)),
                    tn,
                });
            }
        }
    }
    Some(packets)
}

/// Given post-weapon effects and arm use. Charges, self-damage and displacement are evaluated only by the full
/// resolver.
pub fn physical_packets(
    board: &Board,
    units: &[Mech],
    orders: &[PhysicalDeclaration],
) -> Option<Vec<Packet>> {
    if units.iter().any(|m| m.charge.is_some()) {
        return None;
    }
    let mut out = Vec::new();
    for d in orders {
        if d.kind == PhysicalKind::None {
            continue;
        }
        let a = &units[d.attacker_idx];
        let b = &units[d.target_idx];
        let arc = hit_arc(b.pos, b.facing, a.pos);
        let mut add = |tn: Option<i32>, damage: u8| {
            if let Some(tn) = tn {
                out.push(Packet {
                    target: d.target_idx,
                    phase: Phase::Physical,
                    arc,
                    damage,
                    tn,
                });
            }
        };
        use PhysicalKind::*;
        match d.kind {
            Kick => add(kick_to_hit(board, a, b), a.kick_damage()),
            PunchLeft | PunchRight | PunchBoth => {
                for arm in 0..2 {
                    if arm == 0 && d.kind == PunchRight || arm == 1 && d.kind == PunchLeft {
                        continue;
                    }
                    add(
                        punch_to_hit_with_twist(board, a, b, arm, d.physical_twist),
                        a.punch_damage(arm),
                    );
                }
            }
            MeleeLeft | MeleeRight | Club => {
                let arm = d.kind.weapon().unwrap();
                add(
                    melee_to_hit_on(board, a, b, arm, d.physical_twist, d.table),
                    a.melee_damage(arm),
                );
            }
            _ => return Option::None,
        }
    }
    Some(out)
}

// SplitMix64 derives common random streams per repetition and phase; the seed holds no actor, destination or turn.
fn stream(seed: u64, rep: usize, phase: usize) -> Rng {
    let mut x =
        seed.wrapping_add((rep as u64 * 16 + phase as u64 + 1).wrapping_mul(0x9e3779b97f4a7c15));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    Rng::new(x ^ (x >> 31))
}

/// Resolve joint orders, then choose physical attacks from the post-fire state.
fn resolve(board: &Board, mechs: &mut [Mech], orders: &[WeaponDeclaration], seed: u64, rep: usize) {
    resolve_weapon_phase(board, mechs, orders, &mut stream(seed, rep, 0));
    let phys: Vec<_> = mechs
        .iter()
        .enumerate()
        .filter(|(_, m)| m.alive)
        .map(|(i, _)| choose_physical_declaration(board, mechs, i))
        .collect();
    resolve_physical_phase(board, mechs, &phys, &mut stream(seed, rep, 1));
    resolve_heat_phase(board, mechs, &mut stream(seed, rep, 2));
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
    let water = board.get(a.pos).water;
    let bonus = if water >= 2 || water == 1 && a.prone {
        a.active_heat_sinks.min(6)
    } else if water == 1 {
        a.leg_heat_sinks.min(6)
    } else {
        bot_sim::ground::snow_cooling(board.get(a.pos), a)
    };
    let net = (a.base_cooling() as f64 + bonus as f64
        - 5. * a.engine_hits as f64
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
        let los = compute_los(board, a.pos, a.prone, b.pos, b.prone);
        let spot = if los.has_los {
            None
        } else {
            find_indirect_spotter_mod(board, mechs, i, j)
        };
        if !los.has_los && spot.is_none() {
            continue;
        }
        let a = if los.has_los { bot_sim::loads::at_distance(a, dist) } else { std::borrow::Cow::Borrowed(a) };
        let a = &*a;
        let ecm = bot_sim::guidance::ecm_counts(board, mechs, a, b);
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
fn capability(cache: &mut Approaches, board: &Board, units: &mut [Mech], i: usize, seed: u64, rep: usize) -> f64 {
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
    apply_move(board, &mut branch, i, next, &mut stream(seed, rep, 3 + i));
    now.max(output(cache, true, board, &branch, i))
}

fn balance(cache: &mut Approaches, board: &Board, units: &mut [Mech], team: u8, seed: u64, rep: usize) -> f64 {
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

pub fn score_orders(
    state: &PublicState,
    team: u8,
    orders: &ShotOrders,
    seed: u64,
    n: usize,
) -> f64 {
    assert!(team < 2 && n > 0 && state.order.is_empty());
    let sorted = orders.sorted();
    let mut units = state.mechs.clone();
    let mut sum = 0.;
    let mut cache = Approaches::default();
    for rep in 0..n {
        let _dice = bot_sim::keyed_dice::vote_rep(rep);
        units.copy_from_slice(&state.mechs);
        resolve(&state.board, &mut units, &sorted, seed, rep);
        sum += balance(&mut cache, &state.board, &mut units, team, seed, rep);
    }
    sum / n as f64
}

/// Higher favours team; the other side's score has the opposite sign.
pub fn evaluate_after_moves(state: &PublicState, team: u8, seed: u64, n: usize) -> f64 {
    score_orders(state, team, &ShotOrders::queen(state), seed, n)
}

#[cfg(test)]
fn original_output(board: &Board, mechs: &[Mech], i: usize) -> f64 {
    let a = &mechs[i];
    if !a.alive || a.pilot_unconscious || a.shutdown {
        return 0.;
    }
    let water = board.get(a.pos).water;
    let bonus = if water >= 2 || water == 1 && a.prone {
        a.active_heat_sinks.min(6)
    } else if water == 1 {
        a.leg_heat_sinks.min(6)
    } else {
        bot_sim::ground::snow_cooling(board.get(a.pos), a)
    };
    let net = (a.base_cooling() as f64 + bonus as f64
        - 5. * a.engine_hits as f64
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
        let los = compute_los(board, a.pos, a.prone, b.pos, b.prone);
        let spot = if los.has_los {
            None
        } else {
            find_indirect_spotter_mod(board, mechs, i, j)
        };
        if !los.has_los && spot.is_none() {
            continue;
        }
        let a = if los.has_los { bot_sim::loads::at_distance(a, dist) } else { std::borrow::Cow::Borrowed(a) };
        let a = &*a;
        let ecm = bot_sim::guidance::ecm_counts(board, mechs, a, b);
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
