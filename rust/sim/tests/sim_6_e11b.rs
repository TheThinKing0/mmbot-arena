//! The special armours. The cases of fixture group E11B, each printed as an observation line.
use bot_sim::armour6::{self, HitClass, Source};
use bot_sim::combat::{self, apply_damage, apply_damage_from, apply_fall, PhysTable, PhysicalDeclaration, PhysicalKind, WeaponDeclaration};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::{boosters, move_rules, attack_rules, game_rules};

const FULL: [u8; 11] = [9, 20, 20, 20, 14, 14, 20, 20, 10, 10, 10];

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

fn unit(kind: u8) -> Mech {
    let mut m = Mech::new_empty(0, 0, 255, "Test", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, FULL, [true; 2], [true; 2]);
    m.x6_mut().armor_kind = kind;
    m
}

fn dice(rolls: &[u8]) -> Rng {
    (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        rolls.iter().all(|&x| r.roll_2d6() == x)
    }).unwrap()
}

fn drawn(mut from: Rng, to: &Rng) -> usize {
    let end = format!("{to:?}");
    (0..1000).find(|_| { let same = format!("{from:?}") == end; from.next_u64(); same }).unwrap()
}

fn say(id: &str, fields: &[(&str, String, &str)]) {
    let shown: Vec<String> = fields.iter().map(|(k, v, _)| format!("\"{k}\": {v}")).collect();
    println!("{{\"id\": \"e11b-{id}\", \"observed\": {{{}}}}}", shown.join(", "));
    for (k, got, want) in fields {
        assert_eq!(got, want, "{id}: {k}");
    }
}

fn fill(m: &mut Mech, loc: usize, slot: CritSlot) {
    while m.crit_counts[loc] < 12 && (m.crit_counts[loc] < 6 || !matches!(loc, LOC_LL | LOC_RL | LOC_HD)) {
        m.push_crit(loc, slot);
    }
}

fn hits(m: &Mech, loc: usize) -> usize {
    m.crit_hit[loc].iter().filter(|&&h| h).count()
}

fn hit(m: &mut Mech, loc: usize, points: u32, from: HitClass, tac: bool, rng: &mut Rng) {
    on(|| apply_damage_from(&board(), m, loc, false, points, from, tac, false, false, rng));
}

const ABA: u8 = ARMOR_KIND_ABA;
const BR: u8 = ARMOR_KIND_BALLISTIC_REINFORCED;
const FL: u8 = ARMOR_KIND_FERRO_LAMELLOR;
const HD: u8 = ARMOR_KIND_HARDENED;
const HT: u8 = ARMOR_KIND_HEAT_DISSIPATING;
const IR: u8 = ARMOR_KIND_IMPACT_RESISTANT;
const RF: u8 = ARMOR_KIND_REFLECTIVE;
const RX: u8 = ARMOR_KIND_REACTIVE;

#[test]
fn one_hit_on_one_location() {
    use WeaponType::*;
    let w = HitClass::weapon;
    let (kick, fall) = (HitClass::of(Source::Physical), HitClass::of(Source::Fall));
    let ap = HitClass { ap: -1, ..w(AC10) };
    for (key, kind, from, points, pips, lost, inward, half) in [
        ("br-ballistic", BR, w(AC5), 5, 10, 3, 0, false),
        ("br-missile", BR, w(LRM10), 5, 10, 3, 0, false),
        ("br-single", BR, w(LightMG), 1, 10, 1, 0, false),
        ("br-laser", BR, w(MediumLaser), 5, 10, 5, 0, false),
        ("br-over", BR, w(AC10), 10, 4, 4, 2, false),
        ("fl-5", FL, w(MediumLaser), 5, 10, 4, 0, false),
        ("fl-6", FL, kick, 6, 10, 4, 0, false),
        ("fl-10", FL, w(PPC), 10, 10, 8, 0, false),
        ("fl-1", FL, w(LB10X), 1, 10, 0, 0, false),
        ("hard-5", HD, w(MediumLaser), 5, 10, 2, 0, true),
        ("hard-4", HD, kick, 4, 10, 2, 0, false),
        ("hard-over", HD, w(SmallLaser), 3, 1, 1, 1, false),
        ("impact-fall", IR, fall, 5, 10, 2, 0, false),
        ("impact-fall-1", IR, fall, 1, 10, 1, 0, false),
        ("impact-kick-7", IR, kick, 7, 10, 4, 0, false),
        ("impact-kick-6", IR, kick, 6, 10, 4, 0, false),
        ("impact-punch-1", IR, kick, 1, 10, 1, 0, false),
        ("impact-laser", IR, w(MediumLaser), 5, 10, 5, 0, false),
        ("reflect-laser", RF, w(MediumLaser), 5, 10, 3, 0, false),
        ("reflect-ppc", RF, w(PPC), 10, 10, 5, 0, false),
        ("reflect-ac", RF, w(AC5), 5, 10, 5, 0, false),
        ("reflect-fall", RF, fall, 5, 20, 10, 0, false),
        ("reflect-kick-odd", RF, kick, 3, 3, 3, 1, false),
        ("reactive-missile", RX, w(LRM10), 5, 10, 3, 0, false),
        ("reactive-laser", RX, w(MediumLaser), 5, 10, 5, 0, false),
        ("heat-laser", HT, w(MediumLaser), 5, 10, 5, 0, false),
        ("reengineered-hardened", HD, w(MediumReengineeredLaser), 6, 10, 6, 0, false),
        ("reengineered-ferro-lamellor", FL, w(MediumReengineeredLaser), 6, 10, 6, 0, false),
        ("reengineered-laser-reflective", RF, w(MediumReengineeredLaser), 6, 10, 6, 0, false),
        ("ap-ammo-ballistic-reinforced", BR, ap, 10, 15, 10, 0, false),
        ("ap-ammo-hardened", HD, ap, 10, 15, 10, 0, false),
        ("ap-ammo-anti-penetrative-ablation", ABA, ap, 10, 15, 10, 0, false),
        ("ap-ammo-ferro-lamellor", FL, ap, 10, 15, 8, 0, false),
    ] {
        let mut m = unit(kind);
        m.armor[LOC_RT] = pips;
        m.internal[LOC_RT] = 20;
        let checks = on(|| armour6::ap_check(&m, LOC_RT, false));
        hit(&mut m, LOC_RT, points, from, false, &mut dice(&[2]));
        let (lost, inward, half) = (format!("{lost}"), format!("{inward}"), format!("{half}"));
        let ap_checks = format!("{}", i32::from(key == "ap-ammo-ferro-lamellor"));
        let mut fields = vec![
            ("pips_lost", (pips - m.armor[LOC_RT]).to_string(), lost.as_str()),
            ("inward", (20 - m.internal[LOC_RT]).to_string(), inward.as_str()),
            ("half_pip", (m.x6().armor_half != 0).to_string(), half.as_str()),
        ];
        if from.ap != 0 {
            fields.push(("ap_checks", i32::from(checks).to_string(), ap_checks.as_str()));
        }
        say(&format!("armour-{key}"), &fields);
        assert_eq!(u32::from(m.damage_taken_this_phase), u32::from(pips - m.armor[LOC_RT]) + u32::from(20 - m.internal[LOC_RT]), "{key}");
    }
}

#[test]
fn half_pips_are_kept() {
    let mut m = unit(HD);
    m.armor[LOC_RT] = 10;
    let gone: Vec<u8> = [5, 1].into_iter().map(|points| {
        hit(&mut m, LOC_RT, points, HitClass::weapon(WeaponType::MediumLaser), false, &mut Rng::new(1));
        10 - m.armor[LOC_RT]
    }).collect();
    say("armour-hard-then-1", &[("armour_pips_after_each", format!("{gone:?}"), "[2, 3]")]);
}

#[test]
fn heat_dissipating_armour() {
    use WeaponType::{Flamer, HeavyPlasmaRifle, PlasmaRifle};
    for (key, w, points, lost) in [("flamer", Flamer, 2, "1"), ("plasma", PlasmaRifle, 10, "5"), ("heavy-plasma", HeavyPlasmaRifle, 12, "6")] {
        let mut m = unit(HT);
        m.armor[LOC_RT] = 10;
        let cool = on(|| armour6::dissipates(&m, LOC_RT, false));
        hit(&mut m, LOC_RT, points, HitClass::weapon(w), false, &mut Rng::new(1));
        say(&format!("armour-heat-{key}"), &[
            ("pips_lost", (10 - m.armor[LOC_RT]).to_string(), lost),
            ("outside_heat", if cool { "0" } else { "1" }.to_string(), "0"),
        ]);
    }
    // Fire: the unit's own hex burns, and it walked through another.
    let mut b = board();
    b.get_mut(Coord::new(5, 5)).fire = bot_sim::hex::FIRE_OLD;
    let heat = |kind: u8| on(|| {
        let mut m = unit(kind);
        m.pos = Coord::new(5, 5);
        bot_sim::fire_smoke::heat_phase_outside(&b, &mut m)
    });
    assert!(heat(0) > 0, "the fire heats an ordinary unit");
    say("armour-heat-fire", &[("outside_heat", heat(HT).to_string(), "0")]);
}

#[test]
fn no_damage_no_injury_no_check() {
    let mut m = unit(FL);
    hit(&mut m, LOC_HD, 1, HitClass::weapon(WeaponType::LB10X), false, &mut Rng::new(1));
    say("armour-fl-head", &[("pips_lost", (9 - m.armor[LOC_HD]).to_string(), "0"), ("pilot_hits", m.pilot_hits.to_string(), "0")]);
    let mut m = unit(FL);
    let (start, mut rng) = (Rng::new(1), Rng::new(1));
    hit(&mut m, LOC_CT, 1, HitClass::weapon(WeaponType::LB10X), true, &mut rng);
    say("armour-fl-tac", &[
        ("pips_lost", (20 - m.armor[LOC_CT]).to_string(), "0"),
        ("critical_checks", (drawn(start, &rng) / 2).to_string(), "0"),
    ]);
    // A hardened head that only loses half a pip was damaged.
    let mut m = unit(HD);
    hit(&mut m, LOC_HD, 1, HitClass::weapon(WeaponType::LB10X), false, &mut Rng::new(1));
    assert_eq!((m.armor[LOC_HD], m.pilot_hits), (9, 1));
}

#[test]
fn through_armour_checks() {
    for (key, kind, roll, checks, want) in [
        ("anti-penetrative-10", ABA, 10, "0", "0"), ("hardened-9", HD, 9, "1", "0"), ("hardened-10", HD, 10, "1", "1"), ("standard-9", 0, 9, "1", "1"),
    ] {
        let mut m = unit(kind);
        m.armor[LOC_CT] = 10;
        fill(&mut m, LOC_CT, CritSlot::Inert);
        let mut rng = dice(&[roll]);
        let start = rng;
        hit(&mut m, LOC_CT, 5, HitClass::weapon(WeaponType::MediumLaser), true, &mut rng);
        say(&format!("armour-tac-{key}"), &[
            ("critical_checks", i32::from(drawn(start, &rng) > 0).to_string(), checks),
            ("critical_hits", hits(&m, LOC_CT).to_string(), want),
        ]);
    }
    // No armour left on the facing: no -2. The structure's own check comes first and fails.
    let mut m = unit(HD);
    m.armor[LOC_CT] = 0;
    fill(&mut m, LOC_CT, CritSlot::Inert);
    hit(&mut m, LOC_CT, 5, HitClass::weapon(WeaponType::MediumLaser), true, &mut dice(&[2, 8]));
    say("armour-hard-stripped-tac", &[("critical_hits", hits(&m, LOC_CT).to_string(), "1")]);
}

#[test]
fn hardened_armour_slows_and_unbalances() {
    on(|| {
        let tn = |m: &Mech| (i32::from(m.piloting) + m.psr_forecast_mod()).to_string();
        let m = unit(HD);
        say("armour-hard-mobility", &[("run", m.effective_run_mp().to_string(), "7"), ("psr_tn", tn(&m), "6")]);
        let mut fast = m;
        fast.boosters[0].works = true;
        say("armour-hard-masc", &[("run", boosters::run_mp(&fast, 1).to_string(), "9")]);
        let mut bare = m;
        bare.armor[LOC_LA] = 0;
        // Reading E11-R6.
        say("armour-hard-stripped", &[("run", bare.effective_run_mp().to_string(), "7"), ("psr_tn", tn(&bare), "6")]);
        assert_eq!((unit(0).effective_run_mp(), tn(&unit(0)).as_str()), (8, "5"));
    });
}

#[test]
fn phase_damage_counts_pips() {
    for (key, points, lost, psr) in [("br-25", 25, "13", "false"), ("br-40", 40, "20", "true")] {
        let mut m = unit(BR);
        m.armor[LOC_RT] = 30;
        hit(&mut m, LOC_RT, points, HitClass::weapon(WeaponType::AC20), false, &mut Rng::new(1));
        say(&format!("armour-psr-{key}"), &[
            ("pips_lost", (30 - m.armor[LOC_RT]).to_string(), lost),
            ("damage_psr", (m.damage_taken_this_phase >= 20).to_string(), psr),
        ]);
    }
}

/// One critical hit in a right torso that holds reactive slots: a 5-point hit on its bare rear, whose check shows 8.
fn reactive(ordinary: bool, roll: u8) -> (Mech, usize) {
    let seed = (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 8 && r.gen_range(12) >= (if ordinary { 6 } else { 0 }) && r.roll_2d6() == roll
    }).unwrap();
    let mut m = unit(RX);
    m.internal[LOC_RT] = 12;
    m.armor[LOC_RT] = 10;
    m.armor[ARMOR_RTR] = 5;
    for _ in 0..6 {
        m.push_crit(LOC_RT, if ordinary { CritSlot::Inert } else { CritSlot::Reactive });
    }
    fill(&mut m, LOC_RT, CritSlot::Reactive);
    fill(&mut m, LOC_CT, CritSlot::Inert);
    let mut rng = seed;
    // The check of a blast there, which leaves the armour alone.
    on(|| combat::apply_internal_explosion(&board(), &mut m, LOC_RT, 1, false, &mut rng));
    m.internal[LOC_RT] += 1;
    (m, drawn(seed, &rng))
}

#[test]
fn reactive_slots() {
    let left = |m: &Mech| [
        ("front_armour_left", m.armor[LOC_RT].to_string()), ("rear_armour_left", m.armor[ARMOR_RTR].to_string()),
        ("structure_lost", (12 - m.internal[LOC_RT]).to_string()),
    ];
    let (m, dice) = reactive(true, 2);
    // Check, slot, second roll, then the check for the structure (whose hits, if any, draw more).
    assert!(dice >= 2 + 1 + 2 + 2);
    let [f, r, s] = left(&m);
    say("reactive-slot-2", &[(f.0, f.1, "0"), (r.0, r.1, "0"), (s.0, s.1, "1"), ("critical_checks", i32::from(dice >= 7).to_string(), "1")]);

    let (m, _) = reactive(true, 3);
    let [f, r, s] = left(&m);
    let place = |m: &Mech| if hits(m, LOC_RT) == 1 { "\"same_location\"" } else if hits(m, LOC_CT) == 1 { "\"center_torso\"" } else { "\"nowhere\"" };
    say("reactive-slot-3", &[(f.0, f.1, "10"), (r.0, r.1, "5"), (s.0, s.1, "0"), ("critical_applied_in", place(&m).into(), "\"same_location\"")]);

    let (m, dice) = reactive(false, 3);
    let [f, r, s] = left(&m);
    // J-E11f: MegaMek lets the armour absorb the hit. Check, slot, one second roll, slot in the centre torso.
    say("reactive-only-3", &[(f.0, f.1, "10"), (r.0, r.1, "5"), (s.0, s.1, "0"), ("critical_applied_in", place(&m).into(), "\"center_torso\""),
        ("reactive_rolls", ((dice - 2 - 1 - 1) / 2).to_string(), "1")]);
}

/// UGX3: two critical hits on a torso with reactive slots alone. Each rolls for itself and transfers by itself (p.202).
#[test]
fn each_critical_hit_on_reactive_slots_rolls() {
    for (second, armour, transferred) in [(3, 10, 2), (2, 0, 1)] {
        let seed = (0..).map(Rng::new).find(|r| {
            let mut r = *r;
            // The check; slot and roll of the first, its slot in the centre torso; slot and roll of the second.
            r.roll_2d6() == 10 && { r.gen_range(12); r.roll_2d6() == 3 } && { r.gen_range(12); r.gen_range(12); r.roll_2d6() == second }
                && (second != 2 || r.roll_2d6() < 8)
        }).unwrap();
        let mut m = unit(RX);
        (m.internal[LOC_RT], m.armor[LOC_RT], m.armor[ARMOR_RTR]) = (12, 10, 5);
        fill(&mut m, LOC_RT, CritSlot::Reactive);
        fill(&mut m, LOC_CT, CritSlot::Inert);
        on(|| combat::apply_internal_explosion(&board(), &mut m, LOC_RT, 1, false, &mut { seed }));
        assert_eq!((m.armor[LOC_RT], hits(&m, LOC_CT), hits(&m, LOC_RT)), (armour, transferred, 0), "second roll {second}");
        assert_eq!(m.internal[LOC_RT], if second == 2 { 10 } else { 11 });
    }
}

/// The same where the hits come from an arm without slots: they pass the torso one by one.
#[test]
fn critical_hits_pass_reactive_slots_one_by_one() {
    let seed = (0..).map(Rng::new).find(|r| {
        let mut r = *r;
        r.roll_2d6() == 10 && { r.gen_range(12); r.roll_2d6() == 3 } && { r.gen_range(12); r.gen_range(12); r.roll_2d6() == 2 } && r.roll_2d6() < 8
    }).unwrap();
    let mut m = unit(RX);
    fill(&mut m, LOC_RT, CritSlot::Reactive);
    fill(&mut m, LOC_CT, CritSlot::Inert);
    on(|| combat::apply_internal_explosion(&board(), &mut m, LOC_RA, 1, false, &mut { seed }));
    assert_eq!((m.armor[LOC_RT], hits(&m, LOC_CT)), (0, 1));
}

/// The phases name their damage: a ballistic and an energy volley, a kick, a fall.
#[test]
fn the_phases_name_the_source() {
    let duel = |kind: u8, wtype: Option<WeaponType>| {
        on(|| (0..200).map(|seed| {
            let mut b = board();
            let mut ms = vec![unit(0), unit(kind)];
            ms[1].id = 1;
            ms[1].team = 1;
            ms[0].pos = Coord::new(5, 8);
            ms[1].pos = ms[0].pos.neighbor(0);
            ms[1].facing = 3;
            ms[0].gunnery = 0;
            ms[0].piloting = 0;
            let mut rng = Rng::new(seed);
            if let Some(w) = wtype {
                let i = ms[0].add_weapon(w, LOC_RA, false).unwrap();
                if w.spec().uses_ammo {
                    ms[0].ammo[0] = AmmoBin { wtype: w, loc: LOC_RT as u8, shots: 20, destroyed: false, munition: Munition::Standard };
                    ms[0].num_ammo = 1;
                }
                let d = WeaponDeclaration { target_idx: 1, weapon_mask: 1 << i, ..WeaponDeclaration::hold(0) };
                combat::resolve_weapon_phase(&mut b, &mut ms, &[d, WeaponDeclaration::hold(1)], &mut rng);
            } else {
                let d = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::Kick, physical_twist: 0, table: PhysTable::Full, x6: Default::default() };
                combat::resolve_physical_phase(&mut b, &mut ms, &[d], &mut rng);
            }
            FULL.iter().map(|&x| u32::from(x)).sum::<u32>() - ms[1].total_armor()
        }).find(|&lost| lost > 0).expect("a hit"))
    };
    assert_eq!((duel(BR, Some(WeaponType::AC5)), duel(BR, Some(WeaponType::MediumLaser))), (3, 5));
    assert_eq!((duel(RF, Some(WeaponType::AC5)), duel(RF, Some(WeaponType::MediumLaser))), (5, 3));
    // A 55-ton kick, 11 points: a reflective leg loses its 20 pips.
    assert_eq!((duel(0, None), duel(RF, None)), (11, 20));
    on(|| {
        let fell = |kind: u8| {
            let mut m = unit(kind);
            m.pos = Coord::new(5, 5);
            apply_fall(&board(), &mut m, 0, true, &mut Rng::new(3));
            FULL.iter().map(|&x| u32::from(x)).sum::<u32>() - m.total_armor()
        };
        // 55 tons: groups of 5 and 1.
        assert_eq!((fell(0), fell(IR), fell(RF)), (6, 3, 12));
    });
}

#[test]
fn the_bots_price_armour() {
    on(|| {
        for (kind, w, want) in [(0, WeaponType::AC20, 1.0), (HD, WeaponType::MediumLaser, 0.5), (FL, WeaponType::MediumLaser, 0.8),
            (FL, WeaponType::LB10X, 0.0), (RF, WeaponType::PPC, 0.5)] {
            let got = armour6::weapon_worth(&unit(kind), w, 3);
            assert!((got - want).abs() < 1e-5, "{kind} {w:?}: {got}");
        }
        assert_eq!(armour6::physical(&unit(RF), 11.0), 22.0);
        assert!((armour6::fall(&unit(IR), 5.0) - 2.0).abs() < 1e-5);
        let mut bare = unit(HD);
        bare.armor = [0; 11];
        assert_eq!(armour6::weapon_worth(&bare, WeaponType::MediumLaser, 3), 1.0);
    });
}

/// A source means nothing to standard armour, and a hit without one is `Untyped`.
#[test]
fn standard_armour_does_not_ask_for_the_source() {
    for from in [HitClass::default(), HitClass::of(Source::Fall), HitClass::of(Source::Physical), HitClass::weapon(WeaponType::AC5)] {
        let mut m = unit(0);
        hit(&mut m, LOC_LL, 5, from, false, &mut Rng::new(1));
        assert_eq!((m.armor[LOC_LL], m.damage_taken_this_phase, m.x6_empty()), (15, 5, true));
        assert_eq!(on(|| m.effective_run_mp()), 8);
    }
    let mut m = unit(RF);
    on(|| apply_damage(&board(), &mut m, LOC_LL, false, 5, false, false, false, &mut Rng::new(1)));
    assert_eq!(m.armor[LOC_LL], 15);
}
