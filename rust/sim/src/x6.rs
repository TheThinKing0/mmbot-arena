//! State of the equipment that release 0.1.3 does not play. It is reached by `x6()` and changed by `x6_mut()`, never by a
//! field: how a record is kept is private to this file.
//!
//! Meks keep inline records. Weapon declarations share immutable records by value. MoveCandidate,
//! `PhysicalDeclaration` and `HexAttack` have 2 to 4 bytes in place, the first two in their padding.
//!
//! Every record is at its default for a design without such an item while `board.switches` is empty. A default record is no
//! record: it prints nothing and equals none, so prints, trace hashes and the caches that compare units stay as they were.
use std::collections::HashSet;
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, OnceLock};

use crate::combat::{PhysicalDeclaration, WeaponDeclaration};
use crate::fire_smoke::HexAttack;
use crate::mech::{Mech, MountedWeapon, LOC_LA, LOC_LL, LOC_RA, LOC_RL, MAX_AMMO_BINS, MAX_WEAPONS};
use crate::movement::MoveCandidate;

// ---- how a record is kept ----

/// Meks change often and stay inline. The rank list would push a declaration over its copy budget.
pub type Kept<T> = Inline<T>;
pub type OrderStore = Shared<DeclarationX6>;

pub trait Record: Copy + Eq + std::hash::Hash + Send + Sync + std::fmt::Debug + 'static {
    const EMPTY: &'static Self;
    fn all() -> &'static Mutex<HashSet<&'static Self>>;
}

/// An empty record is None. Rust can store the tag in a field's unused values, keeping the inline unit compact.
#[derive(Clone, Copy)]
pub struct Inline<T: Record> {
    value: Option<T>,
}
impl<T: Record> Inline<T> {
    pub const NONE: Self = Self { value: None };

    #[inline(always)]
    fn get(&self) -> &T {
        self.value.as_ref().unwrap_or(T::EMPTY)
    }

    #[inline(always)]
    pub fn is_none(&self) -> bool {
        self.value.is_none()
    }

    fn of(value: &T) -> Self {
        Self { value: (value != T::EMPTY).then_some(*value) }
    }

    pub fn count() -> usize {
        0
    }
}
impl<T: Record> PartialEq for Inline<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

/// A pointer to a record that many units may share, none for a default. Each different record is made once in the program and
/// never changed or freed; a change makes or finds another one. Reading is one test and one pointer; a change takes a lock and
/// a hash. Not a `Box`: `Mech` is copied by value in some 460 places, so it must be `Copy`.
#[derive(Clone, Copy)]
pub struct Shared<T: Record>(Option<&'static T>);
impl<T: Record> Shared<T> {
    pub const NONE: Self = Self(None);

    #[inline(always)]
    fn get(&self) -> &T {
        self.0.unwrap_or(T::EMPTY)
    }

    #[inline(always)]
    pub fn is_none(&self) -> bool {
        self.0.is_none()
    }

    fn of(value: &T) -> Self {
        if value == T::EMPTY {
            return Self(None);
        }
        let mut all = T::all().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&x) = all.get(value) {
            return Self(Some(x));
        }
        let x: &'static T = Box::leak(Box::new(*value));
        all.insert(x);
        Self(Some(x))
    }

    pub fn count() -> usize {
        T::all().lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}
/// Equal records are one record.
impl<T: Record> PartialEq for Shared<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (self.0, other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            _ => false,
        }
    }
}

macro_rules! store {
    ($($store:ident)*) => { $(
        impl<T: Record> Eq for $store<T> {}
        impl<T: Record> Default for $store<T> {
            fn default() -> Self {
                Self::NONE
            }
        }
        impl<T: Record> std::fmt::Debug for $store<T> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.get().fmt(f)
            }
        }
    )* };
}
store!(Inline Shared);

/// How many different records of a kind the program holds in the `Shared` store.
pub fn kept<T: Record>() -> usize {
    Shared::<T>::count()
}

pub trait Save<T: Record> {
    fn save(&mut self, value: &T);
}
macro_rules! save_record {
    ($store:ident) => {
        impl<T: Record> Save<T> for $store<T> {
            fn save(&mut self, value: &T) {
                if value != self.get() { *self = Self::of(value); }
            }
        }
    };
}
save_record!(Inline);
save_record!(Shared);

/// A record being changed. It is put back when this is dropped, at the end of the statement for `m.x6_mut().woke = true`.
/// Several changes in a row: `let mut x = m.x6_mut();`, so that the record is put back once.
pub struct Change<'a, T: Record, S: Save<T> = Kept<T>> {
    place: &'a mut S,
    value: T,
}
impl<T: Record, S: Save<T>> Deref for Change<'_, T, S> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T: Record, S: Save<T>> DerefMut for Change<'_, T, S> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}
impl<T: Record, S: Save<T>> Drop for Change<'_, T, S> {
    fn drop(&mut self) {
        self.place.save(&self.value);
    }
}

macro_rules! kept_on {
    ($owner:ident, $record:ident, $store:ty) => {
        impl Record for $record {
            const EMPTY: &'static Self = &$record::NONE;
            fn all() -> &'static Mutex<HashSet<&'static Self>> {
                static ALL: OnceLock<Mutex<HashSet<&'static $record>>> = OnceLock::new();
                ALL.get_or_init(Default::default)
            }
        }
        impl $owner {
            #[inline(always)]
            pub fn x6(&self) -> &$record {
                self.x6.get()
            }
            pub fn x6_mut(&mut self) -> Change<'_, $record, $store> {
                Change { value: *self.x6.get(), place: &mut self.x6 }
            }
            /// Has no such state at all.
            #[inline(always)]
            pub fn x6_empty(&self) -> bool {
                self.x6.is_none()
            }
        }
    };
}
kept_on!(Mech, MechX6, Kept<MechX6>);
kept_on!(WeaponDeclaration, DeclarationX6, OrderStore);

macro_rules! in_place_on {
    ($owner:ident, $record:ident) => {
        impl $owner {
            #[inline(always)]
            pub fn x6(&self) -> &$record {
                &self.x6
            }
            #[inline(always)]
            pub fn x6_mut(&mut self) -> &mut $record {
                &mut self.x6
            }
        }
    };
}
in_place_on!(MoveCandidate, MoveX6);
in_place_on!(PhysicalDeclaration, PhysicalX6);
in_place_on!(HexAttack, HexAttackX6);

// ---- the records ----

/// A record: its fields, all 0 or false by default; `Debug` prints those that are not. `changed` and `set` name them for
/// the request rows of the server.
macro_rules! x6 {
    ($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $field:ident: $t:ty,)* }) => {
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name { $($(#[$fm])* pub $field: $t,)* }
        impl $name {
            pub const NONE: Self = Self { $($field: <$t as Numbers>::ZERO,)* };
        }
        impl Default for $name {
            fn default() -> Self {
                Self::NONE
            }
        }
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let zero = Self::NONE;
                let mut d = f.debug_struct("X6");
                $(if self.$field != zero.$field { d.field(stringify!($field), &self.$field); })*
                d.finish()
            }
        }
        impl Named for $name {
            fn changed(&self) -> Vec<(&'static str, Vec<u64>)> {
                let zero = Self::NONE;
                let mut out = vec![];
                $(if self.$field != zero.$field {
                    let mut v = vec![];
                    self.$field.put(&mut v);
                    out.push((stringify!($field), v));
                })*
                out
            }
            fn set(&mut self, name: &str, values: &[u64]) -> bool {
                match name {
                    $(stringify!($field) => fill(&mut self.$field, values),)*
                    _ => false,
                }
            }
        }
    };
}

/// Prints an owner as the derived `Debug` would, plus `x6` when it is not at its default. Fields in the order of the struct.
macro_rules! debug_x6 {
    ($name:ident { $($field:ident),* $(,)? }) => {
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let Self { $($field,)* x6 } = self;
                let mut d = f.debug_struct(stringify!($name));
                $(d.field(stringify!($field), $field);)*
                if *x6 != Default::default() {
                    d.field("x6", x6);
                }
                d.finish()
            }
        }
    };
}
pub(crate) use debug_x6;

// ---- the board ----

x6! {
    /// What stands in a hex (Core pp.131-137).
    Bld {
        /// 0 none, 1 civilian, 2-5 Light to Hardened, 6 Castle Brian.
        class: u8,
        /// `bld6::STANDARD`, `WALL`, `BRIDGE`.
        kind: u8,
        levels: u8,
        /// Bridge level above the hex's `elevation`.
        deck: u8,
        /// Index into `Board::spans()`.
        span: u8,
        /// Collapses at the end of the attack phase.
        doomed: u8,
        heat: u8,
        /// Hexsides by which a bridge's deck leads on, bit = direction; 0 not known.
        exits: u8,
    }
}

/// The hexes of one bridge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub original: Vec<crate::hex::Coord>,
    pub destroyed: Vec<crate::hex::Coord>,
}

/// What a board holds beside its hexes: structures, and under the switches `ROADS` and `AVALANCHE` what only their rules ask. A
/// board of release 0.1.3 has none: `Board::has_bld()` is false, every record reads as `Bld::NONE`, and no such rule runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardX6 {
    /// One record for each hex, in the order of `Board::hexes`; empty without structures.
    bld: Vec<Bld>,
    /// Core p.56. Java shares the per-game seed mixed with the current round.
    pub(crate) sight: Option<(i32, i32)>,
    spans: Vec<Span>,
    /// Where the pavement of each hex leads, `Site::exits`; empty without the switch `ROADS`.
    exits: Vec<u8>,
    /// Hexes whose heavy growth is jungle and no woods, only under the switch `AVALANCHE` (Core p.125 names woods alone).
    jungle: Vec<crate::hex::Coord>,
    /// The copy of a search (`bldmove6::surface`): its records are surfaces to step on, no structures.
    surfaces: bool,
}

/// `Site::exits`: pavement that leads nowhere known, so to every neighbour.
pub const EXITS_UNKNOWN: u8 = 1 << 6;
/// `Site::exits` on a board that keeps no exits: a road leads to every road, as in release 0.1.3.
pub const NO_EXITS: u8 = 1 << 7;

/// A hex with its record, for the rules of structures and roads: `site.elevation` reads the hex, `site.bld.class` the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub hex: crate::hex::Hex,
    pub bld: Bld,
    pub at: crate::hex::Coord,
    /// Hexsides by which its pavement leaves, bit = direction; 0 none; or `EXITS_UNKNOWN`, `NO_EXITS`.
    pub exits: u8,
}
impl Site {
    /// A hex alone, with no record and no place on a board.
    #[inline(always)]
    pub const fn bare(hex: crate::hex::Hex) -> Self {
        Self { hex, bld: Bld::NONE, at: crate::hex::Coord { x: 0, y: 0 }, exits: NO_EXITS }
    }
}
impl Deref for Site {
    type Target = crate::hex::Hex;
    #[inline(always)]
    fn deref(&self) -> &crate::hex::Hex {
        &self.hex
    }
}

impl crate::hex::Board {
    /// True on a board with a building, wall or bridge. Every rule of structures asks this first, so that a board without
    /// them pays one test.
    #[inline(always)]
    pub fn has_bld(&self) -> bool {
        match &self.x6 {
            None => false,
            Some(x) => !x.bld.is_empty() && !x.surfaces,
        }
    }

    /// True where a step must ask more than the two hexes: structures, the surfaces of a search copy, or a table of the exits of roads.
    /// Noted jungle alone asks no step. One test of a pointer on a board without any of them.
    #[inline(always)]
    pub fn has_records(&self) -> bool {
        match &self.x6 {
            None => false,
            Some(x) => !x.bld.is_empty() || !x.exits.is_empty(),
        }
    }

    /// The record of hex `c`; `Bld::NONE` where nothing stands.
    #[inline]
    pub fn bld(&self, c: crate::hex::Coord) -> Bld {
        self.bld_at(self.index(c))
    }

    /// The same by the hex's place in `hexes`.
    #[inline]
    pub fn bld_at(&self, i: usize) -> Bld {
        match &self.x6 {
            None => Bld::NONE,
            Some(x) => x.bld.get(i).copied().unwrap_or(Bld::NONE),
        }
    }

    /// The hex and its record.
    #[inline]
    pub fn site(&self, c: crate::hex::Coord) -> Site {
        let exits = self.x6.as_ref().and_then(|x| x.exits.get(self.index(c)).copied()).unwrap_or(NO_EXITS);
        Site { hex: self.get(c), bld: self.bld(c), at: c, exits }
    }

    pub fn set_building_sight(&mut self, turn_seed: i32, board_id: i32) {
        self.structures().sight = Some((turn_seed, board_id));
    }

    fn structures(&mut self) -> &mut BoardX6 {
        let hexes = self.hexes.len();
        let x = std::sync::Arc::make_mut(self.x6.get_or_insert_with(Default::default));
        if x.bld.is_empty() {
            x.bld = vec![Bld::NONE; hexes];
        }
        x
    }

    /// Sets where the pavement of `c` leads. The first call makes the table, in which every other road of the board leads
    /// everywhere: only the reader of a board may call it, under the switch `ROADS`.
    pub fn set_exits(&mut self, c: crate::hex::Coord, exits: u8) {
        let i = self.index(c);
        let hexes = &self.hexes;
        let x = std::sync::Arc::make_mut(self.x6.get_or_insert_with(Default::default));
        if x.exits.is_empty() {
            x.exits = hexes.iter().map(|h| if h.road { EXITS_UNKNOWN } else { 0 }).collect();
        }
        x.exits[i] = exits;
    }

    /// Notes heavy jungle in `c`: only the reader of a board may call it, under the switch `AVALANCHE`.
    pub fn set_jungle(&mut self, c: crate::hex::Coord) {
        std::sync::Arc::make_mut(self.x6.get_or_insert_with(Default::default)).jungle.push(c);
    }

    pub fn is_jungle(&self, c: crate::hex::Coord) -> bool {
        self.x6.as_ref().is_some_and(|x| x.jungle.contains(&c))
    }

    /// The board of a search: `surface` says for each hex what a unit would stand on there. `has_bld()` is false on it, so no rule of
    /// structures runs; steps ask its records.
    pub(crate) fn on_surfaces(&self, surface: impl Fn(usize, Site) -> Site) -> Self {
        let mut b = self.clone();
        let mut x = BoardX6 { surfaces: true, bld: Vec::with_capacity(self.hexes.len()), ..Default::default() };
        for i in 0..self.hexes.len() {
            let c = crate::hex::Coord::new((i % self.width as usize) as i16, (i / self.width as usize) as i16);
            let s = surface(i, self.site(c));
            b.hexes[i] = s.hex;
            x.bld.push(s.bld);
            if s.exits != NO_EXITS {
                x.exits.push(s.exits);
            }
        }
        b.x6 = Some(std::sync::Arc::new(x));
        b
    }

    /// Changes one hex of such a copy.
    pub(crate) fn put_surface(&mut self, s: Site) {
        let i = self.index(s.at);
        self.hexes[i] = s.hex;
        let x = self.structures();
        x.bld[i] = s.bld;
        if let Some(e) = x.exits.get_mut(i) {
            *e = s.exits;
        }
    }

    /// Forgets every structure and keeps the hexes and the exits of roads.
    pub(crate) fn forget_structures(&mut self) {
        let Some(x) = &self.x6 else { return };
        let bare = BoardX6 { bld: Vec::new(), sight: x.sight, spans: Vec::new(), exits: x.exits.clone(), jungle: x.jungle.clone(), surfaces: false };
        self.x6 = (!bare.exits.is_empty() || !bare.jungle.is_empty()).then(|| std::sync::Arc::new(bare));
    }

    /// Changes the ground of one hex and where its road leads, on a board without structures. Returns what was there.
    pub(crate) fn put_ground(&mut self, s: Site) -> Site {
        let (i, old) = (self.index(s.at), self.site(s.at));
        debug_assert!(!self.has_bld());
        if old.hex != s.hex {
            self.hexes[i] = s.hex;
        }
        if old.exits != s.exits && old.exits != NO_EXITS {
            if let Some(x) = &mut self.x6 { std::sync::Arc::make_mut(x).exits[i] = s.exits; }
        }
        old
    }

    /// The record of hex `c`, to change it. The first call makes the table, after which `has_bld()` is true: only the reader
    /// of a board that has met a structure, and rules that already asked `has_bld()`, may call it.
    pub fn bld_mut(&mut self, c: crate::hex::Coord) -> &mut Bld {
        let i = self.index(c);
        &mut self.structures().bld[i]
    }

    /// The whole table, for a key or a print that must tell two boards apart; `None` on a board without structures.
    #[inline]
    pub fn structures_of(&self) -> Option<&BoardX6> {
        self.x6.as_deref()
    }

    /// The bridges of the board.
    #[inline]
    pub fn spans(&self) -> &[Span] {
        self.x6.as_ref().map_or(&[][..], |x| x.spans.as_slice())
    }

    /// The same, to change them; as `bld_mut`.
    pub fn spans_mut(&mut self) -> &mut Vec<Span> {
        &mut self.structures().spans
    }
}

// ---- units ----

x6! {
    MechX6 {
        /// Stable controller ID plus one. Zero uses the offline team.
        mine_player: u32,
        /// Core pp.198-199. Zero network is unlinked, zero parent a root or peer.
        c3_net: u16,
        c3_parent: u16,
        c3_kind: u8,
        c3_slot: u8,
        c3_off: bool,
        c3_cut: bool,
        /// Controller's computer number (0 company, 1..3 consolidated lances).
        c3_port: u8,
        c3_local: [u8; 3],
        c3_local_slot: [u8; 3],
        c3_local_off: [bool; 3],
        /// 0 biped, `QUAD`.
        entity_kind: u8,
        /// Core pp.236-237, 240. Version 1. No fields printed on existing designs.
        big_version: u8,
        /// CL current armour, structure, maximum armour, spent slot mask, flooded, fired, hittable slots.
        center_leg: [u8; 7],
        /// Pilot, gunner and technical officer. Six hits means dead.
        crew_hits: [u8; 3],
        /// Console1, skill ratings of the other warrior plus one, zero when unspecified.
        console_skill: [u8; 2],
        crew_down: u8,
        crew_pending: u8,
        crew_new_ko: u8,
        /// Crew position still at the controls even if everybody loses consciousness.
        crew_pilot: u8,
        backup_tech: bool,
        center_pods: [u8; 2],
        /// A quad's front legs, left and right. Their armour, structure and slots stand in the places of the arms.
        front_leg: [FrontLeg; 2],
        /// Facing of the quad turret relative to the unit's.
        turret_facing: u8,
        turret_locked: u8,
        /// Where in its hex the unit stands: `bld6::GROUND`, `INSIDE`, `ROOF`, `DECK`, `UNDER`. Not 0 only on a board with structures.
        stand: u8,
        /// Levels + 1 of a fall in snow that waits for its avalanche (`terrain6::settle`); 0 outside the resolution of a fall.
        slide: u8,
        /// Low 7 bits are the failed target number (0 automatic, at most 99). Bit 7 means rear damage.
        slide_check: u8,

        /// Compact v1 EMP timers and equipment flags. See mek_c::Status.
        mek_c1: u16,
        /// Added 28 December 2026: the third bits of its two taser counters, then the emergency coolant system (mek_group_d.rs).
        /// Older records have none.
        mek_c2: u8,
        /// Angel, Nova or EW. Zero is Guardian, Clan or Watchdog.
        ecm_kind: u8,
        /// `SYS_*` bits of systems with a switch. The suite has its bit beside stealth armour; under `ELECTRONICS_OFF` suite and
        /// probe get theirs when they are switched off (`steps6::Question::set`). Without its bit a system is on.
        sys_fitted: u16,
        sys_on: u16,
        /// Delayed system orders still to reconcile at End (Core p.180).
        sys_pending: u16,
        /// Bit = weapon that is switched off.
        weap_off: u32,
        /// Heat sinks that are switched off.
        sinks_off: u8,
        /// Mek A v1. Design, end-phase flags, levels fallen (industrial.rs).
        mek_a_v1: [u8; 3],
        /// The pilot regained consciousness in this End Phase: no switch in it (Core p.117).
        woke: bool,

        /// Weapons that were jammed when the unit declared to clear them.
        unjam: u32,

        /// 1 heavy-duty.
        gyro_kind: u8,
        /// 1 composite, 2 reinforced.
        structure_kind: u8,
        /// Half a point of structure is used up; bit = location.
        structure_half: u8,
        /// `ARMOR_KIND_*`; 0 standard, ferro-fibrous or stealth.
        armor_kind: u8,
        /// Nonzero on patchwork designs. Only the marked locations use armor_kind.
        patchwork: u8,
        /// Half a point of armour is used up; bit = armour facing (11).
        armor_half: u16,
        /// Hit this turn; bit = armour facing.
        armor_hit_turn: u16,

        /// Unused coolant pods.
        cool_pods: u8,
        /// Radical heat sinks: 0 none, 1 working, 2 destroyed.
        rhs: u8,
        rhs_uses: u8,
        /// Order for the Heat Phase: 0 none, 1 coolant pod, 2 radical heat sinks, 3 both.
        heat_order: u8,
        /// Fired any weapon this turn, one without heat included. Kept only for a unit with radical heat sinks (Core p.209).
        fired: bool,
        /// Heat of inferno bins that have exploded since the last Heat Phase, which adds and clears it (Core pp.102, 192). Not
        /// movement heat: every move sets that anew. Not outside heat: no cap of 15.
        bin_heat: u8,
        /// Partial wing, and its critical hits.
        wing: u8,
        wing_hits: u8,
        /// Super-cooled myomer, and its critical hits.
        scm: u8,
        scm_hits: u8,

        /// Actuator enhancement systems; bit = location of the limb.
        aes: u8,
        /// Armoured components; bit = critical slot, by location.
        slot_armored: [u16; 8],
        /// 1 to 3 = HarJel I to III, by location.
        harjel: [u8; 8],
        /// APDS and laser anti-missile systems. Ordinary systems are `Mech::ams`.
        pd: [PointDefence; 4],
        /// Those that face the rear; bit = place in `pd`.
        pd_rear: u8,
        /// Off mounts within SYS_POINT_DEFENCE. An old row has a common switch.
        pd_off: u8,
        /// Turns the Blue Shield has run.
        blue_turns: u8,

        /// Left, right. Bit 0 the leg, bit 1 a quad's front leg.
        talon: [u8; 2],
        /// Bit = location.
        spikes: u8,
        /// Left, right: 0 none, 1 small, 2 medium, 3 large; then what they still absorb.
        shield_size: [u8; 2],
        shield_da: [u8; 2],
        shield_dc: [u8; 2],
        /// 0 none, 1 left, 2 right.
        shield_raised: u8,
        /// Heat of vibroblades used this turn.
        vibro_heat: u8,
        /// The charge under way uses 1 lances, 2 spikes.
        charge_weapon: u8,

        /// Narc pods by location: homing 1, ECM 2, haywire 4, Nemesis 8. New ones work from the next phase.
        pods: [u8; 8],
        pods_new: [u8; 8],

        /// TAG step: 1 + the unit designated, 0 none. A hit is `Mech::tagged`.
        tag_target: u8,
        tag_used: bool,
        /// The posture of the TAG shot holds for the turn.
        tag_posture: bool,

        /// By weapon.
        mounts: [WeaponX6; MAX_WEAPONS],
        /// Bins of torpedoes; bit = bin.
        torpedo_bins: u16,
        /// Core p.37: bins with a half load. Not a design's half-ton bins, whose `shots` say it; bit = bin.
        half_bins: u16,
        /// Design and surviving equipment reconstructed from the MTF and critical slots.
        prototype_jets: u8,
        prototype_sinks: u8,
        prototype_leg_sinks: u8,
        /// Bit per side, left then right. An arm mount has no bit.
        torso_tools: u8,
        rear_tools: u8,
        industrial_tsm: bool,
        jump_booster: u8,
        tracked: bool,
        external_cooling: u8,
    }
}
pub const QUAD: u8 = 1;

/// A front leg's damage; its hits count as those of `leg_hip_hit`, `leg_upper_lower_hits` and `leg_foot_hit`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FrontLeg {
    pub hip: u8,
    pub actuators: u8,
    pub foot: u8,
    pub flooded: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PointDefence {
    /// 0 none, 1 APDS, 2 Inner Sphere laser system, 3 Clan laser system.
    pub kind: u8,
    pub loc: u8,
    pub destroyed: u8,
    pub used: u8,
}

pub const ECM_ANGEL: u8 = 3;
pub const ECM_EW: u8 = 4;
pub const ECM_NOVA: u8 = 5;

pub const SYS_STEALTH: u16 = 1;
pub const SYS_NULL: u16 = 2;
pub const SYS_VOID: u16 = 4;
pub const SYS_CHAMELEON: u16 = 8;
pub const SYS_BLUE_SHIELD: u16 = 16;
pub const SYS_POINT_DEFENCE: u16 = 32;
pub const SYS_ECM: u16 = 64;
pub const SYS_PROBE: u16 = 128;
/// Off when the game starts.
pub const SYS_START_OFF: u16 = SYS_STEALTH | SYS_NULL | SYS_VOID | SYS_CHAMELEON | SYS_BLUE_SHIELD;

pub const ARMOR_KIND_ABA: u8 = 1;
pub const ARMOR_KIND_BALLISTIC_REINFORCED: u8 = 2;
pub const ARMOR_KIND_FERRO_LAMELLOR: u8 = 3;
pub const ARMOR_KIND_HARDENED: u8 = 4;
pub const ARMOR_KIND_HEAT_DISSIPATING: u8 = 5;
pub const ARMOR_KIND_IMPACT_RESISTANT: u8 = 6;
pub const ARMOR_KIND_REFLECTIVE: u8 = 7;
pub const ARMOR_KIND_REACTIVE: u8 = 8;

impl Mech {
    #[inline]
    pub fn is_quad(&self) -> bool {
        self.x6().entity_kind == QUAD
    }

    /// A leg, a quad's front legs in the places of the arms included.
    #[inline]
    pub fn is_leg(&self, loc: usize) -> bool {
        matches!(loc, LOC_LL | LOC_RL) || loc == crate::big_meks::CL && self.is_tripod() || matches!(loc, LOC_LA | LOC_RA) && self.is_quad()
    }
}

// ---- weapons ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WeaponX6 {
    /// `MOUNT_*` bits.
    pub flags: u16,
    /// PPC capacitor or Bombast laser: 0 empty, 1 charging, 2 charged.
    pub charge: u8,
    /// Machine gun array number, from 1.
    pub group: u8,
}
pub const MOUNT_JAMMED: u16 = 1;
pub const MOUNT_FEED_BROKEN: u16 = 2;
pub const MOUNT_ONE_SHOT: u16 = 4;
pub const MOUNT_IMPROVED_ONE_SHOT: u16 = 8;
pub const MOUNT_SPENT: u16 = 16;
pub const MOUNT_TORPEDO: u16 = 32;
pub const MOUNT_CAPACITOR: u16 = 64;
pub const MOUNT_QUAD_TURRET: u16 = 256;
/// The launcher's Artemis system is switched off.
pub const MOUNT_FCS_OFF: u16 = 512;
/// A launcher with Artemis whose bins were loaded with missiles of more than one kind, whatever is left in them.
/// Set by `fire6::mark_mixed`; no design of release 0.1.3 has it.
pub const MOUNT_MIXED_BINS: u16 = 1024;
/// A standard TSEMP is still spent, but now in its recharge turn.
pub const MOUNT_RECHARGING: u16 = 128;
// Bits 11–15 hold the integral munition index (munition6). Keep WeaponX6
// at four bytes and include the round in the existing state and cache keys.
pub(crate) const INTEGRAL_SHIFT: u32 = 11;
const _: () = assert!(MAX_AMMO_BINS <= 16);

impl MountedWeapon {
    /// The outer location of a weapon split between two.
    #[inline]
    pub fn second_loc(&self) -> Option<usize> {
        self.loc2.map(|l| usize::from(l.get()))
    }
}
impl Mech {
    /// New state of weapon `w`. Written through `x6_mut().mounts[w]`.
    #[inline(always)]
    pub fn mount(&self, w: usize) -> &WeaponX6 {
        &self.x6().mounts[w]
    }
}

// ---- moves ----

x6! {
    MoveX6 {
        /// The unit clears jammed autocannons instead of attacking (Core p.183).
        unjam: bool,
        /// A charge with 1 lances, 2 spikes.
        charge_weapon: u8,
        /// Where the move ends, as `MechX6::stand`. A careful entry, rolls failed on purpose and ways under bridges are marks of
        /// the path (`RunPath::careful`, `fails`, `under`).
        stand: u8,
    }
}
impl MoveX6 {
    /// The end of a move's record: `,u`, `,w<n>`; on a board with structures `,p<stand>`.
    pub fn key(&self) -> String {
        let mut k = String::new();
        if self.unjam {
            k.push_str(",u");
        }
        if self.charge_weapon != 0 {
            k.push_str(&format!(",w{}", self.charge_weapon));
        }
        if self.stand != 0 {
            k.push_str(&format!(",p{}", self.stand));
        }
        k
    }
}

// ---- declarations; every member is public ----

x6! {
    DeclarationX6 {
        /// Visible action outside the Mek projection. An anonymous pass has no declaration.
        public_action: bool,
        /// Our Mek fired outside the Mek projection. It still pays the spotting modifier (Core p.70).
        outside_attack: bool,
        /// Public indirect fire via a unit outside the Mek roster. Target index + 1 and Core p.70 modifier.
        outside_target: u8,
        outside_mod: i8,
        /// Extended declarations keep the spotter separate from weapons 25 to 28.
        spotter: u8,
        /// Core p.64. T1: upper byte is group ordinal, lower byte is target index plus one.
        targets: [u16; MAX_WEAPONS],
        /// Shots of a rotary autocannon; 0: `single_mask` decides.
        shots: [u8; MAX_WEAPONS],
        /// Bombast laser: 0 not chosen, 1 = 8 points, 2 = 12, 3 = 16.
        level: [u8; MAX_WEAPONS],
        /// Core p.197. Announced Apollo saturation, one bit per MRM.
        saturation: u32,
        /// Arrow launchers already committed in this activation. Their grids are separate.
        launches: u32,
        /// Public shot order by mount. Zero for the implicit order, else ranks 1..n.
        sequence: [u8; MAX_WEAPONS],
        /// Weapons that charge instead of firing.
        charge_mask: u32,
        /// `charge_mask` is the player's choice, 0 included; false = still open.
        charge_named: bool,
        /// Facing of the quad turret relative to the unit's.
        turret: u8,
    }
}
impl DeclarationX6 {
    /// Forgets the choices of a weapon that does not fire.
    pub fn clear(&mut self, w: usize) {
        let rank = std::mem::take(&mut self.sequence[w]);
        if rank != 0 {
            for r in &mut self.sequence {
                if *r > rank { *r -= 1; }
            }
        }
        self.clear_mode(w);
    }

    /// A grid shot carries its own rate and level but keeps its rank in the volley.
    pub fn clear_mode(&mut self, w: usize) {
        (self.shots[w], self.level[w], self.targets[w]) = (0, 0, 0);
        self.saturation &= !(1 << w);
    }

    /// What stays public when no weapon fires.
    pub const fn without_shots(self) -> Self {
        Self { public_action:self.public_action, outside_attack:self.outside_attack, launches:self.launches, sequence:self.sequence, charge_mask: self.charge_mask, charge_named: self.charge_named && self.charge_mask != 0, turret: self.turret, ..Self::NONE }
    }

    /// The end of a declaration's record: ` k<weapon>:<shots>,...`, ` g<weapon>:<level>,...`, ` e<mask>`, ` c`, ` q<facing>`.
    pub fn key(&self) -> String {
        let mut k = String::new();
        if self.public_action { k.push_str(" public1"); }
        if self.outside_attack { k.push_str(" attack1"); }
        if self.outside_target != 0 { k.push_str(&format!(" spot1:{}:{}", self.outside_target, self.outside_mod)); }
        if self.spotter != 0 {
            k.push_str(&format!(" p{}", self.spotter));
        }
        for (letter, values) in [('k', &self.shots), ('g', &self.level)] {
            let named: Vec<String> = values.iter().enumerate().filter(|(_, &v)| v != 0).map(|(w, v)| format!("{w}:{v}")).collect();
            if !named.is_empty() {
                k.push_str(&format!(" {letter}{}", named.join(",")));
            }
        }
        if self.saturation != 0 { k.push_str(&format!(" sat{:x}", self.saturation)); }
        if self.launches!=0 { k.push_str(&format!(" a{}",self.launches)); }
        if self.sequence != [0; MAX_WEAPONS] { k.push_str(&format!(" o{:?}",self.sequence)); }
        for (w, &group) in self.targets.iter().enumerate().filter(|(_, v)| **v != 0) {
            k.push_str(&format!(" T1:{w}:{group}"));
        }
        if self.charge_mask != 0 {
            k.push_str(&format!(" e{:x}", self.charge_mask));
        }
        if self.charge_named {
            k.push_str(" c");
        }
        if self.turret != 0 {
            k.push_str(&format!(" q{}", self.turret));
        }
        k
    }
}

x6! {
    HexAttackX6 {
        /// 1 + the bin named, 0 none.
        bin: u8,
        /// Shots fired, 0 = the weapon's full rate.
        shots: u8,
        /// Declared missile clearance, Core p.156.
        clear_mines: bool,
        /// As `DeclarationX6::level`.
        level: u8,
        /// What is attacked: 0 the hex, 1 the building or wall in it, 2 the bridge (Core p.135).
        kind: u8,
        /// Zero for direct fire, otherwise one plus the public spotter roster index.
        spotter: u8,
        /// What the spotter of a structure adds to the target number (Core p.70).
        spot_mod: i8,
        /// Clear and ignite are distinct MegaMek targets even at equal coordinates.
        ignite: bool,
        /// Public Apollo area order, distinct from clearing or ignition (E31).
        saturation: bool,
        /// 0 unsplit, 1 primary side, 2 alternate side, saved at declaration.
        line: u8,
        spot_line: u8,
    }
}
impl HexAttackX6 {
    /// `+<bin>.<shots>.<level>`, or nothing.
    pub fn key(&self) -> String {
        if *self == Self::NONE { return String::new(); }
        let mut key = format!("+{}.{}.{}", self.bin, self.shots, self.level);
        if self.kind != 0 { key.push_str(&format!(".{}", self.kind)); }
        if self.ignite { key.push_str(".ignite"); }
        if self.saturation { key.push_str(".sat"); }
        if self.line != 0 || self.spot_line != 0 {key.push_str(&format!(".l{}:{}",self.line,self.spot_line));}
        if self.spotter != 0 { key.push_str(&format!(".s{}", self.spotter-1)); }
        if self.clear_mines { key.push_str(".clear"); }
        key
    }
}

x6! {
    PhysicalX6 {
        /// The vibroblade is switched on.
        active: bool,
        /// The kicking leg: 1 left, 2 right; 0 the first that can kick.
        leg: u8,
        /// Location masks for which the blades are extended in a punch, left and right.
        extend: [u8; 2],
        /// An attack on the structure in an adjacent hex (Core p.135): 1 + the direction to it from the attacker's hex, 0 none.
        /// One byte, not the hex, so that a declaration stays at 24; `structure` gives the hex.
        toward: u8,
    }
}
impl PhysicalX6 {
    /// The hex of the structure that a unit at `from` attacks.
    #[inline]
    pub fn structure(&self, from: crate::hex::Coord) -> Option<crate::hex::Coord> {
        (1..=6).contains(&self.toward).then(|| from.neighbor(self.toward - 1))
    }

    /// The end of a declaration's record: ` v` active, ` l<leg>`, ` x<left>.<right>`, ` h<1-6>` a structure, as `toward`.
    pub fn key(&self) -> String {
        let mut k = String::new();
        if self.active {
            k.push_str(" v");
        }
        if self.leg != 0 {
            k.push_str(&format!(" l{}", self.leg));
        }
        if self.extend != [0; 2] {
            k.push_str(&format!(" x{}.{}", self.extend[0], self.extend[1]));
        }
        if self.toward != 0 {
            k.push_str(&format!(" h{}", self.toward));
        }
        k
    }
}

// ---- records by name ----

/// A field as a list of numbers.
pub trait Numbers {
    const ZERO: Self;
    fn put(&self, out: &mut Vec<u64>);
    /// False if the numbers do not fit.
    fn take(&mut self, from: &mut dyn Iterator<Item = u64>) -> bool;
}

macro_rules! whole {
    ($($t:ty)*) => { $(
        impl Numbers for $t {
            const ZERO: Self = 0;
            fn put(&self, out: &mut Vec<u64>) {
                out.push(u64::from(*self));
            }
            fn take(&mut self, from: &mut dyn Iterator<Item = u64>) -> bool {
                from.next().and_then(|v| <$t>::try_from(v).ok()).map(|v| *self = v).is_some()
            }
        }
    )* };
}
whole!(u8 u16 u32);

impl Numbers for i8 {
    const ZERO: Self = 0;
    fn put(&self, out: &mut Vec<u64>) {
        out.push(u64::from(*self as u8));
    }
    fn take(&mut self, from: &mut dyn Iterator<Item = u64>) -> bool {
        from.next().and_then(|v| u8::try_from(v).ok()).map(|v| *self = v as i8).is_some()
    }
}

impl Numbers for Option<crate::hex::Coord> {
    const ZERO: Self = None;
    fn put(&self, out: &mut Vec<u64>) {
        if let Some(c) = self {
            out.extend([c.x as u16 as u64, c.y as u16 as u64]);
        }
    }
    fn take(&mut self, from: &mut dyn Iterator<Item = u64>) -> bool {
        let xy = (from.next().and_then(|v| u16::try_from(v).ok()), from.next().and_then(|v| u16::try_from(v).ok()));
        let (Some(x), Some(y)) = xy else { return false };
        *self = Some(crate::hex::Coord::new(x as i16, y as i16));
        true
    }
}

impl Numbers for bool {
    const ZERO: Self = false;
    fn put(&self, out: &mut Vec<u64>) {
        out.push(u64::from(*self));
    }
    fn take(&mut self, from: &mut dyn Iterator<Item = u64>) -> bool {
        match from.next() {
            Some(v @ (0 | 1)) => {
                *self = v == 1;
                true
            }
            _ => false,
        }
    }
}

impl<T: Numbers, const N: usize> Numbers for [T; N] {
    const ZERO: Self = [T::ZERO; N];
    fn put(&self, out: &mut Vec<u64>) {
        self.iter().for_each(|x| x.put(out));
    }
    fn take(&mut self, from: &mut dyn Iterator<Item = u64>) -> bool {
        self.iter_mut().all(|x| x.take(from))
    }
}

macro_rules! parts {
    ($t:ident { $($f:ident),* }) => {
        impl Numbers for $t {
            const ZERO: Self = Self { $($f: Numbers::ZERO),* };
            fn put(&self, out: &mut Vec<u64>) {
                $(self.$f.put(out);)*
            }
            fn take(&mut self, from: &mut dyn Iterator<Item = u64>) -> bool {
                $(self.$f.take(from))&&*
            }
        }
    };
}
parts!(PointDefence { kind, loc, destroyed, used });
parts!(FrontLeg { hip, actuators, foot, flooded });
parts!(WeaponX6 { flags, charge, group });

/// Fields with their names; `x6!` implements it.
pub trait Named {
    fn changed(&self) -> Vec<(&'static str, Vec<u64>)>;
    /// False for an unknown name or values that do not fit.
    fn set(&mut self, name: &str, values: &[u64]) -> bool;
}

fn fill<T: Numbers>(field: &mut T, values: &[u64]) -> bool {
    let mut from = values.iter().copied();
    field.take(&mut from) && from.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_without_new_equipment_carries_nothing() {
        let m = Mech::from_template(0, 0, 0);
        assert!(m.x6_empty() && *m.x6() == MechX6::NONE);
        assert!(!format!("{m:?}").contains("x6"));
        let size = std::mem::size_of::<Mech>();
        println!("bytes: Mech {size}, its record {}, WeaponDeclaration {}, its record {}, the store in each {} and {}",
            std::mem::size_of::<MechX6>(), std::mem::size_of::<WeaponDeclaration>(), std::mem::size_of::<DeclarationX6>(),
            std::mem::size_of::<Kept<MechX6>>(), std::mem::size_of::<OrderStore>());
        // Keep growth of the two hot copies visible on the 64-bit release targets.
        #[cfg(target_pointer_width = "64")]
        // FA02 adds eight weapon mounts and four bins, and extends both
        // declaration arrays and the per-mount rates and levels by eight.
        // With Group A beside it 1256; measured 28 December 2026: 4% more processor time a move than at 1104 and 152.
        assert!(size <= 1256 && std::mem::size_of::<WeaponDeclaration>() <= 184);
        // The route holds 40 MP of actions and backward bits.
        assert_eq!((std::mem::size_of::<MoveCandidate>(), std::mem::size_of::<PhysicalDeclaration>()), (48, 24));
        assert_eq!(DeclarationX6::NONE.key() + &PhysicalX6::NONE.key() + &MoveX6::NONE.key() + &HexAttackX6::NONE.key(), "");
    }

    #[test]
    fn a_change_is_the_units_own_and_going_back_leaves_nothing() {
        let mut a = Mech::from_template(0, 0, 0);
        let b = a;
        a.x6_mut().shield_da = [3, 5];
        a.x6_mut().mounts[1].flags |= MOUNT_JAMMED;
        assert!(b.x6_empty() && a != b && a.mount(1).flags == MOUNT_JAMMED);
        assert!(format!("{a:?}").contains("shield_da: [3, 5]"));
        let mut c = b;
        {
            let mut x = c.x6_mut();
            x.shield_da = [3, 5];
            x.mounts[1].flags = MOUNT_JAMMED;
        }
        assert_eq!(a, c);
        let before = *c.x6();
        let mut d = c;
        d.x6_mut().shield_da = [3, 5];
        assert!(d == c && !d.x6_empty() && *d.x6() == before);
        *d.x6_mut() = MechX6::NONE;
        assert!(d.x6_empty() && d == b && *c.x6() == before);
        *a.x6_mut() = MechX6::NONE;
        assert!(a.x6_empty() && a == b);
    }

    #[test]
    fn a_name_reaches_its_field() {
        let mut m = Mech::from_template(0, 0, 0);
        assert!(m.x6_mut().set("shield_da", &[3, 5]) && m.x6_mut().set("woke", &[1]));
        assert!(!m.x6_mut().set("shield_da", &[3]) && !m.x6_mut().set("wing", &[300]) && !m.x6_mut().set("nothing", &[1]));
        assert_eq!(m.x6().changed(), vec![("woke", vec![1]), ("shield_da", vec![3, 5])]);
    }
}
