//! Rule switches for charges, deaths from above, explosions and flooding, and counters that no rule reads.
//! `BOT_ATTACK_RULES_OFF=1` turns the group off,
//! `BOT_ATTACK_RULES=<mask>` selects members; default all on.
use std::cell::Cell;

/// Core p.107: ties between ammunition explosions go in MegaMek's order.
pub const HEAT_EXPLOSION_ORDER: u32 = 1;
/// Core p.72: MegaMek's automatic choice of bin.
pub const AUTOMATIC_BIN: u32 = 2;
/// Core pp.111, 203: small and torso-mounted cockpits, and the VR pod.
pub const COCKPIT_TYPES: u32 = 4;
/// Core p.96: an explosion transferred into a location with CASE.
pub const CASE_TRANSFER: u32 = 8;
/// Core p.83: a push with a destroyed shoulder.
pub const SHOULDER_PUSH: u32 = 16;
/// Core pp.105, 110: piloting rolls after an ammunition explosion in the Heat Phase.
pub const HEAT_EXPLOSION_ROLL: u32 = 32;
/// Core p.78: charges.
pub const CHARGES: u32 = 64;
/// Core pp.79-81: deaths from above.
pub const DFA: u32 = 128;
/// Bots weigh making and receiving charges and deaths from above.
pub const BOTS_WEIGH_CHARGES: u32 = 256;
/// Core p.62: arm reversal.
pub const ARM_REVERSAL: u32 = 512;
/// Core p.49: moving through the hex of an immobile enemy 'Mech.
pub const PASS_IMMOBILE_ENEMY: u32 = 1024;
/// Core p.70: spotting does not modify the spotter's physical attacks.
pub const SPOTTING_FREE_PHYSICAL: u32 = 2048;
/// A declared attack whose target number rose above 12 is an automatic miss; heat and ammunition are spent.
pub const LATE_AUTOMATIC_MISS: u32 = 4096;
/// Core p.116: the unit fallen on goes to a random neighbouring legal hex, off the board included.
pub const FALL_ABOVE_RANDOM_HEX: u32 = 8192;
/// Core pp.77, 127: no DFA against a fully submerged 'Mech.
pub const NO_DFA_ON_SUBMERGED: u32 = 16384;
/// Core pp.83, 110, 113: a pushed 'Mech rolls at the end of the Physical Attack Phase.
pub const PUSH_ROLL_AT_END: u32 = 32768;
/// Core pp.83, 127: a breached arm still allows a push; its shoulder costs +2.
pub const BREACHED_ARM_PUSH: u32 = 65536;
/// Core p.127: a location without armour floods when a displacement or fall submerges it.
pub const SUBMERSION_FLOODS: u32 = 131072;
/// Core pp.79-80: a DFA attacker in the air stands in no water.
pub const AIRBORNE_IS_DRY: u32 = 262144;
/// Core p.50: a DFA launched from Depth 1 cannot use leg jets.
pub const NO_LEG_JETS_IN_WATER: u32 = 524288;
/// A charge or DFA is cancelled if the attacker has left its declared hex, and fails if the target has.
pub const CANCEL_IF_MOVED: u32 = 1048576;
/// Core p.79: a DFA attacker in the air occupies no hex.
pub const AIRBORNE_HOLDS_NO_HEX: u32 = 2097152;
/// Core pp.76, 78, 80: a charge or DFA displaces its target only from the hex it held when the phase began.
pub const DISPLACE_FROM_START_HEX: u32 = 4194304;
/// Core pp.80, 99: a DFA lands even if its target was removed as disarmed and immobile.
pub const DFA_LANDS_WITHOUT_TARGET: u32 = 8388608;
/// Core pp.78, 80: a unit whose charge or DFA was cancelled may make another physical attack.
pub const ATTACK_AFTER_CANCEL: u32 = 16777216;
/// A charge with a target number above 12 is made and misses.
pub const IMPOSSIBLE_CHARGE_MISSES: u32 = 33554432;
/// Core p.114: a unit destroyed by an accidental fall from above is not displaced.
pub const DESTROYED_NOT_DISPLACED: u32 = 67108864;
/// Core pp.90, 110, 203: damage a torso-mounted cockpit's head does not absorb does not count toward the phase's 20
/// points.
pub const TORSO_COCKPIT_DAMAGE: u32 = 134217728;
/// Core p.127: an explosion that destroys a submerged torso's rear armour breaches it.
pub const REAR_BLAST_BREACH: u32 = 268435456;
const ALL: u32 = 536870911;
const UNSET: u32 = u32::MAX;

thread_local! {
    static COUNTS: Cell<[u32; N_COUNTS]> = const { Cell::new([0; N_COUNTS]) };
}
// Read for every weapon of every planned volley: see thread_number.rs.
crate::thread_number! {
    static STAGES: u32 = UNSET;
    static NO_CAP: bool = false;
}

#[inline]
fn stages() -> u32 {
    let v = STAGES.get();
    if v != UNSET {
        return v;
    }
    stages_from_environment()
}

#[cold]
fn stages_from_environment() -> u32 {
    let v = if std::env::var("BOT_ATTACK_RULES_OFF").is_ok_and(|v| v == "1") {
        0
    } else {
        std::env::var("BOT_ATTACK_RULES").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(ALL) & ALL
    };
    STAGES.set(v);
    v
}

/// True when stage `s` is on.
#[inline]
pub fn on(s: u32) -> bool {
    stages() & s != 0
}

/// True when the whole group is off.
#[inline]
pub fn all_off() -> bool {
    stages() == 0
}

/// Switch the group off (true) or on (false) on this thread.
pub fn set_all_off(off: bool) {
    STAGES.with(|c| c.set(if off { 0 } else { ALL }));
}

/// Set the stage mask on this thread.
pub fn set_stages(mask: u32) {
    STAGES.with(|c| c.set(mask & ALL));
}

/// A charge was declared.
pub const C_CHARGE: usize = 0;
/// A charge hit.
pub const C_CHARGE_HIT: usize = 1;
/// A death from above was declared.
pub const C_DFA: usize = 2;
/// A death from above hit.
pub const C_DFA_HIT: usize = 3;
/// A unit was displaced by a charge or DFA.
pub const C_CD_DISPLACED: usize = 4;
/// A charge or DFA displaced a unit off the map.
pub const C_CD_OFF_MAP: usize = 5;
/// A charge or DFA was cancelled before resolution.
pub const C_CD_CANCELLED: usize = 6;
/// A weapon declaration fired with reversed arms.
pub const C_ARMS_REVERSED: usize = 7;
/// A charge or DFA attacker fell.
pub const C_CD_ATTACKER_FELL: usize = 8;
pub const N_COUNTS: usize = 9;

#[inline]
pub fn count(i: usize) {
    COUNTS.with(|c| {
        let mut v = c.get();
        v[i] = v[i].saturating_add(1);
        c.set(v)
    });
}

pub fn counts() -> [u32; N_COUNTS] {
    COUNTS.with(|c| c.get())
}

pub fn reset_counts() {
    COUNTS.with(|c| c.set([0; N_COUNTS]));
}

/// Restore the counters after a planning playout.
pub fn set_counts(v: [u32; N_COUNTS]) {
    COUNTS.with(|c| c.set(v));
}

/// True while a declared attack asks for its target number above 12.
#[inline]
pub fn no_cap() -> bool {
    NO_CAP.with(|c| c.get())
}

/// Run `f` without the limit of 12 in `weapon_to_hit_precomputed`.
pub fn uncapped<T>(f: impl FnOnce() -> T) -> T {
    NO_CAP.with(|c| c.set(true));
    let r = f();
    NO_CAP.with(|c| c.set(false));
    r
}

pub(crate) struct ScopeGuard {
    stages: u32,
    counts: [u32;N_COUNTS],
    no_cap: bool,
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        STAGES.with(|v| v.replace(std::mem::take(&mut self.stages)));
        COUNTS.with(|v| v.replace(std::mem::take(&mut self.counts)));
        NO_CAP.with(|v| v.replace(std::mem::take(&mut self.no_cap)));
    }
}
pub(crate) fn scoped(mask:u32) -> ScopeGuard {
    ScopeGuard {
        stages: STAGES.with(|v| v.replace(mask.into())),
        counts: COUNTS.with(|v| v.replace([0;N_COUNTS])),
        no_cap: NO_CAP.with(|v| v.replace(false)),
    }
}
pub(crate) fn current_mask() -> u32 { stages() }
