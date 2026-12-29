mod queen {
    include!("queen_adapter.rs");
    pub(super) fn spatial_marks(s: &PublicState, items: &[MoveCandidate], seed: u64) -> Vec<f64> {
        let mut buf = fast::PlannerScratch::default();
        let cfg = fast::PlannerConfig::parse("roll=3").unwrap();
        items
            .iter()
            .map(|m| {
                fast::project(s, m, &mut buf, &cfg);
                let mut projected = PublicState {
                    board: s.board.clone(),
                    focus: s.focus,
                    order: vec![],
                    mechs: buf.roll_mechs.clone(),
                };
                evaluator::evaluate_after_moves(&mut projected, s.team(), seed, 32)
            })
            .collect()
    }
    pub(super) fn finalists(s:&PublicState,seed:u64)->(MoveCandidate,Vec<(usize,f64)>){spatial(s,seed)}
    pub(super) fn corrected(s: &PublicState) -> (MoveCandidate, Vec<(usize, f32)>) {
        exhaustive(s)
    }
    pub(super) fn rescore(s: &PublicState, id: usize) -> f64 {
        let (_, q) = control(s, Some(id), false);
        assert_eq!(q.values.len(), 1);
        assert_eq!(q.values[0].0, id);
        q.values[0].1 as f64
    }
}

mod pretender {
    include!("pretender.rs");
}
