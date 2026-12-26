//! Rule switches for movement, pushes, hit zones and spotting, and counters that no rule reads.
//! `BOT_MOVE_RULES_OFF=1` turns the group off,
//! `BOT_MOVE_RULES=<mask>` selects members; default all on.
use std::cell::Cell;

pub const SPOTTER_MOVE_MOD: u16 = 1;
pub const MOST_HEXES_PATH: u16 = 2;
pub const PRONE_RUN_TURN: u16 = 4;
pub const CONTINUED_MOVE: u16 = 8;
pub const PUSHES: u16 = 16;
pub const PUSH_DANGER: u16 = 32;
pub const BORDER_HIT_ZONE: u16 = 64;
pub const WATER_LEG_WEAPONS: u16 = 128;
pub const INDIRECT_WATER_COVER: u16 = 256;
pub const SPOTTING_COST: u16 = 512;
pub const VR_POD: u16 = 1024;
pub const REMOVE_DISARMED: u16 = 2048;
pub const FREE_ARMS: u16 = 4096;
const ALL: u16 = 8191;
const UNSET: u16 = 0xFFFF;

thread_local! {
    static COUNTS: Cell<[u32; N_COUNTS]> = const { Cell::new([0; N_COUNTS]) };
}
// Read in inner loops: see thread_number.rs.
crate::thread_number! {
    static STAGES: u16 = UNSET;
}

#[inline]
fn stages() -> u16 {
    let v = STAGES.get();
    if v != UNSET {
        return v;
    }
    stages_from_environment()
}

#[cold]
fn stages_from_environment() -> u16 {
    let v = if std::env::var("BOT_MOVE_RULES_OFF").is_ok_and(|v| v == "1") {
        0
    } else {
        std::env::var("BOT_MOVE_RULES").ok().and_then(|v| v.parse::<u16>().ok()).unwrap_or(ALL) & ALL
    };
    STAGES.set(v);
    v
}

/// True when stage `s` is on.
#[inline]
pub fn on(s: u16) -> bool {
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

/// A move window was opened.
pub const C_WINDOW: usize = 0;
/// A decision in an open window that spends MP again.
pub const C_CONTINUE: usize = 1;
/// A window decision that stops.
pub const C_STOP: usize = 2;
/// A push was declared.
pub const C_PUSH: usize = 3;
/// A push hit.
pub const C_PUSH_HIT: usize = 4;
/// A unit was displaced off the map.
pub const C_OFF_MAP: usize = 5;
/// A domino effect began.
pub const C_DOMINO: usize = 6;
/// A unit fell in an occupied hex and its move ended there.
pub const C_STACK_FALL: usize = 7;
/// A domino target dodged.
pub const C_DODGE: usize = 8;
/// A unit with no legal hex at the end of a domino chain was destroyed.
pub const C_TRAPPED: usize = 9;
/// An accidental fall from above was resolved.
pub const C_FALL_ABOVE: usize = 10;
/// A prone turn beyond walking MP was taken as a declared run.
pub const C_PRONE_RUN_TURN: usize = 11;
/// A prone stand attempt was declared as a run although walking MP would do.
pub const C_STAND_RUN: usize = 12;
/// A fire declaration kept both arms free for the physical phase.
pub const C_ARMS_FREE: usize = 13;
/// A disarmed immobile unit was destroyed.
pub const C_DISARMED: usize = 14;
pub const N_COUNTS: usize = 15;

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

thread_local! {
    static ROLL_LOG: std::cell::RefCell<Option<Vec<(u8, u8, i32, bool)>>> = const { std::cell::RefCell::new(None) };
}

/// While started, records every piloting (`b'P'`) and deferred consciousness roll (`b'C'`) on this thread as (kind,
/// unit id, target number, passed). An automatic failure has target number 99.
pub fn roll_log_start() {
    ROLL_LOG.with(|l| *l.borrow_mut() = Some(Vec::new()));
}

/// Stop recording and return the log.
pub fn roll_log_take() -> Vec<(u8, u8, i32, bool)> {
    ROLL_LOG.with(|l| l.borrow_mut().take().unwrap_or_default())
}

#[inline]
pub(crate) fn log_roll(kind: u8, id: u8, tn: i32, pass: bool) {
    ROLL_LOG.with(|l| {
        if let Some(v) = l.borrow_mut().as_mut() {
            v.push((kind, id, tn, pass));
        }
    });
}

/// Set the stage mask on this thread.
pub fn set_stages(mask: u16) {
    STAGES.with(|c| c.set(mask & ALL));
}

pub(crate) struct ScopeGuard {
    stages: u16,
    counts: [u32;N_COUNTS],
    roll_log: Option<Vec<(u8,u8,i32,bool)>>,
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        STAGES.with(|v| v.replace(std::mem::take(&mut self.stages)));
        COUNTS.with(|v| v.replace(std::mem::take(&mut self.counts)));
        ROLL_LOG.with(|v| v.replace(std::mem::take(&mut self.roll_log)));
    }
}
pub(crate) fn scoped(mask:u16) -> ScopeGuard {
    ScopeGuard {
        stages: STAGES.with(|v| v.replace(mask.into())),
        counts: COUNTS.with(|v| v.replace([0;N_COUNTS])),
        roll_log: ROLL_LOG.with(|v| v.replace(None)),
    }
}
pub(crate) fn current_mask() -> u16 { stages() }
