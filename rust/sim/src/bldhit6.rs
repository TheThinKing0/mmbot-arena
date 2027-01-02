//! Physical attacks at structures and at units in or on them, and what charges, pushes, deaths from above and other forced
//! moves do where a structure stands (Core pp.76-83, 113-116, 131-136).
use crate::bld6::{self, Place, BRIDGE, CIVILIAN, DECK, GROUND, INSIDE, READ, ROOF, UNDER, WALL};
use crate::bldcalc6::{collapse_loss, destroyed_value, p_check};
use crate::bldfall6::{self, Entry};
use crate::bldfire6::{target_kind, Ledger};
use crate::bldsight6;
use crate::combat::{apply_fall, level_offset, prob_2d6, roll_psr_at, PhysTable, PhysicalDeclaration, PhysicalKind};
use crate::bldmove6::{self, may_force, surface};
use crate::displace::destroy;
use crate::hex::{Board, Coord};
use crate::los::{firing_arc, relative_arc, weapon_in_arc, Arc};
use crate::mech::{CritSlot, Mech, MeleeWeapon, LOC_CT, LOC_LA, LOC_LL, LOC_RA, LOC_RL};
use crate::melee6;
use crate::movement::{step_mp_cost, MoveCandidate};
use crate::quad6;
use crate::rng::Rng;
use crate::x6::{PhysicalX6, Site};

/// `Bld::doomed`: comes down once the unit that was forced in has made its roll, not at the end of the phase.
pub(crate) const PENDING: u8 = 2;

// Every function here that main's code calls asks `has_bld()` first and answers as main does on a board without structures.

/// Puts a unit in a place. A unit on the ground of a plain board gets no record by it.
#[inline]
pub fn put(m: &mut Mech, (pos, stand): Place) {
    m.pos = pos;
    if m.x6().stand != stand {
        m.x6_mut().stand = stand;
    }
}

/// On a roof, a wall top or a deck, off the ground of the hex.
#[inline]
pub const fn upper(stand: u8) -> bool {
    matches!(stand, ROOF | DECK)
}

/// The unit stands there: what lies on the ground of its hex does not touch it.
#[inline]
pub fn aloft(board: &Board, m: &Mech) -> bool {
    board.has_bld() && upper(m.x6().stand)
}

/// A unit can stand at this level in the hex: on its ground, or on the roof or deck there.
#[inline]
pub fn has_level(board: &Board, c: Coord, level: i8) -> bool {
    if !board.has_bld() {
        return board.get(c).floor_elevation() == level;
    }
    let b = board.bld(c);
    let high = if b.kind == BRIDGE { DECK } else { ROOF };
    bld6::floor_at(board, c, GROUND) == level || b.class != 0 && bld6::floor_at(board, c, high) == level
}

/// `stand` of a unit; one placed in a structure hex without it is at the ground level.
fn own_stand(board: &Board, m: &Mech) -> u8 {
    if m.x6().stand == GROUND { bld6::ground_stand(board.site(m.pos)) } else { m.x6().stand }
}

// ---- targets in buildings (p.136) -----------------------------------------------------------

/// What the building around `t` adds to a physical attack. `uncovered`: one that partial cover does not count against, as a charge
/// (p.66); for the others see `contact_mod`. A push rolls on no table and counts it.
#[inline]
pub fn target_mod(board: &Board, t: &Mech, uncovered: bool) -> i32 {
    if !board.has_bld() || board.bld(t.pos).class == 0 {
        return 0;
    }
    bldsight6::hidden_mod(board, t) + i32::from(!uncovered && bldsight6::half_hidden_unit(board, t))
}

/// The same for a kick, punch, swing or club of `a`; `table` is the one it uses against a target on its own level. p.66: "partial cover
/// never applies to attacks that use a hit location table with no possibility of leg hits", so a Level 1 building adds nothing to an
/// attack that rolls on the Punch Location Table against a biped, as Depth 1 water (`combat::contact_modifier_on`); a quad has
/// legs there (p.239). The +2 of a taller building is no partial cover and stays.
#[inline]
pub fn contact_mod(board: &Board, a: &Mech, t: &Mech, table: PhysTable) -> i32 {
    if !board.has_bld() || board.bld(t.pos).class == 0 {
        return 0;
    }
    let up = level_offset(board, a, t);
    let no_legs = !t.is_quad() && (up < 0 || up == 0 && table == PhysTable::Punch);
    target_mod(board, t, no_legs)
}

/// Attacks on this target can strike the building instead: it stands in a Level 1 building.
#[inline]
pub fn half_hidden(board: &Board, t: &Mech) -> bool {
    board.has_bld() && bldsight6::half_hidden_unit(board, t)
}

/// A hit on `loc` of `table` strikes the building: any on the Kick Location Table, and the legs on the others.
pub fn strikes_building(board: &Board, t: &Mech, table: PhysTable, loc: usize) -> bool {
    board.has_bld() && half_hidden(board, t) && (table == PhysTable::Kick || t.is_leg(loc))
}

// ---- attacks on structures (pp.73, 135) -----------------------------------------------------

fn able(a: &Mech) -> bool {
    a.alive && !a.prone && !a.shutdown && !a.pilot_unconscious
}

fn twist_of(a: &Mech, d: &PhysicalDeclaration) -> i8 {
    if a.twisted_in_weapon_phase { a.torso_twist } else { a.twist_limit(d.physical_twist) }
}

const ARM: [usize; 2] = [LOC_LA, LOC_RA];

fn ahead(a: &Mech, twist: i8, hex: Coord) -> bool {
    firing_arc(a.pos, a.facing, twist, hex) == Arc::Front
}

/// The arm can strike at `hex`; the rules of pp.82 and 195 for the attacker alone.
fn arm_reaches(a: &Mech, arm: usize, twist: i8, hex: Coord) -> bool {
    let loc = ARM[arm];
    !a.is_quad() && a.internal[loc] > 0 && !a.hull_breached(loc) && !a.arm_shoulder_hit[arm] && !a.arm_fired_this_turn[arm] && !a.arms_reversed
        && !melee6::barred(a, loc) && weapon_in_arc(a.pos, a.facing, twist, loc, false, hex) && (!a.is_tripod() || ahead(a, twist, hex))
}

/// Core p.238: a quad kicks what is before it with a front leg, or behind it with a rear leg while both front legs stand.
/// Points of that kick, with a leg that has not fired.
fn quad_kick(a: &Mech, hex: Coord, kind: PhysicalKind) -> Option<u32> {
    let mut there = *a;
    there.pos = hex;
    let (legs, fired) = if kind == PhysicalKind::Kick { (ARM, a.arm_fired_this_turn) } else { ([LOC_LL, LOC_RL], a.leg_fired_this_turn) };
    let able = quad6::kick_kind(a, &there) == kind && fired != [true; 2] && legs.into_iter().chain(ARM).all(|l| !a.leg_unusable(l));
    Some(u32::from(quad6::kick_damage(a, &there))).filter(|&n| able && n > 0)
}

fn hand_works(a: &Mech, arm: usize) -> bool {
    a.arm_has_hand[arm] || !a.crits[ARM[arm]].contains(&CritSlot::Hand)
}

/// The weapon or club that the declaration swings, if the attacker can.
fn swung(a: &Mech, d: &PhysicalDeclaration, hex: Coord) -> Option<MeleeWeapon> {
    let arm = d.kind.weapon()?;
    let w = a.melee_weapon[arm];
    let twist = twist_of(a, d);
    let ok = match w {
        MeleeWeapon::None => false,
        MeleeWeapon::Club | MeleeWeapon::TreeClub => {
            // p.79: both arms, the forward arc.
            crate::game_rules::on(crate::game_rules::CLUB_ATTACKS)
                && (0..2).all(|k| arm_reaches(a, k, 0, a.pos.neighbor(a.facing)) && (a.arm_has_hand[k] || a.claw[k]))
                && weapon_in_arc(a.pos, a.facing, twist, LOC_CT, false, hex)
        }
        _ if arm == crate::mech::HELD => false,
        MeleeWeapon::RetractableBlade => arm_reaches(a, arm, twist, hex),
        _ => arm_reaches(a, arm, twist, hex) && hand_works(a, arm),
    };
    ok.then_some(w)
}

/// Reading BLD-N3, MegaMek's rule: a kick reaches the levels the structure has at the attacker's feet, a punch those at its
/// arms one level higher, a weapon or club both. A bridge is one level, its deck.
fn in_reach(board: &Board, a: &Mech, hex: Coord, kind: PhysicalKind) -> bool {
    let b = board.bld(hex);
    let bridge = b.kind == BRIDGE;
    let base = i32::from(bld6::floor_at(board, hex, if bridge { DECK } else { GROUND }));
    let top = base + if bridge { 0 } else { i32::from(b.levels.max(1)) - 1 };
    let feet = i32::from(bld6::floor(board, a));
    match kind {
        PhysicalKind::Kick | PhysicalKind::MuleKick => (base..=top).contains(&feet),
        PhysicalKind::PunchLeft | PhysicalKind::PunchRight | PhysicalKind::PunchBoth => (base..=top).contains(&(feet + 1)),
        _ => feet <= top && base <= feet + 1,
    }
}

/// Points that the declared attack does to the structure it names, `None` if it cannot be made. It hits by itself, and
/// nothing about hit locations applies: no table, no armour-piercing check, no extended blade.
pub fn points(board: &Board, a: &Mech, d: &PhysicalDeclaration) -> Option<u32> {
    if !board.has_bld() || !able(a) || d.table != PhysTable::Full {
        return None;
    }
    let x = *d.x6();
    let hex = x.structure(a.pos)?;
    if target_kind(board, hex).is_none() || !in_reach(board, a, hex, d.kind) {
        return None;
    }
    let none = PhysicalX6 { toward: x.toward, ..PhysicalX6::NONE };
    match d.kind {
        PhysicalKind::Kick | PhysicalKind::MuleKick if a.stuck => None,
        PhysicalKind::Kick | PhysicalKind::MuleKick if a.is_quad() => quad_kick(a, hex, d.kind).filter(|_| x == none),
        PhysicalKind::Kick => {
            // Core p.236: a tripod kicks where its torso faces.
            let front = if a.is_tripod() { a.tripod_stable() && !a.center_damage().hip && ahead(a, a.torso_twist, hex) } else { ahead(a, 0, hex) };
            let can = |leg: usize| {
                !a.leg_fired_this_turn[leg] && !a.leg_hip_hit[0] && !a.leg_hip_hit[1] && !a.leg_unusable(LOC_LL) && !a.leg_unusable(LOC_RL)
                    && !melee6::barred(a, LOC_LL + leg) && front
            };
            let leg = (0..2).find(|&leg| (x.leg == 0 || usize::from(x.leg) == leg + 1) && can(leg))?;
            (x == PhysicalX6 { leg: x.leg, ..none }).then(|| melee6::kick_damage(a, leg))
        }
        PhysicalKind::PunchLeft | PhysicalKind::PunchRight | PhysicalKind::PunchBoth => {
            let mut sum = 0;
            for arm in 0..2 {
                let uses = d.kind == PhysicalKind::PunchBoth || (d.kind == PhysicalKind::PunchLeft) == (arm == 0);
                if uses {
                    if !arm_reaches(a, arm, twist_of(a, d), hex) {
                        return None;
                    }
                    sum += u32::from(a.punch_damage(arm));
                }
            }
            (x == none).then_some(sum)
        }
        PhysicalKind::MeleeLeft | PhysicalKind::MeleeRight | PhysicalKind::Club => {
            let vibro = melee6::vibro_heat(swung(a, d, hex)?) > 0;
            (x == PhysicalX6 { active: x.active, ..none } && (vibro || !x.active)).then(|| melee6::swing_points(a, d, d.kind.weapon().unwrap()))
        }
        _ => None,
    }
}

/// Resolves an attack on a structure. False: the declaration names none.
pub(crate) fn raze(board: &Board, mechs: &mut [Mech], a: &Mech, d: &PhysicalDeclaration, ledger: &mut Ledger) -> bool {
    if d.x6().toward == 0 {
        return false;
    }
    if !board.has_bld() {
        return true; // `check` refuses it
    }
    let (Some(hex), Some(points)) = (d.x6().structure(a.pos), points(board, a, d)) else { return true };
    ledger.add(d.attacker_idx, hex, points);
    let m = &mut mechs[d.attacker_idx];
    if let Some(arm) = d.kind.weapon() {
        if d.x6().active {
            m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(melee6::vibro_heat(a.melee_weapon[arm]));
        }
        // p.79: a tree lasts for one attack that hits.
        if a.melee_weapon[arm] == MeleeWeapon::TreeClub {
            m.melee_weapon[arm] = MeleeWeapon::None;
        }
    }
    true
}

/// For `phase_history::check_action`: the attack on a structure is legal, and its target index is the attacker itself.
pub fn check(board: &Board, i: usize, a: &Mech, d: &PhysicalDeclaration) -> Result<(), &'static str> {
    if !board.has_bld() || d.attacker_idx != i || d.target_idx != i || points(board, a, d).is_none() {
        return Err("illegal physical attack on a structure");
    }
    Ok(())
}

/// Every physical attack of `a` on the structures beside it.
pub fn options(board: &Board, a: &Mech, i: usize) -> Vec<PhysicalDeclaration> {
    let mut out = vec![];
    each_option(board, a, i, |d| {
        out.push(d);
        false
    });
    out
}

/// Hands `take` one attack of `options` after another until it wants no more.
fn each_option(board: &Board, a: &Mech, i: usize, mut take: impl FnMut(PhysicalDeclaration) -> bool) {
    if !board.has_bld() || !able(a) {
        return;
    }
    // A tripod turns further, but MegaMek gives a turn only for what one hexside of torso twist brings into reach.
    let twists = if a.twisted_in_weapon_phase || a.arms_reversed { vec![a.torso_twist] } else { vec![0, -1, 1] };
    for dir in (0..6u8).filter(|&d| target_kind(board, a.pos.neighbor(d)).is_some()) {
        let mut add = |kind, physical_twist, x6: PhysicalX6| {
            let d = PhysicalDeclaration {
                attacker_idx: i, target_idx: i, kind, physical_twist, table: PhysTable::Full, x6: PhysicalX6 { toward: 1 + dir, ..x6 },
            };
            points(board, a, &d).is_some() && take(d)
        };
        let none = PhysicalX6::default();
        if a.is_quad() || melee6::kick_damage(a, 0) == melee6::kick_damage(a, 1) {
            if add(PhysicalKind::Kick, a.torso_twist, none) { return; }
            if a.is_quad() {
                if add(PhysicalKind::MuleKick, a.torso_twist, none) { return; }
            }
        } else {
            if add(PhysicalKind::Kick, a.torso_twist, PhysicalX6 { leg: 1, ..none }) { return; }
            if add(PhysicalKind::Kick, a.torso_twist, PhysicalX6 { leg: 2, ..none }) { return; }
        }
        for &tw in &twists {
            for kind in [PhysicalKind::MeleeLeft, PhysicalKind::MeleeRight] {
                if add(kind, tw, none) { return; }
                if add(kind, tw, PhysicalX6 { active: true, ..none }) { return; }
            }
            if add(PhysicalKind::Club, tw, none) { return; }
            for kind in [PhysicalKind::PunchBoth, PhysicalKind::PunchLeft, PhysicalKind::PunchRight] {
                if add(kind, tw, none) { return; }
            }
        }
    }
}

/// The unit has a turn in the Physical Attack Phase for a structure beside it, as MegaMek gives one.
#[inline]
pub fn reaches_structure(board: &Board, a: &Mech) -> bool {
    let mut any = false;
    each_option(board, a, 0, |_| { any = true; true });
    any
}

// ---- charges and deaths from above at units in or on structures (pp.78, 80, 132-136) ---------

/// MP of the step from one surface to another (`bldmove6::surface`), `None` if there is none.
pub fn entry_mp(from: Site, to: Site, max_elev: i8, m: &Mech) -> Option<u8> {
    if bldmove6::asks(from, to) {
        return bldmove6::step(from, to, max_elev, m);
    }
    crate::movement::met_step(from, to, max_elev, m)
}

fn crossing(board: &Board, m: &Mech, from: Place, to: Place) -> Option<u8> {
    let max_elev = if m.has_hip_or_leg_level_restriction() { 1 } else { 2 };
    let at = |p: Place| surface(board.site(p.0), p.1);
    entry_mp(at(from), at(to), max_elev, m)
}

/// MP of the step into the target's hex that ends the charge `mv`.
pub fn last_step(board: &Board, m: &Mech, mv: &MoveCandidate, t: &Mech) -> u8 {
    crossing(board, m, (mv.dest, mv.x6().stand), bld6::place(t)).unwrap_or(0)
}

/// Whether a charge or death from above found on the search copies of the board is one on the real board, where structures
/// and the target's floor are known. Core p.77: a charge crosses one level at most; pp.133-134: into the target's own place,
/// if the unit may enter it.
pub fn attack_open(board: &Board, mechs: &[Mech], m: &Mech, c: &MoveCandidate) -> bool {
    let Some((kind, target)) = c.run_path.attack() else { return true };
    let t = &mechs[target];
    let bare = |p: Coord| board.bld(p).class == 0;
    if !board.has_bld() || bare(m.pos) && bare(c.dest) && bare(t.pos) {
        return true;
    }
    if kind == crate::charge_dfa::DFA {
        return dfa_target(board, t);
    }
    let own = own_stand(board, t);
    let from = (c.dest, c.x6().stand);
    let up = bld6::floor_at(board, t.pos, own).abs_diff(bld6::floor_at(board, from.0, from.1));
    up <= 1 && bldmove6::next_stand(surface(board.site(from.0), from.1), board.site(t.pos), own == UNDER) == own
        && crossing(board, m, from, (t.pos, own)).is_some()
}

/// p.136: a unit inside a building is the target of a death from above only if it stands in one of Level 1. BLD-P1: nor is
/// one under a bridge, whose deck is in the way.
pub fn dfa_target(board: &Board, t: &Mech) -> bool {
    !board.has_bld() || match own_stand(board, t) {
        INSIDE => !t.prone && !crate::bldsight6::hides(board, t),
        UNDER => false,
        _ => true,
    }
}

/// Where a jump into this hex ends (p.132).
pub fn jump_stand(board: &Board, c: Coord) -> u8 {
    if !board.has_bld() {
        return GROUND;
    }
    let b = board.bld(c);
    match (b.class, b.kind) {
        (0, _) => GROUND,
        (_, BRIDGE) => DECK,
        (CIVILIAN, _) => INSIDE,
        _ => ROOF,
    }
}

/// A displacement can take out a whole bridge before the attacker arrives (pp.131, 137).
pub(crate) fn surviving_place(board: &Board, hex: Coord, held: u8) -> u8 {
    if held != GROUND && board.bld(hex).class == 0 { GROUND } else { held }
}

/// The place that the attacker of a death from above takes: the one its target holds, or held when the phase began (`began`) if
/// something moved it since: p.136, the attacker enters the hex even if it could not do so normally. (An attack cancelled before the
/// phase lands as a jump, `charge_dfa::settle_before_physical`.)
pub fn taken_place(board: &Board, t: &Mech, hex: Coord, began: u8) -> u8 {
    if !board.has_bld() || board.bld(hex).class == 0 {
        GROUND
    } else if t.pos == hex {
        own_stand(board, t)
    } else {
        began
    }
}

/// Where the target of a death from above stands as the phase begins.
#[inline]
pub fn stand_before(board: &Board, t: &Mech) -> u8 {
    if board.has_bld() { own_stand(board, t) } else { GROUND }
}

/// The same for a charger `a`: if the target was gone already, where a ground step leads (pp.132, 134), not the roof.
pub fn charged_place(board: &Board, a: &Mech, t: &Mech, hex: Coord) -> u8 {
    if !board.has_bld() {
        GROUND
    } else if t.pos == hex {
        own_stand(board, t)
    } else {
        let from = own_stand(board, a);
        bldmove6::next_stand(surface(board.site(a.pos), from), board.site(hex), from == UNDER)
    }
}

/// The attacker has moved into the place of its target, which is gone from it: p.133, a charger's entry roll fails without
/// dice; p.136, after a death from above the hex makes a Destroy Check, hit or miss; p.134, a roof its support check.
/// Reading C4c: what gives way comes down before the rolls of the attack.
pub(crate) fn attacker_in(board: &mut Board, mechs: &mut [Mech], a: usize, rng: &mut Rng) {
    if !board.has_bld() || !mechs[a].alive {
        return;
    }
    let (pos, stand) = bld6::place(&mechs[a]);
    if stand == INSIDE {
        if board.bld(pos).doomed != PENDING && bldfall6::destroy_check(board.bld(pos), 0, rng) {
            board.bld_mut(pos).doomed = PENDING;
        }
        conclude(board, mechs, pos, READ.charge_rolls_before_collapse, rng);
    } else {
        bldfall6::support(board, mechs, a, false, rng);
    }
}

/// The landing of a cancelled death from above, as an ordinary jump (pp.80, 132): a roof or deck makes its support check, a civilian
/// building is destroyed. It comes after the rolls at the end of the Ranged Attack Phase, and the next phase counts damage anew: the
/// rolls for what the collapse does to the units in the hex (p.110) are made here.
pub(crate) fn landed(board: &mut Board, mechs: &mut [Mech], a: usize, rng: &mut Rng) {
    if !board.has_bld() || !mechs[a].alive {
        return;
    }
    let (pos, before) = (mechs[a].pos, mechs.to_vec());
    let fell = if board.bld(pos).class == CIVILIAN {
        bldfall6::collapse(board, mechs, pos, false, rng);
        true
    } else {
        bldfall6::support(board, mechs, a, false, rng)
    };
    if fell {
        bldfall6::roll_after(board, mechs, &before, |_| 0, rng);
    }
}

/// The pusher follows into the place its target held (p.83). BLD-C5: into a building it cannot enter, it does not; else it
/// makes the roll of a forced entry (p.133). False: no structure is involved.
pub(crate) fn follow(board: &mut Board, mechs: &mut [Mech], a: usize, held: Place, rng: &mut Rng) -> bool {
    if !board.has_bld() || board.bld(held.0).class == 0 && board.bld(mechs[a].pos).class == 0 {
        return false;
    }
    let b = board.bld(held.0);
    if held.1 == INSIDE && !may_force(&mechs[a], b.class) {
        return true;
    }
    put(&mut mechs[a], held);
    if !upper(held.1) {
        crate::ground::shoved(board, &mut mechs[a], false, false, rng);
        crate::combat::immerse(board, &mut mechs[a]);
    }
    if held.1 == INSIDE {
        // Core p.241: a superheavy fails entry automatically. Only the building rolls.
        if b.class == CIVILIAN || (mechs[a].is_superheavy() || !crate::industrial::check(board, &mut mechs[a], held.0, 1, rng))
            && bldfall6::destroy_check(b, 0, rng) {
            bldfall6::collapse(board, mechs, held.0, false, rng);
        }
    } else {
        bldfall6::support(board, mechs, a, false, rng);
    }
    true
}

// ---- displacement (pp.113-116, 131, 133-134) -------------------------------------------------

/// Where a displaced unit comes to stand: at ground level, inside if there is a building; on a deck or a wall top if it
/// comes from that level or above (BLD-C3).
pub fn arrival(board: &Board, m: &Mech, to: Coord) -> u8 {
    if !board.has_bld() {
        return GROUND;
    }
    let h = board.site(to);
    if h.bld.class == 0 {
        return GROUND;
    }
    match h.bld.kind {
        BRIDGE => crate::bldbridge6::displaced_to(h, bld6::floor(board, m), m.prone),
        WALL if bld6::floor(board, m) >= bld6::floor_at(board, to, ROOF) => ROOF,
        _ => bld6::ground_stand(h),
    }
}

/// p.133: the immediate Destroy Check of an involuntary entry. True: the unit cannot enter. A structure that gives way
/// waits for `settle` or `conclude`.
pub(crate) fn withstands(board: &mut Board, to: Coord, stand: u8, rng: &mut Rng) -> bool {
    if !board.has_bld() || stand != INSIDE {
        return false;
    }
    let b = board.bld(to);
    if b.doomed == PENDING && !bldfall6::refuses(b) {
        return false;
    }
    match bldfall6::enter(board, to, rng) {
        Entry::Free => false,
        Entry::Held => true,
        Entry::Breaks => {
            board.bld_mut(to).doomed = PENDING;
            false
        }
    }
}

fn pending(board: &Board, hex: Coord) -> bool {
    board.has_bld() && board.in_bounds(hex) && board.bld(hex).doomed == PENDING
}

/// If the forced entry of a unit into `hex` has broken the structure there, it comes down now.
pub(crate) fn settle(board: &mut Board, mechs: &mut [Mech], hex: Coord, immediate: bool, rng: &mut Rng) {
    if board.has_bld() && pending(board, hex) {
        board.bld_mut(hex).doomed = 1;
        if immediate {
            bldfall6::come_down(board, mechs, hex, rng);
        } else {
            bldfall6::collapse(board, mechs, hex, false, rng);
        }
    }
}

/// The same in an attack phase; `rolls_first` (readings C4, C4c): it waits for the rolls at the end of the phase.
pub(crate) fn conclude(board: &mut Board, mechs: &mut [Mech], hex: Coord, rolls_first: bool, rng: &mut Rng) {
    if !board.has_bld() {
        return;
    }
    if !rolls_first {
        settle(board, mechs, hex, false, rng);
    } else if pending(board, hex) {
        board.bld_mut(hex).doomed = 1;
    }
}

/// p.114: where a unit that dodges into `x` stands; `None` if no legal step leads there (E13).
pub fn dodge_stand(board: &Board, t: &Mech, x: Coord) -> Option<u8> {
    if !board.has_bld() {
        return Some(GROUND);
    }
    let (b, from) = (board.bld(x), own_stand(board, t));
    if b.class == 0 && from == GROUND {
        return Some(GROUND);
    }
    let stand = match (b.class, b.kind, from) {
        (0, ..) => GROUND,
        (_, BRIDGE, UNDER) => UNDER,
        (_, BRIDGE, _) => arrival(board, t, x),
        (_, _, ROOF | DECK) => ROOF,
        _ => INSIDE,
    };
    crossing(board, t, (t.pos, from), (x, stand)).map(|_| stand)
}

/// pp.50, 134: the same step backward, where one end has a structure.
pub fn dodges_back(board: &Board, t: &Mech, to: Place, restricted: bool) -> bool {
    bldmove6::reverse(surface(board.site(t.pos), own_stand(board, t)), surface(board.site(to.0), to.1), restricted)
}

/// p.116: the unit missed the one it fell on from level `high`: an adjacent hex as near as possible to `from`, empty ones
/// first, other than `from`; another one if a wall holds. Reading C11: on the roof of a lower building.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fall_beside(board: &mut Board, mechs: &mut [Mech], faller: usize, here: Coord, from: Coord, high: i32, immediate: bool,
    rng: &mut Rng) {
    debug_assert!(board.has_bld());
    let mut ways = bldfall6::legal_ways(board, mechs, faller, here);
    ways.retain(|&d| here.neighbor(d) != from);
    loop {
        let near: Vec<Coord> = ways.iter().map(|&d| here.neighbor(d)).filter(|&n| board.in_bounds(n)).collect();
        let Some(best) = near.iter().map(|n| n.distance(from)).min() else {
            destroy(&mut mechs[faller], !ways.is_empty());
            return;
        };
        let below = |mechs: &[Mech], n: Coord| {
            let at = (n, bldfall6::beside(board.site(n), high, mechs[faller].prone));
            (0..mechs.len()).find(|&j| j != faller && mechs[j].alive && !crate::displace::in_air(&mechs[j])
                && bld6::same_place(board, bld6::place(&mechs[j]), at))
        };
        let closest: Vec<Coord> = near.into_iter().filter(|n| n.distance(from) == best).collect();
        let empty: Vec<Coord> = closest.iter().copied().filter(|&n| below(mechs, n).is_none()).collect();
        let pool = if empty.is_empty() { closest } else { empty };
        let n = pool[rng.gen_range(pool.len())];
        if board.get(n).pit {
            return destroy(&mut mechs[faller], true);
        }
        let occupant = below(mechs, n);
        let stand = bldfall6::beside(board.site(n), high, mechs[faller].prone);
        if withstands(board, n, stand, rng) {
            ways.retain(|&d| here.neighbor(d) != n);
            continue;
        }
        if let Some(v) = occupant {
            crate::displace::domino(board, mechs, faller, v, here.direction_to(n), immediate, rng);
        }
        put(&mut mechs[faller], (n, stand));
        let levels = (high - i32::from(bld6::floor(board, &mechs[faller]))).max(0) as u8;
        apply_fall(board, &mut mechs[faller], levels, immediate, rng);
        if crate::terrain6::settle(board, mechs, faller, immediate, rng) {
            return;
        }
        bldfall6::support(board, mechs, faller, immediate, rng);
        settle(board, mechs, n, immediate, rng);
        return;
    }
}

// ---- calculator: expected points, no dice ----------------------------------------------------

/// What a blow of `points` that strikes the building of `t` is worth to its enemy.
pub fn raze_worth(board: &Board, t: &Mech, points: u32) -> f32 {
    if !board.has_bld() || crate::bldcalc6::plain() {
        return 0.0;
    }
    let b = board.bld(t.pos);
    if b.class == 0 || points < bld6::row(b.class).threshold {
        return 0.0;
    }
    p_check(b, bld6::destroy_mod(points)) * destroyed_value(board, std::slice::from_ref(t), t.pos, u8::MAX)
}

/// The physical chooser's last word: an attack on a structure beside the unit, if it is worth more than `best`.
pub fn better(board: &Board, mechs: &[Mech], i: usize, best: (PhysicalDeclaration, f32)) -> (PhysicalDeclaration, f32) {
    if !board.has_bld() || crate::bldcalc6::plain() {
        return best;
    }
    let (a, mut best) = (&mechs[i], best);
    for d in options(board, a, i) {
        let (Some(hex), Some(n)) = (d.x6().structure(a.pos), points(board, a, &d)) else { continue };
        let b = board.bld(hex);
        if b.doomed != 0 || n < bld6::row(b.class).threshold {
            continue;
        }
        let v = p_check(b, bld6::destroy_mod(n)) * destroyed_value(board, mechs, hex, a.team);
        if v > best.1 {
            best = (d, v);
        }
    }
    best
}

/// Points `m` loses, beyond the plain displacement, if it is forced one hex in direction `dir`.
pub fn displaced_loss(board: &Board, m: &Mech, dir: u8) -> f32 {
    let to = m.pos.neighbor(dir);
    if !board.has_bld() || !board.in_bounds(to) {
        return 0.0;
    }
    let stand = arrival(board, m, to);
    let b = board.bld(to);
    let mut there = *m;
    put(&mut there, (to, stand));
    let falls = 1.0 - prob_2d6(i32::from(m.piloting) + m.psr_forecast_mod());
    match stand {
        INSIDE if b.class == CIVILIAN => 0.0,
        INSIDE => {
            // Only an automatic fall precedes collapse. A pending push roll does not.
            if i32::from(bld6::floor(board, m)) - i32::from(bld6::floor(board, &there)) >= 2 { there.prone = true; }
            let hurt = collapse_loss(board, &there);
            let gives = if bldfall6::refuses(b) { 0.0 } else { p_check(b, 0) };
            let held = if b.kind == WALL || bldfall6::refuses(b) { falls * f32::from(m.fall_damage()) } else { 0.0 };
            gives * hurt + (1.0 - gives) * held
        }
        ROOF | DECK => stand_loss(board, &there),
        _ => 0.0,
    }
}

/// Expected loss of a unit that has just come onto this roof or deck.
fn stand_loss(board: &Board, m: &Mech) -> f32 {
    let b = board.bld(m.pos);
    match bldfall6::overload(b, m) {
        0 => 0.0,
        over => p_check(b, 2 * over) * collapse_loss(board, m),
    }
}

/// Expected loss of the attacker by what its place in `hex` does: `chance` that the hex makes a Destroy Check at all.
fn taking_loss(board: &Board, a: &Mech, place: Place, chance: f32) -> f32 {
    let mut there = *a;
    put(&mut there, place);
    match place.1 {
        INSIDE => chance * p_check(board.bld(place.0), 0) * collapse_loss(board, &there),
        ROOF | DECK => stand_loss(board, &there),
        _ => 0.0,
    }
}

/// What structures change in `displace::push_value`: the target's losses less the pusher's own.
pub fn push_gain(board: &Board, a: &Mech, t: &Mech) -> f32 {
    if !board.has_bld() {
        return 0.0;
    }
    let held = (t.pos, own_stand(board, t));
    let follows = held.1 != INSIDE || may_force(a, board.bld(held.0).class);
    let roll = if a.is_superheavy() { 1.0 } else { 1.0 - prob_2d6(i32::from(a.piloting) + a.psr_forecast_mod() + 1) };
    displaced_loss(board, t, a.facing) - if follows { taking_loss(board, a, held, roll) } else { 0.0 }
}

/// The same for the forecast of a charge or death from above that hits.
pub fn forecast(board: &Board, a: &Mech, t: &Mech, cand: &MoveCandidate, f: &mut crate::charge_dfa::Forecast) {
    if !board.has_bld() {
        return;
    }
    f.dealt += displaced_loss(board, t, cand.dest.direction_to(t.pos));
    f.taken_hit += taking_loss(board, a, (t.pos, own_stand(board, t)), 1.0);
}
