//! Equipment rules: AMS allotment, torso-mounted cockpit, command console, clubs and ammunition bins.

use crate::mech::{CritSlot, Mech};
use crate::game_rules;

/// The anti-missile systems of `m` whose arc covers an attack from `from`, as a mask over `Mech::ams` (Core p.206). A raised
/// shield bars those behind it that face the front (p.195).
pub fn ams_covering(m: &Mech, from: crate::hex::Coord) -> u8 {
    let arc = |loc: usize| if m.is_quad() && m.is_leg(loc) { crate::mech::LOC_LL } else { loc };
    m.ams.iter().enumerate().filter(|(_, x)| m.ams_works(x) && (x.rear || !crate::melee6::barred(m, usize::from(x.loc)))
        && crate::los::weapon_in_arc(m.pos, m.facing, m.torso_twist, arc(usize::from(x.loc)), x.rear, from)).fold(0, |s, (k, _)| s | 1 << k)
}

/// Core p.206: each system engages up to two attacks that it covers, and one attack meets one system. Of the attacks (index,
/// expected damage, systems that cover it) the worst go first; a system gives an attack up if another one can take it.
pub fn engaged(attacks: Vec<(usize, f32, u8)>) -> Vec<usize> {
    assigned(attacks).into_iter().map(|e| e.index).collect()
}

/// One attack and the system that engages it, as a place in the mask of `special6::ams_covering`; `covers` is that mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Engagement {
    pub index: usize,
    pub system: u8,
    pub covers: u8,
}

/// `engaged` with the system of each attack.
pub fn assigned(mut attacks: Vec<(usize, f32, u8)>) -> Vec<Engagement> {
    fn place(k: usize, attacks: &[(usize, f32, u8)], held: &mut [Vec<usize>; 8], seen: &mut u8) -> bool {
        for s in 0..held.len() {
            if attacks[k].2 >> s & 1 == 0 || *seen >> s & 1 == 1 {
                continue;
            }
            *seen |= 1 << s;
            if held[s].len() < 2 {
                held[s].push(k);
                return true;
            }
            for n in 0..2 {
                if place(held[s][n], attacks, held, seen) {
                    held[s][n] = k;
                    return true;
                }
            }
        }
        false
    }
    attacks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut held: [Vec<usize>; 8] = Default::default();
    for k in 0..attacks.len() {
        place(k, &attacks, &mut held, &mut 0);
    }
    held.iter().enumerate()
        .flat_map(|(s, h)| h.iter().map(move |&k| (s, k)))
        .map(|(s, k)| Engagement { index: attacks[k].0, system: s as u8, covers: attacks[k].2 })
        .collect()
}

/// Core pp.95, 206: every AMS use spends its round and heat at once, in attack order, before any attack resolves.
/// Returns per pending attack whether it is intercepted.
pub fn allot_ams<T>(mechs: &mut [Mech], pending: &[T], target: impl Fn(&T) -> usize,
                    threats: &[Vec<Engagement>]) -> Option<Vec<bool>> {
    if !game_rules::on(game_rules::AMS_ROUND_FIRED) {
        return None;
    }
    let mut out = vec![false; pending.len()];
    for (index, hit) in pending.iter().enumerate() {
        let t = target(hit);
        let Some(e) = threats[t].iter().find(|e| e.index == index) else { continue };
        let d = &mut mechs[t];
        if d.shutdown || d.pilot_unconscious || !crate::special6::engage(d, e) {
            continue;
        }
        d.ams_shots_this_turn += 1;
        out[index] = true;
    }
    Some(out)
}

/// Sensor hits of a torso-mounted cockpit (Core p.203): `(head, total)`.
fn torso_sensor_hits(m: &Mech) -> Option<(u8, u8)> {
    if m.cockpit != crate::mech::COCKPIT_TORSO || !game_rules::on(game_rules::TORSO_COCKPIT) || !m.torso_cockpit() {
        return None;
    }
    let bad = |loc: usize| (0..m.crit_counts[loc] as usize)
        .filter(|&i| m.crits[loc][i] == CritSlot::Sensors && (m.crit_hit[loc][i] || m.internal[loc] == 0))
        .count() as u8;
    let head = bad(crate::mech::LOC_HD);
    Some((head, head + bad(crate::mech::LOC_CT)))
}

impl Mech {
    /// No ranged attacks: two sensor hits (Core p.115), three with a torso-mounted cockpit (p.203).
    pub fn sensors_blind(&self) -> bool {
        match torso_sensor_hits(self) {
            Some((_, total)) => total >= 3,
            None => self.sensor_hits >= 2 || self.x6().industrial() && self.sensor_hits != 0,
        }
    }

    /// Sensor modifier to ranged attacks: +2 for one hit (Core p.115); with a torso-mounted cockpit +2 for the first,
    /// +4 for the second (p.203).
    pub fn sensor_fire_mod(&self) -> i32 {
        match torso_sensor_hits(self) {
            Some((_, total)) => match total { 0 => 0, 1 => 2, _ => 4 },
            None => i32::from(self.x6().industrial_fire()) + if self.sensor_hits == 1 { 2 } else { 0 },
        }
    }

    /// Core p.203: a torso-mounted cockpit takes +4 on physical attacks and piloting when both head sensors or three
    /// sensors are hit.
    pub fn sensor_physical_mod(&self) -> i32 {
        match torso_sensor_hits(self) {
            Some((head, total)) if head >= 2 || total >= 3 => 4,
            _ => 0,
        }
    }

    /// MechWarrior hits from heat with damaged life support: 1 at heat 10-19, 2 at 20+; with a torso-mounted cockpit
    /// 1 at 1-14, 2 at 15+ (p.203).
    pub fn life_support_heat_hits(&self) -> u8 {
        if !self.life_support_hit {
            return 0;
        }
        let torso = game_rules::on(game_rules::TORSO_COCKPIT) && self.torso_cockpit();
        let ordinary = match self.heat {
            h if h >= 20 => 2,
            h if torso && h >= 15 => 2,
            h if torso && h >= 1 => 1,
            h if h >= 10 => 1,
            _ => 0,
        };
        self.weather.life_support(self.heat, torso, ordinary)
    }
}

/// One MechWarrior's damage monitor (Core p.40); a command console has a second (p.203).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Warrior {
    pub hits: u8,
    pub unconscious: bool,
    pub ko_this_round: bool,
    pub pending_con: bool,
}

impl Warrior {
    fn active(&self) -> bool {
        self.hits < 6 && !self.unconscious
    }
}

/// Core p.203: the command console's second MechWarrior is alive.
pub fn has_console(m: &Mech) -> bool {
    game_rules::on(game_rules::COMMAND_CONSOLE) && m.cockpit == crate::mech::COCKPIT_CONSOLE && m.crew2.hits < 6
}

/// The console's warrior is conscious. Its spotting takes no modifier (p.203).
pub fn console_active(m: &Mech) -> bool {
    m.tech_bonus()!=0 || has_console(m) && m.crew2.active()
}

fn member(m: &Mech, role: usize) -> Warrior {
    if role == 0 {
        Warrior { hits: m.pilot_hits, unconscious: m.pilot_unconscious, ko_this_round: m.pilot_ko_this_round,
                  pending_con: m.pending_con_roll }
    } else {
        m.crew2
    }
}

fn set_member(m: &mut Mech, role: usize, w: Warrior) {
    if role == 0 {
        m.pilot_hits = w.hits;
        m.pilot_unconscious = w.unconscious;
        m.pilot_ko_this_round = w.ko_this_round;
        m.pending_con_roll = w.pending_con;
    } else {
        m.crew2 = w;
    }
}

/// The roles (0 pilot, 1 console) in cockpit-slot order.
fn seats(m: &Mech) -> [usize; 2] {
    if m.console_seat { [1, 0] } else { [0, 1] }
}

/// Damage to one warrior: consciousness is rolled at once in the Movement Phase, at the end of the phase otherwise.
fn hit_member(m: &mut Mech, role: usize, hits: u8, immediate: bool, rng: &mut crate::rng::Rng) {
    let mut w = member(m, role);
    if w.hits >= 6 || hits == 0 {
        return;
    }
    w.hits = w.hits.saturating_add(hits).min(6);
    if w.hits >= 6 {
        w.unconscious = false;
        w.pending_con = false;
    } else if !w.unconscious {
        if immediate {
            if rng.roll_2d6() < crate::combat::consciousness_tn(w.hits) {
                w.unconscious = true;
                w.ko_this_round = true;
            }
        } else {
            w.pending_con = true;
        }
    }
    set_member(m, role, w);
}

/// Core p.203: the unit is destroyed only when both warriors are dead. When the pilot is out, the other takes over at
/// once if able.
fn settle_crew(m: &mut Mech) {
    let (p, c) = (member(m, 0), m.crew2);
    if p.hits >= 6 && c.hits >= 6 {
        m.alive = false;
        return;
    }
    if (!p.active() && c.active()) || (p.hits >= 6 && c.hits < 6) {
        set_member(m, 0, c);
        m.crew2 = p;
        crate::rows::exchange_skills(m);
        m.console_seat = !m.console_seat;
    }
}

/// Hits on both warriors (head hits, heat, life support; p.203), or on the pilot only with `all` false. False when
/// there is no living second warrior.
pub fn crew_hits(m: &mut Mech, hits: u8, immediate: bool, rng: &mut crate::rng::Rng, all: bool) -> bool {
    if !has_console(m) {
        return false;
    }
    if !m.alive || hits == 0 {
        return true;
    }
    for role in seats(m) {
        if all || role == 0 {
            hit_member(m, role, hits, immediate, rng);
        }
    }
    settle_crew(m);
    true
}

/// A fall's damage to the crew: each warrior rolls (p.203), an unconscious one fails. `forced`: automatic failure for
/// the unit.
pub fn console_fall(m: &mut Mech, tn: i32, forced: bool, immediate: bool, rng: &mut crate::rng::Rng) -> bool {
    if !has_console(m) {
        return false;
    }
    for role in seats(m) {
        let w = member(m, role);
        if w.hits >= 6 {
            continue;
        }
        let adjustment = if role == 1 {
            i32::from(crate::rows::other_skills(m)[1]) - i32::from(m.piloting)
        } else { 0 };
        if forced || w.unconscious || (rng.roll_2d6() as i32) < tn + adjustment {
            hit_member(m, role, 1, immediate, rng);
        }
    }
    settle_crew(m);
    true
}

/// A hit on a cockpit slot kills the warrior in it (p.203). False when the other is dead too.
pub fn console_cockpit_hit(m: &mut Mech, loc: usize, slot_idx: usize) -> bool {
    if !has_console(m) {
        return false;
    }
    let seat = (0..slot_idx).filter(|&i| m.crits[loc][i] == CritSlot::Cockpit).count().min(1);
    let role = seats(m)[seat];
    if member(m, 1 - role).hits >= 6 {
        return false;
    }
    set_member(m, role, Warrior { hits: 6, ..Warrior::default() });
    settle_crew(m);
    true
}

/// Deferred consciousness rolls per warrior, in slot order.
pub fn console_deferred(m: &mut Mech, rng: &mut crate::rng::Rng) -> bool {
    if !has_console(m) {
        return false;
    }
    if !m.alive {
        return true;
    }
    for role in seats(m) {
        let mut w = member(m, role);
        if !w.pending_con {
            continue;
        }
        w.pending_con = false;
        if w.hits < 6 && !w.unconscious {
            let tn = crate::combat::consciousness_tn(w.hits);
            let fail = rng.roll_2d6() < tn;
            crate::move_rules::log_roll(b'C', m.id, i32::from(tn), !fail);
            if fail {
                w.unconscious = true;
                w.ko_this_round = true;
            }
        }
        set_member(m, role, w);
    }
    settle_crew(m);
    true
}

/// Recovery rolls per warrior in slot order, then the role swap.
pub fn console_wakeup(m: &mut Mech, switches: crate::equipment_switches::EquipmentSwitches, rng: &mut crate::rng::Rng) -> bool {
    if !has_console(m) {
        return false;
    }
    let mut woke = [false; 2];
    for role in seats(m) {
        let mut w = member(m, role);
        // no roll in the round of the knock-out
        if w.ko_this_round {
            if role == 1 {
                m.crew2.ko_this_round = false;
            }
            continue;
        }
        if m.alive && w.hits < 6 && w.unconscious && rng.roll_2d6() >= crate::combat::consciousness_tn(w.hits) {
            w.unconscious = false;
            woke[usize::from(role == 1)] = true;
        }
        set_member(m, role, w);
    }
    settle_crew(m);
    let mut pilot = 0;
    if m.alive && swap_roles(m) {
        pilot = 1;
        let p = member(m, 0);
        set_member(m, 0, m.crew2);
        m.crew2 = p;
        crate::rows::exchange_skills(m);
        m.console_seat = !m.console_seat;
        game_rules::count(game_rules::C_CONSOLE_SWAP);
    }
    if woke[pilot] {
        crate::steps6::woke(m, switches);
    }
    true
}

/// Core p.203. Preserve the released forecast unless the new comparison is enabled.
pub fn swap_roles(m: &Mech) -> bool {
    let (p, c) = (member(m, 0), m.crew2);
    p.active() && c.active() && if crate::rows::enabled() {
        crate::rows::prefer_secondary(m)
    } else { c.hits > p.hits }
}

/// Club attack (Core pp.77, 79): Piloting -1, target in the forward arc, no arm weapon fired, both shoulders and
/// hands working, +2 per damaged arm actuator. Damage tons / 5; the target rolls.
pub fn club_to_hit(board: &crate::hex::Board, a: &Mech, t: &Mech, phys_twist: i8) -> Option<i32> {
    use crate::mech::{LOC_CT, LOC_LA, LOC_RA};
    if !game_rules::on(game_rules::CLUB_ATTACKS) || a.is_quad() || a.arms_reversed || a.pos.distance(t.pos) != 1 {
        return None;
    }
    for (k, loc) in [(0usize, LOC_LA), (1, LOC_RA)] {
        if a.internal[loc] == 0 || crate::melee6::barred(a, loc) || a.hull_breached(loc) || a.arm_fired_this_turn[k] || a.arm_shoulder_hit[k]
            || !(a.arm_has_hand[k] || a.claw[k]) {
            return None;
        }
    }
    let (af, tf) = (crate::bld6::floor(board, a), crate::bld6::floor(board, t));
    if t.is_superheavy() && af!=tf {
        crate::big_meks::contact(t.prone,i32::from(tf-af),crate::combat::PhysicalKind::Club)?;
    } else if t.prone {
        if af != tf && af != tf - 1 {
            return None;
        }
    } else if (af - tf).abs() > 1 {
        return None;
    }
    let twist = if a.twisted_in_weapon_phase { a.torso_twist } else { a.twist_limit(phys_twist) };
    if !crate::los::weapon_in_arc(a.pos, a.facing, twist, LOC_CT, false, t.pos) {
        return None;
    }
    let actuators: i32 = (0..2).map(|k| 2 * i32::from(a.arm_upper_hit[k]) + 2 * i32::from(!a.arm_has_lower[k])).sum();
    let tn = i32::from(a.piloting) + a.sensor_physical_mod() + a.physical_mod(t) + a.industrial_attack_mod() + i32::from(crate::mek_c::modular(a)) - 1 + a.attacker_move_mod()
        + if a.claw.contains(&true) { 2 } else { 0 }
        + i32::from(a.spotting && !crate::attack_rules::on(crate::attack_rules::SPOTTING_FREE_PHYSICAL))
        + t.tmm() - if t.prone { 2 } else { 0 }
        + crate::combat::contact_modifier(board, a, t, crate::combat::Contact::Weapon)?
        + crate::probe::target_cover(board, a, t) + crate::bldhit6::contact_mod(board, a, t, crate::combat::PhysTable::Full)
        + actuators + crate::gear6::both_arms_mod(a);
    // above 12 still counts for the turn list, as for the other physical attacks
    if tn > 12 && !game_rules::physical_no_cap() { None } else { Some(tn) }
}

/// The club a unit can find in its hex (Core p.79): a girder in rubble, else a tree in woods or jungle. Needs working
/// shoulders and hands or claws, power and a conscious crew. A built-in physical weapon is no bar. Nothing lies or grows on a roof
/// or a deck.
pub fn findable_club(board: &crate::hex::Board, m: &Mech) -> Option<crate::mech::MeleeWeapon> {
    (can_take_club(m) && !crate::bldhit6::aloft(board, m)).then(|| terrain_club(board, m.pos)).flatten()
}

/// The club that lies or grows in a hex, limbs left out.
pub(crate) fn terrain_club(board: &crate::hex::Board, hex: crate::hex::Coord) -> Option<crate::mech::MeleeWeapon> {
    use crate::mech::MeleeWeapon;
    let h = board.get(hex);
    if h.rubble {
        Some(MeleeWeapon::Club)
    } else if h.woods > 0 && !h.low {
        Some(MeleeWeapon::TreeClub)
    } else {
        None
    }
}

fn can_take_club(m: &Mech) -> bool {
    use crate::mech::MeleeWeapon;
    game_rules::on(game_rules::CLUB_ATTACKS) && m.alive && !m.is_quad() && !m.shutdown && !m.pilot_unconscious && m.melee_weapon[crate::mech::HELD] == MeleeWeapon::None
        && (0..2).all(|k| m.shoulder_works(k) && (m.arm_has_hand[k] || m.claw[k]))
}

/// Core pp.79, 90, 97, 99: a limb blown off, or an arm that falls off with its side torso, can be picked up as a
/// club; one whose structure was destroyed cannot. Call before destroying the location.
pub fn leave_limb(m: &mut Mech, loc: usize) {
    use crate::mech::{LOC_LA, LOC_RL};
    if game_rules::on(game_rules::CLUB_ATTACKS) && (LOC_LA..=LOC_RL).contains(&loc) && m.internal[loc] > 0 {
        m.limbs_left[loc - LOC_LA] = Some(m.pos);
    }
}

/// A limb lying in hex `c`: (unit, limb index).
pub fn limb_in_hex(mechs: &[Mech], c: crate::hex::Coord) -> Option<(usize, usize)> {
    (0..mechs.len()).find_map(|j| (0..4).find(|&k| mechs[j].limbs_left[k] == Some(c)).map(|k| (j, k)))
}

/// Expected damage of the best physical attack `m` can make this turn.
fn best_physical(board: &crate::hex::Board, mechs: &[Mech], m: &Mech) -> f32 {
    use crate::combat::{kick_to_hit, melee_to_hit, prob_2d6, punch_to_hit};
    if let Some(v) = crate::melee6::finder_value(board, mechs, m) { return v; }
    mechs.iter().filter(|e| e.alive && e.team != m.team && e.pos.distance(m.pos) == 1).map(|e| {
        let kick = kick_to_hit(board, m, e).map_or(0.0, |tn| prob_2d6(tn) * crate::armour6::physical(e, f32::from(crate::quad6::kick_damage(m, e))));
        let punch: f32 = (0..2).map(|k| punch_to_hit(board, m, e, k)
            .map_or(0.0, |tn| prob_2d6(tn) * crate::armour6::physical(e, f32::from(m.punch_damage(k))))).sum();
        let melee = (0..3).map(|k| melee_to_hit(board, m, e, k, 0)
            .map_or(0.0, |tn| prob_2d6(tn) * crate::armour6::physical(e, f32::from(m.melee_damage(k))))).fold(0.0f32, f32::max);
        kick.max(punch).max(melee)
    }).fold(0.0, f32::max)
}

/// Finding a club replaces every other action of the phase (Core p.79). A unit does so when the club's attack this
/// turn is worth more than its declared volley and its best other physical attack.
pub fn find_clubs(board: &crate::hex::Board, mechs: &mut [Mech], decls: &[crate::combat::WeaponDeclaration])
                  -> Option<Vec<crate::combat::WeaponDeclaration>> {
    find_clubs_for(board, mechs, decls, None)
}

pub(crate) fn find_clubs_for(board: &crate::hex::Board, mechs: &mut [Mech],
    decls: &[crate::combat::WeaponDeclaration], actor: Option<usize>)
    -> Option<Vec<crate::combat::WeaponDeclaration>> {
    if !game_rules::on(game_rules::CLUB_ATTACKS) {
        return None;
    }
    let mut finders = Vec::new();
    for i in 0..mechs.len() {
        if actor.is_some_and(|k| k != i) || crate::area6::on_board(mechs) && decls.iter().any(|d| crate::spotter_plan::named(d) == Some(i)) {
            continue;
        }
        // a girder first, then a limb (both last), then a tree (one hit)
        let terrain = findable_club(board, &mechs[i]);
        let limb = if terrain != Some(crate::mech::MeleeWeapon::Club) && can_take_club(&mechs[i]) {
            limb_in_hex(mechs, mechs[i].pos)
        } else {
            None
        };
        let Some(club) = (if limb.is_some() { Some(crate::mech::MeleeWeapon::Club) } else { terrain }) else { continue };
        let mine: Vec<_> = decls.iter().filter(|d| d.attacker_idx == i).copied().collect();
        let ranged = if mine.is_empty() { 0.0 } else { crate::spotter_plan::value(board, mechs, &mine) };
        let without = best_physical(board, mechs, &mechs[i]);
        let mut with = mechs[i];
        with.melee_weapon[crate::mech::HELD] = club;
        with.arm_fired_this_turn = [false; 2];
        let gain = best_physical(board, mechs, &with) - without;
        if gain > ranged + 1e-6 {
            finders.push((i, club));
        }
    }
    if finders.is_empty() {
        return None;
    }
    for &(i, club) in &finders {
        let terrain = findable_club(board, &mechs[i]);
        mechs[i].melee_weapon[crate::mech::HELD] = club;
        game_rules::count(game_rules::C_CLUB);
        if terrain != Some(club) {
            // a limb picked up leaves the hex
            match limb_in_hex(mechs, mechs[i].pos) {
                Some((j, k)) => mechs[j].limbs_left[k] = None,
                None => mechs[i].melee_weapon[crate::mech::HELD] = terrain.unwrap_or(crate::mech::MeleeWeapon::None),
            }
        }
    }
    Some(decls.iter().filter(|d| !finders.iter().any(|f| f.0 == d.attacker_idx)).copied().collect())
}

thread_local! {
    static ADVANCE: std::cell::Cell<Option<crate::hex::Coord>> = const { std::cell::Cell::new(None) };
}

/// While a charge or push displaces its target, the hex the attacker is about to enter; a fallen-on 'Mech does not
/// move there (Core pp.83, 116).
pub fn with_advance<R>(hex: crate::hex::Coord, f: impl FnOnce() -> R) -> R {
    if !game_rules::on(game_rules::PLAYER_CHOICES) {
        return f();
    }
    let prev = ADVANCE.with(|c| c.replace(Some(hex)));
    let r = f();
    ADVANCE.with(|c| c.set(prev));
    r
}

/// True if `n` is the advancing attacker's hex.
pub fn advance_excluded(n: crate::hex::Coord) -> bool {
    game_rules::on(game_rules::PLAYER_CHOICES) && ADVANCE.with(|c| c.get()) == Some(n)
}

/// Core p.72: a shot may draw from any bin. Default choice: a bin in a torso location without armour first, then the
/// one with the fewest shots, ties in equipment order.
pub fn choose_bin(m: &Mech, wtype: crate::mech::WeaponType) -> Option<Option<usize>> {
    use crate::mech::{LOC_CT, LOC_LT, LOC_RT};
    if !game_rules::on(game_rules::PLAYER_CHOICES) {
        return None;
    }
    let linked = m.megamek_ammo_bin(wtype);
    let mut best: Option<((bool, u16, bool), usize)> = None;
    for i in 0..m.num_ammo as usize {
        let b = m.ammo[i];
        let loc = b.loc as usize;
        if b.destroyed || b.wtype != wtype || b.shots == 0 || crate::mek_mortars::carried(b.munition) || m.bins_flooded(loc) {
            continue;
        }
        let exposed = matches!(loc, LOC_CT | LOC_LT | LOC_RT) && (m.armor[loc] == 0 || m.armor[loc + 7] == 0);
        let key = (!exposed, b.shots, linked != Some(i));
        if best.is_none_or(|(k, _)| key < k) {
            best = Some((key, i));
        }
    }
    Some(best.map(|(_, i)| i))
}

/// Bin `i` can supply a shot of `wtype` now.
pub fn bin_usable(m: &Mech, wtype: crate::mech::WeaponType, i: usize) -> bool {
    if i >= m.num_ammo as usize {
        return false;
    }
    let b = m.ammo[i];
    !b.destroyed && b.wtype == wtype.ammunition() && b.shots > 0 && !crate::mek_mortars::carried(b.munition) && !m.bins_flooded(b.loc as usize)
}

/// Remaining-ammunition class of a bin: 0 = 2 shots or fewer, 1 = more.
pub fn ammo_class(shots: u16) -> u8 {
    u8::from(shots > 2)
}

/// `ammo_class` for weapon `w`: the last shots are those one attack can empty, six rounds for a rotary autocannon.
fn burst_class(m: &Mech, w: usize, shots: u16) -> u8 {
    if crate::ac6::rotary(m, w) { u8::from(shots > u16::from(crate::ac6::MAX_RATE)) } else { ammo_class(shots) }
}

/// Sort key of the default chooser; smaller is preferred.
pub(crate) fn drain_key(m: &Mech, i: usize, linked: Option<usize>) -> (bool, u16, bool, usize) {
    use crate::mech::{LOC_CT, LOC_LT, LOC_RT};
    let b = m.ammo[i];
    let loc = b.loc as usize;
    let exposed = matches!(loc, LOC_CT | LOC_LT | LOC_RT) && (m.armor[loc] == 0 || m.armor[loc + 7] == 0);
    (!exposed, b.shots, linked != Some(i), i)
}

/// Bin options of weapon `w`, one per class of equivalent bins (same location, munition and `ammo_class`), in the
/// default chooser's order. Empty if the weapon uses no ammunition.
pub fn bin_options(m: &Mech, w: usize) -> Vec<u8> {
    if !game_rules::on(game_rules::NAMED_BIN) || !game_rules::on(game_rules::PLAYER_CHOICES) || w >= m.num_weapons as usize {
        return vec![];
    }
    let wtype = crate::table6::ammo_type(m, w);
    if !crate::table6::draws_ammo(m, w) {
        return vec![];
    }
    let linked = m.megamek_ammo_bin(wtype);
    let mut bins: Vec<usize> = (0..m.num_ammo as usize).filter(|&i| bin_usable(m, wtype, i) && (m.x6_empty() || crate::fire6::bin_feeds(m, w, i))).collect();
    bins.sort_by_key(|&i| drain_key(m, i, linked));
    let mut seen: Vec<(u8, crate::mech::Munition, u8)> = vec![];
    let mut out = vec![];
    for i in bins {
        let b = m.ammo[i];
        let class = (b.loc, b.munition, burst_class(m, w, b.shots));
        if !seen.contains(&class) {
            seen.push(class);
            out.push(i as u8);
        }
    }
    out
}

/// The option of `bin_options(m, w)` that stands for bin `i`.
pub fn bin_option_of(m: &Mech, w: usize, i: usize) -> Option<u8> {
    let b = m.ammo[i];
    bin_options(m, w).into_iter().find(|&o| {
        let r = m.ammo[o as usize];
        (r.loc, r.munition, burst_class(m, w, r.shots)) == (b.loc, b.munition, burst_class(m, w, b.shots))
    })
}

/// How a bot picks its bins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinPolicy {
    /// Drain one bin at a time, a bin in an exposed torso location first.
    Drain,
    /// As MegaMek's Princess (`FireControl.loadAmmo`): each weapon keeps its linked bin while that still has the
    /// shots one attack needs, else takes the first other bin that does.
    Princess,
}

/// Fill `d.bin` for every weapon that has two or more bin options, from the attacker's own state.
pub fn declare_bins(mechs: &[Mech], d: &mut crate::combat::WeaponDeclaration, policy: BinPolicy) {
    if !game_rules::on(game_rules::NAMED_BIN) || !game_rules::on(game_rules::PLAYER_CHOICES) || d.attacker_idx >= mechs.len() {
        return;
    }
    let m = &mechs[d.attacker_idx];
    let fired = d.weapon_mask | d.secondary_weapon_mask;
    let mut ws: Vec<usize> = (0..m.num_weapons as usize).filter(|&w| fired >> w & 1 == 1 && crate::table6::draws_ammo(m, w)).collect();
    if ws.is_empty() {
        return;
    }
    let mut promised = [0u16; crate::mech::MAX_AMMO_BINS];
    if policy == BinPolicy::Princess {
        // Equipment order: LL, RL, LA, RA, LT, RT, CT, HD; slots up
        ws.sort_by_key(|&w| {
            let loc = m.weapons[w].loc as usize;
            let slot = m.crits[loc].iter().position(|c| *c == CritSlot::Weapon(w as u8)).unwrap_or(12);
            (7 - EQUIPMENT_LOC[loc], slot, w)
        });
    }
    for w in ws {
        let opts = bin_options(m, w);
        let pick = match policy {
            BinPolicy::Drain => opts.first().map(|&o| o as usize),
            BinPolicy::Princess => {
                let wtype = crate::table6::ammo_type(m, w);
                let need = u16::from(crate::ac6::shots(m, w, d));
                let mut order = megamek_bin_order(m, wtype);
                if !m.x6_empty() { order.retain(|&i| crate::fire6::bin_feeds(m, w, i)); }
                let left = |i: usize, p: &[u16]| m.ammo[i].shots.saturating_sub(p[i]);
                let pick = order.iter().copied().find(|&i| left(i, &promised) >= need).or(order.first().copied());
                if let Some(i) = pick {
                    promised[i] = promised[i].saturating_add(need);
                }
                pick
            }
        };
        if opts.len() < 2 {
            continue;
        }
        let Some(i) = pick else { continue };
        if let Some(o) = bin_option_of(m, w, i) {
            d.bin[w] = o;
            game_rules::count(game_rules::C_BIN_DECLARED);
        }
    }
}

/// MegaMek location index of each simulator location.
const EQUIPMENT_LOC: [usize; 8] = [0, 1, 3, 2, 5, 4, 7, 6];

/// The usable bins of `wtype` in MegaMek's equipment order.
pub fn megamek_bin_order(m: &Mech, wtype: crate::mech::WeaponType) -> Vec<usize> {
    let mut v: Vec<usize> = (0..m.num_ammo as usize).filter(|&i| bin_usable(m, wtype, i)).collect();
    v.sort_by_key(|&i| {
        let loc = m.ammo[i].loc as usize;
        let slot = m.crits[loc].iter().position(|c| *c == CritSlot::Ammo(i as u8)).unwrap_or(12);
        (7 - EQUIPMENT_LOC[loc], slot)
    });
    v
}
