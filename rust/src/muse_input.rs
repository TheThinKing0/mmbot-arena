// Public layout 9 movement input. Unit, pair and board encoders from w2-judge;
// movement rows follow layout 9 of the training data.
use super::*;
use bot_sim::{los, mech::{Mech, MoveMode}};
use bot_sim::mek_b_records::{OLD_BINS, OLD_WEAPONS};
use std::sync::Arc;
use bot_sim::combat::WeaponDeclaration;
include!("muse11/layout11.rs");
include!("muse11/field11.rs");
pub(crate) use field11::read as decode11;
include!("muse11/history11.rs");

pub fn enabled11() -> bool { std::env::var("BOT_MUSE_LAYOUT").as_deref() == Ok("11") }
pub const MAGIC11: u32 = 0x4d313103;

pub const BASE: usize = 130;
pub const UNIT: usize = BASE + 84;
pub const GUN: usize = 10;
pub const BIN: usize = 5;
pub const PAIR: usize = 11;
pub const HEX: usize = 19;
const RANGES: [i32; 10] = [1, 3, 5, 7, 9, 12, 15, 18, 21, 24];
type Profile = [[f32; 10]; 2];

/// What a state does not say of its game: each unit as it began, with its Battle Value, and the worth of a unit in its present state.
pub struct Roster {
    fresh: Vec<(f32, Profile)>,
    value: Box<dyn Fn(usize, &Mech) -> u16 + Send + Sync>,
}
impl Roster {
    pub fn new(fresh: &[Mech], value: Box<dyn Fn(usize, &Mech) -> u16 + Send + Sync>) -> Self {
        Roster { fresh: fresh.iter().map(|m| (m.bv.into(), profile(m))).collect(), value }
    }
}
thread_local! { static ROSTER: std::cell::RefCell<Option<Arc<Roster>>> = const { std::cell::RefCell::new(None) }; }
pub fn set_roster(r: impl Into<Arc<Roster>>) { ROSTER.with(|x| *x.borrow_mut() = Some(r.into())); }

/// Expected damage at each of RANGES against a target that gives +3, all weapons and as many as the unit can cool.
fn profile(m: &Mech) -> Profile {
    let mut out = [[0f32; 10]; 2];
    let cooling = (f32::from(m.base_cooling()) - f32::from(m.engine_heat())).max(0.0);
    for (k, &d) in RANGES.iter().enumerate() {
        let mut guns: Vec<(f32, f32)> = (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)).filter_map(|w| {
            let t = m.weapons[w].wtype;
            let spec = t.spec();
            let hit = p2d6(i32::from(m.gunnery) + 3 + t.range_modifier(d)? + i32::from(spec.to_hit_mod) - i32::from(m.has_targeting_computer && t.uses_targeting_computer()));
            Some((hit * t.expected_damage_on_hit_with_mod(d, spec.cluster_mod.into()), f32::from(spec.heat) * f32::from(spec.max_shots.max(1))))
        }).collect();
        out[0][k] = guns.iter().map(|g| g.0).sum();
        guns.sort_by(|a, b| (b.0 / b.1.max(0.1)).total_cmp(&(a.0 / a.1.max(0.1))));
        let mut cool = cooling;
        for (damage, heat) in guns {
            let share = if heat > 0.0 { (cool / heat).min(1.0) } else { 1.0 };
            out[1][k] += damage * share;
            cool -= heat * share;
        }
    }
    out
}

/// Movement records use the projected current value in both BV columns for a living Mek.
fn unit(r: &Roster, s: &PublicState, i: usize, v: &mut Vec<f32>) {
    let m = &s.mechs[i];
    let b = |x: bool| f32::from(u8::from(x));
    let start = v.len();
    let value = (r.value)(i, m);
    v.extend([m.team.into(), b(m.alive), m.tonnage.into(), m.gunnery.into(), m.piloting.into(), r.fresh[i].0, value.into(),
        if m.alive { value.into() } else { 0.0 }, m.pilot_hits.into(), b(m.pilot_unconscious),
        b(m.prone), b(m.shutdown), b(m.is_immobile()), m.heat.into(), m.base_cooling().into(), m.engine_hits.into(), m.gyro_hits.into(),
        m.sensor_hits.into(), b(m.life_support_hit), m.effective_walk_mp().into(), m.effective_run_mp().into(), m.active_jump_jets.into(),
        m.base_walk.into(), m.base_jump.into(), m.tmm() as f32, m.attacker_move_mod() as f32]);
    v.extend(m.armor.iter().chain(&m.max_armor).chain(&m.internal).chain(&m.max_internal).map(|&x| f32::from(x)));
    v.extend([(0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)).count() as f32, m.num_weapons.into()]);
    for p in [profile(m), r.fresh[i].1] { v.extend(p[0]); v.extend(p[1]); }
    // Explosive ammunition by location, negative with CASE or CASE II.
    let mut boom = [0f32; 8];
    for a in &m.ammo[..m.num_ammo as usize] {
        if !a.destroyed && (a.loc as usize) < boom.len() { boom[a.loc as usize] += f32::from(a.shots) * a.wtype.ammo_explosion_dmg_per_shot() as f32; }
    }
    v.extend((0..8).map(|l| if m.has_case[l] || m.has_case_ii[l] { -boom[l] } else { boom[l] }));
    // Share of the damage at 7 hexes from weapons with three or fewer rounds left.
    let (mut all, mut dry) = (0f32, 0f32);
    for w in (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)) {
        let t = m.weapons[w].wtype;
        if t.range_modifier(7).is_none() { continue; }
        let e = t.expected_damage_on_hit();
        all += e;
        if t.spec().uses_ammo && m.ammo_for(t) <= 3 * u16::from(t.spec().max_shots.max(1)) { dry += e; }
    }
    let h = if s.board.in_bounds(m.pos) { s.board.get(m.pos) } else { Hex::default() };
    v.extend([dry / all.max(0.1), m.psr_damage_mod() as f32, m.kick_damage().into(), m.pos.x as f32, m.pos.y as f32, m.facing.into(),
        h.woods.into(), h.water.into(), h.elevation.into(), b(m.boosters.iter().any(|x| x.works)), b(m.has_tsm), m.arm_shoulder_hit.iter().map(|&x| b(x)).sum(), b(m.has_ecm),
        b(m.is_clan)]);
    assert!(v.len() - start <= BASE);
    v.resize(start + BASE, 0.0);
    v.extend((0..6).map(|k| b(m.engine_type as u8 == k)));
    v.extend([b(m.double_heat_sinks), b(m.clan_sinks), m.active_heat_sinks.into(), m.leg_heat_sinks.into(), b(m.improved_jets)]);
    v.extend((0..8).map(|l| b(m.has_case[l]) + 2.0 * b(m.has_case_ii[l])));
    v.extend([b(m.has_bap), m.probe_range.into(), b(m.probe_jammed), b(m.has_tag), b(m.has_ams()), m.ams_ammo.into(), b(m.has_stealth_armor), b(m.stealth_active),
        b(m.has_targeting_computer), b(m.narc_attached), b(m.vr_pod), b(m.pod_blind)]);
    v.extend((0..4).map(|k| b(m.cockpit == k)));
    for side in [0, bot_sim::mech::HELD] { v.extend((1..6).map(|k| b(m.melee_weapon[side] as u8 == k))); }
    v.extend(m.boosters.iter().flat_map(|x| [b(x.works), x.level.into(), b(x.used), b(x.failed)]));
    v.extend((0..2).flat_map(|k| [b(m.arm_upper_hit[k]), b(m.arm_has_lower[k]), b(m.arm_has_hand[k]), b(m.leg_hip_hit[k]), m.leg_upper_lower_hits[k].into(),
        b(m.leg_foot_hit[k]), b(m.leg_breached[k])]));
    v.extend([m.hull_breaches.count_ones() as f32, m.crew2.hits.into(), b(m.moved_this_turn), m.hexes_moved.into(), b(m.mid_move()), b(m.stuck), b(m.held_prone),
        m.obscured.into(), m.walk_on.into(), b(m.charge.is_some())]);
    v.extend((0..4).map(|k| b(m.move_mode as u8 == k)));
    v.push(b(s.order.contains(&i)));
    assert!(v.len() - start <= UNIT);
    v.resize(start + UNIT, 0.0);
    for w in 0..OLD_WEAPONS {
        if w >= m.num_weapons as usize { v.extend([0.0; GUN]); continue; }
        let x = &m.weapons[w];
        v.extend([1.0 + x.wtype as u8 as f32, x.loc.into(), b(x.rear_mounted), b(m.weapon_ready(w)), b(x.destroyed), b(x.ac_damaged), b(x.has_artemis_iv), b(x.has_apollo),
            if x.wtype.spec().uses_ammo { m.ammo_for(x.wtype).min(200).into() } else { -1.0 }, 0.0]);
    }
    for k in 0..OLD_BINS {
        if k >= m.num_ammo as usize { v.extend([0.0; BIN]); continue; }
        let a = &m.ammo[k];
        v.extend([1.0 + a.wtype as u8 as f32, a.munition as u8 as f32, a.loc.into(), a.shots.into(), b(a.destroyed)]);
    }
}

/// Every pair of enemies: what one does to the other now, and if it had walked and faced the target.
fn pairs(s: &PublicState, order: &[usize], out: &mut Vec<f32>) {
    let mut free = s.mechs.clone();
    for m in &mut free { m.move_mode = MoveMode::Walk; m.hexes_moved = m.effective_run_mp().saturating_sub(1); }

    for &i in order { for &j in order {
        let (a, t) = (&s.mechs[i], &s.mechs[j]);
        if a.team == t.team { continue; }
        if !a.alive || !t.alive { out.extend([0.0; PAIR]); continue; }
        let now = volley(&s.board, &s.mechs, i, j);
        let los = los::combat_los(&s.board, a, t);
        let near = (0..6u8).max_by(|&x, &y| (-a.pos.relative_angle_deg(x, t.pos).abs()).total_cmp(&-a.pos.relative_angle_deg(y, t.pos).abs())).unwrap();
        let turned = std::mem::replace(&mut free[i].facing, near);
        let next = volley(&s.board, &free, i, j);
        free[i].facing = turned;
        out.extend([a.pos.distance(t.pos) as f32, f32::from(u8::from(los.has_los)), los.modifier as f32, f32::from(u8::from(los.partial_cover)), now.0, now.1, now.2,
            los::hit_arc(t.pos, t.facing, a.pos) as u8 as f32, next.0, next.1, bot_sim::combat::kick_to_hit(&s.board, a, t).map_or(0.0, p2d6)]);
    } }
}

pub fn hexes(b: &bot_sim::hex::Board) -> Vec<u8> {
    let mut v = Vec::with_capacity(b.hexes.len() * HEX);
    for h in &b.hexes {
        v.extend([(i16::from(h.elevation) + 100) as u8, h.woods, h.water, h.ice.map_or(255, |x| x), h.rough.into(), h.road.into(), h.building_class, h.building_height, h.fire,
            h.smoke, h.haze, h.rubble.into(), h.swamp.into(), h.sand.into(), h.mud.into(), h.low.into(), h.recorded_flags(b.floating_crits), h.magma, h.acid.into()]);
    }
    v
}


// data9 groups the two sides contiguously. Preserve the simulator's indices for
// all combat calculations and translate only the rows and links on the wire.
pub fn encode(v: &PublicState, menu: &[(usize, MoveCandidate)]) -> Result<Vec<f32>, &'static str> {
    let r = ROSTER.with(|x| x.borrow().clone()).ok_or("muse needs BOT_MUSE and a public roster")?;
    encode_with(&r, v, menu, enabled11())
}

pub fn encode_with(r: &Roster, v: &PublicState, menu: &[(usize, MoveCandidate)], wide: bool) -> Result<Vec<f32>, &'static str> {
    if wide && (v.mechs.len() > 16 || (0..2).any(|t| v.mechs.iter().filter(|m| m.team==t).count()>8)) {
        return Err("layout 11 supports eight Meks per side");
    }
    if !wide && v.mechs.iter().any(|m| m.num_weapons as usize > OLD_WEAPONS || m.num_ammo as usize > OLD_BINS) {
        return Err("wide Mek requires a wider movement model input");
    }
    let mut order: Vec<_> = (0..v.mechs.len()).collect();
    order.sort_by_key(|&i| v.mechs[i].team);
    let mut index = vec![0; order.len()];
    let mut rows = vec![];
    for (k, &i) in order.iter().enumerate() {
        index[i] = k;
        unit(&r, v, i, &mut rows);
    }
    pairs(v, &order, &mut rows);
    let foes: Vec<_> = order.iter().copied().filter(|&j| v.mechs[j].team != v.team()).collect();
    let mut q = v.mechs.clone();
    for (j, m) in menu {
        let b = |x: bool| f32::from(u8::from(x));
        let (kind, target) = m.run_path.attack().map_or((0.0, -1.0), |(a, t)| (a.into(), index[t] as f32));
        rows.extend([index[*j] as f32, m.dest.x.into(), m.dest.y.into(), m.facing.into(), m.mode as u8 as f32, m.hexes_moved.into(), m.mp_spent.into(), m.heat.into(), b(m.attempt_stand),
            b(m.end_prone), b(m.entered_water), m.boost.into(), kind, target, m.tmm() as f32, m.attacker_fire_mod() as f32, 0.0, 0.0, 0.0]);
        // The mover stands at the end of the move, everyone else where he is.
        let was = q[*j];
        let u = &mut q[*j];
        (u.pos, u.facing, u.move_mode, u.hexes_moved, u.moved_this_turn) = (m.dest, m.facing, m.mode, m.hexes_moved, true);
        u.prone = m.end_prone || was.prone && !m.attempt_stand;
        if wide { u.x6_mut().stand = m.x6().stand; }
        for &t in &foes {
            if !q[t].alive { rows.extend([0.0; 12]); continue; }
            let los = bot_sim::los::combat_los(&v.board, &q[*j], &q[t]);
            let (give, take) = (volley(&v.board, &q, *j, t), volley(&v.board, &q, t, *j));
            rows.extend([m.dest.distance(q[t].pos) as f32, b(los.has_los), los.modifier as f32, b(los.partial_cover), give.0, give.1, take.0, take.1,
                bot_sim::los::hit_arc(q[t].pos, q[t].facing, m.dest) as u8 as f32, bot_sim::los::hit_arc(m.dest, m.facing, q[t].pos) as u8 as f32,
                bot_sim::combat::kick_to_hit(&v.board, &q[*j], &q[t]).map_or(0.0, p2d6), bot_sim::combat::kick_to_hit(&v.board, &q[t], &q[*j]).map_or(0.0, p2d6)]);
        }
        q[*j] = was;
    }
    if wide { ordered11(v, menu, &order, &mut rows); }
    Ok(rows)
}

pub fn packet(v: &PublicState, loser: u8, k: usize, rows: &[f32]) -> Vec<u8> {
    let n0 = v.mechs.iter().filter(|m| m.team == 0).count();
    let header = [
        if enabled11() { MAGIC11 } else { 0x4d390001 },
        v.board.width as u32,
        v.board.height as u32,
        v.mechs.len() as u32,
        n0 as u32,
        v.team().into(),
        loser.into(),
        k as u32,
        rows.len() as u32,
    ];
    let mut wire = Vec::with_capacity(36 + 4 * rows.len() + 19 * v.board.hexes.len());
    wire.extend(header.into_iter().flat_map(u32::to_le_bytes));
    wire.extend(rows.iter().copied().flat_map(f32::to_le_bytes));
    wire.extend(hexes(&v.board));
    wire
}
