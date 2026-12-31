// Evaluator of the spatial vote. Reuses the choice of approach and identical weapon calculations for
// one post-movement board.
use bot_sim::{
    hex::{Coord, Hex},
    mech::{LOC_LL, LOC_RL},
    movement::MoveCandidate,
};
// Evaluation of a forecast post-movement position. Declarations and phase seeds are held fixed when alternatives are
// compared.
use move_planner::{PublicState, ShotOrders};
use bot_sim::{
    bot::choose_physical_declaration,
    combat::{
        apply_move, find_indirect_spotter_mod, kick_to_hit, melee_to_hit_on,
        prob_2d6, punch_to_hit_with_twist, resolve_heat_phase_on, resolve_physical_phase,
        resolve_weapon_phase, weapon_to_hit_full, weapon_to_hit_precomputed, PhysicalDeclaration,
        PhysicalKind, WeaponDeclaration, leg_hit_frac,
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
    cache.volleys.resize_with(2 * mechs.len(), volley::Volley::default);
    estimate(Some(&mut cache.volleys[2 * i + projected as usize]), board, mechs, i)
}

// The reference path computes every volley without building or probing a key.
fn estimate(mut cache: Option<&mut volley::Volley>, board: &Board, mechs: &[Mech], i: usize) -> f64 {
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
    // Carried heat above BOT_SPATIAL_HEAT (default 7; to-hit suffers from 8) must be shed before fire is sustainable,
    // so it comes off the cooling budget. BOT_SPATIAL_HEAT<0 disables this.
    let cap = cfg().heat;
    let net = if cap >= 0 { (net - (f64::from(a.heat) - cap as f64).max(0.)).max(0.) } else { net };

    if let Some(volley) = cache.as_deref_mut() {
        volley.prepare(a, net, mechs.len());
    }
    let mut best = 0f64;
    for (j, b) in mechs
        .iter()
        .enumerate()
        .filter(|(_, b)| b.alive && b.team != a.team)
    {
        let dist = a.pos.distance(b.pos);
        let armor = reserve(a, zone(a.pos, a.facing, b.pos));
        let kick = kick_to_hit(board, a, b)
            .map(|tn| prob_2d6(tn) as f64 * bot_sim::quad6::kick_damage(a, b) as f64)
            .unwrap_or(0.);
        best = best.max(armor * kick);
        let los = bot_sim::los::unit_los(board, a, b);
        let spot = if los.has_los {
            None
        } else {
            find_indirect_spotter_mod(board, mechs, i, j)
        };
        let ecm = bot_sim::ecm6::pair(board, mechs, a, b);
        let a = if los.has_los { bot_sim::loads::at_range(a, dist, ecm) } else { std::borrow::Cow::Borrowed(a) };
        let a = &*a;
        if !los.has_los && spot.is_none() && !bot_sim::mek_mortars::ready(a) && !bot_sim::narc6::reaches_unseen(a, b, ecm) {
            continue;
        }
        let guided = los.has_los && !bot_sim::guidance::jammed(board, mechs, a, b);
        // Partial cover absorbs leg hits.
        let keep = if cfg().cover && los.has_los && los.partial_cover {
            1. - bot_sim::quad6::leg_hit_frac(b, zone(b.pos, b.facing, a.pos)) as f64
        } else {
            1.
        };

        let key = cache.as_ref().map(|_| volley::Target::new(board, a, b, los, spot, ecm, guided));
        if let Some((old, power)) = cache.as_ref().and_then(|v| v.targets[j]) {
            if Some(old) == key {
                best = best.max(armor * power * keep);
                continue;
            }
        }
        let mut power = 0f64;
        // Preserve the released biped search. Quads turn the turret, never the torso.
        let free = if a.is_quad() { bot_sim::quad6::twists(a) } else { &[-1, 0, 1] };
        for &twist in bot_sim::tag6::twists(a, free) {
            let (mut heat, mut free, mut hot) = (0f64, 0f64, 0f64);
            let mut heats = bot_sim::heat_worth::Heats::on(board, b);
            let mut prone_arm = None;
            let mut ammo = *a;
            for w in 0..a.num_weapons as usize {
                let Some((tn, _, indirect)) =
                    weapon_to_hit_precomputed(board, a, b, w, twist, false, los, spot, ecm)
                else {
                    continue;
                };
                let weapon = a.weapons[w];
                let loc = weapon.limb();
                if bot_sim::quad6::props_on_arm(a)
                    && (loc == LOC_LA || loc == LOC_RA)
                    && *prone_arm.get_or_insert(loc) != loc
                {
                    continue;
                }
                let kind = weapon.wtype;
                let spec = kind.spec();
                let mut rounds = spec.max_shots.max(1);
                if bot_sim::table6::draws_ammo(a, w) {
                    let supply = bot_sim::table6::ammo_type(a, w);
                    rounds = rounds.min(ammo.ammo_for(supply).min(u8::MAX as u16) as u8);
                    if rounds == 0 {
                        continue;
                    }
                    for _ in 0..rounds {
                        assert!(ammo.consume_ammo(supply));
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
                    let hits = if !ecm.target() && bot_sim::narc6::guides(a, w, b, indirect) {
                        2
                    } else {
                        weapon.direct_cluster_mod(guided)
                    };
                    kind.expected_damage_on_hit_with_mod(bot_sim::combat::damage_distance(board, a, w, b), hits)
                };
                let damage = damage * bot_sim::ecm6::streak_share(&spec, ecm);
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
        if let (Some(volley), Some(key)) = (cache.as_deref_mut(), key) {
            volley.targets[j] = Some((key, power));
        }
        best = best.max(armor * power * keep);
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
/// BOT_SPATIAL_HEAT: carried-heat level. BOT_SPATIAL_COVER=1: partial cover absorbs leg hits.
pub struct Cfg { pub heat: i32, pub cover: bool }
pub fn cfg() -> &'static Cfg {
    static C: std::sync::OnceLock<Cfg> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let f = |k: &str, d: i32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        Cfg { heat: f("BOT_SPATIAL_HEAT", 7), cover: f("BOT_SPATIAL_COVER", 1) == 1 }
    })
}
fn zone(target: Coord, facing: u8, attacker: Coord) -> Arc {
    hit_arc(target, facing, attacker)
}
pub fn evaluate_after_moves(state: &mut PublicState, team: u8, seed: u64, n: usize) -> f64 {
    let mut ready = state.before_fire(seed);
    let state = ready.as_mut().unwrap_or(state);
    let orders = ShotOrders::queen(state);
    score_orders(state, team, &orders, seed, n)
}

#[cfg(test)]
fn original_output(board: &Board, mechs: &[Mech], i: usize) -> f64 {
    estimate(None, board, mechs, i)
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

mod volley {
// Reuses only the weapon term. Kicks, armour exposure, line of sight, spotting and ECM are evaluated again in every
// position.
use super::*;
use bot_sim::{los::LosResult, mech::WeaponType};

#[derive(PartialEq, Eq, Debug)]
struct Shooter {
    pos: Coord,
    facing: u8,
    prone: bool,
    charging: bool,
    gunnery: u8,
    sensors: u8,
    tc: bool,
    probe: i32,
    modifiers: [i32; 4],
    cooling: u64,
    // Damage samples can lock a turret at any offset or cost a prone quad its prop.
    quad: Option<(u8, u8, usize, bool)>,
    tag_pose: Option<i8>,
    mounts: Vec<(WeaponType, u8, bool, bool, u16, bool, u16, bot_sim::mech::Munition)>,
    /// Rounds of every load of the launchers whose load follows the distance.
    loads: Vec<u16>,
}
impl Shooter {
    fn new(a: &Mech, net: f64) -> Self {
        let mounts = (0..a.num_weapons as usize)
            .map(|i| {
                let w = a.weapons[i];
                (
                    w.wtype,
                    w.loc,
                    w.rear_mounted,
                    a.weapon_ready(i),
                    a.ammo_for(w.wtype),
                    w.guided(),
                    a.mount(i).flags,
                    bot_sim::fire6::munition(a, i, bot_sim::combat::BIN_AUTO),
                )
            })
            .collect();
        Self {
            pos: a.pos,
            facing: a.facing,
            prone: a.prone,
            charging: a.charge.is_some(),
            gunnery: a.gunnery,
            sensors: a.sensor_hits,
            tc: a.has_targeting_computer,
            probe: bot_sim::probe::range(a),
            modifiers: [
                a.attacker_move_mod(),
                a.heat_fire_mod(),
                a.arm_fire_mod(LOC_LA),
                a.arm_fire_mod(LOC_RA),
            ],
            cooling: net.to_bits(),
            quad: (a.is_quad() || bot_sim::mek_turrets::independent(a)).then(|| (a.x6().turret_locked, a.x6().turret_facing,
                bot_sim::quad6::legs_lost(a), bot_sim::quad6::prone_free(a))),
            tag_pose: a.x6().tag_posture.then(|| bot_sim::tag6::posture(a)),
            mounts,
            loads: a.weapons[..a.num_weapons as usize].iter().flat_map(|w| w.wtype.loads()).map(|&x| a.ammo_for(x)).collect(),
        }
    }
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub(super) struct Target {
    pos: Coord,
    prone: bool,
    immobile: bool,
    tmm: i32,
    stealth: bool,
    signature: (u16, i32),
    narc: bool,
    los: LosResult,
    spot: Option<i32>,
    ecm: bot_sim::ecm6::EcmFlags,
    guided: bool,
    /// How much a hit's heat costs this target given its heat, guns and armour.
    heat: u64,
}
impl Target {
    pub(super) fn new(board: &Board, a: &Mech, b: &Mech, los: LosResult, spot: Option<i32>, ecm: bot_sim::ecm6::EcmFlags, guided: bool) -> Self {
        Self {
            pos: b.pos,
            prone: b.prone,
            immobile: b.is_immobile(),
            tmm: b.tmm(),
            stealth: b.stealth_active,
            // Core p.209. Non-Void signatures scale by band, Void by actual movement.
            signature: (bot_sim::stealth6::active(b), bot_sim::stealth6::target_mod(b, 0)),
            narc: bot_sim::narc6::carries(b, bot_sim::narc6::HOMING),
            los,
            spot,
            ecm,
            guided,
            heat: if bot_sim::heat_worth::uses_target_heat(a) {
                bot_sim::heat_worth::key(board, b)
            } else {
                0
            },
        }
    }
}

#[derive(Default)]
pub(super) struct Volley {
    shooter: Option<Shooter>,
    pub(super) targets: Vec<Option<(Target, f64)>>,
}
impl Volley {
    pub(super) fn prepare(&mut self, a: &Mech, net: f64, n: usize) {
        let shot = Shooter::new(a, net);
        if self.shooter.as_ref() != Some(&shot) {
            self.shooter = Some(shot);
            self.targets.clear();
        }
        self.targets.resize(n, None);
    }
}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mobility {
    facing: u8,
    prone: bool,
    immobile: bool,
    restricted: bool,
    // Core p.183. An otherwise identical approach must carry the current unjam declaration.
    jammed: bool,
    gyro: bool,
    walk: u8,
    run: u8,
    launch: u8,
}
impl Mobility {
    fn of(board: &Board, m: &Mech) -> Self {
        Self {
            facing: m.facing,
            prone: m.prone,
            immobile: m.is_immobile(),
            restricted: m.has_hip_or_leg_level_restriction(),
            jammed: bot_sim::ac6::jammed(m) != 0,
            gyro: m.has_destroyed_gyro(),
            walk: m.effective_walk_mp(),
            run: m.effective_run_mp(),
            launch: launch_mp(m, bot_sim::bldbridge6::underfoot(board, m)),
        }
    }
}

// Roster order decides nearest-enemy ties and both occupancy masks. Compare the keys themselves, not a hash.
#[derive(Default)]
struct Approaches {
        volleys: Vec<volley::Volley>,
    roster: Vec<(bool, u8, Coord)>,
    by_actor: Vec<Option<(Mobility, Coord, Option<MoveCandidate>)>>,
    moves: Vec<MoveCandidate>,
    #[cfg(test)]
    hits: usize,
}
impl Approaches {
    fn pick(
        &mut self,
        board: &Board,
        units: &[Mech],
        i: usize,
        enemy: Coord,
    ) -> Option<MoveCandidate> {
        let current = units.iter().map(|m| (m.alive, m.team, m.pos));
        if !current.clone().eq(self.roster.iter().copied()) {
            self.roster.clear();
            self.roster.extend(current);
            self.by_actor.clear();
            self.by_actor.resize(units.len(), None);
        }
        let key = Mobility::of(board, &units[i]);
        if let Some((old, target, next)) = self.by_actor[i] {
            if old == key && enemy == target {
                #[cfg(test)]
                {
                    self.hits += 1;
                }
                return next;
            }
        }
        with_scratch(|sc| enumerate_moves(board, units, i, sc, &mut self.moves));
        let next = self
            .moves
            .iter()
            .filter(|m| !m.end_prone)
            .min_by_key(|m| {
                (
                    m.dest.distance(enemy),
                    m.dest.relative_angle_deg(m.facing, enemy).abs() as u32,
                    m.heat,
                    m.mp_spent,
                )
            })
            .copied();
        self.by_actor[i] = Some((key, enemy, next));
        next
    }
}

#[cfg(all(test, feature = "play"))]
pub(crate) fn same_output(board: &Board, before: &[Mech], after: &[Mech]) -> bool {
    let mut cache = Approaches::default();
    output(&mut cache, false, board, before, 0);
    output(&mut cache, false, board, after, 0) == original_output(board, after, 0)
}

#[cfg(all(test, feature = "play"))]
pub(crate) fn approaches(board: &Board, before: &[Mech], after: &[Mech]) -> (Option<MoveCandidate>, Option<MoveCandidate>) {
    let mut cache = Approaches::default();
    cache.pick(board, before, 0, before[1].pos);
    (cache.pick(board, after, 0, after[1].pos), Approaches::default().pick(board, after, 0, after[1].pos))
}

#[cfg(test)]
mod fix25 {
    use super::*;
    use bot_sim::mech::{EngineType, Munition, WeaponType, MOUNT_QUAD_TURRET, QUAD};

    fn pair() -> (Board, [Mech; 2]) {
        let mut ms = [0, 1].map(|team| Mech::new_empty(team, team, 0, "spatial", 55, 1000, false,
            EngineType::Standard, false, 5, 0, 20, [25; 11], [true; 2], [true; 2]));
        ms[0].pos = Coord::new(5, 12);
        ms[1].pos = Coord::new(5, 9);
        ms[0].facing = 0;
        ms[1].facing = 3;
        ms[0].gunnery = 4;
        (Board::new_flat(16, 24), ms)
    }

    #[test]
    fn plasma_target_heat_cache() {
        for gun in [WeaponType::LightPlasmaRifle, WeaponType::HeavyPlasmaRifle] {
            let (b, mut ms) = pair();
            ms[0].add_weapon(gun, LOC_LT, false).unwrap();
            ms[0].add_ammo(gun, LOC_RT, 1);
            ms[1].active_heat_sinks = 10;
            ms[1].add_weapon(WeaponType::PPC, LOC_RT, false).unwrap();
            let mut cache = Approaches::default();
            let cold = output(&mut cache, false, &b, &ms, 0);
            ms[1].movement_heat = 1;
            ms[1].move_mode = bot_sim::mech::MoveMode::Walk;
            ms[1].facing += 1;
            let warm = estimate(None, &b, &ms, 0);
            assert!(warm > cold, "{gun:?} {cold} -> {warm}");
            assert_eq!(output(&mut cache, false, &b, &ms, 0), warm);
        }
    }

    // Core pp.61, 205. Lock damage varies across samples of one board.
    #[test]
    fn turret_offsets_survive_the_cache() {
        let (b, mut ms) = pair();
        ms[0].x6_mut().entity_kind = QUAD;
        ms[0].add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap();
        ms[0].x6_mut().mounts[0].flags = MOUNT_QUAD_TURRET;
        ms[1].pos = Coord::new(5, 15);
        let mut cache = Approaches::default();
        let free = output(&mut cache, false, &b, &ms, 0);
        ms[0].x6_mut().turret_locked = 1;
        let forward = output(&mut cache, false, &b, &ms, 0);
        ms[0].x6_mut().turret_facing = 3;
        let back = output(&mut cache, false, &b, &ms, 0);
        assert_eq!(back, original_output(&b, &ms, 0));
        assert!(free > 0. && free == back && forward == 0., "{free} {forward} {back}");
    }

    #[test]
    fn prone_quad_can_fire_both_front_legs() {
        let (b, mut ms) = pair();
        ms[0].x6_mut().entity_kind = QUAD;
        ms[0].prone = true;
        let mut cache = Approaches::default();
        ms[0].add_weapon(WeaponType::MediumLaser, LOC_LA, false).unwrap();
        let one = output(&mut cache, false, &b, &ms, 0);
        ms[0].add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap();
        let both = output(&mut cache, false, &b, &ms, 0);
        assert!(one > 0. && both == 2. * one, "{one} {both}");
        ms[0].x6_mut().front_leg[0].hip = 1;
        assert_eq!(output(&mut cache, false, &b, &ms, 0), 0.);
    }

    #[test]
    fn quad_cover_uses_the_quad_table() {
        let (mut b, mut ms) = pair();
        ms[0].add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap();
        ms[1].x6_mut().entity_kind = QUAD;
        b.get_mut(ms[1].pos).water = 1;
        let (tn, cover, _) = bot_sim::combat::weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap();
        assert!(cover);
        let want = 5. * f64::from(prob_2d6(tn)) * if cfg().cover { 18. / 36. } else { 1. };
        assert_eq!(output(&mut Approaches::default(), false, &b, &ms, 0), want);
        assert_eq!(original_output(&b, &ms, 0), want);
    }

    #[test]
    fn homing_over_a_ridge_needs_no_spotter() {
        let (mut b, mut ms) = pair();
        ms[1].pos = Coord::new(5, 4);
        b.get_mut(Coord::new(5, 8)).elevation = 6;
        ms[0].add_weapon(WeaponType::LRM10, LOC_RT, false).unwrap();
        ms[0].add_ammo(WeaponType::LRM10, LOC_LT, 1);
        ms[0].ammo[0].munition = Munition::NarcEquipped;
        let mut cache = Approaches::default();
        assert_eq!(output(&mut cache, false, &b, &ms, 0), 0.);
        ms[1].x6_mut().pods[LOC_LT] = bot_sim::narc6::HOMING;
        assert!(bot_sim::combat::weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap().2);
        let value = output(&mut cache, false, &b, &ms, 0);
        assert!(value > 0. && value == original_output(&b, &ms, 0));
        ms[1].has_ecm = true;
        assert_eq!(output(&mut cache, false, &b, &ms, 0), 0.);
    }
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
