//! Core pp.70, 74, 181-182 (E22/E23), 197 (E31), 206, 248.
use bot_sim::area6::{self, Blast, Launch};
use bot_sim::combat::{self, WeaponDeclaration as Shot};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::{WeaponType::*, *};
use bot_sim::rng::Rng;

fn unit(i: u8, team: u8, y: i16) -> Mech {
    let mut m = Mech::new_empty(i, team, 0, "area", 100, 1000, false, EngineType::Standard,
        false, 4, 0, 24, [70; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(6, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 0;
    m.piloting = 0;
    m
}

fn gun(w: WeaponType) -> Mech {
    let mut a = unit(0, 0, 13);
    a.add_weapon(w, LOC_RT, false);
    a.add_ammo(w, LOC_LT, 1);
    a
}

fn lost(m: &Mech) -> u32 {
    m.armor.iter().map(|&p| 70 - u32::from(p)).sum()
}

fn shot() -> Shot { Shot { target_idx: 1, weapon_mask: 1, ..Shot::hold(0) } }

#[test]
fn cannon_rows_and_field_pieces() {
    use bot_sim::unit_file::{slot_class, Class, Item};
    for (w, name, expected) in [(ThumperCannon, "ISThumperCannon", (5, 3, 4, 9, 14, 7, 20)),
        (SniperCannon, "ISSniperCannon", (10, 2, 4, 8, 12, 10, 10)),
        (LongTomCannon, "ISLongTomCannon", (20, 4, 6, 13, 20, 15, 5))] {
        let s = w.spec();
        assert_eq!((s.heat, s.min_range, s.short_range, s.med_range, s.long_range, s.crit_slots, s.ammo_per_ton), expected);
        assert!(s.indirect && s.damage == s.heat && !w.uses_targeting_computer());
        for key in [name.to_string(), format!("{name}Ammo")] {
            assert_eq!(slot_class(&key), Class::New(Item::ArtilleryCannon, None));
        }
    }
    assert!(matches!(slot_class("ISLongTom"), Class::Refused(_)));
}

#[test]
fn same_hex_and_six_neighbours_one_round_one_heat_cost() {
    let board = Board::new_flat(16, 20);
    for w in [ThumperCannon, SniperCannon, LongTomCannon] {
        let mut ms = vec![gun(w), unit(1, 1, 9), unit(2, 0, 9)];
        for d in 0..6 {
            let mut m = unit(3+d, d%2, 9);
            m.pos = ms[1].pos.neighbor(d);
            ms.push(m);
        }
        combat::resolve_weapon_phase(&mut board.clone(), &mut ms, &[shot()], &mut Rng::new(123));
        assert_eq!(ms[0].ammo_for(w), w.spec().ammo_per_ton - 1);
        assert_eq!(ms[0].weapon_heat_this_turn, w.spec().heat);
        for m in &ms[1..=2] { assert_eq!(lost(m), u32::from(w.spec().damage)); }
        for m in &ms[3..] { assert_eq!(lost(m), if w == LongTomCannon {10} else {0}); }
        assert_eq!(ms[0].total_damage_dealt, u32::from(w.spec().damage) + if w == LongTomCannon {30} else {0});
    }
}

#[test]
fn bands_submersion_and_off_map_center() {
    let mut board = Board::new_flat(16, 20);
    let mut m = unit(1, 1, 9);
    let b = Blast::shell(m.pos.neighbor(0), LongTomCannon);
    for (level, standing, prone) in [(-3,0,0),(-2,10,0),(-1,10,10),(0,10,10),(1,10,10),(2,0,0)] {
        board.get_mut(m.pos).elevation = level;
        m.prone = false;
        assert_eq!(b.points(&board, &m), standing);
        m.prone = true;
        assert_eq!(b.points(&board, &m), prone);
    }
    board.get_mut(m.pos).elevation = 0;
    board.get_mut(m.pos).water = 1;
    assert_eq!(b.points(&board, &m), 0);
    m.prone = false;
    assert_eq!(b.points(&board, &m), 10);
    board.get_mut(m.pos).water = 2;
    assert_eq!(b.points(&board, &m), 0);
    m.pos = Coord::new(6, 0);
    assert_eq!(Blast::shell(m.pos.neighbor(0), LongTomCannon).points(&board, &m), 0);
}

#[test]
fn scatter_rounds_up_and_stops_at_arc_edge() {
    let a = gun(LongTomCannon);
    let launch = Launch::new(&a, 0, 0);
    let aim = a.pos.neighbor(0);
    for margin in 1..=8 {
        assert_eq!(aim.distance(launch.scatter(aim, margin, 0, false)), (margin+1)/2);
        assert_eq!(launch.scatter(aim, margin, 3, false), aim);
    }
    let back = Launch { rear: true, ..launch };
    assert!(back.covers(a.pos.neighbor(3)) && !back.covers(aim));
    for dir in 0..6 {
        let p = launch.scatter(aim, 9, dir, false);
        assert!(launch.covers(p));
        assert!(p.distance(aim) == 5 || !launch.covers(p.neighbor(dir)));
    }
}

#[test]
fn no_immobile_discount_or_aim_and_no_friendly_fire_in_plan() {
    let b = Board::new_flat(16, 20);
    let mut ms = [gun(LongTomCannon), unit(1,1,8), unit(2,0,7)];
    ms[0].gunnery = 4;
    ms[0].add_weapon(MediumLaser, LOC_CT, false);
    ms[1].shutdown = true;
    assert_eq!(combat::weapon_to_hit(&b,&ms[0],&ms[1],0,0,false).unwrap().0, 4);
    assert_eq!(combat::declared_aim(&b,&ms[0],&ms[1],0,LOC_CT as u8,1,4,false,false), combat::AimedShot::None);
    let plan = |ms: &[Mech]| bot_sim::bot::choose_weapon_declaration(&b, ms, 0);
    assert_eq!(plan(&ms).weapon_mask, 2);
    ms[2].pos = Coord::new(2, 2);
    assert_ne!(plan(&ms).weapon_mask & 1, 0);
    ms[2].pos = ms[1].pos;
    assert_eq!(plan(&ms).weapon_mask, 2);
}

#[test]
fn apollo_one_cluster_shared_and_ams_on_another_occupant() {
    let b = Board::new_flat(16, 20);
    let mut ms = [gun(MRM30), unit(1,1,9), unit(2,1,9), unit(3,0,9)];
    let mut d = shot();
    d.x6_mut().saturation = 1;
    assert!(bot_sim::phase_history::check_volley(&ms[0], &d, &[]).is_err());
    ms[0].weapons[0].has_apollo = true;
    assert!(bot_sim::phase_history::check_volley(&ms[0], &d, &[]).is_ok());
    assert_eq!(bot_sim::bot::choose_weapon_declaration(&b,&ms,0).x6().saturation, 0);
    ms[2].add_ams(LOC_CT, false);
    ms[2].add_ammo(ISAMSAmmo, LOC_LT, 1);
    ms[2].count_ams_ammo();
    for seed in 1..20 {
        let mut m = ms;
        combat::resolve_weapon_phase(&mut b.clone(), &mut m, &[d], &mut Rng::new(seed));
        assert_eq!(m[2].ams_shots_this_turn, 1);
        assert_eq!(lost(&m[1]), lost(&m[2]));
        assert_eq!(lost(&m[1]), lost(&m[3]));
        assert!(lost(&m[1]) <= 6);
    }
    let p = ms[1].pos;
    assert_eq!(area6::saturation(p,30,5).damage, 6);
    assert_eq!(area6::saturation(p,40,12).damage, 13);
    assert_eq!(area6::saturation(p,20,12).damage, 7);
    assert_eq!(area6::saturation(p,30,1).damage, 0);
}

use bot_sim::arrow6::{Announcement, FieldEvent, Order, State};

fn arrow(kind: Munition, range: i16) -> (Board, Vec<Mech>, Order) {
    let mut a = gun(ArrowIV);
    a.pos.y = 30;
    a.ammo[0].munition = kind;
    let t = unit(1, 1, 30 - range);
    let o = Order { shooter: 0, mount: 0, bin: 0, aim: t.pos, posture: 0, spotter: None, second: false };
    (Board::new_flat(18, 35), vec![a, t], o)
}

fn roll(hit: bool) -> Rng {
    (1..1000).map(Rng::new).find(|&mut_r| {
        let mut r = mut_r;
        (r.roll_2d6() >= 4) == hit
    }).unwrap()
}

#[test]
fn arrow_boundaries_secret_aim_and_costs_at_launch() {
    for distance in [6, 7, 17, 18, 23] {
        let (mut b, mut ms, o) = arrow(Munition::Standard, distance);
        assert_eq!(bot_sim::bot::choose_weapon_declaration(&b, &ms, 0).weapon_mask, 0);
        let mut state = State::default();
        let result = state.ranged(&mut b, &mut ms, &[], &[o], &mut roll(true), &mut |_, _| None);
        if distance == 6 {
            assert!(result.is_err());
            assert_eq!(ms[0].ammo[0].shots, 5);
            continue;
        }
        result.unwrap();
        assert_eq!((ms[0].ammo[0].shots, ms[0].weapon_heat_this_turn), (4, 10));
        if distance >= 18 {
            assert_eq!(lost(&ms[1]), 0);
            assert!(matches!(state.view(0)[0], Announcement::Own(f) if f.aim == o.aim && f.tn == 4));
            assert!(matches!(state.view(1)[0], Announcement::Incoming { shooter: 0, mount: 0, .. }));
            ms[0].alive = false;
            ms[0].pos = Coord::new(2,2);
            ms[0].gunnery = 9;
            state.ranged(&mut b, &mut ms, &[], &[], &mut roll(true), &mut |_, _| None).unwrap();
            assert_eq!((ms[0].ammo[0].shots, ms[0].weapon_heat_this_turn), (4, 0));
        }
        assert_eq!(lost(&ms[1]), 20);
        assert!(state.view(0).is_empty());
    }
}

#[test]
fn arrow_scatter_uses_range_at_launch() {
    let (_, ms, o) = arrow(Munition::Standard, 18);
    let l = Launch::new(&ms[0], 0, 0);
    assert_eq!(l.scatter(o.aim, 5, 0, true).distance(o.aim), 5);
    assert_eq!(l.scatter(o.aim, 5, 0, false).distance(o.aim), 3);
}

#[test]
fn homing_uses_arrival_tags_and_splashes_there_even_on_a_miss() {
    for (delta, hit) in [(8, true), (8, false), (9, true)] {
        let (mut b, mut ms, o) = arrow(Munition::Homing, 18);
        let mut state = State::default();
        state.ranged(&mut b, &mut ms, &[], &[o], &mut roll(true), &mut |_, _| None).unwrap();
        ms[1].pos.y += delta;
        ms.push(unit(2, 0, o.aim.y + delta));
        ms.push(unit(3, 1, o.aim.y));
        ms[0].tagged = Some(1);
        state.ranged(&mut b, &mut ms, &[], &[], &mut roll(hit), &mut |_, _| None).unwrap();
        assert_eq!(lost(&ms[1]), if delta == 9 { 0 } else if hit { 20 } else { 5 });
        assert_eq!(lost(&ms[2]), if delta == 9 { 0 } else { 5 });
        assert_eq!(lost(&ms[3]), 0);
        if delta == 8 && hit {
            assert_eq!(ms[1].armor.iter().filter(|&&a| a < 70).count(), 1);
        }
    }
}

#[test]
fn homing_chooses_only_tagged_enemies_and_nemesis_can_draw_it() {
    let (mut b, mut ms, o) = arrow(Munition::Homing, 7);
    ms.push(unit(2, 0, o.aim.y + 1));
    ms[2].x6_mut().pods[LOC_CT] = bot_sim::narc6::NEMESIS;
    ms[0].tagged = Some(1);
    let mut draw = (1..1000).map(Rng::new).find(|r| { let mut first = *r; first.d6() <= 3 }).unwrap();
    State::default().ranged(&mut b, &mut ms, &[], &[o], &mut draw, &mut |_, targets| {
        assert_eq!(targets, &[1]);
        None
    }).unwrap();
    assert_eq!((lost(&ms[1]), lost(&ms[2])), (0, 20));
}

#[test]
fn arrow_optional_payloads_are_not_admitted() {
    for kind in [Munition::SmokeIv, Munition::InfernoIv, Munition::ThunderIv] {
        assert!(!bot_sim::arrow6::load(kind));
    }
}

#[test]
fn real_mtf_mounts_stay_dormant_until_admitted() {
    use bot_sim::unit_file::{new_items, parse_admitting, Item};
    let Ok(root) = std::env::var("BOT_TEST_MEKS") else { return };
    for (name, kind, count, item) in [
        ("3145/NTNU RS/Shockwave SKW-8X.mtf", ThumperCannon, 1, Item::ArtilleryCannon),
        ("3145/NTNU RS/Koschei KSC-6L.mtf", SniperCannon, 1, Item::ArtilleryCannon),
        ("XTRs/Liao/Pillager PLG-4x Anvil.mtf", LongTomCannon, 2, Item::ArtilleryCannon),
        ("3055U/Naga Prime.mtf", ClanArrowIV, 2, Item::ArrowIV),
    ] {
        let text = std::fs::read_to_string(std::path::Path::new(&root).join(name)).unwrap();
        let mut items = new_items(&text);
        assert!(items.contains(&item), "{name}");
        let m = parse_admitting(&text, 0, 0, &items).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let guns = &m.weapons[..m.num_weapons as usize];
        assert_eq!(guns.iter().filter(|g| g.wtype == kind).count(), count, "{name}");
        assert!(m.ammo_for(kind) > 0);
        items.retain(|&i| i != item);
        assert!(parse_admitting(&text, 0, 0, &items).is_err());
    }
}

#[test]
fn empty_hex_shell_has_no_immobile_discount_and_splashes_friends() {
    use bot_sim::fire_smoke::{self, HexAttack};
    let board = Board::new_flat(16, 20);
    let mut a = gun(LongTomCannon);
    let hex = Coord::new(6, 8);
    a.gunnery = 4;
    assert_eq!(fire_smoke::hex_to_hit(&board, &a, 0, hex, 0, false), Some(4));
    a.gunnery = 0;
    let snapshot = [a, unit(1,0,7)];
    let mut ms = snapshot;
    let attack = HexAttack { attacker: 0, w_idx: 0, hex, secondary: false, twist: 0, x6: Default::default() };
    fire_smoke::resolve(&board, &snapshot, &mut ms, &[attack], &mut Rng::new(1));
    assert_eq!((lost(&ms[1]), ms[0].total_damage_dealt, ms[0].weapon_heat_this_turn), (10,0,20));
}

#[test]
fn cannon_miss_rolls_once_and_hits_the_new_hex() {
    let board = Board::new_flat(16, 20);
    let mut a = gun(SniperCannon);
    a.gunnery = 8;
    let t = unit(1,1,9);
    let seed = (1..10000).find(|&k| {
        let mut rng = Rng::new(k);
        rng.roll_2d6() == 5 && rng.d6() == 1
    }).unwrap();
    let mut ms = [a, t, unit(2,0,7)];
    combat::resolve_weapon_phase(&mut board.clone(), &mut ms, &[shot()], &mut Rng::new(seed));
    assert_eq!((lost(&ms[1]), lost(&ms[2]), ms[0].ammo[0].shots), (0,10,9));
}

#[test]
fn split_fire_filter_promotes_a_safe_secondary_only_for_bot_proposals() {
    let board = Board::new_flat(16,20);
    let mut a = gun(LongTomCannon);
    a.add_weapon(MediumLaser, LOC_CT, false);
    let ms = [a, unit(1,1,8), unit(2,0,7), unit(3,1,10)];
    let d = Shot { secondary_target_idx: Some(3), secondary_weapon_mask: 2, ..shot() };
    let kept = area6::bot_proposal(&board, &ms, d);
    assert_eq!((kept.target_idx, kept.weapon_mask, kept.secondary_target_idx), (3,2,None));
    assert_eq!(d.weapon_mask, 1);
}

#[test]
fn cannon_declared_hex_above_twelve_still_scatters_and_pays() {
    use bot_sim::fire_smoke::{self, HexAttack};
    let b = Board::new_flat(16,20);
    let mut a = gun(LongTomCannon);
    a.gunnery = 10;
    let hex = a.pos.neighbor(0);
    let h = HexAttack { attacker:0, w_idx:0, hex, secondary:false, twist:0, x6:Default::default() };
    // Core pp.72,183. The player can decline, but here declared the shot.
    assert_eq!(fire_smoke::hex_to_hit(&b, &a, 0, hex, 0, false), Some(14));
    let mut ms = [a];
    let mut rng = (1..200).map(Rng::new).find(|r| {
        let mut dice = *r;
        dice.roll_2d6();
        dice.d6() == 4
    }).unwrap();
    fire_smoke::resolve(&b, &[a], &mut ms, &[h], &mut rng);
    assert_eq!((ms[0].weapon_heat_this_turn,ms[0].ammo_for(LongTomCannon),lost(&ms[0])), (20,4,10));
}

#[test]
fn cannon_minimum_explosion_and_air_over_deep_water() {
    for (w, min) in [(ThumperCannon,3),(SniperCannon,2),(LongTomCannon,4)] {
        assert_eq!(w.range_modifier(1),Some(min));
        assert_eq!(w.range_modifier(min),Some(1));
        assert_eq!(w.range_modifier(min+1),Some(0));
        let a = gun(w);
        assert_eq!(bot_sim::fire6::explosion_per_shot(&a.ammo[0])*u32::from(a.ammo[0].shots),100);
    }
    let mut b = Board::new_flat(16,20);
    let mut ms = [unit(0,0,9), unit(1,1,8)];
    b.get_mut(ms[0].pos).water = 3;
    ms[1].prone = true;
    bot_sim::charge_dfa::live_charge_order(&mut ms,0,1,true,3);
    let blast = Blast::shell(ms[1].pos,LongTomCannon);
    assert_eq!(blast.points(&b,&ms[0]),10);
    ms[1].prone = false;
    bot_sim::charge_dfa::live_charge_order(&mut ms,0,1,true,3);
    assert_eq!(blast.points(&b,&ms[0]),0);
}

#[test]
fn arrow_excludes_own_pod_on_enemy_and_submerged_carrier() {
    for team in [0,1] {
        let (mut b, mut ms, o)=arrow(Munition::Homing,7);
        ms.push(unit(2,team,o.aim.y+1));
        ms[0].tagged=Some(1);
        ms[2].x6_mut().pods[LOC_CT]=bot_sim::narc6::NEMESIS;
        if team==0 {b.get_mut(ms[2].pos).water=2;}
        let mut r=(1..1000).map(Rng::new).find(|r|{let mut d=*r;let mut e=*r;d.d6()==2 && e.roll_2d6()>=4}).unwrap();
        State::default().ranged(&mut b,&mut ms,&[],&[o],&mut r,&mut |_,_|None).unwrap();
        assert_eq!((lost(&ms[1]),lost(&ms[2])),(20,0));
    }
}
