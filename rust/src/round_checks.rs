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
fn exposure_only_reconsiders_later_enemy_moves_on_alternate_samples() {
    let mut s = duel();
    s.mechs[1].moved_this_turn = true;
    s.order = vec![0];
    let menu = s.legal();
    let score = |m: &MoveCandidate| bot_sim::bot::score_move_candidate(&s.board, &s.mechs, 0, m);
    let away = *menu.iter().filter(|m| m.dest != s.mechs[0].pos)
        .min_by(|a, b| score(a).total_cmp(&score(b))).unwrap();
    let menus = std::sync::Mutex::new(Menus::default());
    let reply = |side, sample| exposure::reply(&s, side, Some(Mode { sample, ..Mode::default() }), away, &menus);
    assert_eq!(search_plan::parse("").exposure, 0);
    let prior = search_plan::swap(Some(search_plan::parse("exposure=1")));
    assert_eq!(reply(0, 1), away);
    assert_eq!(reply(1, 0), away);
    let other = reply(1, 1);
    assert!(menu.contains(&other) && score(&other) > score(&away));
    assert_eq!(other.dest, s.mechs[0].pos);
    assert_eq!(reply(1, 3), other);
    search_plan::swap(prior);
}

#[test]
fn reply_distribution_draws_after_the_cache_and_keeps_the_ordinary_vote() {
    // Test binaries skip main, and another test may have cached the exact
    // vote. A fresh process reads the released fast vote before first use.
    if env::var_os("REPLY_CACHE_TEST_CHILD").is_none() {
        let out = std::process::Command::new(env::current_exe().unwrap())
            .args(["--exact", "council_move::round_checks::reply_distribution_draws_after_the_cache_and_keeps_the_ordinary_vote",
                   "--test-threads=1", "--nocapture"])
            .env("REPLY_CACHE_TEST_CHILD", "1")
            .env("BOT_COUNCIL_MODEL", "1")
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
        return;
    }
    assert_eq!(council_cfg().fq, 1);
    let mut s = duel();
    s.mechs[1].moved_this_turn = true;
    s.order = vec![0];
    let _guard = Local::enter();
    let legal = s.legal();
    let ordinary = vote_weighted::with_legal(&s, 7, false, || legal.clone());
    let sampled = vote_weighted::with_legal(&s, 7, true, || legal.clone());
    let pick = |seed, sample| vote_weighted::with_legal(&s, seed, sample, || panic!("expected cache hit"));
    assert_eq!(pick(7, true), sampled);
    assert_eq!(pick(7, false), ordinary);
    let mut different = false;
    for seed in 0..64 {
        let m = pick(seed * (u64::MAX / 64), true);
        assert!(legal.contains(&m));
        different |= m != sampled;
    }
    assert!(different);
    assert_eq!(search_plan::parse("exposure=2").exposure, 2);
    assert_eq!(queen_plan::parse("exposure=2").search.exposure, 2);
}

#[test]
fn cache_retains_the_declared_dfa_height_but_not_spent_mp() {
    let mut s = duel();
    s.mechs[1].moved_this_turn = true;
    let mv = s.legal().into_iter().find(|m| m.run_path.attack() == Some((bot_sim::charge_dfa::DFA, 1))).unwrap();
    bot_sim::charge_dfa::declare(&mut s.board, &mut s.mechs, 0, mv, &mut Rng::new(7), &mut 0);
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

#[test]
fn mine_knowledge_changes_the_menu_key_and_public_binding() {
    use bot_sim::{equipment_switches::{EquipmentSwitches, MINES}, mines6};
    let mut s = duel();
    s.board.switches = EquipmentSwitches::of(MINES);
    let at = Coord::new(5, 7);
    let history = || phase_history::PublicHistory {
        phase: phase_history::PublicPhase { session: 1, round: 1, observer: 0, loser: 0, used: [0, 0], dealt: None },
        actor_ids: &[7, 8], shots: &[], hex: &[], finders: &[], standalone: &[],
    };
    let bound = phase_history::bind_public(&s.board, &s.mechs, history()).unwrap();
    let clean = cache_key(&s).unwrap();
    mines6::place(&s.board, at, 1, 2).unwrap();
    assert!(bound == phase_history::bind_public(&s.board, &s.mechs, history()).unwrap());
    let mut observer = s.clone();
    observer.board.mines.restrict(0);
    assert_eq!(clean, cache_key(&observer).unwrap());
    let mut scout = s.mechs[0];
    scout.has_bap = true;
    scout.probe_range = 4;
    mines6::reveal_in(&s.board, &s.mechs, &scout);
    assert_ne!(clean, cache_key(&s).unwrap());
    assert!(bound != phase_history::bind_public(&s.board, &s.mechs, history()).unwrap());
    let seeded = (0..100).find(|&n| Rng::new(n).roll_2d6() >= 5).unwrap();
    assert!(mines6::clear(&s.board, at, &mut Rng::new(seeded)));
    assert!(bound == phase_history::bind_public(&s.board, &s.mechs, history()).unwrap());
}

#[test]
fn a_collapse_invalidates_a_cached_jump_despite_identical_units() {
    use bot_sim::{bld6, x6::Bld};
    let mut s = duel();
    let site = Coord::new(5, 7);
    *s.board.bld_mut(site) = Bld { class: bld6::LIGHT, levels: 2, ..Default::default() };
    let cache = std::sync::Mutex::new(Menus::default());
    let intact = s.board.clone();
    let roof = |m: &MoveCandidate| m.dest == site && m.x6().stand == bld6::ROOF;
    assert!(Menus::of(&cache, &s).iter().any(roof));
    bot_sim::bldfall6::collapse(&mut s.board, &mut s.mechs, site, false, &mut Rng::new(1));
    let after = Menus::of(&cache, &s);
    assert!(!after.iter().any(roof));
    assert_eq!(*after, s.legal());
    s.board = intact;
    assert!(Menus::of(&cache, &s).iter().any(roof));
}

#[test]
fn movement_forecast_accepts_a_fallen_charger_before_the_ranged_phase() {
    let mut s = duel();
    let mut waiting = s.mechs[0];
    waiting.id = 12;
    waiting.team = 1;
    waiting.pos = Coord::new(8, 8);
    s.mechs.push(waiting);
    s.mechs[1].moved_this_turn = true;
    let mv = s.legal().into_iter().find(|m| m.run_path.attack() == Some((bot_sim::charge_dfa::CHARGE, 1))).unwrap();
    let mut dice = Rng::new(7);
    bot_sim::charge_dfa::declare(&mut s.board, &mut s.mechs, 0, mv, &mut dice, &mut 0);
    combat::apply_fall(&s.board, &mut s.mechs[0], 0, true, &mut dice);
    s.order = vec![2];
    assert!(!s.mechs[0].charge.unwrap().forced_miss);
    assert_eq!(phase_history::project_physical(&s.board, &s.mechs, 0, 0, &[]).err(), Some("unsettled movement displacement"));

    // Core p.78. The target's teammate still gets a movement decision
    // while the fallen attacker's charge awaits the end of ranged fire.
    s.focus[1] = Some(0);
    let mut s = input(&s, 0).unwrap();
    assert_eq!(s.actor(), 2);
    assert!(!s.legal().is_empty());
    let ctx = context(&s, 0).unwrap();
    assert_eq!(ctx.turns_used(), [0, 0]);
    assert!(ctx.declared().is_empty());
    let mut land = s.board.clone();
    phase_history::with_prefix(&s.board, &ctx, || phase_history::resolve(&mut land, &mut s.mechs, &[], &mut dice));
    let settled = s.mechs[0].charge.unwrap();
    assert!(settled.forced_miss && !settled.cancelled);
    phase_history::project_physical(&s.board, &s.mechs, 0, 0, &[]).unwrap();
}

#[test]
fn blind_declarations_are_private_until_both_sides_finish() {
    let mut s = duel();
    s.order.clear();
    let saved = game_rules::options();
    alternating_turns::clear();
    alternating_turns::blind::enable();
    let enabled = game_rules::options();
    assert_eq!(game_rules::RulesOptions::parse(&enabled.header()), Some(enabled));
    let mut phase = alternating_turns::blind::Phase::start(&s.mechs).unwrap();
    for side in [1, 0] {
        phase.enter(&mut s.mechs, side);
        let prefix = phase_history::capture_prefix(&s.mechs, side);
        assert_eq!(prefix.turns_used(), [0, 0]);
        assert_eq!(prefix.dealt().unwrap().sides(), [side, 1-side]);
        assert!(prefix.declared().is_empty());
        assert!(alternating_turns::declared().is_empty());
        if side == 1 { s.mechs[1].heat = 26; }
        else { assert_ne!(s.mechs[1].heat, 26); }
        alternating_turns::declare(hold(side as usize));
    }
    phase.finish(&mut s.mechs);
    assert_eq!(s.mechs[1].heat, 26);
    assert_eq!(alternating_turns::declared(), [hold(1), hold(0)]);
    alternating_turns::clear();
    game_rules::set_options(Some(saved));
    assert!(alternating_turns::blind::Phase::start(&s.mechs).is_none());
}

#[test]
fn both_search_bots_and_move_forecast_finish_blind_two_by_two() {
    // main() installs the release search settings before the first OnceLock
    // access. A test binary skips main and may already have cached defaults.
    if env::var_os("SIMFIRE_CHECK_CHILD").is_none() {
        let status = std::process::Command::new(env::current_exe().unwrap())
            .args(["--exact", "council_move::round_checks::both_search_bots_and_move_forecast_finish_blind_two_by_two",
                   "--test-threads=1", "--nocapture"])
            .env("SIMFIRE_CHECK_CHILD", "1")
            .env("BOT_THREADS", "2")
            .env("BOT_COUNCIL_FIRE_ROUNDS", "1").env("BOT_COUNCIL_FIRE_LEAF", "1")
            .env("BOT_COUNCIL_MODEL", "1").env("BOT_COUNCIL_FIRE_SEEDS", "8")
            .env("BOT_SEARCH_ENEMY_MODEL", "11").env("BOT_SEARCH_OWN_MODEL", "11")
            .output().unwrap();
        assert!(status.status.success(), "{}", String::from_utf8_lossy(&status.stderr));
        assert!(String::from_utf8_lossy(&status.stdout).contains("1 passed"));
        return;
    }
    let mut s = duel();
    s.order.clear();
    s.mechs[1].facing = 3;
    for i in 0..2 {
        let mut m = s.mechs[i];
        m.id += 2;
        m.pos = Coord::new(7, m.pos.y);
        s.mechs.push(m);
    }
    alternating_turns::clear();
    alternating_turns::blind::enable();
    bot_sim::los::set_model_board(Some(&s.board));
    let mut trial = s.clone();
    simulated_orders(&mut trial, 0, 1).unwrap();
    assert_eq!(alternating_turns::declared().len(), 4);
    alternating_turns::clear();
    let mut phase = alternating_turns::blind::Phase::start(&s.mechs).unwrap();
    for (n, side) in [1u8, 0, 0, 1].into_iter().enumerate() {
        phase.enter(&mut s.mechs, side);
        let p = phase_history::capture_prefix(&s.mechs, side).for_initiative(1);
        assert_eq!(p.declared().len(), n / 2);
        assert!(p.declared().iter().all(|d| s.mechs[d.attacker_idx].team == side));
        let role = if side == 0 { 12 } else { 17 };
        s.focus = [None; 2];
        s.focus[side as usize] = Some(1-side as usize);
        let (plan, shot) = crate::bot_turn::proposal(&s, &p, side, role, 7).unwrap();
        phase_history::publish(&s.board, &mut s.mechs, shot, &plan, BinPolicy::Drain);
    }
    phase.finish(&mut s.mechs);
    let all = alternating_turns::declared();
    assert_eq!(all.len(), 4);
    assert!(all.iter().any(|d| d.weapon_mask != 0));
    phase_history::resolve(&mut s.board, &mut s.mechs, &all, &mut Rng::new(13));
    alternating_turns::clear();
    game_rules::set_options(None);
}
