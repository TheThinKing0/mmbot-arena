//! CASE II, composite and reinforced structure. The cases of fixture group E6D, each printed as an observation line.
use bot_sim::combat::{apply_damage, apply_internal_explosion, trigger_ammo_explosion};
use bot_sim::hex::Board;
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::{struct6, move_rules, attack_rules, game_rules};


fn on<T>(f: impl FnOnce() -> T) -> T {
    move_rules::set_all_off(false);
    attack_rules::set_all_off(false);
    game_rules::set_all_off(false);
    game_rules::set_options(None);
    f()
}

fn board() -> Board {
    Board::new_flat(16, 16)
}

/// Armour in the simulator's order: HD, CT, LT, RT, LA, RA, LL, RL, rear CT, LT, RT.
fn unit(kind: u8, armor: [u8; 11]) -> Mech {
    let mut m = Mech::new_empty(0, 0, 255, "Test", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, armor, [true; 2], [true; 2]);
    m.x6_mut().structure_kind = kind;
    m
}

const FULL: [u8; 11] = [9, 20, 20, 20, 14, 14, 20, 20, 15, 15, 15];

/// The generator whose next 2D6 results are `rolls`.
fn dice(rolls: &[u8]) -> Rng {
    (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        rolls.iter().all(|&x| r.roll_2d6() == x)
    }).unwrap()
}

/// Dice drawn between two states of a generator.
fn drawn(mut from: Rng, to: &Rng) -> usize {
    let end = format!("{to:?}");
    (0..1000).find(|_| { let same = format!("{from:?}") == end; from.next_u64(); same }).unwrap()
}

fn say(id: &str, fields: &[(&str, String, &str)]) {
    let shown: Vec<String> = fields.iter().map(|(k, v, _)| format!("\"{k}\": {v}")).collect();
    println!("{{\"id\": \"e6d-{id}\", \"observed\": {{{}}}}}", shown.join(", "));
    for (k, got, want) in fields {
        assert_eq!(got, want, "{id}: {k}");
    }
}

fn fill(m: &mut Mech, loc: usize) {
    while m.crit_counts[loc] < 12 && (m.crit_counts[loc] < 6 || !matches!(loc, LOC_LL | LOC_RL | LOC_HD)) {
        m.push_crit(loc, CritSlot::Inert);
    }
}

fn hits(m: &Mech, loc: usize) -> usize {
    m.crit_hit[loc].iter().filter(|&&h| h).count()
}

fn blast(m: &mut Mech, loc: usize, points: u32, rng: &mut Rng) {
    on(|| apply_internal_explosion(&board(), m, loc, points, false, rng));
}

fn hit(m: &mut Mech, loc: usize, points: u32, rng: &mut Rng) {
    on(|| apply_damage(&board(), m, loc, false, points, false, false, false, rng));
}

#[test]
fn case_ii_explosions() {
    let quiet = || dice(&[2, 2, 2]);
    for (id, from, loc, points, armor, structure, vented) in [
        ("case2-torso", LOC_LT, LOC_LT, 400, "rear_armour_lost", 12, "10"),
        ("case2-arm", LOC_LA, LOC_LA, 400, "armour_lost", 9, "10"),
        ("case2-small", LOC_LT, LOC_LT, 6, "rear_armour_lost", 12, "5"),
        ("case2-transfer", LOC_LA, LOC_LT, 400, "rear_armour_lost", 12, "10"),
    ] {
        let mut m = unit(0, FULL);
        m.has_case_ii[loc] = true;
        m.internal[loc] = structure;
        let panel = struct6::facing(loc, true);
        let before = m;
        blast(&mut m, from, points, &mut quiet());
        say(id, &[
            ("structure_lost", (before.internal[loc] - m.internal[loc]).to_string(), "1"),
            (armor, (before.armor[panel] - m.armor[panel]).to_string(), vented),
            ("transferred", (before.internal[LOC_CT] - m.internal[LOC_CT]).to_string(), "0"),
        ]);
    }
    let mut m = unit(0, FULL);
    m.has_case_ii[LOC_LT] = true;
    m.internal[LOC_LT] = 1;
    blast(&mut m, LOC_LT, 400, &mut quiet());
    say("case2-last-pip", &[
        ("structure_lost", m.damage_taken_this_phase.to_string(), "1"),
        ("rear_armour_lost", (m.damage_taken_this_phase - 1).to_string(), "0"),
        ("transferred", (18 - m.internal[LOC_CT]).to_string(), "0"),
        ("location_destroyed", (m.internal[LOC_LT] == 0).to_string(), "true"),
    ]);
}

#[test]
fn case_ii_checks() {
    let mut ids = vec![];
    for (key, explosion, roll, want) in [
        ("explosion-8", true, 8, "0"), ("explosion-9", true, 9, "1"), ("explosion-12", true, 12, "2"), ("weapon-8", false, 8, "1"),
    ] {
        let mut m = unit(0, FULL);
        m.has_case_ii[LOC_LT] = true;
        fill(&mut m, LOC_LT);
        if explosion {
            blast(&mut m, LOC_LT, 400, &mut dice(&[roll]));
        } else {
            m.armor[LOC_LT] = 0;
            hit(&mut m, LOC_LT, 5, &mut dice(&[roll]));
        }
        let id = format!("case2-critical-{key}");
        say(&id, &[("critical_hits", hits(&m, LOC_LT).to_string(), want)]);
        ids.push(id);
    }
    for (roll, want) in [(8, "0"), (9, "1")] {
        let mut m = unit(0, FULL);
        m.has_case_ii[LOC_LT] = true;
        m.internal[LOC_LT] = 1;
        for _ in 0..2 {
            let i = m.num_ammo;
            m.ammo[i as usize] = AmmoBin { wtype: WeaponType::MachineGun, loc: LOC_LT as u8, shots: 200, destroyed: false,
                munition: Munition::Standard };
            m.num_ammo += 1;
            m.push_crit(LOC_LT, CritSlot::Ammo(i));
        }
        on(|| trigger_ammo_explosion(&board(), &mut m, 0, false, &mut dice(&[roll])));
        // The second bin's own explosion is a second pilot hit.
        say(&format!("case2-destroyed-second-bin-{roll}"), &[("critical_hits", (m.pilot_hits - 1).to_string(), want)]);
    }
    assert_eq!(ids.len(), 4);
}

#[test]
fn caps_come_before_the_structure() {
    for (id, kind, case, want) in [
        ("cap-composite-ii", 1, 2, "2"), ("cap-composite-i", 1, 1, "20"), ("cap-composite-none", 1, 0, "40"),
        ("cap-reinforced-none", 2, 0, "10"), ("cap-reinforced-i", 2, 1, "5"),
    ] {
        let mut m = unit(kind, FULL);
        m.internal[LOC_CT] = 45;
        m.has_case[LOC_CT] = case == 1;
        m.has_case_ii[LOC_CT] = case == 2;
        blast(&mut m, LOC_CT, 400, &mut dice(&[2]));
        say(id, &[("structure_lost", (45 - m.internal[LOC_CT]).to_string(), want)]);
        // Core p.96: a location that survives the capped explosion vents its rear armour.
        assert_eq!(m.armor[ARMOR_CTR], if case == 0 { 0 } else { 5 }, "{id}");
    }
}

#[test]
fn composite_last_pip() {
    for (id, points, next, armour, structure, checks) in [
        ("composite-last-pip-armoured", 3, 10, "0", "0", "0"),
        ("composite-last-pip-bare", 3, 0, "0", "1", "1"),
        ("composite-transfer", 4, 10, "1", "0", "0"),
    ] {
        let mut m = unit(struct6::COMPOSITE, FULL);
        m.armor[LOC_LA] = 0;
        m.internal[LOC_LA] = 5;
        m.armor[LOC_LT] = next;
        let (before, mut rng) = (m, dice(&[2]));
        let start = rng;
        hit(&mut m, LOC_LA, points, &mut rng);
        say(id, &[
            ("structure_lost", (5 - m.internal[LOC_LA]).to_string(), "5"),
            ("next_armour_lost", (next - m.armor[LOC_LT]).to_string(), armour),
            ("next_structure_lost", (before.internal[LOC_LT] - m.internal[LOC_LT]).to_string(), structure),
            ("critical_checks", (drawn(start, &rng) / 2).to_string(), checks),
        ]);
        assert_eq!(m.x6().structure_half, 0, "{id}");
    }
}

/// Core p.205: an explosion shares the last point too, unless the location it leaves has CASE; the pips are conserved.
#[test]
fn composite_last_pip_in_an_explosion() {
    for (cased, lost) in [(false, 40 - 5), (true, 0)] {
        let mut m = unit(struct6::COMPOSITE, FULL);
        m.internal[LOC_LA] = 5;
        m.internal[LOC_LT] = 60;
        m.has_case[LOC_LA] = cased;
        blast(&mut m, LOC_LA, 400, &mut dice(&[2]));
        assert_eq!(60 - m.internal[LOC_LT], lost);
    }
    // A shared point cut again by CASE II there is a whole point.
    let mut m = unit(struct6::COMPOSITE, FULL);
    m.internal[LOC_LA] = 5;
    m.has_case_ii[LOC_LT] = true;
    blast(&mut m, LOC_LA, 400, &mut dice(&[2]));
    assert_eq!(13 - m.internal[LOC_LT], 2);
    // One shared point alone marks one pip.
    let mut m = unit(struct6::COMPOSITE, FULL);
    m.internal[LOC_LA] = 5;
    m.has_case_ii[LOC_LT] = true;
    blast(&mut m, LOC_LA, 3, &mut dice(&[2]));
    assert_eq!(13 - m.internal[LOC_LT], 1);
}

#[test]
fn reinforced_structure() {
    let mut m = unit(struct6::REINFORCED, FULL);
    m.armor[LOC_LL] = 0;
    let gone: Vec<u8> = [3, 1].into_iter().map(|points| {
        let (mut rng, was) = (dice(&[2]), dice(&[2]));
        hit(&mut m, LOC_LL, points, &mut rng);
        assert_eq!(drawn(was, &rng), 2, "each hit makes one check");
        13 - m.internal[LOC_LL]
    }).collect();
    say("reinforced-half", &[("structure_pips_after_each", format!("{gone:?}"), "[1, 2]")]);
    // 13 pips take 26 points; the 27th goes on.
    let mut m = unit(struct6::REINFORCED, FULL);
    m.armor[LOC_LL] = 0;
    hit(&mut m, LOC_LL, 27, &mut dice(&[2]));
    assert_eq!((m.internal[LOC_LL], m.armor[LOC_LT]), (0, 19));

    for (roll, want) in [(8, "0"), (9, "1"), (12, "2")] {
        let mut m = unit(struct6::REINFORCED, FULL);
        m.armor[LOC_LA] = 0;
        fill(&mut m, LOC_LA);
        hit(&mut m, LOC_LA, 5, &mut dice(&[roll]));
        say(&format!("reinforced-critical-{roll}"), &[
            ("critical_hits", hits(&m, LOC_LA).to_string(), want),
            ("limb_blown_off", (m.internal[LOC_LA] == 0).to_string(), "false"),
        ]);
    }
    for (roll, want) in [(9, "0"), (10, "1")] {
        let mut m = unit(struct6::REINFORCED, FULL);
        m.has_case_ii[LOC_LT] = true;
        fill(&mut m, LOC_LT);
        blast(&mut m, LOC_LT, 400, &mut dice(&[roll]));
        say(&format!("reinforced-case2-{roll}"), &[("critical_hits", hits(&m, LOC_LT).to_string(), want)]);
    }
}

/// J-E6d: MegaMek counts the points of a hit on composite structure that survives; Core counts the pips.
#[test]
fn phase_damage_counts_pips() {
    for (key, kind, armour, points, pips, psr) in [
        ("composite", 1, 10, 15, "20", "true"), ("composite-short", 1, 10, 14, "18", "false"),
        ("reinforced-20", 2, 19, 20, "19", "false"), ("reinforced-21", 2, 19, 21, "20", "true"),
        ("standard", 0, 19, 20, "20", "true"),
    ] {
        let mut m = unit(kind, FULL);
        m.armor[LOC_RT] = armour;
        m.internal[LOC_RT] = 20;
        hit(&mut m, LOC_RT, points, &mut dice(&[2]));
        let pips_gone = u32::from(armour - m.armor[LOC_RT]) + u32::from(20 - m.internal[LOC_RT]);
        assert_eq!(pips_gone, u32::from(m.damage_taken_this_phase), "{key}");
        say(&format!("psr-{key}"), &[
            ("pips_lost", pips_gone.to_string(), pips),
            ("damage_psr", (m.damage_taken_this_phase >= 20).to_string(), psr),
        ]);
    }
}

/// A unit of a design without new equipment has no record, and its phase damage is the points of the hit.
#[test]
fn standard_structure_keeps_the_old_way() {
    let mut m = unit(0, FULL);
    assert!(m.x6_empty());
    m.armor[LOC_LL] = 0;
    hit(&mut m, LOC_LL, 5, &mut dice(&[2]));
    assert_eq!((m.internal[LOC_LL], m.damage_taken_this_phase), (8, 5));
    assert!(m.x6_empty());
}

#[test]
fn the_bots_price_structure_and_case_ii() {
    on(|| {
        let points = |kind: u8| struct6::structure_points(&unit(kind, FULL), LOC_LL);
        assert_eq!((points(0), points(1), points(2)), (13.0, 7.0, 26.0));
        let mut m = unit(0, FULL);
        m.has_case_ii[LOC_LT] = true;
        assert_eq!(struct6::blast_cost(&m, LOC_LT, 400), 11.0);
        assert_eq!(struct6::blast_cost(&m, LOC_RT, 400), 13.0 + 20.0 + 15.0 + 9.0 + 14.0 + 7.0 + 15.0);
        assert_eq!(struct6::blast_cost(&m, LOC_CT, 400), bot_sim::displace::remaining_points(&m));
        assert_eq!(struct6::heat_blast_share(&m), 1.0, "no ammunition");
        m.ammo[0] = AmmoBin { wtype: WeaponType::MachineGun, loc: LOC_LT as u8, shots: 200, destroyed: false,
            munition: Munition::Standard };
        m.num_ammo = 1;
        // For standard structure the bots' score stays that of main, CASE II or not.
        assert_eq!(struct6::heat_blast_share(&m), 1.0);
        m.x6_mut().structure_kind = struct6::REINFORCED;
        m.has_case_ii[LOC_LT] = false;
        assert!(struct6::heat_blast_share(&m) < 1.0);
    });
}
