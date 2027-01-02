//! ECM suites (Core pp.196, 200-201): whose fields reach an attack, and what they do to it. `pair` is the one question of every
//! ranged attack; `combat::is_under_enemy_ecm`, `guidance` and `probe` ask here. No dice are rolled.
use crate::combat::{prob_2d6, water_under};
use crate::equipment_switches::{EquipmentSwitches, ELECTRONICS_OFF};
use crate::hex::{Board, Coord};
use crate::mech::*;

/// Core p.200
pub const RADIUS: i32 = 6;

/// Which ends of an attack lie inside ECM hostile to the attacker's side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
// Low byte: ECM and TAG. Bytes 1 and 2: C3 sightings (part of cached pair equality).
pub struct EcmFlags(pub u32);
impl EcmFlags {
    pub const NONE: Self = Self(0);
    const STD: u8 = 1;
    const ANGEL: u8 = 2;
    const TARGET: u32 = 2;
    /// Not ECM, but asked of the same roster: a friend of the attacker has hit the target with TAG this turn.
    const TAGGED: u8 = 16;
    const FIELDS: u8 = 15;

    fn new(attacker: u8, target: u8) -> Self {
        Self(u32::from(attacker | target << Self::TARGET))
    }
    pub const fn any(self) -> bool {
        self.0 as u8 & Self::FIELDS != 0
    }
    pub const fn tagged(self) -> bool {
        self.0 as u8 & Self::TAGGED != 0
    }
    pub const fn attacker(self) -> bool {
        self.0 as u8 & Self::STD != 0
    }
    pub const fn target(self) -> bool {
        self.0 as u8 & Self::STD << Self::TARGET != 0
    }
    pub const fn attacker_angel(self) -> bool {
        self.0 as u8 & Self::ANGEL != 0
    }
    pub const fn target_angel(self) -> bool {
        self.0 as u8 & Self::ANGEL << Self::TARGET != 0
    }
    /// A Streak launcher rolls on the Cluster Hits Table (Core pp.187, 200).
    pub const fn breaks_streak(self) -> bool {
        self.attacker_angel() || self.target_angel()
    }
}
/// Hostile ECM at the shooter alone.
pub const JAMMED_SHOOTER: EcmFlags = EcmFlags(EcmFlags::STD as u32);
/// A caller that knows only "inside at either end".
impl From<bool> for EcmFlags {
    fn from(inside: bool) -> Self {
        if inside { Self::new(Self::STD, Self::STD) } else { Self::NONE }
    }
}

/// Off by its switch. A unit without one has it on.
pub(crate) fn switched_off(m: &Mech, bit: u16) -> bool {
    m.x6().sys_fitted & bit != 0 && m.x6().sys_on & bit == 0
}

pub fn suite_works(m: &Mech) -> bool {
    m.has_ecm && m.alive && !m.shutdown && (m.x6_empty() && m.hull_breaches == 0 || !switched_off(m, SYS_ECM) && !lost(m))
}

/// The location of the suite is gone or full of water: nothing in a breached location works (Core p.127; BREACH-GEAR). In play
/// `combat::flood_hull` has taken `has_ecm` away already, so this counts for a unit that the server gives with its breach. For a
/// flooded leg of a unit without new state see `suite_place`.
fn lost(m: &Mech) -> bool {
    (0..8).any(|l| m.crits[l].contains(&CritSlot::ECM) && (m.internal[l] == 0 || m.hull_breached(l) || m.leg_flooded(l)))
}

/// Whether the ECM suite is under water; `None` if its leg is flooded.
fn suite_place(board: &Board, m: &Mech) -> Option<bool> {
    let leg = (LOC_LA..=LOC_RL).find(|&l| m.is_leg(l) && m.crits[l].contains(&CritSlot::ECM));
    if leg.is_some_and(|l| m.leg_flooded(l)) {
        return None;
    }
    let depth = water_under(board, m);
    Some(depth >= 2 || depth == 1 && (m.prone || leg.is_some()))
}

/// A bare coordinate uses the depth of its hex. Units use `reaches_unit` for decks, roofs and flight.
/// A knocked-out pilot does not stop a suite (Core p.117 names moves, fire and
/// actions). Core p.196: a suite under water does not reach a 'Mech above the surface, nor one above it a submerged 'Mech. A
/// 'Mech standing in Depth 1 is reached from both sides, as in MegaMek (E2-R4).
#[inline]
pub fn reaches(board: &Board, m: &Mech, side: u8, pos: Coord) -> bool {
    reaches_at(board, m, side, pos, || board.get(pos).water)
}

// Core pp.79, 196. A DFA receiver is airborne above the hex. Use the same
// effective water depth for every suite, independently of the mode switch.
#[inline]
pub(crate) fn reaches_unit(board: &Board, m: &Mech, side: u8, receiver: &Mech) -> bool {
    reaches_at(board, m, side, receiver.pos, || water_under(board, receiver))
}

#[inline]
pub(crate) fn reaches_at(board: &Board, m: &Mech, side: u8, pos: Coord, depth: impl FnOnce() -> u8) -> bool {
    // The distance comes first: most suites are too far away, and the rest costs more to ask.
    m.has_ecm && m.team != side && m.walk_on == 0 && m.pos.distance(pos) <= radius(m) && suite_works(m)
        // A GONE row can retain the exit coordinate after displacement.
        // Neither end of a field outside this map has a water depth here.
        && board.in_bounds(pos) && board.in_bounds(m.pos)
        && (m.x6_empty() || !crate::stealth6::silences(m))
        && suite_place(board, m).is_some_and(|under| match depth() {
            0 => !under,
            1 => true,
            _ => under,
        })
}

/// RulesEquipment.getECMRanges, separate from the range of the active probe.
pub fn radius(m: &Mech) -> i32 {
    if matches!(m.x6().ecm_kind, ECM_EW | ECM_NOVA) { 3 } else { RADIUS }
}

fn strength(m: &Mech) -> u8 {
    EcmFlags::STD | if m.x6().ecm_kind == ECM_ANGEL { EcmFlags::ANGEL } else { 0 }
}

fn field<'a>(board: &Board, units: impl Iterator<Item = &'a Mech>, side: u8, receiver: &Mech) -> u8 {
    units.filter(|m| reaches_unit(board, m, side, receiver)).fold(0, |f, m| f | strength(m))
}

/// What a unit carries itself: an iNarc ECM pod, a standard field on its carrier alone (Core p.193), and active stealth armour or
/// Void-Signature, as inside hostile ECM that is not an Angel's (pp.202, 209).
fn own_field(m: &Mech) -> u8 {
    if !m.x6_empty() && (crate::narc6::carries(m, crate::narc6::ECM) || crate::stealth6::self_jam(m)) { EcmFlags::STD } else { 0 }
}

/// `own_field` as the attacker's half of the flags, for a shot at a hex.
pub(crate) fn own(m: &Mech) -> EcmFlags {
    EcmFlags::new(own_field(m), 0)
}

/// The field around `m` that is hostile to it, as the attacker's half of the flags.
pub fn around(board: &Board, mechs: &[Mech], m: &Mech) -> EcmFlags {
    EcmFlags::new(field(board, mechs.iter(), m.team, m) | own_field(m), 0)
}

/// The attack of `a` on `t`. Either may be a forecast copy of a unit of `mechs` (same id): its place counts. Its own suite moves
/// with it if the copy has new state; that of a unit of release 0.1.3 stays where `mechs` has it.
pub fn pair(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech) -> EcmFlags {
    pair_from(board, mechs, a, t, mechs.iter())
}

fn pair_from<'a>(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech, units: impl Iterator<Item = &'a Mech>) -> EcmFlags {
    let mut at = own(a);
    for base in units {
        if base.team == a.team {
            if base.tagged.and_then(|k| mechs.get(k)).is_some_and(|u| u.id == t.id) {
                at.0 |= EcmFlags::TAGGED as u32;
            }
            continue;
        }
        let m = if !base.x6_empty() && base.id == t.id && !t.x6_empty() { t } else { base };
        if !m.has_ecm { continue; }
        if !at.attacker_angel() && reaches_unit(board, m, a.team, a) { at.0 |= u32::from(strength(m)); }
        if !at.target_angel() && reaches_unit(board, m, a.team, t) { at.0 |= u32::from(strength(m)) << EcmFlags::TARGET; }
    }
    if crate::c3net6::linked(a) && board.switches.on(crate::equipment_switches::C3) {
        at.0 |= crate::c3net6::sightings(board, mechs, a, t);
    }
    at
}

/// Index possible emitters and designators once for both directions of every matchup at a candidate destination.
/// Include extended records because an override of the target can replace its suite.
pub fn movement<'a>(board: &'a Board, mechs: &'a [Mech]) -> impl Fn(&Mech, &Mech) -> EcmFlags + 'a {
    let mut mask = 0u64;
    for (k, m) in mechs.iter().take(64).enumerate() {
        if m.has_ecm || m.tagged.is_some() || !m.x6_empty() { mask |= 1 << k; }
    }
    move |a, t| {
        if mechs.len() > 64 { return pair(board, mechs, a, t); }
        if mask == 0 { return own(a); }
        let mut left = mask;
        pair_from(board, mechs, a, t, std::iter::from_fn(|| {
            if left == 0 { return None; }
            let k = left.trailing_zeros();
            left &= left - 1;
            Some(&mechs[k as usize])
        }))
    }
}

/// The attack of `a` on `t` when no other unit is known. Release 0.1.3 takes any suite of the target for one in reach.
pub fn lone(board: &Board, a: &Mech, t: &Mech) -> EcmFlags {
    if a.x6_empty() && t.x6_empty()
        && !crate::charge_dfa::airborne(a) && !crate::charge_dfa::airborne(t)
    {
        return t.has_ecm.into();
    }
    let one = || std::iter::once(t);
    EcmFlags::new(field(board, one(), a.team, a) | own_field(a), field(board, one(), a.team, t))
}

/// Some unit has an Angel suite, the only one that touches Streaks and the Bloodhound (Core pp.187, 197).
pub fn angels(mechs: &[Mech]) -> bool {
    mechs.iter().any(|m| m.x6().ecm_kind == ECM_ANGEL)
}

/// Hostile ECM or its own stealth system jams the active probe of `m` where it stands.
pub(crate) fn jams_probe(board: &Board, mechs: &[Mech], m: &Mech) -> bool {
    if !m.x6_empty() && crate::stealth6::self_jam(m) {
        return true;
    }
    if m.probe_range == crate::probe::BLOODHOUND {
        return angels(mechs) && around(board, mechs, m).attacker_angel();
    }
    around(board, mechs, m).attacker()
}

// ---- the switches (Core p.180) ----

/// The one switch of a Watchdog CEWS (Core p.201), as a question.
pub const SYS_WATCHDOG: u16 = SYS_ECM | SYS_PROBE;

/// Undestroyed systems with a switch: under `ELECTRONICS_OFF` of the board, whatever reader made the unit, and the suite beside
/// stealth armour, which needs it (E2-R1).
pub fn switches(sw: EquipmentSwitches, m: &Mech) -> Vec<u16> {
    let all = sw.on(ELECTRONICS_OFF) || m.x6().ecm_kind == ECM_NOVA;
    if all && m.probe_in_suite && m.has_ecm {
        return vec![SYS_WATCHDOG];
    }
    [(SYS_ECM, m.has_ecm && (all || m.has_stealth_armor)), (SYS_PROBE, m.has_bap && all)].into_iter().filter(|s| s.1).map(|s| s.0).collect()
}

/// A working suite or probe costs nothing and harms no friend: on is never worse.
pub fn switch_value(on: u8) -> f32 {
    f32::from(on)
}

// ---- calculator ----

/// Share of a Streak launcher's full rack that a hit is worth; 1 for every other weapon.
pub fn streak_share(spec: &WeaponSpec, ecm: EcmFlags) -> f32 {
    if spec.is_streak && ecm.breaks_streak() {
        expected_cluster_hits(spec.cluster_rack, 0) / f32::from(spec.cluster_rack)
    } else {
        1.0
    }
}

/// Untuned: hit chance lost by one point of target number.
const POINT: f32 = 0.12;

/// Expected damage that `e` loses against `f` if `mine` covers either of them and nothing did before.
fn shots_lost(board: &Board, units: &[Mech], e: &Mech, f: &Mech, mine: &Mech) -> f32 {
    let d = e.pos.distance(f.pos);
    let probe = if e.probe_range == crate::probe::BLOODHOUND && mine.x6().ecm_kind != ECM_ANGEL { 0 } else { crate::probe::range(e) };
    let relief = if probe >= d && reaches_unit(board, mine, e.team, e) {
        if board.has_bld() { crate::bldsight6::target_smoke(board, f) } else { crate::probe::smoke(board.get(f.pos)) }
    } else { 0 };
    let at = |receiver| if reaches_unit(board, mine, e.team, receiver) { strength(mine) } else { 0 };
    let pair = pair(board, units, e, f);
    let jam = EcmFlags::new(at(e), at(f));
    (0..e.num_weapons as usize)
        .filter(|&w| e.weapon_ready(w))
        .filter_map(|w| {
            let range = crate::c3net6::range(e.weapons[w].wtype, d, false, false, pair)?;
            let hit = |ecm: EcmFlags| crate::fire6::on_hit(board, e, f, w, 0, false, ecm).unwrap_or_else(|| crate::table6::hit_at(e, w, f, d, false, 0, false, ecm));
            let (open, shut) = (hit(EcmFlags::NONE), hit(jam));
            let tn = i32::from(e.gunnery) + e.attacker_move_mod() + f.earned_tmm() + range;
            Some(prob_2d6(tn) * (open - shut) + open * POINT * relief as f32)
        })
        .sum()
}

/// Expected enemy damage per turn that the suite of `me`, a forecast copy of `mechs[idx]`, takes off its friends. What it
/// does for `me` itself is in the salvo forecasts already. An enemy fires at one friend: the mean over them. Untuned. Only for a
/// unit with new state: release 0.1.3 does not count it.
pub fn cover_value(board: &Board, mechs: &[Mech], idx: usize, me: &Mech) -> f32 {
    if me.x6_empty() || !suite_works(me) || me.walk_on != 0 || crate::stealth6::silences(me) {
        return 0.0;
    }
    let friends = move || mechs.iter().enumerate().filter(move |&(i, f)| i != idx && f.alive && f.team == me.team && f.walk_on == 0);
    let n = friends().count();
    let mut sum = 0.0;
    for e in mechs.iter().filter(|e| e.alive && e.team != me.team && !e.shutdown && !e.pilot_unconscious && e.walk_on == 0) {
        for (_, f) in friends() {
            let others = move || mechs.iter().enumerate().filter(move |&(i, _)| i != idx).map(|(_, m)| m);
            if (reaches_unit(board, me, e.team, e) || reaches_unit(board, me, e.team, f))
                && field(board, others(), e.team, e) | field(board, others(), e.team, f) == 0
            {
                sum += shots_lost(board, mechs, e, f, me);
            }
        }
    }
    if n == 0 { 0.0 } else { sum / n as f32 }
}

#[cfg(test)]
mod movement_checks {
    use super::*;

    #[test]
    fn forecasts_match_full_roster_in_both_directions() {
        let board = Board::new_flat(16, 16);
        let mut units = [Mech::from_template(0, 0, 0), Mech::from_template(1, 1, 0), Mech::from_template(2, 0, 0)];
        for (i, m) in units.iter_mut().enumerate() { m.pos = Coord::new(2, 2 + i as i16); }
        for stage in 0..4 {
            match stage {
                1 => units[2].tagged = Some(1),
                2 => units[1].has_ecm = true,
                3 => units[1].x6_mut().ecm_kind = ECM_ANGEL,
                _ => {}
            }
            let fields = movement(&board, &units);
            for y in [2, 8, 14] {
                let mut forecast = units[1];
                forecast.pos = Coord::new(2, y);
                for (a, t) in [(&units[0], &forecast), (&forecast, &units[0])] {
                    assert_eq!(fields(a, t), pair(&board, &units, a, t));
                }
            }
        }
    }
}
