//! Shells and missiles at buildings (Core pp.62, 70, 135-136, 181-183, 190).
use bot_sim::area6::{self, Blast};
use bot_sim::arrow6::{Order, State};
use bot_sim::bld6::{BRIDGE, HEAVY, INSIDE, LIGHT, MEDIUM, ROOF};
use bot_sim::bldfire6::{self, Ledger, AT_BUILDING};
use bot_sim::combat::{self, WeaponDeclaration as Shot};
use bot_sim::fire_smoke::{self, HexAttack};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::{WeaponType::*, *};
use bot_sim::rng::Rng;
use bot_sim::target6::Target;
use bot_sim::x6::{Bld, HexAttackX6};
use bot_sim::spotter_plan;

fn unit(i: u8, team: u8, y: i16, stand: u8) -> Mech {
    let mut m = Mech::new_empty(i, team, 0, "area", 100, 1000, false, EngineType::Standard, false, 4, 0, 24, [70; 11], [true; 2], [true; 2]);
    (m.pos, m.facing, m.gunnery, m.piloting) = (Coord::new(6, y), if team == 0 { 0 } else { 3 }, 0, 0);
    if stand != 0 { m.x6_mut().stand = stand; }
    m
}

fn gun(w: WeaponType, y: i16) -> Mech {
    let mut a = unit(0, 0, y, 0);
    a.add_weapon(w, LOC_RT, false);
    a.add_ammo(w, LOC_LT, 1);
    a
}

fn lost(m: &Mech) -> u32 { m.armor.iter().map(|&p| 70 - u32::from(p)).sum() }

fn board(buildings: &[(i16, u8, u8)]) -> Board {
    let mut b = Board::new_flat(13, 24);
    for &(y, class, levels) in buildings { *b.bld_mut(Coord::new(6, y)) = Bld { class, levels, ..Default::default() }; }
    b
}

/// What a blast does to each unit, and to the structures in rows 8 to 10.
fn burst(b: &Board, blast: Blast, units: &[Mech]) -> (Vec<u32>, [u32; 3]) {
    let (mut after, mut ledger) = (units.to_vec(), Ledger::default());
    blast.resolve(b, units, &mut after, 0, Coord::new(6, 20), None, &mut ledger, &mut Rng::new(3));
    (after.iter().map(lost).collect(), [8, 9, 10].map(|y| ledger.points(0, Coord::new(6, y))))
}

fn missile(roof: bool) -> Blast { Blast { center: Coord::new(6, 9), damage: 20, ring: 10, roof } }

#[test]
fn a_blast_at_the_hex_reaches_the_inside_and_one_at_the_roof_the_roof() {
    let b = board(&[(9, HEAVY, 3)]);
    let units = [unit(0, 0, 20, 0), unit(1, 1, 9, INSIDE), unit(2, 1, 9, ROOF)];
    assert_eq!(burst(&b, missile(false), &units), (vec![0, 20, 0], [0, 20, 0]));
    assert_eq!(burst(&b, missile(true), &units), (vec![0, 0, 20], [0, 20, 0]));
}

#[test]
fn the_ring_strikes_the_buildings_beside_it() {
    // A roof is a level of its own: one level up is in reach, three are not. The unit inside is on the ground.
    for (levels, roof) in [(1, 10), (3, 0)] {
        let b = board(&[(8, MEDIUM, levels), (10, LIGHT, 1)]);
        let units = [unit(0, 0, 20, 0), unit(1, 1, 8, INSIDE), unit(2, 1, 8, ROOF)];
        assert_eq!(burst(&b, missile(false), &units), (vec![0, 10, roof], [10, 0, 10]), "{levels}");
    }
    // Two levels up nothing is reached, a level up it is.
    for (up, points) in [(1, 10), (2, 0)] {
        let mut b = board(&[(8, MEDIUM, 2)]);
        b.get_mut(Coord::new(6, 8)).elevation = up;
        assert_eq!(burst(&b, missile(false), &[unit(0, 0, 20, 0), unit(1, 1, 8, INSIDE)]), (vec![0, points], [points, 0, 0]));
    }
    // From below only what stands high enough.
    for (levels, points) in [(1, 0), (2, 10)] {
        let mut b = board(&[(8, MEDIUM, levels)]);
        b.get_mut(Coord::new(6, 8)).elevation = -2;
        assert_eq!(burst(&b, missile(false), &[]).1[0], points);
    }
}

#[test]
fn a_bridge_counts_by_its_level() {
    let mut b = board(&[(9, MEDIUM, 3)]);
    (b.bld_mut(Coord::new(6, 9)).kind, b.bld_mut(Coord::new(6, 9)).deck) = (BRIDGE, 3);
    let units = [unit(0, 0, 20, 0), unit(1, 1, 9, bot_sim::bld6::UNDER), unit(2, 1, 9, bot_sim::bld6::DECK)];
    assert_eq!(burst(&b, missile(false), &units), (vec![0, 20, 0], [0, 20, 0]));
}

fn at_structure(y: i16) -> HexAttack {
    HexAttack { attacker: 0, w_idx: 0, hex: Coord::new(6, y), secondary: false, twist: 0, x6: HexAttackX6 { kind: AT_BUILDING, bin: 1, ..Default::default() } }
}

#[test]
fn a_shell_at_a_building_strikes_all_in_it() {
    // From the next hex it always hits, whatever the gunnery (p.135).
    let b = board(&[(9, HEAVY, 2)]);
    let mut a = gun(SniperCannon, 10);
    a.gunnery = 12;
    let shot = at_structure(9);
    assert!(bldfire6::attack_to_hit(&b, &a, &shot).is_some_and(|tn| tn <= 2));
    for seed in 1..20 {
        let before = [a, unit(1, 1, 9, INSIDE), unit(2, 1, 9, ROOF)];
        let mut ms = before;
        fire_smoke::resolve_with_spots(&b, &before, &mut ms, &[shot], &mut Rng::new(seed), None);
        assert_eq!((lost(&ms[1]), lost(&ms[2]), ms[0].ammo[0].shots), (10, 0, 9), "{seed}");
    }
    // The immobile target gives an artillery cannon no -4 (p.183).
    let far = |w| bldfire6::attack_to_hit(&b, &gun(w, 12), &HexAttack { x6: HexAttackX6 { kind: AT_BUILDING, ..Default::default() }, ..shot }).unwrap();
    assert_eq!(far(LongTomCannon) - far(MediumLaser), 4 + 2, "and 2 for its minimum range");
}

#[test]
fn a_shell_at_a_unit_on_a_roof_spares_the_one_inside() {
    let b = board(&[(9, HEAVY, 2)]);
    let ms = [gun(ThumperCannon, 15), unit(1, 1, 9, ROOF), unit(2, 1, 9, INSIDE)];
    let d = Shot { target_idx: 1, weapon_mask: 1, ..Shot::hold(0) };
    let hits: Vec<_> = (1..40).map(|seed| {
        let mut after = ms;
        combat::resolve_weapon_phase(&mut b.clone(), &mut after, &[d], &mut Rng::new(seed));
        (lost(&after[1]), lost(&after[2]))
    }).filter(|x| *x != (0, 0)).collect();
    // A miss scatters elsewhere; what strikes this hex was aimed at the roof.
    assert!(!hits.is_empty() && hits.iter().all(|x| *x == (5, 0)), "{hits:?}");
}

#[test]
fn a_missile_in_the_air_brings_a_building_down() {
    // The launcher's Destroy Check comes after its last attack, a missile that lands behind all others too.
    let mut b = board(&[(9, LIGHT, 2)]);
    let mut ms = vec![gun(ArrowIV, 19), unit(1, 1, 9, INSIDE)];
    ms[0].ammo[0].munition = Munition::Standard;
    let order = Order { shooter: 0, mount: 0, bin: 0, aim: Coord::new(6, 9), posture: 0, spotter: None, second: false };
    let mut fell = 0;
    for seed in 1..40 {
        let (mut board, mut units) = (b.clone(), ms.clone());
        State::default().ranged(&mut board, &mut units, &[Shot::hold(0), Shot::hold(1)], &[order], &mut Rng::new(seed), &mut |_, _| None).unwrap();
        fell += i32::from(board.bld(Coord::new(6, 9)).class == 0 || board.bld(Coord::new(6, 9)).doomed != 0);
    }
    assert!(fell > 5, "{fell}");
    b.bld_mut(Coord::new(6, 9)).class = 0;
    assert!(area6::Blast::shell(Coord::new(6, 9), LongTomCannon).structures(&b).is_empty());
}

#[test]
fn a_unit_spots_a_building_or_a_missiles_hex_not_both() {
    let b = board(&[(9, HEAVY, 2)]);
    let ms = [gun(LRM10, 20), unit(1, 1, 3, 0), unit(2, 0, 15, 0)];
    let mut shot = at_structure(9);
    shot.x6.spotter = 3;
    let building = Target::Structure(Coord::new(6, 9));
    let plan = |orders: &[(usize, Target)]| spotter_plan::plan_with_hex(&b, &ms, &[Shot::hold(0)], &[shot], orders).spots[2];
    assert_eq!(plan(&[]), Some(building));
    assert_eq!(plan(&[(2, building)]), Some(building));
    // Its own order for the missile's hex stands, and the shot at the building has no spotter.
    let hex = Target::Clear(Coord::new(6, 9));
    assert_eq!(plan(&[(2, hex)]), Some(hex));
}

/// A spotter that fires after all adds 1 (p.70). Past 12 the declared shot misses, but its round and its heat are gone.
#[test]
fn a_spotted_shot_past_twelve_is_a_miss_that_costs() {
    let mut b = board(&[(9, HEAVY, 2)]);
    b.get_mut(Coord::new(6, 14)).elevation = 6;
    let mut spotter = unit(1, 0, 9, 0);
    spotter.pos = Coord::new(9, 9);
    for w in [SniperCannon, LRM10] {
        let mut a = gun(w, 17);
        let shot = |mods: i8| HexAttack { x6: HexAttackX6 { kind: AT_BUILDING, bin: 1, spotter: 2, spot_mod: mods, ..Default::default() }, ..at_structure(9) };
        a.gunnery = (0..20).rev().find(|&g| { a.gunnery = g; bldfire6::attack_to_hit(&b, &a, &shot(0)) == Some(12) }).expect("a gunner that needs 12");
        assert_eq!(bldfire6::attack_to_hit(&b, &a, &shot(1)), None);
        for seed in 1..30 {
            let before = [a, spotter, unit(2, 1, 9, INSIDE)];
            let mut ms = before;
            fire_smoke::resolve_with_spots(&b, &before, &mut ms, &[shot(1)], &mut Rng::new(seed), None);
            assert_eq!((ms[0].ammo[0].shots, ms[0].weapon_heat_this_turn > 0), (a.ammo[0].shots - 1, true), "{w:?}");
        }
    }
}

/// A laser with a pulse module names beam or pulses, at a building too.
#[test]
fn a_pulse_module_at_a_building() {
    let b = board(&[(9, HEAVY, 2)]);
    let mut a = gun(ERMediumLaser, 14);
    bot_sim::mek_group_d::fit_module(&mut a, 0);
    let tn = |level| bldfire6::attack_to_hit(&b, &a, &HexAttack { x6: HexAttackX6 { kind: AT_BUILDING, level, ..Default::default() }, ..at_structure(9) });
    let heat = |level| bldfire6::shot_row(&a, 0, &HexAttackX6 { kind: AT_BUILDING, level, ..Default::default() }).unwrap().heat;
    assert_eq!((tn(1), tn(2)), (tn(0), tn(0).map(|n| n - 2)));
    assert_eq!((heat(1), heat(2)), (heat(0), heat(0) + 2));
    assert_eq!(tn(3), None);
}

/// A platoon of `team` (0 beside the Mek of team 0) in column 6.
fn platoon(id: u32, team: u8, y: i16) -> String {
    format!("U1\t{id}\tinfantry\towner=4\tteam={team}\tdesign=61\tkg=1000\tgun=4\tpilot=5\tx=6\ty={y}\tface=0\telev=0\theight=0\tbase=1\tmp=1\tjump=0\ttravel=MOVE_NONE\tspent=0\tdelta=0\tmoved=0\tinitial=28\tmen=28\tstrength=28\tarmor=61\tnum=1\tden=1\tmech=0\tdug=0\tcover=0\tweapons=0\tbins=0\n")
}

fn beside(b: &mut Board, ms: &[Mech], rows: &[String]) {
    let state = bot_sim::other_targets::wire::read(&format!("UNITS\t1\n{}", rows.concat()), &[bot_sim::unit::EntityId(1)]).unwrap();
    b.bystanders = Some(std::sync::Arc::new(bot_sim::other_targets::round::Encounter::new(&state, &[1], &[]).unwrap().bind(ms)));
}

/// AreaEffectHelper.artilleryDamageEntity: men count twice in a blast, and twice again in the open.
#[test]
fn a_blast_counts_the_other_units_of_both_sides() {
    let ms = [gun(ArrowIV, 19)];
    let mut b = board(&[]);
    beside(&mut b, &ms, &[platoon(500, 1, 9), platoon(501, 0, 10), platoon(502, 1, 12)]);
    let e = b.bystanders.clone().unwrap();
    assert_eq!(e.struck(&b, &ms, 0, missile(false)).collect::<Vec<_>>(), [(false, 28.), (true, 28.)]);
    assert_eq!(e.struck(&b, &ms, 1, missile(false)).collect::<Vec<_>>(), [(true, 28.), (false, 28.)]);
    // Trees halve it; a hex two levels up is out of reach.
    let small = Blast { damage: 5, ring: 0, ..missile(false) };
    assert_eq!(e.struck(&b, &ms, 0, small).collect::<Vec<_>>(), [(false, 20.)]);
    b.get_mut(Coord::new(6, 9)).woods = 1;
    assert_eq!(e.struck(&b, &ms, 0, small).collect::<Vec<_>>(), [(false, 10.)]);
    let mut hill = b.clone();
    hill.get_mut(Coord::new(6, 10)).elevation = 2;
    assert_eq!(e.struck(&hill, &ms, 0, missile(false)).count(), 1);
}

#[test]
fn a_missile_at_infantry_and_not_beside_our_own() {
    let mut ms = vec![gun(ArrowIV, 19)];
    ms[0].ammo[0].munition = Munition::Standard;
    let mut b = board(&[]);
    assert!(bot_sim::artillery_plan::arrows(&b, &ms, &Shot::hold(0)).is_empty(), "nothing to aim at");
    beside(&mut b, &ms, &[platoon(500, 1, 9)]);
    let orders = bot_sim::artillery_plan::arrows(&b, &ms, &Shot::hold(0));
    assert!(orders.len() == 1 && orders[0].aim.distance(Coord::new(6, 9)) <= 1, "{orders:?}");
    beside(&mut b, &ms, &[platoon(500, 1, 9), platoon(501, 0, 9)]);
    assert!(bot_sim::artillery_plan::arrows(&b, &ms, &Shot::hold(0)).is_empty(), "our own men stand there");
    // A shell at a Mek with our men in its hex is not proposed either.
    let (a, t) = (gun(SniperCannon, 15), unit(1, 1, 9, 0));
    let safe = |b: &Board| area6::safe(b, &[a, t], 0, &a, t.pos, SniperCannon);
    assert!(safe(&board(&[])) && !safe(&b));
}
