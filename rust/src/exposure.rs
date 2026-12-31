// BOT_EXPOSURE=2 samples the fitted reply distribution below.
// BOT_EXPOSURE=1. On alternate matched samples let a second evaluator
// compare the usual reply with legal orders that keep the firing hex.
// The fast vote and its cache stay independent of which sample is playing.
use super::*;

pub(crate) fn model() -> u8 {
    static ENV: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let default = *ENV.get_or_init(|| match env::var("BOT_EXPOSURE").as_deref() {
        Ok("1") => 1,
        Ok("2") => 2,
        _ => 0,
    });
    match search_plan::plan().exposure {
        0 => default,
        setting => setting,
    }
}

pub(super) fn reply(
    v: &PublicState,
    observer: u8,
    mode: Option<Mode>,
    ordinary: MoveCandidate,
    menus: &std::sync::Mutex<Menus>,
) -> MoveCandidate {
    if v.team() == observer || !mode.is_some_and(|m| m.sample % 2 == 1) || model() != 1 {
        return ordinary;
    }
    let actor = &v.mechs[v.actor()];
    if actor.mid_move() || ordinary.dest == actor.pos {
        return ordinary;
    }
    let legal = Menus::of(menus, v);
    let score = |m| bot_sim::bot::score_move_candidate(&v.board, &v.mechs, v.actor(), m);
    let mut best = (score(&ordinary), ordinary);
    for m in legal
        .iter()
        .filter(|m| m.dest == actor.pos && m.hexes_moved == 0)
    {
        let value = score(m);
        if value > best.0 {
            best = (value, *m);
        }
    }
    best.1
}

// A multinomial choice among distinct legal (hex, facing, mode) replies.
// The highest first-pass score represents duplicate routes. The short list
// and the best 64 orders are augmented with turns at the starting hex.
// Training and diagnostics: mixed_units/reply_measure.py.
const WEIGHTS: [f64; 10] = [
    0.07863641,
    -0.51276992,
    0.70673778,
    1.60295923,
    1.43457779,
    -0.49630763,
    -1.69394757,
    -0.77654311,
    0.60282878,
    0.25366889,
];

pub(crate) struct Distribution(Box<[(f64, MoveCandidate)]>);
impl Distribution {
    pub(crate) fn bytes(&self) -> usize {
        std::mem::size_of_val(&*self.0)
    }
    pub(crate) fn draw(&self, seed: u64) -> MoveCandidate {
        let x = (seed >> 11) as f64 * (1.0 / (1u64 << 53) as f64);
        let target = x * self.0.last().unwrap().0;
        let i = self.0.partition_point(|&(edge, _)| edge <= target);
        self.0[i.min(self.0.len() - 1)].1
    }
}

pub(crate) fn distribution(
    actor: &Mech,
    legal: &[MoveCandidate],
    first: &[(f32, usize)],
    second: &[(f32, usize)],
    winner: MoveCandidate,
) -> Option<Distribution> {
    let best = first.first()?.0;
    let mut options = Vec::with_capacity(72);
    let mut seen = std::collections::HashSet::with_capacity(72);
    let mut high = f64::NEG_INFINITY;
    for (rank, &(score, j)) in first.iter().enumerate() {
        let m = legal[j];
        let here = m.dest == actor.pos;
        let listed = second.iter().any(|&(_, k)| k == j);
        if rank >= 64 && !here && !listed {
            continue;
        }
        let key = |a: MoveCandidate| (a.dest.x, a.dest.y, a.facing, a.mode as u8);
        if !seen.insert(key(m)) {
            continue;
        }
        let features = [
            f64::from((best - score).clamp(0., 40.)) / 5.,
            (rank as f64).ln_1p(),
            f64::from(key(m) == key(winner)),
            f64::from(listed),
            f64::from(here && m.facing == actor.facing),
            f64::from(here && m.facing != actor.facing),
            f64::from(m.mode == bot_sim::mech::MoveMode::Jump),
            f64::from(m.mode == bot_sim::mech::MoveMode::Run),
            f64::from(m.tmm()),
            f64::from(m.hexes_moved) / 5.,
        ];
        let logit = features
            .into_iter()
            .zip(WEIGHTS)
            .map(|(x, w)| x * w)
            .sum::<f64>();
        if !logit.is_finite() {
            return None;
        }
        high = high.max(logit);
        options.push((logit, m));
    }
    let mut cumulative = 0.;
    for (logit, _) in &mut options {
        cumulative += (*logit - high).exp();
        *logit = cumulative;
    }
    Some(Distribution(options.into_boxed_slice()))
}
