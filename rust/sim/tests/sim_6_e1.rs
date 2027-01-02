//! MASC and the supercharger where main has no rule or no test of its own (Core pp.45, 90, 180, 204, 224): on the walk onto the map,
//! with triple-strength myomer, with hardened armour. The rest is in main's `new_design_checks::boosters`.
use bot_sim::boosters::{self, BOTH, MASC, SUPERCHARGER};
use bot_sim::equipment_switches::{EquipmentSwitches, BOOSTED_WALK_ON};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::{combat, map_entry, mtf};

fn design(walk: u8, jets: usize, masc: bool, sc: bool) -> String {
    let mut t = format!(
        "chassis:Test\nmodel:T-1\nConfig:Biped\ntechbase:Inner Sphere\nmass:50\nengine:{} Fusion Engine\nstructure:IS Standard\n\
         myomer:Standard\nheat sinks:10 Single\nwalk mp:{walk}\njump mp:{jets}\narmor:Standard(Inner Sphere)\nLA armor:15\nRA armor:15\n\
         LT armor:15\nRT armor:15\nCT armor:20\nHD armor:9\nLL armor:15\nRL armor:15\nRTL armor:5\nRTR armor:5\nRTC armor:5\nweapons:0\n",
        u32::from(walk) * 50
    );
    let arm = "Shoulder\nUpper Arm Actuator\nLower Arm Actuator\nHand Actuator\nMedium Laser\n";
    let leg = "Hip\nUpper Leg Actuator\nLower Leg Actuator\nFoot Actuator\n".to_string() + &"Jump Jet\n".repeat(jets / 2);
    let engine = "Fusion Engine\n".repeat(3);
    let ct = format!("{engine}{}{engine}{}", "Gyro\n".repeat(4), if sc { "Supercharger\n" } else { "" });
    let lt = if masc { "ISMASC\nISMASC\nISMASC\n" } else { "" };
    for (name, slots) in [("Left Arm", arm), ("Right Arm", arm), ("Left Torso", lt), ("Right Torso", ""), ("Center Torso", &ct),
        ("Head", "Life Support\nSensors\nCockpit\n-Empty-\nSensors\nLife Support\n"), ("Left Leg", &leg), ("Right Leg", &leg)]
    {
        t += &format!("\n{name}:\n{slots}");
    }
    t
}

fn unit(walk: u8, jets: usize, masc: bool, sc: bool, team: u8) -> Mech {
    mtf::parse_mtf_str(&design(walk, jets, masc, sc), team, team).unwrap_or_else(|e| panic!("{}", e.message))
}

struct Game {
    board: Board,
    mechs: Vec<Mech>,
}

impl Game {
    fn new(m: Mech) -> Self {
        let mut mechs = vec![m, unit(4, 0, false, false, 1)];
        (mechs[0].pos, mechs[0].facing) = (Coord::new(8, 20), 0);
        (mechs[1].pos, mechs[1].facing) = (Coord::new(8, 1), 3);
        Self { board: Board::new_flat(17, 24), mechs }
    }

    fn menu(&self) -> Vec<MoveCandidate> {
        let mut out = vec![];
        with_scratch(|s| enumerate_moves(&self.board, &self.mechs, 0, s, &mut out));
        out
    }

    fn play(&mut self, mv: MoveCandidate, rng: &mut Rng) -> u8 {
        let mut paid = 0;
        combat::apply_move_recorded(&mut self.board, &mut self.mechs, 0, mv, rng, &mut paid);
        paid
    }

    fn me(&self) -> &Mech {
        &self.mechs[0]
    }
}

/// A unit that waits south of the board, which offers boosters on entry.
fn waiting(m: Mech) -> Game {
    let mut g = Game::new(m);
    g.board.switches = EquipmentSwitches::of(BOOSTED_WALK_ON);
    (g.mechs[0].walk_on, g.mechs[0].pos) = (3, Coord::new(8, 23));
    g
}

/// Dice whose first totals satisfy the tests in order.
fn dice(want: &[&dyn Fn(u8) -> bool]) -> Rng {
    (1..200_000).map(Rng::new).find(|r| {
        let mut r = *r;
        want.iter().all(|w| w(r.roll_2d6()))
    }).expect("no such dice")
}

#[test]
fn running_mp() {
    let m = unit(5, 0, true, true, 0);
    assert_eq!([0, 1, 2].map(|n| boosters::run_mp(&m, n)), [8, 10, 13]);
    let mut hard = m;
    hard.x6_mut().armor_kind = ARMOR_KIND_HARDENED;
    assert_eq!([0, 1, 2].map(|n| boosters::run_mp(&hard, n)), [7, 9, 12], "hardened armour takes 1 Running MP");
    // Core p.90, E6-R6: Walking 1 + 2 at heat 9, less 1 for the heat.
    let mut one = m;
    combat::destroy_location(&mut one, LOC_LL);
    assert_eq!([0, 1, 2].map(|n| boosters::run_mp(&one, n)), [2, 2, 3]);
    (one.has_tsm, one.heat) = (true, 9);
    assert_eq!([0, 1, 2].map(|n| boosters::run_mp(&one, n)), [3, 4, 5]);
}

#[test]
fn walking_on_with_boosters() {
    let mut g = waiting(unit(4, 0, true, true, 0));
    let menu = g.menu();
    let most = |b: u8| menu.iter().filter(|c| c.boost == b).map(|c| c.mp_spent).max();
    assert_eq!([0, MASC, SUPERCHARGER, BOTH].map(most), [Some(6), Some(8), Some(8), Some(10)]);
    for (i, c) in menu.iter().enumerate() {
        assert!(!menu[..i].contains(c), "{c:?} twice");
        assert!(c.boost == 0 || c.mode == MoveMode::Run && c.mp_spent > 6, "a booster only where it gains");
    }
    let mv = *menu.iter().find(|c| c.boost == MASC && c.mp_spent == 8).unwrap();
    let mut rng = dice(&[&|r| r < 3, &|r| r <= 7]);
    assert_eq!(g.play(mv, &mut rng), 0);
    assert!(g.me().walk_on != 0 && g.me().run_only && !g.me().moved_this_turn, "it is not on the map yet (E1-R5)");
    let menu = g.menu();
    assert!(menu.iter().all(|c| c.mode == MoveMode::Run && c.boost == 0 && c.heat == 2 && c.mp_spent <= 6) && menu.len() > 6);
    assert!(menu.iter().any(|c| c.mp_spent <= 4), "a run of any length (Core p.44)");
    let entries: std::collections::HashSet<i16> = menu.iter().map(|c| map_entry::origin(&g.board, g.me(), c).unwrap().0.x).collect();
    assert_eq!(entries.len(), 17, "any hex of the edge");
    let next = *menu.iter().find(|c| c.mp_spent == 4).unwrap();
    g.play(next, &mut rng);
    assert_eq!((g.me().walk_on, g.me().pos, g.me().mid_move()), (0, next.dest, false));
    assert!(!g.me().boosters[0].owed, "the critical hit check is made at the end of the move");
}

#[test]
fn stale_walk_on_cannot_add_a_supercharger_after_masc_fails() {
    let mut g = waiting(unit(4, 0, true, true, 0));
    g.board = Board::new_flat(17, 17);
    g.board.switches = EquipmentSwitches::of(BOOSTED_WALK_ON);
    g.mechs[0].pos = Coord::new(8, 16);
    let first = *g.menu().iter().find(|c| c.boost == MASC && c.mp_spent == 8).unwrap();
    let mut rng = dice(&[&|r| r == 2, &|r| r == 2]);
    assert_eq!(g.play(first, &mut rng), 0);
    let mut retry = *g.menu().iter().find(|c| c.mp_spent == 2 && c.dest == Coord::new(1, 15)).unwrap();
    retry.boost = SUPERCHARGER;
    assert_eq!(g.play(retry, &mut rng), 2);
    assert!(!g.me().boosters[1].used);
    assert_eq!(g.me().pos, Coord::new(1, 15));
}

#[test]
fn a_success_walks_on_at_once() {
    let mut g = waiting(unit(4, 0, true, false, 0));
    let mv = *g.menu().iter().find(|c| c.boost == MASC && c.mp_spent == 8).unwrap();
    assert_eq!(g.play(mv, &mut dice(&[&|r| r >= 3])), 8);
    assert_eq!((g.me().walk_on, g.me().pos, g.me().used_minimum_movement), (0, mv.dest, false));
}

#[test]
fn without_the_switch_the_entry_is_mains() {
    let mut g = waiting(unit(4, 0, true, true, 0));
    g.board.switches = EquipmentSwitches::NONE;
    let mut plain = waiting(unit(4, 0, false, false, 0));
    plain.board.switches = EquipmentSwitches::NONE;
    assert_eq!(g.menu(), plain.menu());
}

#[test]
fn a_fall_in_the_entry_hex_ends_the_new_choice() {
    let mut g = waiting(unit(2, 0, true, false, 0));
    for x in 0..17 {
        g.board.get_mut(Coord::new(x, 23)).water = 1;
    }
    let boosted = *g.menu().iter().find(|c| c.boost == MASC).unwrap();
    // MASC fails, then the roll in the water fails.
    let fallen = (1..20_000).find_map(|seed| {
        let mut rng = Rng::new(seed);
        let mut now = Game { board: g.board.clone(), mechs: g.mechs.clone() };
        now.play(boosted, &mut rng);
        if !now.me().run_only {
            return None;
        }
        let next = *now.menu().iter().max_by_key(|c| c.mp_spent).unwrap();
        now.play(next, &mut rng);
        (now.me().prone && now.me().alive && !now.me().pilot_unconscious).then_some(now)
    }).expect("no such dice");
    assert!(!fallen.me().run_only && fallen.me().walk_on == 0);
    match fallen.me().mwin {
        Some(w) => assert!(w.paid > 0 && fallen.me().boosters[0].owed, "what is left of the same move"),
        None => assert!(!fallen.me().boosters[0].owed, "the check falls when the move ends (p.204)"),
    }
}

/// Core pp.202, 204: a critical hit of MASC that falls on a reactive slot of the leg makes the second roll too: on 2 the armour
/// there goes off, else the hit goes to another slot of the leg. It never transfers.
#[test]
fn a_failed_masc_can_set_off_reactive_armour() {
    let mut whole = unit(4, 0, true, false, 0);
    whole.x6_mut().armor_kind = ARMOR_KIND_REACTIVE;
    for leg in [LOC_LL, LOC_RL] {
        assert_eq!(whole.crit_counts[leg], 4, "the actuators");
        whole.push_crit(leg, CritSlot::Reactive);
        whole.push_crit(leg, CritSlot::Reactive);
    }
    let mut bare = whole;
    for leg in [LOC_LL, LOC_RL] {
        bare.crit_hit[leg][..4].fill(true);
    }
    for (m, second, goes_off) in [(whole, 2, true), (bare, 2, true), (bare, 3, false)] {
        // MASC fails on 2 and its check gives one hit; the leg, a reactive slot, the second roll; no hit from the point of structure.
        let (mut rng, leg) = (1..2_000_000).map(Rng::new).find_map(|r| {
            let mut d = r;
            let hit = d.roll_2d6() == 2 && matches!(d.roll_2d6(), 8 | 9);
            let leg = if d.d6() <= 3 { LOC_RL } else { LOC_LL };
            (hit && d.gen_range(6) >= 4 && d.roll_2d6() == second && (!goes_off || d.roll_2d6() < 8)).then_some((r, leg))
        }).expect("no such dice");
        let mut g = Game::new(m);
        let boosted = *g.menu().iter().find(|c| c.boost == MASC && !c.end_prone).unwrap();
        g.play(boosted, &mut rng);
        assert!(g.me().run_only && g.me().boosters[0].owed);
        let stay = g.menu()[0];
        assert_eq!(stay.hexes_moved, 0);
        g.play(stay, &mut rng);
        let mut want = m;
        if goes_off {
            want.armor[leg] = 0;
            want.internal[leg] -= 1;
        }
        assert_eq!((g.me().armor, g.me().internal), (want.armor, want.internal), "second roll {second}");
        assert_eq!(g.me().crit_hit, want.crit_hit, "no slot is marked, and nothing goes inward");
    }
}
