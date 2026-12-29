// The price of a move's rolls against moves carried out with real dice. TREE_CLUB_MTF names a 'Mech with jump jets (Quickdraw QKD-4G).
use super::*;
use crate::hex::Coord;
use crate::movement::{enumerate_moves, MoveScratch};

const START: Coord = Coord { x: 5, y: 8 };

fn field() -> (Board, Vec<Mech>) {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    crate::game_rules::set_all_off(false);
    crate::game_rules::set_options(None);
    let text = std::fs::read_to_string(std::env::var("TREE_CLUB_MTF").expect("TREE_CLUB_MTF")).unwrap();
    let mut ms: Vec<Mech> = (0..2u8).map(|i| crate::mtf::parse_mtf_str(&text, i + 10, i).unwrap()).collect();
    for m in &mut ms { (m.piloting, m.facing) = (5, 0); }
    (ms[0].pos, ms[1].pos) = (START, Coord::new(0, 0));
    (Board::new_flat(12, 12), ms)
}

/// The moves of the first 'Mech that have a roll: chance of a fall and mean damage of it, as priced and as played.
fn compare(what: &str, b: &Board, ms: &[Mech], keep: impl Fn(&MoveCandidate) -> bool, least_rolls: usize) {
    let (mut menu, mut r) = (vec![], vec![]);
    enumerate_moves(b, ms, 0, &mut MoveScratch::new(b.hexes.len()), &mut menu);
    let (mut seen, mut most) = (0, 0);
    for mv in menu.iter().filter(|c| keep(c)) {
        rolls(b, ms, 0, mv, &mut r);
        if r.is_empty() || seen == 6 { continue; }
        seen += 1;
        most = most.max(r.len());
        let (mut there, mut falls, mut harm, mut hurt) = (1.0, 0.0, 0.0, 0.0);
        for x in &r { hurt += there * x.fails * (1.0 - prob_2d6(i32::from(ms[0].piloting) + i32::from(x.levels))); falls += there * x.fails; harm += there * x.fails * x.damage; there *= 1.0 - x.fails; }
        const N: u64 = 6000;
        let (mut down, mut lost, mut hits) = (0u64, 0i64, 0u64);
        let points = |m: &Mech| i64::from(m.total_armor()) + m.internal.iter().map(|&x| i64::from(x)).sum::<i64>();
        for s in 0..N {
            let mut all = ms.to_vec();
            crate::combat::apply_move(&mut b.clone(), &mut all, 0, *mv, &mut Rng::new(s));
            down += u64::from(all[0].prone && !mv.end_prone);
            hits += u64::from(all[0].pilot_hits > 0);
            lost += points(&ms[0]) - points(&all[0]);
        }
        let (p, d) = (down as f32 / N as f32, lost as f32 / N as f32);
        assert!((p - falls).abs() < 0.025, "{what} {mv:?}: falls {falls} priced, {p} played, {r:?}");
        assert!((d - harm).abs() < 0.25, "{what} {mv:?}: damage {harm} priced, {d} played, {r:?}");
        // 1 in 36 of the damage groups strikes the head as well, which is not priced.
        let h = hits as f32 / N as f32;
        assert!(h > hurt - 0.02 && h < hurt + falls * 0.12 + 0.02, "{what} {mv:?}: MechWarrior hit {hurt} priced, {h} played, {r:?}");
        assert_eq!(ms[0].pos, START);
    }
    assert!(seen > 0 && most >= least_rolls, "{what}: {seen} moves, {most} rolls");
}

#[test]
fn the_price_is_what_the_dice_do() {
    let (flat, ms) = field();
    let hurt = |f: &dyn Fn(&mut Mech)| { let mut v = ms.clone(); f(&mut v[0]); v };
    let ground = |f: &dyn Fn(&mut crate::hex::Hex)| { let mut b = flat.clone(); for c in [(5, 7), (5, 6), (5, 5)] { f(b.get_mut(Coord::new(c.0, c.1))); } b };
    let ahead = |c: &MoveCandidate| c.dest.x == 5 && c.dest.y < 8 && c.run_path.attack().is_none();
    compare("rubble", &ground(&|h| (h.rubble, h.rough) = (true, true)), &ms, |c| ahead(c) && c.mode != MoveMode::Jump, 2);
    compare("a jump into rubble", &ground(&|h| (h.rubble, h.rough) = (true, true)), &ms, |c| ahead(c) && c.mode == MoveMode::Jump, 1);
    compare("a run through water", &ground(&|h| h.water = 1), &ms, |c| ahead(c) && c.mode == MoveMode::Run, 2);
    compare("a jump into deep water", &ground(&|h| h.water = 2), &ms, |c| ahead(c) && c.mode == MoveMode::Jump, 1);
    compare("a run on ice with a damaged gyro", &ground(&|h| h.ice = Some(1)), &hurt(&|m| m.gyro_hits = 1), |c| ahead(c) && c.mode == MoveMode::Run, 1);
    compare("a jump with a damaged hip", &flat, &hurt(&|m| m.leg_hip_hit[0] = true), |c| ahead(c) && c.mode == MoveMode::Jump, 1);
    compare("gravity", &flat, &{ let mut v = ms.clone(); v.iter_mut().for_each(|m| m.weather.gravity = 5); v }, |c| ahead(c) && c.mode == MoveMode::Jump, 1);
    compare("standing up", &flat, &hurt(&|m| m.prone = true), |c| c.attempt_stand && !c.end_prone, 1);
    compare("standing up and on through water", &ground(&|h| h.water = 1), &hurt(&|m| m.prone = true), |c| c.attempt_stand && ahead(c) && c.mode == MoveMode::Run, 2);
}

#[test]
fn a_worse_pilot_pays_more_and_nothing_is_charged_while_the_price_is_off() {
    let (mut b, mut ms) = field();
    let at = Coord::new(5, 7);
    (b.get_mut(at).rubble, b.get_mut(at).rough) = (true, true);
    let mut menu = vec![];
    enumerate_moves(&b, &ms, 0, &mut MoveScratch::new(b.hexes.len()), &mut menu);
    let mv = *menu.iter().find(|c| c.dest == at && c.mode == MoveMode::Walk && !c.end_prone).unwrap();
    assert_eq!(charge(&b, &ms, 0, &mv, 1.0, 2.5), None);
    let was = swap(1);
    let costs: Vec<f32> = (2..=8).map(|p| { ms[0].piloting = p; charge(&b, &ms, 0, &mv, 1.0, 2.5).unwrap() }).collect();
    swap(was);
    assert!(costs[0] == 0.0 && costs.windows(2).all(|w| w[0] < w[1]), "{costs:?}"); // 2+ never fails
    assert!((1.0..3.5).contains(&costs[3]), "{costs:?}"); // about the flat charge at 5+
    println!("a roll in the open, Piloting 2 to 8: {costs:?}");
}

#[test]
fn a_fall_from_a_height_and_a_sixth_hit_cost_more() {
    let (mut b, mut ms) = field();
    let at = Coord::new(5, 5);
    b.get_mut(at).water = 3;
    let mut menu = vec![];
    enumerate_moves(&b, &ms, 0, &mut MoveScratch::new(b.hexes.len()), &mut menu);
    let mv = *menu.iter().find(|c| c.dest == at && c.mode == MoveMode::Jump && c.run_path.attack().is_none()).unwrap();
    let mut r = vec![];
    rolls(&b, &ms, 0, &mv, &mut r);
    assert_eq!((r.len(), r[0].levels), (1, 3), "{r:?}"); // to the bottom
    use crate::boosters::{fall_loss_beside_damage, fall_loss_from};
    assert_eq!(fall_loss_from(&ms[0], 200.0, 0), fall_loss_beside_damage(&ms[0], 200.0));
    let gain = fall_loss_from(&ms[0], 200.0, 3) - fall_loss_from(&ms[0], 200.0, 0);
    let out = 1.0 - prob_2d6(3);
    assert!((gain - (prob_2d6(5) - prob_2d6(8)) * out * 100.0).abs() < 1e-3, "{gain}");
    ms[0].pilot_hits = 5;
    let dead = fall_loss_from(&ms[0], 200.0, 0) - fall_loss_from(&ms[0], 0.0, 0);
    assert!((dead - (1.0 - prob_2d6(5)) * 200.0).abs() < 1e-3, "{dead}"); // the whole unit
}

#[test]
fn a_move_that_ends_prone_pays_for_standing_up_only_at_level_two() {
    let (b, mut ms) = field();
    let mut menu = vec![];
    enumerate_moves(&b, &ms, 0, &mut MoveScratch::new(b.hexes.len()), &mut menu);
    let down = *menu.iter().find(|c| c.end_prone && c.mode == MoveMode::Walk && c.hexes_moved == 2).unwrap();
    let up = *menu.iter().find(|c| !c.end_prone && c.mode == MoveMode::Walk && c.hexes_moved == 2).unwrap();
    let mut at = |level: u8, mv: &MoveCandidate, piloting: u8| {
        ms[0].piloting = piloting;
        let was = swap(level);
        let c = charge(&b, &ms, 0, mv, 1.0, 2.5);
        swap(was);
        c.unwrap()
    };
    assert_eq!((at(1, &down, 5), at(1, &up, 5), at(2, &up, 5)), (0.0, 0.0, 0.0));
    let (four, seven) = (at(2, &down, 5), at(2, &down, 8)); // standing up is at -1
    ms[0].piloting = 5;
    let worth = crate::displace::remaining_points(&ms[0]);
    let want = (1.0 - prob_2d6(4)) * (f32::from(ms[0].fall_damage()) + crate::boosters::fall_loss_beside_damage(&ms[0], worth));
    assert!((four - want).abs() < 1e-4 && seven > 4.0 * four, "{four} {want} {seven}");
}
