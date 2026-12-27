//! Line of sight, cover, and firing and hit arcs, as MegaMek's `LosEffects`.

use crate::hex::{intervening_hexes, rotate_facing, Board, Coord, Hex, InterveningStep};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arc {
    Front = 0,
    Right = 1,
    Left = 2,
    Rear = 3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LosResult {
    pub has_los: bool,
    pub intervening_light: u8,
    pub intervening_heavy: u8,
    pub target_woods: u8,
    pub partial_cover: bool,
    /// Terrain to-hit modifier: intervening woods, target woods, partial cover.
    pub modifier: i32,
}

#[derive(Clone, Copy, Debug, Default)]
struct PathAccum {
    blocked: bool,
    light: u8,
    heavy: u8,
    hill_cover: bool,
}

impl PathAccum {
    fn add_hex(
        &mut self,
        h: Hex,
        a_top: i8,
        t_top: i8,
        t_floor: i8,
        target_prone: bool,
        adj_attacker: bool,
        adj_target: bool,
        underwater_combat: bool,
    ) {
        // Core p.127. An underwater attack cannot cross even a low dry hex.
        if underwater_combat && h.water == 0 {
            self.blocked=true;
            return;
        }
        let ground = if underwater_combat {
            h.floor_elevation()
        } else {
            h.elevation
        };

        if (ground >= a_top && ground >= t_top)
            || (adj_attacker && ground >= a_top)
            || (adj_target && ground >= t_top)
        {
            self.blocked = true;
            return;
        }

        // p.124: smoke is two levels high and counts with woods, at most 2
        let mut cover = h.cover();
        if !underwater_combat && cover > 0 {
            let veils = |top: i8| (top >= a_top && top >= t_top) || (adj_attacker && top >= a_top) || (adj_target && top >= t_top);
            if h.low && !veils(h.woods_top()) {
                cover = h.haze; // over the foliage, through the smoke
            }
            if cover > 0 && veils(if h.low && h.haze == 0 { h.woods_top() } else { h.elevation + 2 }) {
                if cover == 1 {
                    self.light = self.light.saturating_add(1);
                } else {
                    self.heavy = self.heavy.saturating_add(1);
                }
            }
        }

        // Partial cover from an adjacent hill one level up, for a standing target no lower than the attacker.
        if adj_target && !target_prone && ground == t_floor + 1 && a_top <= t_top {
            self.hill_cover = true;
        }
    }

    fn woods_pts(&self) -> u8 {
        self.light.saturating_add(self.heavy.saturating_mul(2))
    }

    /// Severity of one side of a divided line.
    fn severity(&self) -> i32 {
        if self.blocked || self.woods_pts() >= 3 {
            1000
        } else {
            (self.woods_pts() as i32) + if self.hill_cover { 1 } else { 0 }
        }
    }
}

/// Line of sight between attacker and target.
pub fn compute_los(
    board: &Board,
    attacker: Coord,
    attacker_prone: bool,
    target: Coord,
    target_prone: bool,
) -> LosResult {
    sight(board,attacker,attacker_prone,target,target_prone,true,&mut None)
}

/// A hex between the two, on either side of a divided line, has no water of Depth 1.
pub(crate) fn leaves_the_water(board: &Board, a: Coord, b: Coord) -> bool {
    let dry = |c: Coord| board.in_bounds(c) && board.get(c).water == 0;
    let mut found = false;
    crate::hex::sight_line(a, b, |s| {
        found = dry(s.primary) || s.alt.is_some_and(dry);
        !found
    });
    found
}

// A fire planner's line of sight. A DFA attacker in the air stands in no water (Core p.79).
pub fn fire_los(board: &Board, a: &crate::mech::Mech, t: &crate::mech::Mech) -> LosResult {
    if crate::game_rules::on(crate::game_rules::PLANNERS_SEE_DRY) && crate::charge_dfa::airborne(t) {
        combat_los(board, a, t)
    } else {
        compute_los(board, a.pos, a.prone, t.pos, t.prone)
    }
}

pub fn combat_los(board:&Board,a:&crate::mech::Mech,b:&crate::mech::Mech)->LosResult {
    unit_sight(board,a,b,&mut None)
}
fn unit_sight(board:&Board,a:&crate::mech::Mech,b:&crate::mech::Mech,last_split:&mut Option<Coord>)->LosResult {
    let air=crate::charge_dfa::air_level(board,b).filter(|_|crate::attack_rules::on(crate::attack_rules::AIRBORNE_IS_DRY));
    sight_x(board,a.pos,a.prone,b.pos,b.prone && air.is_none(),a.id < b.id,last_split,air)
}
/// The end of the split part of `combat_los`'s line that it chose; `None` without a split.
pub(crate) fn chosen_side(board:&Board,a:&crate::mech::Mech,b:&crate::mech::Mech)->Option<Coord> {
    let mut split=None;
    unit_sight(board,a,b,&mut split);
    split
}
pub fn combat_arc_candidate(board:&Board,a:&crate::mech::Mech,b:&crate::mech::Mech)->Arc {
    let mut final_split=None;
    unit_sight(board,a,b,&mut final_split);
    // Core p.73. The last hexside the attack crosses, whatever the torso twist.
    let incoming=final_split.unwrap_or_else(||b.pos.neighbor(b.pos.direction_to(a.pos)));
    relative_arc(b.pos,b.facing,incoming)
}

/// Smoke points that the line of sight from `a` to `b` counts in hexes within `range` of `from`. In a hex attack `b` is a
/// copy of `a` that stands for the hex, one level high.
pub(crate) fn smoke_on_line(board:&Board,a:&crate::mech::Mech,b:&crate::mech::Mech,from:Coord,range:i32)->i32 {
    if a.pos==b.pos { return 0; }
    let mut steps=[InterveningStep{primary:a.pos,alt:None};64];
    let steps=intervening_hexes(a.pos,b.pos,&mut steps);
    let near=|c:Coord| if board.in_bounds(c) && from.distance(c)<=range { crate::probe::smoke(board.get(c)) } else { 0 };
    if steps.iter().all(|s| near(s.primary)==0 && s.alt.map_or(true,|c| near(c)==0)) { return 0; }
    let air=crate::charge_dfa::air_level(board,b).filter(|_|crate::attack_rules::on(crate::attack_rules::AIRBORNE_IS_DRY));
    let low=a.id==b.id || b.prone && air.is_none();
    let mut split=None;
    sight_x(board,a.pos,a.prone,b.pos,low,a.id<=b.id,&mut split,air);
    let left=steps.iter().rev().find(|s|s.alt.is_some()).is_some_and(|s|split==Some(s.primary));
    let a_top=board.get(a.pos).floor_elevation()+if a.prone {1} else {2};
    let b_top=air.unwrap_or(board.get(b.pos).floor_elevation())+if low {1} else {2};
    steps.iter().map(|s| if left { s.primary } else { s.alt.unwrap_or(s.primary) }).filter(|&c| board.in_bounds(c) && {
        let top=board.get(c).elevation+2; // smoke
        top>=a_top && top>=b_top || a.pos.distance(c)==1 && top>=a_top || b.pos.distance(c)==1 && top>=b_top
    }).map(near).sum()
}

/// Hit zone of target `b` for an attack from `a` (Core p.73). On a border between two zones the defender's choice
/// (`left_better`) decides.
pub fn combat_arc(board:&Board,a:&crate::mech::Mech,b:&crate::mech::Mech)->Arc {
    if a.pos==b.pos { return Arc::Front; }
    let rel=b.pos.relative_angle_deg(b.facing,a.pos);
    // Core pp.56, 73: on a border the sight line chosen for the attack fixes its direction too.
    if crate::move_rules::on(crate::move_rules::BORDER_HIT_ZONE) && zone_border(rel) {
        let mut split=None;
        unit_sight(board,a,b,&mut split);
        if let Some(incoming)=split {
            return relative_arc(b.pos,b.facing,incoming);
        }
        // no side selected: the undivided line is blocked
    }
    let lb=if zone_border(rel) { left_better(board,a.pos,a.prone,b.pos,b.prone) } else { 2 };
    zone_from_angle(rel,lb)
}

#[inline]
fn zone_fa(rel:f64)->f64 { crate::hex::rem_360(crate::hex::rem_360(rel)+360.0) }

/// True when the attack direction lies on a border between two hit zones.
#[inline]
pub fn zone_border(rel:f64)->bool {
    let fa=zone_fa(rel);
    [90.0,150.0,210.0,270.0].iter().any(|d|(fa-d).abs()<1e-6)
}

/// MegaMek's `Entity.sideTable` for a biped. `rel` = clockwise degrees from the target's facing to the attacker;
/// `left_better` (0 right, 1 left, 2 equal) is read only at 90, 150, 210 and 270.
pub fn zone_from_angle(rel:f64,left_better:u8)->Arc {
    let fa=zone_fa(rel);
    let at=|d:f64|(fa-d).abs()<1e-6;
    if at(90.0) { return if left_better==1 {Arc::Right} else {Arc::Front}; }
    if at(150.0) { return if left_better==1 {Arc::Rear} else {Arc::Right}; }
    if at(210.0) { return if left_better==0 {Arc::Rear} else {Arc::Left}; }
    if at(270.0) { return if left_better==0 {Arc::Left} else {Arc::Front}; }
    if fa>90.0 && fa<150.0 { Arc::Right }
    else if fa>150.0 && fa<210.0 { Arc::Rear }
    else if fa>210.0 && fa<270.0 { Arc::Left }
    else { Arc::Front }
}

/// Which side of a divided line is better for the defender: 0 right, 1 left, 2 equal, seen from the attacker.
pub fn left_better(board:&Board,attacker:Coord,attacker_prone:bool,target:Coord,target_prone:bool)->u8 {
    let a_hex=board.get(attacker);
    let t_hex=board.get(target);
    let a_floor=a_hex.floor_elevation();
    let t_floor=t_hex.floor_elevation();
    // Entity.sideTable uses these heights whatever the postures.
    let _=(attacker_prone,target_prone);
    let a_top=a_floor+2;
    let t_top=t_floor+1;
    let mut steps=[InterveningStep{primary:Coord::new(0,0),alt:None};64];
    let steps=intervening_hexes(attacker,target,&mut steps);
    let (ax,ay)=attacker.to_world();
    let (tx,ty)=target.to_world();
    let (dx,dy)=(tx-ax,ty-ay);
    let (mut lt,mut rt)=(0i64,0i64);
    for step in steps.iter() {
        let Some(alt)=step.alt else { continue };
        let (px,py)=step.primary.to_world();
        // y grows downward: a negative cross product is on the attacker's left.
        let primary_left=dx*(py-ay)-dy*(px-ax)<0.0;
        let (lc,rc)=if primary_left {(step.primary,alt)} else {(alt,step.primary)};
        let value=|c:Coord|->(i64,bool) {
            let h=if board.in_bounds(c) { board.get(c) } else { Hex::default() };
            let adj_a=attacker.distance(c)==1;
            let adj_t=target.distance(c)==1;
            let mut acc=PathAccum::default();
            acc.add_hex(h,a_top,t_top,t_floor-1,false,adj_a,adj_t,false);
            let cover=adj_a && h.elevation==a_floor+1 && t_top<=a_top;
            // A target at height 0 cannot have partial cover.
            acc.hill_cover=false;
            (i64::from(acc.severity()),cover)
        };
        let (lv,lcover)=value(lc);
        let (rv,_)=value(rc);
        if lv>rv || (lv==rv && lcover) { lt+=lv } else { rt+=rv }
    }
    // A side that is blocked or holds 3+ woods points is impossible; two impossible sides are equal.
    if crate::move_rules::on(crate::move_rules::BORDER_HIT_ZONE) {
        let cap=|v:i64| if v>=3 {i64::MAX} else {v};
        let (l,r)=(cap(lt),cap(rt));
        return if l>r {1} else if l<r {0} else {2};
    }
    if lt>rt {1} else if lt<rt {0} else {2}
}
fn sight(board:&Board,attacker:Coord,attacker_prone:bool,target:Coord,target_prone:bool,
         prefer_left:bool,last_split:&mut Option<Coord>)->LosResult{
    sight_x(board,attacker,attacker_prone,target,target_prone,prefer_left,last_split,None)
}

/// As `sight`; `air` is the level of a target in the air. No terrain of its hex covers it.
#[allow(clippy::too_many_arguments)]
fn sight_x(board:&Board,attacker:Coord,attacker_prone:bool,target:Coord,target_prone:bool,
         prefer_left:bool,last_split:&mut Option<Coord>,air:Option<i8>)->LosResult{
    if attacker == target {
        return LosResult {
            has_los: true,
            ..Default::default()
        };
    }

    let a_hex = board.get(attacker);
    let t_hex = board.get(target);
    let a_floor = a_hex.floor_elevation();
    let t_floor = air.unwrap_or(t_hex.floor_elevation());
    let a_height: i8 = if attacker_prone { 1 } else { 2 };
    let t_height: i8 = if target_prone { 1 } else { 2 };
    let a_top = a_floor + a_height;
    let t_top = t_floor + t_height;

    let a_submerged = a_hex.water >= 2 || (attacker_prone && a_hex.water >= 1);
    let t_water = if air.is_some() { 0 } else { t_hex.water };
    let t_submerged = t_water >= 2 || (target_prone && t_water >= 1);
    // An underwater line may join a submerged biped and a standing one's wet legs, but not a dry endpoint.
    let underwater_combat = a_submerged || t_submerged;
    if underwater_combat && (a_hex.water == 0 || t_water == 0) {
        return LosResult::default()
    }

    let mut common = PathAccum::default();
    let mut left_acc = PathAccum::default();
    let mut right_acc = PathAccum::default();
    let mut any_split = false;
    let (mut left_rear,mut right_rear)=(false,false);
    let (mut left_end,mut right_end)=(None,None);
    let mut edge_side=None;

    crate::hex::sight_line(attacker, target, |step| {
        use crate::hex::{NEAR_FIRST, NEAR_LAST};
        let adj_att_1 = step.near & NEAR_FIRST != 0;
        let adj_tgt_1 = step.near & NEAR_LAST != 0;

        let h1 = if board.in_bounds(step.primary) {
            board.get(step.primary)
        } else {
            Hex::default()
        };

        if let Some(alt_c) = step.alt {
            any_split = true;
            let adj_att_2 = step.near & NEAR_FIRST << 2 != 0;
            let adj_tgt_2 = step.near & NEAR_LAST << 2 != 0;
            let h2 = if board.in_bounds(alt_c) {
                board.get(alt_c)
            } else {
                Hex::default()
            };
            if !board.in_bounds(step.primary) {edge_side=Some(false)}
            else if !board.in_bounds(alt_c) {edge_side=Some(true)}
            left_end=Some(step.primary);
            right_end=Some(alt_c);
            let near_start=|h:Hex,adj:bool|adj && !attacker_prone && t_top<=a_top &&
                (if underwater_combat {h.floor_elevation()} else {h.elevation})==a_floor+1;
            left_rear|=near_start(h1,adj_att_1);
            right_rear|=near_start(h2,adj_att_2);
            left_acc.add_hex(
                h1, a_top, t_top, t_floor, target_prone, adj_att_1, adj_tgt_1, underwater_combat,
            );
            right_acc.add_hex(
                h2, a_top, t_top, t_floor, target_prone, adj_att_2, adj_tgt_2, underwater_combat,
            );
        } else {
            common.add_hex(
                h1, a_top, t_top, t_floor, target_prone, adj_att_1, adj_tgt_1, underwater_combat,
            );
        }
        // A line blocked in a step of one hex, with no step of two hexes so far, has none at all (`sight_line`): no side
        // is chosen and nothing further can unblock it, so the answer is known.
        !(common.blocked && !any_split)
    });

    // A divided line takes the side that is worse for the attacker
    let mut total = common;
    if any_split {
        // Compare both ends of the line, so that the reversed query chooses the same side.
        let l=left_acc.severity()+i32::from(left_rear);
        let r=right_acc.severity()+i32::from(right_rear);
        let left=edge_side.unwrap_or(l>r || l==r&&prefer_left);
        // No side is chosen when the undivided part of the line is already blocked.
        let common_blocked = common.blocked || common.woods_pts() >= 3;
        *last_split=if common_blocked && crate::move_rules::on(crate::move_rules::BORDER_HIT_ZONE) { None } else if left {left_end} else {right_end};
        let pick = if left {
            left_acc
        } else {
            right_acc
        };
        total.blocked |= pick.blocked;
        total.light = total.light.saturating_add(pick.light);
        total.heavy = total.heavy.saturating_add(pick.heavy);
        total.hill_cover |= pick.hill_cover;
    }

    if total.blocked {
        return LosResult {
            has_los: false,
            ..Default::default()
        };
    }

    let intervening_woods_mod = total.woods_pts();
    if intervening_woods_mod >= 3 {
        return LosResult {
            has_los: false,
            intervening_light: total.light,
            intervening_heavy: total.heavy,
            ..Default::default()
        };
    }

    // Partial cover: adjacent hill one level up, or standing in Depth 1
    let water_partial_cover = !underwater_combat && !target_prone && t_water == 1;
    let partial_cover = total.hill_cover || water_partial_cover;

    // The target hex's woods do not count toward the 3 points that block.
    let target_woods = if underwater_combat || air.is_some() { 0 } else { t_hex.shelter(target_prone) };

    let modifier = (intervening_woods_mod as i32)
        + (target_woods as i32)
        + if partial_cover { 1 } else { 0 };

    LosResult {
        has_los: true,
        intervening_light: total.light,
        intervening_heavy: total.heavy,
        target_woods,
        partial_cover,
        modifier,
    }
}

// For a pair of hexes and each of the six facings of the first: the arc that holds the second (2 bits a facing, from
// bit 0) and its hit zone when struck from the second (3 bits a facing, from bit 12: the zone, and 4 if the direction
// lies on a border between two zones, which the table does not settle). Bit 31 marks a filled slot. Pairs as in
// `hex::pair_slot`; the arcs and zones are those the calculation gives, which reads only the angle and the facing.
static ARCS: [std::sync::atomic::AtomicU32; crate::hex::PAIR_SLOTS] = [const { std::sync::atomic::AtomicU32::new(0) }; crate::hex::PAIR_SLOTS];

#[inline(always)]
fn kept_arcs(origin: Coord, other: Coord) -> Option<u32> {
    use std::sync::atomic::Ordering::Relaxed;
    let slot = &ARCS[crate::hex::pair_slot(origin, other)?];
    let kept = slot.load(Relaxed);
    if kept != 0 {
        return Some(kept);
    }
    let mut made = 1u32 << 31;
    for facing in 0..6u8 {
        made |= (relative_arc_made(origin, facing, other) as u32) << (2 * facing);
        let rel = origin.relative_angle_deg(facing, other);
        made |= (if zone_border(rel) { 4 } else { zone_from_angle(rel, 2) as u32 }) << (12 + 3 * facing);
    }
    slot.store(made, Relaxed);
    Some(made)
}

#[inline(always)]
fn arc_of(bits: u32) -> Arc {
    match bits & 3 { 0 => Arc::Front, 1 => Arc::Right, 2 => Arc::Left, _ => Arc::Rear }
}

/// Arc of `origin` (facing `facing`) that holds the hex `other`.
#[inline]
pub fn relative_arc(origin: Coord, facing: u8, other: Coord) -> Arc {
    relative_arcs(origin, [facing], other)[0]
}

/// All facings of the same pair share one table word. A salvo needs six,
/// and its compressed cache key needs just the three possible torso facings.
#[inline]
pub fn relative_arcs<const N: usize>(origin: Coord, facings: [u8; N], other: Coord) -> [Arc; N] {
    if origin == other {
        return [Arc::Front; N];
    }
    match kept_arcs(origin, other) {
        Some(kept) => facings.map(|f| arc_of(kept >> (2 * (f % 6)))),
        None => facings.map(|f| relative_arc_made(origin, f, other)),
    }
}

fn relative_arc_made(origin: Coord, facing: u8, other: Coord) -> Arc {
    if origin == other {
        return Arc::Front;
    }
    let rel = origin.relative_angle_deg(facing, other);
    const EPS: f64 = 1e-4;
    if rel.abs() <= 60.0 + EPS {
        Arc::Front
    } else if rel > 0.0 && rel <= 120.0 + EPS {
        Arc::Right
    } else if rel < 0.0 && rel >= -120.0 - EPS {
        Arc::Left
    } else {
        Arc::Rear
    }
}

/// Firing arc from attacker (torso twist -1, 0 or +1) to target.
#[inline]
pub fn firing_arc(attacker: Coord, facing: u8, torso_twist: i8, target: Coord) -> Arc {
    let eff_facing = rotate_facing(facing, torso_twist.clamp(-1, 1));
    relative_arc(attacker, eff_facing, target)
}

/// Hit zone of the target struck from `attacker` (Core p.73), without a board: on a border both sides count as equal.
#[inline]
pub fn hit_arc(target: Coord, target_facing: u8, attacker: Coord) -> Arc {
    if target == attacker {
        return Arc::Front;
    }
    if let Some(kept) = kept_arcs(target, attacker) {
        let zone = kept >> (12 + 3 * (target_facing % 6));
        if zone & 4 == 0 {
            return arc_of(zone);
        }
    }
    let rel = target.relative_angle_deg(target_facing, attacker);
    if !zone_border(rel) {
        return zone_from_angle(rel, 2);
    }
    // On a border take the choice from the registered board, if the two unit orders agree on it.
    if crate::move_rules::on(crate::move_rules::BORDER_HIT_ZONE) {
        let by_line = MODEL_BOARD.with(|b| match b.borrow().as_ref() {
            Some(board) if board.in_bounds(attacker) && board.in_bounds(target) => {
                let side = |prefer_left: bool| {
                    let mut split = None;
                    sight(board, attacker, false, target, false, prefer_left, &mut split);
                    split.map(|incoming| relative_arc(target, target_facing, incoming))
                };
                match (side(true), side(false)) {
                    (Some(x), Some(y)) if x == y => Some(x),
                    _ => None,
                }
            }
            _ => None,
        });
        if let Some(arc) = by_line {
            if arc != zone_from_angle(rel, 2) {
                count_rule(RULE_ZONE);
            }
            return arc;
        }
    }
    let lb = MODEL_BOARD.with(|b| match b.borrow().as_ref() {
        Some(board) if board.in_bounds(attacker) && board.in_bounds(target) => {
            left_better(board, attacker, false, target, false)
        }
        _ => 2,
    });
    let arc = zone_from_angle(rel, lb);
    if arc != zone_from_angle(rel, 2) {
        count_rule(RULE_ZONE);
    }
    arc
}

thread_local! {
    static MODEL_BOARD: std::cell::RefCell<Option<Board>> = std::cell::RefCell::new(None);
    static RULE_COUNTS: std::cell::Cell<[u32; 3]> = std::cell::Cell::new([0; 3]);
}

/// Register the board this thread plays, for `hit_arc`. Call at the start of every game; `None` clears it. Resolution
/// never reads it.
pub fn set_model_board(board: Option<&Board>) {
    MODEL_BOARD.with(|b| *b.borrow_mut() = board.cloned());
}

/// Per-thread counters; no rule reads them.
pub const RULE_SINGLE_SHOT: usize = 0;
pub const RULE_AIMED_SHOT: usize = 1;
pub const RULE_ZONE: usize = 2;

#[inline]
pub fn count_rule(rule: usize) {
    RULE_COUNTS.with(|c| {
        let mut v = c.get();
        v[rule] = v[rule].saturating_add(1);
        c.set(v);
    });
}

pub fn rule_counts() -> [u32; 3] {
    RULE_COUNTS.with(|c| c.get())
}

pub fn reset_rule_counts() {
    RULE_COUNTS.with(|c| c.set([0; 3]));
}

/// `weapon_in_arc` with the arcs that hold the target for each of the attacker's six facings (`relative_arc`).
#[inline]
pub fn weapon_in_arc_known(arcs: &[Arc; 6], leg_facing: u8, torso_twist: i8, loc: usize, rear_mounted: bool) -> bool {
    if loc == 6 || loc == 7 {
        let arc = arcs[usize::from(leg_facing % 6)];
        return if rear_mounted { arc == Arc::Rear } else { arc == Arc::Front };
    }
    let arc = arcs[usize::from(rotate_facing(leg_facing, torso_twist.clamp(-1, 1)) % 6)];
    if rear_mounted {
        return arc == Arc::Rear;
    }
    match loc {
        4 => arc == Arc::Front || arc == Arc::Left,
        5 => arc == Arc::Front || arc == Arc::Right,
        _ => arc == Arc::Front,
    }
}

/// Can a weapon in location `loc` fire at `target`?
#[inline]
pub fn weapon_in_arc(
    attacker: Coord,
    leg_facing: u8,
    torso_twist: i8,
    loc: usize,
    rear_mounted: bool,
    target: Coord,
) -> bool {
    if loc == 6 || loc == 7 {
        let arc = relative_arc(attacker, leg_facing, target);
        return if rear_mounted {
            arc == Arc::Rear
        } else {
            arc == Arc::Front
        };
    }

    let arc = firing_arc(attacker, leg_facing, torso_twist, target);
    if rear_mounted {
        return arc == Arc::Rear;
    }

    match loc {
        4 => arc == Arc::Front || arc == Arc::Left,
        5 => arc == Arc::Front || arc == Arc::Right,
        _ => arc == Arc::Front,
    }
}

pub(crate) struct ScopeGuard {
    model_board: Option<Board>,
    rule_counts: [u32;3],
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        MODEL_BOARD.with(|v| v.replace(std::mem::take(&mut self.model_board)));
        RULE_COUNTS.with(|v| v.replace(std::mem::take(&mut self.rule_counts)));
    }
}
pub(crate) fn scoped(board:&Board) -> ScopeGuard {
    ScopeGuard {
        model_board: MODEL_BOARD.with(|v| v.replace(Some(board.clone()))),
        rule_counts: RULE_COUNTS.with(|v| v.replace([0;3])),
    }
}

#[cfg(test)]
mod table_checks {
    use super::*;

    #[test]
    fn arcs_and_zones_from_the_table_are_the_calculated_ones() {
        for ox in -3..68i16 { for oy in -3..68i16 { for tx in -3..68i16 { for ty in (-3..68i16).step_by(3) {
            let (origin, other) = (Coord::new(ox, oy), Coord::new(tx, ty + (ox + oy + tx).rem_euclid(3)));
            let arcs = relative_arcs(origin, [0, 1, 2, 3, 4, 5], other);
            for facing in 0..6u8 {
                assert_eq!(arcs[facing as usize], relative_arc(origin, facing, other));
                assert_eq!(relative_arc(origin, facing, other), relative_arc_made(origin, facing, other), "{origin:?} {facing} {other:?}");
                if origin != other {
                    let rel = origin.relative_angle_deg(facing, other);
                    if !zone_border(rel) {
                        assert_eq!(hit_arc(origin, facing, other), zone_from_angle(rel, 2), "{origin:?} {facing} {other:?}");
                    }
                }
            }
        } } } }
    }
}
