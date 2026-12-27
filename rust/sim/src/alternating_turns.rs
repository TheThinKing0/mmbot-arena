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
                && ((0..2).any(|arm| crate::combat::punch_to_hit_with_twist(board, a, b, arm, twist).is_some())
                    || (0..3).any(|k| crate::combat::melee_to_hit(board, a, b, k, twist).is_some()))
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

/// The sides of all turns of a phase in order, as the host dealt them: with more than two sides or players, two sides do
/// not alternate as in `team_order`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dealt {
    turns: u8,
    /// Bit k: turn k belongs to side 1.
    ones: u64,
}

impl Dealt {
    pub fn new(sides: &[u8]) -> Option<Self> {
        (sides.len() <= 64 && sides.iter().all(|&s| s < 2)).then(|| Self {
            turns: sides.len() as u8,
            ones: sides.iter().enumerate().fold(0, |b, (k, &s)| b | u64::from(s) << k),
        })
    }
    pub fn sides(self) -> Vec<u8> {
        (0..self.turns).map(|k| (self.ones >> k & 1) as u8).collect()
    }
}

/// `fire_turns` of a phase whose turns the host may have dealt.
pub fn fire_turns_as(dealt: Option<Dealt>, mechs: &[Mech], loser: u8) -> Vec<u8> {
    dealt.map_or_else(|| fire_turns(mechs, loser, 1 - loser), Dealt::sides)
}

thread_local! {
    static SEAT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// The units the bot itself may choose in this decision, one bit each; None: every unit of its side. Read only where a
/// decision begins, never in a playout.
pub fn set_seat(units: Option<u64>) {
    SEAT.with(|s| s.set(units));
}

/// More than two sides or players in this game, or turns that name their unit.
pub fn seat_given() -> bool {
    SEAT.with(|s| s.get()).is_some()
}

pub fn in_seat(pool: Vec<usize>) -> Vec<usize> {
    match SEAT.with(|s| s.get()) {
        Some(units) => pool.into_iter().filter(|&i| units >> i & 1 == 1).collect(),
        None => pool,
    }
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
    /// Expected heat from declared flamers and plasma weapons (Core pp.183, 189).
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
    let mut heats = crate::heat_worth::Heats::on(board, t);
    for d in declared {
        let loaded = crate::loads::switched(mechs, d.attacker_idx, d.other_load);
        let mechs = &loaded[..];
        let a = &mechs[d.attacker_idx];
        for (target, mask, sec) in [(Some(d.target_idx), d.weapon_mask, false), (d.secondary_target_idx, d.secondary_weapon_mask, true)] {
            if target != Some(unit) || mask == 0 {
                continue;
            }
            let sec = if t.x6_empty() { sec } else { crate::stealth6::role(mechs, d, unit, sec) };
            let mut dmg = 0.0;
            for w in 0..usize::from(a.num_weapons) {
                if mask & (1 << w) == 0 {
                    continue;
                }
                out.shots += 1;
                // A declared bin tells the munition of the shot.
                let units = crate::fire6::firing(mechs, d.attacker_idx, w, d.bin[w]);
                let a = &units[d.attacker_idx];
                let Some((tn, _)) = weapon_to_hit(board, a, t, w, d.posture(), sec) else { continue };
                let p = p2d6(tn);
                let wt = a.weapons[w].wtype;
                dmg += p * crate::fire6::expected(board, &units, a, t, w, d.x6().shots[w], false) + heats.add(wt, p);
                if !crate::armour6::fireproof(t) {
                    out.heat += p * wt.mean_heat();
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
    let plasma_waits = mechs.iter().enumerate().any(|(i, m)| m.alive && m.team == team && !declared.iter().any(|d| d.attacker_idx == i)
        && (0..m.num_weapons as usize).any(|w| m.weapons[w].wtype.rolls_heat() && m.weapon_ready(w)));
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
        } else {
            let inc = incoming_declared(board, mechs, declared, i);
            if inc.p_destroyed >= LIKELY {
                v[i].alive = false;
                sig.push((i, 0, true));
                continue;
            }
            // What friends have declared makes more heat worth less, which counts for a plasma weapon still to fire.
            let heat = inc.heat.round().clamp(0.0, 15.0) as u8;
            if heat > 0 && plasma_waits {
                v[i].outside_heat = v[i].outside_heat.saturating_add(heat);
                sig.push((i, heat, false));
            }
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
    if !d.other_load.is_none() {
        k.push_str(&format!(" l{}", d.other_load.one));
        if d.other_load.two != 0 {
            k.push_str(&format!("+{}", d.other_load.two));
        }
    }
    k.push_str(&d.x6().key());
    k
}

/// A physical declaration in the trace.
pub fn physical_key(d: &PhysicalDeclaration) -> String {
    let table = if d.table == crate::combat::PhysTable::Full { String::new() } else { format!(" {:?}", d.table) };
    format!("{:?} t{} w{}{table}{}", d.kind, d.target_idx, d.physical_twist, d.x6().key())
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
        out.push_str(&format!(" h{}:{},{}{}", a.w_idx, a.hex.x, a.hex.y, a.x6().key()));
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
        .any(|w| crate::special6::igniter(board.switches, mechs[i].weapons[w].wtype) && mechs[i].weapon_ready(w))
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
    // An ally names the unit as its spotter: +1 to its own shots (Core p.70).
    let spots = made.iter().chain(plan).any(|x| crate::spotter_plan::named(x) == Some(i));
    if let Some((rest, mine)) = crate::munition6::choose_hex(board, mechs, d, &hex_attacks(), spots) {
        *d = rest;
        HEX.with(|c| c.borrow_mut().extend(mine));
        return;
    }
    if crate::equipment_rules::find_clubs_for(board, mechs, &[*d], Some(i)).is_some() {
        *d = WeaponDeclaration::hold(i); // An empty declaration still uses the unit's turn.
        CLUBS.with(|c| c.borrow_mut().push(i));
        return;
    }
    let shots = crate::heat6::choose(board, mechs, d, spots);
    if !shots.is_empty() {
        HEX.with(|c| c.borrow_mut().extend(shots));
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
/// The Fire Phase's public record, to resolve the same orders more than once.
pub struct Orders(Vec<WeaponDeclaration>, Vec<crate::fire_smoke::HexAttack>, Vec<usize>, Vec<(usize, usize)>);
impl Orders {
    pub fn now() -> Self { Self(declared(), hex_attacks(), club_finders(), spot_orders()) }
    pub fn shots(&self) -> &[WeaponDeclaration] { &self.0 }
    /// In force until the guard is dropped.
    pub fn again(&self) -> impl Sized + 'static { scoped(&self.0, &self.1, &self.2, &self.3) }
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

#[cfg(test)]
mod dealt_checks {
    use super::*;

    #[test]
    fn dealt_turns_are_kept_in_order() {
        let sides = [1, 0, 1, 1, 0, 1];
        assert_eq!(Dealt::new(&sides).unwrap().sides(), sides);
        assert_eq!(Dealt::new(&[1; 64]).unwrap().sides(), [1; 64]);
        assert!(Dealt::new(&[0; 65]).is_none() && Dealt::new(&[2]).is_none());
    }

    #[test]
    fn the_seat_holds_back_other_players_units() {
        assert_eq!(in_seat(vec![0, 2, 5]), [0, 2, 5]);
        set_seat(Some(1 << 5 | 1));
        assert_eq!(in_seat(vec![0, 2, 5]), [0, 5]);
        set_seat(None);
        assert!(!seat_given());
    }
}
