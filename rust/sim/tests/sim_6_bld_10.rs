//! U10: fire in buildings, quads in and behind them (Core pp.102, 123-124, 135-136, 189, 192, 239).
use bot_sim::bld6::{BRIDGE, CASTLE_BRIAN, CIVILIAN, DECK, GROUND, HEAVY, INSIDE, LIGHT, MEDIUM, ROOF, UNDER, WALL};
use bot_sim::bldburn6::{self, heat_needed, Blaze, Heat};
use bot_sim::combat::WeaponDeclaration;
use bot_sim::bldfire6::{self, Ledger, AT_BRIDGE, AT_BUILDING, AT_GROUND};
use bot_sim::fire_smoke::{self, HexAttack};
use bot_sim::hex::{Board, Coord, Hex, FIRE_NEW, FIRE_OLD};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::x6::{Bld, HexAttackX6, Site, QUAD};
use bot_sim::{attack_rules, bldcalc6, bldfall6, fire6, game_rules, move_rules, phase_history};

const HERE: Coord = Coord { x: 2, y: 2 };

fn on<T>(f: impl FnOnce() -> T) -> T {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    f()
}

fn board(class: u8, kind: u8, levels: u8) -> Board {
    let mut b = Board::new_flat(6, 8);
    *b.bld_mut(HERE) = Bld { class, kind, levels, ..Default::default() };
    b
}

fn unit(id: u8, team: u8, at: Coord, facing: u8, stand: u8, weapons: &[WeaponType]) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "Fire", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
    (m.pos, m.facing) = (at, facing);
    m.x6_mut().stand = stand;
    for &w in weapons {
        m.add_weapon(w, LOC_RT, false).unwrap();
    }
    m
}

/// Next to the building, south of it.
fn south(id: u8, weapons: &[WeaponType]) -> Mech {
    unit(id, 0, HERE.neighbor(3), 0, GROUND, weapons)
}

fn load(m: &mut Mech, w: WeaponType, munition: Munition) {
    m.ammo[m.num_ammo as usize] = AmmoBin { wtype: w, loc: LOC_LT as u8, shots: 10, destroyed: false, munition };
    m.num_ammo += 1;
}

fn shot(attacker: usize, w_idx: usize, kind: u8) -> HexAttack {
    HexAttack { attacker, w_idx, hex: HERE, secondary: false, twist: 0, x6: HexAttackX6 { kind, ..Default::default() } }
}

/// Every weapon of every unit hits the structure; then the end of the phase. The hexes lit.
fn phase(b: &mut Board, units: &mut Vec<Mech>, kind: u8, rng: &mut Rng) -> Vec<Coord> {
    fire_smoke::begin_phase();
    let mut ledger = Ledger::default();
    let before = units.clone();
    for i in 0..units.len() {
        for w in 0..units[i].num_weapons as usize {
            bldfire6::shoot(&mut units[i], &before[i], &shot(i, w, kind), 2, &mut ledger, rng);
        }
        ledger.finish(b, i, rng);
    }
    bldburn6::note(&ledger);
    bldfall6::end_attack_phase(b, units, |_| 0, rng);
    fire_smoke::end_ranged_phase(b)
}

/// The hex of a structure, its ground at `elevation` and under `water` levels of water.
fn site(b: Bld, elevation: i8, water: u8) -> Site {
    Site { bld: b, ..Site::bare(Hex { elevation, water, ..Default::default() }) }
}

#[test]
fn heat_by_class_and_levels() {
    let need = |class, kind, levels| heat_needed(site(Bld { class, kind, levels, ..Default::default() }, 3, 0));
    assert_eq!((need(MEDIUM, 0, 1), need(MEDIUM, 0, 5), need(CASTLE_BRIAN, 0, 2)), (Some(2), Some(10), Some(10)), "p.136");
    assert_eq!((need(CIVILIAN, 0, 3), need(HEAVY, WALL, 2)), (None, Some(6)));
}

/// Owner, 22 Dec (F-R1): a bridge burns as any building, by its levels above the ground under it.
#[test]
fn heat_of_a_bridge() {
    let need = |class, deck, water| heat_needed(site(Bld { class, kind: BRIDGE, deck, ..Default::default() }, 1, water));
    assert_eq!((need(MEDIUM, 1, 0), need(MEDIUM, 3, 0), need(HEAVY, 2, 0)), (Some(2), Some(6), Some(6)));
    assert_eq!((need(MEDIUM, 0, 1), need(MEDIUM, 1, 2)), (Some(2), Some(2)), "over water: from the surface (p.47), at least 1");
    assert_eq!(need(MEDIUM, 3, 2), Some(6), "the depth does not count");
    assert_eq!(need(LIGHT, 0, 0), Some(1), "a deck on the ice");
    assert_eq!(need(CIVILIAN, 3, 0), None);
}

/// A bridge over the hex, two levels up.
fn bridge(class: u8) -> Board {
    let mut b = board(class, BRIDGE, 0);
    b.bld_mut(HERE).deck = 2;
    b
}

#[test]
fn a_bridge_burns() {
    on(|| {
        // 4 heat needed, 2 a flamer.
        for (flamers, lit) in [(1, false), (2, true)] {
            let mut b = bridge(MEDIUM);
            let hexes = phase(&mut b, &mut vec![south(0, &[WeaponType::Flamer; 2][..flamers])], AT_BRIDGE, &mut Rng::new(1));
            assert_eq!(hexes, if lit { vec![HERE] } else { vec![] });
            // p.136: on the deck and under it, in the turn it starts.
            for stand in [DECK, UNDER] {
                assert_eq!(fire_smoke::heat_phase_outside(&b, &mut unit(0, 0, HERE, 0, stand, &[])), if lit { 5 } else { 0 });
            }
        }
    });
}

#[test]
fn heat_brings_a_civilian_bridge_down() {
    on(|| {
        let mut b = bridge(CIVILIAN);
        b.spans_mut().push(bot_sim::x6::Span { original: vec![HERE], destroyed: vec![] });
        assert!(phase(&mut b, &mut vec![south(0, &[WeaponType::Flamer])], AT_BRIDGE, &mut Rng::new(1)).is_empty());
        assert_eq!((b.bld(HERE).class, b.get(HERE).fire), (0, 0), "p.136");
    });
}

/// p.136, Mixed Hexes: woods under a bridge burn only with the bridge.
#[test]
fn woods_under_a_bridge_burn_with_it() {
    on(|| {
        let mut b = bridge(MEDIUM);
        b.get_mut(HERE).woods = 1;
        assert!(!fire_smoke::lightable(&b, HERE));
        let m = south(0, &[WeaponType::Flamer]);
        assert_eq!(bldfire6::attack_to_hit(&b, &m, &shot(0, 0, AT_GROUND)), None);
        assert!(bldfire6::attack_to_hit(&b, &m, &shot(0, 0, AT_BRIDGE)).is_some());
        *b.bld_mut(HERE) = Bld::default();
        assert!(fire_smoke::lightable(&b, HERE));
        assert!(bldfire6::attack_to_hit(&b, &m, &shot(0, 0, AT_GROUND)).is_some());
    });
}

#[test]
fn heat_adds_up_over_attackers_and_not_over_phases() {
    on(|| {
        let flamers = [WeaponType::Flamer; 2];
        for (attackers, lit) in [(1, false), (2, true)] {
            let mut b = board(MEDIUM, 0, 3);
            let mut u: Vec<Mech> = (0..attackers).map(|i| south(i, &flamers)).collect();
            assert_eq!(phase(&mut b, &mut u, AT_BUILDING, &mut Rng::new(3)), if lit { vec![HERE] } else { vec![] }, "4 heat each, 6 needed");
            assert_eq!(b.get(HERE).fire, if lit { FIRE_NEW } else { 0 });
        }
        let mut b = board(MEDIUM, 0, 3);
        for _ in 0..2 {
            assert!(phase(&mut b, &mut vec![south(0, &flamers)], AT_BUILDING, &mut Rng::new(3)).is_empty());
        }
    });
}

#[test]
fn inferno_missiles_heat_and_do_no_damage() {
    on(|| {
        let mut b = board(LIGHT, 0, 4);
        let mut m = south(0, &[WeaponType::SRM6]);
        load(&mut m, WeaponType::SRM6, Munition::Inferno);
        let mut ledger = Ledger::default();
        let mut one = m;
        bldfire6::shoot(&mut one, &m, &shot(0, 0, AT_BUILDING), 2, &mut ledger, &mut Rng::new(1));
        assert_eq!((ledger.points(0, HERE), ledger.heated(), one.ammo[0].shots), (0, &[(HERE, 12)][..], 9));
        assert_eq!(phase(&mut b, &mut vec![m], AT_BUILDING, &mut Rng::new(1)), [HERE], "12 heat, 4 needed");
        assert_eq!(b.bld(HERE).class, LIGHT);
    });
}

fn heat(w: WeaponType) -> Heat {
    bldburn6::effect(&south(0, &[w]), 0, &HexAttackX6::default(), 1, 1).1
}

/// pp.61, 72: which ammunition is fired is the player's choice.
#[test]
fn inferno_is_a_named_choice() {
    on(|| {
        let two = |launchers: &[WeaponType], inferno: u16| {
            let mut m = south(0, launchers);
            load(&mut m, WeaponType::SRM6, Munition::Standard);
            load(&mut m, WeaponType::SRM6, Munition::Inferno);
            m.ammo[1].shots = inferno;
            m
        };
        let check = |m: &Mech, a: &[HexAttack]| phase_history::check_volley(m, &WeaponDeclaration::hold(0), a);
        let m = two(&[WeaponType::SRM6], 10);
        let named = bldburn6::by_munition(&m, shot(0, 0, AT_BUILDING));
        assert_eq!(named.iter().map(|a| fire6::munition(&m, 0, a.x6().bin - 1)).collect::<Vec<_>>(), [Munition::Standard, Munition::Inferno]);
        for (k, points, heated) in [(0, 12, 0), (1, 0, 12)] {
            check(&m, &named[k..=k]).unwrap();
            let mut one = m;
            let mut ledger = Ledger::default();
            bldfire6::shoot(&mut one, &m, &named[k], 2, &mut ledger, &mut Rng::new(1));
            assert_eq!((ledger.points(0, HERE), ledger.heated().iter().map(|h| h.1).sum::<u32>()), (points, heated));
            assert_eq!(one.ammo[k].shots, 9);
        }
        assert!(check(&two(&[WeaponType::SRM6], 0), &named[1..]).is_err(), "no round of it is left");
        // Two launchers, one round of inferno.
        let m = two(&[WeaponType::SRM6; 2], 1);
        let both = [named[1], HexAttack { w_idx: 1, ..named[1] }];
        assert!(check(&m, &both[..1]).is_ok() && check(&m, &both).is_err());
        // The menu holds rows with either load.
        let mut foe = unit(1, 1, HERE, 3, INSIDE, &[]);
        foe.shutdown = true;
        let rows = bldcalc6::volleys(&board(MEDIUM, 0, 5), &[two(&[WeaponType::SRM6; 2], 10), foe], 0, None);
        let with = |a: &HexAttack| rows.iter().filter(|r| r.attacks.iter().all(|x| x.x6().bin == a.x6().bin)).collect::<Vec<_>>();
        assert!(with(&named[0]).iter().any(|r| r.p_destroyed > 0.0) && with(&named[1]).iter().any(|r| r.p_lit > 0.0));
    });
}

#[test]
fn plasma_rolls_its_heat() {
    on(|| {
        assert_eq!(heat(WeaponType::PlasmaRifle), Heat { points: 0, dice: HeatDice::D6 });
        assert!(bldfire6::may_attack(WeaponType::ClanPlasmaCannon), "heat alone is enough to attack");
        let cannon = heat(WeaponType::ClanPlasmaCannon);
        let mut rng = Rng::new(9);
        let rolls: Vec<u32> = (0..500).map(|_| cannon.roll(&mut rng)).collect();
        assert_eq!((rolls.iter().min(), rolls.iter().max()), (Some(&2), Some(&12)));
        assert!((cannon.mean() - 7.0).abs() < 1e-5);
    });
}

#[test]
fn what_does_not_burn() {
    on(|| {
        let four = [WeaponType::Flamer; 4];
        let mut b = board(CIVILIAN, 0, 1);
        assert!(phase(&mut b, &mut vec![south(0, &four[..1])], AT_BUILDING, &mut Rng::new(1)).is_empty());
        assert_eq!((b.bld(HERE).class, b.get(HERE).fire), (0, 0), "p.136: destroyed, not lit");

        game_rules::set_options(Some(game_rules::RulesOptions { rain: true, ..game_rules::options() }));
        let mut b = board(LIGHT, 0, 1);
        assert!(phase(&mut b, &mut vec![south(0, &four[..1])], AT_BUILDING, &mut Rng::new(1)).is_empty(), "p.121");
        let mut b = board(CIVILIAN, 0, 1);
        phase(&mut b, &mut vec![south(0, &four[..1])], AT_BUILDING, &mut Rng::new(1));
        assert_eq!(b.bld(HERE).class, 0, "rain saves no civilian building");
        game_rules::set_options(None);
    });
}

#[test]
fn a_building_that_falls_does_not_burn() {
    on(|| {
        // Woods in the hex: 4 heat would light them, the building decides (p.136, Mixed Hexes).
        let mut b = board(LIGHT, 0, 2);
        b.get_mut(HERE).woods = 1;
        b.bld_mut(HERE).doomed = 1;
        assert!(phase(&mut b, &mut vec![south(0, &[WeaponType::Flamer; 2])], AT_BUILDING, &mut Rng::new(1)).is_empty());
        let h = b.get(HERE);
        assert_eq!((h.fire, h.haze, h.rubble), (0, 0, true));
        // F8.5: a burning one takes its fire and smoke with it.
        let mut b = board(LIGHT, 0, 2);
        b.get_mut(HERE).fire = FIRE_OLD;
        fire_smoke::set_haze(b.get_mut(HERE));
        assert_eq!(b.get(HERE).haze, 1);
        bldfall6::collapse(&mut b, &mut [], HERE, false, &mut Rng::new(1));
        assert_eq!((b.get(HERE).fire, b.get(HERE).haze), (0, 0));
    });
}

#[test]
fn heat_in_the_turn_it_starts() {
    on(|| {
        let mut b = board(HEAVY, 0, 2);
        let mut woods = Board::new_flat(6, 8);
        woods.get_mut(HERE).woods = 1;
        for (b, first) in [(&mut b, 5), (&mut woods, 0)] {
            b.get_mut(HERE).fire = FIRE_NEW;
            for stand in if first == 5 { vec![INSIDE, ROOF] } else { vec![GROUND] } {
                let mut m = unit(0, 0, HERE, 0, stand, &[]);
                assert_eq!(fire_smoke::heat_phase_outside(b, &mut m), first, "ruling Q4");
            }
            fire_smoke::end_turn(b);
            assert_eq!(fire_smoke::heat_phase_outside(b, &mut unit(0, 0, HERE, 0, GROUND, &[])), 5);
        }
    });
}

#[test]
fn an_attack_on_the_hex_is_one_on_its_building() {
    on(|| {
        let b = board(MEDIUM, 0, 2);
        let m = south(0, &[WeaponType::Flamer]);
        assert!(bldfire6::attack_to_hit(&b, &m, &shot(0, 0, AT_BUILDING)).is_some());
        assert_eq!(bldfire6::attack_to_hit(&b, &m, &shot(0, 0, AT_GROUND)), None);
    });
}

fn quad(tons: u8, at: Coord, stand: u8) -> Mech {
    let mut m = unit(0, 0, at, 0, stand, &[]);
    m.tonnage = tons;
    m.x6_mut().entity_kind = QUAD;
    m
}

#[test]
fn quads() {
    on(|| {
        // F4.4: a heavy quad counts as a medium 'Mech.
        let on = |class: u8, m: &Mech| bldfall6::overload(Bld { class, levels: 2, ..Default::default() }, m);
        let heavy = quad(70, HERE, ROOF);
        assert_eq!((on(MEDIUM, &heavy), on(LIGHT, &heavy), on(LIGHT, &quad(35, HERE, ROOF))), (0, 1, 0));
        assert_eq!(on(LIGHT, &unit(0, 0, HERE, 0, ROOF, &[])), 1, "a biped of 55 tons");
        // p.136: hits on any of the four legs strike a Level 1 building.
        let b = board(HEAVY, 0, 1);
        let (a, t) = (unit(1, 1, Coord::new(2, 6), 0, GROUND, &[]), quad(55, HERE, INSIDE));
        for indirect in [false, true] {
            let cover = bldfire6::cover_of(&b, &a, &t, indirect);
            assert_eq!(cover.building, Some(HERE));
            for (loc, points) in [(LOC_LA, 5), (LOC_RA, 5), (LOC_LL, 5), (LOC_RL, 5), (LOC_CT, 0)] {
                let mut ledger = Ledger::default();
                ledger.strike(0, cover, &t, loc, 5);
                assert_eq!(ledger.points(0, HERE), points, "location {loc}");
            }
        }
        let biped = unit(0, 0, HERE, 0, INSIDE, &[]);
        let mut ledger = Ledger::default();
        ledger.strike(0, bldfire6::cover_of(&b, &a, &biped, false), &biped, LOC_LA, 5);
        assert_eq!(ledger.points(0, HERE), 0, "a biped's arm");
    });
}

#[test]
fn the_chance_of_a_fire() {
    on(|| {
        let b = board(MEDIUM, 0, 2);
        let flamer = heat(WeaponType::Flamer);
        let u = [south(0, &[WeaponType::Flamer; 2]), unit(1, 1, HERE, 3, INSIDE, &[])];
        let blaze = Blaze::new(&b, &u, 0, HERE);
        assert!((blaze.p_lit(&[(0.5, flamer), (0.5, flamer)]) - 0.25).abs() < 1e-6, "4 heat needed, 2 a flamer");
        let cannon = heat(WeaponType::ClanPlasmaCannon);
        assert!((blaze.p_lit(&[(1.0, cannon)]) - 33.0 / 36.0).abs() < 1e-5, "4 or more on 2D6");
        assert!(blaze.worth > 0.0);
        let friend = [south(0, &[WeaponType::Flamer; 2]), unit(1, 0, HERE, 3, INSIDE, &[])];
        assert!(Blaze::new(&b, &friend, 0, HERE).worth < 0.0);
        // p.124 (rules.md:3160): a 'Mech with heat-dissipating armor "is immune to the effects of fire".
        let mut immune = u;
        immune[1].x6_mut().armor_kind = ARMOR_KIND_HEAT_DISSIPATING;
        assert_eq!(Blaze::new(&b, &immune, 0, HERE).worth, 0.0);
        // A friend with flamers makes a start worth while that cannot do it alone.
        let tall = board(MEDIUM, 0, 4);
        let mut three = u.to_vec();
        let alone = Blaze::new(&tall, &three, 0, HERE).p_lit(&[(1.0, flamer), (1.0, flamer)]);
        let mut other = unit(2, 0, HERE.neighbor(2), 5, GROUND, &[WeaponType::Flamer; 2]);
        other.facing = (0..6).find(|&f| other.pos.neighbor(f) == HERE).unwrap();
        three.push(other);
        let together = Blaze::new(&tall, &three, 0, HERE).p_lit(&[(1.0, flamer), (1.0, flamer)]);
        assert!(alone == 0.0 && together > 0.0);
    });
}

#[test]
fn the_menu_offers_fire() {
    on(|| {
        let b = board(HEAVY, 0, 1);
        let mut u = [south(0, &[WeaponType::Flamer; 2]), unit(1, 1, HERE, 3, INSIDE, &[])];
        u[1].shutdown = true;
        let rows = bldcalc6::volleys(&b, &u, 0, None);
        assert_eq!(rows[0].attacks.len(), 2, "3 heat needed");
        assert!(rows[0].p_lit > 0.0 && rows[0].value > 0.0);
        let mut lit = b.clone();
        lit.get_mut(HERE).fire = FIRE_OLD;
        assert!(bldcalc6::volleys(&lit, &u, 0, None).iter().all(|r| r.p_lit == 0.0), "it burns already");
    });
}

/// Without a structure in it an attack on a hex, and the heat of its fire, are main's.
#[test]
fn a_hex_without_a_structure_is_as_before() {
    on(|| {
        let mut plain = Board::new_flat(6, 8);
        plain.get_mut(HERE).woods = 1;
        let mut table = plain.clone();
        table.bld_mut(Coord::new(0, 0));
        let m = unit(0, 0, Coord::new(2, 4), 0, GROUND, &[WeaponType::Flamer]);
        let a = shot(0, 0, AT_GROUND);
        let hex = fire_smoke::hex_to_hit(&plain, &m, 0, HERE, 0, false);
        assert!(hex.is_some());
        assert_eq!([&plain, &table].map(|b| bldfire6::attack_to_hit(b, &m, &a)), [hex; 2]);
        assert_eq!(bldfire6::attack_to_hit(&plain, &m, &shot(0, 0, AT_BUILDING)), None);
        for b in [&mut plain, &mut table] {
            b.get_mut(HERE).fire = FIRE_NEW;
            assert_eq!(fire_smoke::burn_heat_at(b, HERE), 0);
        }
    });
}
