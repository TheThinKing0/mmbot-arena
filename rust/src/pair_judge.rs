//! Directed edges from one live Mek to an enemy, scored by the same function
//! in both directions. No actor, initiative, clock, player, or dice inputs.
use super::{position_score, Board, Mech, PublicState};
use bot_sim::{area6, artillery_plan, bldcalc6, combat, hex::Coord, los, movement};

pub const D: usize = 48;
const H: usize = 8;
pub struct Row {
    pub base: f32,
    pub edges: Vec<(f32, [f32; D])>,
}

// Reach is a set of end hexes with facing bits, not a probability of a
// successful path. For buildings use the layered move menu, not its flat view.
fn reach(s: &PublicState, i: usize) -> Vec<(Coord, u8)> {
    let b = &s.board;
    let mut mask = Vec::new();
    movement::with_scratch(|scratch| {
        if b.has_bld() {
            mask.resize(b.hexes.len(), 0);
            let mut moves = Vec::new();
            movement::enumerate_moves(b, &s.mechs, i, scratch, &mut moves);
            for m in moves {
                mask[b.index(m.dest)] |= 1 << m.facing;
            }
        } else {
            movement::compute_unit_reach(b, &s.mechs, i, scratch, &mut mask);
        }
    });
    let w = b.width as usize;
    mask.into_iter()
        .enumerate()
        .filter(|&(_, m)| m != 0)
        .map(|(k, m)| (Coord::new((k % w) as i16, (k / w) as i16), m))
        .collect()
}

// Distance game on the two independent reach sets, holding other occupancy
// fixed. A wants to close, B to escape. No two Meks may claim the same hex
// in this geometric comparison. These are not simulations of a joint move.
fn pursuit(a: &[(Coord, u8)], b: &[(Coord, u8)], target: &Mech) -> [f32; 8] {
    if a.is_empty() || b.is_empty() {
        return [0.; 8];
    }
    let mut near = vec![i32::MAX; b.len()];
    let (mut min, mut max, mut first, mut rear, mut forward, mut facings) =
        (i32::MAX, 0, i32::MAX, 0, 0, 0);
    for &(x, mask) in a {
        let d = x.distance(target.pos);
        min = min.min(d);
        max = max.max(d);
        facings += mask.count_ones();
        let back = los::hit_arc(target.pos, target.facing, x) == los::Arc::Rear;
        rear += i32::from(back);
        forward += i32::from(
            back && (0..6).any(|f| {
                mask & (1 << f) != 0 && los::firing_arc(x, f, 0, target.pos) == los::Arc::Front
            }),
        );
        let mut far = 0;
        for (&(y, _), closest) in b.iter().zip(&mut near) {
            let d = x.distance(y);
            if d > 0 {
                far = far.max(d);
                *closest = (*closest).min(d);
            }
        }
        if far > 0 {
            first = first.min(far);
        }
    }
    let second = near
        .into_iter()
        .filter(|&n| n < i32::MAX)
        .max()
        .unwrap_or(0);
    [
        a.len() as f32 / 100.,
        facings as f32 / 600.,
        min as f32 / 12.,
        max as f32 / 12.,
        if first == i32::MAX {
            0.
        } else {
            first as f32 / 12.
        },
        second as f32 / 12.,
        rear as f32 / a.len() as f32,
        forward as f32 / a.len() as f32,
    ]
}

fn unit(board: &Board, ms: &[Mech], i: usize) -> [f32; 18] {
    let m = &ms[i];
    let f = |v: bool| u8::from(v) as f32;
    let legs = (0..8)
        .filter(|&l| m.is_leg(l) && m.internal[l] == 0)
        .count()
        + usize::from(m.is_tripod() && m.x6().center_leg[1] == 0);
    let ready = (0..m.num_weapons as usize)
        .filter(|&w| m.weapon_ready(w))
        .count();
    [
        m.bv as f32 / 2000.,
        m.total_armor() as f32 / 200.,
        m.total_internal() as f32 / 100.,
        m.heat as f32 / 20.,
        m.base_cooling() as f32 / 20.,
        m.effective_run_mp() as f32 / 10.,
        m.effective_jump_mp() as f32 / 8.,
        f(m.prone),
        f(m.is_immobile()),
        legs as f32,
        (4..6).filter(|&l| !m.is_leg(l) && m.internal[l] == 0).count() as f32,
        ready as f32 / 8.,
        combat::prob_2d6(i32::from(m.piloting) + m.psr_forecast_mod()),
        m.weather.cooling as f32 / 3.,
        m.weather_psr() as f32 / 3.,
        bldcalc6::collapse_loss(board, m) / 20.,
        artillery_plan::exposure(board, ms, i, m) / 20.,
        if m.shutdown || m.pilot_unconscious {
            0.
        } else {
            artillery_plan::pose(board, ms, i, m, &[]) / 20.
        },
    ]
}

pub fn features(state: &PublicState, full: bool, opening: bool) -> Option<Row> {
    let mut s = state.clone();
    if !opening {
        combat::begin_round(&mut s.mechs);
    }
    let ms = &s.mechs;
    let b = &s.board;
    let live: Vec<_> = ms
        .iter()
        .enumerate()
        .filter_map(|(i, m)| m.alive.then_some(i))
        .collect();
    let count = [0, 1].map(|t| live.iter().filter(|&&i| ms[i].team == t).count());
    if count.iter().any(|&n| !(1..=4).contains(&n)) || count.iter().sum::<usize>() != live.len() {
        return None;
    }
    let n = ms.len();
    let mut shots = vec![(0., 0., 0.); n * n];
    let mut reach_sets = vec![vec![]; n];
    let mut units = vec![[0.; 18]; n];
    for &i in &live {
        units[i] = unit(b, ms, i);
        if full {
            reach_sets[i] = reach(&s, i);
        }
    }
    let base = position_score::with_volleys(&s, &mut shots) as f32;
    let mut edges = Vec::with_capacity(2 * count[0] * count[1]);
    for &i in &live {
        let a = &ms[i];
        for &j in &live {
            let t = &ms[j];
            if a.team == t.team {
                continue;
            }
            let (damage, p, guns) = shots[i * n + j];
            let hit = los::combat_arc(b, a, t);
            let rear = hit == los::Arc::Rear;
            let flank = match hit {
                los::Arc::Left => 2,
                los::Arc::Right => 3,
                _ => 1,
            };
            let armor = |loc: usize| t.armor[if rear { loc + 7 } else { loc }] as f32;
            let sight = los::combat_los(b, a, t);
            let mut support = 0f64;
            let mut cover = 0f64;
            for &k in &live {
                if k != i && ms[k].team == a.team {
                    support += shots[k * n + j].0 as f64;
                    if shots[j * n + i].1 > 0. {
                        cover += shots[k * n + j].0 as f64
                    }
                }
            }
            let mut x = [0.; D];
            x[..18].copy_from_slice(&units[i]);
            x[18..40].copy_from_slice(&[
                a.pos.distance(t.pos) as f32 / 12.,
                damage / 20.,
                p,
                guns / 8.,
                shots[j * n + i].0 / 20.,
                support as f32 / 20.,
                cover as f32 / 20.,
                u8::from(sight.has_los) as f32,
                sight.modifier as f32 / 4.,
                u8::from(sight.partial_cover) as f32,
                u8::from(rear) as f32,
                u8::from(flank != 1) as f32,
                armor(1) / 30.,
                armor(flank) / 24.,
                armor(2).min(armor(3)) / 24.,
                t.internal[1] as f32 / 20.,
                t.internal[flank] as f32 / 20.,
                t.armor[0] as f32 / 9.,
                t.armor[6].min(t.armor[7]) as f32 / 20.,
                artillery_plan::designation(b, ms, a.team, j) / 20.,
                u8::from(area6::armed(a)) as f32,
                u8::from(bot_sim::bldhit6::half_hidden(b, t)) as f32,
            ]);
            if full {
                x[40..].copy_from_slice(&pursuit(&reach_sets[i], &reach_sets[j], t));
            }
            edges.push((
                if a.team == 0 {
                    1. / count[1] as f32
                } else {
                    -1. / count[0] as f32
                },
                x,
            ));
        }
    }
    Some(Row { base, edges })
}

// Little-endian PJ01: depth flag, baseline coefficient, direct weights,
// row-major hidden matrix, bias and readout. No constant on a whole side.
pub struct Model {
    pub full: bool,
    w: Vec<f32>,
}
impl Model {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 8 + 4 * (1 + D + H * (D + 2)) || &bytes[..4] != b"PJ01" {
            return None;
        }
        let full = match u32::from_le_bytes(bytes[4..8].try_into().ok()?) {
            0 => false,
            1 => true,
            _ => return None,
        };
        let w: Vec<_> = bytes[8..]
            .chunks_exact(4)
            .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
            .collect();
        w.iter()
            .all(|v| v.is_finite() && v.abs() < 1000.)
            .then_some(Self { full, w })
    }
    pub fn logit(&self, r: &Row) -> f64 {
        let dot = |x: &[f32], w: &[f32]| x.iter().zip(w).map(|(a, b)| a * b).sum::<f32>();
        let (linear, hidden) = self.w[1..].split_at(D);
        let (matrix, tail) = hidden.split_at(H * D);
        let mut sums = [0f64; 2];
        for (scale, x) in &r.edges {
            let mut v = dot(x, linear);
            for (k, w) in matrix.chunks_exact(D).enumerate() {
                v += (dot(x, w) + tail[k]).tanh() * tail[H + k];
            }
            sums[usize::from(*scale < 0.)] += f64::from(v * scale.abs());
        }
        f64::from(self.w[0] * r.base) + (sums[0] - sums[1])
    }
}
pub fn score(s: &PublicState, team: u8) -> f64 {
    static MODEL: std::sync::OnceLock<Model> = std::sync::OnceLock::new();
    let m = MODEL.get_or_init(|| {
        let path = std::env::var_os("BOT_PAIR_MODEL").expect("score=5 requires BOT_PAIR_MODEL");
        Model::read(&std::fs::read(path).expect("pair weights")).expect("invalid PJ01 weights")
    });
    match features(s, m.full, false) {
        Some(r) => (m.logit(&r) * if team == 0 { 0.5 } else { -0.5 }).tanh(),
        None => position_score::score(s, team),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(a: u8, b: u8) -> PublicState {
        let mut s = PublicState {
            board: Board::new_flat(16, 17),
            mechs: vec![],
            order: vec![],
            focus: [None; 2],
        };
        for (team, size) in [(0, a), (1, b)] {
            for k in 0..size {
                let mut m = Mech::from_template(1 + s.mechs.len() as u8, team, k);
                m.pos = Coord::new(2 + 3 * k as i16, 4 + 5 * team as i16);
                m.facing = if team == 0 { 3 } else { 0 };
                s.mechs.push(m);
            }
        }
        s.mechs[0].heat = 9;
        s
    }
    #[test]
    fn quad_front_leg_is_not_an_arm() {
        let mut s = fixture(1, 1);
        let m = &mut s.mechs[0];
        m.x6_mut().entity_kind = bot_sim::x6::QUAD;
        m.internal[4] = 0;
        let x = unit(&s.board, &s.mechs, 0);
        assert_eq!((x[9], x[10]), (1., 0.));
    }
    #[test]
    fn both_seats_and_permutations() {
        let model = Model {
            full: true,
            w: (0..1 + D + H * (D + 2))
                .map(|i| (i as f32).sin() * 0.1)
                .collect(),
        };
        for (a, b) in [(1, 1), (1, 2), (2, 1), (2, 2), (3, 4), (4, 4)] {
            let mut s = fixture(a, b);
            let eval = |s: &PublicState| {
                let row = features(s, true, false).unwrap();
                assert_eq!(row.edges.len(), 2 * a as usize * b as usize);
                assert_eq!(row.base, position_score::log_odds(s) as f32);
                model.logit(&row)
            };
            let v = eval(&s);
            assert!(v.abs() > 1e-6);
            s.mechs.reverse();
            assert!((v - eval(&s)).abs() < 1e-6);
            for m in &mut s.mechs {
                m.team ^= 1;
            }
            assert!((v + eval(&s)).abs() < 1e-6);
        }
    }
    #[test]
    fn fresh_movement_and_public_hazards() {
        let mut s = fixture(1, 1);
        let row = features(&s, true, true).unwrap();
        s.mechs[0].moved_this_turn = true;
        s.mechs[0].move_mode = bot_sim::mech::MoveMode::Run;
        s.mechs[0].hexes_moved = 8;
        assert_eq!(row.edges, features(&s, true, false).unwrap().edges);
        let at = s.mechs[0].pos;
        s.mechs[0].weather.cooling = 2;
        s.board
            .incoming
            .push(bot_sim::arrow6::Announcement::Public {
                shooter: 1,
                mount: 0,
                kind: bot_sim::mech::Munition::Standard,
                aim: Some(at),
            });
        assert!(features(&s, false, false).unwrap().edges[0].1[16] > 0.);
        let house = s.board.bld_mut(at);
        house.class = 3;
        house.levels = 5;
        let x = features(&s, true, false).unwrap().edges[0].1;
        assert!(x[13] > 0. && x[15] > 0. && x[40] > 0.);
    }
    #[test]
    fn bad_weights_and_unsupported_sizes() {
        assert!(Model::read(b"PJ01").is_none());
        let mut blob = b"PJ01".to_vec();
        blob.resize(8 + 4 * (1 + D + H * (D + 2)), 0);
        assert!(Model::read(&blob).is_some());
        blob[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Model::read(&blob).is_none());
        assert!(features(&fixture(5, 2), false, false).is_none());
    }
}
