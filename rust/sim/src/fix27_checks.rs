//! Review 3. Select dice, then use the actual phase and damage routines.
use super::*;
use crate::mech::*;
use crate::{alternating_turns, fire_smoke, gear6, melee6, phase_history};

fn unit(team: u8, tons: u8) -> Mech {
    let mut m = Mech::new_empty(team, team, 0, "Review", tons, 1000, false,
        EngineType::Standard, false, 5, 0, 10, [20; 11], [true; 2], [true; 2]);
    m.pos = Coord::new(4, 8 - i16::from(team));
    m.facing = if team == 0 { 0 } else { 3 };
    m.gunnery = 3;
    m
}

fn board() -> Board { Board::new_flat(12, 16) }

fn dice(want: impl Fn(&mut Rng) -> bool) -> Rng {
    (0..200_000).map(Rng::new).find(|r| want(&mut r.clone())).expect("dice sequence")
}

fn declaration(kind: PhysicalKind) -> PhysicalDeclaration {
    PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind, physical_twist: 0,
        table: PhysTable::Full, x6: Default::default() }
}

fn spikes(m: &mut Mech, loc: usize) {
    m.x6_mut().spikes |= 1 << loc;
    m.push_crit(loc, CritSlot::Spikes(loc as u8));
}

fn shield(m: &mut Mech) {
    let mut x = m.x6_mut();
    x.shield_size[0] = 1;
    x.shield_raised = 1;
    x.shield_da[0] = 3;
    x.shield_dc[0] = 11;
}

fn charge(b: &Board, ms: &mut [Mech; 2], damage: u32, r: &mut Rng) {
    let [a, t] = *ms;
    assert!(melee6::charge(b, ms, &a, &t, &declaration(PhysicalKind::Charge), Arc::Front, damage, r));
}

// Core pp.96-97, 208. Only positive CASE damage marks the facing.
#[test]
fn case_vent_starts_harjel_repair() {
    for (case, blast, before, left, repaired) in [
        (0, 21, 11, 0, 0), (1, 10, 9, 9, 9), (2, 12, 0, 0, 0),
        (2, 12, 11, 1, 5), (1, 20, 11, 1, 5),
    ] {
        let mut m = unit(0, 100);
        m.x6_mut().harjel[LOC_LT] = 3;
        m.has_case[LOC_LT] = case == 1;
        m.has_case_ii[LOC_LT] = case == 2;
        m.armor[ARMOR_LTR] = before;
        m.max_armor[ARMOR_LTR] = 11;
        m.internal[LOC_LT] = 21; // survive even the uncased control
        apply_blast_damage(&board(), &mut m, LOC_LT, blast, false, false, &mut dice(|r| r.roll_2d6() == 4));
        assert_eq!(m.armor[ARMOR_LTR], left);
        let mark = m.x6().armor_hit_turn;
        gear6::repair(std::slice::from_mut(&mut m));
        assert_eq!((mark, m.armor[ARMOR_LTR]), (if repaired > left { 1 << ARMOR_LTR } else { 0 }, repaired), "CASE {case}");
        assert_eq!(m.x6().armor_hit_turn, 0);
    }
}

// Core pp.90, 204, 207. MASC bypasses armour. A hit hip cannot save a leg.
#[test]
fn masc_then_a_limb_twelve() {
    for masc in [false, true] {
        let mut m = unit(0, 50);
        m.push_crit(LOC_LL, CritSlot::Hip);
        m.x6_mut().slot_armored[LOC_LL] = 1;
        if masc {
            m.boosters[0].owed = true;
            crate::boosters::settle(&board(), &mut m, &mut dice(|r| r.roll_2d6() == 8 && r.d6() == 5));
            assert!(m.crit_hit[LOC_LL][0]);
            assert_eq!(m.x6().slot_armored[LOC_LL], 1);
        }
        roll_critical_check(&board(), &mut m, LOC_LL, false, &mut dice(|r| r.roll_2d6() == 12));
        assert_eq!(m.internal[LOC_LL] == 0, masc);
    }
}

// Core pp.89, 194, 201. A lance tests the receiving facing, including half marks.
#[test]
fn lance_checks_a_transferred_hit_and_a_hardened_half_mark() {
    for hardened in [false, true] {
        let mut ms = [unit(0, if hardened { 25 } else { 30 }), unit(1, 50)];
        ms[0].melee_weapon[0] = MeleeWeapon::Lance;
        ms[1].armor[LOC_LT] = 15;
        if hardened {
            ms[1].x6_mut().armor_kind = ARMOR_KIND_HARDENED;
            spikes(&mut ms[1], LOC_LT);
        } else {
            destroy_location(&mut ms[1], LOC_LA);
        }
        let hp = ms[1].internal[LOC_LT];
        let mut r = dice(|r| r.roll_2d6() == (if hardened { 8 } else { 10 }) && r.roll_2d6() == 9 && r.roll_2d6() < 8);
        let [a, t] = ms;
        assert!(melee6::resolve(&board(), &mut ms, &a, &t, &declaration(PhysicalKind::MeleeLeft),
            Arc::Front, Some([12; 2]), &mut [PhysicalChecks::default(); 2], &mut Default::default(), &mut r));
        assert_eq!(ms[1].armor[LOC_LT], if hardened { 15 } else { 9 });
        assert_eq!(ms[1].x6().armor_half >> LOC_LT & 1, u16::from(hardened));
        assert_eq!(ms[1].internal[LOC_LT], hp - 1);
    }
}

// Core pp.78, 196, 201-202. A half mark risks the cluster, a zero does not.
#[test]
fn spike_break_spends_the_slot_only_for_actual_damage() {
    for kind in [ARMOR_KIND_HARDENED, ARMOR_KIND_FERRO_LAMELLOR] {
        let mut ms = [unit(0, 50), unit(1, 50)];
        spikes(&mut ms[0], LOC_LT);
        ms[0].x6_mut().armor_kind = kind;
        ms[0].x6_mut().charge_weapon = melee6::CHARGE_SPIKES;
        charge(&board(), &mut ms, 0, &mut dice(|r| r.roll_2d6() == 8 && r.d6() == 1));
        let marked = kind == ARMOR_KIND_HARDENED;
        assert_eq!(ms[0].armor[LOC_LT], 20);
        assert_eq!(ms[0].x6().armor_half >> LOC_LT & 1, u16::from(marked));
        assert_eq!(ms[0].crit_hit[LOC_LT][0], marked);
        assert_eq!(melee6::spiked(&ms[0], LOC_LT), !marked);
    }
}

// Core pp.78, 195-196. The raised shield receives the group before spikes.
#[test]
fn shield_arm_precedes_spiked_torso() {
    let mut ms = [unit(0, 50), unit(1, 50)];
    spikes(&mut ms[0], LOC_LT);
    shield(&mut ms[0]);
    charge(&board(), &mut ms, 0, &mut dice(|r| r.roll_2d6() == 8));
    assert_eq!((ms[0].armor[LOC_LA], ms[0].armor[LOC_LT], ms[0].x6().shield_dc[0]), (18, 20, 10));
}

// Core pp.78, 86-87, 196. Two five-point groups, one break roll, one bonus.
#[test]
fn broken_spikes_still_blunt_the_second_group() {
    let mut ms = [unit(0, 50), unit(1, 100)];
    spikes(&mut ms[0], LOC_LT);
    ms[0].x6_mut().charge_weapon = melee6::CHARGE_SPIKES;
    let mut r = dice(|r| r.roll_2d6() == 8 && r.d6() == 1 && r.roll_2d6() == 8 && r.roll_2d6() == 7);
    let mut expected = r;
    for _ in 0..7 { expected.d6(); }
    charge(&board(), &mut ms, 0, &mut r);
    assert_eq!(ms[0].armor[LOC_LT], 18, "both groups cost one pip");
    assert!(ms[0].crit_hit[LOC_LT][0] && !melee6::spiked(&ms[0], LOC_LT));
    assert_eq!(ms[1].armor[LOC_CT], 18);
    assert_eq!(r.next_u64(), expected.next_u64(), "no second break die");
}

// Core pp.83, 89, 196. A push rolling the absent LA touches the LT.
#[test]
fn push_over_missing_arm() {
    let mut ms = [unit(0, 50), unit(1, 50)];
    destroy_location(&mut ms[1], LOC_LA);
    spikes(&mut ms[1], LOC_LT);
    let mut r = dice(|r| r.roll_2d6() >= 9 && r.d6() == 5);
    resolve_physical_phase(&mut board(), &mut ms, &[declaration(PhysicalKind::Push)], &mut r);
    assert_ne!(ms[1].pos, Coord::new(4, 7));
    assert_eq!((ms[0].armor[LOC_LA], ms[0].armor[LOC_RA]), (19, 19));
}

// Core pp.89, 195-196. Each protected location absorbs. A fall never does.
#[test]
fn overflow_meets_shield_twice_but_a_fall_never_does() {
    let mut m = unit(0, 50);
    shield(&mut m);
    m.internal[LOC_LL] = 1;
    m.armor[LOC_LL] = 0;
    let mut fallen = m;
    destroy_location(&mut fallen, LOC_LL);
    apply_fall_arc(&board(), &mut fallen, 0, false, &mut dice(|r| r.roll_2d6() == 9), Some(Arc::Front));
    assert_eq!((fallen.armor[LOC_LT], fallen.x6().shield_dc[0]), (15, 11));
    melee6::external_hit(&board(), &mut m, LOC_LL, false, 10, PHYSICAL, false, false, false,
        &mut dice(|r| r.roll_2d6() == 4));
    assert_eq!((m.armor[LOC_LT], m.x6().shield_dc[0], m.damage_taken_this_phase), (17, 9, 4));
}

// Core pp.77-78, 89, 196. Cover sees the roll. Water sees the recipient.
#[test]
fn missing_leg_above_dry_spikes() {
    let mut b = board();
    let mut observed = vec![];
    for (missing, spiked) in [(false, false), (true, false), (true, true)] {
        let mut ms = [unit(0, 50), unit(1, 50)];
        b.get_mut(ms[1].pos).water = 1;
        if missing { destroy_location(&mut ms[1], LOC_LL); }
        if spiked { spikes(&mut ms[1], LOC_LT); }
        let mut r = dice(|r| r.roll_2d6() == 9);
        if spiked {
            charge(&b, &mut ms, 5, &mut dice(|r| r.roll_2d6() == 6 && r.roll_2d6() == 9));
        } else {
            cd_groups(&b, &mut ms[1], 5, Arc::Front, None, &mut r);
        }
        observed.push((ms[1].armor[LOC_LL], ms[1].armor[LOC_LT], ms[0].armor[LOC_CT]));
        assert_eq!(contact_damage(&b, &ms[1], LOC_LL, 5, 1, false), 0);
    }
    assert_eq!(observed, [(18, 20, 20), (0, 15, 20), (0, 19, 18)]);
}

// Core pp.77, 89. A leg lost to this hit still takes the water reduction.
#[test]
fn underwater_kick_uses_first_surviving_location() {
    let mut losses = vec![];
    for gone in [false, true] {
        let mut b = board();
        let mut ms = [unit(0, 50), unit(1, 50)];
        for m in &ms { b.get_mut(m.pos).water = 1; }
        ms[1].armor[LOC_LL] = 0;
        ms[1].internal[LOC_LL] = u8::from(!gone);
        let mut r = dice(|r| r.roll_2d6() >= 10 && r.d6() == 5 && r.roll_2d6() < 8);
        resolve_physical_phase(&mut b.clone(), &mut ms, &[declaration(PhysicalKind::Kick)], &mut r);
        losses.push(20 - ms[1].armor[LOC_LT]);
    }
    assert_eq!(losses, [4, 10]);
}

// Core pp.89, 196. A charge rolling an absent arm hits a protected torso.
#[test]
fn charge_returns_two_for_transferred_hit() {
    let mut ms = [unit(0, 50), unit(1, 50)];
    destroy_location(&mut ms[1], LOC_LA);
    spikes(&mut ms[1], LOC_LT);
    charge(&board(), &mut ms, 5, &mut dice(|r| r.roll_2d6() == 6 && r.roll_2d6() == 10));
    assert_eq!((ms[1].armor[LOC_LT], ms[0].armor[LOC_CT]), (19, 18));
}

// Core pp.81, 89, 239. Roll an actual kick from behind, with and without spikes.
#[test]
fn rear_kick_on_quad_preserves_facing() {
    for spiked in [false, true] {
        let mut ms = [unit(0, 50), unit(1, 50)];
        ms[1].x6_mut().entity_kind = QUAD;
        ms[1].facing = 0;
        destroy_location(&mut ms[1], LOC_RL);
        ms[1].armor[LOC_RT] = 15;
        ms[1].armor[ARMOR_RTR] = 7;
        if spiked { spikes(&mut ms[1], LOC_RT); }
        let hp = ms[1].internal[LOC_RT];
        let mut r = dice(|r| r.roll_2d6() >= 10 && r.d6() == 1 && r.roll_2d6() == 7 && r.roll_2d6() >= 10);
        resolve_physical_phase(&mut board(), &mut ms, &[declaration(PhysicalKind::Kick)], &mut r);
        assert_eq!((ms[1].armor[LOC_RT], ms[1].armor[ARMOR_RTR], hp - ms[1].internal[LOC_RT]),
            if spiked { (15, 1, 0) } else { (15, 0, 3) });
    }
}

fn headless() -> Mech {
    let mut m = unit(1, 50);
    m.cockpit = COCKPIT_TORSO;
    destroy_location(&mut m, LOC_HD);
    assert!(m.alive);
    m
}

// Core pp.90, 203. New hits reroll on the same table. Excess is lost.
#[test]
fn absent_head_rerolls_before_spikes() {
    let mut ms = [unit(0, 50), headless()];
    spikes(&mut ms[1], LOC_LT);
    charge(&board(), &mut ms, 5, &mut dice(|r| r.roll_2d6() == 6 && r.roll_2d6() == 12 && r.roll_2d6() == 8));
    assert_eq!((ms[1].armor[LOC_LT], ms[0].armor[LOC_CT]), (19, 18));
}

#[test]
fn earlier_group_destroys_head_without_transferring_excess() {
    let mut m = unit(0, 50);
    m.cockpit = COCKPIT_TORSO;
    m.armor[LOC_HD] = 0;
    m.internal[LOC_HD] = 1;
    let mut r = dice(|r| r.roll_2d6() == 12 && r.roll_2d6() < 8);
    cd_groups(&board(), &mut m, 5, Arc::Front, None, &mut r);
    assert!(m.alive && m.internal[LOC_HD] == 0);
    assert_eq!(m.damage_taken_this_phase, 1);
    cd_groups(&board(), &mut m, 5, Arc::Rear, None,
        &mut dice(|r| r.roll_2d6() == 12 && r.roll_2d6() == 6));
    assert_eq!(m.armor[ARMOR_RTR], 15);
}

#[test]
fn missing_head_keeps_punch_table_and_rear_arc() {
    let mut r = dice(|r| r.d6() == 6 && r.d6() == 2);
    assert_eq!(crate::quad6::physical_location(&board(), &headless(), PhysTable::Punch, Arc::Rear, &mut r),
        (LOC_RT, true, false));
}

#[test]
fn missing_head_fall_and_volley() {
    let mut m = headless();
    let r = dice(|r| r.roll_2d6() == 12 && r.roll_2d6() == 8);
    apply_fall_arc(&board(), &mut m, 0, false, &mut r.clone(), Some(Arc::Front));
    let hit = roll_volley_location(&board(), Arc::Front, &m, false, 0, 5, &mut r.clone());
    assert_eq!((m.armor[LOC_LT], hit), (15, (LOC_LT, false, false)));
}

// Core pp.56, 72, 123, 190, 192. A and C are Inferno, B is standard.
// Two legal declarations name A. Only the first can draw there.
#[test]
fn hex_shot_keeps_declared_kind() {
    let mut b = board();
    let hex = Coord::new(4, 5);
    b.get_mut(hex).woods = 1;
    let mut ms = [unit(0, 50), unit(1, 50)];
    ms[1].pos = Coord::new(4, 3);
    for _ in 0..2 { ms[0].add_weapon(WeaponType::SRM6, LOC_RT, false).unwrap(); }
    ms[0].add_ammo(WeaponType::SRM6, LOC_LT, 3);
    for (bin, (n, kind)) in ms[0].ammo.iter_mut().zip([(1, Munition::Inferno), (1, Munition::Standard), (3, Munition::Inferno)]) {
        bin.shots = n;
        bin.munition = kind;
    }
    let mut h = fire_smoke::HexAttack { attacker: 0, w_idx: 0, hex, secondary: false, twist: 0, x6: Default::default() };
    h.x6_mut().bin = 1;
    let mut results = vec![];
    for mixed in [false, true] {
        let mut out = ms;
        let mut d = WeaponDeclaration::hold(0);
        let mut hexes = vec![h, fire_smoke::HexAttack { w_idx: 1, ..h }];
        if mixed {
            d.target_idx = 1;
            d.weapon_mask = 1;
            d.bin[0] = 0;
            hexes.remove(0);
            hexes[0].secondary = true;
        }
        assert_eq!(phase_history::check_volley(&out[0], &d, &hexes), Ok(()));
        let _guard = alternating_turns::scoped(&[d], &hexes, &[], &[]);
        resolve_declared_weapon_phase(&mut b.clone(), &mut out, &[d], &mut Rng::new(2));
        results.push(([0, 1, 2].map(|i| out[0].ammo[i].shots), out[0].weapon_heat_this_turn));
    }
    let mut out = ms;
    out[0].ammo[0].destroyed = true; // unavailable since declaration
    fire_smoke::begin_phase();
    fire_smoke::resolve(&b, &ms, &mut out, &[h], &mut Rng::new(2));
    results.push(([0, 1, 2].map(|i| out[0].ammo[i].shots), out[0].weapon_heat_this_turn));
    assert_eq!(results, [([0, 1, 2], 8), ([0, 1, 2], 8), ([1, 1, 2], 4)]);
}

// Core pp.191-192, 205, 207. Feed always fails. Only the check gets -1.
#[test]
fn reinforced_caseless_unit_and_hex() {
    use crate::equipment_switches::{EquipmentSwitches, HEX_SHOTS, MUNITIONS};
    let mut b = board();
    b.switches = EquipmentSwitches::of(HEX_SHOTS | MUNITIONS);
    let mut ms = [unit(0, 50), unit(1, 50)];
    ms[1].pos = Coord::new(4, 4);
    let a = &mut ms[0];
    a.add_weapon(WeaponType::AC10, LOC_RT, false).unwrap();
    a.add_ammo(WeaponType::AC10, LOC_LT, 1);
    a.ammo[0].munition = Munition::Caseless;
    for _ in 0..7 { a.push_crit(LOC_RT, CritSlot::Weapon(0)); }
    a.x6_mut().slot_armored[LOC_RT] = 127;
    let h = fire_smoke::HexAttack { attacker: 0, w_idx: 0, hex: Coord::new(4, 5), secondary: false, twist: 0, x6: Default::default() };
    let mut results = vec![];
    for (structure, raw) in [(0, 8), (crate::struct6::REINFORCED, 9), (crate::struct6::REINFORCED, 8)] {
        ms[0].x6_mut().structure_kind = structure;
        for hex in [false, true] {
            let mut out = ms;
            let mut rng = dice(|r| r.roll_2d6() == 2 && r.roll_2d6() == raw);
            if hex {
                fire_smoke::begin_phase();
                fire_smoke::resolve(&b, &ms, &mut out, &[h], &mut rng);
            } else {
                let shot = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
                resolve_weapon_phase(&mut b.clone(), &mut out, &[shot], &mut rng);
            }
            let a = &out[0];
            assert_ne!(a.mount(0).flags & MOUNT_FEED_BROKEN, 0);
            assert_eq!(a.x6().slot_armored[LOC_RT], 127);
            results.push((a.weapons[0].ac_damaged, a.crit_hit[LOC_RT][0]));
        }
    }
    assert_eq!(results, [(true, true), (true, true), (true, true), (true, true), (false, false), (false, false)]);
}

// Core pp.70, 191. Publication must see the slug, not the first (flak) bin.
#[test]
fn publish_the_aim_of_the_declared_slug() {
    let mut ms = [unit(0, 50), unit(1, 50)];
    ms[1].pos = Coord::new(4, 5);
    ms[1].shutdown = true;
    ms[0].add_weapon(WeaponType::AC10, LOC_RT, false).unwrap();
    ms[0].add_ammo(WeaponType::AC10, LOC_LT, 2);
    ms[0].ammo[0].shots = 1;
    ms[0].ammo[0].munition = Munition::Flak;
    let mut d = WeaponDeclaration { weapon_mask: 1, target_idx: 1, ..WeaponDeclaration::hold(0) };
    d.aim[0] = LOC_CT as u8;
    d.bin[0] = 1;
    let _guard = alternating_turns::scoped(&[], &[], &[], &[]);
    let published = phase_history::publish(&board(), &mut ms, d, &[d], crate::equipment_rules::BinPolicy::Drain);
    assert_eq!(alternating_turns::declared(), [published]);
    assert_eq!((published.weapon_mask, published.bin[0], published.aim[0]), (1, 1, LOC_CT as u8));
}

// Core pp.78, 89, 194. The first charge group alone gets the 5+ check.
#[test]
fn lance_charge_follows_an_absent_arm() {
    let mut ms = [unit(0, 30), unit(1, 50)];
    ms[0].melee_weapon[0] = MeleeWeapon::Lance;
    ms[0].x6_mut().charge_weapon = melee6::CHARGE_LANCE;
    destroy_location(&mut ms[1], LOC_LA);
    let hp = ms[1].internal[LOC_LT];
    charge(&board(), &mut ms, 5, &mut dice(|r| r.roll_2d6() == 6 && r.roll_2d6() == 10
        && r.roll_2d6() == 5 && r.roll_2d6() <= 7));
    assert_eq!((ms[1].armor[LOC_LT], ms[1].internal[LOC_LT]), (15, hp - 1));
}

// Core pp.94-95, 196. A spent slot imported next phase no longer protects.
#[test]
fn spent_spike_slot_on_a_new_record() {
    let mut ms = [unit(0, 50), unit(1, 50)];
    spikes(&mut ms[1], LOC_LT);
    live_spent_crit(&board(), &mut ms[1], LOC_LT, 0);
    assert!(ms[1].crit_hit[LOC_LT][0] && !melee6::spiked(&ms[1], LOC_LT));
    cd_groups(&board(), &mut ms[1], 5, Arc::Front, None, &mut dice(|r| r.roll_2d6() == 8));
    assert_eq!(ms[1].armor[LOC_LT], 15);
}

// Core pp.70, 90, 203. A reroll never repeats the one aim die.
#[test]
fn no_second_aim_roll_at_an_absent_head() {
    let mut r = dice(|r| r.d6() == 4 && r.roll_2d6() == 8);
    let at = crate::wet6::aimed_location(&board(), &headless(), Arc::Rear, LOC_HD, false, false, &mut r);
    assert_eq!(at, (LOC_LT, true, false));
}

#[test]
fn physical_forecast_reweights_the_remaining_faces() {
    for table in [PhysTable::Full, PhysTable::Punch, PhysTable::Kick] {
        let mut p = 0.0;
        melee6::each_location(&headless(), table, Arc::Rear, |loc, rear, weight, _| {
            assert!(rear && loc != LOC_HD);
            p += weight;
        });
        assert!((p - 1.0f32).abs() < 1e-6);
    }
}

// Core pp.56, 123, 182, 192, 250 and Xotl 91570. The Quickdraw's integral
// SRM-4 fires once. Four missiles light surviving woods at phase end.
#[test]
fn os_hex_quickdraw_inferno() {
    use crate::phase_history::{bind_public, import_public, PublicHistory, PublicPhase};
    let root = std::path::PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap());
    let mut a = crate::mtf::parse_mtf_file(root.join("3050U/Quickdraw QKD-5M.mtf"), 7, 0).unwrap();
    let CritSlot::Weapon(w) = a.crits[LOC_CT][11] else { panic!("missing CT launcher") };
    let w = usize::from(w);
    assert_eq!(a.weapons[w].wtype, WeaponType::SRM4);
    assert!(crate::table6::one_shot(&a, w));
    crate::munition6::load_integral(&mut a, w, WeaponType::SRM4, Munition::Inferno, false).unwrap();
    (a.pos, a.facing, a.gunnery) = (Coord::new(4, 8), 0, 7);
    let hex = Coord::new(4, 7);
    let h = fire_smoke::HexAttack { attacker: 0, w_idx: w, hex, secondary: false, twist: 0, x6: Default::default() };
    let history = PublicHistory {
        phase: PublicPhase { session: 1, round: 1, observer: 0, loser: 0, used: [1, 0], dealt: None },
        actor_ids: &[7], shots: &[WeaponDeclaration::hold(0)], hex: &[h], finders: &[], standalone: &[],
    };
    for (roll, cluster, lights) in [(8, 12, true), (8, 7, false), (2, 12, false)] {
        let mut b = board();
        b.switches = crate::equipment_switches::EquipmentSwitches::NONE;
        b.get_mut(hex).woods = 1;
        let mut ms = [a];
        let bound = bind_public(&b, &ms, history).unwrap();
        import_public(&b, &mut ms, &bound, history).unwrap();
        assert_eq!(fire_smoke::hex_to_hit(&b, &a, w, hex, 0, false), Some(3));
        let mut rng = dice(|r| r.roll_2d6() == roll && r.roll_2d6() == cluster);
        fire_smoke::begin_phase();
        fire_smoke::resolve_with_spots(&b, &[a], &mut ms, &[h], &mut rng, None);
        assert_eq!(b.get(hex).fire, 0);
        let lit = fire_smoke::end_ranged_phase(&mut b);
        assert_eq!(ms[0].ammo, a.ammo);
        assert_eq!((ms[0].mount(w).flags & MOUNT_SPENT != 0, ms[0].weapon_heat_this_turn, lit.contains(&hex)),
            (true, 3, lights), "roll {roll}, cluster {cluster}");
        assert_eq!(b.get(hex).fire == crate::hex::FIRE_NEW, lights);
        assert!(!ms[0].weapon_ready(w));
        assert_eq!(crate::fire6::draw_burst(&mut ms[0], w, BIN_AUTO, 1), 0);
    }
}

// Core pp.56, 182, 186-187, 192. One-shot and improved one-shot launchers
// have the same expenditure rule on a unit, woods or an empty hex. A Streak
// without a lock does not fire. A matching external bin is never a fallback.
#[test]
fn os_hex_and_unit_expenditure() {
    use crate::equipment_switches::{EquipmentSwitches, HEX_SHOTS};
    use crate::{munition6, table6};
    use WeaponType::*;
    let mut cases = vec![(RocketLauncher10, Munition::Standard, 0)];
    for flag in [MOUNT_ONE_SHOT, MOUNT_IMPROVED_ONE_SHOT] {
        for (gun, kind) in [
            (SRM4, Munition::Standard), (SRM4, Munition::Acid), (SRM4, Munition::ArtemisIv),
            (SRM4, Munition::NarcEquipped), (LRM5, Munition::SemiGuided),
            (StreakSRM4, Munition::Standard), (SRM4, Munition::Inferno),
        ] {
            cases.push((gun, kind, flag));
        }
    }
    for (gun, kind, flag) in cases {
        let mut a = unit(0, 55);
        a.gunnery = 7;
        a.add_weapon(gun, LOC_RT, false).unwrap();
        a.add_ammo(if flag == 0 { SRM4 } else { gun }, LOC_LT, 1);
        if flag != 0 {
            a.x6_mut().mounts[0].flags = flag;
            if kind == Munition::ArtemisIv { a.push_crit(LOC_RT, CritSlot::ArtemisIV(0)); }
            munition6::load_integral(&mut a, 0, gun, kind, false).unwrap();
            assert_eq!(a.weapons[0].guided(), kind == Munition::ArtemisIv);
        }
        assert!(table6::one_shot(&a, 0) && a.weapon_ready(0));
        let mut t = unit(1, 55);
        if gun == LRM5 { t.pos.y = 1; }
        for hit in [true, false] {
            let roll = if hit { 12 } else { 2 };
            let rng = dice(|r| r.roll_2d6() == roll && r.roll_2d6() == 12);
            let fired = hit || !gun.spec().is_streak;
            let check = |out: &Mech| {
                assert_eq!(out.ammo, a.ammo);
                assert_eq!((out.weapon_ready(0), out.mount(0).flags & MOUNT_SPENT != 0, out.weapon_heat_this_turn),
                    (!fired, fired, if fired { gun.spec().heat } else { 0 }), "{gun:?} {kind:?} {flag} hit={hit}");
            };
            let mut b = board();
            b.switches = EquipmentSwitches::of(HEX_SHOTS);
            let mut ms = [a, t];
            let d = WeaponDeclaration { weapon_mask: 1, target_idx: 1, ..WeaponDeclaration::hold(0) };
            let _turn = alternating_turns::scoped(&[d], &[], &[], &[]);
            resolve_declared_weapon_phase(&mut b.clone(), &mut ms, &[d], &mut rng.clone());
            check(&ms[0]);
            if kind == Munition::Inferno {
                assert_eq!(ms[1].outside_heat, if hit { 8 } else { 0 });
                assert_eq!(ms[1].armor, t.armor);
            } else {
                assert_eq!(ms[1].armor != t.armor, hit, "{gun:?} {kind:?}");
            }
            let hex = t.pos;
            let h = fire_smoke::HexAttack { attacker: 0, w_idx: 0, hex, secondary: false, twist: 0, x6: Default::default() };
            assert_eq!(phase_history::check_volley(&a, &WeaponDeclaration::hold(0), &[h]), Ok(()));
            for woods in [0, 1] {
                let mut b = b.clone();
                b.get_mut(hex).woods = woods;
                let mut out = [a];
                fire_smoke::begin_phase();
                fire_smoke::resolve_with_spots(&b, &[a], &mut out, &[h], &mut rng.clone(), None);
                let lit = fire_smoke::end_ranged_phase(&mut b);
                check(&out[0]);
                assert_eq!(lit.contains(&hex), hit && woods == 1 && kind == Munition::Inferno);
            }
        }
    }
}
