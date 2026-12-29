// Each calculated figure against the simulator itself: the same position played many times with real dice.
use super::*;
use crate::combat::{resolve_heat_phase, resolve_weapon_phase, WeaponDeclaration};
use crate::hex::FIRE_OLD;
use crate::mech::{WeaponType, LOC_CT, LOC_HD, LOC_LT, LOC_RA, LOC_RT};
use crate::new_design_checks::{duel, plain, read};
use crate::rng::Rng;

/// Throws for each figure: DIRECT_ROLLS, or 20,000. The figures reported with the code were checked on 100,000.
fn rolls() -> u64 {
    std::env::var("DIRECT_ROLLS").ok().and_then(|x| x.parse().ok()).unwrap_or(20_000)
}

/// A share found in `n` throws against its calculated chance `p`: within 3.5 standard errors.
fn share_is(what: &str, found: u64, n: u64, p: f32) {
    let (p, share) = (f64::from(p), found as f64 / n as f64);
    let error = (p * (1.0 - p) / n as f64).sqrt();
    println!("{what}: calculated {p:.4}, rolled {share:.4} +- {error:.4} ({n} throws)");
    assert!((share - p).abs() <= 3.5 * error + 1e-9, "{what}: {p} calculated, {share} rolled, error {error}");
}

/// A 55-ton 'Mech with these weapons, a ton of ammunition for each that needs it, and cooling to fire them all.
fn armed(guns: &[WeaponType], gunnery: u8) -> Mech {
    let mut m = plain();
    for (k, &g) in guns.iter().enumerate() {
        m.add_weapon(g, [LOC_RT, LOC_LT, LOC_RA, crate::mech::LOC_LA][k % 4], false).unwrap();
        if g.spec().uses_ammo {
            m.add_ammo(g, crate::mech::LOC_LL, 1);
        }
    }
    (m.gunnery, m.active_heat_sinks) = (gunnery, 40);
    m
}

fn rules() {
    crate::move_rules::set_all_off(false);
    crate::attack_rules::set_all_off(false);
    crate::game_rules::set_all_off(false);
    crate::game_rules::set_options(None);
}

/// Keys on for one test.
struct Keys(Option<u8>);
impl Keys {
    fn on(mask: u8) -> Keys { Keys(swap(Some(mask))) }
}
impl Drop for Keys {
    fn drop(&mut self) { swap(self.0); }
}

/// Mean and standard error of the damage that the weapons of volley `d` of unit 0 do to unit 1: not that of a fall after it.
fn rolled(b: &Board, ms: &[Mech], d: WeaponDeclaration) -> (f64, f64) {
    let (mut sum, mut squares) = (0.0, 0.0);
    for seed in 0..rolls() {
        let mut after = ms.to_vec();
        resolve_weapon_phase(&mut b.clone(), &mut after, &[d], &mut Rng::new(seed * 7919 + 11));
        let lost = f64::from(after[0].total_damage_dealt - ms[0].total_damage_dealt);
        sum += lost;
        squares += lost * lost;
    }
    let (n, mean) = (rolls() as f64, sum / rolls() as f64);
    (mean, ((squares / n - mean * mean) / n).sqrt())
}

fn volley(b: &Board, ms: &[Mech], cap: i32) -> (f32, WeaponDeclaration) {
    let s = crate::bot::best_salvo_vs_target_full_ex(b, ms, 0, None, 1, None, cap, None);
    let mut d = WeaponDeclaration::hold(0);
    (d.target_idx, d.weapon_mask, d.torso_twist, d.single_mask, d.other_load) = (1, s.mask, s.twist, s.single_mask, s.other_load);
    (s.edmg, d)
}

/// A target that nothing here can break, with one anti-missile system in each of `systems` and `rounds` rounds.
fn shielded(systems: &[usize], rounds: u16) -> Mech {
    let mut put: Vec<(usize, &str, usize)> = systems.iter().map(|&l| (l, "ISAntiMissileSystem", 1)).collect();
    put.push((LOC_LT, "ISAMS Ammo", 1));
    let mut t = read(&[], &put).unwrap();
    assert_eq!(usize::from(t.num_ams()), systems.len());
    t.armor = [200; 11];
    // every round is in the one bin
    let bin = (0..t.num_ammo as usize).find(|&i| t.ammo[i].wtype.is_ams_ammo()).unwrap();
    t.ammo[bin].shots = rounds;
    t.count_ams_ammo();
    t
}

fn launchers(put: &[(usize, &'static str, usize)]) -> Mech {
    let mut a = read(&[], put).unwrap();
    a.gunnery = 4;
    a
}

/// `direct::AMS`: the expected damage of the chosen volley is what the dice give, whichever launchers the systems meet.
#[test]
fn a_volley_at_an_anti_missile_system_is_worth_what_it_rolls() {
    rules();
    let big = [(LOC_RT, "LRM 20", 5), (LOC_LT, "LRM 15", 3), (LOC_RA, "LRM 10", 2), (LOC_RT, "IS Ammo LRM-20", 1), (LOC_LT, "IS Ammo LRM-15", 1),
        (LOC_RA, "IS Ammo LRM-10", 1)];
    let short = [(LOC_RT, "ISStreakSRM6", 2), (LOC_LT, "SRM 6", 2), (LOC_RA, "SRM 4", 1), (LOC_RT, "IS Ammo Streak SRM-6", 1), (LOC_LT, "IS Ammo SRM-6", 1),
        (LOC_RA, "IS Ammo SRM-4", 1)];
    let cases: [(&str, Vec<(usize, &'static str, usize)>, Mech, i16, i32); 6] = [
        ("three racks, one system", big.to_vec(), shielded(&[LOC_RT], 12), 8, 99),
        ("three racks, two systems", big.to_vec(), shielded(&[LOC_RT, LOC_LT], 12), 8, 99),
        ("three racks, one round left", big.to_vec(), shielded(&[LOC_RT], 1), 8, 99),
        ("three racks at long range, one system", big.to_vec(), shielded(&[LOC_RT], 12), 16, 99),
        ("short racks and a streak, one system", short.to_vec(), shielded(&[LOC_RT], 12), 3, 99),
        ("heat for two racks only, one system", big.to_vec(), shielded(&[LOC_RT], 12), 8, 0),
    ];
    for (what, put, target, dist, cap) in cases {
        let (b, ms) = duel(launchers(&put), target, dist);
        let (plain_worth, _) = volley(&b, &ms, cap);
        let _keys = Keys::on(AMS);
        let (worth, d) = volley(&b, &ms, cap);
        assert!(d.weapon_mask != 0 && worth < plain_worth - 0.5, "{what}: {worth} with the systems, {plain_worth} without");
        let (mean, error) = rolled(&b, &ms, d);
        println!("{what}: calculated {worth:.3}, rolled {mean:.3} +- {error:.3} ({} volleys); without the systems {plain_worth:.3}", rolls());
        assert!((f64::from(worth) - mean).abs() < 3.5 * error + 0.005, "{what}: {worth} calculated, {mean} rolled, error {error}");
    }
}

/// Without a system, and with the key off, nothing changes.
#[test]
fn no_system_no_difference() {
    rules();
    let put = [(LOC_RT, "LRM 20", 5), (LOC_RT, "IS Ammo LRM-20", 1)];
    let (b, mut ms) = duel(launchers(&put), plain(), 8);
    ms[1].armor = [200; 11];
    let (off, _) = volley(&b, &ms, 99);
    let _keys = Keys::on(AMS);
    let (on, d) = volley(&b, &ms, 99);
    assert_eq!(off, on);
    let (mean, error) = rolled(&b, &ms, d);
    assert!((f64::from(on) - mean).abs() < 3.5 * error + 0.005, "{on} calculated, {mean} rolled");
}

/// `direct::HEAT_SUM`: the heat a planner expects at the end of the turn is the heat the Heat Phase leaves. Without the key
/// it is not, for double heat sinks in the legs in Depth 1 and for heat from outside.
#[test]
fn the_heat_forecast_is_what_the_heat_phase_does() {
    rules();
    crate::game_rules::set_options(Some(crate::game_rules::RulesOptions { fire: true, ..crate::game_rules::RulesOptions::from_switches() }));
    let stand = |water: u8, fire: bool, magma: u8, entered: u8, legs: u8, doubles: bool| {
        let (mut b, mut ms) = duel(plain(), plain(), 5);
        let h = b.get_mut(ms[0].pos);
        (h.water, h.magma) = (water, magma);
        if fire { h.fire = FIRE_OLD; }
        let m = &mut ms[0];
        (m.leg_heat_sinks, m.double_heat_sinks, m.heat, m.movement_heat, m.moved_this_turn) = (legs, doubles, 6, 2, true);
        m.outside_heat = crate::fire_smoke::ENTRY_HEAT * entered;
        (b, ms)
    };
    let cases = [
        ("dry", stand(0, false, 0, 0, 2, true), false),
        ("single sinks in Depth 1", stand(1, false, 0, 0, 2, false), false),
        ("double sinks in Depth 1", stand(1, false, 0, 0, 2, true), true),
        ("four double sinks in Depth 1", stand(1, false, 0, 0, 4, true), true),
        ("Depth 2", stand(2, false, 0, 0, 2, true), false),
        ("a burning hex", stand(0, true, 0, 0, 0, false), true),
        ("two burning hexes entered", stand(0, false, 0, 2, 0, false), true),
        ("fire entered and underfoot, in Depth 1", stand(1, true, 0, 3, 2, true), true),
        ("molten ground", stand(0, false, 2, 0, 0, false), true),
    ];
    for (what, (b, ms), faulty) in cases {
        for weapons in [0u8, 9, 20] {
            let forecast = |m: &Mech| {
                let (base, cooling) = crate::queen_planner::heat_base_and_cooling(&b, m);
                (base + i32::from(weapons) - cooling).max(0)
            };
            let mut after = ms.clone();
            after[0].weapon_heat_this_turn = weapons;
            resolve_heat_phase(&b, &mut after, &mut Rng::new(3));
            let real = i32::from(after[0].heat);
            let old = forecast(&ms[0]);
            let _keys = Keys::on(HEAT_SUM);
            let new = forecast(&ms[0]);
            println!("{what}, {weapons} weapon heat: the phase leaves {real}; forecast {new}, without the key {old}");
            assert_eq!(new, real, "{what}, {weapons} weapon heat");
            // The old sum is wrong only where it says so, and only where the heat does not end at 0 either way.
            assert!(faulty || old == real, "{what}: {old} without the key, {real} real");
            assert!(!faulty || old != real || real == 0, "{what}: the fault does not show");
        }
    }
}

/// `direct::HEAT_SCALE`: the chances that the price of a unit's own heat is made of are those of the Heat Phase.
#[test]
fn the_heat_scale_is_what_the_heat_phase_rolls() {
    rules();
    let n = rolls();
    for heat in [13i16, 14, 17, 18, 22, 26, 29, 30] {
        let (b, mut ms) = duel(armed(&[WeaponType::LRM10], 4), plain(), 5);
        (ms[0].active_heat_sinks, ms[0].heat) = (0, heat);
        let (mut down, mut blown) = (0, 0);
        for seed in 0..n {
            let mut after = ms.clone();
            resolve_heat_phase(&b, &mut after, &mut Rng::new(seed * 104_729 + 5));
            assert_eq!(after[0].heat, heat);
            down += u64::from(after[0].shutdown);
            blown += u64::from(!after[0].alive || after[0].ammo[..after[0].num_ammo as usize].iter().any(|a| a.destroyed));
        }
        share_is(&format!("shutdown at heat {heat}"), down, n, crate::heat_worth::shutdown_chance(heat.into()));
        share_is(&format!("ammunition explosion at heat {heat}"), blown, n, crate::heat_worth::explosion_chance(heat.into()));
    }
}

/// With the key the volley is chosen by what its heat costs one turn ahead, without a cap: the weapon heat fired by the cap of 13
/// and by the price, for a few units. Printed for the record; the price must not fire a unit into a likely shutdown.
#[test]
fn the_heat_scale_chooses_the_volley() {
    rules();
    use WeaponType::*;
    let fired = |b: &Board, ms: &[Mech]| {
        let d = crate::queen_bot::choose_queen_weapon_declaration(b, ms, 0);
        let heat = (0..ms[0].num_weapons as usize).filter(|w| d.weapon_mask >> w & 1 == 1)
            .map(|w| i32::from(ms[0].weapons[w].wtype.spec().heat) * i32::from(crate::combat::rapid_fire_shots(&ms[0], w, d.single_mask >> w & 1 == 1))).sum::<i32>();
        let (base, cooling) = crate::queen_planner::heat_base_and_cooling(b, &ms[0]);
        (heat, (base + heat - cooling).max(0))
    };
    let energy = vec![PPC, PPC, LargeLaser, MediumLaser, MediumLaser];
    let mixed = vec![AC10, LRM15, LargeLaser, MediumLaser, MediumLaser, MediumLaser];
    let hot_guns = vec![ERPPC, ERPPC, ERLargeLaser, MediumLaser, MediumLaser, MediumLaser, MediumLaser];
    let cases: [(&str, &Vec<WeaponType>, u8, i16, i16, u8); 9] = [
        ("energy, 10 sinks, cool", &energy, 10, 0, 5, 0),
        ("energy, 10 sinks, at heat 12", &energy, 10, 12, 5, 0),
        ("energy, 16 sinks, cool", &energy, 16, 0, 5, 0),
        ("energy, 10 sinks, cool, target nearly dead", &energy, 10, 0, 5, 1),
        ("guns with ammunition, 10 sinks, cool", &mixed, 10, 0, 7, 0),
        ("guns with ammunition, 10 sinks, at heat 10", &mixed, 10, 10, 7, 0),
        ("ER guns, 12 sinks, cool", &hot_guns, 12, 0, 4, 0),
        ("ER guns, 12 sinks, at heat 8", &hot_guns, 12, 8, 4, 0),
        ("ER guns, 20 sinks, at heat 8", &hot_guns, 20, 8, 4, 0),
    ];
    let mut tally = [[0; 3]; 3];
    for (what, guns, sinks, heat, dist, dying) in cases {
        let (b, mut ms) = duel(armed(guns, 4), armed(&[MediumLaser], 4), dist);
        (ms[0].active_heat_sinks, ms[0].heat, ms[0].movement_heat, ms[0].moved_this_turn) = (sinks, heat, 1, true);
        if dying == 1 { ms[1].armor = [1; 11]; ms[1].internal = [2; 8]; }
        let capped = fired(&b, &ms);
        let _keys = Keys::on(HEAT_SCALE);
        let mut line = format!("{what}: the cap fires {} heat and ends at {}", capped.0, capped.1);
        for (k, percent) in [100u8, 70, 50].into_iter().enumerate() {
            let was = swap_heat_next(Some(percent));
            let priced = fired(&b, &ms);
            swap_heat_next(was);
            line += &format!("; next turn at {percent}%: {} and {}", priced.0, priced.1);
            tally[k][usize::from(priced.0 > capped.0) + 2 * usize::from(priced.0 < capped.0)] += 1;
            assert!(priced.1 < 30, "{what}: ends at {}", priced.1);
        }
        println!("{line}");
    }
    println!("as the cap, hotter, cooler of 9: next turn at 100% {:?}, at 70% {:?}, at 50% {:?}", tally[0], tally[1], tally[2]);
}

/// `direct::TWENTY`: the chance that a volley does 20 points or more is the share of volleys that do, for single shots, missile
/// groups, rapid fire and partial cover; and the roll after it fails as often as calculated.
#[test]
fn twenty_points_as_often_as_calculated() {
    rules();
    use WeaponType::*;
    let n = rolls();
    let cases: [(&str, Vec<WeaponType>, i16, u8); 6] = [
        ("PPC, two large and two medium lasers", vec![PPC, LargeLaser, LargeLaser, MediumLaser, MediumLaser], 3, 0),
        ("two racks of 15 and one of 6", vec![LRM15, LRM15, SRM6], 7, 0),
        ("AC/20 and three medium lasers", vec![AC20, MediumLaser, MediumLaser, MediumLaser], 3, 0),
        ("two Ultra AC/5 and a PPC", vec![UAC5, UAC5, PPC, MediumLaser], 5, 0),
        ("PPC and lasers at a target standing in Depth 1", vec![PPC, LargeLaser, LargeLaser, MediumLaser, MediumLaser], 3, 1),
        ("racks at a target standing in Depth 1", vec![LRM15, LRM15, SRM6, MediumLaser], 7, 1),
    ];
    for (what, guns, dist, water) in cases {
        let (mut b, mut ms) = duel(armed(&guns, 3), plain(), dist);
        b.get_mut(ms[1].pos).water = water;
        ms[1].armor = [200; 11];
        let (_, d) = volley(&b, &ms, 99);
        assert_eq!(d.weapon_mask.count_ones(), guns.len() as u32, "{what}");
        let mut sum = Twenty::default();
        sum.declared(&b, &ms, &d);
        // The planners' own way to the same figure.
        let los = crate::los::compute_los(&b, ms[0].pos, ms[0].prone, ms[1].pos, ms[1].prone);
        assert_eq!(los.partial_cover, water == 1, "{what}");
        let mut planned = Twenty::default();
        planned.volley(&b, &ms[0], &ms[1], d.weapon_mask, d.single_mask, d.torso_twist, los, None, false);
        assert!((planned.chance() - sum.chance()).abs() < 1e-6, "{what}: {} and {}", planned.chance(), sum.chance());
        assert!((sum.0.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        let mut twenty = 0;
        for seed in 0..n {
            let mut after = ms.to_vec();
            resolve_weapon_phase(&mut b.clone(), &mut after, &[d], &mut Rng::new(seed * 7919 + 11));
            twenty += u64::from(after[0].total_damage_dealt - ms[0].total_damage_dealt >= 20);
        }
        share_is(what, twenty, n, sum.chance());
    }
    // The roll at +1.
    let stands = |gyro: u8, leg: u8, ice: bool| {
        let (mut b, mut ms) = duel(plain(), plain(), 5);
        (ms[1].gyro_hits, ms[1].leg_upper_lower_hits[0], ms[1].piloting) = (gyro, leg, 5);
        if ice { b.get_mut(ms[1].pos).ice = Some(1); }
        (b, ms)
    };
    for (what, (b, ms)) in [("sound", stands(0, 0, false)), ("a gyro hit", stands(1, 0, false)), ("a leg actuator", stands(0, 1, false)), ("on ice", stands(0, 0, true))] {
        let mut falls = 0;
        for seed in 0..n {
            falls += u64::from(!crate::combat::roll_psr_at(&b, &ms[1], ms[1].pos, 1, &mut Rng::new(seed * 31 + 7)));
        }
        share_is(&format!("the roll after 20 points, {what}"), falls, n, fails_after_twenty(&b, &ms, &ms[1]));
    }
}

/// The chance of a kill against the share of rolled volleys that kill, for the ways a 'Mech dies in a Weapon Attack Phase:
/// `aim_plan::kill_chance` as released (it chooses the aimed shots), and counted roll by roll (`direct::KILL_ROLLS`,
/// `kill_rolls`). Printed with the difference in standard errors; the figures of 100,000 volleys are in
/// docs/ideas/DIRECT_CALCULATIONS.md.
#[test]
fn kills_as_often_as_calculated() {
    rules();
    use WeaponType::*;
    let n = rolls();
    // The target has a gun: a unit without one is taken off the field as soon as it cannot move.
    let hurt = |f: &dyn Fn(&mut Mech)| { let mut t = armed(&[MediumLaser], 4); f(&mut t); t };
    let lasers = vec![PPC, LargeLaser, LargeLaser, MediumLaser, MediumLaser];
    let racks = vec![LRM15, LRM15, SRM6, MediumLaser];
    let cases: Vec<(&str, Vec<WeaponType>, Mech, i16, u8)> = vec![
        ("a fresh target", lasers.clone(), hurt(&|_| ()), 3, 3),
        ("a fresh target from behind", lasers.clone(), hurt(&|_| ()), 3, 0),
        ("an open center torso", lasers.clone(), hurt(&|t| { t.armor[LOC_CT] = 0; t.internal[LOC_CT] = 8; }), 3, 3),
        ("a thin center torso, missiles", racks.clone(), hurt(&|t| { t.armor[LOC_CT] = 4; t.internal[LOC_CT] = 6; }), 7, 3),
        ("a bare head", vec![AC20, PPC, MediumLaser, MediumLaser], hurt(&|t| { t.armor[LOC_HD] = 0; }), 3, 3),
        ("a thin head: cockpit hits", lasers.clone(), hurt(&|t| { t.armor[LOC_HD] = 2; }), 3, 3),
        ("two engine hits", lasers.clone(), hurt(&|t| { t.engine_hits = 2; t.armor[LOC_CT] = 2; }), 3, 3),
        ("one engine hit, open center torso", lasers.clone(), hurt(&|t| { t.engine_hits = 1; t.armor[LOC_CT] = 0; }), 3, 3),
        ("ammunition in an open side torso", lasers.clone(), hurt(&|t| { t.add_ammo(LRM15, LOC_LT, 2); t.armor[LOC_LT] = 0; }), 3, 3),
        ("the same with CASE", lasers.clone(), hurt(&|t| { t.add_ammo(LRM15, LOC_LT, 2); t.armor[LOC_LT] = 0; t.has_case[LOC_LT] = true; }), 3, 3),
        ("ammunition in an open side torso, missiles", racks.clone(), hurt(&|t| { t.add_ammo(LRM15, LOC_LT, 2); t.armor[LOC_LT] = 0; }), 7, 3),
        ("through a side torso that is nearly gone", lasers.clone(),
            hurt(&|t| { t.armor[LOC_LT] = 0; t.internal[LOC_LT] = 2; t.armor[LOC_CT] = 0; t.internal[LOC_CT] = 9; t.internal[crate::mech::LOC_LA] = 0; }), 3, 3),
        ("an XL engine and a thin side torso", lasers.clone(), hurt(&|t| { t.engine_type = crate::mech::EngineType::ISXL; t.armor[LOC_LT] = 3; t.internal[LOC_LT] = 6; }), 3, 3),
        // Guns in three places: with one gun this set-up measured the removal of an immobile unit without a weapon (Core p.99).
        ("the last leg", lasers.clone(), {
            let mut t = armed(&[MediumLaser, MediumLaser, MediumLaser], 4);
            t.internal[crate::mech::LOC_LL] = 0; t.armor[crate::mech::LOC_RL] = 0; t.internal[crate::mech::LOC_RL] = 4; t.prone = true;
            t
        }, 3, 3),
        ("beside the 16: the last leg of a unit with one gun", lasers.clone(), hurt(&|t| { t.internal[crate::mech::LOC_LL] = 0; t.armor[crate::mech::LOC_RL] = 0; t.internal[crate::mech::LOC_RL] = 4; t.prone = true; }), 3, 3),
        ("a MechWarrior with five hits", lasers.clone(), hurt(&|t| { t.pilot_hits = 5; }), 3, 3),
        ("a MechWarrior with four hits, missiles", racks.clone(), hurt(&|t| { t.pilot_hits = 4; }), 7, 3),
    ];
    let (mut worst, mut worst_old) = (("", 0.0f64), ("", 0.0f64));
    let (mut sum_new, mut sum_old) = (0.0, 0.0);
    for (what, guns, target, dist, facing) in cases {
        let (b, mut ms) = duel(armed(&guns, 3), target, dist);
        ms[1].facing = facing;
        let (_, d) = volley(&b, &ms, 99);
        let old = kill_chance_between(&b, &ms, 0, &ms[0], 1, &ms[1], d.weapon_mask, d.torso_twist);
        let new = {
            let _keys = Keys::on(KILL_ROLLS);
            kill_chance_between(&b, &ms, 0, &ms[0], 1, &ms[1], d.weapon_mask, d.torso_twist)
        };
        let mut dead = 0;
        let mut why = std::collections::BTreeMap::new();
        for seed in 0..n {
            let mut after = ms.to_vec();
            resolve_weapon_phase(&mut b.clone(), &mut after, &[d], &mut Rng::new(seed * 7919 + 11));
            let t = &after[1];
            dead += u64::from(!t.alive);
            if !t.alive {
                let cockpit = (0..t.crit_counts[LOC_HD] as usize).any(|k| t.crits[LOC_HD][k] == crate::mech::CritSlot::Cockpit && t.crit_hit[LOC_HD][k]);
                let cause = if t.internal[LOC_CT] == 0 { "center torso" } else if t.engine_hits >= 3 { "engine" } else if cockpit { "cockpit" }
                    else if t.internal[LOC_HD] == 0 { "head" } else if t.pilot_hits >= 6 { "MechWarrior" }
                    else if t.internal[crate::mech::LOC_LL] == 0 && t.internal[crate::mech::LOC_RL] == 0 { "both legs" } else { "other" };
                *why.entry(cause).or_insert(0u64) += 1;
            }
        }
        println!("{what}: killed by {why:?}");
        let share = dead as f64 / n as f64;
        let error = (share * (1.0 - share) / n as f64).sqrt().max(1e-9);
        let (off_new, off_old) = (f64::from(new) - share, f64::from(old) - share);
        println!("{what}: rolled {share:.4} +- {error:.4}; by rolls {new:.4} ({off_new:+.4}, {:+.1} errors); as released {old:.4} ({off_old:+.4}, {:+.1} errors)",
            off_new / error, off_old / error);
        if what.starts_with("beside") { continue; }
        sum_new += off_new.abs();
        sum_old += off_old.abs();
        if off_new.abs() > worst.1 { worst = (what, off_new.abs()); }
        if off_old.abs() > worst_old.1 { worst_old = (what, off_old.abs()); }
    }
    println!("furthest from the rolls: by rolls {:.4} ({}), as released {:.4} ({})", worst.1, worst.0, worst_old.1, worst_old.0);
    println!("mean distance from the rolls: by rolls {:.4}, as released {:.4}", sum_new / 16.0, sum_old / 16.0);
    assert!(sum_new < sum_old, "the count by rolls is no nearer the rolls: {sum_new} against {sum_old}");
}

#[test]
fn heat_sum_counts_bin_heat_once_and_respects_heat_dissipating_armour() {
    rules();
    crate::game_rules::set_options(Some(crate::game_rules::RulesOptions { fire: true, ..crate::game_rules::RulesOptions::from_switches() }));
    let _keys = Keys::on(HEAT_SUM);
    let (mut board, mut units) = duel(plain(), plain(), 5);
    let m = &mut units[0];
    board.get_mut(m.pos).fire = FIRE_OLD;
    m.active_heat_sinks = 0;
    m.x6_mut().bin_heat = 3;
    m.magma_heat = 4;
    assert_eq!(crate::queen_planner::heat_base_and_cooling(&board, m).0, 7 + i32::from(crate::fire_smoke::burn_heat(board.get(m.pos))));
    m.x6_mut().armor_kind = crate::mech::ARMOR_KIND_HEAT_DISSIPATING;
    assert_eq!(crate::queen_planner::heat_base_and_cooling(&board, m).0, 3);
    resolve_heat_phase(&board, &mut units, &mut Rng::new(7));
    assert_eq!((units[0].heat, units[0].magma_heat, units[0].x6().bin_heat), (3, 0, 0));
}
