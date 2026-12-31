//! What structures mean for a decision: exact 2D6 sums and expected damage, no dice, no change of state. Every bot uses it.
use crate::bld6::{self, BRIDGE, CIVILIAN, DECK, GROUND, INSIDE, ROOF};
use crate::bldfire6::{self, attack_in};
use crate::combat::{prob_2d6, WeaponDeclaration};
use crate::fire_smoke::HexAttack;
use crate::hex::{Board, Coord};
use crate::mech::Mech;
use crate::x6::{Bld, HexAttackX6};
use std::cell::RefCell;

/// The worth of a unit on its back, as in the physical chooser.
const PRONE: f32 = 2.5;
/// The worth of an enemy's lost cover, per point of to-hit modifier. Untuned.
const COVER: f32 = 1.0;
/// Heat scale a planned volley may reach.
const HEAT_CAP: i32 = 13;

thread_local! {
    static PLAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A test arm, never a bot: this thread's bots know every rule of structures but seek nothing from one. They end no move in or on a
/// building that did not start there, and neither shoot nor strike one.
pub fn set_plain(on: bool) {
    PLAIN.with(|p| p.set(on));
}
pub fn plain() -> bool {
    PLAIN.with(|p| p.get())
}

/// The moves that `set_plain` leaves, if any.
pub(crate) fn leave_out(m: &Mech, menu: &mut Vec<crate::movement::MoveCandidate>) {
    let seeks = |c: &crate::movement::MoveCandidate| matches!(c.x6().stand, INSIDE | ROOF) && (m.walk_on != 0 || c.dest != m.pos || c.x6().stand != m.x6().stand);
    if plain() && menu.iter().any(|c| !seeks(c)) {
        menu.retain(|c| !seeks(c));
    }
}

/// Chance that a Destroy Check with `bonus` on the roll destroys the structure (p.135).
pub fn p_check(b: Bld, bonus: i32) -> f32 {
    match b.class {
        0 => 0.0,
        CIVILIAN => 1.0,
        c => prob_2d6(bld6::row(c).destroy_tn - bonus),
    }
}

/// Chance that one attacker's shots, each (chance to hit, damage), destroy the structure in one phase. Damage never adds
/// up across attackers (p.135).
pub fn p_destroy(b: Bld, shots: &[(f32, u32)]) -> f32 {
    if b.class == 0 {
        return 0.0;
    }
    let mut chance = vec![1.0f32];
    for &(p, points) in shots.iter().filter(|s| s.1 > 0) {
        let mut next = vec![0.0; chance.len() + points as usize];
        for (d, c) in chance.iter().enumerate() {
            next[d] += c * (1.0 - p);
            next[d + points as usize] += c * p;
        }
        chance = next;
    }
    let needed = bld6::row(b.class).threshold.max(1) as usize;
    chance.iter().enumerate().skip(needed).map(|(d, c)| c * p_check(b, bld6::destroy_mod(d as u32))).sum()
}

/// Expected points a unit loses by a fall of `levels`.
pub(crate) fn fall_loss(m: &Mech, levels: i32) -> f32 {
    f32::from(m.fall_damage()) * (levels + 1) as f32 + PRONE
}

/// Points `m` loses if the structure of its hex collapses now, the roll for 20 points included.
pub fn collapse_loss(board: &Board, m: &Mech) -> f32 {
    let b = board.bld(m.pos);
    if b.class == 0 {
        return 0.0;
    }
    if matches!(m.x6().stand, ROOF | DECK) {
        return fall_loss(m, i32::from(bld6::floor(board, m)) - i32::from(bld6::floor_at(board, m.pos, GROUND)));
    }
    let damage = bld6::collapse_damage(b, m.height_levels());
    let falls = if damage >= 20 && !m.prone { 1.0 - prob_2d6(i32::from(m.piloting) + m.psr_forecast_mod() + 1) } else { 0.0 };
    damage as f32 + falls * fall_loss(m, 0)
}

/// `collapse_loss`, and what falls on `m` from the roof or deck over it (pp.116, 137): the hit, then the roll at +2.
/// `mechs` may hold `m` itself, at another place.
pub fn crash_loss(board: &Board, mechs: &[Mech], m: &Mech) -> f32 {
    let own = collapse_loss(board, m);
    if matches!(m.x6().stand, ROOF | DECK) {
        return own;
    }
    let height = i32::from(m.height_levels());
    let falls = |event: i32| if m.prone { 0.0 } else { (1.0 - prob_2d6(i32::from(m.piloting) + m.psr_forecast_mod() + event)) * fall_loss(m, 0) };
    own + crate::bldfall6::units(mechs, m.pos, true).into_iter().filter(|&i| mechs[i].id != m.id).map(|i| {
        let levels = i32::from(bld6::floor(board, &mechs[i])) - i32::from(bld6::floor_at(board, m.pos, GROUND));
        if levels < 2 {
            return falls(0); // a domino effect
        }
        let hit = prob_2d6(7 + m.earned_tmm() + i32::from(crate::bldsight6::target_cover(board.site(m.pos), m.x6().stand, m.prone)));
        let points = i32::from(mechs[i].tonnage.div_ceil(10)) * (levels - height).max(1);
        hit * (points as f32 + falls(2))
    }).sum::<f32>()
}

/// Points that the building around `m` is worth to it as cover (p.136: +2 for a unit that it hides, else +1).
pub(crate) fn cover_worth(board: &Board, m: &Mech) -> f32 {
    COVER * if crate::bldsight6::hidden(board.site(m.pos), INSIDE, m.prone, m.is_superheavy()) { 2.0 } else { 1.0 }
}

/// What the end of the structure in `hex` is worth to `team`: the losses of the units in it and the cover it gives them.
pub fn destroyed_value(board: &Board, mechs: &[Mech], hex: Coord, team: u8) -> f32 {
    let h = board.site(hex);
    let mut hexes = vec![hex];
    if h.bld.kind == BRIDGE {
        if let Some(s) = board.spans().get(h.bld.span as usize) {
            // p.131: with more than half of its hexes gone the whole bridge falls.
            if (s.destroyed.len() + 1) * 2 > s.original.len() {
                hexes = s.original.iter().copied().filter(|&c| board.bld(c).kind == BRIDGE).collect();
            }
        }
    }
    let other = if h.bld.kind == BRIDGE && crate::bldbridge6::enabled() {
        crate::bldbridge6::other_loss(board, mechs, team, &hexes)
    } else { 0.0 };
    other + mechs.iter().filter(|m| m.alive && hexes.contains(&m.pos)).map(|m| {
        let mut v = crash_loss(board, mechs, m).min(crate::displace::remaining_points(m));
        if m.x6().stand == INSIDE {
            v += cover_worth(board, m);
        }
        if m.team == team { -v } else { v }
    }).sum::<f32>()
}

/// A common twist and heat budget for each attacker. Compare collapse damage
/// with the alternative of shooting at the occupant directly.
pub fn stay_risk(board: &Board, mechs: &[Mech], me: &Mech) -> f32 {
    if !board.has_bld() || !board.in_bounds(me.pos) { return 0.0; }
    let b = board.bld(me.pos);
    if b.class == 0 { return 0.0; }
    let loss = crash_loss(board, mechs, me) + crate::bldbridge6::shared_loss(board, mechs, me);
    if loss <= 0.0 || b.doomed != 0 { return loss; }
    let Some(kind) = bldfire6::target_kind(board, me.pos) else { return 0.0 };
    let mut stands = 1.0;
    let mut volleys = VOLLEYS.with(|v| v.take()).unwrap_or_default();
    volleys.on(board);
    for (i, e) in mechs.iter().enumerate().filter(|(_, e)| e.alive && e.team != me.team && e.walk_on == 0
        && !e.shutdown && !e.pilot_unconscious && !e.sensors_blind() && e.charge.is_none()) {
        // Other network members can move without changing the shooter or the board.
        let calc = || volley_at(board, mechs, e, i, me.pos, kind);
        let best = if crate::c3net6::linked(e) { calc() } else { volleys.kept(board, e, me.pos, calc) };
        if best <= 0.0 { continue; }
        let harm = best * loss;
        if harm > 0.0 { stands *= 1.0 - best * harm / (harm + direct_points(board, mechs, e, me)); }
    }
    VOLLEYS.with(|v| v.set(Some(volleys)));
    (1.0 - stands) * loss
}

/// Chance that one volley of `e`, number `i`, brings the structure in `hex` down: of its twists the best. A direct C3 shot also reads the other network members.
fn volley_at(board: &Board, mechs: &[Mech], e: &Mech, i: usize, hex: Coord, kind: u8) -> f32 {
    let (b, dist) = (board.bld(hex), e.pos.distance(hex));
    if dist == 0 || !crate::los::structure_los(board, e, hex, bldfire6::left_side(board, e, hex)).has_los { return 0.0; }
    let mut best = 0.0f32;
    for &twist in crate::tag6::twists(e, crate::quad6::twists(e)) {
        let mut room = heat_room(board, e);
        let mut shots = Vec::new();
        for w in (0..e.num_weapons as usize).filter(|&w| e.weapon_ready(w) && bldfire6::may_attack(e.weapons[w].wtype)) {
            let attack = HexAttack { attacker: i, w_idx: w, hex, secondary: false, twist,
                x6: HexAttackX6 { kind, ..Default::default() } };
            let best_load = ways(e, attack).into_iter().filter_map(|a| {
                let heat = i32::from(bldfire6::shot_row(e, w, a.x6())?.heat) * i32::from(bldfire6::rate(e, w, a.x6()));
                if heat > room { return None; }
                let p = prob_2d6(attack_in(mechs, board, e, &a)?);
                let damage = bldfire6::hit_points(e, w, a.x6(), dist);
                Some((p, damage, heat))
            }).max_by(|a,b| (a.0 * a.1 as f32).total_cmp(&(b.0 * b.1 as f32)));
            if let Some((p, damage, heat)) = best_load {
                shots.push((p, damage));
                room -= heat;
            }
        }
        best = best.max(p_destroy(b, &shots));
    }
    best
}

/// `volley_at` by the unit and the hex, as long as board and rules stay: every candidate that ends on one structure asks the same.
#[derive(Default)]
struct Volleys {
    place: Option<(Board, crate::menu_memo::Rules)>,
    /// Each unit as it was asked for, and its chance at each hex, NaN where it is not known.
    units: Vec<(Mech, Vec<f32>)>,
}
/// About 6 KiB each.
const MOST_UNITS: usize = 128;
thread_local! { static VOLLEYS: std::cell::Cell<Option<Box<Volleys>>> = const { std::cell::Cell::new(None) }; }

impl Volleys {
    fn on(&mut self, board: &Board) {
        let rules = crate::menu_memo::rules();
        if !self.place.as_ref().is_some_and(|(b, r)| *r == rules && crate::menu_memo::same_board(b, board)) || self.units.len() > MOST_UNITS {
            self.place = Some((board.clone(), rules));
            self.units.clear();
        }
    }

    fn kept(&mut self, board: &Board, e: &Mech, hex: Coord, make: impl Fn() -> f32) -> f32 {
        let k = self.units.iter().rposition(|(u, _)| u.id == e.id && u.pos == e.pos && u.facing == e.facing && u == e).unwrap_or_else(|| {
            self.units.push((*e, vec![f32::NAN; board.hexes.len()]));
            self.units.len() - 1
        });
        let slot = &mut self.units[k].1[board.index(hex)];
        if slot.is_nan() {
            *slot = make();
        } else {
            #[cfg(feature = "check_hits")]
            assert_eq!(slot.to_bits(), make().to_bits(), "volley kept");
        }
        *slot
    }
}

/// Direct fire from the current positions using one legal twist.
fn direct_points(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech) -> f32 {
    if !a.alive || a.walk_on != 0 || a.shutdown || a.pilot_unconscious || a.sensors_blind()
        || !t.alive || t.walk_on != 0 || a.pos == t.pos { return 0.0; }
    let los = crate::los::unit_los(board, a, t);
    if !los.has_los { return 0.0; }
    let dist = a.pos.distance(t.pos);
    crate::tag6::twists(a, crate::quad6::twists(a)).iter().map(|&twist| {
        let mut room = heat_room(board, a);
        (0..a.num_weapons as usize).filter_map(|w| {
            if !a.weapon_ready(w) { return None; }
            let wt = a.weapons[w].wtype;
            let heat = i32::from(wt.spec().heat);
            if heat > room { return None; }
            let (tn, _, _) = crate::combat::weapon_to_hit_precomputed(board, a, t, w, twist, false, los, None, crate::c3net6::forecast(board, mechs, a, t, crate::ecm6::own(a)))?;
            room -= heat;
            Some(prob_2d6(tn) * wt.expected_damage_on_hit_with_mod(dist, 0))
        }).sum::<f32>()
    }).fold(0.0, f32::max)
}

/// Compare both directions after removing just this screen. Limit the forecast
/// to half of one improved volley, at most ten points.
fn screen_gain(board: &Board, mechs: &[Mech], i: usize, hex: Coord) -> f32 {
    let a = &mechs[i];
    if board.bld(hex).kind == BRIDGE || mechs.iter().any(|u| u.alive && u.walk_on == 0 && u.pos == hex) {
        return 0.0;
    }
    let mut open = board.clone();
    crate::bldfall6::clear(&mut open, hex);
    let mut ours = 0.0f32;
    let mut theirs = 0.0f32;
    for t in mechs.iter().filter(|t| t.team != a.team && t.alive && t.walk_on == 0 && !crate::charge_dfa::airborne(t)) {
        if a.pos.distance(hex) + hex.distance(t.pos) != a.pos.distance(t.pos) { continue; }
        ours = ours.max(direct_points(&open, mechs, a, t) - direct_points(board, mechs, a, t));
        theirs = theirs.max(direct_points(&open, mechs, t, a) - direct_points(board, mechs, t, a));
    }
    (0.5 * (ours - theirs)).clamp(-10.0, 10.0)
}

/// One row of the fire menu: weapons of one unit at one structure.
#[derive(Clone, Debug, PartialEq)]
pub struct Volley {
    pub attacks: Vec<HexAttack>,
    pub p_destroyed: f32,
    /// What the volley adds to the chance that the building burns at the end of the phase.
    pub p_lit: f32,
    /// Expected points, counted as the damage of a volley at a unit.
    pub value: f32,
}

#[derive(Clone, Copy)]
struct Shot {
    attack: HexAttack,
    p: f32,
    points: u32,
    heat: crate::bldburn6::Heat,
    own: i32,
    /// What it costs the unit beside its heat: rounds, which only break ties, and a jam.
    price: f32,
}

/// Every way to fire the weapon of `a`: each munition, each rate, each level of a Bombast laser (pp.61, 72, 182-183, 185).
pub fn ways(m: &Mech, a: HexAttack) -> Vec<HexAttack> {
    let w = a.w_idx;
    let mut out = vec![];
    for a in crate::bldburn6::by_munition(m, a) {
        let full = bldfire6::rate(m, w, a.x6());
        let lowest = if crate::table6::is_array(m.weapons[w].wtype) { full } else { 1 };
        out.extend((lowest..full).map(|shots| HexAttack { x6: HexAttackX6 { shots, ..*a.x6() }, ..a }));
        out.push(a);
    }
    if m.weapons[w].wtype == crate::mech::WeaponType::BombastLaser {
        // Level 0 is that of 8 points.
        out.extend([2, 3].map(|level| HexAttack { x6: HexAttackX6 { level, ..*a.x6() }, ..a }));
    }
    out
}

/// Expected points that a jam at this rate costs a rotary gun: a full burst for each turn until it is clear, as
/// `ac6::rate_value` counts it, at an untuned even chance to hit.
fn jam_price(m: &Mech, w: usize, rate: u8) -> f32 {
    if !crate::ac6::rotary(m, w) || crate::ac6::jam_roll(rate) == 0 {
        return 0.0;
    }
    let jam = 1.0 - prob_2d6(crate::ac6::jam_roll(rate) + 1);
    let turns = (1.0 / prob_2d6(i32::from(m.gunnery) + 3).max(0.01)).min(4.0);
    let burst = crate::mech::expected_cluster_hits(crate::ac6::MAX_RATE, 0) * f32::from(m.weapons[w].wtype.spec().damage);
    jam * turns * burst * 0.5
}

/// `a` uses no weapon, round or level that `b` does not use as well.
fn cheaper(a: &[HexAttack], b: &[HexAttack]) -> bool {
    let rate = |x: &HexAttack| if x.x6().shots == 0 { u8::MAX } else { x.x6().shots };
    a.iter().all(|x| b.iter().any(|y| x.w_idx == y.w_idx && x.x6().bin == y.x6().bin && rate(x) <= rate(y) && x.x6().level <= y.x6().level))
}

/// Without the rows that do no more than a cheaper one with the same posture and target.
fn undominated(rows: Vec<Volley>) -> Vec<Volley> {
    const EVEN: f32 = 1e-6;
    let beaten = |k: usize| rows.iter().enumerate().any(|(j, x)| {
        let y = &rows[k];
        j != k && x.p_destroyed + EVEN >= y.p_destroyed && x.p_lit + EVEN >= y.p_lit && cheaper(&x.attacks, &y.attacks)
            && (j < k || !cheaper(&y.attacks, &x.attacks) || x.p_destroyed > y.p_destroyed + EVEN || x.p_lit > y.p_lit + EVEN)
    });
    let keep: Vec<bool> = (0..rows.len()).map(|k| !beaten(k)).collect();
    rows.into_iter().zip(keep).filter(|x| x.1).map(|x| x.0).collect()
}

fn heat_room(board: &Board, m: &Mech) -> i32 {
    crate::munition6::heat_cap(m, HEAT_CAP) + i32::from(m.base_cooling()) + i32::from(crate::sinks6::cooling_around(board, m)) - i32::from(m.heat) - i32::from(m.movement_heat)
        - i32::from(m.engine_heat()) - if m.stealth_active { 10 } else { 0 } - crate::bot::system_heat(m)
}

fn shot_heat(m: &Mech, w: usize, single: bool) -> i32 {
    i32::from(m.weapons[w].wtype.spec().heat) * i32::from(crate::combat::rapid_fire_shots(m, w, single))
}

/// Structures worth a thought for `i`: those with an enemy in or on them, and those that cover one from it.
pub fn targets(board: &Board, mechs: &[Mech], i: usize) -> Vec<Coord> {
    let mut out: Vec<Coord> = vec![];
    if !board.has_bld() {
        return out;
    }
    let a = &mechs[i];
    if a.walk_on == 0 && board.in_bounds(a.pos) && board.bld(a.pos).class != 0
        && a.weapons[..a.num_weapons as usize].iter().any(|w| w.wtype == crate::mech::WeaponType::MPod) {
        out.push(a.pos);
    }
    for e in mechs.iter().filter(|e| e.alive && e.walk_on == 0 && e.team != a.team && !crate::charge_dfa::airborne(e)) {
        if a.walk_on != 0 || !board.in_bounds(a.pos) || !board.in_bounds(e.pos) { continue; }
        let c = bldfire6::cover_of(board, a, e, false);
        if !crate::los::unit_los(board, a, e).has_los {
            use crate::hex::{intervening_hexes, InterveningStep};
            let mut buf = [InterveningStep { primary: a.pos, alt: None }; 64];
            let line = intervening_hexes(a.pos, e.pos, &mut buf);
            for hex in line.iter().flat_map(|p| [Some(p.primary), p.alt]).flatten() {
                if board.in_bounds(hex) && board.bld(hex).class != 0 && !out.contains(&hex)
                    && screen_gain(board, mechs, i, hex) > 0.0 {
                    out.push(hex);
                    break;
                }
            }
        }
        for hex in [Some(e.pos), c.building, c.civilian].into_iter().flatten() {
            if hex != a.pos && bldfire6::target_kind(board, hex).is_some() && !out.contains(&hex) {
                out.push(hex);
            }
        }
    }
    out
}

/// The unit's volleys at structures, best first. `beside`: the declaration they are added to, whose weapons, twist and
/// heat stand; without one they are all it fires. Every row is legal, and a policy may take any.
pub fn volleys(board: &Board, mechs: &[Mech], i: usize, beside: Option<&WeaponDeclaration>) -> Vec<Volley> {
    volleys_with(board, mechs, i, beside, &Bound::of_phase())
}

/// Units that spot already, each with the hex of the structure it spots, `None` for anything else (Core p.62: one target a turn), and
/// the units that have declared to hold their fire.
#[derive(Default)]
struct Bound {
    spots: Vec<(usize, Option<Coord>)>,
    hold: Vec<usize>,
}
impl Bound {
    /// What the units that had their turn have declared.
    fn of_phase() -> Self {
        let mut b = Bound::default();
        let (shots, hexes) = (crate::alternating_turns::declared(), crate::alternating_turns::hex_attacks());
        b.add(&shots, &hexes);
        let structure = |t| if let crate::target6::Target::Structure(c) = t { Some(c) } else { None };
        b.spots.extend(crate::alternating_turns::spot_orders().into_iter().map(|(s, t)| (s, structure(t))));
        b.spots.extend(crate::alternating_turns::arrow_spots().into_iter().map(|(s, _)| (s, None))); // named for a missile's hex
        b.hold.extend(shots.iter().filter(|d| d.weapon_mask | d.secondary_weapon_mask == 0 && !hexes.iter().any(|a| a.attacker == d.attacker_idx))
            .map(|d| d.attacker_idx));
        b
    }

    fn add(&mut self, shots: &[WeaponDeclaration], hexes: &[HexAttack]) {
        self.spots.extend(shots.iter().filter_map(crate::spotter_plan::named).map(|s| (s, None)));
        self.spots.extend(hexes.iter().filter(|a| a.x6().spotter != 0).map(|a| (usize::from(a.x6().spotter) - 1, (a.x6().kind != bldfire6::AT_GROUND).then_some(a.hex))));
    }
}

/// The best spotter of the structure in `hex` for `i`, as `HexAttackX6::spotter` and `spot_mod`; (0, 0) if `i` sees it itself, has
/// nothing to fire indirectly or nobody spots. A unit that has not declared yet is expected to fire (+1).
fn spotter_of(board: &Board, mechs: &[Mech], i: usize, hex: Coord, bound: &Bound) -> (u8, i8) {
    let m = &mechs[i];
    if hex == m.pos || m.pos.distance(hex) == 1 || !(0..m.num_weapons as usize).any(|w| m.weapon_ready(w) && crate::fire6::may_fire_indirectly(m, w))
        || crate::los::structure_los(board, m, hex, bldfire6::left_side(board, m, hex)).has_los {
        return (0, 0);
    }
    (0..mechs.len()).filter(|&s| bound.spots.iter().all(|b| b.0 != s || b.1 == Some(hex)))
        .filter_map(|s| {
            let fires = !bound.hold.contains(&s) && !crate::equipment_rules::console_active(&mechs[s]);
            Some((bldfire6::spotter_mod(board, mechs, i, s, hex)? + i32::from(fires), s))
        })
        .min().map_or((0, 0), |(cost, s)| (s as u8 + 1, cost as i8))
}

fn volleys_with(board: &Board, mechs: &[Mech], i: usize, beside: Option<&WeaponDeclaration>, bound: &Bound) -> Vec<Volley> {
    let m = &mechs[i];
    let mut out = vec![];
    let mut hexes = targets(board, mechs, i);
    let crossings = crate::bldbridge6::offers(board, mechs, i);
    for &(c, gain) in &crossings {
        if !hexes.contains(&c) && gain + destroyed_value(board, mechs, c, m.team) > 0.0 {
            hexes.push(c);
        }
    }
    let hold = WeaponDeclaration::hold(i);
    let d = beside.unwrap_or(&hold);
    if hexes.is_empty() || !m.alive || m.shutdown || m.pilot_unconscious || m.charge.is_some() || m.sensors_blind()
        || d.secondary_target_idx.is_some()
    {
        return out;
    }
    let used = d.weapon_mask | d.secondary_weapon_mask;
    let guns = 0..m.num_weapons as usize;
    let spent: i32 = guns.clone().filter(|w| used >> w & 1 == 1).map(|w| shot_heat(m, w, d.single_mask >> w & 1 == 1)).sum();
    let room = heat_room(board, m) - spent;
    // What the heat of these shots does to the unit next turn, beside what it fires anyway.
    let heated = |points: i32| crate::melee6::heat_cost(board, m, points.clamp(0, 255) as u8);
    let before = heated(spent);
    let own = [d.posture()];
    let twists: &[i8] = if beside.is_some() {
        &own
    } else {
        crate::tag6::twists(m, crate::quad6::twists(m))
    };
    for &hex in &hexes {
        let Some(kind) = bldfire6::target_kind(board, hex) else { continue };
        let b = board.bld(hex);
        let gain = destroyed_value(board, mechs, hex, m.team) + screen_gain(board, mechs, i, hex)
            + crossings.iter().find(|(c, _)| *c == hex).map_or(0.0, |p| p.1);
        let blaze = crate::bldburn6::Blaze::new(board, mechs, i, hex);
        let (spotter, spot_mod) = spotter_of(board, mechs, i, hex, bound);
        // The client fires no weapon at a hex with reversed arms.
        for &twist in twists.iter().filter(|&&t| t != crate::combat::ARMS_REVERSED) {
            let front = |c| crate::quad6::in_forward_arc(m, twist, c);
            // The structure would become the primary target.
            if used != 0 && front(hex) && !front(mechs[d.target_idx].pos) {
                continue;
            }
            let mut shots: Vec<Shot> = guns.clone()
                // `artillery_plan::cannons` weighs a shell with everything its blast reaches.
                .filter(|&w| used >> w & 1 == 0 && m.weapon_ready(w) && !crate::area6::cannon(m.weapons[w].wtype))
                .flat_map(|w| ways(m, HexAttack { attacker: i, w_idx: w, hex, secondary: used != 0, twist, x6: HexAttackX6 { kind, spotter, spot_mod, ..Default::default() } }))
                .filter_map(|attack| {
                    let w = attack.w_idx;
                    let p = prob_2d6(attack_in(mechs, board, m, &attack)?);
                    let rate = bldfire6::rate(m, w, attack.x6());
                    let (points, heat) = crate::bldburn6::effect(m, w, attack.x6(), m.pos.distance(hex), rate);
                    let own = i32::from(bldfire6::shot_row(m, w, attack.x6())?.heat) * i32::from(rate);
                    let price = 0.01 + 0.002 * f32::from(rate) + 0.001 * own as f32 + jam_price(m, w, rate);
                    let points = if b.class == CIVILIAN && heat.any() { points.max(1) } else { points };
                    Some(Shot { attack, p, points, heat, own, price })
                })
                .collect();
            let volley = turned(*d, twist);
            // Rows that lead with damage, then rows of the weapons that burn.
            let passes: &[bool] = if blaze.can_start() { &[false, true] } else { &[false] };
            let mut rows: Vec<Volley> = vec![];
            for &burn in passes {
                if burn {
                    shots.retain(|s| s.heat.any());
                }
                let worth = |s: &Shot| s.p * (if burn { s.heat.mean() } else { s.points as f32 }) / (s.own as f32 + 0.25);
                shots.sort_by(|x, y| worth(y).total_cmp(&worth(x)).then(x.attack.w_idx.cmp(&y.attack.w_idx)));
                let taken = |v: &[Shot], s: &Shot| v.iter().any(|x| x.attack.w_idx == s.attack.w_idx);
                let fits = |v: &[Shot]| {
                    let attacks: Vec<HexAttack> = v.iter().map(|s| s.attack).collect();
                    v.iter().map(|s| s.own).sum::<i32>() <= room && crate::phase_history::check_volley(m, &volley, &attacks).is_ok()
                };
                let row = |v: &[Shot]| {
                    let p_destroyed = p_destroy(b, &v.iter().map(|s| (s.p, s.points)).collect::<Vec<_>>());
                    let p_lit = blaze.p_lit(&v.iter().map(|s| (s.p, s.heat)).collect::<Vec<_>>());
                    // The fall of a building ends its fire.
                    let value = p_destroyed * gain + (1.0 - p_destroyed) * p_lit * blaze.worth - v.iter().map(|s| s.price).sum::<f32>()
                        - (heated(spent + v.iter().map(|s| s.own).sum::<i32>()) - before);
                    (p_destroyed > 0.0 || p_lit > 0.0).then(|| Volley { attacks: v.iter().map(|s| s.attack).collect(), p_destroyed, p_lit, value })
                };
                // Adds what fits, best first; each step is a row.
                let fill = |v: &mut Vec<Shot>, steps: &mut Vec<Vec<Shot>>| for s in &shots {
                    if !taken(v, s) {
                        v.push(*s);
                        if fits(v) { steps.push(v.clone()) } else { v.pop(); }
                    }
                };
                let mut steps: Vec<Vec<Shot>> = vec![];
                fill(&mut vec![], &mut steps);
                // Each of these again with one weapon fired another way, and what then still fits.
                for base in steps.clone() {
                    for k in 0..base.len() {
                        for s in shots.iter().filter(|s| s.attack.w_idx == base[k].attack.w_idx && s.attack != base[k].attack) {
                            let mut v = base.clone();
                            v[k] = *s;
                            if fits(&v) {
                                steps.push(v.clone());
                                let mut more = vec![];
                                fill(&mut v, &mut more);
                                steps.extend(more.pop());
                            }
                        }
                    }
                }
                let mut known: Vec<Vec<(usize, u8, u8, u8)>> = vec![];
                for v in &steps {
                    let mut key: Vec<_> = v.iter().map(|s| (s.attack.w_idx, s.attack.x6().bin, s.attack.x6().shots, s.attack.x6().level)).collect();
                    key.sort_unstable();
                    if !known.contains(&key) {
                        known.push(key);
                        rows.extend(row(v));
                    }
                }
            }
            out.extend(undominated(rows));
        }
    }
    out.sort_by(|x, y| y.value.total_cmp(&x.value));
    out
}

thread_local! {
    static CHOSEN: RefCell<Option<(usize, Vec<HexAttack>)>> = const { RefCell::new(None) };
}

/// A policy's own choice for the unit whose declaration is published next: a row of `volleys`, or no attack on a structure.
pub fn choose(actor: usize, attacks: Vec<HexAttack>) {
    CHOSEN.with(|c| *c.borrow_mut() = Some((actor, attacks)));
}

/// Check one candidate and bind its turret bearings only if every shot fits.
pub(crate) fn fit_volley(board: &Board, mechs: &[Mech], m: &Mech, d: &mut WeaponDeclaration, attacks: &[HexAttack], limit: i32) -> bool {
    attacks.iter().all(|a| a.x6().kind != bldfire6::AT_GROUND && attack_in(mechs, board, m, a).is_some_and(|tn| tn <= limit))
        && crate::phase_history::check_volley(m, d, attacks).is_ok()
        && crate::mek_turrets::settle_targets(mechs, d, attacks)
}

/// Declaration `d` without the weapons of `attacks`; its twist stands.
fn without(d: &WeaponDeclaration, attacks: &[HexAttack]) -> WeaponDeclaration {
    let taken = attacks.iter().fold(0u32, |m, a| m | 1 << a.w_idx);
    let spotter = crate::spotter_plan::named(d);
    let mut out = crate::spotter_plan::withdraw_weapons(*d, taken);
    if out.weapon_mask != 0 {
        crate::spotter_plan::set_named(&mut out, spotter);
    }
    turned(out, attacks[0].twist)
}

/// `d` in this posture, a torso twist or the facing of a quad's turret.
fn turned(mut d: WeaponDeclaration, posture: i8) -> WeaponDeclaration {
    d.set_posture(posture);
    d
}

/// The unit's attacks on a structure, alone or beside its declaration `d`, which keeps only what still fires. `published`:
/// a policy's choice counts, if it is legal; else the best row, if it is worth more than what it replaces. No row is: none, and
/// `d` as it was. `spotter`: the unit spots, its shots are at +1 (p.70).
pub fn decide(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration, spotter: bool, published: bool) -> Vec<HexAttack> {
    if !board.has_bld() || plain() {
        return vec![];
    }
    decide_with(board, mechs, d, spotter, published, Bound::of_phase())
}

fn decide_with(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration, spotter: bool, published: bool, mut bound: Bound) -> Vec<HexAttack> {
    let i = d.attacker_idx;
    let chosen = if published { CHOSEN.with(|c| c.borrow_mut().take()).filter(|c| c.0 == i) } else { None };
    let limit = 12 - i32::from(spotter);
    if let Some((_, attacks)) = chosen {
        if attacks.is_empty() {
            return attacks;
        }
        // An illegal choice leaves the shared one: no turn is lost by it.
        let mut rest = without(d, &attacks);
        if attacks.iter().all(|a| a.attacker == i) && fit_volley(board, mechs, &mechs[i], &mut rest, &attacks, limit) {
            *d = rest;
            return attacks;
        }
    }
    let now = crate::alternating_turns::declaration_value(board, mechs, d);
    let mut best = (0.0, *d, vec![]);
    if d.weapon_mask != 0 {
        let own = bound.spots.len();
        bound.add(&[*d], &[]); // its own indirect volley at a unit needs its spotter
        let row = volleys_with(board, mechs, i, Some(&*d), &bound).into_iter().find(|v| fit_volley(board, mechs, &mechs[i], d, &v.attacks, limit));
        if let Some(v) = row.filter(|v| v.value > 0.0) {
            best = (v.value, *d, v.attacks);
        }
        bound.spots.truncate(own);
    }
    for v in volleys_with(board, mechs, i, None, &bound) {
        if v.value - now <= best.0 {
            break;
        }
        let mut alone = turned(WeaponDeclaration::hold(i), v.attacks[0].twist);
        if fit_volley(board, mechs, &mechs[i], &mut alone, &v.attacks, limit) {
            best = (v.value - now, alone, v.attacks);
            break;
        }
    }
    *d = best.1;
    best.2
}

/// Outside alternating play: the choice of every unit at once, but for those with attacks in `taken`. `None` if nobody
/// attacks a structure.
pub fn decide_all(board: &Board, mechs: &[Mech], decls: &[WeaponDeclaration], taken: &[HexAttack])
    -> Option<(Vec<WeaponDeclaration>, Vec<HexAttack>)> {
    if !board.has_bld() || plain() {
        return None;
    }
    let mut out = decls.to_vec();
    let mut attacks = vec![];
    for d in out.iter_mut().filter(|d| !taken.iter().any(|a| a.attacker == d.attacker_idx)) {
        let mut bound = Bound::default();
        let others: Vec<_> = decls.iter().filter(|x| x.attacker_idx != d.attacker_idx).copied().collect();
        bound.add(&others, &attacks);
        let spotter = bound.spots.iter().any(|b| b.0 == d.attacker_idx) || decls.iter().any(|x| crate::spotter_plan::named(x) == Some(d.attacker_idx));
        attacks.extend(decide_with(board, mechs, d, spotter, false, bound));
    }
    (!attacks.is_empty()).then_some((out, attacks))
}
