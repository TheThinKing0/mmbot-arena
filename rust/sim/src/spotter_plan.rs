//! Spotters of indirect fire, named with the attack (Core pp.62, 70). The name is stored in bits 24-29 of
//! `single_mask`: 0 = none, k + 1 = unit k.
use crate::combat::{prob_2d6, weapon_to_hit_planned, SpotPlan, WeaponDeclaration};
use crate::hex::Board;
use crate::mech::{Mech, MAX_WEAPONS};

const SHIFT: u32 = 24;
const FIELD: u32 = 63 << SHIFT;
/// The target of a spot order for something that is not a unit, such as a hex.
pub const NO_UNIT: usize = usize::MAX;

/// The spotter named by `d`.
#[inline]
pub fn named(d: &WeaponDeclaration) -> Option<usize> {
    let v = (d.single_mask & FIELD) >> SHIFT;
    (v != 0).then(|| v as usize - 1)
}

/// Name unit `k` as the spotter of `d`'s indirect volleys; None clears it.
#[inline]
pub fn set_named(d: &mut WeaponDeclaration, k: Option<usize>) {
    d.single_mask = (d.single_mask & !FIELD) | k.map_or(0, |k| ((k as u32 + 1) & 63) << SHIFT);
}

/// The weapon bits of a mask.
#[inline]
pub fn weapon_bits(mask: u32) -> u32 {
    mask & ((1u32 << MAX_WEAPONS) - 1)
}

/// May unit `s` spot `target` for `attacker` (Core p.62): a friendly, active unit with line of sight that is not
/// making a charge or DFA.
pub fn eligible(board: &Board, mechs: &[Mech], attacker: usize, s: usize, target: usize) -> bool {
    let (a, m) = (&mechs[attacker], &mechs[s]);
    s != attacker && m.alive && m.team == a.team && !m.shutdown && !m.pilot_unconscious && m.charge.is_none()
        && crate::los::combat_los(board, m, &mechs[target]).has_los
}

/// The indirect volleys of `d`: (target, mask of LRM weapons that would fire indirectly).
pub fn indirect_volleys(board: &Board, mechs: &[Mech], d: &WeaponDeclaration) -> Vec<(usize, u32)> {
    let a = &mechs[d.attacker_idx];
    let mut out = Vec::new();
    let sec = match d.secondary_target_idx {
        Some(s) if s != d.target_idx => Some((s, d.secondary_weapon_mask & !d.weapon_mask)),
        _ => None,
    };
    for (t, mask) in std::iter::once((d.target_idx, d.weapon_mask)).chain(sec) {
        let mask = weapon_bits(mask);
        if mask == 0 || t == d.attacker_idx || !mechs[t].alive {
            continue;
        }
        let lrm: u32 = (0..a.num_weapons as usize)
            .filter(|&w| mask & (1 << w) != 0 && a.weapons[w].wtype.spec().is_lrm)
            .fold(0, |m, w| m | 1 << w);
        if lrm != 0 && !crate::los::combat_los(board, a, &mechs[t]).has_los {
            out.push((t, lrm));
        }
    }
    out
}

/// The spot plan as named, bound in declaration order. A volley without an eligible spotter is refused.
pub fn plan(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> SpotPlan {
    plan_with_hex(board, mechs, decls, &[], &[])
}

/// `orders`: the units that spot by an order of their own, each with its target. Such a unit spots that target whether or not
/// a volley uses it, and no other (Core p.62).
pub fn plan_with_hex(board:&Board, mechs:&[Mech], decls:&[WeaponDeclaration],
                     hex:&[crate::fire_smoke::HexAttack], orders:&[(usize,usize)]) -> SpotPlan {
    let attacking: Vec<bool> = (0..mechs.len())
        .map(|i| hex.iter().any(|a|a.attacker==i) || decls.iter().any(|d| d.attacker_idx == i && weapon_bits(d.weapon_mask | d.secondary_weapon_mask) != 0))
        .collect();
    let mut p = SpotPlan { spots: vec![None; mechs.len()], pairs: Vec::new() };
    for (s, m) in mechs.iter().enumerate() {
        p.spots[s] = m.tagged;
    }
    for &(s, t) in orders {
        p.spots[s] = Some(t);
    }
    for d in decls {
        let a = &mechs[d.attacker_idx];
        if !a.alive || a.shutdown || a.pilot_unconscious || a.charge.is_some() {
            continue;
        }
        for (t, _) in indirect_volleys(board, mechs, d) {
            let Some(s) = named(d) else { continue };
            if s >= mechs.len() || !eligible(board, mechs, d.attacker_idx, s, t) || p.spots[s].is_some_and(|x| x != t)
                || p.pairs.iter().any(|q| q.0 == d.attacker_idx && q.1 == t)
            {
                continue;
            }
            let m = &mechs[s];
            let los = crate::los::combat_los(board, m, &mechs[t]);
            let cost = m.spotter_move_mod() + los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover)
                - crate::probe::spotter_relief(board, a, m, &mechs[t])
                + i32::from(attacking[s] && m.tagged.is_none() && !crate::equipment_rules::console_active(m)); // Core p.203
            p.spots[s] = Some(t);
            p.pairs.push((d.attacker_idx, t, cost));
        }
    }
    p
}

/// Expected damage of all declared weapons under their spot plan (Core p.70).
pub fn value(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> f32 {
    value_with_hex(board,mechs,decls,&[],&[])
}

// Unit targets only. The spotter modifier counts once, however many shots the spotter fires.
pub fn value_with_hex(board:&Board, mechs:&[Mech], decls:&[WeaponDeclaration],
                      hex:&[crate::fire_smoke::HexAttack], orders:&[(usize,usize)]) -> f32 {
    let p = plan_with_hex(board, mechs, decls, hex, orders);
    let mut v = 0.0;
    for d in decls {
        let loaded = crate::lbx::switched(mechs, d.attacker_idx, d.other_load);
        let mechs = &loaded[..];
        let a = &mechs[d.attacker_idx];
        let sec = d.secondary_target_idx.filter(|&s| s != d.target_idx);
        for w in 0..a.num_weapons as usize {
            let (t, is_sec) = if d.weapon_mask & (1 << w) != 0 {
                (d.target_idx, false)
            } else if sec.is_some() && d.secondary_weapon_mask & (1 << w) != 0 {
                (sec.unwrap(), true)
            } else {
                continue;
            };
            if !mechs[t].alive {
                continue;
            }
            let sec_non_front = is_sec && crate::los::firing_arc(a.pos, a.facing, if d.torso_twist == crate::combat::ARMS_REVERSED { 0 } else { d.torso_twist }, mechs[t].pos) != crate::los::Arc::Front;
            let Some((tn, _, indirect)) = weapon_to_hit_planned(board, mechs, d.attacker_idx, t, w, d.torso_twist, sec_non_front, &p) else { continue };
            v += prob_2d6(tn) * a.weapons[w].wtype.expected_damage_on_hit_with_mod(crate::combat::damage_distance(board, a, w, &mechs[t]), crate::guidance::cluster_mod(board, mechs, a, w, &mechs[t], indirect));
        }
    }
    v
}

/// One side's choice of spotters (Core p.62): for every unnamed indirect volley a spotter or a hold, and for every
/// spotter whether it fires itself, for the most expected damage. Ties keep fewer changes and the lowest unit index.
pub fn assign(board: &Board, mechs: &[Mech], decls: &mut [WeaponDeclaration]) {
    // the open choices: (declaration, indirect volley target, its LRM mask, candidate spotters)
    let mut open: Vec<(usize, usize, u32, Vec<usize>)> = Vec::new();
    for (k, d) in decls.iter().enumerate() {
        if named(d).is_some() {
            continue;
        }
        for (t, lrm) in indirect_volleys(board, mechs, d) {
            let c: Vec<usize> = (0..mechs.len()).filter(|&s| eligible(board, mechs, d.attacker_idx, s, t)).collect();
            open.push((k, t, lrm, c));
        }
    }
    if open.is_empty() {
        return;
    }
    // Two indirect volleys of one declaration share a spotter. The option at index candidates.len() is to hold.
    let radix: Vec<usize> = open.iter().map(|o| o.3.len() + 1).collect();
    let combos: usize = radix.iter().product::<usize>().min(4096);
    let base: Vec<WeaponDeclaration> = decls.to_vec();
    let mut best: Option<(f32, usize, Vec<WeaponDeclaration>)> = None;
    for code in 0..combos {
        let mut c = code;
        let mut ds = base.clone();
        let mut changes = 0usize;
        let mut spotters: Vec<usize> = Vec::new();
        let mut ok = true;
        for (o, r) in open.iter().zip(&radix) {
            let pick = c % r;
            c /= r;
            let d = &mut ds[o.0];
            if pick == o.3.len() {
                d.weapon_mask &= !o.2;
                d.secondary_weapon_mask &= !o.2;
                changes += 1;
            } else {
                let s = o.3[pick];
                if named(d).is_some_and(|x| x != s) {
                    ok = false;
                    break;
                }
                set_named(d, Some(s));
                spotters.push(s);
            }
        }
        if !ok {
            continue;
        }
        spotters.sort_unstable();
        spotters.dedup();
        // Core p.70: the attack takes +1 if the spotter attacks
        let holders: Vec<usize> = spotters.iter().copied().filter(|&s| ds.iter().any(|d| d.attacker_idx == s
            && weapon_bits(d.weapon_mask | d.secondary_weapon_mask) != 0)).collect();
        for hold in 0..(1usize << holders.len().min(4)) {
            let mut dh = ds.clone();
            let mut ch = changes;
            for (b, &s) in holders.iter().enumerate().take(4) {
                if hold & (1 << b) != 0 {
                    for d in dh.iter_mut().filter(|d| d.attacker_idx == s) {
                        d.weapon_mask = 0;
                        d.secondary_weapon_mask = 0;
                    }
                    ch += 1;
                }
            }
            let v = value(board, mechs, &dh);
            let better = match &best {
                None => true,
                Some((bv, bc, _)) => v > *bv + 1e-6 || ((v - *bv).abs() <= 1e-6 && ch < *bc),
            };
            if better {
                best = Some((v, ch, dh));
            }
        }
    }
    if let Some((_, _, ds)) = best {
        decls.copy_from_slice(&ds);
    }
}

/// `assign` for each side's declarations in `decls`; their order is kept.
pub fn assign_sides(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> Vec<WeaponDeclaration> {
    let mut out = decls.to_vec();
    for team in 0..2u8 {
        let idx: Vec<usize> = (0..out.len()).filter(|&k| mechs.get(out[k].attacker_idx).is_some_and(|m| m.team == team)).collect();
        if idx.is_empty() {
            continue;
        }
        let mut side: Vec<WeaponDeclaration> = idx.iter().map(|&k| out[k]).collect();
        assign(board, mechs, &mut side);
        for (j, &k) in idx.iter().enumerate() {
            out[k] = side[j];
        }
    }
    out
}

/// One team's public declarations followed by one proposal. Use the real board and roster: `alternating_turns::view`
/// marks earlier shooters unconscious, which would remove their bindings.
pub fn assign_fixed(board: &Board, mechs: &[Mech], decls: &mut [WeaponDeclaration], fixed: usize) {
    assert_eq!(decls.len(), fixed + 1, "expected a fixed prefix and one proposal");
    let proposal = decls[fixed];
    let actor = proposal.attacker_idx;
    assert!(decls[..fixed].iter().all(|d| d.attacker_idx != actor
        && mechs[d.attacker_idx].team == mechs[actor].team), "expected a friendly prefix");

    let volleys = indirect_volleys(board, mechs, &proposal);
    let requested = named(&proposal);
    if volleys.is_empty() && !decls[..fixed].iter().any(|d| named(d) == Some(actor)) {
        return;
    }
    let hex=crate::alternating_turns::hex_attacks();
    let orders=crate::alternating_turns::spot_orders();
    let bound = plan_with_hex(board, mechs, &decls[..fixed], &hex, &orders).spots;
    let indirect = volleys.iter().fold(0u32, |mask, &(_, bits)| mask | bits);
    let mut best: Option<(f32, usize, WeaponDeclaration)> = None;
    let mut consider = |candidate: WeaponDeclaration, changes: usize| {
        decls[fixed] = candidate;
        let score = value_with_hex(board, mechs, decls, &hex, &orders);
        if best.as_ref().map_or(true, |&(v, n, _)| {
            score > v + 1e-6 || ((score - v).abs() <= 1e-6 && changes < n)
        }) {
            best = Some((score, changes, candidate));
        }
    };

    // One name and one target per spotter. Try the secondary target first, then the primary; ties go to the lowest
    // eligible unit index.
    let mut offered = false;
    for &(target, keep) in volleys.iter().rev() {
        for (s, &prior) in bound.iter().enumerate() {
            if requested.is_some_and(|k| k != s) || prior.is_some_and(|t| t != target)
                || !eligible(board, mechs, actor, s, target)
            {
                continue;
            }
            let mut d = withdraw_weapons(proposal, indirect & !keep);
            set_named(&mut d, Some(s));
            consider(d, volleys.len() - 1);
            offered = true;
        }
    }
    // An explicit name cannot be replaced. If it is ineligible, refuse the indirect part.
    if requested.is_none() || !offered {
        consider(withdraw_weapons(proposal, indirect), volleys.len());
    }
    // The actor may already have been named: value its own hold too, with the +1 saved by earlier LRMs.
    if bound[actor].is_some() && requested.is_none() {
        consider(WeaponDeclaration::hold(actor), 1);
    }
    decls[fixed] = best.expect("every volley can be held or assigned").2;
}

pub(crate) fn withdraw_weapons(mut d: WeaponDeclaration, remove: u32) -> WeaponDeclaration {
    d.weapon_mask &= !remove;
    d.secondary_weapon_mask &= !remove;
    if d.weapon_mask | d.secondary_weapon_mask == 0 {
        return WeaponDeclaration::hold(d.attacker_idx);
    }
    if remove != 0 && d.weapon_mask == 0 {
        // A surviving secondary target becomes the primary, or it would cost a split-fire penalty.
        d.target_idx = d.secondary_target_idx.expect("secondary shot needs a target");
        d.weapon_mask = d.secondary_weapon_mask;
        d.secondary_weapon_mask = 0;
    }
    if d.secondary_weapon_mask == 0 {
        d.secondary_target_idx = None;
    }
    set_named(&mut d, None);
    d.single_mask &= !remove;
    d.other_load &= !remove;
    for w in 0..MAX_WEAPONS {
        if remove & (1 << w) != 0 {
            d.aim[w] = crate::combat::AIM_NONE;
            d.bin[w] = crate::combat::BIN_AUTO;
        }
    }
    d
}

#[cfg(test)]
mod spotter_tests {
    use super::*;
    use crate::combat::{NO_AIM, NO_BIN};
    use crate::hex::Coord;
    use crate::mech::{CritSlot, EngineType, WeaponType, LOC_LT, LOC_RT};

    // Two launchers behind a ridge. Only unit 1 can see enemy units 3 and 4. Actor 0 has two LRMs on one bin.
    fn setup() -> (Board, Vec<Mech>) {
        crate::move_rules::set_all_off(false);
        crate::attack_rules::set_all_off(false);
        crate::game_rules::set_all_off(false);
        crate::game_rules::set_options(None);
        let mut board = Board::new_flat(16, 16);
        for x in 0..16 {
            board.get_mut(Coord::new(x, 7)).elevation = 4;
        }
        let unit = |id, team, x, y| {
            let mut m = Mech::new_empty(id, team, 0, "Test", 55, 1000, false,
                EngineType::Standard, false, 5, 0, 10, [12; 11], [true; 2], [true; 2]);
            m.pos = Coord::new(x, y);
            m
        };
        let mut ms = vec![unit(0, 0, 8, 12), unit(1, 0, 8, 4), unit(2, 0, 7, 12),
                          unit(3, 1, 7, 2), unit(4, 1, 8, 2)];
        for i in [0, 2] {
            ms[i].add_weapon(WeaponType::LRM10, LOC_LT, false).unwrap();
            ms[i].add_weapon(WeaponType::LRM10, LOC_RT, false).unwrap();
            ms[i].add_ammo(WeaponType::LRM10, LOC_LT, 2);
            assert_eq!(ms[i].crits[2][2], CritSlot::Ammo(0));
        }
        ms[1].add_weapon(WeaponType::MachineGun, LOC_RT, false).unwrap();
        ms[1].add_ammo(WeaponType::MachineGun, LOC_RT, 1);
        ms[1].gunnery = 6;
        assert!(!eligible(&board, &ms, 0, 2, 4) && eligible(&board, &ms, 0, 1, 4));
        (board, ms)
    }

    fn shot(actor: usize, target: usize) -> WeaponDeclaration {
        let mut d = WeaponDeclaration::hold(actor);
        d.target_idx = target;
        d.weapon_mask = if actor == 1 { 1 } else { 3 };
        d.bin[0] = 0;
        if actor != 1 { d.bin[1] = 0; }
        d
    }

    fn held(d: &WeaponDeclaration) {
        assert_eq!(d.weapon_mask | d.secondary_weapon_mask | d.single_mask, 0);
        assert_eq!(d.bin, NO_BIN);
        assert_eq!(d.aim, NO_AIM);
        assert_eq!(d.secondary_target_idx, None);
        assert_eq!(d.target_idx, d.attacker_idx);
    }

    #[test]
    fn empty_prefix_matches_single_assign_and_debits_both_launchers() {
        let (b, mut ms) = setup();
        let mut ds = [shot(0, 4)];
        let mut old = ds;
        assign(&b, &ms, &mut old);
        assign_fixed(&b, &ms, &mut ds, 0);
        assert_eq!(crate::alternating_turns::key(&ds[0]), crate::alternating_turns::key(&old[0]));
        assert_eq!(named(&ds[0]), Some(1));
        let before = ms[0].ammo[0].shots;
        crate::combat::resolve_weapon_phase(&b, &mut ms, &ds, &mut crate::rng::Rng::new(5));
        assert_eq!(ms[0].ammo[0].shots, before - 2);
        assert_eq!(ms[0].weapon_heat_this_turn, 8);
    }

    #[test]
    fn no_eligible_spotter_means_no_public_bins_or_incoming_shots() {
        let (b, mut ms) = setup();
        ms[1].shutdown = true;
        let mut ds = [shot(0, 4)];
        assert_eq!(crate::alternating_turns::incoming_declared(&b, &ms, &ds, 4).shots, 2);
        assign_fixed(&b, &ms, &mut ds, 0);
        held(&ds[0]);
        assert_eq!(crate::alternating_turns::incoming_declared(&b, &ms, &ds, 4).shots, 0);
        let before = ms[0].ammo[0].shots;
        crate::combat::resolve_weapon_phase(&b, &mut ms, &ds, &mut crate::rng::Rng::new(5));
        assert_eq!(ms[0].ammo[0].shots, before);
        assert_eq!(ms[0].weapon_heat_this_turn, 0);
    }

    #[test]
    fn prior_name_binds_one_target_but_can_serve_more_launchers() {
        let (b, ms) = setup();
        let mut first = [shot(0, 4)];
        assign_fixed(&b, &ms, &mut first, 0);
        for t in [3, 4] {
            let mut ds = [first[0], shot(2, t)];
            assign_fixed(&b, &ms, &mut ds, 1);
            assert_eq!(crate::alternating_turns::key(&ds[0]), crate::alternating_turns::key(&first[0]));
            assert_eq!(plan(&b, &ms, &ds).spots[1], Some(4));
            if t == 3 {
                held(&ds[1]);
            } else {
                assert_eq!(named(&ds[1]), Some(1));
                assert_eq!(ds[1].weapon_mask, 3);
                assert_eq!(plan(&b, &ms, &ds).pairs.len(), 2);
            }
        }
    }

    #[test]
    fn a_tag_hit_spots_without_a_penalty_and_no_other_target() {
        let (b, mut ms) = setup();
        let order = |ms: &[Mech]| {
            let ds = [shot(1, 4), { let mut d = shot(0, 4); set_named(&mut d, Some(1)); d }];
            let p = plan(&b, ms, &ds);
            (p.indirect_mod(0, 4), weapon_to_hit_planned(&b, ms, 1, 4, 0, 0, false, &p).unwrap().0)
        };
        let (indirect, own) = order(&ms);
        ms[1].tagged = Some(4);
        assert_eq!(order(&ms), (indirect.map(|m| m - 1), own - 1));
        for t in [3, 4] {
            let mut ds = [shot(0, t)];
            assign_fixed(&b, &ms, &mut ds, 0);
            assert_eq!(named(&ds[0]), (t == 4).then_some(1));
        }
        crate::combat::begin_round(&mut ms);
        assert_eq!(ms[1].tagged, None);
    }

    #[test]
    fn explicit_ineligible_name_never_drafts_a_replacement() {
        let (b, ms) = setup();
        let mut ds = [shot(0, 4)];
        set_named(&mut ds[0], Some(2));
        assign_fixed(&b, &ms, &mut ds, 0);
        held(&ds[0]);
    }

    #[test]
    fn direct_fire_can_be_held_only_on_the_spotters_own_turn() {
        let (b, ms) = setup();
        let mut ds = [shot(0, 4), shot(1, 4)];
        assign_fixed(&b, &ms, &mut ds[..1], 0);
        let public = crate::alternating_turns::key(&ds[0]);
        assert_eq!(named(&ds[0]), Some(1));
        let firing = value(&b, &ms, &ds);
        assign_fixed(&b, &ms, &mut ds, 1);
        assert!(value(&b, &ms, &ds) > firing);
        held(&ds[1]);
        assert_eq!(crate::alternating_turns::key(&ds[0]), public);

        // In reverse order, a weak shot already published must stand.
        let mut reversed = [shot(1, 4), shot(0, 4)];
        let earlier = crate::alternating_turns::key(&reversed[0]);
        assign_fixed(&b, &ms, &mut reversed, 1);
        assert_eq!(crate::alternating_turns::key(&reversed[0]), earlier);
        assert_eq!(named(&reversed[1]), Some(1));
        assert_eq!(plan(&b, &ms, &reversed).indirect_mod(0, 4), Some(1));
    }

    #[test]
    fn withdraw_only_the_unspotted_part_of_a_split_and_its_metadata() {
        let (b, mut ms) = setup();
        ms[1].shutdown = true;
        ms[3].pos = Coord::new(8, 9); // visible on the near side of the ridge
        let mut ds = [shot(0, 4)];
        ds[0].weapon_mask = 1;
        ds[0].secondary_target_idx = Some(3);
        ds[0].secondary_weapon_mask = 2;
        ds[0].aim[0] = 1;
        ds[0].single_mask = 1;
        assign_fixed(&b, &ms, &mut ds, 0);
        let d = &ds[0];
        assert_eq!((d.target_idx, d.weapon_mask, d.secondary_target_idx), (3, 2, None));
        assert_eq!((d.bin[0], d.bin[1]), (crate::combat::BIN_AUTO, 0));
        assert_eq!(d.single_mask, 0);
        assert_eq!(d.aim, NO_AIM);
    }

    #[test]
    fn split_indirect_cannot_advertise_two_targets_for_one_name() {
        let (b, ms) = setup();
        let mut ds = [shot(0, 4)];
        ds[0].weapon_mask = 1;
        ds[0].secondary_target_idx = Some(3);
        ds[0].secondary_weapon_mask = 2;
        assign_fixed(&b, &ms, &mut ds, 0);
        assert_eq!(indirect_volleys(&b, &ms, &ds[0]).len(), 1);
        assert_eq!(plan(&b, &ms, &ds).pairs.len(), 1);
        assert_eq!(ds[0].bin.iter().filter(|&&bin| bin != crate::combat::BIN_AUTO).count(), 1);
    }

    #[test]
    #[should_panic(expected = "fixed prefix and one proposal")]
    fn rejects_future_declarations() {
        let (b, ms) = setup();
        assign_fixed(&b, &ms, &mut [shot(0, 4), shot(1, 4)], 0);
    }
}
