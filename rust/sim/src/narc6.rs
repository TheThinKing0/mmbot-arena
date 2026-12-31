//! Narc and iNarc launchers, their pods, Narc-equipped missiles (Core pp.62, 70, 188, 193-194, 206).
//! `MechX6::pods` holds the pods that work, by location; `pods_new` those that struck in this phase. A pod always belongs
//! to the other side.
use crate::combat::{aimed_shot, prob_2d6, weapon_to_hit_full, weapon_to_hit_planned, AimedShot, SpotPlan, WeaponDeclaration, BIN_AUTO};
use crate::ecm6::{pair, EcmFlags};
use crate::fire6::{self, Shot};
use crate::hex::{intervening_hexes, Board, InterveningStep};
use crate::los::{combat_arc, combat_los, Arc};
use crate::mech::*;
use crate::rng::Rng;

pub const HOMING: u8 = 1;
pub const ECM: u8 = 2;
pub const HAYWIRE: u8 = 4;
pub const NEMESIS: u8 = 8;

#[inline]
pub const fn is_launcher(w: WeaponType) -> bool {
    matches!(w, WeaponType::NarcBeacon | WeaponType::ClanNarcBeacon | WeaponType::INarcBeacon)
}

/// The pod that a munition leaves on the target; `None` for an explosive pod.
fn pod_of(munition: Munition) -> Option<u8> {
    match munition {
        Munition::Standard => Some(HOMING),
        Munition::NarcEcm => Some(ECM),
        Munition::NarcHaywire => Some(HAYWIRE),
        Munition::NarcNemesis => Some(NEMESIS),
        _ => None,
    }
}

/// Damage of a pod that hits (Core p.193).
pub fn pod_damage(w: WeaponType, munition: Munition) -> u8 {
    match (munition, w) {
        (Munition::NarcExplosive, WeaponType::INarcBeacon) => 6,
        (Munition::NarcExplosive, _) => 4,
        _ => 0,
    }
}

/// Base damage of one pod in an exploding bin (Core pp.188, 193).
pub fn bin_damage(b: &AmmoBin) -> u32 {
    match pod_damage(b.wtype, b.munition) {
        0 => 2 + u32::from(b.wtype == WeaponType::INarcBeacon),
        n => n.into(),
    }
}

/// A working pod of this kind sits on the unit.
#[inline]
pub fn carries(m: &Mech, kind: u8) -> bool {
    m.x6().center_pods[0] & kind != 0 || m.x6().pods != [0; 8] && m.x6().pods.iter().any(|p| p & kind != 0)
}

/// End of a phase: pods that struck in it begin to work, those on a destroyed location are gone (Core p.193). True if a unit
/// has pods.
pub fn end_phase(mechs: &mut [Mech]) -> bool {
    let mut any = false;
    for m in mechs.iter_mut().filter(|m| m.x6().pods != [0; 8] || m.x6().pods_new != [0; 8] || m.x6().center_pods != [0; 2]) {
        any = true;
        let whole = m.internal;
        let mut x = m.x6_mut();
        x.center_pods=if x.center_leg[1]==0 {[0;2]} else {[x.center_pods[0]|x.center_pods[1],0]};
        for loc in 0..8 {
            let new = std::mem::take(&mut x.pods_new[loc]);
            x.pods[loc] = if whole[loc] == 0 { 0 } else { x.pods[loc] | new };
        }
    }
    any
}

// ---- Narc-equipped missiles ----

/// The missiles home on the target. Only ECM at the target takes that away (Core p.188). For an attack on the other side,
/// ECM hostile to the attacker is ECM hostile to the pod's side.
#[inline]
fn homes(t: &Mech, munition: Munition, ecm: EcmFlags) -> bool {
    munition == Munition::NarcEquipped && carries(t, HOMING) && !ecm.target()
}

/// Weapon `w` of `a`, fired without a named bin, gets the pod's cluster bonus at `t`, hostile ECM apart: what the salvo searches ask.
#[inline]
pub fn guides(a: &Mech, w: usize, t: &Mech, indirect: bool) -> bool {
    !indirect && carries(t, HOMING) && fire6::munition(a, w, BIN_AUTO) == Munition::NarcEquipped
}

/// Homing -1 in direct fire; +1 on every ranged attack of a unit with a haywire pod.
#[inline]
pub fn to_hit_mod(a: &Mech, t: &Mech, shot: Option<&Shot>, indirect: bool, ecm: EcmFlags) -> i32 {
    i32::from(carries(a, HAYWIRE)) - i32::from(a.team != t.team && !indirect && shot.is_some_and(|s| homes(t, s.munition, ecm)))
}

#[inline]
pub fn cluster_mod(t: &Mech, munition: Munition, indirect: bool, ecm: EcmFlags) -> i32 {
    if !indirect && homes(t, munition, ecm) { 2 } else { 0 }
}

/// Core pp.62, 70: this indirect shot needs no spotter and none of his modifiers count.
#[inline]
pub fn needs_no_spotter(t: &Mech, shot: Option<&Shot>, ecm: EcmFlags) -> bool {
    shot.is_some_and(|s| (s.spec.is_lrm || s.spec.indirect) && homes(t, s.munition, ecm))
}

/// Weapon `w` can fire at `t` without a spotter from `bin`, or from the bin it takes unnamed.
pub fn weapon_needs_no_spotter(a: &Mech, t: &Mech, w: usize, bin: u8, ecm: EcmFlags) -> bool {
    carries(t, HOMING) && needs_no_spotter(t, fire6::altered(a, w, bin).as_ref(), ecm)
}

/// For the salvo searches, which give up on an unseen target without a spotter.
pub fn reaches_unseen(a: &Mech, t: &Mech, ecm: EcmFlags) -> bool {
    carries(t, HOMING) && (0..a.num_weapons as usize).any(|w| a.weapon_ready(w) && weapon_needs_no_spotter(a, t, w, BIN_AUTO, ecm))
}

// ---- a pod strikes ----

/// The automatic AMS choice's value of an incoming pod: its damage, so a lasting pod comes after every flight that does any.
#[inline]
pub fn threat(w: WeaponType, s: &Shot) -> Option<f32> {
    is_launcher(w).then(|| f32::from(pod_damage(w, s.munition)))
}

/// Attaches a lasting pod; false for an explosive one, which is an ordinary hit. `aim`: the location aimed at.
pub fn attach(board: &Board, t: &mut Mech, munition: Munition, arc: Arc, aim: Option<usize>, partial_cover: bool, rng: &mut Rng) -> bool {
    let Some(pod) = pod_of(munition) else { return false };
    let (mut loc, ..) = match aim {
        Some(at) => crate::wet6::aimed_location(board, t, arc, at, partial_cover, false, rng),
        None => crate::combat::roll_on_with_cover(board, t, arc, partial_cover, rng),
    };
    if partial_cover && t.is_leg(loc) {
        return true;
    }
    if loc==crate::big_meks::CL {
        if t.structure_at(loc)>0 {t.x6_mut().center_pods[1]|=pod;return true;}
        loc=LOC_CT;
    }
    while t.internal[loc] == 0 {
        match inward_location(loc) {
            Some(next) => loc = next,
            None => return true,
        }
    }
    t.x6_mut().pods_new[loc] |= pod;
    true
}

// ---- Nemesis pods, Core p.194 ----

/// Artemis IV, Narc-equipped and semi-guided missiles; not Artemis IV ones whose system is switched off (p.180).
fn attracted(m: &Mech, w: usize, munition: Munition) -> bool {
    match munition {
        Munition::ArtemisIv | Munition::InfernoIv | Munition::SmokeIv | Munition::ThunderIv => m.mount(w).flags & MOUNT_FCS_OFF == 0,
        _ => matches!(munition, Munition::NarcEquipped | Munition::SemiGuided),
    }
}

/// What weapon `w` fires from `bin`, Artemis missiles included: p.194 asks for the missiles, not for the launcher's system.
fn fires(m: &Mech, w: usize, bin: u8) -> Munition {
    match fire6::altered(m, w, bin) {
        Some(s) => s.munition,
        None if m.weapons[w].wtype.spec().uses_ammo => fire6::drawn(m, w, bin),
        None if m.weapons[w].guided() => if m.weapons[w].artemis_v { Munition::ArtemisV } else { Munition::ArtemisIv },
        None => Munition::Standard,
    }
}

/// Closest friends with enemy Nemesis pods on the line of sight. On a line between hexes only the
/// side the defender chose counts. Without a line of sight to the target there is no such line.
fn on_line(board: &Board, mechs: &[Mech], i: usize, t: usize, w: usize, munition: Munition) -> Vec<usize> {
    let (a, target) = (&mechs[i], &mechs[t]);
    let podded = |f: usize| f != i && f != t && mechs[f].alive && mechs[f].walk_on == 0 && mechs[f].team == a.team && carries(&mechs[f], NEMESIS);
    if !attracted(a, w, munition) || !(0..mechs.len()).any(podded) || a.pos == target.pos || !combat_los(board, a, target).has_los {
        return vec![];
    }
    let mut steps = [InterveningStep { primary: a.pos, alt: None }; 64];
    let steps = intervening_hexes(a.pos, target.pos, &mut steps);
    let side = crate::los::chosen_side(board, a, target);
    let left = steps.iter().rev().find(|s| s.alt.is_some()).is_some_and(|s| side == Some(s.primary));
    let mut out: Vec<usize> = steps.iter()
        .map(|s| if left { s.primary } else { s.alt.unwrap_or(s.primary) })
        .flat_map(|hex| (0..mechs.len()).filter(move |&f| podded(f) && mechs[f].pos == hex))
        .filter(|&f| combat_los(board, a, &mechs[f]).has_los)
        .collect();
    if let Some(nearest) = out.iter().map(|&f| a.pos.distance(mechs[f].pos)).min() {
        out.retain(|&f| a.pos.distance(mechs[f].pos) == nearest);
    }
    out
}

/// The friend that an attack strikes in place of its target.
pub struct Drawn {
    pub target: usize,
    pub partial_cover: bool,
    pub ecm: EcmFlags,
    pub distance: i32,
    pub arc: Arc,
}

pub enum Redirect {
    No,
    Missed,
    Struck(Drawn),
}

/// Core p.194, Xotl 91891. The nearest visible friend takes the only attack.
/// An impossible shot against that friend cannot revert to the original enemy.
#[allow(clippy::too_many_arguments)]
pub fn redirect(board: &Board, mechs: &[Mech], i: usize, t: usize, w: usize, twist: i8, secondary: bool, plan: &SpotPlan,
                shot: Option<&Shot>, rng: &mut Rng) -> Redirect {
    let a = &mechs[i];
    let munition = shot.map_or_else(|| fires(a, w, BIN_AUTO), |s| s.munition);
    let friends = on_line(board, mechs, i, t, w, munition);
    let f = match friends.as_slice() {
        [] => return Redirect::No,
        [only] => *only,
        tied => tied[rng.gen_range(tied.len())],
    };
    let planned = || weapon_to_hit_planned(board, mechs, i, f, w, twist, secondary, plan);
    let Some((tn, partial_cover, _)) = planned().or_else(|| crate::attack_rules::uncapped(planned)) else {
        return Redirect::Missed;
    };
    if i32::from(rng.roll_2d6()) < tn {
        return Redirect::Missed;
    }
    let friend = &mechs[f];
    Redirect::Struck(Drawn { target: f, partial_cover, ecm: pair(board, mechs, a, friend),
        distance: a.pos.distance(friend.pos), arc: combat_arc(board, a, friend) })
}

// ---- calculator: no dice, all constants untuned ----

/// Turns for which a lasting pod is expected to matter.
const TURNS: f32 = 3.0;
/// Chance that a spotter would have been there for a shot that homing makes possible.
const SPOTTED_ANYWAY: f32 = 0.5;
/// Chance that a friend with a Nemesis pod stands on the line of a guided volley.
const ON_LINE: f32 = 0.1;
/// Chance that an AMS is used on a pod and stops it.
const AMS_STOPS: f32 = 0.5;
/// Least gain worth a pod.
const LEAST: f32 = 0.1;

fn active(m: &Mech) -> bool {
    m.alive && !m.shutdown && !m.pilot_unconscious
}

/// Expected damage of weapon `w` of `e` at `t` from where they stand, with `shift` on the target number.
fn expected(board: &Board, e: &Mech, t: &Mech, w: usize, shift: i32, indirect: bool, ecm: EcmFlags) -> f32 {
    let d = e.pos.distance(t.pos);
    let Some(range) = crate::c3net6::range(e.weapons[w].wtype, d, false, indirect, ecm) else { return 0.0 };
    let hit = fire6::on_hit(board, e, t, w, 0, indirect, ecm).unwrap_or_else(|| crate::table6::hit_at(e, w, t, d, false, 0, indirect, ecm));
    prob_2d6(i32::from(e.gunnery) + e.attacker_move_mod() + t.earned_tmm() + range + shift) * hit
}

fn ready(m: &Mech) -> impl Iterator<Item = usize> + '_ {
    (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w))
}

fn nearest_foe<'a>(mechs: &'a [Mech], m: &Mech) -> Option<&'a Mech> {
    mechs.iter().filter(|f| f.alive && f.team != m.team).min_by_key(|f| (m.pos.distance(f.pos), f.id))
}

/// Gain per turn of a pod on `t` for the side of `i`; 0 if it has one of the kind, or one is on its way.
fn gain(board: &Board, mechs: &[Mech], i: usize, t: usize, kind: u8) -> f32 {
    let target = &mechs[t];
    if (0..8).any(|l| (target.x6().pods[l] | target.x6().pods_new[l]) & kind != 0 && target.internal[l] > 0) {
        return 0.0;
    }
    let side = mechs[i].team;
    match kind {
        HOMING => {
            let mut podded = *target;
            podded.x6_mut().pods[LOC_CT] |= HOMING;
            mechs.iter().filter(|f| f.team == side && active(f)).map(|f| {
                let ecm = pair(board, mechs, f, target);
                if ecm.target() {
                    return 0.0;
                }
                let seen = combat_los(board, f, target).has_los;
                ready(f).filter(|&w| fire6::munitions(f, w).contains(&Munition::NarcEquipped)).map(|w| {
                    let f = fire6::with_munition(f, w, Munition::NarcEquipped);
                    if seen {
                        (expected(board, &f, &podded, w, -1, false, ecm) - expected(board, &f, target, w, 0, false, ecm)).max(0.0)
                    } else if fire6::may_fire_indirectly(&f, w) {
                        (1.0 - SPOTTED_ANYWAY) * expected(board, &f, target, w, 1, true, ecm)
                    } else {
                        0.0
                    }
                }).sum::<f32>()
            }).sum()
        }
        ECM => {
            let Some(foe) = nearest_foe(mechs, target) else { return 0.0 };
            if pair(board, mechs, target, target).attacker() {
                return 0.0;
            }
            ready(target).map(|w| {
                expected(board, target, foe, w, 0, false, EcmFlags::NONE) - expected(board, target, foe, w, 0, false, true.into())
            }).sum()
        }
        HAYWIRE => {
            let Some(foe) = nearest_foe(mechs, target) else { return 0.0 };
            ready(target).map(|w| {
                expected(board, target, foe, w, 0, false, EcmFlags::NONE) - expected(board, target, foe, w, 1, false, EcmFlags::NONE)
            }).sum()
        }
        _ => mechs.iter().enumerate().filter(|&(k, f)| k != t && f.team == target.team && active(f)).map(|(_, f)| {
            let Some(foe) = nearest_foe(mechs, f) else { return 0.0 };
            // What the volley does not do to its target it does to the friend.
            2.0 * ON_LINE * ready(f).filter(|&w| fire6::munitions(f, w).into_iter().any(|l| attracted(f, w, l)))
                .map(|w| expected(board, f, foe, w, 0, false, EcmFlags::NONE)).sum::<f32>()
        }).sum(),
    }
}

/// What a hit with this pod is worth to the side of `i`, in points of damage.
pub fn pod_value(board: &Board, mechs: &[Mech], i: usize, t: usize, w: usize, munition: Munition) -> f32 {
    let target = &mechs[t];
    let ams = crate::special6::ams_ready(target) && active(target);
    let worth = match pod_of(munition) {
        Some(kind) => TURNS * gain(board, mechs, i, t, kind),
        None => f32::from(pod_damage(mechs[i].weapons[w].wtype, munition)),
    };
    worth * if ams { 1.0 - AMS_STOPS } else { 1.0 }
}

/// Expected worth of the lasting pod that a declared weapon fires; 0 for every other weapon.
pub fn declared_value(board: &Board, mechs: &[Mech], d: &WeaponDeclaration, w: usize, t: usize, secondary: bool) -> f32 {
    let a = &mechs[d.attacker_idx];
    if !is_launcher(a.weapons[w].wtype) {
        return 0.0;
    }
    let munition = fires(a, w, d.bin[w]);
    if pod_of(munition).is_none() {
        return 0.0;
    }
    weapon_to_hit_full(board, mechs, d.attacker_idx, t, w, d.posture(), secondary)
        .map_or(0.0, |(tn, ..)| prob_2d6(tn) * pod_value(board, mechs, d.attacker_idx, t, w, munition))
}

/// The bots' part of a volley that needs the whole roster: launchers cost no heat, so each fires the pod worth most, if
/// any; and a guided volley that a friend with a Nemesis pod would draw takes another munition or is held. Every role's fire
/// passes here (`bot::free_arms_for_physical`).
pub fn plan(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration) {
    let a = &mechs[d.attacker_idx];
    if !active(a) || a.charge.is_some() || a.sensors_blind() {
        return;
    }
    spare_friends(board, mechs, d);
    if a.weapons[..a.num_weapons as usize].iter().any(|w| is_launcher(w.wtype)) {
        add_pods(board, mechs, d);
    }
}

fn add_pods(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration) {
    let i = d.attacker_idx;
    let a = &mechs[i];
    // The salvo search sees only the damage of an explosive pod: a launcher with a choice is decided here.
    let open = ready(a).filter(|&w| is_launcher(a.weapons[w].wtype) && d.bin[w] == BIN_AUTO && fire6::munitions(a, w).len() > 1)
        .fold(0u32, |m, w| m | 1 << w) & (d.weapon_mask | d.secondary_weapon_mask);
    if open != 0 {
        *d = crate::spotter_plan::withdraw_weapons(*d, open);
    }
    let mut sent = sent_already(mechs, a.team, d);
    for w in ready(a).filter(|&w| is_launcher(a.weapons[w].wtype)) {
        let fired = d.weapon_mask | d.secondary_weapon_mask;
        let other_arm = |k: usize| fired >> k & 1 == 1 && a.weapons[k].arm().is_some_and(|l| Some(l) != a.weapons[w].arm());
        if fired >> w & 1 == 1 || a.prone && a.weapons[w].arm().is_some() && (0..a.num_weapons as usize).any(other_arm) {
            continue;
        }
        let taken = [d.posture()];
        let twists: &[i8] = if fired != 0 { &taken } else if a.is_quad() || a.is_tripod() { crate::tag6::twists(a, crate::quad6::twists(a)) } else if a.prone { &[0] } else { crate::tag6::twists(a, &[0, -1, 1]) };
        let mut best = (LEAST, 0, Munition::Standard, 0i8, false);
        for &twist in twists {
            // Asked only beside other shots, whose twist is `d`'s.
            let front = |t: usize| crate::mek_turrets::front(a, d, mechs[t].pos);
            for t in (0..mechs.len()).filter(|&t| mechs[t].alive && mechs[t].team != a.team && !crate::charge_dfa::airborne(&mechs[t])) {
                let second = fired != 0 && t != d.target_idx;
                let open = d.secondary_target_idx == Some(t) || d.secondary_target_idx.is_none() && (front(d.target_idx) || !front(t));
                if second && !open {
                    continue;
                }
                for munition in fire6::munitions(a, w) {
                    if pod_of(munition).is_some_and(|k| sent.contains(&(t, k))) {
                        continue;
                    }
                    // No pod changes the target number.
                    let Some((tn, ..)) = weapon_to_hit_full(board, mechs, i, t, w, twist, second) else { continue };
                    let v = prob_2d6(tn) * pod_value(board, mechs, i, t, w, munition);
                    if v > best.0 {
                        best = (v, t, munition, twist, second);
                    }
                }
            }
        }
        let (v, t, munition, twist, second) = best;
        if v <= LEAST {
            continue;
        }
        if second {
            d.secondary_target_idx = Some(t);
            d.secondary_weapon_mask |= 1 << w;
        } else {
            d.target_idx = t;
            d.set_posture(twist);
            d.weapon_mask |= 1 << w;
        }
        if let Some(bin) = fire6::bin_of(a, w, munition).filter(|_| fire6::munitions(a, w).len() > 1) {
            d.bin[w] = bin;
        }
        // At an immobile target the aim costs nothing, and a pod on the centre torso goes with no limb.
        if let Some((tn, cover, indirect)) = weapon_to_hit_full(board, mechs, i, t, w, twist, second) {
            let aim = LOC_CT as u8;
            if mechs[t].is_immobile() && matches!(aimed_shot(board, a, &mechs[t], w, aim, 1, tn, cover, indirect), AimedShot::At(..)) {
                d.aim[w] = aim;
            }
        }
        sent.extend(pod_of(munition).map(|k| (t, k)));
    }
}

/// (target, kind) of the pods that this volley and the friends' declared ones already send.
fn sent_already(mechs: &[Mech], team: u8, d: &WeaponDeclaration) -> Vec<(usize, u8)> {
    let mut out = vec![];
    let declared = crate::alternating_turns::declared();
    for s in declared.iter().filter(|s| s.attacker_idx != d.attacker_idx && mechs[s.attacker_idx].team == team).chain([&*d]) {
        let m = &mechs[s.attacker_idx];
        for (mask, second) in [(s.weapon_mask, false), (s.secondary_weapon_mask, true)] {
            for w in (0..m.num_weapons as usize).filter(|&w| mask >> w & 1 == 1 && is_launcher(m.weapons[w].wtype)) {
                let kind = pod_of(fires(m, w, s.bin[w]));
                out.extend(if second { s.secondary_for(w) } else { Some(s.target_idx) }.zip(kind));
            }
        }
    }
    out
}

fn spare_friends(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration) {
    let i = d.attacker_idx;
    let a = &mechs[i];
    if !mechs.iter().any(|m| m.team == a.team && m.alive && carries(m, NEMESIS)) {
        return;
    }
    let mut held = 0u32;
    for w in (0..a.num_weapons as usize).filter(|&w| crate::table6::draws_ammo(a, w)) {
        let (t, second) = match (d.weapon_mask >> w & 1, d.secondary_weapon_mask >> w & 1, d.secondary_target_idx) {
            (1, ..) => (d.target_idx, false),
            (_, 1, Some(t)) => (t, true),
            _ => continue,
        };
        // Every number with the rounds of one munition.
        let net = |munition: Munition| {
            let mut units = mechs.to_vec();
            units[i] = fire6::with_munition(a, w, munition);
            // A diverted salvo can never harm the enemy, even if it misses
            // every friend. Holding it is at least as good.
            if !on_line(board, mechs, i, t, w, munition).is_empty() {
                return None;
            }
            let (tn, _, indirect) = weapon_to_hit_full(board, &units, i, t, w, d.posture(), second)?;
            Some(prob_2d6(tn) * fire6::expected(board, &units, &units[i], &units[t], w, 0, indirect))
        };
        if on_line(board, mechs, i, t, w, fires(a, w, d.bin[w])).is_empty() {
            continue;
        }
        let kinds = fire6::munitions(a, w);
        let mut best = (0.0, None);
        for &k in &kinds {
            if let Some(v) = net(k).filter(|&v| v > best.0) {
                best = (v, Some(k));
            }
        }
        match best.1 {
            None => held |= 1 << w,
            Some(k) if kinds.len() > 1 => d.bin[w] = fire6::bin_of(a, w, k).unwrap_or(BIN_AUTO),
            Some(_) => {}
        }
    }
    if held != 0 {
        *d = crate::spotter_plan::withdraw_weapons(*d, held);
    }
}
