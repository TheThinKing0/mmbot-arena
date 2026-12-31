//! Line of sight, cover, and firing and hit arcs, as MegaMek's `LosEffects`.

use crate::bld6::{GROUND, STRUCTURE};
use crate::bldsight6::{self, Cover};
use crate::hex::{intervening_hexes, rotate_facing, Board, Coord, Hex, InterveningStep};
use crate::x6::Site;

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
    /// The buildings that give the cover, or would if they were not civilian. Only on a board with structures.
    built: Cover,
}

impl PathAccum {
    /// `BUILT`: the board has structures. Without it this is the sight of a board without them, and `h.bld` is not read.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn add_hex<const BUILT: bool>(
        &mut self,
        at: Coord,
        h: Site,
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
        } else if BUILT {
            bldsight6::level(h)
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
        let veils = |top: i8| (top >= a_top && top >= t_top) || (adj_attacker && top >= a_top) || (adj_target && top >= t_top);
        let mut cover = h.cover();
        if BUILT && h.bld.class != 0 {
            match if underwater_combat { 0 } else { bldsight6::intervening(h, veils) } {
                0 => {}
                1 => self.light = self.light.saturating_add(1),
                _ => self.heavy = self.heavy.saturating_add(1),
            }
        } else if !underwater_combat && cover > 0 {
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
        if adj_target && !target_prone && ground == t_top - 1 && a_top <= t_top {
            if BUILT && ground > h.elevation {
                // p.135: a civilian building gives no cover, but a leg hit breaks it. Any other takes the leg hits.
                if h.bld.class == crate::bld6::CIVILIAN {
                    self.built.civilian = Some(at);
                } else {
                    self.hill_cover = true;
                    self.built.building = Some(at);
                }
            } else {
                self.hill_cover = true;
            }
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
    sight(board,attacker,attacker_prone,target,target_prone,GROUNDS,true,&mut None)
}

/// `compute_los` between two units where they stand, on roofs, decks and inside buildings too.
#[inline]
pub fn unit_los(board: &Board, a: &crate::mech::Mech, t: &crate::mech::Mech) -> LosResult {
    place_los(board, crate::bld6::place(a), a.prone, crate::bld6::place(t), t.prone)
}

/// `compute_los` between two places.
#[inline]
pub fn place_los(board: &Board, a: crate::bld6::Place, a_prone: bool, t: crate::bld6::Place, t_prone: bool) -> LosResult {
    sight(board, a.0, a_prone, t.0, t_prone, (a.1, t.1), true, &mut None)
}

/// Sight to a structure itself: enough if its highest level shows (Core p.135). `left`: the side of a line along a hex
/// border (p.56).
pub fn structure_los(board: &Board, a: &crate::mech::Mech, hex: Coord, left: bool) -> LosResult {
    sight_at(board, a.pos, a.prone, hex, true, (crate::bld6::place(a).1, STRUCTURE), left, &mut None, None, (a.is_superheavy(), false), None)
}

/// Cover before `a` itself against `t`, through which no leg-mounted weapon fires (Core p.67). A structure is on the side of a border line that
/// the shot at it takes (`bldfire6::left_side`), which is the other hand seen from there.
pub fn own_cover(board: &Board, a: &crate::mech::Mech, t: &crate::mech::Mech) -> bool {
    let place = crate::bld6::place(a).1;
    if crate::bld6::place(t).1 != STRUCTURE {
        return combat_los(board, t, a).partial_cover;
    }
    let left = !crate::bldfire6::left_side(board, a, t.pos);
    sight_at(board, t.pos, false, a.pos, a.prone, (STRUCTURE, place), left, &mut None, None, (false, a.is_superheavy()), None).partial_cover
}

/// The buildings that leg hits of an attack by `a` on `t` strike, on the sight line of `combat_los`.
pub fn struck_cover(board: &Board, a: &crate::mech::Mech, t: &crate::mech::Mech) -> Cover {
    let mut struck = Cover::default();
    if board.has_bld() {
        let air = air_of(board, t);
        sight_x::<true>(board, a.pos, a.prone, t.pos, t.prone && air.is_none(), stands(a, t), a.id < t.id, &mut None, air,
            (a.is_superheavy(), t.is_superheavy() && air.is_none()), &mut struck, None, None, None);
    }
    struck
}

/// Both on the ground of their hexes.
const GROUNDS: (u8, u8) = (GROUND, GROUND);
#[inline(always)]
fn stands(a: &crate::mech::Mech, b: &crate::mech::Mech) -> (u8, u8) {
    (crate::bld6::place(a).1, crate::bld6::place(b).1)
}

/// The level of a target in the air for a death from above (Core p.79).
#[inline(always)]
fn air_of(board: &Board, b: &crate::mech::Mech) -> Option<i8> {
    crate::charge_dfa::air_level(board,b).filter(|_|crate::attack_rules::on(crate::attack_rules::AIRBORNE_IS_DRY))
}

/// Target-only sight uses the full sheet's base and height. Levels in PathAccum
/// are exclusive upper bounds, whereas an Entity height is inclusive.
pub fn target_los(board: &Board, attacker: Coord, prone: bool, pose: crate::unit::Pose) -> LosResult {
    target_los_from(board, (attacker, crate::bld6::GROUND), prone, false, pose)
}

/// Where a unit that is no Mek stands in its hex: a structure holds it, or carries it on its roof.
pub fn pose_stand(board: &Board, at: Coord, elevation: i16) -> u8 {
    use crate::bld6::{ground_stand, BRIDGE, GROUND, INSIDE, ROOF};
    if !board.has_bld() { return GROUND; }
    let h = board.site(at);
    if h.bld.class == 0 { return GROUND; }
    if h.bld.kind == BRIDGE {
        if !crate::bldbridge6::enabled() { return ground_stand(h); }
        return match elevation.cmp(&i16::from(h.bld.deck)) {
            std::cmp::Ordering::Less => crate::bld6::UNDER,
            std::cmp::Ordering::Equal => crate::bld6::DECK,
            std::cmp::Ordering::Greater => GROUND,
        };
    }
    match elevation.cmp(&i16::from(h.bld.levels)) {
        std::cmp::Ordering::Less => INSIDE,
        std::cmp::Ordering::Equal => ROOF,
        std::cmp::Ordering::Greater => GROUND,
    }
}

/// As `target_los`; the attacker has a place in its hex (`bld6::place`), and `big` is one three levels high.
pub fn target_los_from(board: &Board, (attacker, stand): crate::bld6::Place, prone: bool, big: bool, pose: crate::unit::Pose) -> LosResult {
    let Some(target) = pose.hex.filter(|&p| board.in_bounds(p)) else { return LosResult::default() };
    let surface = board.get(target).elevation;
    let end = crate::other_targets::sight(i32::from(surface), pose);
    let Ok(top) = i8::try_from(end.top + 1) else { return LosResult::default() };
    let Ok(base) = i8::try_from(end.base) else { return LosResult::default() };
    let air = (pose.elevation > 0).then_some(base);
    if board.has_bld() {
        let there = pose_stand(board, target, pose.elevation);
        let air = air.filter(|_| there == crate::bld6::GROUND);
        return sight_x::<true>(board, attacker, prone, target, pose.height == 0, (stand, there), true, &mut None, air, (big, false),
            &mut Cover::default(), None, Some((base, top)), None);
    }
    sight_x::<false>(board, attacker, prone, target, pose.height == 0, GROUNDS, true, &mut None, air, (big, false), &mut Cover::default(),
        None, Some((base, top)), None)
}

/// Full sheets can have both endpoints above ground. Use the same building and water rules as target_los_from.
pub fn flight_los(board: &Board, from: crate::unit::Pose, to: crate::unit::Pose) -> LosResult {
    let (Some(a), Some(b)) = (from.hex, to.hex) else { return LosResult::default() };
    if !board.in_bounds(a) || !board.in_bounds(b) { return LosResult::default() }
    let bounds = |at, pose| {
        let s = crate::other_targets::sight(i32::from(board.get(at).elevation), pose);
        Some((i8::try_from(s.base).ok()?, i8::try_from(s.top + 1).ok()?))
    };
    let (Some(start), Some(end)) = (bounds(a, from), bounds(b, to)) else { return LosResult::default() };
    let stands = (pose_stand(board, a, from.elevation), pose_stand(board, b, to.elevation));
    let air = (to.elevation > 0 && stands.1 == GROUND).then_some(end.0);
    sight_x::<true>(board, a, from.height == 0, b, to.height == 0, stands, true, &mut None,
        air, (false, false), &mut Cover::default(), None, Some(end), Some(start))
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
    if a.is_superheavy() || t.is_superheavy() || crate::game_rules::on(crate::game_rules::PLANNERS_SEE_DRY) && crate::charge_dfa::airborne(t) {
        combat_los(board, a, t)
    } else {
        unit_los(board, a, t)
    }
}

pub fn combat_los(board:&Board,a:&crate::mech::Mech,b:&crate::mech::Mech)->LosResult {
    unit_sight(board,a,b,&mut None)
}
fn unit_sight(board:&Board,a:&crate::mech::Mech,b:&crate::mech::Mech,last_split:&mut Option<Coord>)->LosResult {
    let air=air_of(board,b);
    sight_at(board,a.pos,a.prone,b.pos,b.prone && air.is_none(),stands(a,b),a.id < b.id,last_split,air,(a.is_superheavy(),b.is_superheavy() && air.is_none()),None)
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
    let built=|c:Coord| board.has_bld() && board.bld(c).class!=0;
    let near=|c:Coord| if !board.in_bounds(c) || from.distance(c)>range { 0 }
        else if built(c) { i32::from(board.get(c).haze) } else { crate::probe::smoke(board.get(c)) };
    if steps.iter().all(|s| near(s.primary)==0 && s.alt.map_or(true,|c| near(c)==0)) { return 0; }
    let air=air_of(board,b);
    let low=a.id==b.id || b.prone && air.is_none();
    let (from_a,to_b)=stands(a,b);
    let whole=to_b==STRUCTURE;
    let mut split=None;
    // A synthetic hex target shares its viewer identity. A controlled Mek at the same coordinate must still use the
    // controlled-unit line, and the line to a structure has a side of its own.
    let side=if a.id==b.id && !whole {board.hex_side(a,b.pos)} else {0};
    let prefer_left=if whole { crate::bldfire6::left_side(board,a,b.pos) } else { a.id<=b.id };
    sight_at(board,a.pos,a.prone,b.pos,low,(from_a,to_b),prefer_left,&mut split,air,(a.is_superheavy(),b.is_superheavy() && air.is_none()),
        match side {1=>Some(true),2=>Some(false),_=>None});
    let left=steps.iter().rev().find(|s|s.alt.is_some()).is_some_and(|s|split==Some(s.primary));
    let a_top=crate::bld6::floor_at(board,a.pos,from_a)+a.height_levels() as i8;
    let b_top=if whole { bldsight6::top(board.site(b.pos)) } else { air.unwrap_or(crate::bld6::floor_at(board,b.pos,to_b))+2-i8::from(low)+i8::from(b.is_superheavy() && air.is_none()) };
    steps.iter().map(|s| if left { s.primary } else { s.alt.unwrap_or(s.primary) }).filter(|&c| near(c)!=0).map(|c| {
        let veils=|top:i8| top>=a_top && top>=b_top || a.pos.distance(c)==1 && top>=a_top || b.pos.distance(c)==1 && top>=b_top;
        if built(c) { bldsight6::smoke_between(board.site(c),veils) } else if veils(board.get(c).elevation+2) { near(c) } else { 0 }
    }).sum()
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
    let lb=if zone_border(rel) { left_better_at(board,crate::bld6::place(a),crate::bld6::place(b)) } else { 2 };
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
    // Entity.sideTable uses these heights whatever the postures.
    let _=(attacker_prone,target_prone);
    left_better_at(board,(attacker,GROUND),(target,GROUND))
}
fn left_better_at(board:&Board,a:crate::bld6::Place,t:crate::bld6::Place)->u8 {
    if board.has_bld() { left_better_on::<true>(board,a,t) } else { left_better_on::<false>(board,a,t) }
}
fn left_better_on<const BUILT:bool>(board:&Board,a:crate::bld6::Place,t:crate::bld6::Place)->u8 {
    let (attacker,target)=(a.0,t.0);
    let a_floor=crate::bld6::floor_at(board, attacker, a.1);
    let t_floor=crate::bld6::floor_at(board, target, t.1);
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
            let h=site_on::<BUILT>(board,c);
            let adj_a=attacker.distance(c)==1;
            let adj_t=target.distance(c)==1;
            let mut acc=PathAccum::default();
            acc.add_hex::<BUILT>(c,h,a_top,t_top,t_floor-1,false,adj_a,adj_t,false);
            let cover=adj_a && (if BUILT {bldsight6::cover_level(h)} else {h.elevation})==a_floor+1 && t_top<=a_top;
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
#[allow(clippy::too_many_arguments)]
fn sight(board:&Board,attacker:Coord,attacker_prone:bool,target:Coord,target_prone:bool,
         stands:(u8,u8),prefer_left:bool,last_split:&mut Option<Coord>)->LosResult{
    sight_at(board,attacker,attacker_prone,target,target_prone,stands,prefer_left,last_split,None,(false,false),None)
}

/// As `sight`; `air` is the level of a target in the air. No terrain of its hex covers it. The one place where a board with
/// structures and one without part.
#[allow(clippy::too_many_arguments)]
#[inline]
fn sight_at(board:&Board,attacker:Coord,attacker_prone:bool,target:Coord,target_prone:bool,
            stands:(u8,u8),prefer_left:bool,last_split:&mut Option<Coord>,air:Option<i8>,big:(bool,bool),anonymous:Option<bool>)->LosResult{
    if board.has_bld() {
        return sight_x::<true>(board,attacker,attacker_prone,target,target_prone,stands,prefer_left,last_split,air,big,&mut Cover::default(),anonymous,None, None);
    }
    sight_x::<false>(board,attacker,attacker_prone,target,target_prone,GROUNDS,prefer_left,last_split,air,big,&mut Cover::default(),anonymous,None, None)
}

#[inline(always)]
fn site<const BUILT: bool>(board: &Board, c: Coord) -> Site {
    if BUILT { board.site(c) } else { Site::bare(board.get(c)) }
}

/// The same for a hex on a line, which may lie beside the board.
#[inline(always)]
fn site_on<const BUILT: bool>(board: &Board, c: Coord) -> Site {
    if board.in_bounds(c) { site::<BUILT>(board, c) } else { Site::bare(Hex::default()) }
}

/// `sight_at`. `endpoint` is the base and the exclusive top of a target that is no Mek. The flags: superheavy, a level taller (Core p.240). `stands`: where in its hex each end stands (`bld6`), or `STRUCTURE`. `struck`: the buildings that take leg hits.
/// `anonymous`: the left side of a line to an uncontrolled hex, or not (Core p.56).
#[allow(clippy::too_many_arguments)]
fn sight_x<const BUILT: bool>(board:&Board,attacker:Coord,attacker_prone:bool,target:Coord,target_prone:bool,
         stands:(u8,u8),prefer_left:bool,last_split:&mut Option<Coord>,air:Option<i8>,(a_big,t_big):(bool,bool),struck:&mut Cover,anonymous:Option<bool>,endpoint:Option<(i8,i8)>,origin:Option<(i8,i8)>)->LosResult{
    // A unit in the air is neither on a roof nor inside.
    let stands = if BUILT && air.is_some() { (stands.0, GROUND) } else { stands };
    if BUILT && bldsight6::floor_between(board, (attacker, stands.0), (target, stands.1)) {
        return LosResult::default();
    }
    if attacker == target {
        return LosResult {
            has_los: true,
            ..Default::default()
        };
    }

    let a_hex = site::<BUILT>(board, attacker);
    let t_hex = site::<BUILT>(board, target);
    let a_floor = if let Some(start) = origin { start.0 } else if BUILT { crate::bld6::hex_floor(a_hex, stands.0) } else { a_hex.floor_elevation() };
    let t_floor = endpoint.map_or_else(|| air.unwrap_or(if BUILT { crate::bld6::hex_floor(t_hex, stands.1) } else { t_hex.floor_elevation() }), |end| end.0);
    let a_height: i8 = 2 + i8::from(a_big) - i8::from(attacker_prone);
    let t_height: i8 = 2 + i8::from(t_big) - i8::from(target_prone);
    // The end that is a structure reaches as high as its highest level.
    let a_top = if let Some(start) = origin { start.1 } else if BUILT && stands.0 == STRUCTURE { bldsight6::top(a_hex) } else { a_floor + a_height };
    let t_top = if let Some(end) = endpoint { end.1 } else if BUILT && stands.1 == STRUCTURE { bldsight6::top(t_hex) } else { t_floor + t_height };

    let (a_water, t_depth) = if BUILT { (bldsight6::depth(a_hex, stands.0), bldsight6::depth(t_hex, stands.1)) } else { (a_hex.water, t_hex.water) };
    let a_water = if origin.is_some_and(|start| start.0 >= a_hex.elevation) { 0 } else { a_water };
    let a_submerged = a_water >= a_height as u8;
    let t_water = if air.is_some() || endpoint.is_some_and(|end| end.0 >= t_hex.elevation) { 0 } else { t_depth };
    let t_submerged = t_water >= t_height as u8;
    // An underwater line may join a submerged biped and a standing one's wet legs, but not a dry endpoint.
    let underwater_combat = a_submerged || t_submerged;
    if underwater_combat && (a_water == 0 || t_water == 0) {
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

        let h1 = site_on::<BUILT>(board, step.primary);

        if let Some(alt_c) = step.alt {
            any_split = true;
            let adj_att_2 = step.near & NEAR_FIRST << 2 != 0;
            let adj_tgt_2 = step.near & NEAR_LAST << 2 != 0;
            let h2 = site_on::<BUILT>(board, alt_c);
            if !board.in_bounds(step.primary) {edge_side=Some(false)}
            else if !board.in_bounds(alt_c) {edge_side=Some(true)}
            left_end=Some(step.primary);
            right_end=Some(alt_c);
            let near_start=|h:Site,adj:bool|adj && !attacker_prone && t_top<=a_top &&
                (if underwater_combat {h.floor_elevation()} else if BUILT {bldsight6::cover_level(h)} else {h.elevation})==a_top-1;
            left_rear|=near_start(h1,adj_att_1);
            right_rear|=near_start(h2,adj_att_2);
            left_acc.add_hex::<BUILT>(
                step.primary, h1, a_top, t_top, t_floor, target_prone, adj_att_1, adj_tgt_1, underwater_combat,
            );
            right_acc.add_hex::<BUILT>(
                alt_c, h2, a_top, t_top, t_floor, target_prone, adj_att_2, adj_tgt_2, underwater_combat,
            );
        } else {
            common.add_hex::<BUILT>(
                step.primary, h1, a_top, t_top, t_floor, target_prone, adj_att_1, adj_tgt_1, underwater_combat,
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
        // p.56: the side of a line to a structure is not the defender's to choose.
        let left=edge_side.or(anonymous).unwrap_or(if BUILT && stands.1==STRUCTURE {prefer_left} else {l>r || l==r&&prefer_left});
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
        if BUILT {
            total.built.building = total.built.building.or(pick.built.building);
            total.built.civilian = total.built.civilian.or(pick.built.civilian);
        }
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
    let water_partial_cover = !underwater_combat && !target_prone && t_water == (t_height - 1) as u8;
    // pp.66, 136: a unit that stands inside a Level 1 building has cover, one inside a taller one +2.
    let (half_hidden, hidden) = if BUILT {
        (bldsight6::half_hidden(t_hex, stands.1, target_prone, t_big), bldsight6::hidden(t_hex, stands.1, target_prone, t_big))
    } else {
        (false, false)
    };
    let partial_cover = total.hill_cover || water_partial_cover || half_hidden;
    if BUILT {
        *struck = total.built;
        if half_hidden {
            struck.building = Some(target);
        }
    }

    // The target hex's woods do not count toward the 3 points that block.
    let target_woods = if underwater_combat || air.is_some() {
        0
    } else if BUILT {
        bldsight6::target_cover(t_hex, stands.1, target_prone && !t_big)
    } else if t_big && t_hex.low {
        t_hex.haze
    } else {
        t_hex.shelter(target_prone)
    };

    let modifier = (intervening_woods_mod as i32)
        + (target_woods as i32)
        + if partial_cover { 1 } else { 0 }
        + if hidden { 2 } else { 0 };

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
    Some(fill_arcs(slot, origin, other))
}

/// Out of the way of its callers, which read a table word: inlined, its angles cost each call the saving of ten registers.
#[cold]
#[inline(never)]
fn fill_arcs(slot: &std::sync::atomic::AtomicU32, origin: Coord, other: Coord) -> u32 {
    let mut made = 1u32 << 31;
    for facing in 0..6u8 {
        made |= (relative_arc_made(origin, facing, other) as u32) << (2 * facing);
        let rel = origin.relative_angle_deg(facing, other);
        made |= (if zone_border(rel) { 4 } else { zone_from_angle(rel, 2) as u32 }) << (12 + 3 * facing);
    }
    slot.store(made, std::sync::atomic::Ordering::Relaxed);
    made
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

#[cold]
#[inline(never)]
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
    let eff_facing = rotate_facing(facing, if (-2..=3).contains(&torso_twist) {torso_twist} else {torso_twist.clamp(-1,1)});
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
    hit_arc_by_angle(target, target_facing, attacker)
}

#[inline(never)]
fn hit_arc_by_angle(target: Coord, target_facing: u8, attacker: Coord) -> Arc {
    let rel = target.relative_angle_deg(target_facing, attacker);
    if !zone_border(rel) {
        return zone_from_angle(rel, 2);
    }
    // The line is worked out once for each pair of hexes on the registered board.
    let key = (target, target_facing, attacker);
    let h = [target.x, target.y, attacker.x, attacker.y].iter().fold(u64::from(target_facing), |h, &v| (h ^ u64::from(v as u16)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29));
    let at = (h.wrapping_mul(0xd6e8_feb8_6659_fd93) >> 54) as usize;
    let rules = crate::move_rules::on(crate::move_rules::BORDER_HIT_ZONE);
    let kept = BORDER_ZONES.with(|z| z.borrow().get(at).copied().flatten().filter(|k| k.0 == key && k.1 == rules));
    let arc = kept.map_or_else(|| border_zone(target, target_facing, attacker, rel), |k| k.2);
    #[cfg(feature = "check_hits")]
    assert_eq!(arc, border_zone(target, target_facing, attacker, rel));
    if kept.is_none() {
        BORDER_ZONES.with(|z| {
            let z = &mut *z.borrow_mut();
            z.resize(1024, None);
            z[at] = Some((key, rules, arc));
        });
    }
    if arc != zone_from_angle(rel, 2) {
        count_rule(RULE_ZONE);
    }
    arc
}

type BorderZone = ((Coord, u8, Coord), bool, Arc);

fn border_zone(target: Coord, target_facing: u8, attacker: Coord, rel: f64) -> Arc {
    // On a border take the choice from the registered board, if the two unit orders agree on it.
    if crate::move_rules::on(crate::move_rules::BORDER_HIT_ZONE) {
        let by_line = MODEL_BOARD.with(|b| match b.borrow().as_ref() {
            Some(board) if board.in_bounds(attacker) && board.in_bounds(target) => {
                let side = |prefer_left: bool| {
                    let mut split = None;
                    sight(board, attacker, false, target, false, GROUNDS, prefer_left, &mut split);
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
            return arc;
        }
    }
    let lb = MODEL_BOARD.with(|b| match b.borrow().as_ref() {
        Some(board) if board.in_bounds(attacker) && board.in_bounds(target) => {
            left_better(board, attacker, false, target, false)
        }
        _ => 2,
    });
    zone_from_angle(rel, lb)
}

thread_local! {
    static MODEL_BOARD: std::cell::RefCell<Option<Board>> = std::cell::RefCell::new(None);
    /// `border_zone` of pairs of hexes on that board.
    static BORDER_ZONES: std::cell::RefCell<Vec<Option<BorderZone>>> = const { std::cell::RefCell::new(Vec::new()) };
    static RULE_COUNTS: std::cell::Cell<[u32; 3]> = std::cell::Cell::new([0; 3]);
}

/// Register the board this thread plays, for `hit_arc`. Call at the start of every game; `None` clears it. Resolution
/// never reads it.
pub fn set_model_board(board: Option<&Board>) {
    swap_model_board(board.cloned());
}

/// The only way to change the registered board: the zones kept for the old one go with it, unless the new one is the same, as it is
/// for every simulated round of a search.
fn swap_model_board(board: Option<Board>) -> Option<Board> {
    MODEL_BOARD.with(|b| {
        let old = b.replace(board);
        if !matches!((&old, &*b.borrow()), (Some(old), Some(new)) if crate::menu_memo::same_board(old, new)) {
            BORDER_ZONES.with(|z| z.borrow_mut().clear());
        }
        old
    })
}

#[cfg(test)]
#[test]
fn border_zones_go_with_their_board() {
    let open = Board::new_flat(12, 12);
    let ask = || (0..12).flat_map(|x| (0..12).map(move |y| Coord::new(x, y))).filter(|&c| c != Coord::new(6, 6))
        .flat_map(|c| (0..6).map(move |f| hit_arc(Coord::new(6, 6), f, c))).collect::<Vec<_>>();
    let mut differ = 0;
    // Beside the target a hill stands on one side of a divided line.
    for c in (0..6).map(|d| Coord::new(6, 6).neighbor(d)) {
        let mut hill = open.clone();
        hill.get_mut(c).elevation = 4;
        // Each board alone, on a thread that has seen no other.
        let alone = |b: &Board| std::thread::scope(|s| s.spawn(|| { set_model_board(Some(b)); ask() }).join().unwrap());
        let (plain, steep) = (alone(&open), alone(&hill));
        set_model_board(Some(&open));
        assert_eq!(ask(), plain);
        let scope = scoped(&hill);
        assert_eq!(ask(), steep, "inside a scope");
        drop(scope);
        assert_eq!(ask(), plain, "after it");
        differ += usize::from(plain != steep);
    }
    set_model_board(None);
    assert!(differ > 0, "no hill that turns a zone");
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
    let arc = arcs[usize::from(rotate_facing(leg_facing, if (-2..=3).contains(&torso_twist) {torso_twist} else {torso_twist.clamp(-1,1)}) % 6)];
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
        swap_model_board(std::mem::take(&mut self.model_board));
        RULE_COUNTS.with(|v| v.replace(std::mem::take(&mut self.rule_counts)));
    }
}
pub(crate) fn scoped(board:&Board) -> ScopeGuard {
    ScopeGuard {
        model_board: swap_model_board(Some(board.clone())),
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

/// Unit LOS keeps the owner's automatic choice (RULINGS_V6 line 74).
/// An uncontrolled target instead uses the turn's stored side (Core p.56).
pub(crate) fn anonymous(board:&Board,a:&crate::mech::Mech,at:Coord,side:u8)->LosResult {
    sight_at(board,a.pos,a.prone,at,true,(crate::bld6::place(a).1,GROUND),true,&mut None,None,(a.is_superheavy(),false),match side {
        1=>Some(true),2=>Some(false),_=>None,
    })
}
