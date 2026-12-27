//! State of the equipment that release 0.1.3 does not play. It is reached by `x6()` and changed by `x6_mut()`, never by a
//! field: how a record is kept is private to this file.
//!
//! `Mech` and `WeaponDeclaration` keep theirs in a `Kept`, for which there are two stores to choose from; `MoveCandidate`,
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

/// The store in use: `Inline` or `Shared`. This line is all that changes with it.
pub type Kept<T> = Inline<T>;

pub trait Record: Copy + Eq + std::hash::Hash + Send + Sync + std::fmt::Debug + 'static {
    const EMPTY: &'static Self;
    fn all() -> &'static Mutex<HashSet<&'static Self>>;
}

/// The record itself, copied with its owner. `some` is false while it is at its default, so that asking for it is cheap.
#[derive(Clone, Copy)]
pub struct Inline<T: Record> {
    value: T,
    some: bool,
}
impl<T: Record> Inline<T> {
    pub const NONE: Self = Self { value: *T::EMPTY, some: false };

    #[inline(always)]
    fn get(&self) -> &T {
        &self.value
    }

    #[inline(always)]
    pub fn is_none(&self) -> bool {
        !self.some
    }

    fn of(value: &T) -> Self {
        Self { value: *value, some: value != T::EMPTY }
    }

    pub fn count() -> usize {
        0
    }
}
impl<T: Record> PartialEq for Inline<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.some == other.some && (!self.some || self.value == other.value)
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
    Kept::<T>::count()
}

/// A record being changed. It is put back when this is dropped, at the end of the statement for `m.x6_mut().woke = true`.
/// Several changes in a row: `let mut x = m.x6_mut();`, so that the record is put back once.
pub struct Change<'a, T: Record> {
    place: &'a mut Kept<T>,
    value: T,
}
impl<T: Record> Deref for Change<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T: Record> DerefMut for Change<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}
impl<T: Record> Drop for Change<'_, T> {
    fn drop(&mut self) {
        if self.value != *self.place.get() {
            *self.place = Kept::of(&self.value);
        }
    }
}

macro_rules! kept_on {
    ($owner:ident, $record:ident) => {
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
            pub fn x6_mut(&mut self) -> Change<'_, $record> {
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
kept_on!(Mech, MechX6);
kept_on!(WeaponDeclaration, DeclarationX6);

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

// ---- units ----

x6! {
    MechX6 {
        /// 0 biped, `QUAD`.
        entity_kind: u8,
        /// A quad's front legs, left and right. Their armour, structure and slots stand in the places of the arms.
        front_leg: [FrontLeg; 2],
        /// Facing of the quad turret relative to the unit's.
        turret_facing: u8,
        turret_locked: u8,

        /// `ECM_ANGEL`, else 0: `Mech::has_ecm` alone is a Guardian, Clan or Watchdog suite.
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
        matches!(loc, LOC_LL | LOC_RL) || matches!(loc, LOC_LA | LOC_RA) && self.is_quad()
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
// Bits 11–15 hold the integral munition index (munition6). Keep WeaponX6
// at four bytes and include the round in the existing state and cache keys.
pub(crate) const INTEGRAL_SHIFT: u32 = 11;
const _: () = assert!(MAX_AMMO_BINS <= 16);

impl MountedWeapon {
    /// The outer location of a weapon split between two.
    #[inline]
    pub fn second_loc(&self) -> Option<usize> {
        self.loc2.map(usize::from)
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
    }
}
impl MoveX6 {
    /// The end of a move's record: `,u`, `,w<n>`.
    pub fn key(&self) -> String {
        let mut k = String::new();
        if self.unjam {
            k.push_str(",u");
        }
        if self.charge_weapon != 0 {
            k.push_str(&format!(",w{}", self.charge_weapon));
        }
        k
    }
}

// ---- declarations; every member is public ----

x6! {
    DeclarationX6 {
        /// Shots of a rotary autocannon; 0: `single_mask` decides.
        shots: [u8; MAX_WEAPONS],
        /// Bombast laser: 0 not chosen, 1 = 8 points, 2 = 12, 3 = 16.
        level: [u8; MAX_WEAPONS],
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
        (self.shots[w], self.level[w]) = (0, 0);
    }

    /// What stays public when no weapon fires.
    pub const fn without_shots(self) -> Self {
        Self { charge_mask: self.charge_mask, charge_named: self.charge_named && self.charge_mask != 0, turret: self.turret, ..Self::NONE }
    }

    /// The end of a declaration's record: ` k<weapon>:<shots>,...`, ` g<weapon>:<level>,...`, ` e<mask>`, ` c`, ` q<facing>`.
    pub fn key(&self) -> String {
        let mut k = String::new();
        for (letter, values) in [('k', &self.shots), ('g', &self.level)] {
            let named: Vec<String> = values.iter().enumerate().filter(|(_, &v)| v != 0).map(|(w, v)| format!("{w}:{v}")).collect();
            if !named.is_empty() {
                k.push_str(&format!(" {letter}{}", named.join(",")));
            }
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
        /// As `DeclarationX6::level`.
        level: u8,
    }
}
impl HexAttackX6 {
    /// `+<bin>.<shots>.<level>`, or nothing.
    pub fn key(&self) -> String {
        if *self == Self::NONE { String::new() } else { format!("+{}.{}.{}", self.bin, self.shots, self.level) }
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
    }
}
impl PhysicalX6 {
    /// The end of a declaration's record: ` v` active, ` l<leg>`, ` x<left>.<right>`.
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
            std::mem::size_of::<Kept<MechX6>>(), std::mem::size_of::<Kept<DeclarationX6>>());
        // Keep growth of the two hot copies visible on the 64-bit release targets.
        #[cfg(target_pointer_width = "64")]
        assert!(size <= 1104 && std::mem::size_of::<WeaponDeclaration>() <= 152);
        // What lies in place fits the padding.
        assert_eq!((std::mem::size_of::<MoveCandidate>(), std::mem::size_of::<PhysicalDeclaration>()), (32, 24));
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
