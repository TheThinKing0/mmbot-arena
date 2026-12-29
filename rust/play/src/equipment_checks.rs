use super::*;
use bot_sim::{bot, hex::Coord, mech::*, unit_file::Item};

// Use the exact planner sources in private test modules so even the copied fire builders run.
macro_rules! cached {
    ($name:ident, $file:literal) => {
        #[allow(dead_code)]
        mod $name {
            include!($file);
            pub(super) fn salvo(cfg: &PlannerConfig, board: &Board, ms: &[Mech]) -> (f32, u32, u8, i8) {
                salvo_full(cfg, board, ms, 0, 1, 13)
            }
        }
    }
}
cached!(plain, "../../src/queen_cached.rs");
cached!(weighted, "../../src/queen_cached_weights.rs");
#[allow(dead_code)]
mod scored {
    include!("../../src/queen_scored.rs");
    pub(super) fn salvo(board: &Board, ms: &[Mech]) -> (f32, u32, u8, i8) {
        salvo_full(board, ms, 0, 1, 13)
    }
}

fn pair() -> (Board, [Mech; 2]) {
    let mut ms = [0, 1].map(|i| {
        let mut m = Mech::new_empty(i, i, 0, "check", 50, 1000, false, EngineType::Standard,
            false, 3, 0, 10, [25; 11], [true; 2], [true; 2]);
        m.pos = Coord::new(4, 6 - 2 * i16::from(i));
        m.facing = 3 * i;
        m.gunnery = 4;
        m
    });
    ms[0].add_weapon(WeaponType::MediumLaser, LOC_RT, false).unwrap();
    (Board::new_flat(10, 10), ms)
}

fn void(t: &mut Mech) {
    t.has_ecm = true;
    t.x6_mut().sys_fitted = SYS_VOID;
    t.x6_mut().sys_on = SYS_VOID;
}

/// Core pp.63, 209. Facing alone changes Void but leaves the ordinary TMM alone.
#[test]
fn void_turn_in_place() {
    let (b, mut ms) = pair();
    void(&mut ms[1]);
    let mut turning = ms;
    turning[1].move_mode = MoveMode::Walk;
    turning[1].facing += 1;
    let tn = |m: &[Mech]| combat::weapon_to_hit_full(&b, m, 0, 1, 0, 0, false).unwrap().0;
    assert_eq!((tn(&ms), tn(&turning)), (7, 6));
    macro_rules! check {
        ($p:ident) => {{
            let cfg = $p::PlannerConfig::default();
            cfg.memo.borrow_mut().enable(&ms);
            $p::salvo(&cfg, &b, &ms);
            $p::salvo(&cfg, &b, &turning) == scored::salvo(&b, &turning)
        }};
    }
    assert_eq!([check!(plain), check!(weighted), crate::spatial_eval::same_output(&b, &ms, &turning)], [true; 3]);
}

/// Core pp.187, 193, 200. Neither a shooter-only field nor Angel at the target is ordinary ECM at both ends.
#[test]
fn flags_reach_all_three_planners() {
    let (b, mut ms) = pair();
    ms[0].weapons[0].wtype = WeaponType::StreakSRM6;
    ms[0].add_ammo(WeaponType::StreakSRM6, LOC_LT, 1);
    ms[1].has_ecm = true;
    ms[1].x6_mut().ecm_kind = ECM_ANGEL;
    let check = |ms: &[Mech]| {
        let correct = bot::best_salvo_vs_target_full(&b, ms, 0, None, 1, None, 13, None);
        assert!(correct.0 > 0.0);
        assert_eq!([plain::salvo(&Default::default(), &b, ms), weighted::salvo(&Default::default(), &b, ms),
                    scored::salvo(&b, ms)], [correct; 3]);
    };
    check(&ms);
    let mut suite = ms[1];
    suite.pos = Coord::new(0, 9);
    suite.id = 2;
    ms[1].has_ecm = false;
    ms[1].x6_mut().pods[LOC_CT] = bot_sim::narc6::HOMING;
    ms[0].weapons[0].wtype = WeaponType::SRM6;
    ms[0].ammo[0].wtype = WeaponType::SRM6;
    ms[0].ammo[0].munition = Munition::NarcEquipped;
    let all = [ms[0], ms[1], suite];
    let fields = bot_sim::ecm6::pair(&b, &all, &all[0], &all[1]);
    assert!(fields.attacker() && !fields.target());
    check(&all);
}

/// Core pp.61, 205. Offset two is a turret change, never a torso twist.
#[test]
fn turret_orders_keep_the_offset() {
    let (b, mut ms) = pair();
    ms[0].x6_mut().entity_kind = QUAD;
    ms[0].x6_mut().mounts[0].flags = MOUNT_QUAD_TURRET;
    ms[0].facing = 3;
    macro_rules! order {
        ($p:ident) => {{
            let mut out = vec![];
            let mut cfg = $p::PlannerConfig::default();
            cfg.fire_coord = true;
            $p::choose_planned_weapons(&cfg, &b, &ms, 0, None, &mut out);
            (out[0].weapon_mask, out[0].torso_twist, out[0].x6().turret)
        }};
    }
    assert_eq!([order!(plain), order!(weighted), order!(scored)], [(1, 0, 2); 3]);
}

/// Core pp.81, 196. Offer each meaningful leg and both blade modes once.
#[test]
fn public_physical_choices() {
    let (b, mut ms) = pair();
    ms[1].pos = Coord::new(4, 5);
    ms[0].melee_weapon[1] = MeleeWeapon::VibroMedium;
    ms[0].x6_mut().talon[1] = 1;
    let before = phase_history::project_physical(&b, &ms, 0, 0, &[]).unwrap();
    let turn = PhysicalTurn { board: &b, units: &ms, side: 0, round: 1, ready: &[0], before: &before, orders: &[], twists: &[] };
    let menu = turn.attacks(0);
    let mut legs = vec![];
    let mut modes = vec![];
    for (d, _) in menu {
        if d.kind == PhysicalKind::Kick { legs.push(d.x6().leg); }
        if d.kind == PhysicalKind::MeleeRight && d.physical_twist == 0 && d.table == combat::PhysTable::Full {
            modes.push(d.x6().active);
        }
    }
    assert_eq!((legs, modes), (vec![1, 2], vec![false, true]));
}

fn gun(m: &mut Mech, w: WeaponType) -> usize {
    let k = m.add_weapon(w, LOC_LT, false).unwrap();
    if w.spec().uses_ammo && !bot_sim::table6::is_array(w) {
        m.add_ammo(w, LOC_RT, 1);
    }
    k.into()
}

// Synthetic mounts cover the two types without a stock design too. Keep the same reference laser.
fn equip(m: &mut Mech, item: Item) {
    use Item::*;
    use WeaponType as W;
    let system = |m: &mut Mech, bit| {
        m.x6_mut().sys_fitted |= bit;
        m.x6_mut().sys_on |= bit;
    };
    match item {
        ArtilleryCannon => { gun(m, W::SniperCannon); }
        ArrowIV => { gun(m, W::ArrowIV); }
        CarriedOnly | UnloadedWorkGear | VehicularGear => m.push_crit(LOC_LT, CritSlot::Inert),
        ExtendedFuelTank => m.push_crit(LOC_LT, CritSlot::ExtendedFuelTank(0)),
        PulseModule => { let w = gun(m, W::ERMediumLaser); bot_sim::mek_group_d::fit_module(m, w); }
        EmergencyCoolant => { m.push_crit(LOC_RT, CritSlot::EmergencyCoolant); bot_sim::mek_group_d::fit_coolant(m); }
        AdvancedSinks => m.x6_mut().set_laser_sinks(true),
        IndustrialMek => m.x6_mut().set_industrial(true),
        TripleStrengthMyomer => { m.has_tsm = true; m.heat = 9; }
        XxlEngine => m.engine_type = EngineType::XXL,
        HeavyDutyGyro => m.x6_mut().gyro_kind = 1,
        ProtoMechAutocannon => { gun(m, W::ProtoAC4); }
        AngelEcm => { m.has_ecm = true; m.x6_mut().ecm_kind = ECM_ANGEL; }
        Thunderbolt => { gun(m, W::Thunderbolt10); }
        Torpedo => {
            let w = gun(m, W::LRM10);
            m.x6_mut().mounts[w].flags = MOUNT_TORPEDO;
            m.x6_mut().torpedo_bins = 1;
        }
        ErFlamer => { gun(m, W::ERFlamer); }
        HeavyFlamer => { gun(m, W::HeavyFlamer); }
        Apollo => { let w = gun(m, W::MRM30); m.weapons[w].has_apollo = true; }
        ReactiveArmour => m.x6_mut().armor_kind = ARMOR_KIND_REACTIVE,
        PartialWing => { m.x6_mut().wing = 1; m.base_jump = 2; m.active_jump_jets = 2; m.add_jump_jets(LOC_RT, 2); }
        SuperCooledMyomer => m.x6_mut().scm = 1,
        Rifle => { gun(m, W::HeavyRifle); }
        ChemicalLaser => { gun(m, W::ClanChemicalMediumLaser); }
        OtherPlasmaRifle => { gun(m, W::LightPlasmaRifle); }
        MekBWeapons => { gun(m, W::ImprovedLRM15); }
        MekBPrimitivePpc => { gun(m, W::PrimitivePPC); }
        MekBPrototypes => { gun(m, W::PrototypeERLarge); }
        MekBTools => { gun(m, W::FluidGun); }
        MekBMovement => m.x6_mut().jump_booster = 2,
        ActuatorEnhancement => m.x6_mut().aes = (1 << LOC_LL) | (1 << LOC_RL),
        Talons => m.x6_mut().talon = [0, 1],
        RotaryAutocannon => { gun(m, W::RAC5); }
        StealthArmour => {
            m.has_ecm = true;
            m.has_stealth_armor = true;
            m.stealth_active = true;
            system(m, SYS_ECM | SYS_STEALTH);
        }
        SignatureSystem => void(m),
        RocketLauncher => { gun(m, W::RocketLauncher10); }
        OneShotLauncher => {
            let w = m.add_weapon(W::SRM4, LOC_LT, false).unwrap();
            m.x6_mut().mounts[w as usize].flags = MOUNT_ONE_SHOT;
        }
        MachineGunArray => {
            for wt in [W::MGArray, W::MachineGun, W::MachineGun] {
                let w = gun(m, wt);
                m.x6_mut().mounts[w].group = 1;
            }
        }
        Magshot => { gun(m, W::Magshot); }
        SilverBulletGauss => { gun(m, W::SilverBulletGauss); }
        SpecialStructure => m.x6_mut().structure_kind = 2,
        SpecialArmour => m.x6_mut().armor_kind = ARMOR_KIND_HARDENED,
        CoolantPod => { m.push_crit(LOC_RT, CritSlot::CoolantPod); m.x6_mut().cool_pods = 1; }
        RadicalHeatSinks => m.x6_mut().rhs = 1,
        PpcCapacitor => {
            let w = gun(m, W::PPC);
            m.x6_mut().mounts[w].flags = MOUNT_CAPACITOR;
            m.x6_mut().mounts[w].charge = 2;
        }
        LaserAms | Apds => {
            system(m, SYS_POINT_DEFENCE);
            m.x6_mut().pd[0] = PointDefence { kind: if item == Apds { 1 } else { 2 }, loc: LOC_CT as u8, ..Default::default() };
            if item == Apds { m.add_ammo(W::APDSAmmo, LOC_RT, 1); }
        }
        BombastLaser => { gun(m, W::BombastLaser); }
        TsempAndTaser => { gun(m, W::Tsemp); }
        ShortRangeEw => {
            m.has_ecm = true;
            m.has_bap = true;
            m.probe_in_suite = true;
            m.probe_range = 5;
            m.x6_mut().ecm_kind = bot_sim::mech::ECM_NOVA;
        }
        DroneControl => m.x6_mut().mek_c1 |= bot_sim::mek_c::DRONE,
        VehicleFlamerGun => { gun(m, W::VehicleFlamer); }
        LaserEnhancement => { gun(m, W::RiscHyperLaser); }
        RamPlate => m.push_crit(LOC_CT, CritSlot::RamPlate),
        MekMortar => { gun(m, W::ClanMortar4); }
        ImprovedAtm => { gun(m, W::IATM9); }
        RiscOverride => m.x6_mut().mek_c1 |= bot_sim::mek_c::OVERRIDE,
        LocalTurret => {
            let w = gun(m, W::MediumLaser);
            m.weapons[w].loc = LOC_LT as u8;
            m.push_crit(LOC_LT, CritSlot::ShoulderTurret);
            m.x6_mut().mounts[w].flags = MOUNT_QUAD_TURRET;
            bot_sim::mek_turrets::install(m).unwrap();
        }
        C3Sensors => { gun(m, W::C3RemoteSensor); }
        ExternalArmour => { m.push_crit(LOC_LT, bot_sim::mek_c::panel_slot(LOC_LT, 10)); m.x6_mut().mek_c1 |= bot_sim::mek_c::PLATES; },
        DonorSections => m.internal[LOC_LA] = 11,
        Patchwork => {
            m.x6_mut().armor_kind = ARMOR_KIND_REACTIVE;
            m.x6_mut().patchwork = 1 << LOC_LA;
        }
        InterfaceCockpit => m.cockpit = bot_sim::mech::COCKPIT_INTERFACE,
        MPod => { gun(m, W::MPod); }
        BlueShield => system(m, SYS_BLUE_SHIELD),
        Vibroblade => m.melee_weapon[1] = MeleeWeapon::VibroMedium,
        Shield => {
            let mut x = m.x6_mut();
            x.shield_size[0] = 2;
            x.shield_da[0] = 5;
            x.shield_dc[0] = 18;
            x.shield_raised = 1;
        }
        Narc | INarc => { gun(m, if item == Narc { W::NarcBeacon } else { W::INarcBeacon }); }
        Quad | QuadTurret => {
            m.x6_mut().entity_kind = QUAD;
            if item == QuadTurret { m.x6_mut().mounts[0].flags = MOUNT_QUAD_TURRET; }
        }
        HarJel => {
            m.push_crit(LOC_LT, CritSlot::HarJel);
            m.x6_mut().harjel[LOC_LT] = 3;
            m.armor[LOC_LT] -= 4;
            m.x6_mut().armor_hit_turn = 1 << LOC_LT;
        }
        Lance => {
            m.melee_weapon[1] = MeleeWeapon::Lance;
            m.push_crit(LOC_RA, CritSlot::Melee(1));
        }
        Spikes => {
            m.x6_mut().spikes = 1 << LOC_CT;
            m.push_crit(LOC_CT, CritSlot::Spikes(LOC_CT as u8));
        }
        ArmouredComponent => m.x6_mut().slot_armored[LOC_RT] = 1,
        SpecialMunition => {
            gun(m, W::SRM6);
            m.ammo[0].munition = Munition::Inferno;
            m.add_ammo(W::SRM6, LOC_RT, 1);
        }
    }
}

fn physical_menu(b: &Board, ms: &[Mech]) {
    let before = phase_history::project_physical(b, ms, 0, 0, &[]).unwrap();
    let pool = before.pool(b, ms);
    let turn = PhysicalTurn { board: b, units: ms, side: 0, round: 1, ready: &pool, before: &before, orders: &[], twists: &[] };
    let menu = turn.attacks(0);
    for (i, (d, n)) in menu.iter().enumerate() {
        assert!(turn.check(d).is_ok() && *n <= 12);
        assert!(!menu[..i].iter().any(|(other, _)| other == d));
    }
    if pool.contains(&0) {
        turn.check(&turn.hold(0)).unwrap();
        for d in bot_sim::melee6::options(b, &ms[0], &ms[1], 0, 1) {
            if turn.check(&d).is_ok() {
                assert!(menu.iter().any(|(offered, _)| *offered == d), "missing {d:?}");
            }
        }
    } else {
        assert!(menu.is_empty());
    }
}

fn compare(b: &Board, ms: &[Mech]) {
    use bot_sim::{ac6, alternating_turns, quad6, steps6::{self, Step}};
    let a = &ms[0];
    let moves = MoveTurn { board: b, units: ms, side: 0, round: 1, ready: &[0], turns: &[0, 1] }.moves(0);
    let mut full = vec![];
    movement::with_scratch(|s| movement::enumerate_moves_full(b, ms, 0, s, &mut full));
    for mv in moves.iter().chain(&full) {
        assert_eq!(mv.x6().unjam, ac6::may_unjam(a, mv));
        assert!(!crate::bridge::routes(b, ms, 0, mv).is_empty(), "no host route for {mv:?}");
    }
    for step in [Step::Start, Step::Movement, Step::Ranged, Step::Physical, Step::Heat, Step::End] {
        for q in steps6::questions(step, b.switches, a) {
            let options = q.options(a);
            assert!(steps6::best(step, b, ms, 0, q, &options) < options.len());
            for value in options {
                let mut copy = *a;
                q.set(&mut copy, value);
                assert_eq!(q.get(&copy), value);
            }
        }
    }
    physical_menu(b, ms);
    let mut sight = combat::PairSight::default();
    let ready = alternating_turns::fire_pool(ms, 0, &[]);
    let fire = FireTurn { board: b, units: ms, side: 0, round: 1, ready: &ready, declared: &[] };
    for &tw in quad6::twists(a) {
        for w in 0..a.num_weapons as usize {
            let tn = combat::weapon_to_hit_full_of(b, ms, 0, 1, w, tw, false, &mut sight);
            assert_eq!(tn, combat::weapon_to_hit_full(b, ms, 0, 1, w, tw, false));
            assert_eq!(fire.to_hit(0, 1, w, tw), tn.map(|x| x.0).filter(|&n| n <= 12));
            if ready.contains(&0) && fire.to_hit(0, 1, w, tw).is_some() {
                let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1 << w, ..WeaponDeclaration::hold(0) };
                d.set_posture(tw);
                fire.check(&d).unwrap();
            }
        }
    }
    let mut turned = ms.to_vec();
    turned[1].facing = (turned[1].facing + 1) % 6;
    turned[1].move_mode = MoveMode::Walk;
    assert!(crate::spatial_eval::same_output(b, ms, &turned));
    let mut warm = ms.to_vec();
    if ac6::jammed(a) != 0 {
        for w in 0..a.num_weapons as usize { warm[0].x6_mut().mounts[w].flags &= !MOUNT_JAMMED; }
    }
    let (hit, fresh) = crate::spatial_eval::approaches(b, &warm, ms);
    macro_rules! test_planner {
        ($p:ident) => {{
            let mut cfg = $p::PlannerConfig::default();
            cfg.fire_coord = true;
            let mut cold = $p::PlannerConfig::default();
            cold.fire_coord = true;
            cfg.memo.borrow_mut().enable(ms);
            for view in [ms, &turned[..], ms, ms] {
                let reference = bot::best_salvo_vs_target_full(b, view, 0, None, 1, None, 13, None);
                assert_eq!($p::salvo(&cfg, b, view), reference);
                assert_eq!(scored::salvo(b, view), reference);
                let orders = |config| {
                    let mut out = vec![];
                    $p::choose_planned_weapons(config, b, view, 0, None, &mut out);
                    out
                };
                let actual = orders(&cfg);
                assert_eq!(actual, orders(&cold));
                if ready.contains(&0) {
                    let turn = FireTurn { units: view, ..fire };
                    for d in &actual { turn.check(d).unwrap(); }
                }
            }
            if a.alive && !a.shutdown && bot_sim::los::fire_los(b, a, &ms[1]).has_los {
                assert!(cfg.memo.borrow().hit > 0);
            }
            if !a.is_immobile() {
                let pick = |config| $p::choose_planned_move(config, b, ms, 0, None, &mut Default::default());
                let mv = pick(&cfg);
                assert_eq!(mv, pick(&cold));
                assert!(moves.contains(&mv));
            }
        }};
    }
    test_planner!(plain);
    test_planner!(weighted);
    assert_eq!(hit, fresh, "spatial approach");
    if let Some(mv) = hit { assert!(moves.contains(&mv)); }
}

/// Seeded roster and board variants, both firing directions. Each warm cache sees consecutive
/// stationary and facing-only targets in addition to the movement planner's speculative poses.
#[test]
fn equipment_sweep() {
    let items = bot_sim::unit_file::ADMITTED;
    assert_eq!(items.len(), 48);
    let mut rng = bot_sim::rng::Rng::new(0x24_48);
    let mut failures = vec![];
    for &item in items {
        for case in ["dry", "water", "prone", "stuck", "leg", "jam", "shutdown"] {
            eprintln!("{item:?} {case}");
            let (mut b, mut ms) = pair();
            b.switches = bot_sim::equipment_switches::EquipmentSwitches::of(u32::MAX);
            let x = 2 + rng.gen_range(6) as i16;
            ms[0].pos = Coord::new(x, 6);
            let range = if matches!(case, "dry" | "jam" | "stuck" | "leg") { 1 } else { 1 + rng.gen_range(4) as i16 };
            ms[1].pos = Coord::new(x, 6 - range);
            ms[1].facing = 2 + rng.gen_range(3) as u8;
            equip(&mut ms[0], item);
            gun(&mut ms[1], WeaponType::StreakSRM6);
            if item == Item::QuadTurret { ms[0].facing = 3; }
            match case {
                "water" => for y in ms[1].pos.y..=6 { b.get_mut(Coord::new(x, y)).water = 2; },
                "prone" => { ms[0].prone = true; if ms[0].is_quad() { ms[0].x6_mut().front_leg[0].hip = 1; } }
                "stuck" => ms[0].stuck = true,
                "leg" => combat::destroy_location(&mut ms[0], LOC_LL),
                "jam" => {
                    let w = if item == Item::RotaryAutocannon { 1 } else { gun(&mut ms[0], WeaponType::RAC2) };
                    ms[0].x6_mut().mounts[w].flags |= MOUNT_JAMMED;
                }
                "shutdown" => ms[0].shutdown = true,
                _ => {}
            }
            for reverse in [false, true] {
                if reverse {
                    ms.swap(0, 1);
                    ms[0].team = 0;
                    ms[1].team = 1;
                }
                if std::panic::catch_unwind(|| compare(&b, &ms)).is_err() {
                    failures.push((item, case, reverse));
                }
            }
        }
    }
    assert!(failures.is_empty(), "item, case, reverse: {failures:?}");
}

/// Core pp.102, 192. Turning can warm the target without increasing its TMM.
/// The value of an Inferno hit depends on that heat, as plasma does.
#[test]
fn admit5_inferno_cache() {
    let (b, mut ms) = pair();
    gun(&mut ms[0], WeaponType::SRM6);
    ms[0].ammo[0].munition = Munition::Inferno;
    let mut warmer = ms;
    warmer[1].movement_heat = 2;
    warmer[1].move_mode = MoveMode::Run;
    assert_ne!(scored::salvo(&b, &ms), scored::salvo(&b, &warmer));
    macro_rules! check {
        ($p:ident) => {{
            let cfg = $p::PlannerConfig::default();
            cfg.memo.borrow_mut().enable(&ms);
            $p::salvo(&cfg, &b, &ms);
            assert_eq!($p::salvo(&cfg, &b, &warmer), scored::salvo(&b, &warmer));
        }};
    }
    check!(plain);
    check!(weighted);
}

/// Core pp.72, 191-193. Prefer the effective load over the first bin. Never replace a named choice.
#[test]
fn admit5_bots_price_the_load() {
    for (wt, first, other) in [(WeaponType::AC10, Munition::Standard, Munition::Precision),
                               (WeaponType::SRM6, Munition::Inferno, Munition::Standard)] {
        let (b, mut ms) = pair();
        let w = gun(&mut ms[0], wt);
        ms[0].add_ammo(wt, LOC_LT, 1);
        ms[0].ammo[0].munition = first;
        ms[0].ammo[0].shots = 1;
        ms[0].ammo[1].munition = other;
        ms[1].move_mode = MoveMode::Run;
        ms[1].hexes_moved = 5;
        let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1 << w, ..WeaponDeclaration::hold(0) };
        let mut named = d;
        named.bin[w] = 0;
        bot::free_arms_for_physical(&b, &ms, &mut d);
        bot::free_arms_for_physical(&b, &ms, &mut named);
        assert_eq!(named.bin[w], 0);
        let d = phase_history::fit_ammo(&b, &ms, d);
        assert_eq!(d.bin[w], 1, "{wt:?}");
        phase_history::check_volley(&ms[0], &d, &[]).unwrap();
    }
}
