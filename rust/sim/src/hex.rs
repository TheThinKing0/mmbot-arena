//! Hex grid (odd-q offset, as MegaMek), board parser and random map generator.

use std::fs;
use std::path::Path;
use crate::rng::Rng;

/// 0=N, 1=NE, 2=SE, 3=S, 4=SW, 5=NW.
pub const DIR_N: u8 = 0;
pub const DIR_NE: u8 = 1;
pub const DIR_SE: u8 = 2;
pub const DIR_S: u8 = 3;
pub const DIR_SW: u8 = 4;
pub const DIR_NW: u8 = 5;

/// For even `x` (0-indexed).
const NEIGHBORS_EVEN_X: [(i16, i16); 6] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
    (-1, -1),
];

/// For odd `x` (0-indexed).
const NEIGHBORS_ODD_X: [(i16, i16); 6] = [
    (0, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Coord {
    pub x: i16,
    pub y: i16,
}

impl Coord {
    #[inline(always)]
    pub const fn new(x: i16, y: i16) -> Self {
        Self { x, y }
    }

    /// Offset `(x, y)` to cube `(q, r, s)` with `q + r + s == 0`.
    #[inline(always)]
    pub const fn to_cube(self) -> (i32, i32, i32) {
        let q = self.x as i32;
        let r = (self.y as i32) - (q >> 1);
        let s = -q - r;
        (q, r, s)
    }

    /// Cube back to offset.
    #[inline(always)]
    pub const fn from_cube(q: i32, r: i32) -> Self {
        let x = q as i16;
        let y = (r + (q >> 1)) as i16;
        Self { x, y }
    }

    #[inline(always)]
    pub const fn distance(self, other: Self) -> i32 {
        let (q1, r1, s1) = self.to_cube();
        let (q2, r2, s2) = other.to_cube();
        let dq = (q1 - q2).abs();
        let dr = (r1 - r2).abs();
        let ds = (s1 - s2).abs();
        (dq + dr + ds) / 2
    }

    #[inline(always)]
    pub const fn neighbor(self, dir: u8) -> Self {
        let d = (dir % 6) as usize;
        let (dx, dy) = if (self.x & 1) == 0 {
            NEIGHBORS_EVEN_X[d]
        } else {
            NEIGHBORS_ODD_X[d]
        };
        Self {
            x: self.x + dx,
            y: self.y + dy,
        }
    }

    /// Centre of the hex; circumradius 1, neighbours sqrt(3) apart, +x east, +y south.
    #[inline(always)]
    pub fn to_world(self) -> (f64, f64) {
        const SQRT3: f64 = 1.7320508075688772;
        let px = (self.x as f64) * 1.5;
        let py = SQRT3 * ((self.y as f64) + if (self.x & 1) != 0 { 0.5 } else { 0.0 });
        (px, py)
    }

    /// Direction (0..6) closest to the vector from `self` to `target`.
    pub fn direction_to(self, target: Self) -> u8 {
        if self == target {
            return DIR_N;
        }
        // Degrees clockwise from north.
        let deg = bearing_deg(self, target);
        let norm = rem_360(deg + 360.0 + 30.0);
        ((norm / 60.0) as u8) % 6
    }

    /// Clockwise angle in degrees in `(-180.0, 180.0]` from `facing` (0..6) to `target`.
    pub fn relative_angle_deg(self, facing: u8, target: Self) -> f64 {
        if self == target {
            return 0.0;
        }
        let deg = bearing_deg(self, target);
        let face_deg = (facing % 6) as f64 * 60.0;
        let mut rel = rem_360(deg - face_deg);
        if rel > 180.0 {
            rel -= 360.0;
        } else if rel <= -180.0 {
            rel += 360.0;
        }
        rel
    }
}

/// `v % 360.0`, bit for bit, without the library call where one subtraction is exact.
#[inline(always)]
pub fn rem_360(v: f64) -> f64 {
    if v > -360.0 && v < 360.0 {
        v
    } else if v >= 360.0 && v < 720.0 {
        v - 360.0
    } else if v <= -360.0 && v > -720.0 {
        let r = v + 360.0;
        if r == 0.0 { -0.0 } else { r }
    } else {
        v % 360.0
    }
}

#[inline(always)]
fn bearing_direct(from: Coord, to: Coord) -> f64 {
    let (ax, ay) = from.to_world();
    let (tx, ty) = to.to_world();
    (tx - ax).atan2(-(ty - ay)).to_degrees()
}

// The angle is the same arithmetic on the same numbers for every pair of hexes with the same difference of columns and
// the same two half-rows (twice the row, plus one in an odd column): a hex's world x is its column times 1.5, exact in
// both terms and in their difference, and its world y is computed from its half-row alone. One table for all threads;
// a slot holds the bits of the angle inverted, 0 while empty.
const BEARING_SPAN: u32 = 128;
static BEARINGS: [std::sync::atomic::AtomicU64; (BEARING_SPAN * BEARING_SPAN * BEARING_SPAN) as usize] =
    [const { std::sync::atomic::AtomicU64::new(0) }; (BEARING_SPAN * BEARING_SPAN * BEARING_SPAN) as usize];

pub(crate) const PAIR_SLOTS: usize = (BEARING_SPAN * BEARING_SPAN * BEARING_SPAN) as usize;
/// The place of a pair of hexes in a table of angles, if it has one: every pair there has the same angle.
#[inline(always)]
pub(crate) fn pair_slot(from: Coord, to: Coord) -> Option<usize> {
    let dx = (i32::from(to.x) - i32::from(from.x) + 64) as u32;
    let ya = (2 * i32::from(from.y) + i32::from(from.x & 1) + 8) as u32;
    let yt = (2 * i32::from(to.y) + i32::from(to.x & 1) + 8) as u32;
    ((dx | ya | yt) < BEARING_SPAN).then(|| ((dx * BEARING_SPAN + ya) * BEARING_SPAN + yt) as usize)
}

/// Degrees clockwise from north of the line from one hex centre to another, in [-180, 180].
#[inline]
pub(crate) fn bearing_deg(from: Coord, to: Coord) -> f64 {
    use std::sync::atomic::Ordering::Relaxed;
    let Some(place) = pair_slot(from, to) else { return bearing_direct(from, to) };
    let slot = &BEARINGS[place];
    let kept = slot.load(Relaxed);
    if kept != 0 {
        return f64::from_bits(!kept);
    }
    let deg = bearing_direct(from, to);
    slot.store(!deg.to_bits(), Relaxed);
    deg
}

/// `delta` is -1 for left, +1 for right.
#[inline(always)]
pub const fn rotate_facing(facing: u8, delta: i8) -> u8 {
    ((facing as i8 + delta).rem_euclid(6)) as u8
}

#[inline(always)]
pub const fn opposite_facing(facing: u8) -> u8 {
    (facing + 3) % 6
}

/// Fewest hexside turns between two facings (0..=3).
#[inline(always)]
pub const fn facing_diff(a: u8, b: u8) -> u8 {
    let d = ((a as i8 - b as i8).rem_euclid(6)) as u8;
    if d <= 3 { d } else { 6 - d }
}

/// As MegaMek's `IdealHex.isIntersectedBy`.
#[inline]
fn ideal_hex_center(c: Coord) -> (f64, f64) {
    const X_CONST: f64 = 0.5773502691896257; // tan(pi / 6)
    let ox = (c.x as f64) * X_CONST * 3.0;
    let oy = (c.y as f64) * 2.0 + if (c.x & 1) != 0 { 1.0 } else { 0.0 };
    (ox + X_CONST * 2.0, oy + 1.0)
}

#[inline]
fn turns(x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> i8 {
    let cross = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
    if cross > 1e-6 {
        1
    } else if cross < -1e-6 {
        -1
    } else {
        0
    }
}

#[inline]
fn ideal_hex_intersected(c: Coord, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
    const X_CONST: f64 = 0.5773502691896257;
    let ox = (c.x as f64) * X_CONST * 3.0;
    let oy = (c.y as f64) * 2.0 + if (c.x & 1) != 0 { 1.0 } else { 0.0 };
    let cy = oy + 1.0;

    let vx = [
        ox + X_CONST,
        ox + X_CONST * 3.0,
        ox + X_CONST * 4.0,
        ox + X_CONST * 3.0,
        ox + X_CONST,
        ox,
    ];
    let vy = [oy, oy, cy, oy + 2.0, oy + 2.0, cy];

    let side1 = turns(x0, y0, x1, y1, vx[0], vy[0]);
    if side1 == 0 {
        return true;
    }
    for i in 1..6 {
        let j = turns(x0, y0, x1, y1, vx[i], vy[i]);
        if j == 0 || j != side1 {
            return true;
        }
    }
    false
}

/// One step along a line of sight. If the line runs along a hexside, `primary` is the left hex and `alt` the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterveningStep {
    pub primary: Coord,
    pub alt: Option<Coord>,
}

// The hexes of a line, as steps from its first hex. The line between two hexes is the same shape wherever it lies, for
// a first hex in an even column and for one in an odd column: `lines_are_the_same_everywhere` compares every pair of
// hexes with columns and rows 0 to 63 with the calculation. Other hexes are calculated each time.
const LINE_REACH: i32 = 63;
const LINE_SPAN: usize = (2 * LINE_REACH + 1) as usize;
#[derive(Clone, Copy)]
struct LineStep {
    primary: (i8, i8),
    alt: Option<(i8, i8)>,
    near: u8,
}
/// One step of a line with what the sight rules ask of its hexes. `near`: `NEAR_FIRST` if `primary` is next to the
/// line's first hex, `NEAR_LAST` if next to its last; the same two for `alt`, shifted left by two.
#[derive(Clone, Copy)]
pub struct SightStep {
    pub primary: Coord,
    pub alt: Option<Coord>,
    pub near: u8,
}
pub const NEAR_FIRST: u8 = 1;
pub const NEAR_LAST: u8 = 2;
fn near(from: Coord, to: Coord, primary: Coord, alt: Option<Coord>) -> u8 {
    let of = |c: Coord| u8::from(from.distance(c) == 1) * NEAR_FIRST | u8::from(to.distance(c) == 1) * NEAR_LAST;
    of(primary) | alt.map_or(0, of) << 2
}
static LINES: [std::sync::OnceLock<Box<[LineStep]>>; 2 * LINE_SPAN * LINE_SPAN] =
    [const { std::sync::OnceLock::new() }; 2 * LINE_SPAN * LINE_SPAN];

/// The line's steps from the table, if both hexes are in its part of the map.
#[inline(always)]
fn kept_line(from: Coord, to: Coord) -> Option<&'static [LineStep]> {
    if ((from.x | from.y | to.x | to.y) as u16) >= 64 {
        return None;
    }
    let (dx, dy) = (i32::from(to.x) - i32::from(from.x), i32::from(to.y) - i32::from(from.y));
    let odd = (from.x & 1) as usize;
    Some(LINES[(odd * LINE_SPAN + (dx + LINE_REACH) as usize) * LINE_SPAN + (dy + LINE_REACH) as usize].get_or_init(|| {
        let origin = Coord::new(64 + odd as i16, 64);
        let end = Coord::new(origin.x + dx as i16, origin.y + dy as i16);
        let mut steps = [InterveningStep { primary: origin, alt: None }; 64];
        let steps = intervening_hexes_direct(origin, end, &mut steps);
        let rel = |c: Coord| ((c.x - origin.x) as i8, (c.y - origin.y) as i8);
        steps.iter().map(|s| LineStep { primary: rel(s.primary), alt: s.alt.map(rel), near: near(origin, end, s.primary, s.alt) }).collect()
    }))
}

/// Hexes strictly between `from` and `to`, as MegaMek's `Coords.intervening`.
#[inline]
pub fn intervening_hexes(from: Coord, to: Coord, out: &mut [InterveningStep; 64]) -> std::borrow::Cow<'_, [InterveningStep]> {
    let Some(line) = kept_line(from, to) else { return intervening_hexes_direct(from, to, out) };
    let at = |d: (i8, i8)| Coord::new(from.x + i16::from(d.0), from.y + i16::from(d.1));
    if line.len() > out.len() {
        return line.iter().map(|s| InterveningStep { primary: at(s.primary), alt: s.alt.map(at) }).collect::<Vec<_>>().into();
    }
    for (o, s) in out.iter_mut().zip(line.iter()) {
        *o = InterveningStep { primary: at(s.primary), alt: s.alt.map(at) };
    }
    (&out[..line.len()]).into()
}

/// The steps of `intervening_hexes`, one after another, each with its `near` marks, until `each` answers false.
/// A line has steps with two hexes only if its first step has two.
#[inline(always)]
pub fn sight_line(from: Coord, to: Coord, mut each: impl FnMut(SightStep) -> bool) {
    if let Some(line) = kept_line(from, to) {
        let at = |d: (i8, i8)| Coord::new(from.x + i16::from(d.0), from.y + i16::from(d.1));
        for s in line {
            if !each(SightStep { primary: at(s.primary), alt: s.alt.map(at), near: s.near }) {
                return;
            }
        }
    } else {
        let mut steps = [InterveningStep { primary: from, alt: None }; 64];
        let steps = intervening_hexes_direct(from, to, &mut steps);
        for s in steps.iter() {
            if !each(SightStep { primary: s.primary, alt: s.alt, near: near(from, to, s.primary, s.alt) }) {
                return;
            }
        }
    }
}

fn intervening_hexes_direct(from: Coord, to: Coord, out: &mut [InterveningStep; 64]) -> std::borrow::Cow<'_, [InterveningStep]> {
    if from.distance(to) <= 1 {
        return (&out[..0]).into();
    }

    let (x0, y0) = ideal_hex_center(from);
    let (x1, y1) = ideal_hex_center(to);
    let rad = (x1 - x0).atan2(-(y1 - y0)).rem_euclid(std::f64::consts::TAU);
    let deg = rad.to_degrees();
    let is_divided = ((deg.rem_euclid(60.0)) - 30.0).abs() < 1e-3;

    const HEX_SIDE: f64 = std::f64::consts::PI / 3.0;
    let center_dir = if is_divided {
        (((rad + 0.0001) / HEX_SIDE).round() as i32).rem_euclid(6) as u8
    } else {
        ((rad / HEX_SIDE).round() as i32).rem_euclid(6) as u8
    };
    let dirs = [
        (center_dir + 1) % 6,
        (center_dir + 5) % 6,
        center_dir,
    ];

    // All three directions advance towards the destination. Stream the crossed hexes, pairing
    // [left, right, centre] on divided lines. Only a line that outgrows the scratch array allocates.
    let mut cur = from;
    let mut crossed = std::iter::from_fn(|| {
        let next = dirs.iter().map(|&d| cur.neighbor(d))
            .find(|&c| ideal_hex_intersected(c, x0, y0, x1, y1))?;
        if next == to { return None; }
        cur = next;
        Some(next)
    });
    let mut n = 0;
    let mut long = Vec::new();
    while let Some(primary) = crossed.next() {
        let alt = if is_divided && n % 2 == 0 {
            let Some(right) = crossed.next() else { break };
            Some(right)
        } else { None };
        let step = InterveningStep { primary, alt };
        if n < out.len() {
            out[n] = step;
        } else {
            if n == out.len() { long.extend_from_slice(out); }
            long.push(step);
        }
        n += 1;
    }
    if long.is_empty() { (&out[..n]).into() } else { long.into() }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Hex {
    /// Ground or water surface level; the water's floor is `elevation - water`.
    pub elevation: i8,
    /// 0 = clear, 1 = light woods, 2 = heavy woods.
    pub woods: u8,
    /// Exposed water depth in levels. A unit on intact ice is on the surface.
    pub water: u8,
    /// Core p.124. None for open terrain, Some(0) for ice on land, Some(depth) for ice over water.
    pub ice: Option<u8>,
    /// Rough terrain or rubble (+1 MP).
    pub rough: bool,
    /// Rough terrain beside `rubble`: +1 MP more (Core p.47: the modifiers of stacked terrain are cumulative).
    pub rough_too: bool,
    /// Core p.53: road to road, a level change costs 1 MP less.
    pub road: bool,
    /// Building class; 0 means no building.
    pub building_class: u8,
    pub building_height: u8,
    /// Core pp.102, 123-124: 0 not burning, `FIRE_NEW` set this turn, `FIRE_OLD` burning since an earlier turn or the
    /// mission's start.
    pub fire: u8,
    /// p.124: the mission's smoke, 1 light, 2 heavy.
    pub smoke: u8,
    /// End phases remaining. 3 is fresh, 2 is heavy, 1 is light. Mission smoke stays separate.
    pub smoke_iv: u8,
    /// Expiry of fire on nonflammable ground (Core E27).
    pub inferno_iv: u8,
    /// p.124: the smoke a unit sees: the mission's, one level more in a burning hex, at most 2; 0 under Wind (p.121).
    /// Kept by `fire_smoke`.
    pub haze: u8,
    /// Core p.79: rubble; a girder club can be found here.
    pub rubble: bool,
    /// Core p.127: +1 MP; does not burn.
    pub swamp: bool,
    /// Core p.122: a roll for a ground step with a level change.
    pub sand: bool,
    /// Core p.124: a running 'Mech rolls after a change of facing; does not burn.
    pub mud: bool,
    /// Foliage (Core p.122): the hex's woods are light and one level high.
    pub low: bool,
    /// An ultra sublevel: what enters is destroyed.
    pub pit: bool,
    /// MegaMek prohibits movement and displacement into this terrain.
    pub impassable: bool,
    /// Magma (`ground.rs`): 1 crust, 2 liquid.
    pub magma: u8,
    /// Hazardous liquid, `water` deep.
    pub acid: bool,
    /// Rapids (`ground.rs`): 1 rapids, 2 a torrent.
    pub rapids: u8,
    /// Core p.125: cools a 'Mech; does not burn.
    pub snow: bool,
    /// Core pp.121, 123: rain keeps the hex from being set on fire.
    pub rain: bool,
    /// No smoke even when this hex catches fire later (Core p.121).
    pub wind: bool,
}

impl std::fmt::Debug for Hex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("Hex");
        d.field("elevation", &self.elevation);
        d.field("woods", &self.woods);
        d.field("water", &self.water);
        d.field("ice", &self.ice);
        d.field("rough", &self.rough);
        d.field("rough_too", &self.rough_too);
        d.field("road", &self.road);
        d.field("building_class", &self.building_class);
        d.field("building_height", &self.building_height);
        d.field("fire", &self.fire);
        d.field("smoke", &self.smoke);
        if self.smoke_iv != 0 { d.field("smoke_iv", &self.smoke_iv); }
        if self.inferno_iv != 0 { d.field("inferno_iv", &self.inferno_iv); }
        d.field("haze", &self.haze);
        d.field("rubble", &self.rubble);
        d.field("swamp", &self.swamp);
        d.field("sand", &self.sand);
        d.field("mud", &self.mud);
        d.field("low", &self.low);
        d.field("pit", &self.pit);
        d.field("magma", &self.magma);
        d.field("acid", &self.acid);
        d.field("rapids", &self.rapids);
        d.field("snow", &self.snow);
        d.field("rain", &self.rain);
        if self.impassable { d.field("impassable", &true); }
        d.finish()
    }
}

pub const FIRE_NEW: u8 = 1;
pub const FIRE_OLD: u8 = 2;

impl Hex {
    /// Layout 9/10 terrain flags. Old rows only carried bit 0 (ultra sublevel).
    pub fn recorded_flags(self, floating_crits: bool) -> u8 {
        u8::from(self.pit) | (u8::from(self.impassable) << 1) | (u8::from(floating_crits) << 2)
    }

    /// p.124: woods and smoke for line of sight and attack modifiers, at most 2.
    #[inline(always)]
    pub const fn cover(self) -> u8 {
        let w = if self.woods > 2 { 2 } else { self.woods };
        let s = w + self.haze;
        if s > 2 { if w > 2 { w } else { 2 } } else { s }
    }

    /// A 'Mech here rises above foliage: it stands (Core p.122). Foliage in a water hex, which Core does not have, covers a
    /// standing one too, as MegaMek plays it.
    #[inline(always)]
    pub const fn above_foliage(self, prone: bool) -> bool {
        self.low && !prone && self.water == 0
    }

    /// Woods and smoke modifier for a target in this hex.
    #[inline(always)]
    pub const fn shelter(self, prone: bool) -> u8 {
        if self.above_foliage(prone) { self.haze } else { self.cover() }
    }

    /// MP of rough terrain and rubble, one for each (Core pp.47, 122). Rubble costs nothing `along_road`.
    #[inline(always)]
    pub const fn rough_mp(self, along_road: bool) -> i32 {
        (self.rough && (!self.rubble || self.rough_too)) as i32 + (self.rubble && !along_road) as i32
    }

    /// Level where a BattleMech's feet rest.
    #[inline(always)]
    pub const fn floor_elevation(self) -> i8 {
        self.elevation.saturating_sub(self.water as i8)
    }

    /// Top of the woods (ground + 2, foliage + 1), if any.
    #[inline(always)]
    pub const fn woods_top(self) -> i8 {
        self.elevation + if self.low { 1 } else { 2 }
    }
}

impl<'a> IntoIterator for &'a Hexes {
    type Item = &'a Hex;
    type IntoIter = std::slice::Iter<'a, Hex>;
    fn into_iter(self) -> Self::IntoIter { self.iter() }
}

/// Forecasts almost always read the map. Share the cells until the first
/// actual write (fire, rubble, or a search surface). No shared mutation.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Hexes(std::sync::Arc<[Hex]>);

impl std::ops::Deref for Hexes {
    type Target = [Hex];
    #[inline(always)]
    fn deref(&self) -> &[Hex] { &self.0 }
}

impl std::ops::DerefMut for Hexes {
    #[inline]
    fn deref_mut(&mut self) -> &mut [Hex] { std::sync::Arc::make_mut(&mut self.0) }
}

impl std::fmt::Debug for Hexes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.0, f)
    }
}

#[cfg(test)]
#[test]
fn trials_share_plain_ground_until_a_real_write() {
    let original = Board::new_flat(3, 3);
    let mut trial = original.clone();
    crate::fire_smoke::end_turn(&mut trial);
    assert!(std::sync::Arc::ptr_eq(&original.hexes.0, &trial.hexes.0));
    let at = Coord::new(1, 1);
    trial.get_mut(at).rubble = true;
    assert!(!original.get(at).rubble && trial.get(at).rubble);
}

#[derive(Clone)]
pub struct Board {
    pub width: i16,
    pub height: i16,
    pub hexes: Hexes,
    pub mines: crate::mines6::Fields,
    /// Public C3 mounts on the separate vehicle and squad roster, when present.
    pub c3: Option<std::sync::Arc<crate::c3net6::mixed::Network>>,
    /// The same for the whole game: see equipment_switches.rs.
    pub switches: crate::equipment_switches::EquipmentSwitches,
    /// Buildings, walls and bridges, by `has_bld()`, `bld()`, `site()` and `bld_mut()`: see x6.rs. `None` on a board without them.
    pub(crate) x6: Option<std::sync::Arc<crate::x6::BoardX6>>, // shared until a write, as the hexes
    /// Core p.56. Only queried, genuinely split anonymous sight lines.
    pub sight_round: u32,
    /// Public firing phases left after the present round, if the lobby set a deadline.
    pub arrow_after: Option<u32>,
    /// Only the acting side's view, never the opponent's private launch grids.
    pub incoming: Vec<crate::arrow6::Announcement>,
    /// Successful friendly TAGs outside the Mek roster, with the public value of a lock.
    pub arrow_locks: Vec<(u8, Coord, u32)>,
    pub(crate) hex_lines: Vec<(u8,Coord,u8)>,
    /// Core p.95, enabled by the players.
    pub floating_crits: bool,
    /// Public bonuses for the next simulated roll, in the snapshot's side order.
    pub initiative: crate::rows::Initiative,
    /// Immutable public sheets for this decision. Only the mixed client installs them.
    pub encounter: Option<std::sync::Arc<crate::other_targets::round::Encounter>>,
    /// The same sheets for the price of a blast alone. A firing request of a side with artillery has only these.
    pub bystanders: Option<std::sync::Arc<crate::other_targets::round::Encounter>>,
}
/// Prints no switches while none is on.
impl std::fmt::Debug for Board {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { width, height, hexes, switches, mines, x6, floating_crits, .. } = self;
        let mut d = f.debug_struct("Board");
        d.field("width", width).field("height", height).field("hexes", hexes);
        if *switches != Default::default() {
            d.field("switches", switches);
        }
        if let Some(c3) = &self.c3 { d.field("mixed_c3_v1", c3); }
        if mines.active() { d.field("mines", mines); }
        if let Some(x6) = x6 {
            d.field("x6", x6);
        }
        if self.initiative != Default::default() {
            d.field("initiative1", &self.initiative);
        }
        if *floating_crits {
            d.field("floating_crits", floating_crits);
        }
        d.finish()
    }
}

impl Board {
    pub fn new_flat(width: i16, height: i16) -> Self {
        Self {
            width,
            height,
            hexes: Hexes(vec![Hex::default(); (width as usize) * (height as usize)].into()),
            mines: Default::default(),
            c3: None,
            switches: crate::equipment_switches::EquipmentSwitches::of_program(),
            x6: None,
            sight_round: 1,
            arrow_after: None,
            incoming: Vec::new(),
            arrow_locks: Vec::new(),
            hex_lines: Vec::new(),
            floating_crits: false,
            initiative: Default::default(),
            encounter: None,
            bystanders: None,
        }
    }

    #[inline(always)]
    pub fn in_bounds(&self, c: Coord) -> bool {
        c.x >= 0 && c.x < self.width && c.y >= 0 && c.y < self.height
    }

    #[inline(always)]
    pub fn index(&self, c: Coord) -> usize {
        (c.y as usize) * (self.width as usize) + (c.x as usize)
    }

    #[inline(always)]
    pub fn get(&self, c: Coord) -> Hex {
        debug_assert!(self.in_bounds(c));
        self.hexes[self.index(c)]
    }

    #[inline(always)]
    pub fn get_mut(&mut self, c: Coord) -> &mut Hex {
        let idx = self.index(c);
        &mut self.hexes[idx]
    }

    /// Parse a MegaMek `.board` file from text.
    pub fn from_megamek_board_str(content: &str) -> Result<Self, String> {
        let mut switches = crate::equipment_switches::EquipmentSwitches::of_program();
        if content.lines().any(|line| line.trim_start().starts_with("hex ") && line.split('"').nth(1)
            .is_some_and(|terrain| terrain.split(';').any(|token| token.trim().split(':').next() == Some("snow")))) {
            switches = switches.with_snow();
        }
        Self::from_megamek_board_str_under(content, switches)
    }

    /// The same under the switches given: with `STRUCTURES` the board keeps its buildings, walls and bridges.
    pub fn from_megamek_board_str_under(content: &str, switches: crate::equipment_switches::EquipmentSwitches) -> Result<Self, String> {
        let mut width: i16 = 16;
        let mut height: i16 = 17;
        let mut board: Option<Board> = None;
        let mut structures = crate::bldload6::Loader::new(switches);
        let mut lay = crate::terrain6::Lay::new(switches);
        let mut floating_crits = false;

        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line == "# bot-options-v1 floating_crits" {
                floating_crits = true;
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("size ") {
                let mut parts = rest.split_whitespace();
                width = parts
                    .next()
                    .ok_or_else(|| "missing width in size line".to_string())?
                    .parse::<i16>()
                    .map_err(|e| format!("invalid width: {e}"))?;
                height = parts
                    .next()
                    .ok_or_else(|| "missing height in size line".to_string())?
                    .parse::<i16>()
                    .map_err(|e| format!("invalid height: {e}"))?;
                board = Some(Board::new_flat(width, height));
            } else if let Some(rest) = line.strip_prefix("option ") {
                lay.option(rest);
            } else if let Some(rest) = line.strip_prefix("hex ") {
                let b = board.get_or_insert_with(|| Board::new_flat(width, height));
                // hex XXYY <elev> "<terrains>" "<theme>"
                let mut parts = rest.splitn(3, ' ');
                let coord_str = parts.next().ok_or("missing hex coord")?;
                let elev_str = parts.next().ok_or("missing hex elevation")?;
                let tail = parts.next().unwrap_or("");

                let half = coord_str.len() / 2;
                let col: i16 = coord_str[..half]
                    .parse()
                    .map_err(|e| format!("bad hex col '{coord_str}': {e}"))?;
                let row: i16 = coord_str[half..]
                    .parse()
                    .map_err(|e| format!("bad hex row '{coord_str}': {e}"))?;
                let c = Coord::new(col - 1, row - 1);
                if !b.in_bounds(c) {
                    continue;
                }
                let elev: i8 = elev_str
                    .parse()
                    .map_err(|e| format!("bad elev '{elev_str}': {e}"))?;

                let mut hex = Hex { elevation: elev, ..Hex::default() };
                let mut stones = false;

                if let Some(q1) = tail.find('"') {
                    let after_q1 = &tail[q1 + 1..];
                    if let Some(q2) = after_q1.find('"') {
                        let terrain_str = &after_q1[..q2];
                        for token in terrain_str.split(';') {
                            let tok = token.trim();
                            if tok.is_empty() {
                                continue;
                            }
                            structures.token(tok).map_err(|e| format!("hex {coord_str}: {e}"))?;
                            lay.token(tok);
                            let mut kv = tok.split(':');
                            let name = kv.next().unwrap_or("");
                            let level: u8 = kv
                                .next()
                                .and_then(|v| v.parse::<i32>().ok())
                                .map(|v| v.clamp(0, i8::MAX as i32) as u8)
                                .unwrap_or(1);
                            match name {
                                "woods" | "jungle" => {
                                    hex.woods = hex.woods.max(level.min(2));
                                }
                                "water" => {
                                    hex.water = hex.water.max(level);
                                }
                                "building" => hex.building_class = level,
                                "bldg_elev" => hex.building_height = level,
                                "ice" => hex.ice = Some(0),
                                "rough" | "rubble" => {
                                    hex.rough = true;
                                    hex.rubble |= name == "rubble";
                                    stones |= name == "rough";
                                }
                                "swamp" => hex.swamp = level == 1,
                                "sand" => hex.sand = true,
                                "mud" => hex.mud = true,
                                "foliage_elev" => hex.low = level == 1,
                                "ultra_sublevel" => hex.pit = true,
                                "impassable" => hex.impassable = true,
                                "magma" => hex.magma = level.min(2),
                                "hazardous_liquid" => hex.acid = true,
                                "rapids" => hex.rapids = level.min(2),
                                "snow" => hex.snow = true,
                                "road" | "pavement" => {
                                    hex.road = true;
                                }
                                // p.123: a mission fire burns from the start
                                "fire" if crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) => hex.fire = FIRE_OLD,
                                "smoke" if crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) => hex.smoke = level.min(2),
                                _ => {}
                            }
                        }
                    }
                }
                hex.rough_too = stones && hex.rubble;
                // Tokens may come in either order. The submerged depth is kept apart so that surface movement stays
                // dry.
                if hex.ice.is_some() {
                    hex.ice = Some(std::mem::take(&mut hex.water));
                }
                crate::fire_smoke::set_haze(&mut hex);
                structures.hex(c, &mut hex).map_err(|e| format!("hex {coord_str}: {e}"))?;
                lay.hex(c);
                *b.get_mut(c) = hex;
            }
        }

        let mut board = board.ok_or_else(|| "no board data found".to_string())?;
        board.switches = switches;
        structures.finish(&mut board)?;
        lay.finish(&mut board);
        board.floating_crits = floating_crits;
        Ok(board)
    }

    /// Load a MegaMek `.board` file from disk.
    pub fn from_megamek_board_file<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let content = fs::read_to_string(path.as_ref())
            .map_err(|e| format!("failed to read board {:?}: {e}", path.as_ref()))?;
        Self::from_megamek_board_str(&content)
    }

    /// Random map with hills, woods, a pond and rough.
    pub fn generate_procedural(width: i16, height: i16, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let mut board = Board::new_flat(width, height);

        let num_hills = 2 + rng.gen_range(3);
        for _ in 0..num_hills {
            let cx = (2 + rng.gen_range((width - 4).max(1) as usize)) as i16;
            let cy = (2 + rng.gen_range((height - 4).max(1) as usize)) as i16;
            let center = Coord::new(cx, cy);
            let radius = 1 + rng.gen_range(3) as i32;
            let peak = 1 + rng.gen_range(2) as i8;
            for y in 0..height {
                for x in 0..width {
                    let c = Coord::new(x, y);
                    let d = c.distance(center);
                    if d <= radius {
                        let elev = if d == 0 { peak } else { (peak - 1).max(1) };
                        let h = board.get_mut(c);
                        if elev > h.elevation {
                            h.elevation = elev;
                        }
                    }
                }
            }
        }

        let num_woods = 3 + rng.gen_range(4);
        for _ in 0..num_woods {
            let cx = rng.gen_range(width as usize) as i16;
            let cy = rng.gen_range(height as usize) as i16;
            let center = Coord::new(cx, cy);
            let radius = 1 + rng.gen_range(2) as i32;
            let heavy = rng.gen_range(3) == 0;
            for y in 0..height {
                for x in 0..width {
                    let c = Coord::new(x, y);
                    let d = c.distance(center);
                    if d <= radius && rng.gen_range(10) < 7 {
                        let h = board.get_mut(c);
                        h.woods = if heavy && d == 0 { 2 } else { h.woods.max(1) };
                    }
                }
            }
        }

        if rng.gen_range(2) == 0 {
            let cx = (3 + rng.gen_range((width - 6).max(1) as usize)) as i16;
            let cy = (3 + rng.gen_range((height - 6).max(1) as usize)) as i16;
            let center = Coord::new(cx, cy);
            for y in 0..height {
                for x in 0..width {
                    let c = Coord::new(x, y);
                    if c.distance(center) <= 1 {
                        let h = board.get_mut(c);
                        if h.elevation == 0 && h.woods == 0 {
                            h.water = 1;
                        }
                    }
                }
            }
        }

        let num_rough = 4 + rng.gen_range(6);
        for _ in 0..num_rough {
            let c = Coord::new(
                rng.gen_range(width as usize) as i16,
                rng.gen_range(height as usize) as i16,
            );
            let h = board.get_mut(c);
            if h.water == 0 && h.woods == 0 {
                h.rough = true;
            }
        }

        board
    }
}

#[cfg(test)]
mod table_checks {
    use super::*;

    #[test]
    fn rem_360_is_the_remainder() {
        let mut values = vec![0.0, -0.0, 360.0, -360.0, 720.0, -720.0, 359.99999999999994, -359.99999999999994, 1e300, -1e300, 5e-324];
        let mut rng = Rng::new(7);
        for _ in 0..2_000_000 {
            let unit = (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
            values.push((unit - 0.5) * 2000.0);
        }
        for angle in -1500..=1500 {
            values.push(f64::from(angle));
            values.push(f64::from(angle) + 0.5);
        }
        for v in values {
            assert_eq!(rem_360(v).to_bits(), (v % 360.0).to_bits(), "{v}");
        }
    }

    #[test]
    fn angles_from_the_table_are_the_calculated_ones() {
        for round in 0..2 {
            for fx in -3..70i16 { for fy in -3..70i16 { for tx in -3..70i16 { for ty in (-3..70i16).step_by(if round == 0 { 1 } else { 7 }) {
                let (from, to) = (Coord::new(fx, fy), Coord::new(tx, ty));
                assert_eq!(bearing_deg(from, to).to_bits(), bearing_direct(from, to).to_bits(), "{from:?} {to:?}");
            } } } }
        }
    }

    #[test]
    fn lines_are_the_same_everywhere() {
        let blank = InterveningStep { primary: Coord::new(-9, -9), alt: None };
        for fx in -2..66i16 { for fy in -2..66i16 { for tx in -2..66i16 { for ty in -2..66i16 {
            let (from, to) = (Coord::new(fx, fy), Coord::new(tx, ty));
            let (mut kept, mut made) = ([blank; 64], [blank; 64]);
            let (kept, made) = (intervening_hexes(from, to, &mut kept), intervening_hexes_direct(from, to, &mut made));
            assert_eq!(kept, made, "{from:?} {to:?}");
            let m = made.len();
            let mut k = 0;
            sight_line(from, to, |s| {
                assert!(s.primary == made[k].primary && s.alt == made[k].alt && s.near == near(from, to, s.primary, s.alt), "{from:?} {to:?} step {k}");
                k += 1;
                true
            });
            assert_eq!(k, m, "{from:?} {to:?}");
            // what lets a blocked line end its walk: only a line whose first step has two hexes has such a step at all
            assert!(made[..m].iter().all(|s| s.alt.is_none()) || made[0].alt.is_some(), "{from:?} {to:?}");
        } } } }
    }
}
