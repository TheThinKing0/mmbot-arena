//! E4: what main's targeting computer (`aiming.rs`, `new_design_checks.rs`) does with the new weapons, special structure and the
//! rules for shots under water (Core pp.67, 70, 127, 200-201).
use bot_sim::aiming;
use bot_sim::combat::{self, aim_legal, declared_aim, AimedShot};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;

fn unit(id: u8, team: u8, y: i16) -> Mech {
    let mut m = Mech::new_empty(id, team, 0, "tc", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, [12; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(4, y);
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 6;
    m
}

/// Gunnery 6, a working computer, the target at this distance ahead.
fn pair(w: WeaponType, loc: usize, dist: i16) -> (Board, Vec<Mech>) {
    let mut a = unit(10, 0, 9);
    a.has_targeting_computer = true;
    a.add_weapon(w, loc, false).unwrap();
    if w.spec().uses_ammo {
        a.add_ammo(w, LOC_LT, 1);
    }
    (Board::new_flat(10, 12), vec![a, unit(21, 1, 9 - dist)])
}

fn tn(b: &Board, ms: &[Mech]) -> Option<i32> {
    combat::weapon_to_hit_full(b, ms, 0, 1, 0, 0, false).map(|t| t.0)
}

#[test]
fn bonus_by_weapon() {
    use WeaponType::*;
    for (w, want) in [(SilverBulletGauss, 0), (ERFlamer, 0), (HeavyFlamer, 0), (Thunderbolt10, 0), (RocketLauncher10, 0), (Magshot, -1),
        (HeavyRifle, -1), (BombastLaser, -1), (ClanChemicalMediumLaser, -1), (LightPlasmaRifle, -1), (ProtoAC4, -1), (ClanRAC5, -1)] {
        let (b, mut ms) = pair(w, LOC_RT, 3);
        let with = tn(&b, &ms).unwrap();
        ms[0].has_targeting_computer = false;
        assert_eq!(with - tn(&b, &ms).unwrap(), want, "{w:?}");
    }
}

/// p.70: single hits only. E8-R2: a Thunderbolt at an immobile target. F3-R3: never an array.
#[test]
fn what_may_be_aimed() {
    use WeaponType::*;
    for (w, mobile, immobile) in [(BombastLaser, true, true), (Magshot, true, true), (Thunderbolt10, false, true), (SilverBulletGauss, false, false),
        (RocketLauncher10, false, false), (MGArray, false, false)] {
        let (b, mut ms) = pair(w, LOC_RT, 3);
        let legal = |ms: &[Mech]| aim_legal(&b, &ms[0], &ms[1], 0, LOC_LT, 1, false, false);
        assert_eq!(legal(&ms), mobile, "{w:?}");
        ms[1].shutdown = true;
        assert_eq!(legal(&ms), immobile, "{w:?}");
    }
}

/// The planner counts points of damage: composite structure holds one for two pips, reinforced two for one.
#[test]
fn an_aim_knows_the_structure() {
    let plan = |kind: u8, pips: u8| {
        let (b, mut ms) = pair(WeaponType::ERMediumLaser, LOC_RT, 5);
        for _ in 0..3 {
            ms[0].add_weapon(WeaponType::ERMediumLaser, LOC_RT, false).unwrap();
        }
        ms[0].gunnery = 1;
        ms[1].armor[LOC_CT] = 0;
        ms[1].x6_mut().structure_kind = kind;
        ms[1].internal[LOC_CT] = pips;
        aiming::plan_aim(&b, &ms, 0, 1, 0, false, 15, 0, 1.0).map(|p| p.aim)
    };
    let (soft, hard) = (plan(0, 8), plan(0, 28));
    assert_ne!(soft, hard);
    assert_eq!((plan(1, 16), plan(2, 14)), (soft, hard), "composite, reinforced");
}

/// Depth 1 everywhere, a laser in the leg of a wading 'Mech at another one that wades.
fn wading() -> (Board, Vec<Mech>) {
    let (mut b, ms) = pair(WeaponType::ERMediumLaser, LOC_RL, 3);
    b.hexes.iter_mut().for_each(|h| h.water = 1);
    (b, ms)
}

/// RULINGS_V6 part D, 4: no +1 for the water; an aim at a leg only.
#[test]
fn a_leg_weapon_aims_at_legs() {
    let (b, ms) = wading();
    // Gunnery 6, +2 for the next bracket, computer -1.
    assert_eq!(tn(&b, &ms), Some(7));
    let aim = |b: &Board, loc: usize| declared_aim(b, &ms[0], &ms[1], 0, loc as u8, 1, 7, false, false);
    assert_eq!((aim(&b, LOC_LL), aim(&b, LOC_CT)), (AimedShot::At(LOC_LL, 11), AimedShot::None));
}

/// p.127: no attack under water through a Depth 0 hex.
#[test]
fn no_shot_under_water_crosses_dry_ground() {
    let (mut b, ms) = wading();
    b.get_mut(Coord::new(4, 7)).water = 0;
    assert_eq!(tn(&b, &ms), None);
    b.get_mut(Coord::new(4, 7)).water = 2;
    assert!(tn(&b, &ms).is_some());
}
