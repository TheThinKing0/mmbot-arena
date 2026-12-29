use bot_sim::{
    alternating_turns as turns,
    combat::{resolve_heat_phase, WeaponDeclaration as Shot},
    hex::{Board, Coord},
    mech::*,
    phase_history as ph,
    rng::Rng,
    spotter_plan,
    target6::Target,
};
fn mek(i: u8, team: u8, x: i16, y: i16) -> Mech {
    let mut m = Mech::new_empty(
        i,
        team,
        0,
        "Test",
        55,
        1000,
        false,
        EngineType::Standard,
        false,
        5,
        0,
        10,
        [30; 11],
        [true; 2],
        [true; 2],
    );
    m.pos = Coord::new(x, y);
    m.moved_this_turn = true;
    m
}
#[test]
fn outside_cap() {
    let b = Board::new_flat(2, 2);
    let heat = |level: i8, hit: u8| {
        let mut m = mek(0, 0, 0, 0);
        m.weather.extreme = level;
        m.weather.cooling = -2 * level;
        m.outside_heat = hit;
        resolve_heat_phase(&b, std::slice::from_mut(&mut m), &mut Rng::new(1));
        m.heat
    };
    assert_eq!(heat(0, 15), 5);
    assert_eq!(heat(3, 6), 2);
    assert_eq!(
        heat(3, 15),
        5,
        "Core p.103, 15 from weapons and 6 from climate, ten sinks"
    );
}
fn ridge() -> (Board, Vec<Mech>) {
    turns::clear();
    let mut b = Board::new_flat(16, 16);
    for x in 0..16 {
        b.get_mut(Coord::new(x, 7)).elevation = 4;
    }
    let mut ms = vec![
        mek(0, 0, 8, 12),
        mek(1, 0, 8, 5),
        mek(2, 1, 8, 2),
        mek(3, 0, 9, 12),
    ];
    ms[0].add_weapon(WeaponType::LRM10, LOC_LT, false).unwrap();
    ms[0].add_ammo(WeaponType::LRM10, LOC_LT, 2);
    ms[3]
        .add_weapon(WeaponType::ClanArrowIV, LOC_RT, false)
        .unwrap();
    ms[3].add_ammo(WeaponType::ClanArrowIV, LOC_LT, 1);
    (b, ms)
}
#[test]
fn arrow_blocks_idle_spot() {
    let (b, ms) = ridge();
    let choose = || bot_sim::standalone_spot::choose(&b, &ms, 1, &[], &[]);
    assert_eq!(choose(), Some(2));
    let p = ph::capture_prefix(&ms, 0).with_arrow_spots(vec![(1, Target::Clear(ms[2].pos))]);
    assert_eq!(ph::with_prefix(&b, &p, choose), None);
}
#[test]
fn bound_arrow() {
    let (b, ms) = ridge();
    let p = ph::capture_prefix(&ms, 0).with_arrow_spots(vec![(1, Target::Clear(ms[2].pos))]);
    ph::with_prefix(&b, &p, || {
        assert_eq!(
            spotter_plan::plan(&b, &ms, &[]).spots[1],
            Some(Target::Clear(ms[2].pos))
        );
        assert!(
            spotter_plan::bound(&b, &ms, 1, &[]),
            "the spotter of an Arrow is already busy"
        );
    });
}
#[test]
fn blind_restore() {
    let (b, mut ms) = ridge();
    turns::blind::enable();
    let mut phase = turns::blind::Phase::start(&ms).unwrap();
    phase.enter(&mut ms, 0);
    turns::declare(Shot::hold(3));
    turns::declare_arrow_spots(&[bot_sim::arrow6::Order {
        shooter: 3,
        mount: 0,
        bin: 0,
        aim: ms[2].pos,
        posture: 0,
        spotter: Some(1),
        second: false,
    }]);
    phase.enter(&mut ms, 1);
    assert!(turns::declared().is_empty());
    assert_eq!(
        spotter_plan::plan(&b, &ms, &[]).spots[1],
        None,
        "opponent sees the secret arrow aim"
    );
    turns::declare(Shot::hold(2));
    phase.enter(&mut ms, 0);
    let aim = Some(Target::Clear(ms[2].pos));
    let bound = |ms: &[Mech]| spotter_plan::plan(&b, ms, &[]).spots[1];
    assert_eq!(bound(&ms), aim);
    turns::declare(Shot::hold(0));
    phase.finish(&mut ms);
    assert_eq!(bound(&ms), aim);
    let replay = turns::Orders::now();
    let _empty = turns::blind::empty_history();
    assert_eq!(bound(&ms), None);
    {
        let _again = replay.again();
        assert_eq!(bound(&ms), aim);
    }
    assert_eq!(bound(&ms), None);
}
#[test]
fn arrow_spotter_must_not_take_tree() {
    turns::clear();
    let mut b = Board::new_flat(20, 20);
    b.get_mut(Coord::new(6, 12)).elevation = 5;
    let unit = |i, team, y| {
        let mut m = Mech::new_empty(
            i,
            team,
            0,
            "Test",
            100,
            1000,
            false,
            EngineType::Standard,
            false,
            4,
            0,
            25,
            [60; 11],
            [true; 2],
            [true; 2],
        );
        m.pos = Coord::new(6, y);
        m.piloting = 0;
        m.gunnery = 0;
        m
    };
    let mut ms = vec![unit(0, 0, 18), unit(1, 0, 7), unit(2, 1, 10), unit(3, 1, 8)];
    ms[0].add_weapon(WeaponType::ClanArrowIV, LOC_RT, false);
    ms[0].add_ammo(WeaponType::ClanArrowIV, LOC_LT, 1);
    ms[1].leg_hip_hit[0] = true;
    ms[1].facing = 3;
    ms[3].prone = true;
    b.get_mut(ms[1].pos).woods = 1;
    let o = bot_sim::arrow6::Order {
        shooter: 0,
        mount: 0,
        bin: 0,
        aim: ms[2].pos,
        posture: 0,
        spotter: Some(1),
        second: false,
    };
    turns::declare(Shot::hold(0));
    let mut state = bot_sim::arrow6::State::default();
    turns::declare_arrow_spots(&[o]);
    let mut before = ms.clone();
    state
        .committed(
            &mut b.clone(),
            &mut before,
            &[o],
            &mut Rng::new(3),
            &mut |_, _| None,
        )
        .expect("first order alone");
    turns::clear();
    turns::declare(Shot::hold(0));
    turns::declare_arrow_spots(&[o]);
    ph::publish(
        &b,
        &mut ms,
        Shot::hold(1),
        &[],
        bot_sim::equipment_rules::BinPolicy::Drain,
    );
    let tree = turns::club_finders();
    let result = bot_sim::arrow6::State::default().committed(
        &mut b,
        &mut ms,
        &[o],
        &mut Rng::new(3),
        &mut |_, _| None,
    );
    assert!(result.is_ok(), "club finders {tree:?}, result {result:?}");
}
fn split() -> (Board, Vec<Mech>, Shot) {
    turns::clear();
    let b = Board::new_flat(12, 16);
    let mut ms = vec![
        mek(0, 0, 4, 13),
        mek(1, 1, 4, 5),
        mek(2, 1, 3, 5),
        mek(3, 1, 4, 12),
        mek(4, 1, 5, 11),
    ];
    ms[0].gunnery = 1;
    for _ in 0..4 {
        ms[0]
            .add_weapon(WeaponType::MediumLaser, LOC_RT, false)
            .unwrap();
    }
    let mut d = Shot {
        target_idx: 1,
        weapon_mask: 3,
        secondary_target_idx: Some(2),
        secondary_weapon_mask: 12,
        ..Shot::hold(0)
    };
    let p = spotter_plan::plan(&b, &ms, &[d]);
    bot_sim::multi_fire::refine(&b, &ms, &mut d, &p);
    assert_eq!(d.groups(&ms).len(), 4);
    (b, ms, d)
}
#[test]
fn removed_group_does_not_damage_other_destinations() {
    let (b, ms, d) = split();
    let old = d.groups(&ms);
    for lost in 1..16 {
        let after = ph::without_losses(&b, &ms, d, lost).unwrap();
        assert!(after.valid_groups(ms.len()));
        let survivors = |groups: Vec<(usize, u32, bool)>| {
            groups
                .into_iter()
                .filter_map(|(t, mask, _)| (mask & !lost != 0).then_some((t, mask & !lost)))
                .collect::<Vec<_>>()
        };
        let kept = after.groups(&ms);
        assert!(kept.iter().all(|g| g.1 & lost == 0));
        assert_eq!(survivors(kept), survivors(old.clone()));
    }
}
#[test]
fn reimport_blind_four() {
    let (b, mut ms, d) = split();
    turns::blind::enable();
    let phase = ph::PublicPhase {
        session: 1,
        round: 2,
        observer: 0,
        loser: 1,
        used: [1, 0],
        dealt: turns::blind::schedule(&ms, 0),
    };
    let h = ph::PublicHistory {
        phase,
        actor_ids: &[9, 4, 7, 11, 12],
        shots: &[d],
        hex: &[],
        finders: &[],
        standalone: &[],
    };
    let key = ph::bind_public(&b, &ms, h).unwrap();
    let p = ph::import_public(&b, &mut ms, &key, h)
        .unwrap()
        .into_prefix();
    assert_eq!(p.declared()[0].groups(&ms), d.groups(&ms));
    assert_eq!(
        ph::with_prefix(&b, &p, || turns::fire_pool(&ms, 0, &turns::declared())),
        Vec::<usize>::new()
    );
}

#[test]
fn stale_temperature_record() {
    let (b, mut ms, d) = split();
    let phase = ph::PublicPhase {
        session: 1,
        round: 2,
        observer: 0,
        loser: 0,
        used: [1, 0],
        dealt: None,
    };
    let h = ph::PublicHistory {
        phase,
        actor_ids: &[9, 4, 7, 11, 12],
        shots: &[d],
        hex: &[],
        finders: &[],
        standalone: &[],
    };
    let key = ph::bind_public(&b, &ms, h).unwrap();
    let imported = ph::import_public(&b, &mut ms.clone(), &key, h).unwrap();
    for m in &mut ms {
        m.weather.extreme = 3;
        m.weather.cooling = -6;
    }
    assert!(ph::restore_own_bins(&imported, &ms, &[d]).is_err());
    assert!(
        ph::import_public(&b, &mut ms, &key, h).is_err(),
        "cold/normal binding accepted Heat 3"
    );
}
#[test]
fn publication_drops_only_the_out_of_range_extra_target() {
    let (b, mut ms, d) = split();
    let fourth = d.groups(&ms)[3];
    ms[fourth.0].pos = Coord::new(0, 0);
    let kept = ph::publish(&b, &mut ms, d, &[], bot_sim::equipment_rules::BinPolicy::Drain);
    assert_eq!(kept.groups(&ms), d.groups(&ms)[..3]);
}

#[test]
fn cannon_withdrawal() {
    let (b, mut ms, mut d) = split();
    let second = d.groups(&ms)[1];
    let w = second.1.trailing_zeros() as usize;
    ms[0].weapons[w].wtype = WeaponType::LongTomCannon;
    ms[0].add_ammo(WeaponType::LongTomCannon, LOC_LT, 1);
    let p = ms[second.0].pos.neighbor(0);
    ms.push(mek(5, 0, p.x, p.y));
    assert!(d.valid_groups(ms.len()));
    d = bot_sim::area6::bot_proposal(&b, &ms, d);
    assert_eq!(d.secondary_weapon_mask & second.1, 0);
    assert!(
        d.valid_groups(ms.len()),
        "unsafe cannon removed, remaining split is corrupt"
    );
}
#[test]
fn arrow_and_split() {
    let (b, mut ms, _) = split();
    ms[0].active_heat_sinks = 40;
    ms[0].add_weapon(WeaponType::ClanArrowIV, LOC_LT, false);
    ms[0].add_ammo(WeaponType::ClanArrowIV, LOC_LT, 1);
    let d = Shot {
        target_idx: 1,
        weapon_mask: 3,
        secondary_target_idx: Some(2),
        secondary_weapon_mask: 12,
        ..Shot::hold(0)
    };
    let d = ph::publish(
        &b,
        &mut ms,
        d,
        &[],
        bot_sim::equipment_rules::BinPolicy::Drain,
    );
    let missiles = bot_sim::artillery_plan::arrows(&b, &ms, &d);
    assert!(!missiles.is_empty(), "control must launch");
    assert!(
        !d.has_more(),
        "{} groups plus a launch",
        d.groups(&ms).len()
    );
}

#[test]
fn climate_leaves_nine_points_for_fire_and_weapons_but_does_not_cap_magma() {
    let mut b = Board::new_flat(2, 2);
    let mut m = mek(0, 0, 0, 0);
    m.weather.extreme = 3;
    m.weather.cooling = -6;
    m.outside_heat = 4;
    m.heat = 10;
    m.add_weapon(WeaponType::MediumLaser, LOC_LT, false)
        .unwrap();
    b.get_mut(m.pos).fire = bot_sim::hex::FIRE_OLD;
    assert_eq!(bot_sim::fire_smoke::outside_due(&b, &m), 9);
    assert!(bot_sim::heat_worth::of(&b, WeaponType::ClanPlasmaCannon, &m).abs() < 1e-4);
    m.outside_heat = 15;
    m.magma_heat = 5;
    m.heat = 0;
    m.shutdown = true;
    let mut armored = m;
    armored.x6_mut().armor_kind = bot_sim::x6::ARMOR_KIND_HEAT_DISSIPATING;
    armored.outside_heat = 0;
    armored.heat = 8;
    resolve_heat_phase(&b, std::slice::from_mut(&mut m), &mut Rng::new(1));
    assert_eq!(m.heat, 10);
    assert_eq!((m.outside_heat, m.magma_heat), (0, 0));
    resolve_heat_phase(&b, std::slice::from_mut(&mut armored), &mut Rng::new(1));
    assert_eq!(armored.heat, 4);
}
