use bot_sim::{alternating_turns as turns, combat::{self, WeaponDeclaration as Shot}, equipment_rules,
    hex::{Board, Coord}, mech::*, phase_history, spotter_plan};

fn ridge() -> (Board, Vec<Mech>, [Shot; 2]) {
    turns::clear();
    let mut b = Board::new_flat(16, 16);
    for x in 0..16 { b.get_mut(Coord::new(x, 11)).elevation = 4; }
    let mut ms: Vec<_> = [9, 14, 6].into_iter().enumerate().map(|(i,y)| {
        let mut m = Mech::new_empty(i as u8, u8::from(i==2), 0, "ridge", 55, 1000, false,
            EngineType::Standard, false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
        m.pos = Coord::new(8,y);
        m.gunnery = 3;
        m.facing = 0;
        m
    }).collect();
    ms[0].add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap();
    ms[1].add_weapon(WeaponType::LRM20, LOC_RT, false).unwrap();
    ms[1].add_ammo(WeaponType::LRM20, LOC_LT, 1);
    let mut plan = [0,1].map(|i| Shot {target_idx:2,weapon_mask:1,..Shot::hold(i)});
    spotter_plan::set_named(&mut plan[1], Some(0));
    (b,ms,plan)
}

#[test]
fn blind_indirect_is_worth_more_than_the_scout() {
    turns::blind::enable();
    let (b,ms,plan) = ridge();
    assert!(spotter_plan::value(&b,&ms,&plan) > 8.);
    assert!(turns::declaration_value(&b,&ms,&plan[1]) > 0.);
    assert_eq!(turns::pick_next(&b,&ms,&plan,&[0,1]), 1);
}

fn after_scout() {
    let (b,ms,plan) = ridge();
    let v = turns::view(&b,&ms,&plan[..1],0).0;
    assert!(combat::find_indirect_spotter_mod(&b,&v,1,2).is_some());
    assert!(spotter_plan::eligible(&b,&v,1,0,2));
    assert!(!v[0].weapon_ready(0));
    assert_eq!(turns::fire_pool(&ms,0,&plan[..1]), [1]);
}

#[test]
fn blind_spot_after_shooting() {
    turns::blind::enable();
    after_scout();
}

#[test]
fn alternating_spot_after_shooting() {
    if std::env::var_os("BOT_INDIRECT_PLAN").is_none() {
        let (b,ms,plan) = ridge();
        assert!(turns::view(&b,&ms,&plan[..1],0).0[0].pilot_unconscious);
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env("BOT_INDIRECT_PLAN","1").args(["--exact","alternating_spot_after_shooting"]).output().unwrap();
        assert!(result.status.success(), "{}",String::from_utf8_lossy(&result.stdout));
    } else { after_scout(); }
}

#[test]
fn blind_spotter_cannot_pick_up_a_tree() {
    turns::blind::enable();
    let (mut b, mut ms, plan) = ridge();
    b.get_mut(ms[0].pos).woods = 1;
    ms[2].pos = Coord::new(8,8);
    b.get_mut(ms[2].pos).elevation = -1;
    ms[0].leg_hip_hit[0] = true;
    ms[0].piloting = 5;
    let hold = Shot::hold(0);
    assert!(equipment_rules::find_clubs(&b,&mut ms.clone(), &[hold]).is_some(), "control should want a tree");
    turns::declare(plan[1]);
    phase_history::publish(&b,&mut ms,hold,&[hold],equipment_rules::BinPolicy::Drain);
    assert!(turns::club_finders().is_empty());
}

// Same range, gunnery and ridge as BlindFireCheck.ridge. The launcher
// fires the same munition at the same range in both declaration orders.
#[test]
fn blind_ridge_matches_core_in_both_orders() {
    turns::blind::enable();
    for first in [0,1] {
        let (b,mut ms,plan) = ridge();
        ms[1].weapons[0].wtype = WeaponType::LRM10;
        ms[1].num_ammo = 0;
        ms[1].add_ammo(WeaponType::LRM10,LOC_LT,1);
        for i in [first,1-first] {
            let d = phase_history::publish(&b,&mut ms,plan[i],&plan,equipment_rules::BinPolicy::Drain);
            assert_eq!(d.weapon_mask,1);
        }
        let p = spotter_plan::plan(&b,&ms,&turns::declared());
        for (i,tn) in [(0,4),(1,7)] {
            let shot = combat::weapon_to_hit_planned(&b,&ms,i,2,0,0,false,&p).unwrap();
            assert_eq!((shot.0,shot.2),(tn,i==1));
        }
    }
}
