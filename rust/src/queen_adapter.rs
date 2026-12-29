use bot_sim::{
    combat::WeaponDeclaration, movement::MoveCandidate, queen_planner::choose_planned_weapons,
};
use move_planner::{evaluator, proposer, queen_config, PublicState};
#[allow(dead_code)]
mod fast {
    include!("queen_scored.rs");
}

fn control(
    s: &PublicState,
    request: Option<usize>,
    rank: bool,
) -> (MoveCandidate, fast::PlannerScratch) {
    let mut buf = fast::PlannerScratch::default();
    if let Some(id) = request {
        buf.requested.push(id)
    }
    buf.rank_only = rank;
    buf.remaining.extend_from_slice(&s.order[1..]);
    let cfg = fast::PlannerConfig::parse(if SHARED_FIRE.with(|c| c.get()) { "roll=3,share=1,w.share_beta=0.4" } else { "roll=3" }).unwrap();
    let action = fast::choose_planned_move(
        &cfg,
        &s.board,
        &s.mechs,
        s.actor(),
        s.target(s.team()),
        &mut buf,
    );
    (action, buf)
}
fn exhaustive(s: &PublicState) -> (MoveCandidate, Vec<(usize, f32)>) {
    let (fallback, base) = control(s, None, true);
    if base.self_cands.len() <= 1 {
        return (fallback, vec![]);
    }
    let mut scores = vec![];
    for &id in &base.ids {
        let (candidate, v) = control(s, Some(id), false);
        assert_eq!(v.values.len(), 1);
        assert_eq!(v.values[0].0, id);
        assert_eq!(candidate, base.self_cands[id]);
        let value = v.values[0].1;
        assert!(value.is_finite());
        scores.push((value, id));
    }
    assert!(!scores.is_empty());
    let cfg = fast::PlannerConfig::default();
    fast::weigh(&cfg, &s.mechs[s.actor()], &base.self_cands, &mut scores);
    let mut best = f32::NEG_INFINITY;
    let mut selected = fallback;
    for &(value, id) in &scores {
        if value > best {
            best = value;
            selected = base.self_cands[id]
        }
    }
    (selected, scores.into_iter().map(|(v, id)| (id, v)).collect())
}

/// Which Mek moves next. All but `LeastMobile` compare the best move of every eligible Mek; a test setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstMover {
    /// The rule of the release.
    LeastMobile,
    /// The Mek whose best move loses the fewest points to the enemy's best reply.
    LeastLoss,
    /// The Mek whose best move leaves it the least expected damage from the enemies still to move.
    Safest,
    /// As `Safest`, as a share of the Mek's remaining armor and structure.
    SafestShare,
    /// The Mek whose best move gives the lance the best forecast exchange once everyone has moved.
    BestForecast,
}
thread_local! { static FIRST_MOVER: std::cell::Cell<FirstMover> = const { std::cell::Cell::new(FirstMover::LeastMobile) }; }
thread_local! {
    static SHARED_FIRE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The unit and move `first_mover` settled on, for the `choose` that follows it on the same state.
    static SETTLED: std::cell::Cell<Option<(usize, MoveCandidate)>> = const { std::cell::Cell::new(None) };
}
/// An enemy's volley is shared among the Meks it can hit, also in the fall risk; a test setting.
pub fn set_shared_fire(on: bool) {
    SHARED_FIRE.with(|c| c.set(on));
}
pub fn set_first_mover(rule: FirstMover) {
    FIRST_MOVER.with(|c| c.set(rule));
}

/// Queen's test setting: "1" `SafestShare` with shared fire, "2" `SafestShare` alone, else the release. QUEEN_TEST_BUNDLE when
/// the program runs, else its value when it was built. The release sets it at neither time.
pub fn set_test_bundle() {
    let set = std::env::var("QUEEN_TEST_BUNDLE").unwrap_or(option_env!("QUEEN_TEST_BUNDLE").unwrap_or("").into());
    if set == "1" || set == "2" {
        set_first_mover(FirstMover::SafestShare);
        set_shared_fire(set == "1");
    }
}

/// The Mek a comparing rule selects; None leaves the choice to the release rule. Ties go to the least mobile.
pub fn first_mover(s: &PublicState) -> Option<usize> {
    let rule = FIRST_MOVER.with(|c| c.get());
    if rule == FirstMover::LeastMobile || s.mechs[s.actor()].mid_move() {
        return None;
    }
    let mut pool = s.own();
    if pool.len() < 2 {
        return None;
    }
    pool.sort_by_key(|&i| (s.mechs[i].effective_run_mp().max(s.mechs[i].effective_jump_mp() + 1), i));
    let mut best: Option<(f32, usize, MoveCandidate)> = None;
    for u in pool {
        let mut view = s.clone();
        view.set_actor(u);
        let Some((mv, one, two, exchange)) = appraise(&view) else { return Some(u) }; // one legal move: nothing to lose
        let cost = match rule {
            FirstMover::LeastLoss => one - two,
            FirstMover::BestForecast => -exchange,
            _ => {
                let danger = fast::danger_to_come(&view.board, &view.mechs, u, &mv);
                let m = &view.mechs[u];
                let left = m.total_armor() as f32 + m.internal.iter().map(|&x| f32::from(x)).sum::<f32>();
                if rule == FirstMover::Safest { danger } else { danger / left.max(1.0) }
            }
        };
        if best.is_none_or(|(b, _, _)| cost < b) {
            best = Some((cost, u, mv));
        }
    }
    best.map(|(_, u, mv)| {
        SETTLED.with(|c| c.set(Some((u, mv))));
        u
    })
}

/// The actor's move as `exhaustive` chooses it, with its score before and after the enemy's reply and its rollout.
fn appraise(s: &PublicState) -> Option<(MoveCandidate, f32, f32, f32)> {
    let (_, base) = control(s, None, true);
    if base.self_cands.len() <= 1 {
        return None;
    }
    let (mut scores, mut parts) = (vec![], vec![]);
    for &id in &base.ids {
        let (_, v) = control(s, Some(id), false);
        parts.push((id, v.scored[0].0, v.parts[0].0, v.parts[0].1));
        scores.push((v.values[0].1, id));
    }
    fast::weigh(&fast::PlannerConfig::default(), &s.mechs[s.actor()], &base.self_cands, &mut scores);
    let mut best: Option<(f32, usize)> = None;
    for &(value, id) in &scores {
        if best.is_none_or(|(b, _)| value > b) {
            best = Some((value, id));
        }
    }
    let id = best?.1;
    let &(_, one, two, exchange) = parts.iter().find(|p| p.0 == id)?;
    Some((base.self_cands[id], one, two, exchange))
}

fn spatial(s: &PublicState, seed: u64) -> (MoveCandidate, Vec<(usize, f64)>) {
    let mut m = proposer::propose(s);
    assert!(!m.legal.is_empty());
    if m.legal.len() == 1 {
        return (m.legal[0], vec![]);
    }
    if m.legal.iter().all(|x| x.dest == m.legal[0].dest) {
        m.finalists.truncate(2)
    }
    let mut buf = fast::PlannerScratch::default();
    let cfg = fast::PlannerConfig::parse("roll=3").unwrap();
    let mut projected = PublicState {
        board: s.board.clone(),
        focus: s.focus,
        order: vec![],
        mechs: vec![],
    };
    let mut scores = vec![];
    for &id in &m.finalists {
        fast::project(s, &m.legal[id], &mut buf, &cfg);
        projected.mechs.clone_from(&buf.roll_mechs);
        let v = evaluator::evaluate_after_moves(&mut projected, s.team(), seed, 32);
        assert!(v.is_finite());
        scores.push((id, v));
    }
    let id = scores
        .iter()
        .copied()
        .reduce(|a, b| {
            if b.1 > a.1 || (b.1 == a.1 && b.0 < a.0) {
                b
            } else {
                a
            }
        })
        .unwrap()
        .0;
    (m.legal[id], scores)
}

pub fn choose(s: &PublicState, bot: u8, seed: u64) -> MoveCandidate {
    match bot {
        0 => control(s, None, false).0,
        1 => match SETTLED.with(|c| c.take()) {
            Some((u, mv)) if u == s.actor() => mv,
            _ => exhaustive(s).0,
        },
        2 => spatial(s, seed).0,
        _ => unreachable!(),
    }
}
pub fn fire(s: &PublicState, team: u8) -> Vec<WeaponDeclaration> {
    let mut out = vec![];
    choose_planned_weapons(
        &queen_config(),
        &s.board,
        &s.mechs,
        team,
        s.target(team),
        &mut out,
    );
    out
}
