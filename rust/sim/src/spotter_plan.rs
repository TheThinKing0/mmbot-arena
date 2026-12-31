//! Spotters of indirect fire (Core pp.62, 70). FA01 stores the name in
//! single_mask bits 24..29. FA02 dedicates a separate byte to it.
use crate::combat::{prob_2d6, weapon_to_hit_planned, SpotPlan, WeaponDeclaration};
use crate::hex::Board;
use crate::target6::{Target,Binding,SpotOrder};
use crate::mech::{Mech, MAX_WEAPONS};

const SHIFT: u32 = 24;
const FIELD: u32 = 63 << SHIFT;
/// Pre-v6 -1. Never a wildcard and never a known hex.
pub const NO_UNIT: Target = Target::Unknown;

/// The spotter named by `d`.
#[inline]
pub fn named(d: &WeaponDeclaration) -> Option<usize> {
    let v = if crate::mek_b_records::wide() {
        u32::from(d.x6().spotter)
    } else {
        (d.single_mask & FIELD) >> SHIFT
    };
    (v != 0).then(|| v as usize - 1)
}

/// Name unit `k` as the spotter of `d`'s indirect volleys; None clears it.
#[inline]
pub fn set_named(d: &mut WeaponDeclaration, k: Option<usize>) {
    if crate::mek_b_records::wide() {
        let v = k.map_or(0, |i| (i as u8 + 1) & 63);
        if v != d.x6().spotter { d.x6_mut().spotter = v; }
        return;
    }
    d.single_mask = (d.single_mask & !FIELD) | k.map_or(0, |k| ((k as u32 + 1) & 63) << SHIFT);
}

/// The weapon bits of a mask.
#[inline]
pub fn weapon_bits(mask: u32) -> u32 {
    mask & ((1u32 << MAX_WEAPONS) - 1)
}

/// May unit `s` spot `target` for `attacker` (Core p.62): a friendly, active unit with line of sight that is not
/// making a charge or DFA. Under `TAG_STEP` a unit that hit with TAG spots that target and no other (p.70);
/// without the switch a tagged target still binds its spotter in `plan_with_hex`. A unit with a haywire pod spots for nobody (p.193):
/// no switch, since no unit of 0.1.3 can carry a pod.
pub fn eligible(board: &Board, mechs: &[Mech], attacker: usize, s: usize, target: usize) -> bool {
    let (a, m) = (&mechs[attacker], &mechs[s]);
    !(crate::alternating_turns::indirect_plan() && crate::alternating_turns::club_finders().contains(&s))
        && s != attacker && m.alive && m.team == a.team && (!m.ally || a.ally) && !m.shutdown && !m.pilot_unconscious && m.charge.is_none()
        && (!board.switches.on(crate::equipment_switches::TAG_STEP) || crate::tag6::may_spot(m, target))
        && !crate::narc6::carries(m, crate::narc6::HAYWIRE)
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
    let extra = d.has_more().then(|| d.groups(mechs));
    let ordinary = std::iter::once((d.target_idx, d.weapon_mask)).chain(sec).filter(|_| extra.is_none());
    for (t, mask) in ordinary.chain(extra.iter().flatten().map(|g| (g.0, g.1))) {
        let mask = weapon_bits(mask);
        if mask == 0 || t == d.attacker_idx || !mechs[t].alive {
            continue;
        }
        let lrm: u32 = (0..a.num_weapons as usize)
            .filter(|&w| mask & (1 << w) != 0 && crate::fire6::may_fire_indirectly(a, w))
            .fold(0, |m, w| m | 1 << w);
        if lrm != 0 && !crate::los::combat_los(board, a, &mechs[t]).has_los {
            let lrm = if crate::narc6::carries(&mechs[t], crate::narc6::HOMING) {
                let ecm = crate::ecm6::pair(board, mechs, a, &mechs[t]);
                (0..a.num_weapons as usize).filter(|&w| crate::narc6::weapon_needs_no_spotter(a, &mechs[t], w, d.bin[w], ecm))
                    .fold(lrm, |m, w| m & !(1 << w))
            } else {
                lrm
            };
            if lrm != 0 {
                out.push((t, lrm));
            }
        }
    }
    out
}

/// The spot plan as named, bound in declaration order. A volley without an eligible spotter is refused.
pub fn plan(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> SpotPlan {
    plan_with_hex(board, mechs, decls, &[], &[])
}

/// Binds the units that spot a structure for the shots of `hex`.
pub(crate) fn spot_structures(p: &mut SpotPlan, hex: &[crate::fire_smoke::HexAttack]) {
    for a in hex.iter().filter(|a| a.x6().spotter != 0 && a.x6().kind != crate::bldfire6::AT_GROUND) {
        p.spots[usize::from(a.x6().spotter) - 1].get_or_insert(a.target());
    }
}

/// `orders`: the units that spot by an order of their own, each with its target. Such a unit spots that target whether or not
/// a volley uses it, and no other (Core p.62).
pub fn plan_with_hex(board:&Board, mechs:&[Mech], decls:&[WeaponDeclaration],
                     hex:&[crate::fire_smoke::HexAttack], orders:&[SpotOrder]) -> SpotPlan {
    let attacking: Vec<bool> = (0..mechs.len())
        .map(|i| hex.iter().any(|a|a.attacker==i) || decls.iter().any(|d| d.attacker_idx == i && (weapon_bits(d.weapon_mask | d.secondary_weapon_mask) != 0 || d.x6().launches != 0 || d.x6().outside_attack)))
        .collect();
    let mut p = SpotPlan { spots: vec![None; mechs.len()], pairs: Vec::new(), bindings: Vec::new() };
    for (s, m) in mechs.iter().enumerate() {
        p.spots[s] = m.tagged.map(Target::Unit);
    }
    for &(s, t) in orders {
        p.spots[s] = Some(t);
    }
    spot_structures(&mut p, hex);
    for (s, t) in crate::alternating_turns::arrow_spots() {
        if let Some(spot @ None) = p.spots.get_mut(s) { *spot = Some(t); }
    }
    for d in decls {
        let a = &mechs[d.attacker_idx];
        if !a.alive || a.shutdown || a.pilot_unconscious || a.charge.is_some() {
            continue;
        }
        for (t, mask) in indirect_volleys(board, mechs, d) {
            // The server has already bound this public shot. Never give the
            // spotter a Mek slot, or ask our planner to choose a substitute.
            if usize::from(d.x6().outside_target) == t + 1 {
                p.pairs.push((d.attacker_idx, t, i32::from(d.x6().outside_mod)));
                continue;
            }
            let Some(s) = named(d) else { continue };
            if s >= mechs.len() || !eligible(board, mechs, d.attacker_idx, s, t) || p.spots[s].is_some_and(|x| x != Target::Unit(t))
                || p.pairs.iter().any(|q| q.0 == d.attacker_idx && q.1 == t)
            {
                continue;
            }
            let m = &mechs[s];
            let los = crate::los::combat_los(board, m, &mechs[t]);
            let cost = m.spotter_move_mod() + los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover)
                - crate::probe::spotter_relief(board, a, m, &mechs[t]) - crate::bldsight6::hidden_mod(board, &mechs[t])
                + i32::from(attacking[s] && m.tagged.is_none() && !crate::equipment_rules::console_active(m)); // Core p.203
            p.spots[s] = Some(Target::Unit(t));
            for mount in (0..a.num_weapons as usize).filter(|&w| mask >> w & 1 != 0 && crate::area6::cannon(a.weapons[w].wtype)) {
                p.bindings.push((Binding { shooter:d.attacker_idx, mount, target:Target::Unit(t), spotter:s },cost));
            }
            p.pairs.push((d.attacker_idx, t, cost));
        }
    }
    // The server binds one spotter per shooter and typed target. Keep
    // that name on each mount and never infer a missing public binding.
    if !crate::target6::representable(hex) {return p;}
    for h in hex.iter().filter(|h| h.x6().spotter != 0 && h.x6().kind == crate::bldfire6::AT_GROUND) {
        let s = usize::from(h.x6().spotter - 1);
        let Some(m) = mechs.get(s) else { continue };
        let a = &mechs[h.attacker];
        if s == h.attacker || !m.alive || m.team != a.team || m.ally && !a.ally || m.shutdown
            || m.pilot_unconscious || m.charge.is_some() || crate::narc6::carries(m,crate::narc6::HAYWIRE)
            || !board.in_bounds(h.hex) || !board.in_bounds(m.pos) || h.w_idx >= a.num_weapons as usize
            || !(crate::area6::cannon(a.weapons[h.w_idx].wtype) || crate::mines6::order(a,h) && crate::fire6::may_fire_indirectly(a,h.w_idx)) { continue; }
        let target = h.target();
        // A successful unit TAG (p.200, E05) binds the Mek, not its hex.
        if p.spots[s].is_some_and(|other| other != target) { continue; }
        if !crate::fire_smoke::line_known(board,m,h.hex)
            || !crate::fire_smoke::line_known(board,a,h.hex) {continue;}
        let los = crate::fire_smoke::hex_sight(board,m,h.hex);
        if !los.has_los || crate::fire_smoke::hex_sight(board,a,h.hex).has_los { continue; }
        let t = crate::fire_smoke::hex_target(board,m,h.hex);
        let cost = m.spotter_move_mod() + los.modifier - i32::from(los.target_woods)
            - i32::from(los.partial_cover) - crate::probe::spotter_relief(board,a,m,&t)
            + i32::from(attacking[s] && !crate::equipment_rules::console_active(m));
        p.spots[s] = Some(target);
        p.bindings.push((h.binding().unwrap(),cost));
    }
    p
}

/// Expected damage of all declared weapons under their spot plan (Core p.70).
pub fn value(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> f32 {
    value_with_hex(board,mechs,decls,&[],&[])
}

// Unit targets only. The spotter modifier counts once, however many shots the spotter fires.
pub fn value_with_hex(board:&Board, mechs:&[Mech], decls:&[WeaponDeclaration],
                      hex:&[crate::fire_smoke::HexAttack], orders:&[SpotOrder]) -> f32 {
    let p = plan_with_hex(board, mechs, decls, hex, orders);
    let mut v = 0.0;
    let mut heats: Vec<_> = mechs.iter().map(|t| crate::heat_worth::Heats::on(board, t)).collect();
    for d in decls {
        for x in volley_values(board, mechs, d, &p) {
            v += x.points(&mut heats);
        }
    }
    v
}

/// A weapon that can hit: its expected damage and, for plasma, its target, weapon and chance. What the heat of a plasma hit is
/// worth depends on the plasma shots before it, so it is added when a volley is counted.
#[derive(Clone, Copy)]
struct Shot(f32, usize, crate::mech::WeaponType, f32);
impl Shot {
    fn points(self, heats: &mut [crate::heat_worth::Heats]) -> f32 {
        let Shot(damage, t, w, hit) = self;
        damage + heats[t].add(w, hit)
    }
}

/// Each weapon of `d` that can hit, in order.
fn volley_values(board: &Board, mechs: &[Mech], d: &WeaponDeclaration, p: &SpotPlan) -> Vec<Shot> {
    let mut out = Vec::new();
    {
        let loaded = crate::loads::switched(mechs, d.attacker_idx, d.other_load);
        let mechs = &loaded[..];
        let a = &mechs[d.attacker_idx];
        let sec = d.secondary_target_idx.filter(|&s| s != d.target_idx);
        for w in 0..a.num_weapons as usize {
            let (t, is_sec) = if d.weapon_mask & (1 << w) != 0 {
                (d.target_idx, false)
            } else if sec.is_some() && d.secondary_weapon_mask & (1 << w) != 0 {
                (d.secondary_for(w).unwrap(), true)
            } else {
                continue;
            };
            if !mechs[t].alive || crate::stealth6::split_refused(mechs, d, t) {
                continue;
            }
            let second = if d.has_more() || crate::stealth6::true_roles() { crate::stealth6::is_secondary(mechs, d, t) }
                else { is_sec && !crate::mek_turrets::front(a, d, mechs[t].pos) };
            let units = crate::fire6::firing(mechs, d.attacker_idx, w, d.bin[w]);
            let Some((tn, cover, indirect)) = weapon_to_hit_planned(board, &units, d.attacker_idx, t, w, d.posture(), second, p) else { continue };
            let hit = prob_2d6(tn);
            let wt = a.weapons[w].wtype;
            let heat_hit = if crate::heat_worth::flamer_cover(wt, cover) {
                hit * (1.0 - crate::quad6::leg_hit_frac(&mechs[t], crate::los::combat_arc(board, a, &mechs[t])))
            } else { hit };
            out.push(Shot(hit * crate::fire6::expected(board, &units, &units[d.attacker_idx], &mechs[t], w, d.x6().shots[w], indirect),
                t, wt, heat_hit));
        }
    }
    out
}

/// Expected damage of this shooter only, with the other shots present
/// for the spotter's attack modifier and any earlier target binding.
pub(crate) fn planned_damage(board: &Board, ms: &[Mech], d: &WeaponDeclaration, joint: &[WeaponDeclaration]) -> f32 {
    let mut side: Vec<_> = joint.iter().copied().filter(|x| x.attacker_idx != d.attacker_idx
        && ms[x.attacker_idx].team == ms[d.attacker_idx].team).collect();
    let at = side.len();
    side.push(*d);
    if named(d).is_none() && d.x6().outside_target == 0 && !indirect_volleys(board,ms,d).is_empty() {
        assign_fixed(board,ms,&mut side,at);
    }
    let p = plan_with_hex(board,ms,&side,&crate::alternating_turns::hex_attacks(),&crate::alternating_turns::spot_orders());
    let mut heats: Vec<_> = ms.iter().map(|t| crate::heat_worth::Heats::on(board,t)).collect();
    volley_values(board,ms,&side[at],&p).into_iter().map(|x| x.points(&mut heats)).sum()
}

/// What one declaration holds while the spotters are chosen: its two weapon masks and its named spotter.
#[derive(Clone, Copy, PartialEq)]
struct Choice {
    first: u32,
    second: u32,
    named: Option<usize>,
}

/// `value` of one side's declarations under many choices of spotters. What a volley is worth depends on its masks, the
/// spotter modifiers of its targets and whether the unit spots itself; sight lines do not change. Both are worked out once.
struct Values<'a> {
    board: &'a Board,
    mechs: &'a [Mech],
    base: &'a [WeaponDeclaration],
    /// Per declaration: its indirect volleys as (target, LRM mask, of the second target).
    volleys: Vec<Vec<(usize, u32, bool)>>,
    /// Per declaration and volley, by spotter: its modifier without its own attacks; None: it may not spot.
    costs: Vec<Vec<Vec<Option<Option<i32>>>>>,
    worth: Vec<Vec<(WorthKey, Vec<Shot>)>>,
    /// Each target before the first plasma shot, worked out when one comes.
    fresh: Vec<Option<crate::heat_worth::Heats<'a>>>,
    spots: Vec<Option<usize>>,
}
/// Masks, the modifiers of the first and the second target, and whether the unit spots.
type WorthKey = (u32, u32, [Option<i32>; 2], bool);

impl<'a> Values<'a> {
    fn new(board: &'a Board, mechs: &'a [Mech], base: &'a [WeaponDeclaration]) -> Self {
        let volleys: Vec<Vec<_>> = base.iter().map(|d| indirect_volleys(board, mechs, d).into_iter()
            .map(|(t, lrm)| (t, lrm, t != d.target_idx)).collect()).collect();
        let costs = volleys.iter().map(|v| v.iter().map(|_| vec![None; mechs.len()]).collect()).collect();
        Values { board, mechs, base, volleys, costs, worth: vec![Vec::new(); base.len()], fresh: vec![None; mechs.len()], spots: Vec::new() }
    }

    /// The same sum as `value`, added in the same order.
    fn of(&mut self, now: &[Choice]) -> f32 {
        let (board, mechs) = (self.board, self.mechs);
        self.spots.clear();
        self.spots.extend(mechs.iter().map(|m| m.tagged));
        let mut mods = [[None; 2]; crate::mech::MOST_UNITS];
        for (k, d) in self.base.iter().enumerate() {
            let a = &mechs[d.attacker_idx];
            if !a.alive || a.shutdown || a.pilot_unconscious || a.charge.is_some() {
                continue;
            }
            let Some(s) = now[k].named else { continue };
            for (n, &(t, lrm, second)) in self.volleys[k].iter().enumerate() {
                let mask = if second { now[k].second & !now[k].first } else { now[k].first };
                if mask & lrm == 0 || s >= mechs.len() {
                    continue;
                }
                let m = &mechs[s];
                let cost = *self.costs[k][n][s].get_or_insert_with(|| eligible(board, mechs, d.attacker_idx, s, t).then(|| {
                    let los = crate::los::combat_los(board, m, &mechs[t]);
                    m.spotter_move_mod() + los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover)
                        - crate::probe::spotter_relief(board, a, m, &mechs[t]) - crate::bldsight6::hidden_mod(board, &mechs[t])
                }));
                let Some(cost) = cost else { continue };
                if self.spots[s].is_some_and(|x| x != t) {
                    continue;
                }
                let attacks = self.base.iter().zip(now).any(|(x, c)| x.attacker_idx == s && (weapon_bits(c.first | c.second) != 0 || x.x6().outside_attack));
                self.spots[s] = Some(t);
                mods[k][usize::from(second)] = Some(cost
                    + i32::from(attacks && m.tagged.is_none() && !crate::equipment_rules::console_active(m))); // Core p.203
            }
        }
        let mut v = 0.0;
        let mut heats: Vec<Option<crate::heat_worth::Heats>> = Vec::new();
        for (k, d) in self.base.iter().enumerate() {
            let key: WorthKey = (now[k].first, now[k].second, mods[k], self.spots[d.attacker_idx].is_some());
            let known = self.worth[k].iter().position(|w| w.0 == key).unwrap_or_else(|| {
                let mut plan = SpotPlan { spots: vec![None; mechs.len()], pairs: Vec::new(), bindings: Vec::new() };
                plan.spots[d.attacker_idx] = self.spots[d.attacker_idx].map(Target::Unit);
                for (t, m) in [Some(d.target_idx), d.secondary_target_idx].into_iter().zip(mods[k]) {
                    if let (Some(t), Some(m)) = (t, m) {
                        plan.pairs.push((d.attacker_idx, t, m));
                    }
                }
                let volley = WeaponDeclaration { weapon_mask: now[k].first, secondary_weapon_mask: now[k].second, ..*d };
                self.worth[k].push((key, volley_values(board, mechs, &volley, &plan)));
                self.worth[k].len() - 1
            });
            for &Shot(damage, t, w, hit) in &self.worth[k][known].1 {
                if !crate::heat_worth::values_heat(w) {
                    v += damage;
                    continue;
                }
                heats.resize_with(mechs.len(), || None);
                let fresh = self.fresh[t].get_or_insert_with(|| crate::heat_worth::Heats::ready(board, &mechs[t]));
                v += damage + heats[t].get_or_insert_with(|| fresh.clone()).add(w, hit);
            }
        }
        v
    }
}

// Each radix includes holding fire, so later factors can never reduce the count.
fn combinations(radix: &[usize]) -> usize {
    radix.iter().fold(1usize, |n, &r| n.saturating_mul(r).min(4096))
}

/// One side's choice of spotters (Core p.62): for every unnamed indirect volley a spotter or a hold, and for every
/// spotter whether it fires itself, for the most expected damage. Ties keep fewer changes and the lowest unit index.
pub fn assign(board: &Board, mechs: &[Mech], decls: &mut [WeaponDeclaration]) {
    // the open choices: (declaration, indirect volley target, its LRM mask, candidate spotters)
    let mut open: Vec<(usize, usize, u32, Vec<usize>)> = Vec::new();
    for (k, d) in decls.iter().enumerate() {
        if named(d).is_some() || d.x6().outside_target != 0 {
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
    let combos = combinations(&radix);
    let base: Vec<WeaponDeclaration> = decls.to_vec();
    let start: Vec<Choice> = base.iter().map(|d| Choice { first: d.weapon_mask, second: d.secondary_weapon_mask, named: named(d) }).collect();
    let mut values = Values::new(board, mechs, &base);
    let mut best: Option<(f32, usize, Vec<Choice>)> = None;
    let (mut ds, mut dh) = (start.clone(), start.clone());
    let (mut spotters, mut holders): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    'codes: for code in 0..combos {
        let mut c = code;
        ds.copy_from_slice(&start);
        let mut changes = 0usize;
        spotters.clear();
        for (o, r) in open.iter().zip(&radix) {
            let pick = c % r;
            c /= r;
            let d = &mut ds[o.0];
            if pick == o.3.len() {
                let need = crate::mek_mortars::required(&mechs[base[o.0].attacker_idx], o.2);
                d.first &= !need;
                d.second &= !need;
                changes += 1;
            } else {
                let s = o.3[pick];
                if d.named.is_some_and(|x| x != s) {
                    continue 'codes;
                }
                d.named = Some(s);
                spotters.push(s);
            }
        }
        spotters.sort_unstable();
        spotters.dedup();
        // Core p.70: the attack takes +1 if the spotter attacks
        holders.clear();
        holders.extend(spotters.iter().copied().filter(|&s| base.iter().zip(&ds).any(|(d, c)| d.attacker_idx == s
            && weapon_bits(c.first | c.second) != 0)));
        for hold in 0..(1usize << holders.len().min(4)) {
            dh.copy_from_slice(&ds);
            let mut ch = changes;
            for (b, &s) in holders.iter().enumerate().take(4) {
                if hold & (1 << b) != 0 {
                    for (_, c) in base.iter().zip(dh.iter_mut()).filter(|(d, _)| d.attacker_idx == s) {
                        (c.first, c.second) = (0, 0);
                    }
                    ch += 1;
                }
            }
            let v = values.of(&dh);
            let better = match &best {
                None => true,
                Some((bv, bc, _)) => v > *bv + 1e-6 || ((v - *bv).abs() <= 1e-6 && ch < *bc),
            };
            if better {
                best = Some((v, ch, dh.clone()));
            }
        }
    }
    if let Some((_, _, chosen)) = best {
        for (d, c) in decls.iter_mut().zip(chosen) {
            d.weapon_mask = c.first;
            d.secondary_weapon_mask = c.second;
            set_named(d, c.named);
        }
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
    let finders = crate::alternating_turns::club_finders();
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
            if finders.contains(&s) || requested.is_some_and(|k| k != s) || prior.is_some_and(|t| t != Target::Unit(target))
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
        let need = crate::mek_mortars::required(&mechs[actor], indirect);
        let mut unspotted = withdraw_weapons(proposal, need);
        set_named(&mut unspotted, None);
        consider(unspotted, volleys.len());
    }
    // The actor may already have been named: value its own hold too, with the +1 saved by earlier LRMs.
    if bound[actor].is_some() && requested.is_none() {
        consider(WeaponDeclaration::hold(actor), 1);
    }
    decls[fixed] = best.expect("every volley can be held or assigned").2;
}

pub(crate) fn withdraw_weapons(mut d: WeaponDeclaration, remove: u32) -> WeaponDeclaration {
    if remove != 0 && !d.x6_empty() {
        let mut x = d.x6_mut();
        for w in 0..MAX_WEAPONS { if remove >> w & 1 != 0 { x.clear(w); } }
    }
    d.weapon_mask &= !remove;
    d.secondary_weapon_mask &= !remove;
    if d.weapon_mask | d.secondary_weapon_mask == 0 {
        let kept = d.x6().without_shots();
        d = WeaponDeclaration::hold(d.attacker_idx);
        *d.x6_mut() = kept;
        return d;
    }
    if remove != 0 && d.has_more() {
        d.compact_groups();
    } else if remove != 0 && d.weapon_mask == 0 {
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
    d.other_load = d.other_load.only(!remove);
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

    /// `assign` as it was, every choice valued anew: for every unnamed indirect volley a spotter or a hold, and for every
    /// spotter whether it fires itself, for the most expected damage. Ties keep fewer changes and the lowest unit index.
    fn assign_plain(board: &Board, mechs: &[Mech], decls: &mut [WeaponDeclaration]) {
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
        let combos = combinations(&radix);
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

    #[test]
    fn sixteen_indirect_shooters_with_fifteen_spotters() {
        let (board, proto) = setup();
        let mut ms = Vec::new();
        for i in 0..31 {
            let mut m = proto[usize::from(i >= 16)];
            m.id = i;
            m.pos = Coord::new(i16::from(i % 16), if i < 16 { 12 } else { 4 });
            ms.push(m);
        }
        let mut target = proto[4];
        target.id = 31;
        ms.push(target);
        let mut ds: Vec<_> = (0..16).map(|i| WeaponDeclaration {
            target_idx: 31, weapon_mask: 1, ..WeaponDeclaration::hold(i)
        }).collect();
        for d in &ds {
            assert_eq!(indirect_volleys(&board, &ms, d), [(31, 1)]);
            assert_eq!((0..32).filter(|&s| eligible(&board, &ms, d.attacker_idx, s, 31)).count(), 15);
        }
        // Including the hold, the uncapped product is 16^16 = 2^64.
        assert_eq!(combinations(&[16; 16]), 4096);
        assign(&board, &ms, &mut ds);
        assert!(ds.iter().all(|d| named(d) == Some(16) && d.weapon_mask == 1));
    }

    /// Many launchers behind a ridge, some with two targets, and several units that see over it.
    #[test]
    fn values_kept_choose_as_values_worked_out_anew() {
        let (board, proto) = setup();
        let mut rng = crate::rng::Rng::new(20261225);
        let mut below = |n: u64| (rng.next_u64() % n) as usize;
        let (mut many, mut changed, mut plasma) = (0, 0, 0);
        for round in 0..300 {
            let n = 4 + below(5);
            let mut ms: Vec<Mech> = Vec::new();
            for i in 0..n + 4 {
                let team = u8::from(i >= n);
                let mut m = proto[if team == 0 && below(4) != 0 { 0 } else { below(proto.len() as u64) }].clone();
                (m.id, m.team, m.alive) = (i as u8, team, below(12) != 0);
                // a few of the side stand beside or beyond the ridge
                let far = team == 1 || below(3) == 0;
                m.pos = Coord::new(below(16) as i16, if far { below(6) } else { 9 + below(6) } as i16);
                m.facing = if team == 0 { 0 } else { 3 };
                m.gunnery = 2 + below(4) as u8;
                m.tagged = (below(15) == 0).then(|| n + below(4));
                if team == 0 && below(3) == 0 {   // the heat of several plasma hits on one target is worth less each time
                    m.add_weapon(WeaponType::PlasmaRifle, LOC_RT, false).unwrap();
                    m.add_ammo(WeaponType::PlasmaRifle, LOC_RT, 1);
                }
                if team == 1 { m.heat = below(14) as i16; }
                ms.push(m);
            }
            let mut decls: Vec<WeaponDeclaration> = (0..n).map(|i| {
                let all = (1u32 << ms[i].num_weapons) - 1;
                let mut d = WeaponDeclaration { target_idx: n + below(4), weapon_mask: all, ..WeaponDeclaration::hold(i) };
                if below(3) == 0 && all & (all - 1) != 0 {
                    let other = n + below(4);
                    if other != d.target_idx {
                        (d.weapon_mask, d.secondary_weapon_mask, d.secondary_target_idx) = (1, all & !1, Some(other));
                    }
                }
                if below(6) == 0 { set_named(&mut d, Some(below(n as u64))); }
                d
            }).collect();
            let before = decls.clone();
            let mut plain = decls.clone();
            assign(&board, &ms, &mut decls);
            assign_plain(&board, &ms, &mut plain);
            assert_eq!(decls, plain, "round {round}");
            let spots = decls.iter().map(|d| Choice { first: d.weapon_mask, second: d.secondary_weapon_mask, named: named(d) }).collect::<Vec<_>>();
            let kept = Values::new(&board, &ms, &decls).of(&spots);
            assert_eq!(kept.to_bits(), value(&board, &ms, &decls).to_bits(), "round {round}: worth");
            plasma += u32::from((n..n + 4).any(|t| decls.iter().filter(|d| d.target_idx == t && d.weapon_mask != 0
                && (0..ms[d.attacker_idx].num_weapons as usize).any(|w| ms[d.attacker_idx].weapons[w].wtype.is_plasma())).count() > 1));
            changed += u32::from(decls != before);
            many += u32::from(before.iter().map(|d| indirect_volleys(&board, &ms, d).len()).sum::<usize>() > 2);
        }
        assert!(many > 50 && changed > 100 && plasma > 50, "{many} {changed} {plasma}");
    }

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
        let (mut b, mut ms) = setup();
        let mut ds = [shot(0, 4)];
        let mut old = ds;
        assign(&b, &ms, &mut old);
        assign_fixed(&b, &ms, &mut ds, 0);
        assert_eq!(crate::alternating_turns::key(&ds[0]), crate::alternating_turns::key(&old[0]));
        assert_eq!(named(&ds[0]), Some(1));
        let before = ms[0].ammo[0].shots;
        crate::combat::resolve_weapon_phase(&mut b, &mut ms, &ds, &mut crate::rng::Rng::new(5));
        assert_eq!(ms[0].ammo[0].shots, before - 2);
        assert_eq!(ms[0].weapon_heat_this_turn, 8);
    }

    #[test]
    fn no_eligible_spotter_means_no_public_bins_or_incoming_shots() {
        let (mut b, mut ms) = setup();
        ms[1].shutdown = true;
        let mut ds = [shot(0, 4)];
        assert_eq!(crate::alternating_turns::incoming_declared(&b, &ms, &ds, 4).shots, 2);
        assign_fixed(&b, &ms, &mut ds, 0);
        held(&ds[0]);
        assert_eq!(crate::alternating_turns::incoming_declared(&b, &ms, &ds, 4).shots, 0);
        let before = ms[0].ammo[0].shots;
        crate::combat::resolve_weapon_phase(&mut b, &mut ms, &ds, &mut crate::rng::Rng::new(5));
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
            assert_eq!(plan(&b, &ms, &ds).spots[1], Some(Target::Unit(4)));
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
    fn a_filtered_attack_still_costs_one_when_spotting() {
        let (b, ms) = setup();
        let mut ds = [WeaponDeclaration::hold(1), shot(0, 4)];
        set_named(&mut ds[1], Some(1));
        let quiet = plan(&b, &ms, &ds).indirect_mod(0, 4).unwrap();
        ds[0].x6_mut().outside_attack = true;
        assert_eq!(plan(&b, &ms, &ds).indirect_mod(0, 4), Some(quiet + 1));
        ds[0] = shot(1, 4);
        assert_eq!(plan(&b, &ms, &ds).indirect_mod(0, 4), Some(quiet + 1));
        // A binding for one unit does not follow a later change of target.
        let bound = [(1, Target::Unit(3))];
        assert_eq!(plan_with_hex(&b, &ms, &ds, &[], &bound).indirect_mod(0, 4), None);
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

/// Committed unit, standalone and hex bindings all preclude a club (pp.62,79).
pub fn bound(board:&Board, mechs:&[Mech], actor:usize, made:&[WeaponDeclaration]) -> bool {
    if crate::alternating_turns::arrow_spots().iter().any(|&(s, _)| s == actor) { return true; }
    let hex=crate::alternating_turns::hex_attacks();
    let orders=crate::alternating_turns::spot_orders();
    if mechs[actor].tagged.is_none() && orders.is_empty() && !hex.iter().any(|h| h.x6().spotter != 0)
        && !made.iter().any(|d| named(d)==Some(actor)) { return false; }
    plan_with_hex(board,mechs,made,&hex,&orders).spots[actor].is_some()
        || made.iter().any(|d| named(d)==Some(actor))
        || hex.iter().any(|h|h.binding().is_some_and(|b|b.spotter==actor))
}
