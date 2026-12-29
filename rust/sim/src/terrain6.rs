//! Terrain rules that release 0.1.3 does not have, beside `ground.rs`: where a road leads and what it saves (Core p.53, switch
//! `ROADS`), the snow on a roof (p.121), and the avalanche (p.125, switch `AVALANCHE`).
use crate::bld6::{self, hex_floor, BRIDGE, DECK, GROUND, INSIDE, ROOF, UNDER};
use crate::equipment_switches::{EquipmentSwitches, AVALANCHE, ROADS, WALK_ON_PATHS};
use crate::hex::{Board, Coord, Hex};
use crate::los::Arc;
use crate::mech::Mech;
use crate::rng::Rng;
use crate::x6::{Site, EXITS_UNKNOWN, NO_EXITS};
use std::cell::Cell;

/// Provisional reading (RULINGS_V6), decided here alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Readings {
    /// TER-R1: an avalanche compares the floors of hexes, so the bottom of water is lower than the land beside it.
    pub slide_by_floor: bool,
}
pub const READ: Readings = Readings { slide_by_floor: true };

// ---- roads (p.53) ----

/// `Site::exits` of pavement: every hexside.
pub const PAVED: u8 = 63;

/// p.53: whether a ground step runs along a road: from pavement to pavement, each hex's road leading to the other (MegaMek's
/// `Compute.canMoveOnPavement`), a bridge's deck too. Exits that are not known point everywhere, those of the other hex still count:
/// a step priced cheaper than the server prices it could be refused. On a board that keeps no exits: from road to road, as
/// `ground::along_road`.
pub fn along_road(from: Site, to: Site) -> bool {
    if !from.road || !to.road {
        return false;
    }
    if from.exits == NO_EXITS || to.exits == NO_EXITS {
        return true;
    }
    let leads = |s: Site, d: u8| s.exits & EXITS_UNKNOWN != 0 || s.exits >> d & 1 == 1;
    (0..6u8).find(|&d| from.at.neighbor(d) == to.at).is_some_and(|d| leads(from, d) && leads(to, (d + 3) % 6))
}

/// The two hexes of a ground step as the functions that know only hexes must see them (`movement::step_mp_cost`,
/// `ground::step_rolls`): both a road if the step runs along one, else neither; and with exits "only the base 1 MP" for what
/// else the hex holds (p.53). Water stays: a road has none.
pub fn meet(from: Site, to: Site) -> (Hex, Hex) {
    let along = along_road(from, to);
    let (mut a, mut b) = (from.hex, to.hex);
    (a.road, b.road) = (along, along);
    if along && to.exits != NO_EXITS {
        (b.woods, b.rough) = (0, false);
    }
    (a, b)
}

/// Core p.53: a level change between any two road hexes costs 1 MP less, whether their roads join or not. `step_mp_cost` takes it off a dry step
/// along a road; this is the rest. As the game has it (Core fix 0013), an unpaved road counts here too.
pub fn relief(from: Site, to: Site) -> u8 {
    u8::from(from.road && to.road && from.floor_elevation() != to.floor_elevation() && !(to.water == 0 && along_road(from, to)))
}

/// The hex `h` is entered from off the map: bare ground of its level (p.224), and where a paved road or pavement leads out of `h` the road goes
/// on there, as MegaMek prices the entry (p.53). `NO_EXITS`: as release 0.1.3, no road.
#[inline]
pub fn outside(h: Site) -> Site {
    let mut from = Site::bare(Hex { elevation: h.elevation, water: h.water, ..Hex::default() });
    let way = (0..6u8).find(|d| h.exits & EXITS_UNKNOWN != 0 || h.exits >> d & 1 == 1);
    if let Some(d) = way.filter(|_| h.road && h.exits != NO_EXITS) {
        (from.hex.road, from.exits, from.at) = (true, EXITS_UNKNOWN, h.at.neighbor(d));
    }
    from
}

/// The rolls at +0 for the ground that a step enters (`ground::step_rolls`), those for water apart.
#[inline]
pub fn entry_rolls(from: Site, to: Site) -> u8 {
    let (a, b) = meet(from, to);
    crate::ground::step_rolls(a, b)
}

/// Whether walks onto this map offer more than one path to an end, where a path may avoid a roll for sand or mud.
#[inline]
pub fn offers_ways_round(board: &Board) -> bool {
    board.switches.on(WALK_ON_PATHS) && crate::game_rules::on(crate::game_rules::PATHS) && board.hexes.iter().any(|h| h.mud || h.sand)
}

// ---- snow (pp.103, 121, 125) ----

/// Heat that snow takes off `m` in the Heat Phase: `ground::snow_cooling` of what the unit stands on. Not inside a building, but on
/// its roof (p.121) and, as MegaMek plays it, on a deck.
#[inline]
pub fn snow_cooling(board: &Board, m: &Mech) -> u8 {
    crate::ground::snow_cooling(crate::bldbridge6::underfoot(board, m), m)
}

// ---- avalanches (p.125, errata E15; pp.113-114, 131) ----

thread_local! {
    /// The last piloting roll that the dice failed: unit, target number, and the state of the dice after it.
    static FAILED: Cell<Option<(u8, u8, u64)>> = const { Cell::new(None) };
}

/// `MechX6::slide` while the fall that ends an avalanche is resolved.
const SETTLING: u8 = u8::MAX;

fn dice(rng: &Rng) -> u64 {
    let mut ahead = *rng;
    ahead.next_u64()
}

/// `combat::roll_psr_at` reports here on a board with `AVALANCHE`. `tn`: 0 if the roll failed without dice.
#[inline(never)]
pub(crate) fn rolled(m: &Mech, tn: i32, pass: bool, rng: &Rng) {
    FAILED.with(|f| f.set((!pass && tn > 0).then(|| (m.id, tn.min(99) as u8, dice(rng)))));
}

/// The target number of the roll that the unit has just failed, no die thrown since: a fall that comes now is its result. 0: none,
/// or a board without `AVALANCHE`, where nothing asks for it.
pub(crate) fn failed_roll(m: &Mech, rng: &Rng) -> u8 {
    FAILED.with(|f| f.get()).filter(|f| f.0 == m.id && f.2 == dice(rng)).map_or(0, |f| f.1)
}

/// The fall that comes now has this cause: a roll failed at `tn`, or none (0). Only on a board with `AVALANCHE`.
pub(crate) fn blame(m: &Mech, tn: u8, rng: &Rng) {
    rolled(m, i32::from(tn), false, rng);
}

thread_local! {
    /// The hex whose structure is coming down: who falls with it lands on the open ground of the hex.
    static FALLING: Cell<Option<Coord>> = const { Cell::new(None) };
}

/// Puts back what `FALLING` was.
pub(crate) struct ComingDown(Option<Coord>);
impl Drop for ComingDown {
    fn drop(&mut self) {
        FALLING.with(|f| f.set(self.0));
    }
}

/// p.137: from here until the guard is dropped, the units on the roof or deck of `hex` fall to its ground.
#[must_use]
pub(crate) fn coming_down(hex: Coord) -> ComingDown {
    ComingDown(FALLING.with(|f| f.replace(Some(hex))))
}

/// The unit is in the snow itself: not in a building, on a roof or a deck, nor on the bottom of water.
fn in_snow(board: &Board, m: &Mech) -> bool {
    let h = board.site(m.pos);
    let open = h.bld.class == 0 || h.bld.kind == BRIDGE || FALLING.with(|f| f.get()) == Some(m.pos);
    h.snow && h.water == 0 && matches!(m.x6().stand, GROUND | UNDER) && open
}

/// The level that a unit of place `stand` in `c` counts as having (reading TER-R1).
fn slide_level(board: &Board, c: Coord, stand: u8) -> i32 {
    let h = board.site(c);
    i32::from(if READ.slide_by_floor || matches!(stand, ROOF | DECK) { hex_floor(h, stand) } else { h.elevation })
}

/// p.125: the place in the hex in direction `dir`, if the unit would come to rest lower there and may be forced in (p.134).
fn downhill(board: &Board, m: &Mech, dir: u8) -> Option<(Coord, u8)> {
    let to = m.pos.neighbor(dir);
    if !board.in_bounds(to) || board.get(to).impassable {
        return None;
    }
    let stand = if board.has_bld() { crate::bldhit6::arrival(board, m, to) } else { GROUND };
    let shut = stand == INSIDE && crate::bldfall6::refuses(board.bld(to));
    (!shut && slide_level(board, to, stand) < slide_level(board, m.pos, m.x6().stand)).then_some((to, stand))
}

/// The directions an avalanche may take, each as likely as the others: snow first (p.125).
fn ways(board: &Board, m: &Mech) -> Vec<u8> {
    let lower: Vec<u8> = (0..6).filter(|&d| downhill(board, m, d).is_some()).collect();
    let snow: Vec<u8> = lower.iter().copied().filter(|&d| board.get(m.pos.neighbor(d)).snow).collect();
    if snow.is_empty() { lower } else { snow }
}

/// p.125 names heavy woods, not heavy jungle.
fn heavy_woods(board: &Board, c: Coord) -> bool {
    board.get(c).woods >= 2 && !board.is_jungle(c)
}

/// Whether the unit, should it fall where it is, would start an avalanche.
fn on_a_slope(board: &Board, m: &Mech) -> bool {
    board.switches.on(AVALANCHE) && board.in_bounds(m.pos) && in_snow(board, m) && (0..6).any(|d| downhill(board, m, d).is_some())
}

/// A fall in the snow beside a lower hex: its damage waits for `settle`. `cause`: `failed_roll` as the unit fell.
#[inline]
pub(crate) fn begins(board: &Board, m: &mut Mech, levels: u8, cause: u8, rear: bool) -> bool {
    if !board.switches.on(AVALANCHE) || m.x6().slide != 0 || !on_a_slope(board, m) {
        return false;
    }
    let mut x = m.x6_mut();
    debug_assert!(cause <= 99);
    x.slide = levels.saturating_add(1).min(SETTLING - 1);
    x.slide_check = cause | (u8::from(rear) << 7);
    true
}

/// p.125: these rolls keep the number of the failed roll that began it; after an automatic fall only what is wrong with the 'Mech
/// itself counts, so not the weather.
fn holds_on(m: &Mech, tn: u8, rng: &mut Rng) -> bool {
    if tn == 0 || m.is_immobile() {
        return crate::combat::roll_psr(m, -i32::from(m.weather.balance), rng);
    }
    let pass = rng.roll_2d6() >= tn;
    crate::move_rules::log_roll(b'P', m.id, i32::from(tn), pass);
    pass
}

/// The avalanche of a unit that has just fallen in the snow, and the one fall that ends it. A caller of `combat::apply_fall` that
/// holds the units asks this before it throws another die. False: there is none, always so without `AVALANCHE`.
#[inline]
pub(crate) fn settle(board: &mut Board, mechs: &mut [Mech], idx: usize, immediate: bool, rng: &mut Rng) -> bool {
    if !board.switches.on(AVALANCHE) || mechs[idx].x6().slide == 0 {
        return false;
    }
    come_to_rest(board, mechs, idx, immediate, rng);
    true
}

fn come_to_rest(board: &mut Board, mechs: &mut [Mech], idx: usize, immediate: bool, rng: &mut Rng) {
    let check = mechs[idx].x6().slide_check;
    let (mut levels, tn, rear) = (mechs[idx].x6().slide - 1, check & 127, check & 128 != 0);
    let top = i32::from(bld6::floor(board, &mechs[idx]));
    let pool = ways(board, &mechs[idx]);
    let dir = if pool.len() > 1 { pool[rng.gen_range(pool.len())] } else { pool.first().copied().unwrap_or(0) };
    while let Some((to, stand)) = downhill(board, &mechs[idx], dir) {
        // Core pp.125, 131, 133. A wall can stop the slide. An ordinary building
        // takes its Destroy Check after the fall, as in TWGameManager.resolveAvalanche.
        if stand == INSIDE && board.bld(to).kind == bld6::WALL
            && crate::bldhit6::withstands(board, to, stand, rng) {
            levels = levels.saturating_add(1); // p.131: a wall that holds
            break;
        }
        if let Some(v) = crate::displace::occupant(board, mechs, (to, stand), idx) {
            crate::displace::domino(board, mechs, idx, v, dir, immediate, rng);
        }
        levels = levels.saturating_add(u8::from(heavy_woods(board, to)));
        let m = &mut mechs[idx];
        m.pos = to;
        bld6::stand_on(m, stand);
        if crate::ground::lost(board, to) {
            m.alive = false; // an ultra sublevel
        } else {
            crate::ground::enter(board, m, to, 6, immediate, rng);
        }
        if !m.alive || !in_snow(board, m) || downhill(board, m, dir).is_none() || holds_on(m, tn, rng) {
            break;
        }
    }
    let m = &mut mechs[idx];
    let drop = (top - i32::from(bld6::floor(board, m))).clamp(0, 100) as u8;
    let end = m.pos;
    m.x6_mut().slide = SETTLING;
    let side = if rear { Arc::Rear } else { Arc::Front };
    crate::combat::apply_fall_arc(board, m, levels.saturating_add(drop), immediate, rng, Some(side));
    {
        let mut x = m.x6_mut();
        (x.slide, x.slide_check) = (0, 0);
    }
    if board.has_bld() {
        if matches!(mechs[idx].x6().stand, ROOF | DECK) {
            crate::bldfall6::support(board, mechs, idx, immediate, rng);
        } else {
            if mechs[idx].x6().stand == INSIDE && board.bld(end).kind != bld6::WALL {
                crate::bldhit6::withstands(board, end, INSIDE, rng);
            }
            crate::bldhit6::settle(board, mechs, end, immediate, rng);
        }
    }
    crate::combat::refresh_pods(board, mechs);
}

/// `settle` where the phase holds the board only to read it: a structure that the slide breaks still stands on the caller's board.
pub(crate) fn settle_aside(board: &Board, mechs: &mut [Mech], idx: usize, immediate: bool, rng: &mut Rng) -> bool {
    board.switches.on(AVALANCHE) && mechs[idx].x6().slide != 0 && settle(&mut board.clone(), mechs, idx, immediate, rng)
}

/// The board as a phase holds it: to change, or only to read.
pub(crate) enum Ground<'a> {
    Own(&'a mut Board),
    Shown(&'a Board),
}

/// The board of a phase in which units can fall, for `settle`.
pub(crate) struct Land<'a> {
    ground: Ground<'a>,
    /// An avalanche came down.
    pub slid: bool,
}

impl<'a> Land<'a> {
    pub fn own(board: &'a mut Board) -> Self {
        Self { ground: Ground::Own(board), slid: false }
    }

    pub fn shown(board: &'a Board) -> Self {
        Self { ground: Ground::Shown(board), slid: false }
    }

    #[inline]
    pub fn board(&self) -> &Board {
        match &self.ground {
            Ground::Own(b) => b,
            Ground::Shown(b) => b,
        }
    }

    pub fn settle(&mut self, mechs: &mut [Mech], idx: usize, immediate: bool, rng: &mut Rng) -> bool {
        let slid = match &mut self.ground {
            Ground::Own(b) => settle(b, mechs, idx, immediate, rng),
            Ground::Shown(b) => settle_aside(b, mechs, idx, immediate, rng),
        };
        self.slid |= slid;
        slid
    }
}

/// At the end of a phase or a move no fall may wait. A caller that forgot `settle` stops a debug build; a release build settles late.
#[inline]
pub(crate) fn none_waits(board: &mut Board, mechs: &mut [Mech], immediate: bool, rng: &mut Rng) {
    if !board.switches.on(AVALANCHE) {
        return;
    }
    for i in 0..mechs.len() {
        debug_assert_eq!(mechs[i].x6().slide, 0, "a fall in the snow was not settled");
        settle(board, mechs, i, immediate, rng);
    }
}

// ---- values: no dice ----

/// Levels that a fall of `m` where it is gains by an avalanche, on average; whether it goes on is judged by the unit's own roll.
/// Dominoes, structures and a soft end in water are left out.
pub fn slide_levels(board: &Board, m: &Mech) -> f32 {
    if !on_a_slope(board, m) {
        return 0.0;
    }
    let on = 1.0 - crate::combat::prob_2d6(i32::from(m.piloting) + m.psr_forecast_mod());
    let pool = ways(board, m);
    let share = 1.0 / pool.len() as f32;
    let mut sum = 0.0;
    for dir in pool {
        let (mut u, mut p) = (*m, share);
        while let Some((to, stand)) = downhill(board, &u, dir) {
            let before = bld6::floor(board, &u);
            u.pos = to;
            bld6::stand_on(&mut u, stand);
            sum += p * (f32::from(before - bld6::floor(board, &u)) + f32::from(u8::from(heavy_woods(board, to))));
            if !in_snow(board, &u) {
                break;
            }
            p *= on;
        }
    }
    sum
}

/// Points that the avalanche adds to a fall of `m` where it is.
#[inline]
pub fn slide_loss(board: &Board, m: &Mech) -> f32 {
    if !board.switches.on(AVALANCHE) {
        return 0.0;
    }
    crate::armour6::fall(m, f32::from(m.fall_damage())) * slide_levels(board, m)
}

/// The same if the unit has been moved into the hex `to` by force.
pub fn slide_loss_in(board: &Board, m: &Mech, to: Coord) -> f32 {
    if !board.switches.on(AVALANCHE) || !board.in_bounds(to) {
        return 0.0;
    }
    let mut there = *m;
    let stand = if board.has_bld() { crate::bldhit6::arrival(board, m, to) } else { GROUND };
    there.pos = to;
    bld6::stand_on(&mut there, stand);
    slide_loss(board, &there)
}

/// What the snow adds to the worth of a kick that hits with chance `p`: the target's fall, less the kicker's own after a miss.
/// `MISSED`: the share of its fall that the physical choosers count for a miss.
pub fn kick_gain(board: &Board, a: &Mech, t: &Mech, p: f32) -> f32 {
    const MISSED: f32 = 0.35;
    if !board.switches.on(AVALANCHE) {
        return 0.0;
    }
    let falls = if t.prone { 0.0 } else { 1.0 - crate::combat::prob_2d6(i32::from(t.piloting) + t.psr_forecast_mod()) };
    p * falls * slide_loss(board, t) - (1.0 - p) * MISSED * slide_loss(board, a)
}

// ---- the board file ----

/// What the reader of a board file (`Board::from_megamek_board_str_under`) leaves out and these rules ask: the exits of roads under
/// `ROADS`, heavy jungle under `AVALANCHE`. With both off it does nothing.
#[derive(Default)]
pub struct Lay {
    roads: bool,
    slides: bool,
    now: Tokens,
    /// Paved roads with their exits, if the file names them.
    exits: Vec<(Coord, Option<u8>)>,
    /// Hexes with a road of any kind, and those with pavement alone: a road without exits in the file leads to each of them, as in
    /// MegaMek, but not to pavement if the board says so.
    paths: Vec<Coord>,
    paved: Vec<Coord>,
    apart: bool,
    jungle: Vec<Coord>,
}

/// The tokens of one hex.
#[derive(Default)]
struct Tokens {
    /// Level and exits.
    road: Option<(i32, Option<u8>)>,
    pavement: bool,
    heavy_woods: bool,
    heavy_jungle: bool,
}

impl Lay {
    pub fn new(switches: EquipmentSwitches) -> Self {
        Self { roads: switches.on(ROADS), slides: switches.on(AVALANCHE), ..Self::default() }
    }

    fn on(&self) -> bool {
        self.roads || self.slides
    }

    /// An `option` line of the board (MegaMek's `Board.load`).
    pub fn option(&mut self, line: &str) {
        let mut words = line.split_whitespace();
        if words.next().is_some_and(|w| w.eq_ignore_ascii_case("exit_roads_to_pavement")) {
            self.apart = words.next().is_some_and(|w| w.eq_ignore_ascii_case("false"));
        }
    }

    /// Notes one terrain token. Main's reader decides what is played, and what a token without a number means (1).
    pub fn token(&mut self, token: &str) {
        if !self.on() {
            return;
        }
        let mut f = token.split(':');
        let name = f.next().unwrap_or("");
        let level: i32 = f.next().and_then(|v| v.parse().ok()).unwrap_or(1);
        let exits = f.next().and_then(|x| x.parse::<i32>().ok()).map(|e| (e & 63) as u8);
        match name {
            "road" => self.now.road = Some((level, exits)),
            "pavement" => self.now.pavement = true,
            "woods" => self.now.heavy_woods = level >= 2,
            "jungle" => self.now.heavy_jungle = level >= 2,
            _ => {}
        }
    }

    pub fn hex(&mut self, c: Coord) {
        let t = std::mem::take(&mut self.now);
        if self.slides && t.heavy_jungle && !t.heavy_woods {
            self.jungle.push(c);
        }
        if t.road.is_some() {
            self.paths.push(c);
        } else if t.pavement {
            self.paved.push(c);
        }
        if t.pavement {
            self.exits.push((c, Some(PAVED)));
        } else if let Some((level, exits)) = t.road {
            // 1 paved, 2 alley, 3 dirt, 4 gravel: Core's road is "simply a paved hex" (p.53)
            self.exits.push((c, if level >= 3 { Some(0) } else { exits }));
        }
    }

    pub fn finish(self, board: &mut Board) {
        if self.slides {
            self.jungle.iter().for_each(|&c| board.set_jungle(c));
        }
        if !self.roads {
            return;
        }
        for &(c, exits) in &self.exits {
            let joined = || (0..6u8).filter(|&d| self.paths.contains(&c.neighbor(d)) || !self.apart && self.paved.contains(&c.neighbor(d))).fold(0, |e, d| e | 1 << d);
            board.set_exits(c, exits.unwrap_or_else(joined));
        }
    }
}
