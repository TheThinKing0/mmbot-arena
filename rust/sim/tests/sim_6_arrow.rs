//! Core pp.182,190. Keep launch truth separate from the two players' flight rows.
use bot_sim::{alternating_turns as turns, arrow6::{wire::{self, Audience}, Announcement, Order, State},
    combat::WeaponDeclaration, hex::{Board, Coord}, mech::*, rng::Rng};

fn units(kind: Munition) -> Vec<Mech> {
    let mut a = Mech::new_empty(0,0,0,"Arrow",100,1000,false,EngineType::Standard,false,4,0,20,[80;11],[true;2],[true;2]);
    a.pos = Coord::new(4,28);
    a.gunnery = 0;
    a.add_weapon(WeaponType::ClanArrowIV,LOC_RT,false);
    a.add_ammo(WeaponType::ClanArrowIV,LOC_LT,1);
    a.ammo[0].munition = kind;
    let mut t = Mech::from_template(1,1,0);
    t.pos = Coord::new(4,10);
    t.piloting = 0;
    t.armor = [80;11];
    vec![a,t]
}

fn frame(rows: &[String]) -> Vec<Vec<String>> {
    rows.iter().map(|r| r.split('\t').map(String::from).collect()).collect()
}

fn launch(kind: Munition) -> (Board, Vec<Mech>, State) {
    let mut ms = units(kind);
    let mut state = State::default();
    let mut b = Board::new_flat(16,35);
    if kind == Munition::ThunderIv {
        use bot_sim::equipment_switches::{EquipmentSwitches, MINES, MUNITIONS};
        b.switches = EquipmentSwitches::of(MINES | MUNITIONS);
        ms[0].x6_mut().mine_player = 18; // player 17
    }
    turns::clear();
    turns::declare(WeaponDeclaration::hold(0));
    turns::declare(WeaponDeclaration::hold(1));
    let o = Order { shooter:0, mount:0, bin:0, aim:ms[1].pos, posture:0, spotter:None, second: false };
    state.committed(&mut b, &mut ms, &[o], &mut Rng::new(12), &mut |_,_|None).unwrap();
    turns::clear();
    assert_eq!((ms[0].ammo[0].shots, ms[0].weapon_heat_this_turn), (4,10));
    assert!(state.pending());
    (b, ms, state)
}

#[test]
fn thunder_keeps_its_player_when_the_launcher_leaves() {
    let (mut b, mut ms, state) = launch(Munition::ThunderIv);
    let ids = [27, 39];
    let saved = wire::save(&state, 2, &ids, &ms).unwrap();
    let rows = frame(&wire::rows(&state, 2, &ids, &ms, Audience::Authority).unwrap());
    ms.remove(0);
    let mut resumed = saved.resume(2, &[39], &ms, &rows).unwrap();
    resumed.ranged(&mut b, &mut ms, &[], &[], &mut Rng::new(12), &mut |_,_| None).unwrap();
    let field = b.mines.visible(0).remove(0);
    assert_eq!((field.controller, field.groups), (17, 6));
}

#[test]
fn an_arrow_spotter_attacking_a_vehicle_counts_as_firing() {
    let mut b = Board::new_flat(16, 35);
    let mut ms = units(Munition::Standard);
    let mut eye = Mech::from_template(2, 0, 1);
    eye.pos = Coord::new(4, 11);
    ms.push(eye);
    b.get_mut(Coord::new(4, 20)).elevation = 9;
    let o = Order { shooter: 0, mount: 0, bin: 0, aim: ms[1].pos, posture: 0, spotter: Some(2), second: false };
    let tn = |firing| {
        let mut d = WeaponDeclaration::hold(2);
        d.x6_mut().outside_attack = firing;
        State::solutions(&b, &ms, &[d], &[o], false).unwrap()[0].1.tn
    };
    assert_eq!(tn(true), tn(false) + 1);
}

#[test]
fn only_owner_receives_the_grid_and_only_authority_restores_it() {
    let (b, ms, state) = launch(Munition::Homing);
    let ids = [27,39];
    let private = frame(&wire::rows(&state, 4, &ids, &ms, Audience::Side(0)).unwrap());
    let public = frame(&wire::rows(&state, 4, &ids, &ms, Audience::Side(1)).unwrap());
    assert_eq!(public[0].len(),5);
    for (team, rows) in [(0, &private), (1, &public)] {
        assert_eq!(wire::read(rows,4,&ids,&ms,&b,Audience::Side(team)).unwrap(), state.view(team));
        assert!(wire::read(rows,4,&ids,&ms,&b,Audience::Side(1-team)).is_err());
    }
    let saved=wire::save(&state,4,&ids,&ms).unwrap();
    assert!(saved.resume(4,&ids,&ms,&public).is_err());
    assert!(saved.resume(5,&ids,&ms,&private).is_err());
    let twice = [private[0].clone(), private[0].clone()];
    assert!(saved.resume(4,&ids,&ms,&twice).is_err());
    let mut bad = private;
    bad[0][5] = "-1".into();
    assert!(saved.resume(4,&ids,&ms,&bad).is_err());
}

#[test]
fn delayed_standard_and_homing_resolve_once_after_reordering_and_launcher_loss() {
    for kind in [Munition::Standard,Munition::Homing] {
        let (mut b, mut ms, state) = launch(kind);
        let rows = frame(&wire::rows(&state, 2, &[27,39], &ms, Audience::Authority).unwrap());
        let saved=wire::save(&state,2,&[27,39],&ms).unwrap();
        ms.swap(0,1);
        ms[1].weapons[0].destroyed = true;
        ms[1].pos = Coord::new(12,12);
        ms[1].facing = 3;
        if kind == Munition::Homing {
            ms[1].tagged = Some(0);
            ms[0].pos.y += 6;
        }
        let mut restored = saved.resume(2,&[39,27],&ms,&rows).unwrap();
        assert!(matches!(restored.view(0)[0],Announcement::Own(f) if f.shooter == 1 && f.launch.origin.y == 28));
        let mut rng = (1..500).map(Rng::new).find(|r| { let mut d = *r; d.roll_2d6() >= 4 }).unwrap();
        for _ in 0..2 {
            turns::clear();
            turns::declare(WeaponDeclaration::hold(0));
            turns::declare(WeaponDeclaration::hold(1));
            restored.committed(&mut b,&mut ms,&[],&mut rng,&mut |_,_|None).unwrap();
            assert!(!restored.pending());
            assert_eq!(ms[0].armor.iter().map(|&p|80-u32::from(p)).sum::<u32>(),20);
            assert_eq!((ms[1].weapon_heat_this_turn, ms[1].ammo[0].shots),(0,4));
        }
        turns::clear();
    }
}

#[test]
fn retained_solution_survives_removal_and_rejects_substitution() {
    let (mut b, mut ms, state)=launch(Munition::Standard);
    let ids=[27,39];
    let saved=wire::save(&state,2,&ids,&ms).unwrap();
    let rows=frame(&wire::rows(&state,2,&ids,&ms,Audience::Authority).unwrap());
    ms.remove(0);
    for k in [7,9,13] {
        let mut forged=rows.clone();
        forged[0][k]="1".into();
        assert!(saved.resume(2,&[39],&ms,&forged).is_err());
    }
    let mut restored=saved.resume(2,&[39],&ms,&rows).unwrap();
    let mut rng=(1..1000).map(Rng::new).find(|r|{let mut d=*r;d.roll_2d6()>=4}).unwrap();
    restored.ranged(&mut b,&mut ms,&[],&[],&mut rng,&mut |_,_|None).unwrap();
    assert_eq!(ms[0].armor.iter().map(|&p|80-u32::from(p)).sum::<u32>(),20);
    assert!(!restored.pending());
}

#[test]
fn no_support_no_launch_and_no_exposure_of_distant_solutions() {
    let b=Board::new_flat(16,35);
    let mut ms=units(Munition::Standard);
    let o=Order{shooter:0,mount:0,bin:0,aim:ms[1].pos,posture:0,spotter:None, second: false };
    let state=State::default();
    turns::clear();
    assert!(matches!(state.prefix(1,&b,&ms,&[o]).unwrap()[0],Announcement::Public{aim:None,..}));
    let close=Order{aim:Coord::new(4,11),..o};
    assert!(matches!(state.prefix(1,&b,&ms,&[close]).unwrap()[0],Announcement::Public{aim:Some(_),..}));
    ms[0].prone=true;
    ms[0].internal[LOC_LA]=0;
    ms[0].internal[LOC_RA]=0;
    assert!(State::solutions(&b,&ms,&[],&[o],false).is_err());
}

#[test]
fn homing_choice_must_belong_to_the_arrival_menu() {
    let mut ms=units(Munition::Homing);
    let mut board=Board::new_flat(16,35);
    ms[1].pos.y=18;
    ms[0].tagged=Some(1);
    let o=Order{shooter:0,mount:0,bin:0,aim:ms[1].pos,posture:0,spotter:None, second: false };
    let mut state=State::default();
    let before=ms.clone();
    let mut dice=Rng::new(37);
    let mut control=dice;
    assert!(state.ranged(&mut board,&mut ms,&[],&[o],&mut dice,&mut |_,_|Some(0)).is_err());
    assert!(ms==before);
    assert_eq!(dice.next_u64(),control.next_u64());
}

#[test]
fn departed_launcher_wire_keeps_the_launch_and_masks_the_grid() {
    let (b, ms, state) = launch(Munition::Standard);
    let ids = [27,39];
    let mut own = frame(&wire::rows(&state, 4, &ids, &ms, Audience::Side(0)).unwrap());
    own[0][3]="gone1:own:10".into();
    let read=|rows:&[Vec<String>],side|wire::read(rows,4,&ids[1..],&ms[1..],&b,Audience::Side(side));
    assert!(matches!(read(&own,0).unwrap()[0],Announcement::Own(f) if f.launch.origin==ms[0].pos && f.aim==ms[1].pos));
    assert!(wire::read(&own,4,&ids,&ms,&b,Audience::Side(0)).is_err());
    own[0][3]="gone1:enemy:10".into();
    assert!(read(&own,1).is_err());
    own[0].truncate(5);
    assert!(matches!(read(&own,1).unwrap()[0],Announcement::Incoming{..}));
    own[0][0]="IVNOW".into();
    assert!(read(&own,1).is_err());
}
