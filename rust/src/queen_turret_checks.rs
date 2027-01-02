#[test]
fn r4_cannon_free_turret_posture_is_switched() {
    use bot_sim::mech::{EngineType,LOC_RT,WeaponType::MediumLaser,QUAD,MOUNT_QUAD_TURRET};
    let mut a=Mech::new_empty(0,0,0,"quad",70,1000,false,EngineType::Standard,false,4,0,20,[50;11],[true;2],[true;2]);
    a.pos=Coord::new(4,10);
    a.add_weapon(MediumLaser,LOC_RT,false);
    a.x6_mut().entity_kind=QUAD;
    a.x6_mut().mounts[0].flags |= MOUNT_QUAD_TURRET;
    a.x6_mut().turret_facing=1;
    a.x6_mut().turret_locked=1;
    let mut t=a;
    t.id=1; t.team=1; t.pos.x=8;
    let mut cfg=PlannerConfig::default();
    cfg.fire_coord=true;
    for (mask,expected) in [(0,(0,1)),(64,(0,1))] {
        let mut b=Board::new_flat(18,18);
        b.switches=bot_sim::equipment_switches::EquipmentSwitches::of(mask);
        let mut shots=vec![];
        choose_planned_weapons(&cfg,&b,&[a,t],0,None,&mut shots);
        assert_eq!(shots[0].weapon_mask,1);
        assert_eq!((shots[0].torso_twist,shots[0].x6().turret),expected);
    }
}
