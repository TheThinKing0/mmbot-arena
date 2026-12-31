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

#[path = "blind_fire.rs"]
pub mod blind;

/// Full turn-by-turn commitments (the legacy simultaneous engine lacks them).
pub fn on() -> bool {
    crate::game_rules::on(crate::game_rules::ALTERNATING_FIRE) && crate::game_rules::options().declarations != crate::game_rules::Declarations::Simultaneous
}

/// Optional correction for alternating fire. Blind planning always uses it.
pub fn indirect_plan() -> bool {
    static ORDINARY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    blind::on() || *ORDINARY.get_or_init(|| std::env::var("BOT_INDIRECT_PLAN").as_deref() == Ok("1"))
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
    ARROW_SPOTS.with(|c| c.borrow_mut().clear());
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
    if a.alive && !a.shutdown && !a.pilot_unconscious && a.charge.is_none() && a.saw_turn(board) {
        return true;
    }
    if !a.alive || a.shutdown || a.pilot_unconscious || a.prone || a.charge.is_some() {
        return false;
    }
    if crate::game_rules::on(crate::game_rules::ATTACK_TURN_ELIGIBILITY) && !crate::game_rules::physical_no_cap() {
        return crate::game_rules::physical_uncapped(|| physical_turn_eligible(board, mechs, i));
    }
    if crate::bldhit6::reaches_structure(board, a) {
        return true; // Core p.135
    }
    mechs.iter().any(|b| {
        if !b.alive || a.team == b.team || a.pos.distance(b.pos) != 1 {
            return false;
        }
        if crate::combat::kick_to_hit(board, a, b).is_some() || crate::displace::push_to_hit(board, a, b).is_some() {
            return true;
        }
        // One hexside of torso twist, for a tripod too: `PunchAttackAction.canPunchAfterTorsoTwist` asks no further.
        [0, -1, 1].into_iter().any(|twist| {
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
    // A public spot from outside the roster cannot be inferred by the
    // ordinary direct-fire estimate, even with proposal spotting disabled.
    let spots = (indirect_plan() || declared.iter().any(|d| d.x6().outside_target != 0))
        .then(|| crate::spotter_plan::plan_with_hex(
        board, mechs, declared, &hex_attacks(), &spot_orders()));
    let mut by_arc: Vec<(crate::los::Arc, f32)> = vec![];
    let mut heats = crate::heat_worth::Heats::on(board, t);
    for d in declared {
        let loaded = crate::loads::switched(mechs, d.attacker_idx, d.other_load);
        let mechs = &loaded[..];
        let a = &mechs[d.attacker_idx];
        let more = d.has_more().then(|| d.groups(mechs));
        let normal = [(Some(d.target_idx), d.weapon_mask, false), (d.secondary_target_idx, d.secondary_weapon_mask, true)];
        for (target, mask, sec) in normal.into_iter().filter(|_| more.is_none())
            .chain(more.iter().flatten().map(|g| (Some(g.0),g.1,g.2))) {
            if target != Some(unit) || mask == 0 {
                continue;
            }
            let sec = if t.x6_empty() { sec } else { crate::stealth6::role(mechs, d, unit, sec) };
            // The role in which the shots will be resolved: +1 for the secondary target in any arc (Core p.64).
            let secondary = crate::stealth6::is_secondary(mechs, d, unit);
            let mut dmg = 0.0;
            for w in 0..usize::from(a.num_weapons) {
                if mask & (1 << w) == 0 {
                    continue;
                }
                out.shots += 1;
                // A declared bin tells the munition of the shot.
                let units = crate::fire6::firing(mechs, d.attacker_idx, w, d.bin[w]);
                let a = &units[d.attacker_idx];
                let hit = match &spots {
                    Some(plan) => crate::combat::weapon_to_hit_planned(board, &units, d.attacker_idx,
                        unit, w, d.posture(), secondary, plan),
                    None => weapon_to_hit(board, a, t, w, d.posture(), sec).map(|(n,c)| (n,c,false)),
                };
                let Some((tn, cover, indirect)) = hit else { continue };
                let p = p2d6(tn);
                let wt = a.weapons[w].wtype;
                let heat_hit = if crate::heat_worth::flamer_cover(wt, cover) {
                    p * (1.0 - crate::quad6::leg_hit_frac(t, crate::los::combat_arc(board, a, t)))
                } else { p };
                dmg += p * crate::fire6::expected(board, &units, a, t, w, d.x6().shots[w], indirect) + heats.add(wt, heat_hit);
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
    let heat_weapon_waits = mechs.iter().enumerate().any(|(i, m)| m.alive && m.team == team && !declared.iter().any(|d| d.attacker_idx == i)
        && (0..m.num_weapons as usize).any(|w| crate::heat_worth::values_heat(m.weapons[w].wtype) && m.weapon_ready(w)));
    for (i, m) in mechs.iter().enumerate() {
        if !m.alive {
            continue;
        }
        if m.team == team {
            if declared.iter().any(|d| d.attacker_idx == i) {
                // Core pp.62,70. Mask guns only on this proposal copy. The pilot
                // may still spot and the immutable commitment still scores.
                if indirect_plan() {
                    for gun in &mut v[i].weapons { gun.destroyed = true; }
                } else {
                    v[i].pilot_unconscious = true;
                }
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
            if heat > 0 && heat_weapon_waits {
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
    if indirect_plan() {
        return crate::spotter_plan::planned_damage(board, mechs, d, &declared());
    }
    let mut e = 0.0;
    if d.has_more() {
        return d.groups(mechs).iter().map(|g| incoming_declared(board,mechs,std::slice::from_ref(d),g.0).damage).sum();
    }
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

/// Which unit declares next. The default keeps the strongest fire for last.
/// BOT_FIRE_BIG_FIRST=1 tries the reverse order, deferring endangered or heat-exposed Meks.
pub fn pick_next(board: &Board, mechs: &[Mech], plan: &[WeaponDeclaration], pool: &[usize]) -> usize {
    static BIG_FIRST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let big_first = *BIG_FIRST.get_or_init(|| std::env::var("BOT_FIRE_BIG_FIRST").is_ok_and(|v| v == "1"));
    pick_fire_actor(board, mechs, plan, pool, big_first)
}

fn pick_fire_actor(board: &Board, mechs: &[Mech], plan: &[WeaponDeclaration], pool: &[usize], big_first: bool) -> usize {
    let joint = indirect_plan().then(|| {
        let mut all = declared();
        for &d in plan {
            if !all.iter().any(|x| x.attacker_idx == d.attacker_idx) { all.push(d); }
        }
        all
    });
    let value = |i: usize| plan.iter().find(|d| d.attacker_idx == i).map_or(0.0, |d| match &joint {
        Some(all) => crate::spotter_plan::planned_damage(board, mechs, d, all),
        None => declaration_value(board, mechs, d),
    });
    let made = if big_first { declared() } else { Vec::new() };
    let blind = blind::on();
    let rank = |i: usize| {
        let damage = value(i);
        if !big_first {
            // Declaring blind, waiting brings no information: the largest first leaves the smaller volleys free to redirect.
            return (false, if blind { damage } else { -damage });
        }
        let mek = &mechs[i];
        let incoming = incoming_declared(board, mechs, &made, i);
        let threatened = mek.health_frac() <= 0.25 || incoming.p_destroyed >= LIKELY;
        let hot = i32::from(mek.heat) + i32::from(mek.movement_heat) - i32::from(mek.base_cooling()) >= 5;
        let heat_exposed = hot && !crate::armour6::fireproof(mek) && (incoming.heat > 0.0 || mechs.iter().enumerate().any(|(j, foe)| {
            foe.team != mek.team && fire_turn_eligible(foe) && !made.iter().any(|d| d.attacker_idx == j)
                && (0..usize::from(foe.num_weapons)).any(|w| foe.weapons[w].wtype.mean_heat() > 0.0
                    && crate::quad6::twists(foe).iter().any(|&twist| weapon_to_hit(board, foe, mek, w, twist, false).is_some()))
        }));
        (threatened || heat_exposed, damage)
    };
    let mut best = pool[0];
    let mut best_rank = rank(best);
    for &i in &pool[1..] {
        let candidate = rank(i);
        if candidate.0 < best_rank.0 || (candidate.0 == best_rank.0 && candidate.1 > best_rank.1) {
            (best, best_rank) = (i, candidate);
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
    static SPOTS: RefCell<Vec<crate::target6::SpotOrder>> = const { RefCell::new(Vec::new()) };
    static ARROW_SPOTS: RefCell<Vec<crate::target6::SpotOrder>> = const { RefCell::new(Vec::new()) };
}

pub fn hex_attacks() -> Vec<crate::fire_smoke::HexAttack> {
    HEX.with(|c| c.borrow().clone())
}

pub fn club_finders() -> Vec<usize> {
    CLUBS.with(|c| c.borrow().clone())
}

/// Units that spot by an order of their own, each with its target.
pub fn spot_orders() -> Vec<crate::target6::SpotOrder> {
    SPOTS.with(|c| c.borrow().clone())
}

pub fn extras_key(i: usize) -> String {
    let mut out = String::new();
    for a in hex_attacks().iter().filter(|a| a.attacker == i) {
        out.push_str(&format!(" h{}:{},{}{}", a.w_idx, a.hex.x, a.hex.y, a.x6().key()));
    }
    if let Some((_,t))=spot_orders().into_iter().find(|x|x.0==i) {
        out.push_str(&format!(" spot{t:?}"));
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
    let artillery=crate::area6::on_board(mechs);
    let spots = crate::spotter_plan::bound(board, mechs, i, &made);
    assert!(!made.iter().any(|x| x.attacker_idx == i));
    if mechs[i].shutdown || mechs[i].pilot_unconscious || !fire_turn_eligible(&mechs[i]) {
        return;
    }
    // Compare a structure volley with the chosen unit volley, including the marginal
    // worth of launches at the posture and heat actually left by each.
    if board.has_bld() && crate::arrow_payload::enabled()
        && mechs[i].weapons[..mechs[i].num_weapons as usize].iter().any(|w|crate::arrow6::launcher(w.wtype)) {
        let mut baseline = *d;
        crate::artillery_plan::join(board, mechs, &mut baseline);
        let mut best = (crate::artillery_plan::value(board,mechs,&baseline),baseline,vec![]);
        for beside in [Some(&baseline), None] {
            let mut found = 0;
            for v in crate::bldcalc6::volleys(board,mechs,i,beside) {
                if v.value <= 0.0 || v.attacks.is_empty() {continue}
                let mut guns = beside.copied().unwrap_or_else(|| WeaponDeclaration::hold(i));
                guns.set_posture(v.attacks[0].twist);
                if !crate::bldcalc6::fit_volley(board,mechs,&mechs[i],&mut guns,&v.attacks,12-i32::from(spots)) {continue}
                let mut hex = hex_attacks();
                hex.extend_from_slice(&v.attacks);
                let _scope = scoped(&made,&hex,&club_finders(),&spot_orders());
                let total = crate::artillery_plan::value(board,mechs,&guns) + v.value;
                if total > best.0 {best = (total,guns,v.attacks);}
                found += 1;
                if found == 4 {break}
            }
        }
        if !best.2.is_empty() {
            *d = best.1;
            HEX.with(|c| c.borrow_mut().extend(best.2));
            return;
        }
    }
    // The legacy path gives a launch priority over a shot at a structure.
    let mut launch = *d;
    if board.has_bld() { crate::artillery_plan::join(board, mechs, &mut launch); }
    if board.has_bld() && launch.x6().launches == 0 && crate::artillery_plan::arrows(board, mechs, &launch).is_empty() {
        let spots = spots || plan.iter().any(|x| crate::spotter_plan::named(x) == Some(i));
        let at_structure = crate::bldcalc6::decide(board, mechs, d, spots, true);
        if !at_structure.is_empty() {
            HEX.with(|c| c.borrow_mut().extend(at_structure));
            return;
        }
    }
    if artillery && crate::area6::enabled() {
        let mine = crate::artillery_plan::cannons(board, mechs, d);
        if !mine.is_empty() {
            HEX.with(|c| c.borrow_mut().extend(mine));
            return;
        }
    }
    crate::artillery_plan::join(board, mechs, d);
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
    let spots = spots || plan.iter().any(|x| crate::spotter_plan::named(x) == Some(i));
    if let Some((rest, mine)) = crate::munition6::choose_hex(board, mechs, d, &hex_attacks(), spots) {
        *d = rest;
        HEX.with(|c| c.borrow_mut().extend(mine));
        return;
    }
    let bound = spots || spot_orders().iter().any(|&(s,_)| s == i) || mechs[i].tagged.is_some();
    if !bound && crate::equipment_rules::find_clubs_for(board, mechs, &[*d], Some(i)).is_some() {
        *d = WeaponDeclaration::hold(i); // An empty declaration still uses the unit's turn.
        CLUBS.with(|c| c.borrow_mut().push(i));
        return;
    }
    let shots = crate::heat6::choose(board, mechs, d, spots);
    if !shots.is_empty() {
        HEX.with(|c| c.borrow_mut().extend(shots));
    } else if crate::standalone_spot::enabled() && !spots && *d == WeaponDeclaration::hold(i) {
        if let Some(t) = crate::standalone_spot::choose(board, mechs, i, &made, &spot_orders()) {
            SPOTS.with(|c| c.borrow_mut().push((i, crate::target6::Target::Unit(t))));
        }
    }
}

pub(crate) struct ScopeGuard {
    fire: Vec<WeaponDeclaration>,
    physical: Vec<PhysicalDeclaration>,
    _arrows: ArrowSpotGuard,
    hex: Vec<crate::fire_smoke::HexAttack>,
    clubs: Vec<usize>,
    spots: Vec<crate::target6::SpotOrder>,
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
/// The spotters of the missiles that `orders`, just accepted, send at a hex out of sight: each is bound to that hex for the phase.
pub fn declare_arrow_spots(orders: &[crate::arrow6::Order]) {
    ARROW_SPOTS.with(|c| c.borrow_mut().extend(orders.iter().filter_map(|o| Some((o.spotter?, crate::target6::Target::Clear(o.aim))))));
}
pub(crate) fn arrow_spots() -> Vec<crate::target6::SpotOrder> {
    ARROW_SPOTS.with(|c| c.borrow().clone())
}
pub(crate) struct ArrowSpotGuard(Vec<crate::target6::SpotOrder>);
impl Drop for ArrowSpotGuard {
    fn drop(&mut self) {
        ARROW_SPOTS.with(|c| c.replace(std::mem::take(&mut self.0)));
    }
}
pub(crate) fn arrow_spots_scoped(rows: &[crate::target6::SpotOrder]) -> ArrowSpotGuard {
    ArrowSpotGuard(ARROW_SPOTS.with(|c| c.replace(rows.to_vec())))
}

/// The Fire Phase's public record, to resolve the same orders more than once.
pub struct Orders(Vec<WeaponDeclaration>, Vec<crate::fire_smoke::HexAttack>, Vec<usize>, Vec<crate::target6::SpotOrder>, Vec<crate::target6::SpotOrder>);
impl Orders {
    pub fn now() -> Self { Self(declared(), hex_attacks(), club_finders(), spot_orders(), arrow_spots()) }
    pub fn shots(&self) -> &[WeaponDeclaration] { &self.0 }
    /// In force until the guard is dropped.
    pub fn again(&self) -> impl Sized + 'static { scoped_with_arrows(&self.0, &self.1, &self.2, &self.3, &self.4) }
}
pub(crate) fn scoped(shots:&[WeaponDeclaration], hex:&[crate::fire_smoke::HexAttack], clubs:&[usize],
                     spots:&[crate::target6::SpotOrder]) -> ScopeGuard {
    scoped_with_arrows(shots, hex, clubs, spots, &[])
}
pub(crate) fn scoped_with_arrows(shots: &[WeaponDeclaration], hex: &[crate::fire_smoke::HexAttack], clubs: &[usize],
                                spots: &[crate::target6::SpotOrder], arrows: &[crate::target6::SpotOrder]) -> ScopeGuard {
    ScopeGuard {
        fire: FIRE.with(|v| v.replace(shots.to_vec())),
        physical: PHYSICAL.with(|v| v.replace(vec![])),
        _arrows: arrow_spots_scoped(arrows),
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
    fn big_first_defers_a_dying_or_heat_exposed_mek() {
        use crate::hex::Coord;
        use crate::mech::{EngineType, WeaponType, LOC_CT, LOC_RA};
        let new = |id: u8, team: u8, x, y| {
            let mut m = Mech::new_empty(id, team, 0, "Test", 55, 1000, false, EngineType::Standard, false,
                5, 0, 10, [20; 11], [true; 2], [true; 2]);
            (m.pos, m.facing, m.gunnery) = (Coord::new(x, y), 3 * team, 3);
            m
        };
        let mut ms = [new(0, 0, 5, 9), new(1, 0, 6, 9), new(2, 1, 5, 6)];
        ms[0].add_weapon(WeaponType::LargeLaser, LOC_RA, false).unwrap();
        ms[1].add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap();
        let plan = [0, 1].map(|i| WeaponDeclaration { target_idx: 2, weapon_mask: 1, ..WeaponDeclaration::hold(i) });
        let board = Board::new_flat(12, 12);
        let pick = |ms: &[Mech], first| pick_fire_actor(&board, ms, &plan, &[0, 1], first);
        assert_eq!(pick(&ms, false), 1);
        assert_eq!(pick(&ms, true), 0);
        let enabled = std::env::var("BOT_FIRE_BIG_FIRST").as_deref() == Ok("1");
        assert_eq!(pick_next(&board, &ms, &plan, &[0, 1]), usize::from(!enabled));
        let full = ms[0];
        ms[0].armor.fill(0);
        ms[0].internal.fill(1);
        assert_eq!(pick(&ms, true), 1);
        ms[0] = full;
        ms[0].movement_heat = 16;
        ms[2].add_weapon(WeaponType::Flamer, LOC_CT, false).unwrap();
        assert_eq!(pick(&ms, true), 1);
        ms[2].facing = 0;
        assert!(crate::quad6::twists(&ms[2]).iter().all(|&twist| weapon_to_hit(&board, &ms[2], &ms[0], 0, twist, false).is_none()));
        assert_eq!(pick(&ms, true), 0, "the flamer cannot bear on it");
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
