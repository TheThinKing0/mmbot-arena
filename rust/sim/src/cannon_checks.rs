//! Reviewed cannon cut. Use the public declaration boundary, then the committed resolver.
use super::*;
use crate::fire_smoke::HexAttack;
use crate::hex::Coord;
use crate::mech::{WeaponType::*, *};

fn unit(id: u8, side: u8, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, side, 0, "review", 100, 1000, false, EngineType::Standard,
        false, 4, 0, 25, [60; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(6, y);
    m.facing = if side == 0 {0} else {3};
    m.piloting = 0;
    m.gunnery = 0;
    m
}

fn gun(w: WeaponType) -> Mech {
    let mut m = unit(0,0,14);
    m.add_weapon(w, LOC_RT, false);
    m.add_ammo(w, LOC_LT, 1);
    m
}

fn shot(i: usize,t: usize,w: u32) -> Shot {
    Shot { target_idx:t, weapon_mask:w, ..Shot::hold(i) }
}

fn hex(y:i16) -> HexAttack {
    HexAttack { attacker:0, w_idx:0, hex:Coord::new(6,y), twist:0, secondary:false, x6:Default::default() }
}

fn run(board:&Board, units:&mut [Mech], shots:&[Shot], hexes:&[HexAttack], dice:&mut Rng) {
    let _guard = alternating_turns::scoped(shots,hexes,&[],&[]);
    resolve(&mut board.clone(),units,shots,dice);
}

fn seed(totals:&[u8]) -> Rng {
    (1..2_000_000).map(Rng::new).find(|r| {
        let mut r = *r;
        totals.iter().all(|&want| {let n=r.roll_2d6(); want==0 || want==n})
    }).expect("dice sequence")
}

#[test]
fn cannon_db_and_area_together() {
    let b = Board::new_flat(20,20);
    for (kind, left) in [(ARMOR_KIND_BALLISTIC_REINFORCED,7), (ARMOR_KIND_REACTIVE,7),
                         (ARMOR_KIND_REFLECTIVE,0), (0,5)] {
        for quad in [false,true] {
            let mut ms = [gun(ThumperCannon), unit(1,1,10)];
            ms[1].armor[LOC_CT]=10;
            ms[1].x6_mut().armor_kind=kind;
            if quad { ms[1].x6_mut().entity_kind=QUAD; }
            run(&b,&mut ms,&[shot(0,1,1)],&[],&mut seed(&[0,7]));
            assert_eq!(ms[1].armor[LOC_CT],left,"armor {kind} quad {quad}");
        }
    }
}

#[test]
fn cannon_covered_leg_then_open_torso() {
    for quad in [false,true] {
        for water in [true,false] {
            let mut b=Board::new_flat(20,20);
            let mut ms=[gun(SniperCannon),unit(1,1,10)];
            if water { b.get_mut(ms[1].pos).water=1; }
            else { b.get_mut(Coord::new(6,11)).elevation=1; }
            if quad { ms[1].x6_mut().entity_kind=QUAD; }
            assert!(combat::weapon_to_hit(&b,&ms[0],&ms[1],0,0,false).unwrap().1);
            run(&b,&mut ms,&[shot(0,1,1)],&[],&mut seed(&[9,if quad {3}else{5},7]));
            assert_eq!(ms[1].armor[if quad {LOC_RA}else{LOC_RL}],60);
            assert_eq!(ms[1].armor[LOC_CT],55);
        }
    }
}

#[test]
fn cannon_center_before_shooter_ring() {
    let b=Board::new_flat(20,20);
    for flip in [false,true] {
        let mut ms=[gun(LongTomCannon), unit(1,1,13)];
        if flip { ms.swap(0,1); }
        let i=usize::from(flip);
        let mut r=seed(&[9,12,7,7,7]);
        run(&b,&mut ms,&[shot(i,1-i,1)],&[],&mut r);
        assert_eq!(ms[1-i].armor[LOC_HD],55);
    }
}

#[test]
fn cannon_resolves_before_next_actor() {
    let b=Board::new_flat(20,20);
    let mut a=gun(ThumperCannon);
    a.add_weapon(MediumLaser,LOC_CT,false);
    let mut second=unit(1,0,15);
    second.add_weapon(MediumLaser,LOC_CT,false);
    let mut ms=[a,second,unit(2,1,11),unit(3,1,10)];
    let h=HexAttack { secondary:true,..hex(10) };
    let ds=[shot(0,2,2),shot(1,2,1)];
    run(&b,&mut ms,&ds,&[h],&mut seed(&[9,9,9,7,12,7]));
    assert_eq!(ms[3].armor[LOC_HD],55);
    assert_eq!(ms[2].armor[LOC_CT],50);
}

#[test]
fn cannon_primary_hex_and_secondary_forward_mek() {
    let b=Board::new_flat(20,20);
    let mut a=gun(SniperCannon);
    a.add_weapon(MediumLaser,LOC_CT,false);
    a.gunnery=4;
    let mut ms=[a,unit(1,1,11),unit(2,1,10)];
    let ds=[shot(0,1,2)];
    let hs=[hex(10)];
    validate_public_shot(&b,&ms,&ds,&hs,&[]).unwrap();
    run(&b,&mut ms,&ds,&hs,&mut seed(&[4,4,7,7]));
    assert_eq!(ms[1].armor,[60;11]);
    assert_eq!(ms[2].armor[LOC_CT],50);
}

#[test]
fn cannon_two_distinct_hexes_without_heat_dumping() {
    let b=Board::new_flat(20,20);
    let mut a=gun(SniperCannon);
    a.add_weapon(ThumperCannon,LOC_CT,false);
    a.add_ammo(ThumperCannon,LOC_LT,1);
    let second=HexAttack {w_idx:1,secondary:true,..hex(9)};
    validate_public_shot(&b,&[a],&[Shot::hold(0)],&[hex(10),second],&[]).unwrap();
    let duplicate=HexAttack {hex:hex(10).hex,..second};
    assert!(validate_public_shot(&b,&[a],&[Shot::hold(0)],&[hex(10),duplicate],&[]).is_err());
}

#[test]
fn cannon_both_rear_meks_secondary() {
    let mut b=Board::new_flat(20,20);
    b.switches=crate::equipment_switches::EquipmentSwitches::of(8);
    let mut a=gun(SniperCannon);
    a.gunnery=4;
    a.add_weapon(MediumLaser,LOC_CT,true);
    a.add_weapon(MediumLaser,LOC_LT,true);
    let mut ms=[a,unit(1,1,16),unit(2,1,17),unit(3,1,10)];
    let d=Shot { secondary_target_idx:Some(2), secondary_weapon_mask:4, ..shot(0,1,2) };
    validate_public_shot(&b,&ms,&[d],&[hex(10)],&[]).unwrap();
    run(&b,&mut ms,&[d],&[hex(10)],&mut seed(&[4,4,4,7,7]));
    assert_eq!(ms[1].armor,[60;11]);
    assert_eq!(ms[2].armor,[60;11]);
    assert_eq!(ms[3].armor[LOC_CT],50);
}

fn public<'a>(shots:&'a [Shot],h:&'a [HexAttack]) -> PublicHistory<'a> {
    PublicHistory { phase:PublicPhase { session:1,round:1,observer:0,loser:0,used:[1,0],dealt:None },
        actor_ids:&[4,5], shots,hex:h,finders:&[],standalone:&[] }
}

#[test]
fn cannon_refuses_private_bin_on_public_hex() {
    let b=Board::new_flat(20,20);
    let ms=[gun(SniperCannon),unit(1,1,10)];
    let mut h=hex(10);
    h.x6_mut().bin=1;
    assert!(bind_public(&b,&ms,public(&[Shot::hold(0)],&[h])).is_err());
}

#[test]
fn cannon_requires_choice_and_drains_only_named_bin() {
    let mut b=Board::new_flat(20,20);
    let mut ms=[gun(SniperCannon),unit(1,1,10)];
    ms[0].add_ammo(SniperCannon,LOC_LL,1);
    let (ds,hs)=([Shot::hold(0)],[hex(10)]);
    let history=public(&ds,&hs);
    let binding=bind_public(&b,&ms,history).unwrap();
    let p=import_public(&b,&mut ms,&binding,history).unwrap();
    assert!(restore_own_bins(&p,&ms,&ds).is_err());
    let mut own=ds;
    own[0].bin[0]=1;
    assert!(restore_own_bins(&p,&ms,&own).is_err());
    let view=restore_own_bins_with_hex(&p,&ms,&ds,&[(0,0,1)]).unwrap();
    with_prefix(&b,&view,|| resolve(&mut b.clone(),&mut ms,view.declared(),&mut seed(&[8,7,7])));
    assert_eq!((ms[0].ammo[0].shots,ms[0].ammo[1].shots),(10,9));
    fire_smoke::end_ranged_phase(&mut b);
}

#[test]
fn cannon_clan_aliases_and_no_field_pieces() {
    use crate::unit_file::{slot_class, Class, Item};
    for base in ["Thumper","Sniper","LongTom"] {
        for tech in ["CL","Clan","IS"] {
            for tail in ["Cannon","CannonAmmo","ArtilleryCannon","ArtilleryCannonAmmo"] {
                let name=format!("{tech}{base}{tail}");
                assert_eq!(slot_class(&name), Class::New(Item::ArtilleryCannon,None),"{name}");
            }
            assert!(matches!(slot_class(&format!("{tech}{base}")),Class::Refused(_)));
        }
    }
}

#[test]
fn indirect_cannon_uses_an_earlier_spot_for_this_hex() {
    let mut b=Board::new_flat(20,20);
    b.get_mut(Coord::new(6,12)).elevation=5;
    let mut a=gun(SniperCannon);
    a.gunnery=4;
    let ms=[a,unit(1,0,7)];
    let mut h=hex(10);
    let orders=[(1,h.target())];
    let tn=fire_smoke::declare_hex(&mut b,&ms,&[Shot::hold(0)],&[],&orders,&mut h,&mut Rng::new(1));
    assert_eq!(tn,Ok(5));
    assert_eq!(h.x6().spotter,2);
}

#[test]
fn cannon_indirect_hex_requires_the_declared_spotter() {
    let mut b=Board::new_flat(20,20);
    let mut a=gun(SniperCannon);
    a.gunnery=4;
    let ms=[a,unit(1,0,7),unit(2,1,10)];
    let d=Shot::hold(0);
    let mut h=hex(10);
    h.x6_mut().spotter=2;
    b.get_mut(Coord::new(6,12)).elevation=5;
    validate_public_shot(&b,&ms,&[d],&[h],&[]).unwrap();
    assert!(validate_public_shot(&b,&ms,&[Shot::hold(0)],&[hex(10)],&[]).is_err());
    let plan = spotter_plan::plan_with_hex(&b,&ms,&[d],&[h],&[]);
    assert_eq!(fire_smoke::planned_hex(&b,&ms[0],&h,Some(&plan)),Some(5));
    let mut attacking = ms;
    attacking[1].facing=3;
    attacking[1].add_weapon(MediumLaser,LOC_CT,false);
    let plan = spotter_plan::plan_with_hex(&b,&attacking,&[d,shot(1,2,1)],&[h],&[]);
    assert_eq!(fire_smoke::planned_hex(&b,&attacking[0],&h,Some(&plan)),Some(6));
    assert_eq!(combat::weapon_to_hit_planned(&b,&attacking,1,2,0,0,false,&plan).unwrap().0,1);
    let mut tagged = ms;
    tagged[1].tagged=Some(2);
    assert!(validate_public_shot(&b,&tagged,&[d],&[h],&[]).is_err());
    let mut live=ms;
    run(&b,&mut live,&[d],&[h],&mut seed(&[5,7,7]));
    assert_eq!(live[2].armor[LOC_CT],50);
    b.get_mut(Coord::new(6,12)).elevation=0;
    assert!(validate_public_shot(&b,&ms,&[d],&[h],&[]).is_err());
}

fn repeated_spot(reverse:bool, change:bool) -> Result<(), &'static str> {
    let mut b=Board::new_flat(20,20);
    b.get_mut(Coord::new(6,12)).elevation=5;
    let mut a=gun(SniperCannon);
    a.gunnery=4;
    let mut other=a;
    other.id=2;
    other.pos.y=15;
    let mut ms=[a,unit(1,0,7),other,unit(3,1,2)];
    let mut h=hex(10);
    h.x6_mut().spotter=2;
    let mut second=HexAttack { attacker:2, ..h };
    if change { second.hex.y=9; }
    let hexes=[h,second];
    let mut ds=[Shot::hold(1),Shot::hold(0),Shot::hold(2)];
    if reverse { ds.swap(0,1); }
    let order=[(1,h.target())];
    let history=PublicHistory { phase:PublicPhase {session:2,round:3,observer:1,loser:0,used:[3,0],
        dealt:alternating_turns::Dealt::new(&[0,0,0,1])},actor_ids:&[6,15,20,23],shots:&ds,hex:&hexes,finders:&[],standalone:&order };
    let binding=bind_public(&b,&ms,history)?;
    let p=import_public(&b,&mut ms,&binding,history)?;
    let plan=spotter_plan::plan_with_hex(&b,&ms,p.declared(),p.hex_attacks(),p.standalone_spotters());
    assert_eq!(fire_smoke::planned_hex(&b,&ms[0],&h,Some(&plan)),Some(5));
    Ok(())
}

#[test]
fn r4_standalone_and_two_gunners_share_exactly_one_hex() {
    for reverse in [false,true] {
        repeated_spot(reverse,false).unwrap();
        assert!(repeated_spot(reverse,true).is_err());
    }
}

#[test]
fn r4_one_binding_cannot_change_spotter_between_mounts() {
    let mut b=Board::new_flat(20,20);
    b.get_mut(Coord::new(6,12)).elevation=5;
    let mut a=gun(ThumperCannon);
    a.add_weapon(ThumperCannon,LOC_LT,false);
    let ms=[a,unit(1,0,7),unit(2,0,6)];
    let mut first=hex(10);
    first.x6_mut().spotter=2;
    let mut second=HexAttack {w_idx:1,..first};
    validate_public_shot(&b,&ms,&[Shot::hold(0)],&[first,second],&[]).unwrap();
    second.x6_mut().spotter=3;
    assert!(validate_public_shot(&b,&ms,&[Shot::hold(0)],&[first,second],&[]).is_err());
}

fn club_after(mode:u8) -> bool {
    let mut b=Board::new_flat(20,20);
    b.get_mut(Coord::new(6,12)).elevation=5;
    let mut s=unit(1,0,7);
    s.leg_hip_hit[0]=true;
    s.facing=3;
    b.get_mut(s.pos).woods=1;
    let mut ms=[gun(if mode==1 {LRM5} else {SniperCannon}),s,unit(2,1,10),unit(3,1,8)];
    ms[3].prone=true;
    ms[3].add_weapon(ThumperCannon,LOC_CT,false);
    let mut h=hex(10);
    h.x6_mut().spotter=2;
    let mut d=Shot::hold(0);
    if mode==1 {d=shot(0,2,1); spotter_plan::set_named(&mut d,Some(1));}
    let hs=if mode==2 {vec![h]} else {vec![]};
    let mut original=ms;
    let _guard=alternating_turns::scoped(&[d],&hs,&[],&[]);
    publish(&b,&mut ms,Shot::hold(1),&[],equipment_rules::BinPolicy::Drain);
    let took=alternating_turns::club_finders().contains(&1);
    assert_eq!(took,ms[1].melee_weapon[HELD]!=MeleeWeapon::None);
    let shots=alternating_turns::declared();
    let finders=if took {vec![Finder::Tree(1)]} else {vec![]};
    let h=PublicHistory {phase:PublicPhase{session:3,round:1,observer:0,loser:0,
        used:[2,0],dealt:alternating_turns::Dealt::new(&[0,0,1,1])},
        actor_ids:&[6,15,20,23],shots:&shots,hex:&hs,finders:&finders,standalone:&[]};
    let binding=bind_public(&b,&original,h).unwrap();
    import_public(&b,&mut original,&binding,h).unwrap();
    assert_eq!(original[1].melee_weapon,ms[1].melee_weapon);
    took
}

#[test]
fn r4_hex_spotter_cannot_take_a_tree() {
    assert!(club_after(0));
    assert!(!club_after(2));
}
#[test]
fn r4_lrm_spotter_cannot_take_a_tree() {
    assert!(club_after(0));
    assert!(!club_after(1));
}

#[test]
fn r4_group_by_first_target_before_spending_last_two_rounds() {
    let b=Board::new_flat(20,20);
    let mut a=gun(ThumperCannon);
    a.add_weapon(ThumperCannon,LOC_LT,false);
    a.add_weapon(ThumperCannon,LOC_CT,false);
    a.ammo[0].shots=2;
    let mut ms=[a,unit(1,1,10),unit(2,1,11)];
    let hs=[hex(10),HexAttack {w_idx:1,secondary:true,..hex(11)},HexAttack{w_idx:2,..hex(10)}];
    assert_eq!(validate_public_shot(&b,&ms,&[Shot::hold(0)],&hs,&[]),Err(OVERCOMMITTED));
    ms[0].ammo[0].shots=3;
    assert_eq!(validate_public_shot(&b,&ms,&[Shot::hold(0)],&hs,&[]),Err("noncontiguous accepted targets"));
    validate_public_shot(&b,&ms,&[Shot::hold(0)],&[hs[0],hs[2],hs[1]],&[]).unwrap();
    ms[0].ammo[0].shots=2;
    let accepted=[hs[0],hs[2]];
    validate_public_shot(&b,&ms,&[Shot::hold(0)],&accepted,&[]).unwrap();
    run(&b,&mut ms,&[Shot::hold(0)],&accepted,&mut seed(&[9,9,7,7]));
    assert_eq!(fire_smoke::last_attacks().iter().map(|h|h.w_idx).collect::<Vec<_>>(),vec![0,2]);
    assert_eq!((ms[1].armor[LOC_CT],ms[2].armor[LOC_CT]),(50,60));
}

#[test]
fn r4_primary_shell_precedes_secondary_laser() {
    let b=Board::new_flat(20,20);
    let mut a=gun(SniperCannon);
    a.gunnery=4;
    a.add_weapon(MediumLaser,LOC_CT,false);
    let mut ms=[a,unit(1,1,11),unit(2,1,10)];
    run(&b,&mut ms,&[shot(0,1,2)],&[hex(10)],&mut seed(&[4,5,7,7,7]));
    assert_eq!((ms[1].armor[LOC_CT],ms[2].armor[LOC_CT]),(55,50));
}

#[test]
fn r4_anonymous_border_can_take_either_side() {
    let mut b=Board::new_flat(20,20);
    let mut a=gun(SniperCannon);
    a.pos=Coord::new(6,10);
    a.facing=1;
    a.gunnery=4;
    let target=Coord::new(8,10);
    b.get_mut(Coord::new(7,9)).elevation=5;
    let mut seen=[false;2];
    for seed in 1..=20 {
        let mut b=b.clone();
        b.sight_round=seed as u32;
        let mut h=HexAttack{hex:target,..hex(10)};
        let mut rng=Rng::new(seed);
        let mut replay=rng;
        let before=b.clone();
        let offered=fire_smoke::declare_hex(&mut b,&[a],&[Shot::hold(0)],&[],&[],&mut h,&mut rng);
        let saved=h.x6().line;
        b.prepare_hex(&[a],&mut h,&mut rng).unwrap();
        let replayed=crate::target6::firing_board(&before,&[a],&[h],&mut replay);
        assert_eq!(saved,replayed.hex_side(&a,target));
        let mut after=rng;
        assert_eq!(after.next_u64(),replay.next_u64());
        let shot=fire_smoke::hex_to_hit(&b,&a,0,target,0,false);
        assert!(matches!(shot, Some(5) | None));
        assert_eq!(shot,offered.ok());
        assert_eq!(shot,fire_smoke::planned_hex(&replayed,&a,&h,None));
        if shot.is_some() {
            let mut live=[a];
            let mut copy=live;
            run(&b,&mut live,&[Shot::hold(0)],&[h],&mut rng);
            run(&before,&mut copy,&[Shot::hold(0)],&[h],&mut Rng::new(seed));
            assert!(live==copy);
        }
        fire_smoke::end_turn(&mut b);
        assert_eq!(b.hex_side(&a,target),0);
        seen[usize::from(shot.is_some())]=true;
    }
    assert_eq!(seen,[true,true]);
}

#[test]
fn r4_explicit_order_is_independent_of_role_and_rounds() {
    let b=Board::new_flat(20,20);
    let mut a=gun(ThumperCannon);
    a.gunnery=4;
    a.add_weapon(ThumperCannon,LOC_CT,false);
    a.ammo[0].shots=1;
    let mut ms=[a,unit(1,1,10),unit(2,1,11)];
    let h=HexAttack {w_idx:1,secondary:true,..hex(11)};
    let mut d=Shot::hold(0);
    d.x6_mut().sequence[..2].copy_from_slice(&[2,1]);
    assert_eq!(validate_public_shot(&b,&ms,&[d],&[hex(10),h],&[]),Err(OVERCOMMITTED));
    ms[0].ammo[0].shots=2;
    validate_public_shot(&b,&ms,&[d],&[hex(10),h],&[]).unwrap();
    run(&b,&mut ms,&[d],&[hex(10),h],&mut seed(&[7,8,7,8]));
    assert_eq!((ms[1].armor[LOC_CT],ms[2].armor[LOC_CT]),(60,55));
    assert_eq!(ms[0].ammo[0].shots,0);
}

#[test]
fn r4_heat_hex_roles_only_with_hex_shots() {
    let mut a=unit(0,0,14);
    a.gunnery=4;
    for (loc,rear) in [(LOC_RT,false),(LOC_CT,true),(LOC_LT,true)] {
        a.add_weapon(MediumLaser,loc,rear);
    }
    let d=Shot { secondary_target_idx:Some(2), secondary_weapon_mask:4, ..shot(0,1,2) };
    for bit in [0,8] {
        let mut b=Board::new_flat(20,20);
        b.switches=crate::equipment_switches::EquipmentSwitches::of(bit);
        let mut ms=[a,unit(1,1,16),unit(2,1,17)];
        let hs=[hex(11)];
        let role=roles(&b,&a,&ms,&d,&hs).unwrap();
        // Only the hex is in front. With the extended menu the two
        // rear units must both be secondary (Core p.64).
        assert_eq!((role.unit_secondary(false),role.unit_secondary(true)),(bit != 0 && crate::multi_fire::enabled(),true));
        ms[2].pos = Coord::new(6, 10);
        let role=roles(&b,&a,&ms,&d,&hs).unwrap();
        assert_eq!((role.unit_secondary(false),role.unit_secondary(true)),(true,false));
    }
}

#[test]
fn r4_early_finder_is_not_an_lrm_candidate() {
    let mut b=Board::new_flat(20,20);
    b.get_mut(Coord::new(6,12)).elevation=5;
    let mut ms=[gun(LRM5),unit(1,0,7),unit(2,1,10)];
    ms[2].add_weapon(ThumperCannon,LOC_CT,false);
    let mut ds=[Shot::hold(1),shot(0,2,1)];
    let _guard=alternating_turns::scoped(&ds[..1],&[],&[1],&[]);
    spotter_plan::assign_fixed(&b,&ms,&mut ds,1);
    assert_eq!(ds[1].weapon_mask,0);
}

#[test]
fn r4_indirect_and_direct_use_the_same_border() {
    let mut a=gun(SniperCannon);
    a.pos=Coord::new(6,10);
    a.facing=1;
    a.gunnery=4;
    let at=Coord::new(8,10);
    let mut s=unit(1,0,10);
    s.pos.x=10;
    let ms=[a,s];
    let mut seen=[false;4];
    for seed in 1..=64 {
        let mut b=Board::new_flat(20,20);
        b.get_mut(Coord::new(7,9)).elevation=5;
        b.get_mut(Coord::new(9,9)).elevation=5;
        b.sight_round=seed as u32;
        let mut direct=HexAttack {hex:at,..hex(10)};
        let mut indirect=direct;
        indirect.x6_mut().spotter=2;
        let mut rng=Rng::new(seed);
        let ds=[Shot::hold(0)];
        let d=fire_smoke::declare_hex(&mut b,&ms,&ds,&[],&[],&mut direct,&mut rng);
        let i=fire_smoke::declare_hex(&mut b,&ms,&ds,&[],&[],&mut indirect,&mut rng);
        let spot=fire_smoke::hex_sight(&b,&s,at).has_los;
        assert_eq!(i.is_ok(),d.is_err() && spot);
        assert_eq!(indirect.x6().line,direct.x6().line);
        assert_eq!(b.hex_lines.len(),2);
        let mut expected=Rng::new(seed);
        assert_eq!(rng.next_u64(),expected.next_u64());
        seen[usize::from(d.is_ok())+2*usize::from(spot)]=true;
    }
    assert_eq!(seen,[true;4]);
}

#[test]
fn r4_ring_head_hit_follows_nw_after_translation_and_reversal() {
    let b=Board::new_flat(20,20);
    for x in [6,12] {
        for reverse in [false,true] {
            let center=Coord::new(x,10);
            let mut ms=[gun(LongTomCannon),unit(1,1,9),unit(2,1,9)];
            ms[0].pos.x=x;
            for (i,dir) in [(1,5),(2,1)] {
                ms[i].pos=center.neighbor(dir);
                ms[i].facing=ms[i].pos.direction_to(center);
            }
            if reverse {ms.swap(1,2);}
            let h=HexAttack{hex:center,..hex(10)};
            run(&b,&mut ms,&[Shot::hold(0)],&[h],&mut seed(&[9,12,7,7,7]));
            let nw=1+usize::from(reverse);
            assert_eq!((ms[nw].armor[LOC_HD],ms[3-nw].armor[LOC_HD]),(55,60));
        }
    }
}

#[test]
fn r4_clipped_miss_derives_hill_cover() {
    for quad in [false,true] {
        let mut b=Board::new_flat(20,20);
        let mut ms=[gun(ThumperCannon),unit(1,1,12)];
        ms[0].gunnery=4;
        ms[1].pos.x=10;
        ms[1].facing=4;
        if quad {ms[1].x6_mut().entity_kind=QUAD;}
        b.get_mut(Coord::new(9,12)).elevation=1;
        let (tn,cover)=combat::weapon_to_hit(&b,&ms[0],&ms[1],0,0,false).unwrap();
        assert_eq!((tn,cover),(5,true));
        let mut r=(1..100000).map(Rng::new).find(|r|{
            let mut d=*r;
            d.roll_2d6()==4 && d.d6()==3 && d.roll_2d6()==(if quad {3} else {5})
        }).unwrap();
        run(&b,&mut ms,&[shot(0,1,1)],&[],&mut r);
        assert_eq!(ms[1].armor,[60;11]);
        assert_eq!(ms[0].weapon_heat_this_turn,5);
    }
}

#[test]
fn r4_standard_blast_preserves_heavy_woods_and_next_tn() {
    let mut b=Board::new_flat(20,20);
    let mut ms=[gun(LongTomCannon),unit(1,1,10)];
    ms[0].gunnery=4;
    ms[0].pos.y=15;
    b.get_mut(ms[1].pos).woods=2;
    assert_eq!(combat::weapon_to_hit(&b,&ms[0],&ms[1],0,0,false).unwrap().0,6);
    run(&b,&mut ms,&[shot(0,1,1)],&[],&mut seed(&[6,7,7,7,7]));
    assert_eq!(ms[1].armor[LOC_CT],40);
    assert_eq!(b.get(ms[1].pos).woods,2);
    assert_eq!(combat::weapon_to_hit(&b,&ms[0],&ms[1],0,0,false).unwrap().0,6);
}

#[test]
fn art4_discarded_previews_and_unused_spotters_do_not_advance_dice() {
    let mut a=gun(SniperCannon);
    a.pos=Coord::new(6,10);
    a.facing=1;
    let ms=[a,unit(1,0,10)];
    let mut chosen=HexAttack{hex:Coord::new(10,10),..hex(10)};
    let mut rejected=HexAttack{hex:Coord::new(8,10),..hex(10)};
    rejected.x6_mut().spotter=2;
    let original=Board::new_flat(20,20);
    let mut b=original.clone();
    let mut rng=Rng::new(2);
    b.prepare_hex(&ms,&mut rejected,&mut rng).unwrap();
    b.prepare_hex(&ms,&mut chosen,&mut rng).unwrap();
    let mut replay=Rng::new(2);
    let copy=crate::target6::firing_board(&original,&ms,&[chosen],&mut replay);
    assert_eq!(copy.hex_side(&a,chosen.hex),chosen.x6().line);
    assert_eq!(rng.next_u64(),replay.next_u64());
    let mut reverse=original.clone();
    assert_eq!(reverse.choose_hex_side(&a,chosen.hex,&mut replay),chosen.x6().line);
}

#[test]
fn art4_preserve_grid_rank_when_either_arm_is_withdrawn() {
    for (lost,expected) in [(1,[0,1,2]),(4,[1,2,0])] {
        let mut d=shot(0,1,5);
        d.x6_mut().sequence[..3].copy_from_slice(&[1,2,3]);
        let kept=spotter_plan::withdraw_weapons(d,lost);
        assert_eq!(kept.x6().sequence[..3],expected);
        assert!(crate::target6::valid_sequence(&kept,7 & !lost));
    }
}

#[test]
fn art4_cannon_free_flamers_share_one_keyed_stream() {
    use crate::keyed_dice::{Mode,Keyed};
    let _key=Keyed::enter(Some(Mode{key:23,..Default::default()}));
    let mut b=Board::new_flat(20,20);
    b.switches=crate::equipment_switches::EquipmentSwitches::of(8);
    let mut a=unit(0,0,14);
    a.gunnery=4;
    a.add_weapon(Flamer,LOC_RT,false);
    a.add_weapon(Flamer,LOC_LT,false);
    b.get_mut(hex(11).hex).woods=1;
    let hs=[hex(11),HexAttack{w_idx:1,..hex(11)}];
    let mut ms=[a];
    let mut rng=Rng::new(2);
    run(&b,&mut ms,&[Shot::hold(0)],&hs,&mut rng);
    assert_eq!(fire_smoke::last_attacks(),hs);
    assert!(fire_smoke::end_ranged_phase(&mut b).is_empty());
    assert_eq!(b.get(hs[0].hex).fire,0);
    assert!(b.hex_lines.is_empty());
}

#[test]
fn art4_grid_hit_uses_saved_side_for_every_group() {
    let _rules=crate::move_rules::scoped(crate::move_rules::current_mask() | crate::move_rules::BORDER_HIT_ZONE);
    for side in [1,2] {
        let mut b=Board::new_flat(20,20);
        let mut ms=[gun(SniperCannon),unit(1,1,10)];
        ms[0].pos=Coord::new(6,10);
        ms[0].facing=1;
        ms[1].pos=Coord::new(8,10);
        ms[1].facing=0;
        let mut h=HexAttack{hex:ms[1].pos,..hex(10)};
        h.x6_mut().line=side;
        b.keep_hex_side(&ms[0],h.hex,side).unwrap();
        run(&b,&mut ms,&[Shot::hold(0)],&[h],&mut seed(&[8,7,7]));
        assert_eq!(ms[1].armor[if side==1 {LOC_CT} else {LOC_LT}],50);
    }
}

#[test]
fn art4_scatter_follows_both_hit_rolls() {
    let b=Board::new_flat(20,20);
    let mut a=gun(ThumperCannon);
    a.gunnery=4;
    a.add_weapon(ThumperCannon,LOC_LT,false);
    let mut ms=[a,unit(1,1,10),unit(2,1,9)];
    let mut dice=(1..1_000_000).map(Rng::new).find(|r|{
        let mut r=*r;
        r.roll_2d6()==3 && r.roll_2d6()==8 && r.d6()==1 && r.roll_2d6()==7 && r.roll_2d6()==7
    }).unwrap();
    run(&b,&mut ms,&[shot(0,1,3)],&[],&mut dice);
    assert_eq!((ms[1].armor[LOC_CT],ms[2].armor[LOC_CT]),(55,55));
}

#[test]
fn art4_unit_border_uses_viewer_id_tie_break() {
    let _rules=crate::move_rules::scoped(crate::move_rules::current_mask()|crate::move_rules::BORDER_HIT_ZONE);
    for id in [0,2] {
        let b=Board::new_flat(20,20);
        let mut ms=[gun(SniperCannon),unit(1,1,10)];
        ms[0].id=id;
        ms[0].pos=Coord::new(6,10);
        ms[0].facing=1;
        ms[1].pos=Coord::new(8,10);
        ms[1].facing=0;
        run(&b,&mut ms,&[shot(0,1,1)],&[],&mut seed(&[8,7,7]));
        assert_eq!(ms[1].armor[if id==0 {LOC_CT} else {LOC_LT}],50);
    }
}

#[test]
fn art4_ambiguous_unit_bin_must_be_named() {
    let b=Board::new_flat(20,20);
    let mut ms=[gun(SniperCannon),unit(1,1,10)];
    ms[0].add_ammo(SniperCannon,LOC_LL,1);
    let ds=[shot(0,1,1)];
    let h=public(&ds,&[]);
    let bound=bind_public(&b,&ms,h).unwrap();
    let p=import_public(&b,&mut ms,&bound,h).unwrap();
    assert!(restore_own_bins(&p,&ms,&ds).is_err());
    for bin in [0,1] {
        let mut own=ds;
        own[0].bin[0]=bin;
        let visible=restore_own_bins(&p,&ms,&own).unwrap();
        assert_eq!(visible.declared()[0].bin[0],bin);
    }
}

#[test]
fn art4_pair_of_accepted_shots_keeps_last_group_after_a_kill() {
    let b=Board::new_flat(20,20);
    let mut a=gun(ThumperCannon);
    a.add_weapon(SniperCannon,LOC_LT,false);
    a.add_ammo(SniperCannon,LOC_LL,1);
    let mut ms=[a,unit(1,1,10)];
    ms[1].armor[LOC_HD]=0;
    ms[1].internal[LOC_HD]=1;
    run(&b,&mut ms,&[shot(0,1,3)],&[],&mut seed(&[8,8,12,7,7]));
    assert!(!ms[1].alive);
    assert_eq!(ms[1].armor[LOC_CT],50);
    assert_eq!((ms[0].ammo[0].shots,ms[0].ammo[1].shots,ms[0].weapon_heat_this_turn),(19,9,15));
}

#[test]
fn art4_mixed_inferno_and_cannon_keep_separate_loads() {
    let mut a=gun(ThumperCannon);
    a.add_weapon(SRM6,LOC_LT,false);
    a.add_ammo(SRM6,LOC_RT,2);
    a.ammo[2].munition=Munition::Inferno;
    let mut special=HexAttack{w_idx:1,secondary:true,..hex(11)};
    special.x6_mut().bin=3;
    special.x6_mut().ignite=true;
    let mut shell=hex(10);
    shell.x6_mut().bin=1;
    let _guard=alternating_turns::scoped(&[Shot::hold(0)],&[shell,special],&[],&[]);
    let prefix=capture_prefix(&[a],1);
    assert_eq!(prefix.hex_attacks()[0].x6().bin,0);
    assert_eq!(prefix.hex_attacks()[1].x6().bin,3);
    assert!(prefix.hex_attacks()[1].x6().ignite);
}
