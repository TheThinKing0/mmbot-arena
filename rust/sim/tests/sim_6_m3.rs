//! M3: inferno, acid and semi-guided missiles (Core pp.66, 70, 103, 107, 123, 192-193; E29, E30).
use bot_sim::combat::{self, WeaponDeclaration, BIN_AUTO};
use bot_sim::ecm6::EcmFlags;
use bot_sim::equipment_switches::{EquipmentSwitches, MUNITIONS};
use bot_sim::fire6::{self, Shot};
use bot_sim::fire_smoke::{self, HexAttack};
use bot_sim::hex::{Board, Coord};
use bot_sim::los::{self, Arc};
use bot_sim::mech::*;
use bot_sim::{movement, munition6};
use bot_sim::rng::Rng;
use bot_sim::x6::HexAttackX6;

const ON: EquipmentSwitches = EquipmentSwitches::of(MUNITIONS);
/// A friend of the shooter has hit the target with TAG.
const TAGGED: EcmFlags = EcmFlags(16);
const HEAD: &str = "chassis:Test\nmodel:T-1\nConfig:Biped\ntechbase:Inner Sphere\nmass:50\nengine:200 Fusion Engine\nstructure:IS Standard\n\
myomer:Standard\nheat sinks:10 Single\nwalk mp:4\njump mp:0\narmor:Standard(Inner Sphere)\nLA armor:5\nRA armor:5\nLT armor:5\n\
RT armor:5\nCT armor:5\nHD armor:9\nLL armor:5\nRL armor:5\nRTL armor:2\nRTR armor:2\nRTC armor:2\nweapons:0\n";

fn design(tech: &str, items: &[(usize, &[&str])]) -> String {
    let mut t = HEAD.replace("techbase:Inner Sphere", &format!("techbase:{tech}"));
    for (name, loc) in [("Left Arm", LOC_LA), ("Right Arm", LOC_RA), ("Left Torso", LOC_LT), ("Right Torso", LOC_RT),
        ("Center Torso", LOC_CT), ("Head", LOC_HD), ("Left Leg", LOC_LL), ("Right Leg", LOC_RL)] {
        t += &format!("\n{name}:\n");
        let fixed: &[&str] = match loc {
            LOC_LA | LOC_RA => &["Shoulder", "Upper Arm Actuator"],
            LOC_CT => &["Fusion Engine", "Fusion Engine", "Fusion Engine", "Gyro", "Gyro", "Gyro", "Gyro", "Fusion Engine",
                "Fusion Engine", "Fusion Engine"],
            LOC_HD => &["Life Support", "Sensors", "Cockpit", "-Empty-", "Sensors", "Life Support"],
            LOC_LL | LOC_RL => &["Hip", "Upper Leg Actuator", "Lower Leg Actuator", "Foot Actuator"],
            _ => &[],
        };
        for s in fixed.iter().chain(items.iter().filter(|i| i.0 == loc).flat_map(|i| i.1)) {
            t += &format!("{s}\n");
        }
    }
    t
}
fn srm(munition: &str) -> Mech {
    let text = design("Inner Sphere", &[(LOC_RT, &["ISSRM6"; 2]), (LOC_LT, &["IS Ammo SRM-6"])]);
    munition6::parse(ON, &text, &format!("LT.0={munition}"), 0, 0).unwrap()
}
fn lrm() -> Mech {
    let text = design("Inner Sphere", &[(LOC_RT, &["ISLRM15"; 3]), (LOC_LT, &["IS Ammo LRM-15"])]);
    munition6::parse(ON, &text, "LT.0=semi-guided", 0, 0).unwrap()
}
fn target() -> Mech {
    let mut m = munition6::parse(ON, &design("Inner Sphere", &[]), "", 1, 1).unwrap();
    (m.armor, m.max_armor) = ([30; 11], [30; 11]);
    m
}
fn loaded(m: &Mech) -> Shot {
    fire6::altered(m, 0, BIN_AUTO).unwrap()
}
fn field(mut a: Mech, mut b: Mech, dist: i16) -> (Board, Vec<Mech>) {
    (a.pos, a.facing) = (Coord::new(4, 35), 0);
    (b.pos, b.facing) = (Coord::new(4, 35 - dist), 3);
    let mut ms = vec![a, b];
    combat::begin_round(&mut ms);
    (Board::new_flat(16, 40), ms)
}
fn shoot() -> WeaponDeclaration {
    WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) }
}
fn heat_phase(m: Mech, rng: &mut Rng) -> Mech {
    let mut ms = [m];
    combat::resolve_heat_phase(&Board::new_flat(8, 8), &mut ms, rng);
    ms[0]
}

#[test]
fn inferno_hits_are_heat_only() {
    let mut most = 0;
    for seed in 0..300 {
        let (mut b, mut ms) = field(srm("inferno"), target(), 3);
        combat::resolve_weapon_phase(&mut b, &mut ms, &[shoot()], &mut Rng::new(seed));
        assert_eq!((ms[0].total_damage_dealt, ms[1].armor), (0, [30; 11]));
        assert_eq!(ms[1].outside_heat % 2, 0);
        most = most.max(ms[1].outside_heat);
    }
    assert_eq!(most, 12);
    let mut hot = target();
    hot.outside_heat = 26;
    hot.active_heat_sinks = 0;
    assert_eq!(heat_phase(hot, &mut Rng::new(1)).heat, 15, "p.103");
}

#[test]
fn cover_and_heat_dissipating_armour_take_the_heat() {
    let (mut open, mut covered) = (0u32, 0u32);
    for seed in 0..500 {
        let burnt = |mut t: Mech, cover: bool| {
            munition6::burn(&Board::new_flat(1, 1), &mut t, 1, cover, Arc::Front, &mut Rng::new(seed));
            u32::from(t.outside_heat)
        };
        open += burnt(target(), false);
        covered += burnt(target(), true);
        let mut t = target();
        t.x6_mut().armor_kind = ARMOR_KIND_HEAT_DISSIPATING;
        assert_eq!(burnt(t, false), 0);
        t.armor = [0; 11];
        assert_eq!(burnt(t, false), 2, "no armour left");
    }
    assert_eq!(open, 1000);
    assert!(covered > 600 && covered < 900, "legs are 8 in 36: {covered}");
}

#[test]
fn four_missiles_light_a_hex() {
    let h = Coord::new(2, 2);
    munition6::clear_hexes();
    munition6::strike_hex(h, 3);
    assert!(munition6::hexes_lit().is_empty());
    munition6::strike_hex(h, 3);
    munition6::strike_hex(h, 1);
    munition6::strike_hex(Coord::new(3, 2), 2);
    assert_eq!(munition6::hexes_lit(), [h]);
    assert!(munition6::hexes_lit().is_empty(), "counted for one phase");
}

#[test]
fn avoid_numbers() {
    for (heat, tn) in [(9, None), (10, Some(4)), (13, Some(4)), (14, Some(6)), (18, Some(6)), (19, Some(8)), (23, Some(10)), (28, Some(12)), (40, Some(12))] {
        assert_eq!(munition6::inferno_tn(heat), tn, "{heat}");
    }
}

#[test]
fn an_inferno_bin_explodes_with_damage_and_heat() {
    let m = srm("inferno");
    assert_eq!((u32::from(m.ammo[0].shots) * fire6::explosion_per_shot(&m.ammo[0]), munition6::bin_heat(&m.ammo[0])), (180, 30));
    let mut b = m.ammo[0];
    (b.wtype, b.shots) = (WeaponType::SRM2, 4);
    assert_eq!((4 * fire6::explosion_per_shot(&b), munition6::bin_heat(&b)), (16, 16));
    b.shots = 1;
    assert_eq!(munition6::bin_heat(&b), 4);
    assert_eq!(munition6::bin_heat(&srm("standard").ammo[0]), 0);
}

/// A unit at this heat whose sinks are gone, so that the Heat Phase leaves its heat.
fn at_heat(munition: &str, heat: i16, shots: u16) -> Mech {
    let mut m = srm(munition);
    (m.heat, m.active_heat_sinks, m.ammo[0].shots) = (heat, 0, shots);
    m
}

#[test]
fn inferno_rolls_beside_the_ordinary_one() {
    for seed in 0..300 {
        // Heat 12: the inferno roll alone, 4 or more avoids it.
        let after = heat_phase(at_heat("inferno", 12, 1), &mut Rng::new(seed));
        assert_eq!(after.ammo[0].destroyed, Rng::new(seed).roll_2d6() < 4);
        let after = heat_phase(at_heat("standard", 12, 1), &mut Rng::new(seed));
        assert!(!after.ammo[0].destroyed);
    }
}

#[test]
fn heat_of_the_explosion_acts_at_once() {
    let mut seen = 0;
    for seed in 0..600 {
        let after = heat_phase(at_heat("inferno", 12, 2), &mut Rng::new(seed));
        if after.ammo[0].destroyed && after.alive {
            // 2 shots of 6 missiles: 24 points.
            assert_eq!((after.heat, after.shutdown), (36, true));
            seen += 1;
        } else if after.alive {
            assert_eq!(after.heat, 12);
        }
    }
    assert!(seen > 0);
}

/// A bin that explodes outside the Heat Phase: its heat waits for that phase, whatever the unit's movement heat becomes (Core pp.102,
/// 192). Two rounds are 24 points; ten sinks take 10.
#[test]
fn heat_of_an_earlier_explosion_waits_for_the_heat_phase() {
    let mut b = Board::new_flat(16, 40);
    let tough = |engine: EngineType| {
        let mut m = srm("inferno");
        (m.engine_type, m.ammo[0].shots, m.pos, m.facing) = (engine, 2, Coord::new(4, 35), 0);
        // The 24 points of damage stay in the bin's location.
        (m.internal[LOC_LT], m.max_internal[LOC_LT]) = (100, 100);
        m
    };
    // The damage may hit slots: only the explosion itself is looked at.
    let blow = |m: &mut Mech| {
        let (sinks, engine) = (m.active_heat_sinks, m.engine_hits);
        combat::trigger_ammo_explosion(&b, m, 0, false, &mut Rng::new(1));
        (m.active_heat_sinks, m.engine_hits) = (sinks, engine);
        assert_eq!((m.alive, m.x6().bin_heat), (true, 24));
    };
    let end = |ms: &mut Vec<Mech>| {
        combat::resolve_end_phase(&b, ms, &mut Rng::new(1));
        assert_eq!((ms[0].x6().bin_heat, ms[0].movement_heat), (0, 0), "counted once");
        ms[0].heat
    };
    for (engine, standing, running) in [(EngineType::Standard, 0, 2), (EngineType::XXL, 2, 6)] {
        // In the Ranged Attack Phase, on a unit that did not move.
        let mut ms = vec![tough(engine)];
        blow(&mut ms[0]);
        assert_eq!(end(&mut ms), 24 + standing - 10, "{engine:?}, standing");
        // Before the unit's own move, which sets its movement heat.
        let mut ms = vec![tough(engine)];
        blow(&mut ms[0]);
        ms[0].damage_taken_this_phase = 0; // the roll for 20 points after the last move (p.110) is not looked at
        let mut moves = vec![];
        movement::enumerate_moves(&b, &ms, 0, &mut movement::MoveScratch::default(), &mut moves);
        let run = *moves.iter().find(|c| c.mode == MoveMode::Run && c.hexes_moved == 5).unwrap();
        combat::apply_move(&mut b.clone(), &mut ms, 0, run, &mut Rng::new(1));
        assert_eq!((ms[0].x6().bin_heat, i16::from(ms[0].movement_heat)), (24, running));
        assert_eq!(end(&mut ms), 24 + running - 10, "{engine:?}, running");
        assert_eq!(ms[0].x6().bin_heat, 0);
    }
}

#[test]
fn acid_missiles() {
    let s = loaded(&srm("acid"));
    let t = target();
    assert_eq!(s.cluster_mod(&t, false, EcmFlags::NONE), -1);
    let group = |t: &Mech| munition6::missile_damage(Some(&s), t, LOC_CT, false, 2);
    assert_eq!(group(&t), 2);
    for kind in [ARMOR_KIND_BALLISTIC_REINFORCED, ARMOR_KIND_FERRO_LAMELLOR, ARMOR_KIND_REFLECTIVE, ARMOR_KIND_REACTIVE] {
        let mut t = t;
        t.x6_mut().armor_kind = kind;
        for (pips, want) in [(10, 3), (3, 3), (2, 2), (0, 2)] {
            t.armor[LOC_CT] = pips;
            assert_eq!(group(&t), want);
        }
    }
    let mut hard = t;
    hard.x6_mut().armor_kind = ARMOR_KIND_HARDENED;
    assert_eq!(group(&hard), 2);
}

/// Direct fire. A Level 1 hill gives cover that the missiles ignore; water keeps its own.
#[test]
fn semi_guided_direct() {
    for (tagged, woods, water, hill, want, modifier) in [(false, 0, 0, 0, (4, false), -1), (true, 0, 0, 0, (4, false), 2), (true, 2, 0, 0, (4, false), 2),
        (false, 2, 0, 0, (6, false), -1), (true, 0, 1, 0, (4, true), 2), (false, 0, 0, 1, (5, true), -1), (true, 0, 0, 1, (4, false), 2)] {
        let (mut b, mut ms) = field(lrm(), target(), 7);
        let h = b.get_mut(Coord::new(4, 28));
        (h.woods, h.water) = (woods, water);
        b.get_mut(Coord::new(4, 29)).elevation = hill;
        let mut friend = target();
        (friend.id, friend.team, friend.pos) = (2, 0, Coord::new(12, 35));
        friend.tagged = tagged.then_some(1);
        ms.push(friend);
        let (tn, cover, indirect) = combat::weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap();
        assert_eq!(((tn, cover), indirect), (want, false), "tagged {tagged}, woods {woods}, water {water}, hill {hill}");
        let flags = bot_sim::ecm6::pair(&b, &ms, &ms[0], &ms[1]);
        assert_eq!((flags.tagged(), flags.any()), (tagged, false));
        assert_eq!(loaded(&ms[0]).cluster_mod(&ms[1], false, flags), modifier);
    }
}

/// Core p.193: the cover of being inside a building stays, and its +2 (p.136) is a terrain modifier, which falls by 2.
#[test]
fn semi_guided_at_a_target_in_a_building() {
    use bot_sim::bld6::{HEAVY, INSIDE};
    for (levels, cover) in [(1, true), (2, false)] {
        for (tagged, want) in [(false, 4 + i32::from(levels)), (true, 4)] {
            let (mut b, mut ms) = field(lrm(), target(), 7);
            *b.bld_mut(ms[1].pos) = Bld { class: HEAVY, levels, ..Default::default() };
            ms[1].x6_mut().stand = INSIDE;
            let mut friend = target();
            (friend.id, friend.team, friend.pos) = (2, 0, Coord::new(12, 35));
            friend.tagged = tagged.then_some(1);
            ms.push(friend);
            assert_eq!(combat::weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false), Some((want, cover, false)), "{levels} levels, tagged {tagged}");
        }
    }
}

/// Core p.136: a unit inside a burning building has no modifier for its smoke, so a probe takes nothing off; one on the roof has.
#[test]
fn a_probe_at_a_burning_building() {
    use bot_sim::bld6::{HEAVY, INSIDE, ROOF};
    let tn = |stand: u8, probe: bool| {
        let (mut b, mut ms) = field(lrm(), target(), 7);
        b.get_mut(ms[1].pos).fire = bot_sim::hex::FIRE_OLD;
        fire_smoke::set_haze(b.get_mut(ms[1].pos));
        *b.bld_mut(ms[1].pos) = Bld { class: HEAVY, levels: 3, ..Default::default() };
        ms[1].x6_mut().stand = stand;
        if probe {
            (ms[0].has_bap, ms[0].probe_range) = (true, bot_sim::probe::BLOODHOUND);
        }
        combat::weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap().0
    };
    assert_eq!([tn(INSIDE, false), tn(INSIDE, true)], [6, 6]);
    assert_eq!([tn(ROOF, false), tn(ROOF, true)], [5, 4]);
}

/// Smoke that the shooter's probe ignores is not taken off a second time: the terrain modifier ends at 0, not below (Core pp.124, 193).
#[test]
fn semi_guided_through_smoke_with_a_probe() {
    let tn = |smoke: u8, woods: u8, probe: bool, tagged: bool| {
        let (mut b, mut ms) = field(lrm(), target(), 7);
        let h = b.get_mut(Coord::new(4, 28));
        (h.smoke, h.woods) = (smoke, woods);
        fire_smoke::set_haze(h);
        if probe {
            (ms[0].has_bap, ms[0].probe_range) = (true, bot_sim::probe::BLOODHOUND);
        }
        let mut friend = target();
        (friend.id, friend.team, friend.pos) = (2, 0, Coord::new(12, 35));
        friend.tagged = tagged.then_some(1);
        ms.push(friend);
        combat::weapon_to_hit_full(&b, &ms, 0, 1, 0, 0, false).unwrap().0
    };
    let clear = tn(0, 0, false, false);
    for smoke in [1, 2] {
        assert_eq!(tn(smoke, 0, false, false), clear + i32::from(smoke), "smoke {smoke}");
        for (probe, tagged) in [(true, false), (false, true), (true, true)] {
            assert_eq!(tn(smoke, 0, probe, tagged), clear, "smoke {smoke}, probe {probe}, tagged {tagged}");
        }
    }
    // Light woods under the smoke stay for the probe and go for the missiles.
    assert_eq!([(true, false), (true, true)].map(|(probe, tagged)| tn(1, 1, probe, tagged)), [clear + 1, clear]);
}

/// The other side's TAG helps nobody else.
#[test]
fn a_foreign_tag_guides_nothing() {
    let (b, mut ms) = field(lrm(), target(), 7);
    let mut foe = target();
    (foe.id, foe.team, foe.tagged) = (2, 1, Some(1));
    ms.push(foe);
    assert!(!bot_sim::ecm6::pair(&b, &ms, &ms[0], &ms[1]).tagged());
}

#[test]
fn semi_guided_indirect() {
    let s = loaded(&lrm());
    let b = Board::new_flat(8, 8);
    let mut t = target();
    t.pos = Coord::new(2, 2);
    let los = los::compute_los(&b, Coord::new(2, 6), false, t.pos, false);
    let terrain = |s: &Shot, cover: bool, ecm: EcmFlags| munition6::guided_terrain(s, &b, &t, &los, 4, 0, cover, true, ecm);
    assert_eq!(terrain(&s, false, EcmFlags::NONE), (4, false));
    assert_eq!(terrain(&s, false, TAGGED), (1, false), "only the +1 of indirect fire");
    assert_eq!((s.cluster_mod(&t, true, TAGGED), s.cluster_mod(&t, true, EcmFlags::NONE)), (0, -1));
    assert_eq!(terrain(&fire6::shot(&lrm(), 0, Munition::Standard), true, TAGGED), (4, true));
}

#[test]
fn bots_weigh_heat_against_damage() {
    let (a, mut t) = (srm("inferno"), target());
    let worth = |t: &Mech, munition| fire6::shot(&a, 0, munition).on_hit(t, false, EcmFlags::NONE);
    assert!(worth(&t, Munition::Inferno) < worth(&t, Munition::Standard), "a cool target");
    assert!(worth(&t, Munition::Inferno) > 0.0);
    t.outside_heat = 15;
    assert_eq!(worth(&t, Munition::Inferno), 0.0, "no room under the cap");
    t.weather.extreme = 3;
    t.weather.cooling = -6;
    t.outside_heat = 9;
    assert_eq!(worth(&t, Munition::Inferno), 0.0, "six points of climate");
    t.outside_heat = 4;
    assert!(worth(&t, Munition::Inferno) > 0.0);
    let mut board = Board::new_flat(8, 8);
    t.pos = Coord::new(2, 2);
    board.get_mut(t.pos).fire = bot_sim::hex::FIRE_OLD;
    assert_eq!(fire6::on_hit(&board, &a, &t, 0, 0, false, EcmFlags::NONE), Some(0.0));
    assert_eq!(munition6::heat_cap(&a, 13), 9);
    assert_eq!(munition6::heat_cap(&srm("standard"), 13), 13);
}

fn at_hex(hex: Coord, x6: HexAttackX6) -> HexAttack {
    HexAttack { attacker: 0, w_idx: 0, hex, secondary: false, twist: 0, x6 }
}

#[test]
fn inferno_missiles_at_a_hex() {
    let mut lit = 0;
    for seed in 0..300 {
        let (mut b, mut ms) = field(srm("inferno"), target(), 9);
        let hex = Coord::new(4, 32);
        b.get_mut(hex).woods = 1;
        let snapshot = ms.clone();
        fire_smoke::begin_phase();
        let mut rng = Rng::new(seed);
        fire_smoke::resolve_with_spots(&b, &snapshot, &mut ms, &[at_hex(hex, Default::default())], &mut rng, None);
        let mut want = Rng::new(seed);
        // Short range at an immobile target, 4 - 4: every shot hits.
        want.roll_2d6();
        let four = cluster_hits(6, want.roll_2d6().into()) >= 4;
        assert_eq!(!fire_smoke::end_ranged_phase(&mut b).is_empty(), four);
        assert_eq!((ms[0].ammo[0].shots, ms[0].weapon_heat_this_turn), (14, 4));
        lit += u32::from(four);
    }
    assert!(lit > 100 && lit < 300, "{lit}");
    // Standard missiles light nothing.
    assert!(!munition6::burns_hex(&srm("standard"), &at_hex(Coord::new(4, 32), Default::default())));
}

#[test]
fn bots_light_the_hex_of_an_enemy_that_stays() {
    let (mut b, mut ms) = field(srm("inferno"), target(), 3);
    let choose = |b: &Board, ms: &[Mech]| munition6::choose_hex(b, ms, &shoot(), &[], false);
    ms[1].shutdown = true;
    assert!(choose(&b, &ms).is_none(), "nothing to burn");
    b.get_mut(ms[1].pos).woods = 1;
    let (rest, shots) = choose(&b, &ms).expect("15 points of heat over three turns");
    assert_eq!((rest.weapon_mask, shots.len(), shots[0].hex), (0, 1, ms[1].pos));
    ms[1].shutdown = false;
    assert!(choose(&b, &ms).is_none(), "it will walk out");
}

/// Core p.192 E29. Only cover or heat-dissipating armour needs location dice.
#[test]
fn review_inferno_dice() {
    for (cover, armour) in [(false, false), (true, false), (false, true)] {
        let mut t = target();
        if armour { t.x6_mut().armor_kind = ARMOR_KIND_HEAT_DISSIPATING; }
        let (mut rng, mut expected) = (Rng::new(19), Rng::new(19));
        munition6::burn(&Board::new_flat(1, 1), &mut t, 4, cover, Arc::Front, &mut rng);
        if cover || armour {
            for _ in 0..4 { combat::roll_hit_location(Arc::Front, &mut expected); }
        } else {
            assert_eq!(t.outside_heat, 8);
        }
        assert_eq!(rng.next_u64(), expected.next_u64());
    }
}
