// Whole games between two bots in the simulator, without MegaMek. ../../src/main.rs includes this file inside its bridge
// to MegaMek, so that Queen and Council decide through the same functions as in a game there.
use super::*;
use crate::bot_turn;
use bot_sim::{alternating_turns, battle_value::Design, combat, equipment_rules, fire_smoke, mech::MeleeWeapon, phase_history, steps6};
use player::{FireTurn, MoveTurn, PhysicalTurn, Player};
use std::sync::{atomic::{AtomicUsize, Ordering}, Mutex};

pub mod player {
    include!("player.rs");
}
pub mod starter {
    include!("starter.rs");
}
mod start {
    include!("start.rs");
}
mod command {
    include!("command.rs");
}
pub use command::run;
use start::Start;

const STACK: usize = 8 * 1024 * 1024; // as in serve()

/// The bots of the release, by the numbers that `bot_turn` knows them by.
fn release_bot(name: &str) -> Option<u8> {
    match name {
        "queen" => Some(12),
        "council" => Some(17),
        _ => None,
    }
}

fn known(name: &str) -> bool { release_bot(name).is_some() || player::OWN.contains(&name) }

enum Bot { Release(u8), Own(Box<dyn Player>) }

fn bot(name: &str, seed: u64) -> R<Bot> {
    release_bot(name).map(Bot::Release).or_else(|| player::new_player(name, seed).map(Bot::Own))
        .ok_or_else(|| format!("no bot named {name}"))
}

#[derive(Clone)]
struct Setup { bots: [String; 2], seed: u64, rounds: u32, log: bool, loadouts: bool }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome { Side(usize), Draw, Unresolved }

struct Played { outcome: Outcome, rounds: u32, note: String, digest: u64, log: Vec<String>, seconds: f64 }

/// A turn that a bot could not play, or a state in which the game cannot go on.
type Turn<T> = Result<T, String>;

struct Game { setup: Setup, bots: [Bot; 2], start: PublicState, designs: std::sync::Arc<Vec<Option<Design>>>, plan: u64, dice: Rng, log: Vec<String>, digest: u64, round: u32,
              /// Rounds without a hit or a shot, for the rule of `contact` that ends standoffs; each side counts its own.
              arrows: bot_sim::arrow6::State,
              quiet: [crate::contact::Counter; 2] }

impl Game {
    /// A line of the log. The digest covers every line, kept or not.
    fn note(&mut self, line: String) {
        for b in line.bytes().chain([b'\n']) {
            self.digest = (self.digest ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        if self.setup.log { self.log.push(line); }
    }
    fn stop(&self, team: u8, phase: &str, why: impl std::fmt::Display) -> String {
        format!("{} (side {}) could not play its {phase} turn: {why}", self.setup.bots[team as usize], team + 1)
    }
}

fn rules_on() {
    bot_sim::move_rules::set_all_off(false);
    bot_sim::attack_rules::set_all_off(false);
    bot_sim::game_rules::set_all_off(false);
    bot_sim::game_rules::set_options(None);
}

/// One decision of a release bot in a fresh thread with fresh caches, as serve() answers one request.
fn ask<T: Send + 'static>(board: &Board, f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    let board = board.clone();
    std::thread::Builder::new().stack_size(STACK).spawn(move || {
        rules_on();
        bot_sim::los::set_model_board(Some(&board));
        f()
    }).map_err(|e| e.to_string())?.join().map_err(|_| "the bot program stopped")?
}

/// A movement decision, told how many rounds have been quiet, as serve() tells it.
fn ask_move<T: Send + 'static>(board: &Board, quiet: u32, f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    ask(board, move || { crate::contact::set_quiet(quiet); f() })
}

fn label(s: &PublicState, i: usize) -> String {
    let m = &s.mechs[i];
    let place = s.mechs[..=i].iter().filter(|x| x.team == m.team).count();
    format!("{}.{place} {}", m.team + 1, m.name())
}
fn hex_name(c: Coord) -> String { format!("{:02}{:02}", c.x + 1, c.y + 1) }

// MegaMek sends each unit's Battle Value in its present state. The simulator has MegaMek's own calculation; a design that it does not
// take keeps its starting value.
fn revalue(g: &Game, s: &mut PublicState) {
    for (m, design) in s.mechs.iter_mut().zip(g.designs.iter()) {
        if let Some(d) = design { m.bv = d.live_value(m).min(u16::MAX.into()) as u16; }
    }
}

fn alive(s: &PublicState, team: u8) -> bool { s.mechs.iter().any(|m| m.alive && m.team == team) }
fn over(s: &PublicState) -> bool { !alive(s, 0) || !alive(s, 1) }

/// The request's FOCUS row: the target asked for at the start of the round, or its successor once it is destroyed.
fn own_focus(s: &PublicState, held: &[Option<usize>; 2], team: u8) -> [Option<usize>; 2] {
    let mut f = [None; 2];
    f[team as usize] = bot_sim::queen_bot::focus_or_next(&s.board, &s.mechs, team, held[team as usize]);
    f
}

/// One of the steps between the phases, by the shared calculator for every bot, and a line for each unit that it changed. Where no
/// unit has anything to decide nothing is played, copied or noted.
fn step(g: &mut Game, s: &mut PublicState, play: impl FnOnce(&mut PublicState, &mut Rng)) {
    if steps6::idle(&s.board, &s.mechs) { return; }
    let state = |m: &Mech| { let x = m.x6(); (x.sys_on, x.weap_off, x.sinks_off, x.shield_raised, m.tagged) };
    let before: Vec<_> = s.mechs.iter().map(state).collect();
    play(s, &mut g.dice);
    for i in 0..s.mechs.len() {
        let now = state(&s.mechs[i]);
        if now == before[i] { continue; }
        let mut line = format!("  step   {}: systems {:x}, weapons off {:x}, sinks off {}, shield {}", label(s, i), now.0, now.1, now.2, now.3);
        if let Some(t) = now.4.filter(|&t| t < s.mechs.len()) { line += &format!(", TAG on {}", label(s, t)); }
        g.note(line);
    }
}

fn movement_phase(g: &mut Game, s: &mut PublicState, held: &[Option<usize>; 2], loser: u8) -> Turn<()> {
    let mut steps = 0;
    while !s.order.is_empty() && !over(s) {
        let team = s.team();
        steps += 1;
        if steps > 64 { return Err(g.stop(team, "movement", "a move that never ends")); }
        let (plan, round) = (g.plan, g.round);
        let quiet = g.quiet[team as usize].note(round as i32, &s.mechs, team);
        let answer = match &mut g.bots[team as usize] {
            Bot::Release(role) => {
                let role = *role;
                let mut view = s.clone();
                view.board.mines.restrict(team);
                view.board.incoming = g.arrows.view(team);
                revalue(g, &mut view);
                view.focus = own_focus(s, held, team);
                ask_move(&s.board, quiet, move || {
                    let (i, mv) = bot_turn::try_move(&view, loser, plan, role)?;
                    if routes(&view.board, &view.mechs, i, &mv).is_empty() { return Err(format!("no route for {mv:?}")); }
                    Ok((i, mv))
                })
            }
            Bot::Own(p) => {
                let units = phase_history::movement_view(&s.mechs)?;
                let ready = if s.mechs[s.actor()].mid_move() { vec![s.actor()] } else { s.eligible() };
                let preview = bot_sim::mines6::forecast(&s.board, team);
                let turn = MoveTurn { board: &preview, units: &units, side: team, round, ready: &ready, turns: &s.slots() };
                let (i, mv) = p.movement(&turn);
                if !ready.contains(&i) { Err("this unit has no movement turn now".into()) }
                else if !turn.moves(i).contains(&mv) { Err(format!("not a legal move: {mv:?}")) }
                else { Ok((i, mv)) }
            }
        };
        let (i, mv) = answer.map_err(|e| g.stop(team, "movement", e))?;
        if !s.mechs[s.actor()].mid_move() { s.set_actor(i); }
        if s.actor() != i { return Err(g.stop(team, "movement", "another unit has an open move")); }
        let attack = mv.run_path.attack().map_or(String::new(), |(dfa, t)|
            format!(", {} {}", if dfa == 1 { "death from above on" } else { "charging" }, s.mechs.get(t).map_or("?".into(), |_| label(s, t))));
        let how = match mv.mode {
            MoveMode::Stationary => "stands still", MoveMode::Walk => "walks", MoveMode::Run => "runs", MoveMode::Jump => "jumps",
        };
        g.note(format!("  move   {} {how} to {} facing {}, {} hexes, {} MP{}{attack}", label(s, i), hex_name(mv.dest),
            start::FACINGS[mv.facing as usize], mv.hexes_moved, mv.mp_spent, if mv.end_prone { ", prone" } else { "" }));
        if s.board.has_bld() && g.setup.log {
            // How often a way through two or more buildings towards an enemy is on the menu. For reading only: not in the digest.
            let near = |c: Coord| s.mechs.iter().filter(|e| e.alive && e.team != team && e.walk_on == 0).map(|e| e.pos.distance(c)).min().unwrap_or(0);
            let through = |c: &MoveCandidate| {
                let n = bot_sim::bldmove6::built_steps(&s.board, &s.mechs[i], c);
                if n >= 2 && near(c.dest) < near(s.mechs[i].pos) { n } else { 0 }
            };
            let menu = s.legal();
            let on = menu.iter().filter(|c| through(c) != 0).count();
            if on != 0 {
                g.log.push(format!("         through buildings: {on} of {} moves, chosen {}", menu.len(), through(&mv)));
            }
        }
        if mv.run_path.attack().is_some() {
            phase_history::apply_cd_move(&mut s.board, &mut s.mechs, &mut s.order, i, mv, &mut g.dice).map_err(|e| g.stop(team, "movement", e))?;
        } else {
            combat::apply_move(&mut s.board, &mut s.mechs, i, mv, &mut g.dice);
            if !s.mechs[i].mid_move() { s.order.remove(0); }
            drop_dead(s);
        }
        if s.board.has_bld() {
            let stand = s.mechs[i].x6().stand;
            if stand != 0 || mv.x6().stand != 0 || mv.jump_route() != 0 {
                g.note(format!("         surface v1 {} {} order {}", hex_name(s.mechs[i].pos), stand, mv.key()));
            }
        }
        if s.mechs[i].alive && s.mechs[i].prone && !mv.end_prone { g.note(format!("         {} falls", label(s, i))); }
        if overlap(s) { return Err("two units in one hex after a move".into()); }
    }
    s.order.clear();
    Ok(())
}

fn weapon_names(m: &Mech, mask: u32) -> String {
    let names: Vec<_> = (0..m.num_weapons as usize).filter(|w| mask >> w & 1 == 1).map(|w| m.weapons[w].wtype.spec().name).collect();
    names.join(", ")
}

fn fire_line(s: &PublicState, d: &combat::WeaponDeclaration, other_action: bool) -> String {
    let i = d.attacker_idx;
    let mut line = format!("  fire   {}", label(s, i));
    if d.weapon_mask != 0 {
        for (n, (t, mask, _)) in d.groups(&s.mechs).into_iter().enumerate() {
            if n > 0 { line.push(';'); }
            line += &format!(" at {}: {}", label(s, t), weapon_names(&s.mechs[i], mask));
        }
    } else if let Some((_, bot_sim::target6::Target::Unit(t))) =
        alternating_turns::spot_orders().into_iter().find(|&(actor, _)| actor == i) {
        line += &format!(" spots {}", label(s, t));
    } else if !other_action {
        line += " holds fire";
    }
    line
}

fn fire_phase(g: &mut Game, s: &mut PublicState, held: &[Option<usize>; 2], loser: u8) -> Turn<()> {
    alternating_turns::clear();
    // Resolve the simultaneous TAG step on the authority. The TAG calculator
    // considers only the designating side's own arrival solutions.
    s.board.incoming = g.arrows.view(0).into_iter().chain(g.arrows.view(1))
        .filter(|row| matches!(row, bot_sim::arrow6::Announcement::Own(_))).collect();
    step(g, s, |s, dice| steps6::before_fire(&mut s.board, &mut s.mechs, loser, &mut steps6::Shared, dice));
    s.board.incoming.clear();
    let mut launches = Vec::new();
    for team in alternating_turns::fire_turns(&s.mechs, loser, 1 - loser) {
        let prefix = phase_history::capture_prefix(&s.mechs, team).for_initiative(loser).with_flights(g.arrows.prefix(team,&s.board,&s.mechs,&launches)?);
        let mut auth = s.clone();
        auth.board.mines.restrict(team);
        // TAG has a step of its own (`steps6::before_fire`), and it does no damage: no bot fires it here.
        for m in &mut auth.mechs {
            m.weapons.iter_mut().filter(|w| w.wtype.is_tag()).for_each(|w| w.destroyed = true);
        }
        let (seed, round) = (g.plan, g.round);
        let first_launch = launches.len();
        let (answer, bins) = match &mut g.bots[team as usize] {
            Bot::Release(role) => {
                let role = *role;
                revalue(g, &mut auth);
                auth.focus = own_focus(s, held, team);
                (ask(&s.board, move || Ok(bot_turn::proposal(&auth, &prefix, team, role, seed)?)), bot_turn::bin_policy(role)?)
            }
            Bot::Own(p) => {
                let units = phase_history::fire_view(&auth.mechs)?;
                let ready = alternating_turns::fire_pool(&units, team, &alternating_turns::declared());
                let turn = FireTurn { board: &auth.board, units: &units, side: team, round, ready: &ready, declared: prefix.declared() };
                let shot = p.firing(&turn);
                for order in p.arrows(&turn, &shot, prefix.flights()) {
                    if order.shooter != shot.attacker_idx { return Err("Arrow IV from another activation".into()); }
                    launches.push(order);
                }
                (turn.check(&shot).map(|_| (vec![shot], shot)).map_err(String::from), equipment_rules::BinPolicy::Drain)
            }
        };
        let (plan, shot) = answer.map_err(|e| g.stop(team, "firing", e))?;
        let i = shot.attacker_idx;
        let shot = phase_history::settled(&s.board, &s.mechs, shot);
        phase_history::check_volley(&s.mechs[i], &shot, &[]).map_err(|e| g.stop(team, "firing", e))?;
        let before = s.mechs.clone();
        let d = phase_history::publish(&s.board, &mut s.mechs, shot, &plan, bins);
        let (hexes, club) = phase_history::extras(i);
        if matches!(g.bots[team as usize], Bot::Release(_)) && !club {
            launches.extend(bot_sim::artillery_plan::arrows(&s.board, &s.mechs, &d));
        }
        let mut line = fire_line(s, &d, !hexes.is_empty() || club || launches.len() != first_launch);
        for h in &hexes {
            let gun = before[i].weapons[h.w_idx].wtype;
            if h.x6().kind != bot_sim::bldfire6::AT_GROUND {
                let target = if h.x6().kind == bot_sim::bldfire6::AT_BRIDGE { "bridge" } else { "building" };
                line += &format!("; {} at {target} {}", gun.spec().name, hex_name(h.hex));
            } else {
                let action = if bot_sim::area6::cannon(gun) {"fires at"} else {"sets fire to"};
                line += &format!("; {action} {}", hex_name(h.hex));
            }
        }
        if club { line += " picks up a club"; }
        alternating_turns::declare_arrow_spots(&launches[first_launch..]);
        if launches.len() != first_launch {
            for order in &launches[first_launch..] {
                let kind = before[i].ammo.get(order.bin).ok_or("unknown Arrow IV bin")?.munition;
                line += &format!("; Arrow IV {kind:?}");
                if before[i].pos.distance(order.aim) < 18 { line += &format!(" at {}", hex_name(order.aim)); }
            }
        }
        g.note(line);
        // The refusals of finish_fire_line, which writes the reply to MegaMek.
        let finders = alternating_turns::club_finders();
        if named_spotter(&d).is_some_and(|k| finders.contains(&k)) {
            return Err(g.stop(team, "firing", "a unit cannot both spot and pick up a club"));
        }
        if finders.contains(&i) {
            if bot_sim::spotter_plan::bound(&s.board, &s.mechs, i, &alternating_turns::declared()) {
                return Err(g.stop(team, "firing", "a unit cannot both spot and pick up a club"));
            }
            if equipment_rules::findable_club(&s.board, &before[i]) == Some(MeleeWeapon::Club) {
                return Err(g.stop(team, "firing", "girders are not supported"));
            }
        }
    }
    let audit = (g.setup.log && bot_sim::area6::enabled()).then(bot_sim::artillery_log::Capture::begin);
    if launches.is_empty() && !g.arrows.pending() {
        phase_history::resolve(&mut s.board, &mut s.mechs, &alternating_turns::declared(), &mut g.dice);
    } else {
        let bots = &mut g.bots;
        // State::committed checks the load and the minefield switch together.
        let targets = s.mechs.clone();
        let _field_events = g.arrows.committed(&mut s.board, &mut s.mechs, &launches, &mut g.dice,
            &mut |f, eligible| match &mut bots[f.team as usize] {
                Bot::Own(p) => p.home(f, eligible),
                Bot::Release(_) => bot_sim::artillery_plan::home(&targets, eligible),
            })?;
    }
    if let Some(audit) = audit {
        for line in audit.finish() { g.note(line); }
    }
    // Or a structure may have come down.
    if !fire_smoke::end_ranged_phase(&mut s.board).is_empty() || s.board.has_bld() { bot_sim::los::set_model_board(Some(&s.board)); }
    combat::end_attack_phase(&mut s.mechs);
    alternating_turns::clear();
    Ok(())
}

fn physical_phase(g: &mut Game, s: &mut PublicState, loser: u8) -> Turn<()> {
    if over(s) { combat::settle_displacements(&mut s.board, &mut s.mechs, &mut g.dice); }
    step(g, s, |s, _| steps6::before_physical(&s.board, &mut s.mechs, loser, &mut steps6::Shared));
    let (mut orders, mut twists) = (vec![], vec![]);
    // Not alternating_turns::physical_turns, which counts a unit whose target is about to be charged differently.
    for team in phase_history::physical_turns(&s.board, &s.mechs, loser, 1 - loser) {
        let before = phase_history::project_physical_with_postures(&s.board, &s.mechs, team, loser, &orders, &twists)?;
        let round = g.round;
        let answer = match &mut g.bots[team as usize] {
            Bot::Release(role) => {
                let role = *role;
                let mut auth = s.clone();
                auth.board.mines.restrict(team);
                auth.focus = [None; 2];
                ask(&s.board, move || {
                    let (d, marked) = bot_turn::physical(&auth, &before, role)?;
                    check_selected_physical(&auth, &before, d, marked)?;
                    Ok((d, marked))
                })
            }
            Bot::Own(p) => {
                let units = phase_history::attack_view(&s.mechs)?;
                let ready = before.pool(&s.board, &units);
                let preview = bot_sim::mines6::forecast(&s.board, team);
                let turn = PhysicalTurn { board: &preview, units: &units, side: team, round, ready: &ready, before: &before, orders: &orders, twists: &twists };
                let d = p.physical(&turn);
                turn.check(&d).map(|_| (d, phase_history::selected_twist(&units, &d))).map_err(String::from)
            }
        };
        let (d, marked) = answer.map_err(|e| g.stop(team, "physical", e))?;
        let what = match d.kind {
            PhysicalKind::None => " holds".into(),
            kind if d.x6().toward != 0 => format!(" at the structure in {}: {kind:?}",
                d.x6().structure(s.mechs[d.attacker_idx].pos).map_or("?".into(), hex_name)),
            kind => format!(" at {}: {kind:?}", label(s, d.target_idx)),
        };
        g.note(format!("  strike {}{what}", label(s, d.attacker_idx)));
        if marked { twists.push(d.attacker_idx); }
        orders.push(d);
    }
    phase_history::resolve_physical_with_postures(&mut s.board, &mut s.mechs, loser, &orders, &twists, &mut g.dice)?;
    alternating_turns::clear();
    Ok(())
}

fn status(g: &mut Game, s: &PublicState) {
    for i in 0..s.mechs.len() {
        let m = &s.mechs[i];
        let line = if m.alive {
            let mut line = format!("  end    {} in {} facing {}, armor {}/{}, structure {}/{}, heat {}", label(s, i), hex_name(m.pos),
                start::FACINGS[m.facing as usize], m.total_armor(), m.total_max_armor(), m.total_internal(), m.total_max_internal(), m.heat);
            if m.pilot_hits > 0 { line += &format!(", pilot hits {}", m.pilot_hits); }
            for (on, word) in [(m.prone, ", prone"), (m.shutdown, ", shut down"), (m.pilot_unconscious, ", pilot unconscious")] {
                if on { line += word; }
            }
            line
        } else { format!("  end    {} is out of the game", label(s, i)) };
        g.note(line);
    }
}

/// True once a side has no Mek left, false at the round limit.
fn rounds(g: &mut Game, s: &mut PublicState) -> Turn<bool> {
    if s.board.has_bld() {
        bot_sim::bldfall6::begin_game(&mut s.board, &mut s.mechs, &mut g.dice);
        if over(s) { return Ok(true); }
    }
    combat::begin_round(&mut s.mechs);
    while g.round < g.setup.rounds {
        g.round += 1;
        if s.board.has_bld() { s.board.set_building_sight((g.setup.seed as i32) ^ g.round as i32, 0); }
        combat::refresh_pods(&s.board, &mut s.mechs);
        bot_sim::los::set_model_board(Some(&s.board));
        let held = [0, 1].map(|t| select_lance_focus_target_los(&s.board, &s.mechs, t));
        let (loser, winner) = s.board.initiative.roll(&mut g.dice);
        s.order = compute_movement_order(&s.mechs, loser, winner);
        g.note(format!("Round {}: side {} wins initiative", g.round, winner + 1));
        let first = g.round == 1;
        step(g, s, |s, _| steps6::before_movement(first, &s.board, &mut s.mechs, loser, &mut steps6::Shared));
        movement_phase(g, s, &held, loser)?;
        if !over(s) { fire_phase(g, s, &held, loser)?; }
        let done = over(s);
        // A survivor in mid-charge or mid-DFA still finishes it. As in MegaMek, a winner is looked for after the End Phase.
        if !done || s.mechs.iter().any(|m| m.alive && m.charge.is_some()) { physical_phase(g, s, loser)?; }
        steps6::end_round(&mut s.board, &mut s.mechs, loser, &mut steps6::Shared, &mut g.dice);
        fire_smoke::end_turn(&mut s.board);
        combat::begin_round(&mut s.mechs);
        status(g, s);
        if over(s) { return Ok(true); }
    }
    Ok(false)
}

/// Splits one seed into several (SplitMix64).
fn mix(seed: u64, salt: u64) -> u64 {
    let mut z = seed.wrapping_add(salt.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The same start, bots and seed give the same game, whatever else runs.
fn play(start: &Start, setup: &Setup) -> R<Played> {
    let t = Instant::now();
    let state = if setup.loadouts { start.drawn(setup.seed)? } else { start.state.clone() };
    let (setup, designs) = (setup.clone(), start.designs.clone());
    let done = std::thread::Builder::new().stack_size(4 * STACK).spawn(move || -> R<Played> {
        rules_on();
        let bots = [bot(&setup.bots[0], mix(setup.seed, 2))?, bot(&setup.bots[1], mix(setup.seed, 3))?];
        let mut g = Game { bots, start: state.clone(), designs, plan: mix(setup.seed, 1), dice: Rng::new(setup.seed), log: vec![], digest: 0xcbf2_9ce4_8422_2325, round: 0, arrows: Default::default(), quiet: Default::default(), setup };
        let mut s = state;
        let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rounds(&mut g, &mut s)));
        let (outcome, note) = match end {
            Ok(Ok(true)) => match (alive(&s, 0), alive(&s, 1)) {
                (true, _) => (Outcome::Side(0), String::new()),
                (_, true) => (Outcome::Side(1), String::new()),
                _ => (Outcome::Draw, "both sides destroyed in the same round".into()),
            },
            Ok(Ok(false)) => (Outcome::Unresolved, format!("undecided after {} rounds", g.round)),
            Ok(Err(why)) => (Outcome::Unresolved, why),
            Err(p) => {
                let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|x| x.to_string())).unwrap_or_default();
                (Outcome::Unresolved, format!("panic: {why}"))
            }
        };
        g.note(format!("{outcome:?} {note}"));
        g.log.pop();
        Ok(Played { outcome, rounds: g.round, note, digest: g.digest, log: g.log, seconds: 0.0 })
    }).map_err(|e| e.to_string())?.join().map_err(|_| "the game's thread stopped")??;
    Ok(Played { seconds: t.elapsed().as_secs_f64(), ..done })
}

/// The host plays the steps: a system that starts switched off comes on, and a game of release 0.1.3 has no line for them.
#[test]
fn a_game_has_the_steps_between_its_phases() {
    use bot_sim::mech::{EngineType, WeaponType, SYS_NULL};
    let unit = |id: u8, team: u8, y: i16, gun: WeaponType| {
        let mut m = Mech::new_empty(id, team, 0, "step", 55, 1000, false, EngineType::Standard, false, 5, 0, 20, [20; 11], [true; 2], [true; 2]);
        (m.pos, m.facing, m.gunnery, m.piloting) = (Coord::new(8, y), if team == 0 { 0 } else { 3 }, 4, 5);
        for loc in [bot_sim::mech::LOC_LT, bot_sim::mech::LOC_RT] { m.add_weapon(gun, loc, false).unwrap(); }
        m
    };
    let played = |fitted: u16| {
        let mut mechs = vec![unit(101, 0, 17, WeaponType::MediumLaser), unit(201, 1, 2, WeaponType::ERLargeLaser)];
        if fitted != 0 { mechs[0].x6_mut().sys_fitted = fitted; }
        let state = PublicState { board: Board::new_flat(17, 20), mechs, order: vec![], focus: [None; 2] };
        let start = Start { name: "steps".into(), state, designs: std::sync::Arc::new(vec![None, None]), texts: vec![Default::default(); 2] };
        let setup = Setup { bots: ["starter".into(), "starter".into()], seed: 5, rounds: 2, log: true, loadouts: false };
        play(&start, &setup).unwrap()
    };
    let (old, new) = (played(0), played(SYS_NULL));
    assert!(old.rounds >= 1 && !old.note.starts_with("panic") && !old.log.iter().any(|l| l.starts_with("  step")), "{:?}", old.log);
    let first = new.log.iter().position(|l| l.starts_with("  step") && l.contains("systems 2")).expect("the system comes on");
    assert!(first < new.log.iter().position(|l| l.starts_with("  move")).unwrap(), "before the first move");
}

/// The start of a game: each unit in its place, a civilian building gone (Core p.132, `rules.md:3400`), before any other die. On a
/// board without structures no die is thrown.
#[test]
fn a_game_begins_with_the_structures_weighed() {
    use bot_sim::{bld6::{CIVILIAN, GROUND, HARDENED, INSIDE}, mech::{EngineType, LOC_LT, WeaponType}, x6::Bld};
    let unit = |id: u8, team: u8, y: i16| {
        let mut m = Mech::new_empty(id, team, 0, "start", 55, 1000, false, EngineType::Standard, false, 5, 0, 20, [20; 11], [true; 2], [true; 2]);
        (m.pos, m.facing) = (Coord::new(8, y), 0);
        m.add_weapon(WeaponType::MediumLaser, LOC_LT, false).unwrap();
        m
    };
    let begun = |board: Board| {
        let mut s = PublicState { board, mechs: vec![unit(101, 0, 17), unit(201, 1, 2)], order: vec![], focus: [None; 2] };
        let setup = Setup { bots: ["starter".into(), "starter".into()], seed: 5, rounds: 0, log: false, loadouts: false };
        let bots = [bot("starter", 1).unwrap(), bot("starter", 2).unwrap()];
        let mut g = Game { bots, start: s.clone(), designs: std::sync::Arc::new(vec![None, None]), plan: 0, dice: Rng::new(5), log: vec![], digest: 0, round: 0, arrows: Default::default(), quiet: Default::default(), setup };
        assert!(!rounds(&mut g, &mut s).unwrap(), "no round is played");
        assert_eq!(format!("{:?}", g.dice), format!("{:?}", Rng::new(5)), "no die");
        s
    };
    let mut town = Board::new_flat(17, 20);
    *town.bld_mut(Coord::new(8, 17)) = Bld { class: CIVILIAN, levels: 2, ..Default::default() };
    *town.bld_mut(Coord::new(8, 2)) = Bld { class: HARDENED, levels: 2, ..Default::default() };
    let s = begun(town);
    assert_eq!((s.board.bld(Coord::new(8, 17)).class, s.mechs[0].x6().stand), (0, GROUND));
    assert_eq!((s.board.bld(Coord::new(8, 2)).class, s.mechs[1].x6().stand), (HARDENED, INSIDE), "as by careful entry: no check");
    assert!(begun(Board::new_flat(17, 20)).mechs.iter().all(Mech::x6_empty));
}

/// A board file with a building and a bridge is played under STRUCTURES, from the weighing at the start (a civilian building does not
/// bear a start inside, Core p.132) through the first round; without the switch it is refused, as in release 0.1.3.
#[test]
fn a_board_file_with_structures_is_played_under_its_switch() {
    use bot_sim::{bld6::{BRIDGE, CIVILIAN}, equipment_switches::{EquipmentSwitches, STRUCTURES}, mech::{EngineType, LOC_LT, WeaponType}};
    let text = "size 17 20\nhex 0918 0 \"building:2;bldg_elev:2;bldg_cf:15;bldg_core_class:1\" \"\"\n\
        hex 0510 -1 \"water:1;bridge:2:9;bridge_elev:1;bridge_cf:40\" \"\"\nend\n";
    let on = EquipmentSwitches::of(STRUCTURES);
    assert!(start::board_of(text, EquipmentSwitches::NONE).is_err_and(|e| e.contains("`building:2`")));
    assert!(start::board_of(&text.replace("bldg_elev:2", "bldg_elev:0"), on).is_err_and(|e| e.contains("building level")), "refused, no panic");
    let board = start::board_of(text, on).unwrap();
    let (house, bridge) = (Coord::new(8, 17), Coord::new(4, 9));
    assert_eq!((board.bld(house).class, board.bld(bridge).kind, board.spans().len()), (CIVILIAN, BRIDGE, 1));
    let unit = |id: u8, team: u8, y: i16| {
        let mut m = Mech::new_empty(id, team, 0, "town", 55, 1000, false, EngineType::Standard, false, 5, 0, 20, [20; 11], [true; 2], [true; 2]);
        (m.pos, m.facing, m.gunnery, m.piloting) = (Coord::new(8, y), if team == 0 { 0 } else { 3 }, 4, 5);
        m.add_weapon(WeaponType::MediumLaser, LOC_LT, false).unwrap();
        m
    };
    rules_on();
    let mut s = PublicState { board, mechs: vec![unit(101, 0, 17), unit(201, 1, 2)], order: vec![], focus: [None; 2] };
    let setup = Setup { bots: ["starter".into(), "starter".into()], seed: 5, rounds: 1, log: true, loadouts: false };
    let bots = [bot("starter", 1).unwrap(), bot("starter", 2).unwrap()];
    let mut g = Game { bots, start: s.clone(), designs: std::sync::Arc::new(vec![None, None]), plan: 0, dice: Rng::new(5), log: vec![], digest: 0, round: 0, arrows: Default::default(), quiet: Default::default(), setup };
    assert_eq!(rounds(&mut g, &mut s), Ok(false), "{:?}", g.log);
    assert_eq!((g.round, s.board.bld(house).class, s.board.bld(bridge).kind), (1, 0, BRIDGE), "weighed at the start");
    assert!(g.log.iter().filter(|l| l.starts_with("  move")).count() >= 2, "{:?}", g.log);
}

/// Every attack on a structure that the bots can choose passes here as in the live program (Core p.135).
#[test]
fn an_attack_on_a_structure_is_judged_as_in_the_live_program() {
    use bot_sim::{bld6::HARDENED, bldhit6, mech::EngineType, x6::Bld};
    rules_on();
    let unit = |id: u8, team: u8, y: i16| {
        let mut m = Mech::new_empty(id, team, 0, "raze", 55, 1000, false, EngineType::Standard, false, 5, 0, 20, [20; 11], [true; 2], [true; 2]);
        (m.pos, m.facing) = (Coord::new(8, y), 0);
        m
    };
    let mut b = Board::new_flat(17, 20);
    *b.bld_mut(Coord::new(8, 9)) = Bld { class: HARDENED, levels: 2, ..Default::default() };
    let units = vec![unit(101, 0, 10), unit(102, 1, 2)];
    let s = Snap { victory_rows: vec![], limit: None, quiet: 0, kind: "PHYS".into(), policy: "queen".into(), round: 1, actor: 0, b, units, ids: vec![7, 8], meta: vec![], six: vec![], contacts: vec![], targets: None };
    let all = bldhit6::options(&s.b, &s.units[0], 0);
    for kind in [PhysicalKind::Kick, PhysicalKind::PunchBoth] {
        assert!(all.iter().any(|d| d.kind == kind), "{kind:?}: {all:?}");
    }
    for d in all {
        let marked = phase_history::selected_twist(&s.units, &d);
        assert_eq!(check_strike(&s.b, &s.units, d, marked), Ok(()), "{d:?}");
        assert!(wire6_strike(&s, &s.units, d, marked).is_some_and(|line| line.is_ok_and(|l| l.starts_with("PHYS\t7\t8,9\t"))), "{d:?}");
    }
    // Where no structure stands both refuse.
    let mut kick = PhysicalDeclaration { attacker_idx: 0, target_idx: 0, kind: PhysicalKind::Kick, physical_twist: 0, table: combat::PhysTable::Full, x6: Default::default() };
    kick.x6_mut().toward = 4;
    assert!(check_strike(&s.b, &s.units, kick, false).is_err() && wire6_strike(&s, &s.units, kick, false).unwrap().is_err());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_movement_decision_is_told_how_many_rounds_were_quiet() {
        let board = Board::new_flat(16, 17);
        let mut mechs = vec![Mech::from_template(1, 0, 0), Mech::from_template(2, 1, 0)];
        (mechs[0].pos, mechs[1].pos) = (Coord::new(1, 1), Coord::new(14, 15));
        let mut s = PublicState { board, mechs, order: vec![], focus: [None; 2] };
        let setup = Setup { bots: ["starter".into(), "starter".into()], seed: 1, rounds: 20, log: false, loadouts: false };
        let bots = [bot("starter", 1).unwrap(), bot("starter", 2).unwrap()];
        let mut g = Game { bots, start: s.clone(), designs: Default::default(), plan: 1, dice: Rng::new(1), log: vec![], digest: 0, round: 0, arrows: Default::default(), quiet: Default::default(), setup };
        rules_on();
        let mut round = |g: &mut Game, s: &mut PublicState, n: u32| {
            g.round = n;
            combat::begin_round(&mut s.mechs);
            s.order = compute_movement_order(&s.mechs, 0, 1);
            movement_phase(g, s, &[Some(1), Some(0)], 0).unwrap();
            let now = [0, 1].map(|t| g.quiet[t as usize].note(n as i32, &s.mechs, t));
            now.map(|q| ask_move(&s.board, q, || Ok(crate::contact::quiet())).unwrap())
        };
        assert_eq!(round(&mut g, &mut s, 1), [0, 0]);
        for n in 2..8 { round(&mut g, &mut s, n); }
        assert_eq!(round(&mut g, &mut s, 8), [7, 7]);
        s.mechs[0].armor[1] -= 1; // a hit in round 8, seen in round 9
        assert_eq!(round(&mut g, &mut s, 9), [0, 0]);
        assert_eq!(round(&mut g, &mut s, 10), [1, 1]);
    }
}

#[test]
fn skipped_fire_lands_cancelled_dfa() {
    rules_on();
    let text = fs::read_to_string(env::var("TREE_CLUB_MTF").unwrap()).unwrap();
    let mut mechs: Vec<_> = (0..2).map(|i| parse_mtf_str(&text, i + 10, i).unwrap()).collect();
    mechs[0].pos = Coord::new(5, 8);
    mechs[1].pos = Coord::new(5, 6);
    mechs[1].moved_this_turn = true;
    mechs[1].prone = true;
    let mut s = PublicState { board: Board::new_flat(12, 12), mechs, order: vec![0], focus: [None; 2] };
    let setup = Setup { bots: ["queen".into(), "queen".into()], seed: 1, rounds: 1, log: false, loadouts: false };
    let mut g = Game { arrows: Default::default(), setup, bots: [Bot::Release(12), Bot::Release(12)], start: s.clone(), designs: Default::default(),
        plan: 1, dice: Rng::new(1), log: vec![], digest: 0, round: 1, quiet: Default::default() };
    let mv = s.legal().into_iter().find(|m| m.run_path.attack() == Some((bot_sim::charge_dfa::DFA, 1))).unwrap();
    combat::apply_move(&mut s.board, &mut s.mechs, 0, mv, &mut g.dice);
    assert!(bot_sim::charge_dfa::airborne(&s.mechs[0]));
    s.order.clear();
    s.mechs[1].alive = false;
    physical_phase(&mut g, &mut s, 0).unwrap();
    assert_eq!(s.mechs[0].pos, s.mechs[1].pos);
    assert!(!bot_sim::charge_dfa::airborne(&s.mechs[0]));
}

#[test]
fn fire_log_names_each_destination_and_the_idle_spotter() {
    use bot_sim::mech::{EngineType, WeaponType, LOC_RT};
    use combat::WeaponDeclaration as Shot;
    let mut s = PublicState { board: Board::new_flat(16, 16), mechs: (0..5).map(|i|
        Mech::new_empty(i, u8::from(i > 0), 0, "Unit", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [30; 11], [true; 2], [true; 2])
    ).collect(), order: vec![], focus: [None; 2] };
    for _ in 0..4 { s.mechs[0].add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap(); }
    let mut d = Shot { target_idx: 1, weapon_mask: 1, secondary_target_idx: Some(2), secondary_weapon_mask: 14, ..Shot::hold(0) };
    d.set_extra(3, 2, 3);
    d.set_extra(2, 3, 4);
    let line = fire_line(&s, &d, false);
    assert_eq!(line.matches(" at ").count(), 4);
    for t in 1..=4 { assert!(line.contains(&format!(" at {}: {}", label(&s,t), weapon_names(&s.mechs[0],1)))); }

    alternating_turns::clear();
    for x in 0..16 { s.board.get_mut(Coord::new(x,7)).elevation = 4; }
    s.mechs.truncate(3);
    s.mechs[0].pos = Coord::new(8,12);
    s.mechs[0].add_weapon(WeaponType::LRM10, LOC_RT, false).unwrap();
    s.mechs[0].add_ammo(WeaponType::LRM10, LOC_RT, 2);
    s.mechs[1].team = 0;
    s.mechs[1].pos = Coord::new(8,5);
    s.mechs[2].pos = Coord::new(8,2);
    assert!(fire_line(&s, &Shot::hold(1), false).ends_with(" holds fire"));
    let spot = phase_history::publish(&s.board, &mut s.mechs, Shot::hold(1), &[], equipment_rules::BinPolicy::Drain);
    assert!(fire_line(&s, &spot, false).ends_with(&format!(" spots {}", label(&s,2))));
    alternating_turns::clear();
}

#[test]
fn host_resolves_thunder_iv_with_mines_enabled() {
    use bot_sim::{arrow6, equipment_switches::{EquipmentSwitches, MINES, MUNITIONS}, mech::*};
    struct Orders;
    impl Player for Orders {
        fn movement(&mut self, _: &MoveTurn) -> (usize, MoveCandidate) { unreachable!() }
        fn physical(&mut self, _: &PhysicalTurn) -> PhysicalDeclaration { unreachable!() }
        fn firing(&mut self, t: &FireTurn) -> WeaponDeclaration { WeaponDeclaration::hold(t.ready[0]) }
        fn arrows(&mut self, t: &FireTurn, _: &WeaponDeclaration, _: &[arrow6::Announcement]) -> Vec<arrow6::Order> {
            if t.side == 1 { return vec![]; }
            vec![arrow6::Order { shooter: 0, mount: 0, bin: 0, aim: t.units[1].pos,
                posture: 0, spotter: None, second: false }]
        }
    }
    rules_on();
    let mut board = Board::new_flat(10, 18);
    board.switches = EquipmentSwitches::of(MINES | MUNITIONS);
    let mut a = Mech::new_empty(1, 0, 0, "test", 80, 1000, false, EngineType::Standard,
        false, 4, 0, 10, [20; 11], [true; 2], [true; 2]);
    a.pos = Coord::new(4, 14);
    a.gunnery = 0;
    a.add_weapon(WeaponType::ArrowIV, LOC_RT, false).unwrap();
    a.add_ammo(WeaponType::ArrowIV, LOC_LT, 1);
    a.ammo[0].munition = Munition::ThunderIv;
    let mut t = Mech::from_template(2, 1, 1);
    t.pos = Coord::new(4, 5);
    let mut s = PublicState { board, mechs: vec![a, t], order: vec![], focus: [None; 2] };
    let setup = Setup { bots: ["test".into(), "test".into()], seed: 1, rounds: 1, log: false, loadouts: false };
    let mut g = Game { setup, bots: [Bot::Own(Box::new(Orders)), Bot::Own(Box::new(Orders))], start: s.clone(),
        designs: Default::default(), plan: 1, dice: Rng::new(123), log: vec![], digest: 0,
        round: 1, arrows: Default::default(), quiet: Default::default() };
    fire_phase(&mut g, &mut s, &[None; 2], 0).unwrap();
    assert_eq!(s.board.mines.visible(0)[0].groups, 6);
}
