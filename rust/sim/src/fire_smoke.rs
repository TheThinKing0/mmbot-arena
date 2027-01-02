//! Fire and smoke (Core pp.102-103, 121, 123-124). Fires do not spread or burn out. Flamers may attack a flammable
//! hex.
use crate::combat::{weapon_to_hit_precomputed, WeaponDeclaration};
use crate::hex::{Board, Coord, Hex, FIRE_NEW, FIRE_OLD};
use crate::mech::{Mech, MoveMode};
use crate::movement::MoveCandidate;
use crate::rng::Rng;
use std::cell::RefCell;

/// Heat dealt to a hex in one phase that sets it on fire (p.123).
pub const IGNITE_HEAT: u8 = 4;
/// Heat Phase heat in a burning hex (p.102).
pub const BURN_HEAT: u8 = 5;
/// Heat per burning hex entered (p.102).
pub const ENTRY_HEAT: u8 = 2;
/// Outside heat cap per turn (p.103).
pub const OUTSIDE_CAP: u8 = 15;
/// Heat a flamer deals (p.183).
pub const FLAMER_HEAT: u8 = 2;

/// One weapon declared against a hex. `secondary`: +1 as a secondary target.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HexAttack {
    pub attacker: usize,
    pub w_idx: usize,
    pub hex: Coord,
    pub secondary: bool,
    /// The unit's declared torso twist.
    pub twist: i8,
    /// New equipment, by `x6()` and `x6_mut()`: see x6.rs.
    pub x6: crate::x6::HexAttackX6,
}
crate::x6::debug_x6!(HexAttack {
    attacker, w_idx, hex, secondary, twist,
});

thread_local! {
    /// Heat dealt to each hex in this Ranged Attack Phase.
    static PENDING: RefCell<Vec<(Coord, u8)>> = const { RefCell::new(Vec::new()) };
    /// The hex attacks of the last Ranged Attack Phase on this thread.
    static LAST: RefCell<Vec<HexAttack>> = const { RefCell::new(Vec::new()) };
}

/// Recompute what a unit sees in `h`: the mission's smoke, one level more if burning, at most heavy; none under Wind
/// (p.121).
pub fn set_haze(h: &mut Hex) {
    h.haze = if h.wind || crate::game_rules::options().wind { 0 } else { (h.smoke.max(h.smoke_iv.min(2)) + u8::from(h.fire != 0)).min(2) };
}

/// p.123: woods or jungle without a building, ice or water.
#[inline]
pub fn flammable(h: Hex) -> bool {
    h.woods > 0 && h.building_class == 0 && h.ice.is_none() && h.water == 0 && !h.swamp && !h.mud && !h.snow
}

/// Flammable, not burning, not under Rain.
#[inline]
pub fn ignitable(h: Hex) -> bool {
    flammable(h) && h.fire == 0 && !h.rain && !crate::game_rules::options().rain
}

/// `ignitable`, on its board: what grows where a structure stands burns only with the structure (p.136, Mixed Hexes).
#[inline]
pub fn lightable(board: &Board, c: Coord) -> bool {
    ignitable(board.get(c)) && !crate::bldburn6::owns_hex(board, c)
}

/// True when some hex burns.
pub fn any_fire(board: &Board) -> bool {
    board.hexes.iter().any(|h| h.fire != 0)
}

/// True when some hex burns or holds magma.
fn any_heat(board: &Board) -> bool {
    board.hexes.iter().any(|h| h.fire != 0 || h.magma != 0)
}

/// Heat Phase heat of a fire in `h` (p.102). With the option `fire_now` a fire lit this turn heats too (p.136).
#[inline]
pub fn burn_heat(h: Hex) -> u8 {
    match h.fire {
        FIRE_OLD => BURN_HEAT,
        FIRE_NEW if crate::game_rules::options().fire_now => BURN_HEAT,
        _ => 0,
    }
}

/// `burn_heat` of a hex of the board: a structure heats its hex in the turn it catches fire (p.136).
#[inline]
pub fn burn_heat_at(board: &Board, c: Coord) -> u8 {
    let h = board.get(c);
    if h.fire == FIRE_NEW && crate::bldburn6::burns_at_once(board, c) { BURN_HEAT } else { burn_heat(h) }
}

/// Burning hexes `mv` enters: every ground step, or a jump's landing hex. The start hex does not count.
pub fn entered(board: &Board, mech: &Mech, mv: &MoveCandidate) -> u8 {
    // a walk-on move enters its entry hex too
    if let Some((u, e)) = crate::map_entry::at_origin(board, mech, mv) {
        if mv.mode == MoveMode::Jump {
            return u8::from(board.get(mv.dest).fire != 0); // a jump-on enters its landing hex only
        }
        return u8::from(board.get(e).fire != 0) + entered(board, &u, mv);
    }
    match mv.mode {
        // a jump in place lands in its own burning hex
        MoveMode::Jump => u8::from((mv.dest != mech.pos || crate::game_rules::on(crate::game_rules::PLAYER_CHOICES)) && board.get(mv.dest).fire != 0),
        MoveMode::Walk | MoveMode::Run => mv
            .run_path
            .steps(mech.pos, mech.facing, mv.attempt_stand)
            .filter(|&(next, ..)| board.in_bounds(next) && board.get(next).fire != 0)
            .count() as u8,
        MoveMode::Stationary => 0,
    }
}

/// Fire heat of a menu entry, added to `MoveCandidate::heat`: 2 per burning hex entered, 5 for ending in one that
/// heats this turn.
pub fn extra(board: &Board, mech: &Mech, mv: &MoveCandidate) -> u8 {
    if crate::armour6::fireproof(mech) {
        return 0;
    }
    (ENTRY_HEAT * entered(board, mech, mv) + burn_heat_at(board, mv.dest))
        .min(outside_room(mech).saturating_sub(mech.outside_heat))
        + crate::ground::heat_left(board, mech, None, mv, u8::MAX) + crate::ground::magma_heat(board, mech, mv.dest)
}

/// Add each entry's fire heat to its heat.
pub fn price_menu(board: &Board, mech: &Mech, out: &mut [MoveCandidate]) {
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) || !any_heat(board) {
        return;
    }
    for c in out.iter_mut() {
        c.heat = c.heat.saturating_add(extra(board, mech, c));
    }
}

/// After a move, take the menu's fire heat off the movement heat and book the burning hexes entered as outside heat.
pub fn settle_move(board: &Board, before: &Mech, after: &mut Mech, mv: &MoveCandidate, paid: u8) {
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) || !any_heat(board) {
        return;
    }
    after.movement_heat = after.movement_heat.saturating_sub(extra(board, before, mv));
    if crate::armour6::fireproof(before) {
        return;
    }
    let n = match mv.mode {
        MoveMode::Jump => u8::from(after.pos == mv.dest && entered(board, before, mv) > 0),
        MoveMode::Walk | MoveMode::Run => {
            let mut n = 0u8;
            let mut last = None;
            for (next, _, _, spent) in mv.run_path.steps(before.pos, before.facing, mv.attempt_stand) {
                if spent >= paid {
                    break;
                }
                last = Some(next);
                if board.in_bounds(next) && board.get(next).fire != 0 {
                    n += 1;
                }
            }
            // a failed climb pays the step but stays below (Core p.46)
            if let Some(l) = last {
                if l != after.pos && board.get(l).fire != 0 && n > 0 {
                    n -= 1;
                }
            }
            n
        }
        MoveMode::Stationary => 0,
    };
    if n > 0 {
        crate::game_rules::count(crate::game_rules::C_FIRE_HEAT);
    }
    after.outside_heat = after.outside_heat.saturating_add(ENTRY_HEAT * n);
    after.magma_heat = after.magma_heat.saturating_add(crate::ground::heat_left(board, before, after.sunk, mv, paid));
}

/// Outside heat of the turn as it stands, capped at 15, plus the heat of magma, which is not (Core pp.102-103), and
/// whether a fire burns underfoot. Consumes no counter.
pub(crate) fn outside(board: &Board, mech: &Mech) -> (i16, bool) {
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) {
        return (0, false);
    }
    let (capped, magma, burn) = outside_parts(board, mech);
    (i16::from(capped) + i16::from(magma), burn > 0)
}

/// What the Heat Phase will add if nothing more comes.
pub fn outside_due(board: &Board, mech: &Mech) -> i16 { outside(board, mech).0 }

/// Heat subject to the outside cap, magma heat and the fire underfoot.
pub(crate) fn outside_parts(board: &Board, mech: &Mech) -> (u8, u8, u8) {
    // Heat-dissipating armour keeps out the heat of fire and of magma (p.202).
    let (burn, magma) = if crate::armour6::fireproof(mech) { (0, 0) } else {
        (burn_heat_at(board, mech.pos), mech.magma_heat.saturating_add(crate::ground::magma_heat(board, mech, mech.pos)))
    };
    let total = mech.outside_heat.saturating_add(burn);
    // Core pp.103, 121. Climate is already in cooling6::balance and base_cooling.
    (total.min(outside_room(mech)), magma, burn)
}

pub(crate) fn outside_room(mech: &Mech) -> u8 {
    OUTSIDE_CAP.saturating_sub(2 * mech.weather.extreme.max(0) as u8)
}

/// `outside` in the Heat Phase; clears the counts.
pub fn heat_phase_outside(board: &Board, mech: &mut Mech) -> i16 {
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) {
        return 0;
    }
    let (heat, burning) = outside(board, mech);
    if burning {
        crate::game_rules::count(crate::game_rules::C_FIRE_HEAT);
    }
    (mech.magma_heat, mech.outside_heat) = (0, 0);
    heat
}

/// Target number of `att`'s weapon `w_idx` against `hex` (Core pp.63-65, 123): immobile target -4, no terrain of the
/// target hex, `secondary` +1. None if it cannot fire at it.
pub fn hex_to_hit_in(board: &Board, units: &[Mech], att: &Mech, w_idx: usize, hex: Coord, twist: i8, secondary: bool) -> Option<i32> {
    hex_tn(board,units,att,w_idx,hex,twist,secondary,None)
}

fn equipment_sight(board: &Board, units: &[Mech], att: &Mech, w_idx: usize, hex: Coord, twist: i8,
    secondary: bool, spotter: Option<(&Mech, Option<i32>)>) -> Option<i32> {
    if !board.in_bounds(hex) || hex == att.pos {
        return None;
    }
    // A water hex is attacked at its surface, as MegaMek's hex targets are; nothing can burn there (p.123).
    // A weapon under water attacks the hex under water (Core pp.62, 127).
    let below = board.switches.on(crate::equipment_switches::HEX_SHOTS) && crate::combat::is_location_submerged(board, att, att.weapons[w_idx].loc as usize);
    if board.get(hex).water > 0 && !below {
        let mut dry = board.clone();
        dry.get_mut(hex).water = 0;
        return equipment_sight(&dry, units, att, w_idx, hex, twist, secondary, spotter);
    }
    let los = crate::los::place_los(board, crate::bld6::place(att), att.prone, (hex, crate::bld6::GROUND), true);
    if !los.has_los && spotter.is_none() { return None; }
    // The hex stands in as a unit of its own, so that nothing of the shooter counts for the target (pp.63-65).
    let mut t = Mech::new_empty(0, 1 - att.team.min(1), 0, "hex", 20, 0, false, crate::mech::EngineType::Standard, false, 0, 0, 0, [0; 11], [true; 2], [true; 2]);
    t.pos = hex;
    t.shutdown = true; // immobile: -4
    let indirect = if let Some((eye, cost)) = spotter {
        if los.has_los || !crate::fire6::may_fire_indirectly(att, w_idx) || eye.id == att.id || eye.team != att.team
            || eye.ally && !att.ally || !eye.alive || eye.walk_on != 0 || eye.shutdown || eye.pilot_unconscious
            || eye.charge.is_some() || eye.tagged.is_some() || crate::narc6::carries(eye, crate::narc6::HAYWIRE) { return None; }
        let sight = hex_sight(board, eye, hex);
        if !sight.has_los { return None; }
        Some(cost.unwrap_or_else(|| eye.spotter_move_mod() + sight.modifier
            - i32::from(sight.target_woods) - i32::from(sight.partial_cover)
            - crate::probe::spotter_relief(board, att, eye, &t))
            - i32::from(board.get(hex).shelter(false)))
    } else { None };
    let flat = crate::los::LosResult {
        modifier: los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover),
        target_woods: 0,
        partial_cover: false,
        ..los
    };
    let mut flags = crate::ecm6::own(att);
    if indirect.is_none() && board.switches.on(crate::equipment_switches::C3) && crate::c3net6::linked(att) {
        t.id = u8::MAX;
        t.prone = true;
        flags.0 |= crate::c3net6::sightings(board, units, att, &t);
        t.prone = false;
    }
    weapon_to_hit_precomputed(board, att, &t, w_idx, twist, secondary, flat, indirect, flags).map(|(tn, ..)| tn)
}

/// A hex or a structure stands in as a unit of its own, so that nothing of the shooter counts for the target (pp.63-65).
pub(crate) fn stand_in(att: &Mech, hex: Coord) -> Mech {
    let mut t = Mech::new_empty(0, 1 - att.team.min(1), 0, "hex", 20, 0, false, crate::mech::EngineType::Standard, false, 0, 0, 0, [0; 11], [true; 2], [true; 2]);
    t.pos = hex;
    t.shutdown = true; // immobile: -4
    t
}

/// Authority entry point for a declaration against an uncontrolled hex.
/// The choice is made before the indirect/direct veto. A second mount,
/// a repeat query or a later spot order reads the same side (Core p.56).
pub fn declare_hex(board:&mut Board, units:&[Mech], declarations:&[WeaponDeclaration],
                   prior:&[HexAttack], orders:&[crate::target6::SpotOrder], h:&mut HexAttack,
                   rng:&mut Rng) -> Result<i32,&'static str> {
    let a=units.get(h.attacker).ok_or("unknown gunner")?;
    if !board.in_bounds(h.hex) || h.w_idx>=a.num_weapons as usize {return Err("invalid hex or mount");}
    let mut rows=prior.to_vec();
    if rows.iter().any(|r|r.attacker==h.attacker && r.w_idx==h.w_idx) {return Err("repeated mount");}
    if crate::area6::armed(a) {
        board.prepare_hex(units,h,rng)?;
        // Core pp.62, 70. A standalone order can already supply the observer.
        // With several observers the shooter still names one explicitly.
        if h.x6().spotter == 0 && h.x6().kind == crate::bldfire6::AT_GROUND
            && crate::area6::cannon(a.weapons[h.w_idx].wtype) && !hex_sight(board,a,h.hex).has_los {
            let mut eyes=orders.iter().filter(|&&(s,t)| t==h.target() && units.get(s).is_some_and(|m| m.team==a.team));
            if let (Some(&(s,_)),None)=(eyes.next(),eyes.next()) {
                h.x6_mut().spotter=s as u8+1;
                board.prepare_hex(units,h,rng)?;
            }
        }
    }
    rows.push(*h);
    if !crate::target6::representable(&rows) {return Err("conflicting hex spotters");}
    let p=crate::spotter_plan::plan_with_hex(board,units,declarations,&rows,orders);
    planned_in(board,units,a,h,Some(&p)).ok_or("illegal hex attack or missing spotter")
}

/// Read-only query. Use declare_hex for the first query of a divided
/// cannon line. A forecast without the turn's side may use a result only
/// when both alternatives agree. A cannon never gets the immobile -4.
pub fn hex_to_hit(board: &Board, att: &Mech, w_idx: usize, hex: Coord, twist: i8, secondary: bool) -> Option<i32> {
    hex_tn(board,&[],att,w_idx,hex,twist,secondary,None)
}

pub(crate) fn hex_sight(board: &Board, m: &Mech, at: Coord) -> crate::los::LosResult {
    if board.get(at).water != 0 {
        let mut surface = board.clone();
        surface.get_mut(at).water = 0;
        crate::los::anonymous(&surface,m,at,board.hex_side(m,at))
    } else { crate::los::anonymous(board,m,at,board.hex_side(m,at)) }
}

pub(crate) fn line_known(board:&Board,m:&Mech,at:Coord)->bool {
    board.hex_side(m,at)!=0 || !crate::target6::split(board,m.pos,at)
        || crate::los::anonymous(board,m,at,1)==crate::los::anonymous(board,m,at,2)
}

pub(crate) fn hex_target(board:&Board,att:&Mech, hex:Coord) -> Mech {
    let mut t = stand_in(att, hex);
    if board.hex_side(att,hex)!=0 {t.id=att.id;} // Probe relief on the chosen line.
    t
}

/// Called by both public validation and committed resolution. Missing or
/// ineligible bindings never become automatic choices (Core pp.62,70).
pub fn planned_hex(board:&Board, att:&Mech, h:&HexAttack, p:Option<&crate::combat::SpotPlan>) -> Option<i32> {
    planned_with(&[], board,att,h,p)
}

pub(crate) fn planned_with(units:&[Mech], board:&Board, att:&Mech, h:&HexAttack, p:Option<&crate::combat::SpotPlan>) -> Option<i32> {
    if h.x6().saturation {
        // The hex stand-in is immobile. Apollo saturation never gets that -4 (E31).
        if !crate::area6::apollo(att,h.w_idx) { return None; }
        return hex_tn(board,units,att,h.w_idx,h.hex,h.twist,h.secondary,None)
            .map(|tn| tn + 4 + p.map_or(0, |p| hex_spot_penalty(att,h.attacker,p)));
    }
    if h.x6().kind != crate::bldfire6::AT_GROUND || board.has_bld() && crate::bldburn6::owns_hex(board, h.hex) {
        // A structure: its number has what its spotter adds and the level of a Bombast laser in it.
        return crate::bldfire6::attack_in(units,board,att,h).map(|tn| tn + p.map_or(0, |p| hex_spot_penalty(att,h.attacker,p)));
    }
    let cost = if h.x6().spotter == 0 { None } else {
        Some(p?.bindings.iter().find(|(binding,_)| Some(*binding) == h.binding())?.1)
    };
    let tn = hex_tn(board,units,att,h.w_idx,h.hex,h.twist,h.secondary,cost)?;
    Some(tn + p.map_or(0, |p| hex_spot_penalty(att,h.attacker,p)))
}

fn hex_tn(board:&Board,units:&[Mech],att:&Mech,w_idx:usize,hex:Coord,twist:i8,secondary:bool,spot:Option<i32>) -> Option<i32> {
    if att.weapons[w_idx].wtype == crate::mech::WeaponType::MekTaser { return None; }
    // A hex order does not request a turret turn.
    if crate::mek_turrets::mounted(att, w_idx)
        && !crate::mek_turrets::in_current_arc(att, w_idx, twist, hex) { return None; }
    if !crate::area6::armed(att) {
        return equipment_sight(board,units,att,w_idx,hex,twist,secondary,None);
    }
    if !board.in_bounds(hex) || hex == att.pos {
        return None;
    }
    // A water hex is attacked at its surface, as MegaMek's hex targets are; nothing can burn there (p.123).
    // A weapon under water attacks the hex under water (Core pp.62, 127).
    let below = board.switches.on(crate::equipment_switches::HEX_SHOTS) && crate::combat::is_location_submerged(board, att, att.weapons[w_idx].loc as usize);
    if board.get(hex).water > 0 && !below {
        let mut dry = board.clone();
        dry.get_mut(hex).water = 0;
        return hex_tn(&dry, units, att, w_idx, hex, twist, secondary, spot);
    }
    if crate::area6::armed(att)
        && !line_known(board,att,hex) {return None;}
    let los = hex_sight(board,att,hex);
    if los.has_los == spot.is_some() { return None; }
    let t = hex_target(board,att,hex);
    // The unit calculator adds the occupant's terrain for indirect fire.
    // A hex itself has no such modifier or probe relief (pp.63-65).
    let spot = spot.map(|cost| cost - i32::from(board.get(hex).shelter(false))
        + crate::probe::relief(board,att,&t,&los,true));
    let flat = crate::los::LosResult {
        modifier: los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover),
        target_woods: 0,
        partial_cover: false,
        ..los
    };
    let mut pair = crate::ecm6::own(att);
    if spot.is_none() && board.switches.on(crate::equipment_switches::C3) && crate::c3net6::linked(att) {
        let mut eye_target = t;
        eye_target.id = u8::MAX;
        eye_target.prone = true;
        pair.0 |= crate::c3net6::sightings(board, units, att, &eye_target);
    }
    let attack = || weapon_to_hit_precomputed(board, att, &t, w_idx, twist, secondary, flat, spot, pair)
        .map(|(tn, ..)| tn);
    // A declared cannon shot still needs its margin on an automatic miss (pp.72, 183).
    if crate::area6::cannon(att.weapons[w_idx].wtype) { crate::attack_rules::uncapped(attack) } else { attack() }
}

#[inline]
fn p2d6(tn: i32) -> f32 {
    const AT_LEAST: [f32; 13] = [36.0, 36.0, 36.0, 35.0, 33.0, 30.0, 26.0, 21.0, 15.0, 10.0, 6.0, 3.0, 1.0];
    if tn <= 2 { 1.0 } else if tn > 12 { 0.0 } else { AT_LEAST[tn as usize] / 36.0 }
}

/// Chance that hits of `ps` (chance, heat) reach 4 heat.
fn p_ignite(ps: &[(f32, u8)]) -> f32 {
    let mut at = [1.0f32, 0.0, 0.0, 0.0];
    for &(p, heat) in ps.iter().filter(|x| x.1 > 0) {
        for h in (0..4usize).rev() {
            let from = h.checked_sub(heat.into()).map_or(0.0, |f| at[f]);
            at[h] = at[h] * (1.0 - p) + from * p;
        }
    }
    (1.0 - at[0] - at[1] - at[2] - at[3]).max(0.0)
}

/// (chance, heat) of an attack at a hex that hits with chance `p`.
fn lights(p: f32, w: crate::mech::WeaponType) -> (f32, u8) {
    let (heat, dice) = crate::special6::ignition(&w.spec());
    (p * dice, heat)
}

/// A weapon that lights a hex with one hit counts as two flamers.
fn igniter(w: crate::mech::WeaponType) -> u8 {
    if crate::special6::ignition(&w.spec()).0 >= IGNITE_HEAT { 2 } else { 1 }
}

/// The unit has a round for each of the weapons `hex` that `d` would turn on a hex, beside those of its other shots.
fn supplied(m: &Mech, d: &WeaponDeclaration, hex: u32) -> bool {
    let draws = |w: usize| crate::table6::draws_ammo(m, w);
    (0..m.num_weapons as usize).filter(|&w| hex >> w & 1 == 1 && draws(w)).all(|w| {
        let kind = crate::table6::ammo_type(m, w);
        let fired = d.weapon_mask | d.secondary_weapon_mask | hex;
        let asked: u32 = (0..m.num_weapons as usize)
            .filter(|&k| fired >> k & 1 == 1 && draws(k) && crate::table6::ammo_type(m, k) == kind)
            .map(|k| if hex >> k & 1 == 1 { 1 } else { u32::from(crate::ac6::shots(m, k, d)) })
            .sum();
        asked <= u32::from(m.ammo_for(kind))
    })
}

pub(crate) fn stay_turns(e: &Mech) -> f32 {
    if e.is_immobile() { 3.0 } else if e.prone { 1.0 } else { 0.25 }
}

/// For each side, at most one enemy-occupied flammable hex its flamers attack, when that is worth more than what they
/// give up. Returns the declarations without the chosen flamers, and the hex attacks. Not offered to prone attackers
/// or units with a secondary target.
pub fn plan(board:&Board, mechs:&[Mech], decls:&[WeaponDeclaration])
    -> Option<(Vec<WeaponDeclaration>, Vec<HexAttack>)> {
    if crate::phase_history::active(crate::phase_history::history_off().expect("invalid BOT_HISTORY_OFF")) {
        plan_fixed(board,mechs,decls,&[],&[])
    } else {plan_simultaneous(board,mechs,decls)}
}

pub(crate) fn plan_simultaneous(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration]) -> Option<(Vec<WeaponDeclaration>, Vec<HexAttack>)> {
    let mut n = [0u8; 2];
    for m in mechs.iter().filter(|m| m.alive && !m.prone && m.team < 2) {
        for w in 0..m.num_weapons as usize {
            if crate::special6::igniter(board.switches, m.weapons[w].wtype) && m.weapon_ready(w) {
                n[m.team as usize] = n[m.team as usize].saturating_add(igniter(m.weapons[w].wtype));
            }
        }
    }
    if !(0..2).any(|s| n[s] >= 2 && mechs.iter().any(|e| e.alive && e.team as usize != s && board.in_bounds(e.pos)
        && lightable(board, e.pos))) {
        return None;
    }
    let mut out = decls.to_vec();
    let mut attacks = Vec::new();
    for side in 0..2u8 {
        let flamers: Vec<(usize, usize)> = out
            .iter()
            .enumerate()
            .filter(|(_, d)| mechs.get(d.attacker_idx).is_some_and(|m| m.alive && m.team == side && !m.prone))
            .flat_map(|(di, d)| {
                let m = &mechs[d.attacker_idx];
                (0..m.num_weapons as usize)
                    .filter(move |&w| crate::special6::igniter(board.switches, m.weapons[w].wtype) && m.weapon_ready(w))
                    .map(move |w| (di, w))
            })
            .collect();
        let one = flamers.iter().any(|&(di, w)| igniter(mechs[out[di].attacker_idx].weapons[w].wtype) == 2);
        if flamers.len() < 2 && !one {
            continue;
        }
        let mut best: Option<(f32, Coord, Vec<(usize, usize, bool)>)> = None;
        for e in mechs.iter().filter(|e| e.alive && e.team != side) {
            let h = e.pos;
            if !lightable(board, h) || mechs.iter().any(|f| f.alive && f.team == side && f.pos == h) {
                continue;
            }
            let gain: f32 = mechs
                .iter()
                .filter(|o| o.alive && o.team != side && o.pos == h)
                .map(|o| f32::from(BURN_HEAT) * stay_turns(o))
                .sum();
            // (p, cost, decl index, weapon, secondary) per eligible flamer
            let mut cand: Vec<(f32, f32, usize, usize, bool)> = Vec::new();
            for &(di, w) in &flamers {
                let d = out[di];
                let a = &mechs[d.attacker_idx];
                if a.pos.distance(h) > a.weapons[w].wtype.spec().long_range {
                    continue;
                }
                let bit = 1u32 << w;
                let sec_mask = d.secondary_weapon_mask & !d.weapon_mask;
                if d.secondary_target_idx.is_some_and(|s| s != d.target_idx) && sec_mask != 0 {
                    continue;
                }
                let others = (d.weapon_mask | sec_mask) & !bit;
                let twist = d.posture();
                let secondary = if others != 0 {
                    let hex_front = crate::mek_turrets::front(a, &d, h);
                    let tgt_front = mechs.get(d.target_idx).is_some_and(|t| crate::mek_turrets::front(a, &d, t.pos));
                    if hex_front && !tgt_front {
                        continue;
                    }
                    !hex_front
                } else {
                    false
                };
                let Some(tn) = hex_to_hit_in(board, mechs, a, w, h, twist, secondary) else { continue };
                let p = p2d6(tn);
                let cost = if d.weapon_mask & bit != 0 {
                    let t = &mechs[d.target_idx];
                    let pt = crate::combat::direct_in(board, mechs, a, t, w, twist, false)
                        .map_or(0.0, |(tn, ..)| p2d6(tn));
                    if t.alive { pt * crate::special6::hit_worth(&a.weapons[w].wtype.spec()) } else { 0.0 }
                } else {
                    f32::from(a.weapons[w].wtype.spec().heat) * 0.5
                };
                cand.push((p, cost, di, w, secondary));
            }
            if cand.len() < 2 && !one {
                continue;
            }
            cand.sort_by(|x, y| (y.0 - y.1 * 0.1).total_cmp(&(x.0 - x.1 * 0.1)));
            for k in if one { 1 } else { 2 }..=cand.len() {
                let hex_of = |di: usize| cand[..k].iter().filter(|c| c.2 == di).fold(0u32, |b, c| b | 1 << c.3);
                if cand[..k].iter().any(|c| !supplied(&mechs[out[c.2].attacker_idx], &out[c.2], hex_of(c.2))) {
                    continue;
                }
                let ps: Vec<(f32, u8)> = cand[..k].iter().map(|c| lights(c.0, mechs[out[c.2].attacker_idx].weapons[c.3].wtype)).collect();
                let v = p_ignite(&ps) * gain - cand[..k].iter().map(|c| c.1).sum::<f32>();
                if v > 0.0 && best.as_ref().map_or(true, |b| v > b.0) {
                    best = Some((v, h, cand[..k].iter().map(|c| (c.2, c.3, c.4)).collect()));
                }
            }
        }
        if let Some((_, h, used)) = best {
            for (di, w, secondary) in used {
                let d = &mut out[di];
                let bit = 1u32 << w;
                d.weapon_mask &= !bit;
                d.secondary_weapon_mask &= !bit;
                attacks.push(HexAttack { attacker: d.attacker_idx, w_idx: w, hex: h, secondary, twist: d.posture(),
                    x6: crate::x6::HexAttackX6 { ignite:crate::area6::armed(&mechs[d.attacker_idx]), ..Default::default() } });
            }
        }
    }
    if attacks.is_empty() { None } else { Some((out, attacks)) }
}

/// In alternating play, decls holds only the open part of one side's plan. Score only the extra chance of ignition
/// from new attacks.
pub(crate) fn plan_fixed(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration], fixed: &[HexAttack], previous:&[WeaponDeclaration])
    -> Option<(Vec<WeaponDeclaration>, Vec<HexAttack>)> {
    let mut n = [0u8; 2];
    for m in mechs.iter().filter(|m| m.alive && !m.prone && m.team < 2) {
        for w in 0..m.num_weapons as usize {
            if crate::special6::igniter(board.switches, m.weapons[w].wtype) && m.weapon_ready(w) {
                n[m.team as usize] = n[m.team as usize].saturating_add(igniter(m.weapons[w].wtype));
            }
        }
    }
    if !(0..2).any(|s| n[s] >= 2 && mechs.iter().any(|e| e.alive && e.team as usize != s && board.in_bounds(e.pos)
        && lightable(board, e.pos))) {
        return None;
    }
    // Only an earlier commitment can bind the actor as a spotter.
    let orders=if previous.is_empty() {vec![]} else {crate::alternating_turns::spot_orders()};
    let spots=crate::spotter_plan::plan_with_hex(board,mechs,previous,fixed,&orders);
    let mut out = decls.to_vec();
    let mut attacks = Vec::new();
    for side in 0..2u8 {
        let flamers: Vec<(usize, usize)> = out
            .iter()
            .enumerate()
            .filter(|(_, d)| mechs.get(d.attacker_idx).is_some_and(|m| m.alive && m.team == side && !m.prone))
            .flat_map(|(di, d)| {
                let m = &mechs[d.attacker_idx];
                (0..m.num_weapons as usize)
                    .filter(move |&w| crate::special6::igniter(board.switches, m.weapons[w].wtype) && m.weapon_ready(w))
                    .map(move |w| (di, w))
            })
            .collect();
        let prior: Vec<_> = fixed.iter()
            .filter(|a| mechs[a.attacker].team == side)
            // A shot for heat or ammunition (`heat6`) lights nothing.
            .filter(|a| crate::special6::igniter(board.switches, mechs[a.attacker].weapons[a.w_idx].wtype)).collect();
        let one = flamers.iter().any(|&(di, w)| igniter(mechs[out[di].attacker_idx].weapons[w].wtype) == 2);
        let needed = if one { 1 } else { 2usize.saturating_sub(prior.len()).max(1) };
        if flamers.len() < needed {
            continue;
        }
        let mut best: Option<(f32, Coord, Vec<(usize, usize, bool)>)> = None;
        for e in mechs.iter().filter(|e| e.alive && e.team != side) {
            let h = e.pos;
            if prior.iter().any(|a| a.hex != h) {
                continue; // at most one hex per side
            }
            if !lightable(board, h) || mechs.iter().any(|f| f.alive && f.team == side && f.pos == h) {
                continue;
            }
            let gain: f32 = mechs
                .iter()
                .filter(|o| o.alive && o.team != side && o.pos == h)
                .map(|o| f32::from(BURN_HEAT) * stay_turns(o))
                .sum();
            // (ranking probability, cost, declaration index, weapon) per eligible flamer
            let mut cand: Vec<(f32, f32, usize, usize)> = Vec::new();
            for &(di, w) in &flamers {
                let d = out[di];
                let a = &mechs[d.attacker_idx];
                if a.pos.distance(h) > a.weapons[w].wtype.spec().long_range {
                    continue;
                }
                let bit = 1u32 << w;
                let sec_mask = d.secondary_weapon_mask & !d.weapon_mask;
                if d.secondary_target_idx.is_some_and(|s| s != d.target_idx) && sec_mask != 0 {
                    continue;
                }
                let twist = d.posture();
                let Some(tn) = hex_to_hit_in(board, mechs, a, w, h, twist, false) else { continue };
                // A second flamer can remove the last unit shot, so keep candidates whose secondary target number
                // exceeds 12.
                let split = (d.weapon_mask | sec_mask) & !bit != 0;
                let p = p2d6(tn + i32::from(split) + hex_spot_penalty(a, d.attacker_idx, &spots));
                let cost = if d.weapon_mask & bit != 0 {
                    let t = &mechs[d.target_idx];
                    let pt = crate::combat::direct_in(board, mechs, a, t, w, twist, false)
                        .map_or(0.0, |(tn, ..)| p2d6(tn + hex_spot_penalty(a,d.attacker_idx,&spots)));
                    if t.alive { pt * crate::special6::hit_worth(&a.weapons[w].wtype.spec()) } else { 0.0 }
                } else {
                    f32::from(a.weapons[w].wtype.spec().heat) * 0.5
                };
                cand.push((p, cost, di, w));
            }
            if cand.len() < needed {
                continue;
            }
            cand.sort_by(|x, y| (y.0 - y.1 * 0.1).total_cmp(&(x.0 - x.1 * 0.1)));
            let paid: Vec<_> = prior.iter().map(|a|
                lights(hex_to_hit_in(board, mechs, &mechs[a.attacker], a.w_idx, h, a.twist, a.secondary)
                    .map_or(0.0, |tn| p2d6(tn+hex_spot_penalty(&mechs[a.attacker],a.attacker,&spots))),
                 mechs[a.attacker].weapons[a.w_idx].wtype)).collect();
            let base = p_ignite(&paid);
            let mut remaining: Vec<u32> = out.iter()
                .map(|d| d.weapon_mask | d.secondary_weapon_mask).collect();
            'subset: for k in 1..=cand.len() {
                let (_, _, di, w) = cand[k-1];
                remaining[di] &= !(1u32 << w);
                if k < needed { continue; }
                let mut used = Vec::with_capacity(k);
                let mut ps = paid.clone();
                for &(_, _, di, w) in &cand[..k] {
                    let d = &out[di];
                    let a = &mechs[d.attacker_idx];
                    // Ordered by actor, unit before hex. The first target in the front arc is primary, otherwise the
                    // first target.
                    let secondary = remaining[di] != 0;
                    if secondary {
                        let front = |pos| crate::mek_turrets::front(a, d, pos);
                        if front(h) && !front(mechs[d.target_idx].pos) { continue 'subset; }
                    }
                    let Some(tn) = hex_to_hit_in(board, mechs, a, w, h, d.posture(), secondary)
                        else { continue 'subset };
                    let effective=tn + hex_spot_penalty(a,d.attacker_idx,&spots);
                    if effective>12 {continue 'subset;}
                    ps.push(lights(p2d6(effective), a.weapons[w].wtype));
                    used.push((di, w, secondary));
                }
                let hex_of = |di: usize| used.iter().filter(|u| u.0 == di).fold(0u32, |b, u| b | 1 << u.1);
                if used.iter().any(|u| !supplied(&mechs[out[u.0].attacker_idx], &out[u.0], hex_of(u.0))) {
                    continue;
                }
                // Price the spotter penalty only when diverting a unit that would not otherwise fire at a unit.
                let mut penalty=0.0;
                if !previous.is_empty() {
                    let mut new=Vec::new();
                    for &(di,w,secondary) in &used {
                        let d=&out[di];
                        if (d.weapon_mask|d.secondary_weapon_mask)==0 && spots.spots[d.attacker_idx].is_some() {
                            new.push(HexAttack{attacker:d.attacker_idx,w_idx:w,hex:h,secondary,twist:d.posture(), x6: Default::default()});
                        }
                    }
                    if !new.is_empty() {
                        let mut all=fixed.to_vec(); all.extend(new);
                        penalty=crate::spotter_plan::value_with_hex(board,mechs,previous,fixed,&orders)
                                -crate::spotter_plan::value_with_hex(board,mechs,previous,&all,&orders);
                    }
                }
                let v = (p_ignite(&ps) - base) * gain - penalty - cand[..k].iter().map(|c| c.1).sum::<f32>();
                if v > 0.0 && best.as_ref().map_or(true, |b| v > b.0) {
                    best = Some((v, h, used));
                }
            }
        }
        if let Some((_, h, used)) = best {
            for (di, w, secondary) in used {
                let d = &mut out[di];
                let bit = 1u32 << w;
                d.weapon_mask &= !bit;
                d.secondary_weapon_mask &= !bit;
                attacks.push(HexAttack { attacker: d.attacker_idx, w_idx: w, hex: h, secondary, twist: d.posture(),
                    x6: crate::x6::HexAttackX6 { ignite:crate::area6::armed(&mechs[d.attacker_idx]), ..Default::default() } });
            }
        }
    }
    if attacks.is_empty() { None } else { Some((out, attacks)) }
}

/// Turns `e` is expected to stay where it is.
pub(crate) fn expected_stay(e: &Mech) -> f32 {
    stay_turns(e)
}

/// Clear the phase's hex totals.
pub fn begin_phase() {
    begin_on(true);
}

pub(crate) fn begin_on(structures: bool) {
    if structures { crate::bldburn6::swap(vec![]); }
    PENDING.with(|p| p.borrow_mut().clear());
    crate::munition6::clear_hexes();
    LAST.with(|p| p.borrow_mut().clear());
}

/// Check the declared bin against a hex, including Thunder (Core p.193).
pub(crate) fn planned_in(board:&Board, units:&[Mech], att:&Mech, h:&HexAttack, plan:Option<&crate::combat::SpotPlan>) -> Option<i32> {
    if !crate::mines6::order(att,h) {
        if !crate::c3net6::linked(att) || h.x6.kind != 0 || crate::area6::armed(att) || board.has_bld() && crate::bldburn6::owns_hex(board,h.hex) {
            return planned_with(units,board,att,h,plan);
        }
    } else if h.x6.kind != 0 || h.x6.ignite { return None; }
    // Core p.70. A quiet spotter does not pay for firing. The binding
    // already includes this modifier if the spotter actually fired.
    let cost = if let Some(binding) = h.binding() {
        Some(plan?.bindings.iter().find(|(k,_)| *k == binding)?.1)
    } else { None };
    let mut tn = declared_with_cost(board,units,att,h,cost)?;
    if h.x6().saturation {
        if !crate::area6::apollo(att, h.w_idx) { return None; }
        tn += 4; // E31 also applies to a linked shooter.
    }
    Some(tn + plan.map_or(0, |p| hex_spot_penalty(att,h.attacker,p)))
}

pub fn declared_to_hit(board: &Board, units: &[Mech], att: &Mech, a: &HexAttack) -> Option<i32> {
    declared_with_cost(board, units, att, a, None)
}

fn declared_with_cost(board: &Board, units: &[Mech], att: &Mech, a: &HexAttack, cost: Option<i32>) -> Option<i32> {
    let kind = crate::mines6::kind(att, a);
    let thunder = kind.thunder();
    if (thunder || a.x6.clear_mines) && (!board.switches.on(crate::equipment_switches::MINES)
        || a.x6.clear_mines && !crate::mines6::can_clear(att.weapons[a.w_idx].wtype, kind)) { return None; }
    // A Thunder shot uses the plain launcher's range, arc and immobile hex (-4).
    // Only the temporary sighting copy may pass the unit-target calculator.
    let mut sight;
    let aim = if thunder || a.x6.bin != 0 {
        sight = crate::fire6::with_munition(att, a.w_idx, kind);
        if thunder {
            if crate::mines6::launcher(att.weapons[a.w_idx].wtype).is_none() { return None; }
            for bin in &mut sight.ammo {
                if bin.munition == kind { bin.munition = crate::mech::Munition::Standard; }
            }
        }
        &sight
    } else { att };
    let eye = if a.x6.spotter == 0 { None } else {
        if !thunder && !a.x6.clear_mines { return None; }
        Some((units.get(usize::from(a.x6.spotter - 1))?, cost))
    };
    equipment_sight(board, units, aim, a.w_idx, a.hex, a.twist, a.secondary, eye)
}

/// Resolve the hex attacks against the phase snapshot.
pub fn resolve(board: &Board, snapshot: &[Mech], mechs: &mut [Mech], attacks: &[HexAttack], rng: &mut Rng) {
    resolve_with_spots(board,snapshot,mechs,attacks,rng,None)
}

pub fn hex_spot_penalty(m:&Mech, i:usize, p:&crate::combat::SpotPlan) -> i32 {
    i32::from(p.spots[i].is_some() && m.tagged.is_none() && !crate::equipment_rules::console_active(m))
}

pub fn resolve_with_spots(board:&Board,snapshot:&[Mech],mechs:&mut [Mech],
                          attacks:&[HexAttack],rng:&mut Rng,spots:Option<&crate::combat::SpotPlan>) {
    resolve_in_phase(board,snapshot,mechs,attacks,rng,spots,&mut Default::default())
}

/// `ledger`: the phase's damage to structures.
pub(crate) fn resolve_in_phase(board:&Board,snapshot:&[Mech],mechs:&mut [Mech],attacks:&[HexAttack],rng:&mut Rng,
                               spots:Option<&crate::combat::SpotPlan>,ledger:&mut crate::bldfire6::Ledger) {
    let mut shells = Vec::new();
    let chosen = crate::target6::firing_board(board,snapshot,attacks,rng);
    let board = chosen.as_ref();
    // This entry point has no unit rows. Honor first target appearance
    // within each shooter without disturbing the legacy ignition path.
    if attacks.len()>1 && attacks.iter().any(|h|
        crate::area6::cannon(snapshot[h.attacker].weapons[h.w_idx].wtype)) {
        let mut grouped=attacks.to_vec();
        grouped.sort_by_key(|h| (
            attacks.iter().position(|p|p.attacker==h.attacker),
            attacks.iter().position(|p|p.attacker==h.attacker && p.target()==h.target())));
        roll_hexes(board,snapshot,mechs,&grouped,rng,spots,&mut shells,ledger);
    } else {
        roll_hexes(board,snapshot,mechs,attacks,rng,spots,&mut shells,ledger);
    }
    for (i, mount, shell) in shells {
        crate::keyed_dice::split(rng, crate::keyed_dice::For::Damage, i, mount);
        shell.resolve(board, snapshot, mechs, i, mount, None, ledger, rng);
    }
}

/// Defer shell damage until every declared weapon has paid for its shot. `ledger`: the phase's damage to structures.
pub(crate) fn roll_hexes(board: &Board, snapshot: &[Mech], mechs: &mut [Mech], attacks: &[HexAttack],
    rng: &mut Rng, spots: Option<&crate::combat::SpotPlan>, shells: &mut Vec<(usize, usize, crate::area6::Shell)>,
    ledger: &mut crate::bldfire6::Ledger) {
    for a in attacks {
        let att = &snapshot[a.attacker];
        if !att.alive || att.shutdown || att.pilot_unconscious || att.charge.is_some() {
            continue;
        }
        // p.123: an attack on a hex that cannot burn is legal but never lights it.
        if !board.in_bounds(a.hex) {
            continue;
        }
        let kind = crate::mines6::kind(att, a);
        let thunder = kind.thunder();
        if a.x6.clear_mines && !crate::mines6::can_clear(att.weapons[a.w_idx].wtype, kind) { continue; }
        // Declared is declared: a spotter that fired after all may have lifted the number past 12, which is a miss that costs its round and heat.
        let planned = || planned_in(board,snapshot,att,a,spots);
        let tn = crate::attack_rules::uncapped(planned);
        let Some(tn) = tn else { continue };
        if crate::combat::cost_log() {
            eprintln!("COST hex {} {} {tn}",a.attacker,a.w_idx);
        }
        let w = att.weapons[a.w_idx];
        let spec = w.wtype.spec();
        let inferno = crate::munition6::burns_hex(att, a);
        let m = &mut mechs[a.attacker];
        crate::quad6::turn_turret(m, a.twist);
        if a.twist != crate::combat::ARMS_REVERSED && !att.prone && !att.is_quad() && a.twist != 0 {
            m.torso_twist = att.twist_limit(a.twist);
            m.twisted_in_weapon_phase = true;
        }
        if a.x6().kind != crate::bldfire6::AT_GROUND {
            crate::game_rules::count(crate::game_rules::C_HEX_ATTACK);
            LAST.with(|p| p.borrow_mut().push(*a));
            if let Some(margin) = crate::bldfire6::shoot(m, att, a, tn, ledger, rng) {
                shells.push((a.attacker, a.w_idx, crate::area6::Shell::grid(board, att, a, margin)));
            }
            continue;
        }
        if !a.x6().saturation && !thunder && !a.x6.clear_mines && !crate::area6::cannon(w.wtype) && !crate::special6::igniter(board.switches, w.wtype) && !inferno && board.switches.on(crate::equipment_switches::HEX_SHOTS) {
            crate::game_rules::count(crate::game_rules::C_HEX_ATTACK);
            LAST.with(|p| p.borrow_mut().push(*a));
            crate::heat6::fire_on(board, m, att, a, tn, rng);
            continue;
        }
        // Core pp.72, 187. A failed Streak lock bars the limb but spends nothing.
        let lock = (a.x6.clear_mines && spec.is_streak).then(|| i32::from(rng.roll_2d6()));
        if lock.is_some_and(|roll| roll < tn) {
            crate::combat::streak_unlocked(m, w.limb());
            LAST.with(|p| p.borrow_mut().push(*a));
            continue;
        }
        let one_shot_clear = a.x6.clear_mines && crate::table6::one_shot(att, a.w_idx);
        if !one_shot_clear && spec.uses_ammo && crate::heat6::take_rounds(m, att, a, 1) == 0 {
            if !crate::area6::cannon(w.wtype) { LAST.with(|p| p.borrow_mut().push(*a)); }
            continue;
        }
        m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(spec.heat);
        crate::mek_b_weapons::extra_heat(m, a.w_idx, rng);
        crate::cooling6::note_shot(m);
        if w.limb() == crate::mech::LOC_LA {
            m.arm_fired_this_turn[0] = true;
        } else if w.limb() == crate::mech::LOC_RA {
            m.arm_fired_this_turn[1] = true;
        } else if let crate::mech::LOC_LL | crate::mech::LOC_RL = w.loc as usize {
            m.leg_fired_this_turn[usize::from(w.loc as usize == crate::mech::LOC_RL)] = true; // Core p.81: that leg may not kick
        }
        crate::game_rules::count(crate::game_rules::C_HEX_ATTACK);
        LAST.with(|p| p.borrow_mut().push(*a));
        if thunder || a.x6.clear_mines {
            if one_shot_clear { crate::table6::spend(m, a.w_idx); }
            crate::mines6::impact_rolled(board, snapshot, att, a, tn, lock, rng);
            continue;
        }
        if crate::area6::cannon(w.wtype) {
            crate::keyed_dice::split(rng, crate::keyed_dice::For::HitRoll, a.attacker, a.w_idx);
        }
        let roll = i32::from(rng.roll_2d6());
        if crate::area6::cannon(w.wtype) {
            shells.push((a.attacker, a.w_idx, crate::area6::Shell::grid(board,att,a,tn-roll)));
        } else if a.x6().saturation {
            if roll >= tn {
                shells.push((a.attacker, a.w_idx, crate::area6::Shell::grid(board,att,a,0)));
            }
        } else if roll >= tn {
            if inferno {
                crate::munition6::strike_hex(a.hex, crate::munition6::hex_hits(att, a, rng));
                continue;
            }
            let heat = crate::special6::heat_points(&spec, rng);
            PENDING.with(|p| {
                let mut p = p.borrow_mut();
                match p.iter_mut().find(|(c, _)| *c == a.hex) {
                    Some((_, t)) => *t = t.saturating_add(heat),
                    None => p.push((a.hex, heat)),
                }
            });
        }
    }
}

/// The hex attacks made in the last Ranged Attack Phase on this thread.
pub fn last_attacks() -> Vec<HexAttack> {
    LAST.with(|p| p.borrow().clone())
}

/// End of the Ranged Attack Phase: every hex dealt 4 heat catches fire (p.123). Returns the hexes lit; the host then
/// refreshes `los::set_model_board`.
pub fn end_ranged_phase(board: &mut Board) -> Vec<Coord> {
    let mut pending: Vec<(Coord, u8)> = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    pending.extend(crate::munition6::hexes_lit().into_iter().map(|c| (c, IGNITE_HEAT)));
    let mut lit = Vec::new();
    if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) {
        return lit;
    }
    for (c, heat) in pending {
        if heat >= IGNITE_HEAT && board.in_bounds(c) && lightable(board, c) {
            let h = board.get_mut(c);
            h.fire = FIRE_NEW;
            set_haze(h);
            crate::game_rules::count(crate::game_rules::C_HEX_IGNITED);
            lit.push(c);
        }
    }
    if board.has_bld() { lit.extend(crate::bldburn6::light(board)); }
    lit
}

/// End Phase: a fire lit this turn counts as burning since an earlier turn.
pub fn end_turn(board: &mut Board) {
    board.sight_round = board.sight_round.saturating_add(1);
    board.arrow_after = board.arrow_after.map(|n| n.saturating_sub(1));
    board.hex_lines.clear();
    board.incoming.clear();
    board.arrow_locks.clear();
    crate::arrow_payload::age(board);
    let Some(first) = board.hexes.iter().position(|h| h.fire == FIRE_NEW) else { return };
    for h in &mut board.hexes[first..] {
        if h.fire == FIRE_NEW {
            h.fire = FIRE_OLD;
        }
    }
}

pub(crate) struct ScopeGuard {
    pending: Vec<(Coord,u8)>,
    structures: Option<Vec<(Coord,u32)>>,
    last: Vec<HexAttack>,
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        PENDING.with(|v| v.replace(std::mem::take(&mut self.pending)));
        if let Some(rows) = self.structures.take() { crate::bldburn6::swap(rows); }
        LAST.with(|v| v.replace(std::mem::take(&mut self.last)));
    }
}
pub(crate) fn scoped(board: &Board) -> ScopeGuard {
    ScopeGuard {
        pending: PENDING.with(|v| v.replace(vec![])),
        structures: board.has_bld().then(|| crate::bldburn6::swap(vec![])),
        last: LAST.with(|v| v.replace(vec![])),
    }
}
