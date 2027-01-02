#[test]
fn cannon_friendly_ring_and_turret_in_fast_copy() {
    use bot_sim::mech::{EngineType,LOC_LT,LOC_RT,WeaponType::LongTomCannon,QUAD,MOUNT_QUAD_TURRET};
    let board=Board::new_flat(24,24);
    let mut a=Mech::new_empty(0,0,0,"LT",100,1000,false,EngineType::Standard,false,4,0,30,[50;11],[true;2],[true;2]);
    a.pos=Coord::new(10,14);
    a.add_weapon(LongTomCannon,LOC_RT,false);
    a.add_ammo(LongTomCannon,LOC_LT,1);
    let mut t=a;
    t.team=1;
    t.id=1;
    t.pos.y=9;
    let mut friend=a;
    friend.id=2;
    friend.pos.y=8;
    let mut cfg=PlannerConfig::default();
    cfg.fire_coord=true;
    cfg.memo.borrow_mut().enable(&[a,t,friend]);
    let salvo=|ms:&[Mech]| salvo_full(&cfg,&board,ms,0,1,20).1;
    assert_eq!(salvo(&[a,t,friend]),0);
    friend.pos.y=6;
    assert_eq!(salvo(&[a,t,friend]),1);
    friend.pos.y=8;
    assert_eq!(salvo(&[a,t,friend]),0);
    a.x6_mut().entity_kind=QUAD;
    a.x6_mut().mounts[0].flags |= MOUNT_QUAD_TURRET;
    a.x6_mut().turret_facing=1;
    a.x6_mut().turret_locked=1;
    t.pos=Coord::new(16,14);
    let mut shots=vec![];
    choose_planned_weapons(&cfg,&board,&[a,t],0,None,&mut shots);
    assert_eq!((shots[0].weapon_mask, shots[0].torso_twist,shots[0].posture()),(1,0,9));
}
