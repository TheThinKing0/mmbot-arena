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
    let cfg = fast::PlannerConfig::parse("roll=3").unwrap();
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
        let v = evaluator::evaluate_after_moves(&projected, s.team(), seed, 32);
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
        1 => exhaustive(s).0,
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
