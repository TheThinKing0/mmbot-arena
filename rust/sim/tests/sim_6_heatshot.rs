//! `HEX_SHOTS`: any weapon at an empty hex, Core pp.56, 64, 70, 82, 123.
use bot_sim::combat::{self, WeaponDeclaration as Shot};
use bot_sim::fire_smoke::{self, HexAttack};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::equipment_switches::{EquipmentSwitches, HEX_SHOTS};
use bot_sim::{heat6, spotter_plan};

const ON: EquipmentSwitches = EquipmentSwitches::of(HEX_SHOTS);
const HEX: Coord = Coord { x: 4, y: 4 };

fn unit(id: u8, team: u8, x: i16, y: i16, weapons: &[(WeaponType, usize)]) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "heat", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [12; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(x, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 4;
    for &(w, loc) in weapons {
        m.add_weapon(w, loc, false).unwrap();
        if w.spec().uses_ammo {
            m.add_ammo(w, LOC_LT, 1);
        }
    }
    m
}

fn board(width: i16, height: i16) -> Board {
    let mut b = Board::new_flat(width, height);
    b.switches = ON;
    b
}

fn alone(weapons: &[(WeaponType, usize)]) -> (Board, Vec<Mech>) {
    (board(12, 16), vec![unit(10, 0, 4, 7, weapons), unit(21, 1, 4, 1, &[])])
}

fn at(w_idx: usize, hex: Coord, secondary: bool) -> HexAttack {
    HexAttack { attacker: 0, w_idx, hex, secondary, twist: 0, x6: Default::default() }
}

/// The unit after these hex attacks.
fn after(b: &Board, ms: &[Mech], shots: &[HexAttack], seed: u64) -> Vec<Mech> {
    let mut out = ms.to_vec();
    fire_smoke::begin_phase();
    fire_smoke::resolve(b, ms, &mut out, shots, &mut Rng::new(seed));
    assert_eq!(fire_smoke::last_attacks(), shots);
    out
}

/// (target number, heat, rounds spent)
fn shot(b: &Board, ms: &[Mech], w: usize, hex: Coord, secondary: bool) -> Option<(i32, u8, u16)> {
    let wt = ms[0].weapons[w].wtype;
    let tn = fire_smoke::hex_to_hit(b, &ms[0], w, hex, 0, secondary)?;
    let done = after(b, ms, &[at(w, hex, secondary)], 1);
    Some((tn, done[0].weapon_heat_this_turn, ms[0].ammo_for(wt) - done[0].ammo_for(wt)))
}

#[test]
fn heat_and_ammunition() {
    use WeaponType::*;
    for (w, heat, rounds) in [(MediumLaser, 3, 0), (AC10, 3, 1), (UAC5, 2, 2), (LRM10, 4, 1), (GaussRifle, 1, 1)] {
        let (b, ms) = alone(&[(w, LOC_RT)]);
        let (_, h, r) = shot(&b, &ms, 0, HEX, false).unwrap_or_else(|| panic!("{w:?}"));
        assert_eq!((h, r), (heat, rounds), "{w:?}");
    }
}

#[test]
fn a_streak_that_misses_spends_nothing() {
    let (b, mut ms) = alone(&[(WeaponType::StreakSRM4, LOC_RT)]);
    ms[0].gunnery = 11;
    let seen: Vec<(u8, u16)> = (0..200)
        .map(|s| after(&b, &ms, &[at(0, HEX, false)], s))
        .map(|m| (m[0].weapon_heat_this_turn, ms[0].ammo_for(WeaponType::StreakSRM4) - m[0].ammo_for(WeaponType::StreakSRM4)))
        .collect();
    assert!(seen.contains(&(0, 0)) && seen.contains(&(3, 1)) && seen.iter().all(|s| matches!(s, (0, 0) | (3, 1))));
}

#[test]
fn only_a_flamer_lights_a_hex() {
    assert!(!burns(WeaponType::PPC));
    assert!(burns(WeaponType::Flamer));
}

fn burns(w: WeaponType) -> bool {
    let (mut b, mut ms) = alone(&[(w, LOC_RT), (w, LOC_LT)]);
    ms[0].pos = Coord::new(4, 5);
    ms[0].gunnery = 0;
    b.get_mut(HEX).woods = 1;
    after(&b, &ms, &[at(0, HEX, false), at(1, HEX, false)], 1);
    !fire_smoke::end_ranged_phase(&mut b).is_empty()
}

fn myomer() -> (Board, Vec<Mech>) {
    let (b, mut ms) = alone(&[(WeaponType::MediumLaser, LOC_RT), (WeaponType::MediumLaser, LOC_LT), (WeaponType::PPC, LOC_CT)]);
    ms[0].has_tsm = true;
    ms[0].heat = 5;
    ms[0].active_heat_sinks = 2;
    ms[1].pos = Coord::new(4, 3);
    ms[1].shutdown = true;
    (b, ms)
}

#[test]
fn bots_warm_the_myomer_and_no_further() {
    let (mut b, ms) = myomer();
    let d = Shot::hold(0);
    let shots = heat6::choose(&b, &ms, &d, false);
    assert_eq!(shots.iter().map(|a| a.w_idx).collect::<Vec<_>>(), [0, 1], "5 - 2 + 3 + 3 = 9");
    assert!(shots.iter().all(|a| ms.iter().all(|m| m.pos != a.hex) && a.hex == shots[0].hex && !a.secondary));
    assert!(heat6::choose(&b, &ms, &d, true).is_empty(), "a spotter that fires costs its ally +1");
    let mut done = ms.clone();
    combat::resolve_weapon_phase(&mut b, &mut done, &[d], &mut Rng::new(3));
    assert_eq!(done[0].weapon_heat_this_turn, 6);
    let mut plain = ms.clone();
    plain[0].has_tsm = false;
    assert!(heat6::choose(&b, &plain, &d, false).is_empty(), "heat without a use");
    let (mut b, ms) = myomer();
    b.switches = EquipmentSwitches::NONE;
    assert!(heat6::choose(&b, &ms, &Shot::hold(0), false).is_empty());
    let hex = |w| heat6::hex_weapon(EquipmentSwitches::NONE, w);
    assert!(!hex(WeaponType::PPC) && hex(WeaponType::Flamer) && !hex(WeaponType::PlasmaRifle), "a plasma rifle at a hex is a new choice");
    assert!(heat6::hex_weapon(ON, WeaponType::PlasmaRifle) && !heat6::hex_weapon(ON, WeaponType::TAG));
}

#[test]
fn a_warm_or_far_unit_holds() {
    let (b, mut ms) = myomer();
    ms[0].heat = 12;
    assert!(heat6::choose(&b, &ms, &Shot::hold(0), false).is_empty(), "9 or more already");
    let (b, mut ms) = myomer();
    ms[0].pos = Coord::new(4, 15);
    ms[1].pos = Coord::new(4, 0);
    assert!(heat6::choose(&b, &ms, &Shot::hold(0), false).is_empty(), "nobody in reach");
}

/// (target number of the ally's indirect shot, of the spotter's own shot at a hex)
fn spotter() -> (i32, i32) {
    let mut b = board(16, 16);
    for x in 0..16 {
        b.get_mut(Coord::new(x, 11)).elevation = 4;
    }
    let ms = vec![unit(10, 0, 8, 9, &[(WeaponType::MediumLaser, LOC_RT)]), unit(11, 0, 8, 14, &[(WeaponType::LRM10, LOC_RT)]), unit(21, 1, 8, 6, &[])];
    let mut d = Shot { target_idx: 2, weapon_mask: 1, ..Shot::hold(1) };
    spotter_plan::set_named(&mut d, Some(0));
    let hex = Coord::new(9, 7);
    let plan = spotter_plan::plan_with_hex(&b, &ms, &[Shot::hold(0), d], &[at(0, hex, false)], &[]);
    let (tn, _, indirect) = combat::weapon_to_hit_planned(&b, &ms, 1, 2, 0, 0, false, &plan).unwrap();
    assert!(indirect);
    let own = fire_smoke::hex_to_hit(&b, &ms[0], 0, hex, 0, false).unwrap() + fire_smoke::hex_spot_penalty(&ms[0], 0, &plan);
    (tn, own)
}

#[test]
fn a_spotter_that_fires_at_a_hex() {
    assert_eq!(spotter(), (8, 1));
}
