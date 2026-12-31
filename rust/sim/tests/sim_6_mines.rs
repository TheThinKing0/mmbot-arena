//! Core pp.156, 181–182, 193–194 and E21. Seed selection pins the next dice,
//! including tests where a second controller must roll even after a success.
use bot_sim::{combat, displace, fire6, fire_smoke, mines6::*, movement, munition6, phase_history, unit_file};
use bot_sim::arrow6::FieldEvent;
use bot_sim::combat::WeaponDeclaration;
use bot_sim::equipment_switches::{EquipmentSwitches, MUNITIONS};
use bot_sim::fire_smoke::HexAttack;
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::{Mech, MoveMode, Munition, WeaponType::*, LOC_LL, LOC_RL, LOC_LT, LOC_RT};
use bot_sim::rng::Rng;

const AT: Coord = Coord::new(5, 5);
fn board() -> Board {
    let mut b = Board::new_flat(12, 16);
    b.switches = EquipmentSwitches::of(bot_sim::equipment_switches::MINES | MUNITIONS);
    b
}
fn dice(n: u8) -> Rng {
    Rng::new((0..10000).find(|&s| Rng::new(s).roll_2d6() == n).unwrap())
}
fn mek() -> Mech {
    let mut m = Mech::from_template(0, 0, 1);
    m.pos = AT.neighbor(3);
    m.facing = 0;
    m.armor[LOC_LL] = 60;
    m.armor[LOC_RL] = 60;
    m
}

#[test]
fn p156_distinct_fields_and_limits() {
    let mut b = board();
    b.get_mut(AT).water = 1;
    assert!(place(&b, AT, 0, 2).is_err());
    b.get_mut(AT).water = 0;
    for n in [0, 1, 3, 5, 7] { assert!(place(&b, AT, 0, n).is_err()); }
    for n in [2, 4] { place(&b, AT, 0, n).unwrap(); }
    assert!(place(&b, AT, 0, 2).is_err());
    place(&b, AT, 1, 6).unwrap();
    assert_eq!(b.mines.visible(0).len(), 2);
    assert_eq!(b.mines.visible(1).len(), 1);
    let masked = forecast(&b, 1);
    assert_eq!(masked.mines.visible(0).len(), 0);
    let branch = b.clone();
    enter(&branch, &mut mek(), AT, true, &mut dice(2));
    assert_eq!(branch.mines.visible(1).len(), 3);
    assert_eq!(b.mines.visible(1).len(), 1);
}

#[test]
fn p156_front_kicks_friendly_fire_and_depletion() {
    for (n, tn) in [(2, 9), (4, 8), (6, 7)] {
        let mut b = board();
        place(&b, AT, 0, n).unwrap();
        let mut m = mek();
        enter(&b, &mut m, AT, true, &mut dice(tn - 1));
        assert_eq!(b.mines.visible(1)[0].groups, n);
        assert_eq!(m.damage_taken_this_phase, 0);
        for left in (1..=n).rev() {
            let mut m = mek();
            let mut expected = m.armor;
            let mut rng = dice(tn);
            rng.roll_2d6();
            for _ in 0..left {
                let loc = bot_sim::quad6::kick_location(&m, bot_sim::los::Arc::Front, &mut rng);
                expected[loc] -= 5;
            }
            enter(&b, &mut m, AT, true, &mut dice(tn));
            assert_eq!(m.armor, expected);
            assert_eq!(b.mines.visible(1).first().map(|f| (f.tn, f.groups)), (left > 1).then_some((tn, left - 1)));
        }
    }
}

fn march(b: &Board, m: Mech) -> movement::MoveCandidate {
    let mut menu = Vec::new();
    movement::enumerate_moves(b, &[m], 0, &mut movement::MoveScratch::new(b.hexes.len()), &mut menu);
    menu.into_iter().find(|x| x.dest == AT.neighbor(0) && x.facing == 0 && x.mode == MoveMode::Walk
        && x.hexes_moved == 2 && x.mp_spent == 2).unwrap()
}

#[test]
fn p156_ground_landing_displacement_and_legal_path() {
    for mode in [MoveMode::Walk, MoveMode::Run, MoveMode::Jump] {
        let mut b = board();
        let mut ms = [mek()];
        place(&b, AT, 1, 2).unwrap();
        let mut mv = march(&b, ms[0]);
        mv.mode = mode;
        if mode == MoveMode::Jump { mv.run_path = Default::default(); }
        assert_eq!(path_price(&b, &ms[0], &mv), 0);
        place(&b, mv.dest, 0, 2).unwrap();
        assert!(path_price(&b, &ms[0], &mv) > 0);
        combat::apply_move(&mut b, &mut ms, 0, mv, &mut dice(12));
        assert_eq!(ms[0].pos, mv.dest);
        assert_eq!(b.mines.visible(0).len(), if mode == MoveMode::Jump { 1 } else { 2 });
        assert!(ms[0].armor[LOC_LL] + ms[0].armor[LOC_RL] <= 110);
    }
    let mut b = board();
    place(&b, AT, 1, 2).unwrap();
    let mut ms = [mek()];
    displace::displace(&mut b, &mut ms, 0, 0, None, false, true, &mut dice(9));
    assert_eq!((ms[0].pos, b.mines.visible(0)[0].groups), (AT, 1));
}

#[test]
fn p156_a_lost_leg_stops_the_run_at_the_first_step() {
    let mut b = board();
    let mut m = mek();
    let mut mv = march(&b, m);
    mv.mode = MoveMode::Run;
    for l in [LOC_LL, LOC_RL] { m.armor[l] = 0; m.internal[l] = 1; }
    place(&b, AT, 1, 2).unwrap();
    let mut ms = [m];
    let mut paid = 0;
    combat::apply_move_recorded(&mut b, &mut ms, 0, mv, &mut dice(12), &mut paid);
    assert_eq!((ms[0].pos, paid), (AT, 1));
    assert!(!ms[0].alive || ms[0].prone);
}

#[test]
fn e21_probe_visibility_and_wire() {
    let mut b = board();
    place(&b, AT, 1, 4).unwrap();
    let mut m = mek();
    m.has_bap = true;
    m.probe_range = 1;
    m.probe_jammed = true;
    reveal(&b, &m);
    assert_eq!(price(&b, &m, AT), 0);
    m.probe_jammed = false;
    reveal(&b, &m);
    assert!(price(&b, &m, AT) > 0);
    assert!(b.mines.visible(2).is_empty());
    let row = b.mines.visible(0)[0].row();
    let copy = board();
    read_row(&copy, &row.split('\t').collect::<Vec<_>>()).unwrap();
    assert_eq!(copy.mines.visible(0)[0].row(), row);
    assert!(read_row(&copy, &["MINE", "-1", "4", "1", "8", "4"]).is_err());
    assert!(read_row(&copy, &["MINE", "5", "5", "1", "7", "3"]).is_err());
}

#[test]
fn p193_departure_does_not_attack_and_mixed_bins_are_safe() {
    let mut b = board();
    let m = mek();
    place(&b, m.pos, 1, 2).unwrap();
    let mut ms = [m];
    let mv = march(&b, m);
    combat::apply_move(&mut b, &mut ms, 0, mv, &mut dice(12));
    assert_eq!(ms[0].armor, m.armor);
    assert!(b.mines.visible(0).is_empty());
    let (mut m, a) = shooter(true);
    m.add_ammo(LRM15, LOC_LT, 1);
    let mut d = WeaponDeclaration::hold(0);
    d.target_idx = 1;
    d.weapon_mask = 1 << a.w_idx;
    let mut target = mek();
    target.team = 1;
    target.pos = AT;
    fire6::settle(&b, &[m, target], &mut d);
    assert_ne!(d.weapon_mask, 0);
    assert_eq!(fire6::drawn(&m, a.w_idx, d.bin[a.w_idx]), Munition::Standard);
}

#[test]
fn p193_upgrades_preserve_the_other_side_and_the_cap() {
    let mut b = board();
    place(&b, AT, 1, 4).unwrap();
    lay(&b, AT, 0, 2);
    lay(&b, AT, 0, 2);
    assert_eq!(b.mines.visible(0)[0].row(), format!("MINE\t1\t{}\t5\t5\t0\t0\t8\t4\t1",1u64 << 63));
    lay(&b, AT, 0, 4);
    lay(&b, AT, 0, 2);
    assert_eq!(b.mines.visible(0)[0].groups, 6);
    assert_eq!(b.mines.visible(1)[0].groups, 4);
    let mut b = board();
    read_row(&b, &["MINE", "1", "1", "5", "5", "0", "0", "9", "1", "0"]).unwrap();
    lay(&b, AT, 0, 2);
    assert_eq!(b.mines.visible(0)[0].row(), "MINE\t1\t1\t5\t5\t0\t0\t8\t3\t1");
}

fn shooter(thunder: bool) -> (Mech, HexAttack) {
    let mut m = mek();
    m.pos = Coord::new(5, 12);
    m.gunnery = 4;
    let w = m.num_weapons as usize;
    m.add_weapon(LRM15, LOC_RT, false).unwrap();
    let slot = m.crit_counts[LOC_LT];
    m.add_ammo(LRM15, LOC_LT, 1);
    if thunder {
        munition6::apply(EquipmentSwitches::of(MUNITIONS | bot_sim::equipment_switches::MINES), &mut m, false, &format!("LT.{slot}=thunder")).unwrap();
    }
    let a = HexAttack { attacker: 0, w_idx: w, hex: AT, secondary: false, twist: 0, x6: Default::default() };
    (m, a)
}

#[test]
fn p193_load_hex_only_and_bot_default() {
    for (w, n) in [(LRM5, None), (LRM10, Some(2)), (LRM15, Some(2)), (LRM20, Some(4)),
                   (ClanLRM15, Some(2)), (MML9, None), (ClanStreakLRM15, None)] {
        assert_eq!(launcher(w), n);
        assert_eq!(unit_file::legal(w, false, false, Munition::Thunder), n.is_some());
    }
    let mut b = board();
    let (m, a) = shooter(true);
    let mut target = mek();
    target.team = 1;
    target.pos = AT;
    let mut d = WeaponDeclaration::hold(0);
    assert!(phase_history::check_volley(&m, &d, &[a]).is_ok());
    d.target_idx = 1;
    d.weapon_mask = 1 << a.w_idx;
    assert!(phase_history::check_volley(&m, &d, &[]).is_err());
    assert!(combat::weapon_to_hit(&b, &m, &target, a.w_idx, 0, false).is_none());
    fire6::settle(&b, &[m, target], &mut d);
    assert_eq!(d.weapon_mask, 0);
    let mut ms = [m, target];
    fire_smoke::resolve(&b, &[m, target], &mut ms, &[a], &mut dice(2));
    assert_eq!(b.mines.visible(0)[0].at, AT); // short range, 4 minus 4
    assert_eq!(ms[0].ammo_for(LRM15), m.ammo_for(LRM15) - 1);
    assert_eq!(ms[0].weapon_heat_this_turn, LRM15.spec().heat);
    assert_eq!(ms[1].armor, target.armor);
}

#[test]
fn p182_half_margin_no_loss_arc_limit_and_off_map() {
    let (m, mut a) = shooter(true);
    let launch = bot_sim::area6::Launch::new(&m, a.w_idx, 0);
    assert_eq!(launch.scatter(AT, 3, 0, false), Coord::new(5, 3));
    assert_eq!(launch.scatter(AT, 1, 0, false), Coord::new(5, 4));
    assert_eq!(launch.scatter(AT, 20, 3, false), Coord::new(5, 11));
    let mut b = board();
    impact(&b, &m, &a, 7, &mut dice(4));
    let f = b.mines.visible(0).remove(0);
    assert_eq!((f.at.distance(AT), f.groups), (2, 2));
    a.hex = Coord::new(5, 0);
    let seed = (0..10000).find(|&s| { let mut r = Rng::new(s); r.roll_2d6(); r.d6() == 1 }).unwrap();
    let mut b = board();
    impact(&b, &m, &a, 13, &mut Rng::new(seed));
    assert!(!b.mines.active());
}

#[test]
fn p156_clear_rolls_by_controller_no_ring_no_cluster() {
    let mut b = board();
    let mut rng = dice(5);
    artillery(&b, &[FieldEvent::Heavy { team: 0, controller: 0, hex: AT.neighbor(0) }], &mut rng);
    place(&b, AT, 0, 2).unwrap();
    place(&b, AT, 0, 4).unwrap();
    place(&b, AT, 1, 6).unwrap();
    artillery(&b, &[FieldEvent::Clear(AT)], &mut rng);
    let mut expected = dice(5);
    expected.roll_2d6();
    expected.roll_2d6();
    assert_eq!(rng.roll_2d6(), expected.roll_2d6());
    assert_eq!(b.mines.visible(0)[0].at, AT.neighbor(0));
    assert_eq!(b.mines.visible(1).len(),1);
    assert!(!clear(&b, AT.neighbor(0), &mut dice(4)));
    for (w, ok) in [(LRM10, false), (LRM15, true), (MRM20, true), (AC20, false)] {
        assert_eq!(can_clear(w, Munition::Standard), ok);
    }
    let (m, mut a) = shooter(false);
    a.x6.clear_mines = true;
    assert!(phase_history::check_volley(&m, &WeaponDeclaration::hold(0), &[a]).is_ok());
    place(&b, AT, 0, 2).unwrap();
    impact(&b, &m, &a, 9, &mut dice(8));
    assert_eq!(b.mines.visible(0).len(), 2);
    let seed = (0..1000).find(|&s| { let mut r = Rng::new(s); r.roll_2d6(); r.roll_2d6() == 5 }).unwrap();
    let mut ms = [m];
    fire_smoke::resolve(&b, &[m], &mut ms, &[a], &mut Rng::new(seed));
    assert_eq!(b.mines.visible(0).len(), 1);
    assert_eq!(ms[0].ammo_for(LRM15), m.ammo_for(LRM15) - 1);
}

#[test]
fn empty_board_does_not_roll_or_allocate() {
    let mut b = board();
    let mut r = dice(8);
    enter(&b, &mut mek(), AT, true, &mut r);
    artillery(&b, &[FieldEvent::Clear(AT)], &mut r);
    assert_eq!(r.roll_2d6(), 8);
    assert!(!b.mines.active() && !b.clone().mines.active());
}

#[test]
fn depleted_heavy_cannot_be_rebuilt_by_repeated_thunder() {
    for n in 1..=6 {
        let mut b = board();
        read_row(&b, &["MINE","1","10","5","5","0","0","7",&n.to_string(),"0"]).unwrap();
        lay(&b, AT, 0, 2);
        assert_eq!(b.mines.visible(0)[0].groups, if n == 5 { 6 } else { n });
    }
}

#[test]
fn controller_capacity_and_observer_knowledge_are_independent() {
    let mut b = board();
    for (id, controller) in [("12","49"),("13","52")] {
        read_row(&b, &["MINE","1",id,"5","5",controller,"0","7","6","0"]).unwrap();
    }
    assert_eq!(b.mines.visible(0).len(), 2);
    assert!(forecast(&b, 1).mines.visible(0).is_empty());
    assert!(read_row(&b, &["MINE","1","12","6","5","81","1","9","1","0"]).is_err());
    let before = b.mines.snapshot();
    enter(&b, &mut mek(), AT, true, &mut dice(2));
    assert_ne!(before, b.mines.snapshot());
    assert_eq!(b.mines.visible(1).len(), 2);
}

#[test]
fn hostile_ecm_at_the_field_blocks_an_ordinary_probe() {
    let mut b = board();
    place(&b, AT, 1, 2).unwrap();
    let mut scout = mek();
    scout.pos = Coord::new(5, 9);
    scout.has_bap = true;
    scout.probe_range = 4;
    let mut jammer = mek();
    jammer.pos = Coord::new(5, 1);
    jammer.team = 1;
    jammer.has_ecm = true;
    reveal_in(&b, &[scout, jammer], &scout);
    assert!(b.mines.visible(0).is_empty());
    scout.probe_range = bot_sim::probe::BLOODHOUND;
    reveal_in(&b, &[scout, jammer], &scout);
    assert_eq!(b.mines.visible(0).len(), 1);
}

#[test]
fn thunder_is_weighed_against_holding_fire() {
    let mut b = board();
    let (m, _) = shooter(true);
    let mut enemy = mek();
    enemy.team = 1;
    enemy.pos = AT;
    enemy.facing = 3;
    let d = WeaponDeclaration::hold(0);
    let order = choose(&b, &[m, enemy], &d, false).expect("profitable mine shot");
    assert_eq!(kind(&m, &order), Munition::Thunder);
    assert_eq!(order.hex.distance(AT), 1);
    assert!(choose(&b, &[m], &d, false).is_none());
    let mut hot = m;
    hot.heat = 28;
    assert!(choose(&b, &[hot, enemy], &d, false).is_none());
}

#[test]
fn failed_streak_clearance_keeps_rounds_and_heat() {
    let mut b = board();
    let (mut m, mut a) = shooter(false);
    m.gunnery = 12;
    m.weapons[a.w_idx].wtype = ClanStreakLRM15;
    let bin = m.megamek_ammo_bin(LRM15).unwrap();
    m.ammo[bin].wtype = ClanStreakLRM15;
    a.x6.clear_mines = true;
    place(&b, AT, 0, 2).unwrap();
    let mut units = [m];
    fire_smoke::resolve(&b, &[m], &mut units, &[a], &mut dice(2));
    assert_eq!(units[0].ammo[bin].shots, m.ammo[bin].shots);
    assert_eq!(units[0].weapon_heat_this_turn, 0);
    assert_eq!(b.mines.visible(0).len(), 1);
    assert_eq!(fire_smoke::last_attacks(), vec![a]);
}

#[test]
fn indirect_thunder_requires_a_visible_friendly_spotter_and_never_borrows_range() {
    let mut b = board();
    let (mut m, mut a) = shooter(true);
    let mut eye = mek();
    eye.id = 42;
    eye.pos = AT.neighbor(2);
    b.get_mut(Coord::new(5, 9)).elevation = 8;
    assert!(fire_smoke::declared_to_hit(&b, &[m, eye], &m, &a).is_none());
    a.x6.spotter = 2;
    let tn = fire_smoke::declared_to_hit(&b, &[m, eye], &m, &a).unwrap();
    // Core p.70. The spotter pays +1 only if it also attacks.
    for firing in [false, true] {
        let mut d = WeaponDeclaration::hold(1);
        d.x6_mut().outside_attack = firing;
        let declared = fire_smoke::declare_hex(&mut b, &[m, eye], &[d], &[], &[], &mut a, &mut dice(7));
        assert_eq!(declared, Ok(tn + i32::from(firing)));
    }
    m.x6_mut().c3_net = 1;
    eye.x6_mut().c3_net = 1;
    assert_eq!(fire_smoke::declared_to_hit(&b, &[m, eye], &m, &a), Some(tn));
    eye.team = 1;
    assert!(fire_smoke::declared_to_hit(&b, &[m, eye], &m, &a).is_none());
}

#[test]
fn foot_hit_interrupts_a_full_walk_while_still_standing() {
    let mut m = mek();
    m.base_walk = 4;
    for l in [LOC_LL, LOC_RL] {
        m.armor[l] = 0;
        m.internal[l] = 30;
        m.crits[l].fill(bot_sim::mech::CritSlot::Foot);
        m.crit_counts[l] = 1;
    }
    let mut b = board();
    let mut menu = vec![];
    let mut scratch = movement::MoveScratch::new(b.hexes.len());
    movement::enumerate_moves(&b, &[m], 0, &mut scratch, &mut menu);
    let full = *menu.iter().find(|c| c.mode == MoveMode::Walk && c.mp_spent == 4 && c.hexes_moved == 4
        && c.dest == Coord::new(5, 2)).unwrap();
    place(&b, AT, 1, 2).unwrap();
    for seed in 0..200 {
        let mut trial = b.clone();
        let mut units = [m];
        let mut paid = 0;
        combat::apply_move_recorded(&mut trial, &mut units, 0, full, &mut Rng::new(seed), &mut paid);
        let hit = &units[0];
        if hit.leg_foot_hit.contains(&true) && !hit.prone && hit.alive {
            assert_eq!((hit.pos, paid), (AT, 1));
            assert!(hit.mid_move());
            movement::enumerate_moves(&trial, &units, 0, &mut scratch, &mut menu);
            assert!(menu.iter().any(|c| c.dest != AT));
            assert!(menu.iter().all(|c| c.mp_spent <= hit.effective_walk_mp() && !c.attempt_stand));
            return;
        }
    }
    panic!("no foot critical in deterministic seed range");
}

#[test]
fn thunder_observation_is_public_and_does_not_reveal_a_neighbouring_selection() {
    let (m, a) = shooter(true);
    let mut watch = mek();
    watch.id = 40;
    watch.team = 1;
    watch.pos = Coord::new(5, 2);
    let mut b = board();
    place(&b, AT.neighbor(1), 0, 2).unwrap();
    assert!(b.mines.visible(1).is_empty());
    fire_smoke::resolve(&b, &[m, watch], &mut [m, watch], &[a], &mut dice(12));
    let observed = b.mines.visible(1);
    assert_eq!(observed.len(), 1);
    assert_eq!(observed[0].at, AT);
    assert!(observed[0].row().ends_with("\t1"), "Core announces delivery");

    let mut blocked = board();
    blocked.get_mut(Coord::new(5, 3)).elevation = 9;
    fire_smoke::resolve(&blocked, &[m, watch], &mut [m, watch], &[a], &mut dice(12));
    assert_eq!(blocked.mines.visible(0).len(), 1);
    assert_eq!(blocked.mines.visible(1).len(), 1);
}

#[test]
fn reinforcement_prices_each_own_field_and_caps_the_hex() {
    let b = board();
    read_row(&b, &["MINE","1","91","5","5","0","0","9","1","0"]).unwrap();
    read_row(&b, &["MINE","1","92","5","5","0","0","9","2","0"]).unwrap();
    place(&b, AT, 1, 6).unwrap();
    lay(&b, AT, 0, 2);
    let own = b.mines.visible(0);
    assert_eq!(own.iter().map(|f| (f.id,f.tn,f.groups)).collect::<Vec<_>>(), [(91,9,1),(92,8,4)]);
    lay(&b, AT, 0, 6);
    assert_eq!(b.mines.visible(0).iter().map(|f| f.groups).sum::<u8>(), 6);
    assert_eq!(b.mines.visible(1).iter().find(|f| f.controller == 1).unwrap().groups, 6);
}

#[test]
fn thunder_iv_pays_once_and_lays_without_a_blast_or_departure_hit() {
    use bot_sim::arrow6::{Order, State, FieldEvent};
    let mut b = board();
    let mut a = mek();
    a.pos = Coord::new(5,13);
    a.facing = 0;
    a.gunnery = 0;
    let mount = a.num_weapons as usize;
    let bin = a.num_ammo as usize;
    a.add_weapon(ArrowIV, LOC_RT, false).unwrap();
    let slot = a.crit_counts[LOC_LT];
    a.add_ammo(ArrowIV, LOC_LT, 1);
    let load = format!("LT.{slot}=thunder-iv");
    assert!(munition6::apply(EquipmentSwitches::of(MUNITIONS),&mut a,false,&load).is_err());
    munition6::apply(b.switches,&mut a,false,&load).unwrap();
    assert_eq!(a.ammo[bin].munition,Munition::ThunderIv);
    a.ammo[bin].shots = 2;
    let mut target = mek();
    target.team = 1;
    target.id = 42;
    target.pos = AT;
    let order = Order { shooter:0, mount, bin, aim:AT, posture:0, spotter:None, second:false };
    a.x6_mut().mine_player = 18;
    let replay = b.clone();
    let mut ms = [a,target];
    let mut host = State::default();
    let mut off = b.clone();
    off.switches = EquipmentSwitches::NONE;
    assert!(State::solutions(&off,&ms,&[],&[order],false).is_err());
    let events = host.ranged(&mut b,&mut ms,&[],&[order],&mut dice(12),&mut |_,_|None).unwrap();
    assert_eq!(events, [FieldEvent::Heavy { team:a.team, controller:controller(&a), hex:AT }]);
    assert_eq!((ms[0].ammo[bin].shots,ms[0].weapon_heat_this_turn), (1,10));
    assert_eq!(ms[1].armor,target.armor);
    artillery(&replay, &events, &mut dice(12));
    assert_eq!(b.mines.snapshot(), replay.mines.snapshot());
    let f = &b.mines.visible(1)[0];
    assert_eq!((f.controller, f.groups), (17, 6));
}

#[test]
fn special_lrm_payloads_keep_exact_strength_and_public_observation() {
    for (load,count,kind,damage) in [
        (Munition::ThunderAugmented,7,0,8),
        (Munition::ThunderActive,1,3,15),
        (Munition::ThunderInferno,1,5,15),
        (Munition::ThunderVibrabomb,1,2,15),
    ] {
        let b = board();
        let (mut m, a) = shooter(true);
        let bin = m.ammo.iter_mut().find(|b| b.munition == Munition::Thunder).unwrap();
        bin.munition = load;
        assert!(unit_file::legal(LRM15,false,false,load));
        assert!(!can_clear(LRM15,load));
        impact(&b,&m,&a,4,&mut dice(12));
        let fields = b.mines.visible(0);
        assert_eq!(fields.len(),count);
        assert_eq!(b.mines.visible(1).len(),count);
        let other = board();
        for field in &fields {
            let v = field.stock.unwrap();
            assert_eq!((v.kind,v.damage),(kind,damage));
            read_row(&other,&field.row().split('\t').collect::<Vec<_>>()).unwrap();
        }
        assert_eq!(b.mines.snapshot(),other.mines.snapshot());
        let mut victim = mek();
        victim.tonnage = 100;
        if kind == 3 {
            enter(&b,&mut victim,AT,true,&mut dice(12));
            assert_eq!(victim.damage_taken_this_phase,0);
            victim.move_mode = MoveMode::Jump;
            enter(&b,&mut victim,AT,true,&mut dice(12));
            assert_eq!(victim.damage_taken_this_phase,0, "final landing is on ground");
            continue;
        }
        enter(&b,&mut victim,AT,true,&mut dice(12));
        if kind == 5 { assert_eq!(victim.outside_heat,14); }
        else { assert_eq!(victim.damage_taken_this_phase as u8,damage); }
    }
}

#[test]
fn review_active_price() {
    let b = board();
    let m = mek();
    let mut mv = march(&b, m);
    read_row(
        &b,
        &["MINE", "2", "91", "5", "4", "17", "1", "3", "30", "0", "0"],
    )
    .unwrap();
    assert_eq!(mv.dest, b.mines.snapshot()[0].at);
    assert_eq!(path_price(&b, &m, &mv), 0);
    mv.mode = MoveMode::Jump;
    mv.run_path = Default::default();
    assert_eq!(path_price(&b, &m, &mv), 0);
    let mut jumper = m;
    jumper.move_mode = MoveMode::Jump;
    enter(&b, &mut jumper, mv.dest, true, &mut dice(12));
    assert_eq!(
        jumper.damage_taken_this_phase, 0,
        "server skips active on final landing"
    );
}
#[test]
fn review_mined_underpass() {
    use bot_sim::bld6::*;
    use bot_sim::x6::{Bld, Span};
    let mut b = board();
    *b.bld_mut(AT) = Bld {
        kind: BRIDGE,
        deck: 2,
        class: bot_sim::bld6::LIGHT,
        exits: 9,
        ..Default::default()
    };
    b.spans_mut().push(Span {
        original: vec![AT],
        destroyed: vec![],
    });
    let mut ms = [mek()];
    bot_sim::mines6::place(&b, AT, 0, 2).unwrap();
    let mut menu = vec![];
    movement::with_scratch(|s| movement::enumerate_moves(&b, &ms, 0, s, &mut menu));
    let mv = *menu
        .iter()
        .find(|v| {
            v.dest == AT && v.mode == MoveMode::Walk && v.x6().stand == UNDER && v.mp_spent == 1
        })
        .unwrap();
    assert!(path_price(&b, &ms[0], &mv) > 0);
    combat::apply_move(&mut b, &mut ms, 0, mv, &mut dice(12));
    assert_eq!((ms[0].pos, ms[0].x6().stand), (AT, UNDER));
    assert_eq!(b.mines.snapshot()[0].groups, 1, "walk under deck on a 12");
}

fn crossing(mode: MoveMode, stand: u8) {
    use bot_sim::bld6::{BRIDGE, DECK, STANDARD};
    use bot_sim::x6::{Bld, Span};
    let mut b = board();
    *b.bld_mut(AT) = Bld {
        kind: if stand == DECK { BRIDGE } else { STANDARD },
        deck: if stand == DECK { 2 } else { 0 },
        levels: if stand == DECK { 0 } else { 2 },
        class: bot_sim::bld6::LIGHT,
        exits: 9,
        ..Default::default()
    };
    if stand == DECK {
        b.spans_mut().push(Span {
            original: vec![AT],
            destroyed: vec![],
        });
    }
    let mut ms = [mek()];
    ms[0].active_jump_jets = 4;
    ms[0].tonnage = 35;
    place(&b, AT, 0, 2).unwrap();
    let mut menu = vec![];
    movement::with_scratch(|s| movement::enumerate_moves(&b, &ms, 0, s, &mut menu));
    let mv = *menu
        .iter()
        .find(|v| v.dest == AT && v.mode == mode && v.x6().stand == stand)
        .expect("entry candidate");
    let price = path_price(&b, &ms[0], &mv);
    combat::apply_move(&mut b, &mut ms, 0, mv, &mut dice(12));
    assert_eq!(ms[0].pos, AT);
    assert_eq!(
        (price > 0, b.mines.snapshot()[0].groups),
        if stand == DECK { (false, 2) } else { (true, 1) }
    );
}
#[test]
fn review_jump_deck() {
    crossing(MoveMode::Jump, bot_sim::bld6::DECK)
}
#[test]
fn review_walk_deck() {
    crossing(MoveMode::Walk, bot_sim::bld6::DECK)
}
#[test]
fn review_walk_inside() {
    crossing(MoveMode::Walk, bot_sim::bld6::INSIDE)
}
#[test]
fn review_player_order_and_price() {
    let b = board();
    let m = mek();
    place(&b, AT, 1, 2).unwrap();
    assert_eq!(price(&b, &m, AT), 0);
    assert_eq!(price(&b, &m, AT.neighbor(0)), 0);
    let clean = board();
    assert_eq!(forecast(&b, 0).mines.snapshot(), clean.mines.snapshot());
    enter(&b, &mut mek(), AT, true, &mut dice(2));
    assert!(price(&b, &m, AT) > 0);
    assert_eq!(price(&b, &m, AT.neighbor(0)), 0);
}

#[test]
fn review_deck_charge_price() {
    use bot_sim::{
        bld6, charge_dfa,
        x6::{Bld, Span},
    };
    let mut b = board();
    let mut ms = [mek(), mek()];
    ms[0].pos = AT.neighbor(3).neighbor(3);
    ms[1].id = 1;
    ms[1].team = 1;
    ms[1].pos = AT;
    ms[1].moved_this_turn = true;
    let original = vec![AT, AT.neighbor(3), ms[0].pos];
    for &at in &original {
        *b.bld_mut(at) = Bld {
            kind: bld6::BRIDGE,
            deck: 2,
            class: bld6::HEAVY,
            exits: 9,
            ..Default::default()
        };
    }
    b.spans_mut().push(Span {
        original,
        destroyed: vec![],
    });
    for m in &mut ms {
        bld6::stand_on(m, bld6::DECK);
    }
    let mut menu = vec![];
    movement::with_scratch(|s| movement::enumerate_moves(&b, &ms, 0, s, &mut menu));
    let mv = menu
        .iter()
        .find(|c| {
            c.run_path.attack() == Some((charge_dfa::CHARGE, 1)) && c.x6().stand == bld6::DECK
        })
        .unwrap();
    let hit = || charge_dfa::forecast(&b, &ms, 0, mv).unwrap().taken_hit;
    let normal = hit();
    place(&b, AT, 0, 6).unwrap();
    assert_eq!(hit(), normal, "the charger follows onto the deck");
}

#[test]
fn private_overlap_does_not_change_public_identity_price_or_dice() {
    let (m,a) = shooter(true);
    let empty = board();
    let hidden = board();
    place(&hidden, AT, 1, 4).unwrap();
    let mut r = dice(12);
    let mut expected = r;
    impact(&empty, &m, &a, 4, &mut expected);
    impact(&hidden, &m, &a, 4, &mut r);
    assert_eq!(empty.mines.visible(0), hidden.mines.visible(0));
    assert_eq!(price(&empty,&m,AT), price(&hidden,&m,AT));
    let mut one = dice(12);
    one.roll_2d6();
    let next = one.next_u64();
    assert_eq!((r.next_u64(), expected.next_u64()), (next, next));
    assert_eq!(hidden.mines.visible(1).len(),2);
}

#[test]
fn nearby_positions_compare_actual_entry_and_exit_paths() {
    // Start immediately south. Both destinations are adjacent to the field.
    // The two-step northern path crosses it, holding position does not.
    let m = mek();
    let b = board();
    let through = march(&b,m);
    assert_eq!(through.dest, AT.neighbor(0));
    let mut moves = vec![];
    movement::with_scratch(|scratch| movement::enumerate_moves(&b,&[m],0,scratch,&mut moves));
    let wait = *moves.iter().find(|c| c.mode == MoveMode::Stationary && c.dest == m.pos).unwrap();
    for groups in [2,4,6] {
        let b = board();
        place(&b,AT,1,groups).unwrap();
        assert_eq!((path_price(&b,&m,&through),path_price(&b,&m,&wait)),(0,0));
        enter(&b,&mut mek(),AT,true,&mut dice(2));
        let mut loss = [0u32;2];
        for (k,mv) in [through,wait].into_iter().enumerate() {
            for a in 1..=6 { for d in 1..=6 {
                let mut copy = b.clone();
                let mut us = [m];
                combat::apply_move(&mut copy,&mut us,0,mv,&mut dice(a+d));
                loss[k] += u32::from(m.total_armor()) - u32::from(us[0].total_armor());
            }}
        }
        println!("NEAR groups={groups} armour-loss/36={loss:?} price={:?}",[path_price(&b,&m,&through),path_price(&b,&m,&wait)]);
        assert!(loss[0] > 0 && loss[1] == 0);
        assert!(path_price(&b,&m,&through)>0);
        assert_eq!(path_price(&b,&m,&wait),0);
    }
}
