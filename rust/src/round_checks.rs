use super::*;

fn duel() -> PublicState {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    let text = fs::read_to_string(env::var("TREE_CLUB_MTF").unwrap()).unwrap();
    let mut mechs: Vec<_> = (0..2).map(|i| parse_mtf_str(&text, i + 10, i).unwrap()).collect();
    mechs[0].pos = Coord::new(5, 8);
    mechs[0].facing = 0;
    mechs[1].pos = Coord::new(5, 6);
    PublicState { board: Board::new_flat(12, 12), mechs, order: vec![0, 1], focus: [None; 2] }
}

#[test]
fn cache_retains_the_declared_dfa_height_but_not_spent_mp() {
    let mut s = duel();
    s.mechs[1].moved_this_turn = true;
    let mv = s.legal().into_iter().find(|m| m.run_path.attack() == Some((bot_sim::charge_dfa::DFA, 1))).unwrap();
    bot_sim::charge_dfa::declare(&s.board, &mut s.mechs, 0, mv, &mut Rng::new(7), &mut 0);
    // Give the next mover the same visible positions after a fall in both cases.
    s.mechs[1].prone = true;
    let key = cache_key(&s).unwrap();
    s.mechs[0].charge.as_mut().unwrap().mp_spent += 1;
    assert_eq!(key, cache_key(&s).unwrap());
    s.mechs[0].charge.as_mut().unwrap().target_prone = true;
    assert_ne!(key, cache_key(&s).unwrap());
}

#[test]
fn unconscious_resident_loses_its_slot() {
    let mut s = duel();
    s.mechs[1].pilot_unconscious = true;
    drop_dead(&mut s);
    assert_eq!(s.order, [0]);
    assert!(s.mechs[1].alive);
}

#[test]
fn terminal_move_still_resolves_heat() {
    let mut s = duel();
    let h = s.board.get_mut(s.mechs[0].pos);
    h.acid = true;
    h.water = 2;
    s.mechs[0].pilot_hits = 5;
    s.mechs[1].pilot_hits = 5;
    s.mechs[1].life_support_hit = true;
    s.mechs[1].heat = 10 + s.mechs[1].sink_cooling() as i16;
    let mv = s.legal().into_iter().find(|m| m.mode == MoveMode::Walk && m.hexes_moved == 1).unwrap();
    let seed = (0..4000).find(|&seed| {
        let mut trial = s.clone();
        step(&mut trial, 0, mv, &mut Rng::new(seed)).unwrap();
        !trial.mechs[0].alive
    }).unwrap();
    let ctx = context(&s, 0).unwrap();
    let score = leaf(&s, &ctx, 0, mv, None, (seed, None), wide_cfg(), (1, 0, false), Told::No,
                     &Default::default(), None, None).unwrap();
    assert_eq!(score, 0.);
}
