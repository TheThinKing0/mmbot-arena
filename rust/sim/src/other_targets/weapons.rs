//! What a Mek's gun and its load do to a unit that is no Mek. The classes are MegaMek's `infDamageClass`; the test at the end
//! compares every weapon number with the server's own handlers (WeaponOracle.java).
use super::{infantry_damage, resolve, vehicle_hit};
use crate::{
    fire6,
    hex::Hex,
    mech::{cluster_hits, Mech, Munition, WeaponType},
    unit::*,
};

/// Row of the table for weapons against infantry (Core p.186): direct fire, cluster ballistic, pulse, cluster missile, burst fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Direct,
    Cluster,
    Pulse,
    Missile,
    Burst(u8),
}

/// The one table of classes. A gun that is not named fires directly.
pub const fn class(gun: WeaponType) -> Class {
    use WeaponType::*;
    match gun {
        // Vehicle flamers on IndustrialMeks burn as the others do.
        VehicleFlamer => Class::Burst(4),
        LightMG | LightMGArray | ClanERSmallPulseLaser => Class::Burst(1),
        MachineGun | ClanMG | MGArray | SmallPulseLaser | ClanSmallPulseLaser | ClanMicroPulseLaser | SmallXPulseLaser
        | ClanAPGauss | ERFlamer => Class::Burst(2),
        HeavyMG | HeavyMGArray => Class::Burst(3),
        Flamer | ClanFlamer => Class::Burst(4),
        HeavyFlamer => Class::Burst(6),
        MediumPulseLaser | LargePulseLaser | ClanMediumPulseLaser | ClanLargePulseLaser | MediumXPulseLaser | LargeXPulseLaser
        | ClanERMediumPulseLaser | ClanERLargePulseLaser | PrototypeMediumPulse
        | SmallReengineeredLaser | MediumReengineeredLaser | LargeReengineeredLaser => Class::Pulse,
        LB2X | LB5X | LB10X | LB20X | ClanLB2X | ClanLB5X | ClanLB10X | ClanLB20X | PrototypeLB10X | HAG20 | HAG30 | HAG40
        | SilverBulletGauss | MPod => Class::Cluster,
        LRM5 | LRM10 | LRM15 | LRM20 | SRM2 | SRM4 | SRM6 | StreakSRM2 | StreakSRM4 | StreakSRM6 | MRM10 | MRM20 | MRM30 | MRM40
        | MML3 | MML5 | MML7 | MML9 | MML3SRM | MML5SRM | MML7SRM | MML9SRM | ClanLRM5 | ClanLRM10 | ClanLRM15 | ClanLRM20
        | ClanSRM2 | ClanSRM4 | ClanSRM6 | ClanStreakSRM2 | ClanStreakSRM4 | ClanStreakSRM6 | ATM3 | ATM6 | ATM9 | ATM12 | ATM3ER
        | ATM6ER | ATM9ER | ATM12ER | ATM3HE | ATM6HE | ATM9HE | ATM12HE | EnhancedLRM5 | EnhancedLRM10 | EnhancedLRM15
        | EnhancedLRM20 | ExtendedLRM5 | ExtendedLRM10 | ExtendedLRM15 | ExtendedLRM20 | ClanStreakLRM5 | ClanStreakLRM10
        | ClanStreakLRM15 | ClanStreakLRM20 | Thunderbolt5 | Thunderbolt10 | Thunderbolt15 | Thunderbolt20 | RocketLauncher10
        | RocketLauncher15 | RocketLauncher20 | ImprovedLRM15 | ImprovedLRM20 | ImprovedSRM6 | PrototypeStreak4 | PrototypeStreak6
        | PrototypeRL10 | PrototypeRL15 | PrototypeRL20 | ClanMortar4 | ClanMortar8 | IATM3 | IATM3ER | IATM3HE | IATM6
        | IATM6ER | IATM6HE | IATM9 | IATM9ER | IATM9HE | IATM12 | IATM12ER | IATM12HE | C3RemoteSensor => Class::Missile,
        _ => Class::Direct,
    }
}

/// Flame that a plasma weapon adds against a unit that does not track heat: the damage itself and these dice.
const fn plasma(gun: WeaponType) -> Option<(u32, u32)> {
    match gun {
        WeaponType::PlasmaRifle => Some((10, 2)),
        WeaponType::ClanPlasmaCannon => Some((0, 3)),
        WeaponType::LightPlasmaRifle => Some((4, 1)),
        WeaponType::HeavyPlasmaRifle => Some((12, 3)),
        _ => None,
    }
}

/// No cover for infantry (ServerHelper.infantryInOpen).
pub fn open(hex: Hex) -> bool {
    hex.woods == 0 && !hex.rough && !hex.swamp && !hex.rubble && hex.building_class == 0
}

/// What a hex does for a unit in it that is no Mek: whether it stands in the open, and the points that its building takes from every hit
/// (IBuilding.getAbsorption; Core gives cover instead, but MegaMek plays that for Meks alone, `CoreBipedBuildings.inside`). The rows of
/// a request hold no CF, so a building counts as an undamaged one of its class here. The client prices real shots by the real one.
#[derive(Clone, Copy, Debug)]
pub struct Ground { pub open: bool, pub shield: u32 }

pub fn ground(board: &crate::hex::Board, at: crate::hex::Coord, elevation: i16, u: &OtherUnit) -> Ground {
    let inside = crate::los::pose_stand(board, at, elevation) == crate::bld6::INSIDE;
    // Nobody outside may shoot at men or squads inside (ComputeToHitIsImpossible, CantShootThruBuilding).
    if inside && matches!(u.body, Body::Infantry(_) | Body::BattleArmor(_)) {
        return Ground { open: false, shield: u32::MAX };
    }
    // CF 15, 40, 90 and 120, a tenth of it rounded up (BuildingType.getDefaultCF).
    let shield = if inside { [0, 0, 2, 4, 9, 12, 12][usize::from(board.bld(at).class.min(6))] } else { 0 };
    Ground { open: open(board.get(at)) && !inside, shield }
}

/// The part of `worth` that goes through a building that takes `shield` points from each group of `group` points.
pub fn through(worth: f32, group: u32, shield: u32) -> f32 {
    if shield == 0 { worth } else { worth * group.saturating_sub(shield) as f32 / group.max(1) as f32 }
}

/// Men that one hit takes from a platoon, given the sum of its dice, before the platoon's armour. `guns`: of an array.
fn men(gun: WeaponType, load: Munition, distance: i32, dice: u32, mechanised: bool, open: bool) -> u32 {
    let spec = gun.spec();
    if load == Munition::Inferno {
        return 3 * u32::from(spec.cluster_rack);
    }
    let twice = if open { 2 } else { 1 };
    if let Some((points, _)) = plasma(gun) {
        return (points + dice) * twice;
    }
    let one = u32::from(gun.damage_at_range(distance));
    let rack = u32::from(spec.cluster_rack.max(1));
    if gun == WeaponType::MekTaser {
        return 1; // one man, whatever he stands in (TaserEffects)
    }
    if crate::mek_c::tsemp(gun) {
        return 0;
    }
    let class = if matches!(load, Munition::Flak | Munition::Cluster) { Class::Cluster } else { class(gun) };
    let (row, full) = match class {
        Class::Direct => (0, one),
        Class::Cluster => (1, if spec.cluster_rack > 0 { rack } else { one }),
        Class::Pulse => (2, one),
        // An ATM or a mortar counts its rounds, whatever they carry. Acid heads take one man more for every five missiles.
        Class::Missile if spec.is_atm || counts_rounds(gun) => (3, rack),
        Class::Missile if load == Munition::Acid => return ((rack * one).div_ceil(5) + rack.div_ceil(5)) * twice,
        Class::Missile => (3, rack * one),
        Class::Burst(n) => (7 + n as i8, 0),
    };
    // These lasers take some more men by range bracket (VariableSpeedPulseLaserWeaponHandler, HyperLaserHandler).
    let near = if !matches!(gun, WeaponType::SmallVSPLaser | WeaponType::MediumVSPLaser | WeaponType::LargeVSPLaser | WeaponType::RiscHyperLaser) { 0 }
        else if distance <= spec.short_range { 3 } else if distance <= spec.med_range { 2 } else { 1 };
    (infantry_damage(full, row, dice, mechanised, false) + near) * twice
}

const fn counts_rounds(gun: WeaponType) -> bool {
    use WeaponType::*;
    matches!(gun, ClanMortar4 | ClanMortar8 | IATM3 | IATM3ER | IATM3HE | IATM6 | IATM6ER | IATM6HE | IATM9 | IATM9ER | IATM9HE
        | IATM12 | IATM12ER | IATM12HE)
}

/// Worth in points of what a taser or a TSEMP does beside damage (TaserEffects, TSEMPHandler): a suit falls, a vehicle stands
/// still and silent for some turns or shoots worse. `None` for any other gun. A platoon has nothing to disturb.
pub fn emp(u: &OtherUnit, gun: WeaponType) -> Option<f32> {
    let taser = gun == WeaponType::MekTaser;
    if !taser && !crate::mek_c::tsemp(gun) {
        return None;
    }
    // A roll of 8 stops a vehicle or fells a suit, for a taser every hit fells one. A TSEMP disturbs on 6 and 7.
    let stopped = 15. / 36.;
    Some(match &u.body {
        Body::Infantry(_) => 0.,
        Body::BattleArmor(s) => {
            let left: Vec<_> = s.suits.iter().map(|t| &t.section).filter(|a| a.internal > 0 && !a.destroyed).collect();
            if left.is_empty() { return Some(0.); }
            let suit = left.iter().map(|a| a.armor as f32 + a.internal as f32).sum::<f32>() / left.len() as f32 + 4.;
            if taser { suit } else { suit * stopped }
        }
        // The heaviest vehicles feel nothing: over 100 tons for a taser, from 200 for a TSEMP, which has -2 from 100 on.
        Body::Ground(..) | Body::Vtol(..) => {
            let tons = u.mass_kg / 1000;
            if taser && tons > 100 || tons >= 200 { return Some(0.); }
            let guns = u.mounts.iter().filter(|w| !w.state.destroyed).count().min(5) as f32;
            let turn = 3. + 1.5 * guns;
            if taser { stopped * 4. * turn + (1. - stopped) * turn }
            else if tons >= 100 { 6. / 36. * turn + 9. / 36. * turn / 4. }
            else { stopped * turn + 11. / 36. * turn / 4. }
        }
    })
}

fn dice(gun: WeaponType, load: Munition, guns: u32) -> u32 {
    match (plasma(gun), class(gun)) {
        _ if load == Munition::Inferno => 0,
        (Some((_, n)), _) => n,
        (None, Class::Burst(n)) => u32::from(n) * guns,
        _ => 0,
    }
}

const WAYS: [f32; 11] = [1., 2., 3., 4., 5., 6., 5., 4., 3., 2., 1.];

/// Worth in points of one inferno missile on a vehicle: a critical roll at -2 where it hits, no damage.
fn fire_on_vehicle(u: &OtherUnit) -> f32 {
    use resolve::Critical::*;
    let Some(v) = u.body.vehicle() else { return 0. };
    let air = matches!(u.body, Body::Vtol(..));
    let turrets = u8::from(v.turret.is_some()) + u8::from(v.turret2.is_some());
    let mut sum = 0.;
    for (r, ways) in WAYS.iter().enumerate() {
        let Some(loc) = u.body.location(vehicle_hit(air, turrets, 1, r as u8 + 2, 1, false).index) else { continue };
        for (c, chance) in WAYS.iter().enumerate().skip(6) {
            sum += ways * chance / 1296. * match resolve::critical(u, loc, c as u8, resolve::Power::Other, false) {
                Some(Crew | Ammo | Fuel | Turret | LostRotor) => 30.,
                Some(Engine) => 15.,
                Some(Weapon | LockTurret | Rotor) => 6.,
                Some(Stun | Pilot | Copilot) => 5.,
                Some(Driver | Commander | Sensor | Stabiliser | JamWeapon | JamTurret | FlightStabiliser) => 3.,
                Some(Cargo) | None => 0.,
            };
        }
    }
    sum
}

/// What a flight of infernos is worth against the unit, in points or men. A squad loses a suit to every three missiles.
pub fn infernos(u: &OtherUnit, rack: u8) -> f32 {
    inferno_effect(u, rack, false)
}

/// MegaMek delivers five hits directly, without a cluster roll.
pub fn inferno_iv(u: &OtherUnit) -> f32 {
    inferno_effect(u, 5, true)
}

fn inferno_effect(u: &OtherUnit, rack: u8, fixed: bool) -> f32 {
    let hits = |worth: &dyn Fn(u8) -> f32| {
        if fixed {return worth(rack)}
        WAYS.iter().enumerate().map(|(i, w)| w / 36. * worth(cluster_hits(rack, i as i32 + 2))).sum::<f32>()
    };
    match &u.body {
        Body::Infantry(p) => (3 * u32::from(rack)).min(p.men.into()) as f32,
        Body::BattleArmor(s) => {
            let left: Vec<_> = s.suits.iter().map(|t| &t.section).filter(|a| a.internal > 0 && !a.destroyed).collect();
            if left.is_empty() || left.iter().any(|a| a.armor_type == FIRE_RESISTANT) {
                return 0.;
            }
            let suit = left.iter().map(|a| a.armor as f32 + a.internal as f32).sum::<f32>() / left.len() as f32 + 4.;
            hits(&|n| f32::from(n / 3).min(left.len() as f32) * suit)
        }
        Body::Ground(..) | Body::Vtol(..) => {
            let each = fire_on_vehicle(u);
            hits(&|n| f32::from(n) * each)
        }
    }
}

/// EquipmentType.T_ARMOR_BA_FIRE_RESIST.
const FIRE_RESISTANT: u16 = 35;

/// What a blast does to a unit that it reaches, in points or men (AreaEffectHelper.artilleryDamageEntity): every suit takes all of it, men
/// twice as much and twice again in the open. No building shields them.
pub fn blast(u: &OtherUnit, points: u32, open: bool) -> f32 {
    match &u.body {
        Body::Infantry(p) => f32::from(super::losses(p, 2 * points, open && p.dug_in == 0)),
        Body::BattleArmor(s) => super::area_ba(&mut s.clone(), points) as f32,
        _ => points as f32,
    }
}

/// Mean effect of one hit with this load, in points or men.
pub fn mean(u: &OtherUnit, gun: WeaponType, load: Munition, guns: u8, distance: i32, Ground { open, shield }: Ground) -> f32 {
    if shield == u32::MAX {
        return 0.;
    }
    if crate::area6::cannon(gun) {
        return blast(u, gun.spec().damage.into(), open);
    }
    if load == Munition::Inferno {
        return infernos(u, gun.spec().cluster_rack);
    }
    if let Some(worth) = emp(u, gun).filter(|_| !matches!(u.body, Body::Infantry(_))) {
        return worth + f32::from(gun.spec().damage);
    }
    match &u.body {
        Body::Infantry(p) => {
            let n = dice(gun, load, guns.max(1).into());
            let lost = men(gun, load, distance, (7 * n).div_ceil(2), p.mechanised, open);
            let lost = if gun == WeaponType::MekTaser { lost } else { lost.saturating_sub(shield) } as f32;
            lost * p.damage_divisor.1 as f32 / p.damage_divisor.0.max(1) as f32
        }
        body => {
            if let Some((points, n)) = plasma(gun) {
                let cool = matches!(body, Body::BattleArmor(s) if s.suits.iter().any(|t| t.section.armor_type == FIRE_RESISTANT));
                return through(if cool { (points / 2) as f32 } else { points as f32 + 3.5 * n as f32 }, 5, shield); // in groups of five
            }
            let spec = gun.spec();
            if load == Munition::Flak {
                return through(crate::mech::expected_cluster_hits(spec.damage, 0), 1, shield); // hits as a cluster round does
            }
            // An array's guns roll for the number that hit, at +2.
            let hits = if guns > 1 { crate::mech::expected_cluster_hits(guns, 2) } else { 1. };
            let group = if spec.cluster_rack > 0 { spec.cluster_group.max(1).into() } else { gun.damage_at_range(distance).into() };
            through(gun.expected_damage_on_hit_with_mod(distance, i32::from(spec.cluster_mod) * i32::from(guns == 1)) * hits, group, shield)
        }
    }
}

/// The load of weapon `w` that is worth most against the unit, with its mean effect.
pub fn best(u: &OtherUnit, m: &Mech, w: usize, distance: i32, ground: Ground) -> (Munition, f32) {
    let gun = m.weapons[w].wtype;
    let guns = if crate::table6::is_array(gun) { crate::table6::array_shots(m, w) } else { 1 };
    fire6::munitions(m, w).into_iter().map(|load| (load, mean(u, gun, load, guns, distance, ground)))
        .fold(None, |best: Option<(Munition, f32)>, x| if best.is_some_and(|b| b.1 >= x.1) { best } else { Some(x) })
        .unwrap_or_else(|| (Munition::Standard, mean(u, gun, Munition::Standard, guns, distance, ground)))
}

/// Men that a rolled hit takes, before the platoon's armour.
pub fn rolled(gun: WeaponType, load: Munition, distance: i32, mechanised: bool, rng: &mut crate::rng::Rng) -> u32 {
    let sum = (0..dice(gun, load, 1)).map(|_| u32::from(rng.d6())).sum();
    men(gun, load, distance, sum, mechanised, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: Ground = Ground { open: true, shield: 0 };

    fn unit(body: Body) -> OtherUnit {
        let raw = "UNITS\t1\nU1\t500\tinfantry\towner=4\tteam=1\tdesign=61\tkg=1000\tgun=4\tpilot=5\tx=0\ty=1\tface=0\telev=0\theight=0\tbase=1\tmp=1\tjump=0\ttravel=MOVE_NONE\tspent=0\tdelta=0\tmoved=0\tinitial=500\tmen=500\tstrength=28\tarmor=61\tnum=1\tden=1\tmech=0\tdug=0\tcover=0\tweapons=0\tbins=0\n";
        let mut u = crate::other_targets::wire::read(raw, &[EntityId(1)]).unwrap().others.remove(0);
        u.body = body;
        u
    }

    /// Every weapon number against the server: the class, and what a hit does to a platoon, a squad and a tank.
    #[test]
    fn every_weapon_as_the_server_plays_it() {
        let Some(path) = std::env::var_os("WEAPON_ORACLE") else { return };
        let platoon = {
            let Body::Infantry(p) = unit(Body::Infantry(Platoon {
                initial_men: 500, men: 500, shooting_strength: 28, armor: "a".into(), damage_divisor: (1, 1), mechanised: false,
                dug_in: 0, taking_cover: false,
            })).body else { unreachable!() };
            unit(Body::Infantry(p))
        };
        let squad = unit(Body::BattleArmor(Squad {
            suits: vec![Suit { section: Section { armor: 10, internal: 1, ..Section::default() }, ..Suit::default() }; 5],
            shooting_strength: 5, anti_mek: true, movement: "INF_JUMP".into(),
        }));
        let (mut seen, mut wrong) = (std::collections::BTreeSet::new(), Vec::new());
        for line in std::fs::read_to_string(path).unwrap().lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<_> = line.split('\t').collect();
            if f[0].starts_with("Primitive Prototype") && f[0].contains("RM ") { continue; } // the simulator knows them under numbers of their own
            let Some(gun) = crate::unit_file::gun_named(f[0], f[0].starts_with("CL")) else { continue };
            let load = match f[2] {
                "-" | "[M_STANDARD]" | "[M_NARC_CAPABLE]" | "[M_EXTENDED_RANGE]" | "[M_HIGH_EXPLOSIVE]" => Munition::Standard,
                "[M_INFERNO]" => Munition::Inferno,
                "[M_AX_HEAD]" => Munition::Acid,
                "[M_FLAK]" => Munition::Flak,
                "[M_CLUSTER]" => Munition::Cluster,
                "[M_PRECISION]" => Munition::Precision,
                _ => continue,
            };
            // A type of its own stands for each load of an LB-X autocannon, an ATM and an MML.
            let gun = gun.loads().iter().copied().chain([gun]).find(|g| {
                let s = g.spec();
                let lbx = f[0].contains("LB") && f[0].contains('X');
                (!lbx || (f[2] == "[M_CLUSTER]") == (s.cluster_rack > 0))
                    && (!s.is_atm || match f[2] { "[M_EXTENDED_RANGE]" => s.damage == 1, "[M_HIGH_EXPLOSIVE]" => s.damage == 3, _ => s.damage == 2 })
                    && (!f[0].contains("MML") || s.is_srm == !f[1].contains("LRM"))
            }).unwrap_or(gun);
            seen.insert(gun as u8);
            let number = |i: usize| f[i].parse::<f32>().unwrap();
            let class_no = match class(gun) { Class::Direct => 0, Class::Cluster => 1, Class::Pulse => 2, Class::Missile => 3, Class::Burst(n) => 7 + n as i32 };
            let shifted = matches!(load, Munition::Cluster | Munition::Flak) || gun == WeaponType::SilverBulletGauss || gun == WeaponType::MPod;
            let guns = if crate::table6::is_array(gun) { 4 } else { 1 };
            let men = mean(&platoon, gun, load, guns, 2, OPEN);
            let ours = mean(&squad, gun, load, 1, 2, OPEN);
            // A suit of 10 armour and 1 internal counts 15 points when it falls.
            let server_squad = if load == Munition::Inferno || emp(&squad, gun).is_some() { number(11) * 15. } else { number(7) };
            let close = |a: f32, b: f32| (a - b).abs() <= (if load == Munition::Inferno || emp(&squad, gun).is_some() { 4.0 } else { 1.0 }) + 0.12 * b;
            // The simulator's rows of these two hold another setting: the Bombast Laser at 8 points, the M-Pod at point-blank range.
            if matches!(gun, WeaponType::BombastLaser | WeaponType::MPod) { continue; }
            // The remote sensor pod is no weapon for the bots.
            if gun == WeaponType::C3RemoteSensor { continue; }
            // A shot of an Ultra or rotary gun stands here for its burst, the server fired one.
            let burst = gun.spec().max_shots > 1;
            if !shifted && class_no != f[3].parse::<i32>().unwrap() || !close(men, number(5))
                || guns == 1 && !burst && !crate::fire6::shot_profile(gun, load).spec.is_rifle && !close(ours, server_squad) {
                wrong.push(format!("{} {} {gun:?}: class {class_no}/{}, men {men}/{}, squad {ours}/{server_squad}", f[0], f[2], f[3], f[5]));
            }
        }
        let missing: Vec<_> = (0..=WeaponType::IATM12HE as u8).filter(|n| !seen.contains(n)).collect();
        eprintln!("compared {} weapon numbers; not fired by the server: {missing:?}", seen.len());
        // Narc and iNarc, TAG, and rounds of missile defences.
        assert_eq!(missing, [77, 78, 93, 94, 95, 134, 181, 183]);
        assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn infernos_follow_the_target() {
        let men = |n| Body::Infantry(Platoon { initial_men: 28, men: n, shooting_strength: n, armor: "a".into(), damage_divisor: (1, 1),
            mechanised: false, dug_in: 0, taking_cover: false });
        assert_eq!(infernos(&unit(men(28)), 6), 18.);
        assert_eq!(infernos(&unit(men(5)), 6), 5.);
        assert!(mean(&unit(men(28)), WeaponType::SRM6, Munition::Standard, 1, 2, OPEN) < 7.);
    }

    /// A tank in a medium building loses four points of every group, as the server plays it (WeaponOracle.java with CF 40). Men and
    /// squads inside cannot be shot at.
    #[test]
    fn buildings_shield_the_others() {
        let vehicle = Body::Ground(Drive::Tracked, Vehicle::default());
        let mut board = crate::hex::Board::new_flat(6, 6);
        let at = crate::hex::Coord::new(3, 3);
        *board.bld_mut(at) = crate::x6::Bld { class: crate::bld6::MEDIUM, levels: 2, ..crate::x6::Bld::NONE };
        let tank = unit(vehicle);
        let hit = |gun, u: &OtherUnit, elevation| mean(u, gun, Munition::Standard, 1, 2, ground(&board, at, elevation, u));
        assert_eq!([hit(WeaponType::AC20, &tank, 0), hit(WeaponType::MediumLaser, &tank, 0), hit(WeaponType::MachineGun, &tank, 0)], [16., 1., 0.]);
        assert_eq!(hit(WeaponType::AC20, &tank, 2), 20.); // on the roof
        let men = unit(Body::Infantry(Platoon { initial_men: 28, men: 28, shooting_strength: 28, armor: "a".into(), damage_divisor: (1, 1),
            mechanised: false, dug_in: 0, taking_cover: false }));
        assert_eq!(hit(WeaponType::AC20, &men, 0), 0.);
        assert!(hit(WeaponType::AC20, &men, 2) > 0.);
    }
}
