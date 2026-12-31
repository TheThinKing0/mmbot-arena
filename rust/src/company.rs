//! Bounded movement search for company networks. A full round for every
//! candidate scales with both the number of actors and the eyes of every
//! attacker. Screen every legal move, then compare the strongest candidates
//! with the normal bidirectional salvo, exposure and friendly-eye evaluation.
use super::{council_move, MoveCandidate, PublicState};
use bot_sim::{bot, c3net6, charge_dfa, combat, equipment_switches::C3, ground, phase_history, queen_bot};

pub(super) fn applies(s: &PublicState) -> bool {
    s.board.switches.on(C3) && !s.mechs.iter().any(|m| m.alive && m.walk_on != 0) && s.mechs.iter().any(|m| {
        c3net6::linked(m) && s.mechs.iter().filter(|a| a.team == m.team && a.x6().c3_net == m.x6().c3_net)
            .take(5).count() > 4
    })
}

pub(super) fn choose(raw: &PublicState, loser: u8) -> Result<(usize, MoveCandidate), &'static str> {
    let mut state = council_move::input(raw, loser)?;
    let context = council_move::context(&state, loser)?;
    let mut view = state.clone();
    view.mechs = phase_history::movement_view(&state.mechs)?;
    let result = phase_history::with_prefix(&state.board, &context, || select(&mut view))?;
    state.set_actor(result.0);
    council_move::check_path(&state, result.0, result.1)?;
    Ok(result)
}

fn select(view: &mut PublicState) -> Result<(usize, MoveCandidate), &'static str> {
    let actor = view.actor();
    let pool = if view.mechs[actor].mid_move() { vec![actor] } else { view.own() };
    let mut best = None;
    for i in pool {
        view.set_actor(i);
        let m = &view.mechs[i];
        let board = &view.board;
        let focus = view.focus[m.team as usize];
        let Some(target) = focus.map(|k| &view.mechs[k]) else { return Err("missing focus") };
        let moves = view.legal();
        let preferred = bot::preferred_range(m);
        let mut nominees = [None; 10];
        let mut held = None;
        for (k, mv) in moves.iter().enumerate() {
            if !board.in_bounds(mv.dest) { continue; }
            let distance = mv.dest.distance(target.pos);
            let facing = (6 + mv.facing - mv.dest.direction_to(target.pos)) % 6;
            let turn = f32::from(facing.min(6 - facing));
            let cover = f32::from(board.get(mv.dest).cover());
            let risk = f32::from(ground::price(board, m, mv));
            let shelter = mv.tmm() as f32 + cover - risk;
            let access = -(distance as f32 - preferred).abs() - 1.5 * turn;
            let pressure = 1.5 * shelter + access - mv.attacker_fire_mod() as f32 - 0.25 * f32::from(mv.heat);
            let mut offer = |bucket: usize, value: f32| {
                if nominees[bucket].is_none_or(|(_, old)| value > old) {
                    nominees[bucket] = Some((k, value));
                }
            };
            if let Some((gain, loss)) = charge_dfa::attack_value(board, &view.mechs, i, mv) {
                offer(9, gain - loss + shelter);
                continue;
            }
            if mv.dest == m.pos && mv.facing == m.facing && mv.mp_spent == 0 { held = Some(k); }
            offer(0, pressure);
            offer(1, 3. * shelter + 0.25 * access);
            offer(2, shelter - distance as f32 - turn);
            offer(3, shelter + 0.5 * distance as f32 - turn);
            offer(4 + mv.mode as usize, pressure);
            if mv.x6().unjam { offer(8, pressure); }
        }
        let mut finalists = Vec::new();
        for k in held.into_iter().chain(nominees.into_iter().flatten().map(|(k, _)| k)) {
            if !finalists.contains(&k) { finalists.push(k); }
        }
        if finalists.is_empty() { continue; }
        let mut cache = bot::LosCache::new(board.hexes.len(), view.mechs.len());
        let mut spot = [None; bot_sim::mech::MOST_UNITS];
        for (j, enemy) in view.mechs.iter().enumerate() {
            if enemy.team != m.team && enemy.alive && enemy.walk_on == 0 {
                spot[j] = combat::find_indirect_spotter_mod(board, &view.mechs, i, j);
            }
        }
        let mut baseline = None;
        let mut chosen = None;
        for k in finalists {
            let mv = moves[k];
            let mut hyp = *m;
            bot_sim::bldhit6::put(&mut hyp, (mv.dest, mv.x6().stand));
            hyp.facing = mv.facing;
            hyp.move_mode = mv.mode;
            hyp.hexes_moved = mv.hexes_moved;
            hyp.movement_heat = mv.heat;
            hyp.prone = mv.end_prone;
            hyp.walk_on = 0;
            let score = if let Some((gain, loss)) = charge_dfa::attack_value(board, &view.mechs, i, &mv) {
                gain - loss - bot_sim::fall_risk::price(board, &view.mechs, i, &mv)
            } else {
                queen_bot::eval_board_state_for_mech(board, &view.mechs, i, &hyp, &mv, focus, None, &mut cache, &spot)
            };
            if Some(k) == held { baseline = Some(score); }
            if chosen.is_none_or(|(_, prior)| score > prior) { chosen = Some((mv, score)); }
        }
        if let Some((mv, score)) = chosen {
            let improvement = score - baseline.unwrap_or(0.);
            if best.is_none_or(|(_, _, prior)| improvement > prior) { best = Some((i, mv, improvement)); }
        }
    }
    best.map(|(i, mv, _)| (i, mv)).ok_or("no company movement candidate")
}

#[test]
fn network_screen_preserves_seat_and_legal_path() {
    use bot_sim::{equipment_switches::{EquipmentSwitches, C3, TAG_STEP}, hex::{Board, Coord},
                  mech::{CritSlot, EngineType, Mech, WeaponType, LOC_RT, LOC_RA}};
    let mut b = Board::new_flat(20, 22);
    b.switches = EquipmentSwitches::of(C3 | TAG_STEP);
    let mut ms = Vec::new();
    for team in 0..=1 {
        for k in 0..5 {
            let id = team * 5 + k;
            let mut m = Mech::new_empty(id, team, 0, "linked", 55, 1000, false, EngineType::Standard,
                false, 3, 0, 10, [20; 11], [true; 2], [true; 2]);
            m.pos = Coord::new(4 + 2 * i16::from(k), if team == 0 { 16 } else { 5 });
            m.facing = if team == 0 { 0 } else { 3 };
            m.add_weapon(WeaponType::PPC, LOC_RA, false).unwrap();
            m.crits[LOC_RT][..2].fill(CritSlot::C3);
            m.crit_counts[LOC_RT] = 2;
            c3net6::install(&mut m, 1, None, c3net6::Computer { kind: c3net6::IMPROVED, loc: LOC_RT,
                slot: 0, off: false, rear: false }, false).unwrap();
            ms.push(m);
        }
    }
    let order = combat::compute_movement_order(&ms, 0, 1);
    let mut s = PublicState { board: b, mechs: ms, order, focus: [Some(5), Some(0)] };
    assert!(applies(&s));
    let (i, path) = choose(&s, 0).unwrap();
    assert!(s.own().contains(&i));
    s.set_actor(i);
    assert!(s.legal().contains(&path));
    s.board.switches = EquipmentSwitches::NONE;
    assert!(!applies(&s));
    s.board.switches = EquipmentSwitches::of(C3 | TAG_STEP);
    for m in &mut s.mechs[4..] { m.x6_mut().c3_net = 0; }
    assert!(!applies(&s));
}

#[test]
fn company_scores_a_bridge_at_deck_level() {
    use bot_sim::{bld6, hex::{Board, Coord}, mech::*, x6::{Bld, Span}};
    let mut board = Board::new_flat(10, 16);
    let at = Coord::new(4, 8);
    *board.bld_mut(at) = Bld { class: bld6::HEAVY, kind: bld6::BRIDGE, deck: 1, exits: 9, ..Default::default() };
    board.spans_mut().push(Span { original: vec![at], destroyed: vec![] });
    board.get_mut(at).water = 2;
    let mut actor = Mech::new_empty(0, 0, 0, "test", 50, 1000, false, EngineType::Standard,
        false, 3, 0, 12, [20; 11], [true; 2], [true; 2]);
    let mut target = actor;
    (target.id, target.team, target.facing, target.pos) = (1, 1, 3, at.neighbor(0));
    target.moved_this_turn = true;
    actor.pos = at.neighbor(3);
    actor.add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap();
    actor.add_weapon(WeaponType::MediumLaser, LOC_LA, false).unwrap();
    let mut view = PublicState { board, mechs: vec![actor, target], order: vec![0], focus: [Some(1), None] };
    let (_, mv) = select(&mut view).unwrap();
    assert_eq!((mv.dest, mv.x6().stand), (at, bld6::DECK));
}
