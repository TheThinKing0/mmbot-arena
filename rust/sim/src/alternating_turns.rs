//! Alternating declarations in the Weapon Attack and Physical Attack Phases: units declare one by one in initiative
//! order (Core p.41), each declaration is public at once, and attacks resolve in declaration order.
use crate::combat::{team_order, weapon_to_hit, PhysicalDeclaration, PhysicalKind, WeaponDeclaration};
use crate::hex::Board;
use crate::mech::Mech;
use std::cell::RefCell;

thread_local! {
    static FIRE: RefCell<Vec<WeaponDeclaration>> = const { RefCell::new(Vec::new()) };
    static PHYSICAL: RefCell<Vec<PhysicalDeclaration>> = const { RefCell::new(Vec::new()) };
}

/// Declarations alternate in this game.
pub fn on() -> bool {
    crate::game_rules::on(crate::game_rules::ALTERNATING_FIRE) && crate::game_rules::options().declarations == crate::game_rules::Declarations::Alternating
}

/// The Weapon Attack Phase's public declarations so far, in order.
pub fn declared() -> Vec<WeaponDeclaration> {
    FIRE.with(|c| c.borrow().clone())
}

/// The Physical Attack Phase's public declarations so far, in order.
pub fn physical_declared() -> Vec<PhysicalDeclaration> {
    PHYSICAL.with(|c| c.borrow().clone())
}

/// A host records a declaration as it is made.
pub fn declare(d: WeaponDeclaration) {
    FIRE.with(|c| c.borrow_mut().push(d));
}

pub fn declare_physical(d: PhysicalDeclaration) {
    PHYSICAL.with(|c| c.borrow_mut().push(d));
}

/// Empty both lists: at the start of each attack phase and when it has resolved.
pub fn clear() {
    HEX.with(|c| c.borrow_mut().clear());
    CLUBS.with(|c| c.borrow_mut().clear());
    SPOTS.with(|c| c.borrow_mut().clear());
    FIRE.with(|c| c.borrow_mut().clear());
    PHYSICAL.with(|c| c.borrow_mut().clear());
}

/// MegaMek's `Entity.isEligibleForFiring` with its default options: every unit on the map takes a turn except one
/// making a charge or DFA.
pub fn fire_turn_eligible(m: &Mech) -> bool {
    m.alive && m.charge.is_none()
}

/// Units that take a Weapon Attack Phase turn. Under Core a biped that is shut down or whose MechWarrior is
/// unconscious takes none.
pub fn fire_turn_taker(m: &Mech) -> bool {
    fire_turn_eligible(m) && !(crate::game_rules::on(crate::game_rules::ATTACK_TURN_ELIGIBILITY) && (m.shutdown || m.pilot_unconscious))
}

/// Teams in the order they take Weapon Attack Phase turns: loser first, ceil(remaining / minimum) per sweep.
pub fn fire_turns(mechs: &[Mech], loser: u8, winner: u8) -> Vec<u8> {
    team_order(mechs, loser, winner, fire_turn_taker).into_iter().map(|i| mechs[i].team).collect()
}

/// Only a unit with a possible physical attack takes a turn: standing, conscious, powered, not charging, next to an
/// enemy it can attack. A target number above 12 still counts, as in MegaMek's `Compute.canPhysicalTarget`.
pub fn physical_turn_eligible(board: &Board, mechs: &[Mech], i: usize) -> bool {
    let a = &mechs[i];
    if !a.alive || a.shutdown || a.pilot_unconscious || a.prone || a.charge.is_some() {
        return false;
    }
    if crate::game_rules::on(crate::game_rules::ATTACK_TURN_ELIGIBILITY) && !crate::game_rules::physical_no_cap() {
        return crate::game_rules::physical_uncapped(|| physical_turn_eligible(board, mechs, i));
    }
    mechs.iter().any(|b| {
        if !b.alive || a.team == b.team || a.pos.distance(b.pos) != 1 {
            return false;
        }
        if crate::combat::kick_to_hit(board, a, b).is_some() || crate::displace::push_to_hit(board, a, b).is_some() {
            return true;
        }
        [0, -1, 1].iter().copied().any(|twist| {
            (!a.twisted_in_weapon_phase || twist == a.torso_twist)
                && (0..2).any(|arm| {
                    crate::combat::punch_to_hit_with_twist(board, a, b, arm, twist).is_some()
                        || crate::combat::melee_to_hit(board, a, b, arm, twist).is_some()
                })
        })
    })
}

/// Teams in the order they take Physical Attack Phase turns.
pub fn physical_turns(board: &Board, mechs: &[Mech], loser: u8, winner: u8) -> Vec<u8> {
    let ok: Vec<bool> = (0..mechs.len()).map(|i| physical_turn_eligible(board, mechs, i)).collect();
    team_order(mechs, loser, winner, |m| mechs.iter().position(|x| std::ptr::eq(x, m)).is_some_and(|i| ok[i]))
        .into_iter()
        .map(|i| mechs[i].team)
        .collect()
}

/// Units of `team` that may still take this Weapon Attack Phase turn.
pub fn fire_pool(mechs: &[Mech], team: u8, declared: &[WeaponDeclaration]) -> Vec<usize> {
    (0..mechs.len())
        .filter(|&i| mechs[i].team == team && fire_turn_taker(&mechs[i]) && !declared.iter().any(|d| d.attacker_idx == i))
        .collect()
}

/// Units of `team` that may still take this Physical Attack Phase turn.
pub fn physical_pool(board: &Board, mechs: &[Mech], team: u8, declared: &[PhysicalDeclaration]) -> Vec<usize> {
    (0..mechs.len())
        .filter(|&i| mechs[i].team == team && !declared.iter().any(|d| d.attacker_idx == i)
            && physical_turn_eligible(board, mechs, i))
        .collect()
}

fn p2d6(tn: i32) -> f32 {
    const AT_LEAST: [f32; 13] = [36.0, 36.0, 36.0, 35.0, 33.0, 30.0, 26.0, 21.0, 15.0, 10.0, 6.0, 3.0, 1.0];
    if tn <= 2 { 1.0 } else if tn > 12 { 0.0 } else { AT_LEAST[tn as usize] / 36.0 }
}

/// What the declared fire means for one unit, in expected values.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Incoming {
    /// Declared weapons aimed at the unit.
    pub shots: u32,
    /// Expected damage.
    pub damage: f32,
    /// Expected heat from declared flamers (2 per hit, Core p.183).
    pub heat: f32,
    /// Chance the unit is destroyed, attack directions combined as independent.
    pub p_destroyed: f32,
}

/// The declared fire in `declared` aimed at `mechs[unit]`. No side effects.
pub fn incoming_declared(board: &Board, mechs: &[Mech], declared: &[WeaponDeclaration], unit: usize) -> Incoming {
    let mut out = Incoming::default();
    let t = &mechs[unit];
    if !t.alive {
        return out;
    }
    let mut by_arc: Vec<(crate::los::Arc, f32)> = vec![];
    for d in declared {
        let loaded = crate::lbx::switched(mechs, d.attacker_idx, d.other_load);
        let mechs = &loaded[..];
        let a = &mechs[d.attacker_idx];
        for (target, mask, sec) in [(Some(d.target_idx), d.weapon_mask, false), (d.secondary_target_idx, d.secondary_weapon_mask, true)] {
            if target != Some(unit) || mask == 0 {
                continue;
            }
            let mut dmg = 0.0;
            for w in 0..usize::from(a.num_weapons) {
                if mask & (1 << w) == 0 {
                    continue;
                }
                out.shots += 1;
                let Some((tn, _)) = weapon_to_hit(board, a, t, w, d.torso_twist, sec) else { continue };
                let p = p2d6(tn);
                let wt = a.weapons[w].wtype;
                dmg += p * wt.expected_damage_on_hit_with_mod(crate::combat::damage_distance(board, a, w, t), crate::guidance::cluster_mod(board, mechs, a, w, t, false));
                if wt.spec().is_flamer {
                    out.heat += p * 2.0;
                }
            }
            out.damage += dmg;
            let arc = crate::los::combat_arc(board, a, t);
            match by_arc.iter_mut().find(|x| x.0 == arc) {
                Some(x) => x.1 += dmg,
                None => by_arc.push((arc, dmg)),
            }
        }
    }
    let survive: f32 = by_arc
        .iter()
        .map(|&(arc, e)| {
            let b = crate::queen_bot::expected_kill_bonus(t, arc, e);
            1.0 - if b >= 7.5 { 1.0 } else { (b / 4.0).sqrt().min(1.0) }
        })
        .product();
    out.p_destroyed = 1.0 - survive;
    out
}

/// Above this chance a unit counts as likely destroyed by declared fire.
pub const LIKELY: f32 = 0.5;

/// The declarations so far as `team`'s planners read them, in a copy of `mechs`: a unit that has declared cannot fire
/// (shown unconscious); one still to declare carries incoming flamer heat and, if likely destroyed, ignores its own
/// heat; an enemy likely destroyed is no target.
/// Returns the view and its signature. A plan made on an equal signature stays valid.
pub fn view(board: &Board, mechs: &[Mech], declared: &[WeaponDeclaration], team: u8) -> (Vec<Mech>, Vec<(usize, u8, bool)>) {
    let mut v = mechs.to_vec();
    let mut sig = vec![];
    if declared.is_empty() {
        return (v, sig);
    }
    for (i, m) in mechs.iter().enumerate() {
        if !m.alive {
            continue;
        }
        if m.team == team {
            if declared.iter().any(|d| d.attacker_idx == i) {
                v[i].pilot_unconscious = true;
                continue;
            }
            let inc = incoming_declared(board, mechs, declared, i);
            let heat = inc.heat.round().clamp(0.0, 30.0) as u8;
            let last = inc.p_destroyed >= LIKELY;
            v[i].movement_heat = v[i].movement_heat.saturating_add(heat);
            if last {
                v[i].active_heat_sinks = v[i].active_heat_sinks.saturating_add(40);
            }
            if heat > 0 || last {
                sig.push((i, heat, last));
            }
        } else if incoming_declared(board, mechs, declared, i).p_destroyed >= LIKELY {
            v[i].alive = false;
            sig.push((i, 0, true));
        }
    }
    (v, sig)
}

/// The side's plan with every declaration already made in place of the plan's entry for that unit.
pub fn merge(plan: &[WeaponDeclaration], declared: &[WeaponDeclaration]) -> Vec<WeaponDeclaration> {
    plan.iter().map(|d| declared.iter().find(|x| x.attacker_idx == d.attacker_idx).copied().unwrap_or(*d)).collect()
}

/// Expected damage of one declaration, both targets.
pub fn declaration_value(board: &Board, mechs: &[Mech], d: &WeaponDeclaration) -> f32 {
    let mut e = 0.0;
    for t in [Some(d.target_idx), d.secondary_target_idx].into_iter().flatten() {
        if t != d.attacker_idx && t < mechs.len() {
            e += incoming_declared(board, mechs, std::slice::from_ref(d), t).damage;
        }
        if d.secondary_target_idx == Some(d.target_idx) {
            break;
        }
    }
    e
}

/// Which unit declares next: the one whose planned declaration is worth least, so the strongest fire is declared
/// last. Ties: the lower index.
pub fn pick_next(board: &Board, mechs: &[Mech], plan: &[WeaponDeclaration], pool: &[usize]) -> usize {
    let val = |i: usize| plan.iter().find(|d| d.attacker_idx == i).map_or(0.0, |d| declaration_value(board, mechs, d));
    let mut best = pool[0];
    let mut bv = val(best);
    for &i in &pool[1..] {
        let x = val(i);
        if x < bv {
            best = i;
            bv = x;
        }
    }
    best
}

/// Which unit declares its physical attack next: one with no attack first, then by index.
pub fn pick_physical(cands: &[PhysicalDeclaration]) -> usize {
    cands.iter().position(|d| d.kind == PhysicalKind::None).unwrap_or(0)
}

/// A declaration in the trace: `t<target> m<mask> s<target>:<mask> w<twist> a<aimed> r<single>`.
pub fn key(d: &WeaponDeclaration) -> String {
    let aimed = d.aim.iter().filter(|&&l| l != crate::combat::AIM_NONE).count();
    let mut k = format!("t{} m{} s{}:{} w{} a{} r{}", d.target_idx, d.weapon_mask,
        d.secondary_target_idx.map_or(-1, |x| x as i64), d.secondary_weapon_mask, d.torso_twist, aimed, d.single_mask);
    // ` b<weapon>:<bin>,...` for the weapons that name a bin; absent when none does
    let bins: Vec<String> = d.bin.iter().enumerate().filter(|(_, &b)| b != crate::combat::BIN_AUTO).map(|(w, b)| format!("{w}:{b}")).collect();
    if !bins.is_empty() {
        k.push_str(" b");
        k.push_str(&bins.join(","));
    }
    if d.other_load != 0 {
        k.push_str(&format!(" l{}", d.other_load));
    }
    k
}

/// A physical declaration in the trace.
pub fn physical_key(d: &PhysicalDeclaration) -> String {
    format!("{:?} t{} w{}", d.kind, d.target_idx, d.physical_twist)
}

thread_local! {
    static HEX: RefCell<Vec<crate::fire_smoke::HexAttack>> = const { RefCell::new(Vec::new()) };
    static CLUBS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static SPOTS: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
}

pub fn hex_attacks() -> Vec<crate::fire_smoke::HexAttack> {
    HEX.with(|c| c.borrow().clone())
}

pub fn club_finders() -> Vec<usize> {
    CLUBS.with(|c| c.borrow().clone())
}

/// Units that spot by an order of their own, each with its target.
pub fn spot_orders() -> Vec<(usize, usize)> {
    SPOTS.with(|c| c.borrow().clone())
}

pub fn extras_key(i: usize) -> String {
    let mut out = String::new();
    for a in hex_attacks().iter().filter(|a| a.attacker == i) {
        out.push_str(&format!(" h{}:{},{}", a.w_idx, a.hex.x, a.hex.y));
    }
    if club_finders().contains(&i) {
        out.push_str(" club");
    }
    out
}

/// Call once per turn after naming spotters and before assigning bins. Only the current actor may change; the rest of
/// the plan is a forecast.
pub fn commit_extras(board: &Board, mechs: &mut [Mech], d: &mut WeaponDeclaration, plan: &[WeaponDeclaration]) {
    assert!(on());
    let i = d.attacker_idx;
    let team = mechs[i].team;
    let made = declared();
    assert!(!made.iter().any(|x| x.attacker_idx == i));
    if mechs[i].shutdown || mechs[i].pilot_unconscious || !fire_turn_eligible(&mechs[i]) {
        return;
    }
    if crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) && !mechs[i].prone && (0..mechs[i].num_weapons as usize)
        .any(|w| mechs[i].weapons[w].wtype.spec().is_flamer && mechs[i].weapon_ready(w))
    {
        let mut open = vec![*d];
        for next in plan {
            let j = next.attacker_idx;
            if mechs[j].team == team && fire_turn_eligible(&mechs[j]) && !mechs[j].shutdown
                && !mechs[j].pilot_unconscious && !made.iter().chain(&open).any(|x| x.attacker_idx == j)
            {
                open.push(*next);
            }
        }
        if let Some((chosen, attacks)) = crate::fire_smoke::plan_fixed(board, mechs, &open, &hex_attacks(), &made) {
            let mine: Vec<_> = attacks.into_iter().filter(|a| a.attacker == i).collect();
            if !mine.is_empty() {
                *d = chosen[0];
                for a in &mine {
                    d.aim[a.w_idx] = crate::combat::AIM_NONE;
                    d.single_mask &= !(1u32 << a.w_idx);
                    d.bin[a.w_idx] = crate::combat::BIN_AUTO;
                }
                HEX.with(|c| c.borrow_mut().extend(mine));
                return; // A hex attack and a club search cannot share a turn.
            }
        }
    }
    if crate::equipment_rules::find_clubs_for(board, mechs, &[*d], Some(i)).is_some() {
        *d = WeaponDeclaration::hold(i); // An empty declaration still uses the unit's turn.
        CLUBS.with(|c| c.borrow_mut().push(i));
    }
}

pub(crate) struct ScopeGuard {
    fire: Vec<WeaponDeclaration>,
    physical: Vec<PhysicalDeclaration>,
    hex: Vec<crate::fire_smoke::HexAttack>,
    clubs: Vec<usize>,
    spots: Vec<(usize, usize)>,
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        FIRE.with(|v| v.replace(std::mem::take(&mut self.fire)));
        PHYSICAL.with(|v| v.replace(std::mem::take(&mut self.physical)));
        HEX.with(|v| v.replace(std::mem::take(&mut self.hex)));
        CLUBS.with(|v| v.replace(std::mem::take(&mut self.clubs)));
        SPOTS.with(|v| v.replace(std::mem::take(&mut self.spots)));
    }
}
pub(crate) fn scoped(shots:&[WeaponDeclaration], hex:&[crate::fire_smoke::HexAttack], clubs:&[usize],
                     spots:&[(usize, usize)]) -> ScopeGuard {
    ScopeGuard {
        fire: FIRE.with(|v| v.replace(shots.to_vec())),
        physical: PHYSICAL.with(|v| v.replace(vec![])),
        hex: HEX.with(|v| v.replace(hex.to_vec())),
        clubs: CLUBS.with(|v| v.replace(clubs.to_vec())),
        spots: SPOTS.with(|v| v.replace(spots.to_vec())),
    }
}
