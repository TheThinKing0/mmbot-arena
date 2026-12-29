//! E7 after the review of 21 Dec: quads, special armour and structure, shields. The case of quads at structures is wave 2.
//! Units are built by hand: no design with these items is admitted yet.
use bot_sim::combat::{self, melee_to_hit, PhysTable, PhysicalDeclaration, PhysicalKind};
use bot_sim::equipment_switches::{EquipmentSwitches, BLADE_IN_PUNCH};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::melee6::{self, kick_damage};
use bot_sim::movement::{enumerate_moves, with_scratch};
use bot_sim::quad6;
use bot_sim::rng::Rng;
use bot_sim::steps6::{questions, Question, Step};
use bot_sim::{charge_dfa, struct6};

const FULL: [u8; 11] = [9, 20, 20, 20, 14, 14, 20, 20, 10, 10, 10];

fn unit(id: u8, row: i16, facing: u8) -> Mech {
    let mut m = Mech::new_empty(id, id, 255, "Test", 55, 1000, false, EngineType::Standard, false, 5, 0, 10, FULL, [true; 2], [true; 2]);
    (m.pos, m.facing) = (Coord::new(8, row), facing);
    m
}

/// Attacker south of the target, facing it; the target faces back.
fn pair() -> (Board, Vec<Mech>) {
    (Board::new_flat(17, 17), vec![unit(0, 12, 0), unit(1, 11, 3)])
}

fn attack(kind: PhysicalKind) -> PhysicalDeclaration {
    PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind, physical_twist: 0, table: PhysTable::Full, x6: PhysicalX6::NONE }
}

fn games(b: &mut Board, m: &[Mech], d: PhysicalDeclaration) -> Vec<Vec<Mech>> {
    (0..600).map(|seed| {
        let mut m = m.to_vec();
        combat::resolve_physical_phase(b, &mut m, &[d], &mut Rng::new(seed));
        m
    }).collect()
}

fn hurt(before: &Mech, after: &Mech) -> Vec<usize> {
    (0..11).filter(|&l| after.armor[l] < before.armor[l]).collect()
}

/// M1.
#[test]
fn talons_round_before_myomer_doubles() {
    let mut m = unit(0, 12, 0);
    m.x6_mut().talon = [1, 1];
    for (tons, plain, myomer) in [(50, 15, 30), (55, 17, 34), (65, 20, 40), (75, 23, 46)] {
        m.tonnage = tons;
        (m.has_tsm, m.heat) = (false, 9);
        assert_eq!(kick_damage(&m, 0), plain, "{tons}");
        m.has_tsm = true;
        assert_eq!(kick_damage(&m, 0), myomer, "{tons}: E7-R6");
    }
}

/// B1: the tables of the target's kind.
#[test]
fn weapons_strike_a_quad_by_its_own_tables() {
    let (mut b, mut m) = pair();
    m[0].melee_weapon[1] = MeleeWeapon::Hatchet;
    m[1].x6_mut().entity_kind = QUAD;
    b.get_mut(m[1].pos).elevation = 1;
    let struck: Vec<usize> = games(&mut b, &m, attack(PhysicalKind::MeleeRight)).iter().filter(|a| !a[1].prone).flat_map(|a| hurt(&m[1], &a[1])).collect();
    assert!(!struck.is_empty() && struck.iter().all(|l| matches!(*l, LOC_LA | LOC_RA)), "p.239, from the front: {struck:?}");
}

/// B1: a quad's kick from either end meets spikes; the leg that kicks takes the 2 points.
#[test]
fn quads_kick_spiked_targets_with_both_ends() {
    for (facing, kind, legs) in [(0, PhysicalKind::Kick, [LOC_LA, LOC_RA]), (3, PhysicalKind::MuleKick, [LOC_LL, LOC_RL])] {
        let (mut b, mut m) = pair();
        m[0].x6_mut().entity_kind = QUAD;
        m[0].facing = facing;
        m[1].x6_mut().spikes = 1 << LOC_LL | 1 << LOC_RL;
        let menu = melee6::options(&b, &m[0], &m[1], 0, 1);
        assert!(!menu.is_empty() && menu.iter().all(|d| d.kind == kind));
        for d in menu {
            let leg = legs[usize::from(d.x6().leg.max(1)) - 1];
            let hits: Vec<_> = games(&mut b, &m, d).into_iter().filter(|a| !a[1].prone && !hurt(&m[1], &a[1]).is_empty()).collect();
            assert!(!hits.is_empty() && hits.iter().all(|a| hurt(&m[0], &a[0]) == [leg]), "{kind:?}");
            let taken = |a: &[Mech]| (0..11).map(|l| u32::from(m[1].armor[l] - a[1].armor[l])).sum::<u32>();
            assert!(hits.iter().all(|a| taken(a) == 7), "11 less 4");
        }
    }
}

#[test]
fn quads_choose_the_leg_and_use_its_talons() {
    let (b, mut m) = pair();
    m[0].x6_mut().entity_kind = QUAD;
    m[1].x6_mut().spikes = 1 << LOC_LL;
    let legs = |m: &[Mech]| melee6::options(&b, &m[0], &m[1], 0, 1).iter().map(|d| d.x6().leg).collect::<Vec<_>>();
    assert_eq!(legs(&m), [1, 2]);
    m[0].x6_mut().talon = [2, 0];
    (m[0].has_tsm, m[0].heat) = (true, 9);
    assert_eq!(quad6::kick_damage(&m[0], &m[1]), 34, "E7-R6");
    m[0].arm_fired_this_turn[0] = true;
    assert_eq!(quad6::kick_damage(&m[0], &m[1]), 22, "only the front left leg has talons");
    (m[0].facing, m[0].has_tsm) = (3, false);
    assert_eq!(legs(&m), [1, 2]);
    m[0].x6_mut().talon = [1, 0];
    assert_eq!(quad6::kick_damage(&m[0], &m[1]), 11, "p.81: a mule kick needs both rear talons");
    m[0].x6_mut().talon = [1, 1];
    assert_eq!(quad6::kick_damage(&m[0], &m[1]), 17);
}

/// M3.
#[test]
fn physical_weapons_gain_from_aes() {
    let (b, mut m) = pair();
    m[0].melee_weapon[1] = MeleeWeapon::Hatchet;
    let plain = melee_to_hit(&b, &m[0], &m[1], 1, 0).unwrap();
    m[0].x6_mut().aes = 1 << LOC_RA;
    assert_eq!(melee_to_hit(&b, &m[0], &m[1], 1, 0), Some(plain - 1), "p.206");
    m[0].x6_mut().aes = 1 << LOC_LA;
    assert_eq!(melee_to_hit(&b, &m[0], &m[1], 1, 0), Some(plain));
}

/// M2: the most structure that one lance hit of 11 points costs under armour of `pips`.
fn inside(kind: u8, pips: u8) -> u8 {
    let (mut b, mut m) = pair();
    m[0].melee_weapon[1] = MeleeWeapon::Lance;
    m[1].x6_mut().armor_kind = kind;
    m[1].armor = [pips; 11];
    // The check that follows can blow a limb off or destroy the head: not the lance's own point.
    let lost = |a: &Mech| (0..8).filter(|&l| a.internal[l] > 0).map(|l| m[1].internal[l] - a.internal[l]).max().unwrap();
    games(&mut b, &m, attack(PhysicalKind::MeleeRight)).iter().map(|a| lost(&a[1])).max().unwrap()
}

#[test]
fn a_lance_asks_what_the_hit_did() {
    assert_eq!(inside(0, 20), 1, "p.194");
    assert_eq!(inside(ARMOR_KIND_ABA, 20), 0, "p.201");
    assert_eq!(inside(ARMOR_KIND_HARDENED, 8), 1, "p.202: 11 points take 5.5 pips and nothing inside");
    assert_eq!(inside(ARMOR_KIND_REFLECTIVE, 15), 3, "p.202: all 15 pips fall, 3 points go in, no check");
}

/// M5.
#[test]
fn a_unit_in_the_air_may_raise_its_shield() {
    let mut m = unit(0, 12, 0);
    m.x6_mut().shield_size = [1, 0];
    m.x6_mut().shield_da = [3, 0];
    m.x6_mut().shield_dc = [11, 0];
    for step in [Step::Ranged, Step::Physical] {
        assert!(melee6::may_raise(&m) && questions(step, EquipmentSwitches::NONE, &m).contains(&Question::Shield));
    }
    let (mut b, mut ms) = (Board::new_flat(17, 17), vec![m, unit(1, 9, 3)]);
    (ms[0].base_jump, ms[0].active_jump_jets, ms[1].moved_this_turn) = (5, 5, true);
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(&b, &ms, 0, s, &mut out));
    let dfa = out.into_iter().find(|c| c.run_path.attack() == Some((charge_dfa::DFA, 1))).expect("a death from above");
    combat::apply_move(&mut b, &mut ms, 0, dfa, &mut Rng::new(1));
    assert!(charge_dfa::airborne(&ms[0]));
    for step in [Step::Ranged, Step::Physical] {
        assert!(questions(step, EquipmentSwitches::NONE, &ms[0]).contains(&Question::Shield), "p.195, E7-R9: {step:?}");
    }
}

/// S4: at 0 the shield absorbs nothing and costs no MP; the bash stays.
#[test]
fn a_spent_shield_still_bashes() {
    let mut m = unit(0, 12, 0);
    m.x6_mut().shield_size = [2, 0];
    m.x6_mut().shield_da = [5, 0];
    m.x6_mut().shield_dc = [18, 0];
    let (whole, slow) = (m.punch_damage(0), m.effective_walk_mp());
    m.x6_mut().shield_dc[0] = 0;
    assert_eq!((m.punch_damage(0), m.effective_walk_mp()), (whole, slow + 1), "p.196");
}

/// E7-R8, p.195: the blade's check is rolled in a location that its punch has destroyed too, then the 1D6.
#[test]
fn a_blade_checks_the_location_its_punch_destroyed() {
    let (mut b, mut m) = pair();
    b.switches = EquipmentSwitches::of(BLADE_IN_PUNCH);
    m[0].melee_weapon[1] = MeleeWeapon::RetractableBlade;
    m[1].armor = [0; 11];
    m[1].internal = [1; 8];
    let mut hits = 0;
    for seed in 0..100 {
        let mut play = |extend: [u8; 2]| {
            let (mut m, mut rng) = (m.clone(), Rng::new(seed));
            let punch = PhysicalDeclaration { x6: PhysicalX6 { extend, ..Default::default() }, ..attack(PhysicalKind::PunchRight) };
            combat::resolve_physical_phase(&mut b, &mut m, &[punch], &mut rng);
            (m, rng)
        };
        let ((plain, mut dice), (after, mut rng)) = (play([0, 0]), play([0, 255]));
        assert_eq!(plain[1].internal, after[1].internal, "the check finds nothing in what is gone");
        if plain[1].internal != m[1].internal {
            hits += 1;
            dice.roll_2d6();
            dice.d6();
        }
        assert_eq!(rng.next_u64(), dice.next_u64(), "seed {seed}: 2D6 and 1D6 more than the punch alone");
    }
    assert!(hits > 50, "{hits}");
}

/// S7: the calculator sees the armour.
#[test]
fn bots_weigh_special_armour_and_structure() {
    let (b, mut m) = pair();
    m[0].melee_weapon[1] = MeleeWeapon::Hatchet;
    let worth = |m: &[Mech]| melee6::value(&b, &m[0], &m[1], &attack(PhysicalKind::MeleeRight));
    let plain = worth(&m);
    for (kind, more) in [(ARMOR_KIND_HARDENED, false), (ARMOR_KIND_IMPACT_RESISTANT, false), (ARMOR_KIND_REFLECTIVE, true)] {
        m[1].x6_mut().armor_kind = kind;
        assert_eq!(worth(&m) > plain, more, "armour {kind}");
        assert_ne!(worth(&m), plain);
    }
    m[1].x6_mut().armor_kind = 0;
    m[1].armor = [0; 11];
    let bare = worth(&m);
    m[1].x6_mut().structure_kind = struct6::REINFORCED;
    assert!(worth(&m) < bare);
}
