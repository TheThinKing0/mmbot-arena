//! Rule switches for paths, declarations, fire, clubs, cockpits and ammunition bins, counters, and the options of a
//! game. `BOT_GAME_RULES_OFF=1` turns the group off, `BOT_GAME_RULES=<mask>` selects members; default all on. The group
//! is also off while every rule of `attack_rules` is off.
use std::cell::Cell;

/// Simulator version in the trace header.
pub const SIMULATOR: &str = "bot-sim";

/// Bit 0: options and trace header.
pub const GAME_OPTIONS: u32 = 1;
/// Alternative paths per destination hex (Core pp.45-51, 63).
pub const PATHS: u32 = 2;
/// Voluntary drop to prone (Core p.51).
pub const DROP_PRONE: u32 = 4;
/// The arm that props a prone 'Mech's fire is a choice (Core p.67).
pub const PROP_ARM_CHOICE: u32 = 8;
/// Minimum-movement stand (Core pp.49, 51).
pub const MINIMUM_STAND: u32 = 16;
/// The spotter is a choice (Core pp.62, 70).
pub const SPOTTER_CHOICE: u32 = 32;
/// Fire and smoke (Core pp.102, 123-124).
pub const FIRE_AND_SMOKE: u32 = 64;
/// Walk-on deployment (Core p.37).
pub const WALK_ON_ENTRY: u32 = 128;
/// Alternating, visible fire declarations (Core pp.39, 56, 61).
pub const ALTERNATING_FIRE: u32 = 256;
/// Command console, torso-mounted cockpit, jump in place and MASC in a continued move (Core pp.50, 203-204).
pub const COCKPITS_AND_BOOSTERS: u32 = 512;
/// Clubs (Core p.79).
pub const CLUB_ATTACKS: u32 = 1024;
/// Offer only the drops that no other drop to the same hex and facing dominates.
pub const CUT_DOMINATED_DROPS: u32 = 2048;
/// Core p.79: fire planners see a DFA attacker in the air as dry.
pub const PLANNERS_SEE_DRY: u32 = 4096;
/// Core p.79: a unit that falls under a DFA attacker in the air starts no domino effect.
pub const NO_DOMINO_UNDER_DFA: u32 = 8192;
/// Core p.78: a charger advances only from the hex it held when the phase began.
pub const ADVANCE_FROM_START_HEX: u32 = 16384;
/// A cancelled DFA lands like a jump, domino effect included.
pub const CANCELLED_DFA_LANDS: u32 = 32768;
/// Core p.127: a push is charged with the pusher's own fall when it advances into water with a bare leg.
pub const PUSH_OWN_FALL_COST: u32 = 65536;
/// A vented facing under water floods after the whole ammunition explosion.
pub const FLOOD_AFTER_EXPLOSION: u32 = 131072;
/// Order of displacements at the end of the physical phase, and leaving an occupied hex after a fall.
pub const DISPLACEMENT_ORDER: u32 = 262144;
/// Core p.95: an allotted AMS_ROUND_FIRED round counts as fired.
pub const AMS_ROUND_FIRED: u32 = 524288;
/// Core p.203: sensors and life support of the torso-mounted cockpit.
pub const TORSO_COCKPIT: u32 = 1048576;
/// Core p.203: the command console's second MechWarrior.
pub const COMMAND_CONSOLE: u32 = 2097152;
/// Ammunition bin choice (Core p.72), backward charge approaches (p.78), displacement choices (p.116) and drops after
/// a run (p.51).
pub const PLAYER_CHOICES: u32 = 4194304;
/// Core pp.45, 50, 80: movement rolls of a DFA attacker and a charger.
pub const CHARGE_DFA_ROLLS: u32 = 8388608;
/// Core pp.79-80: a DFA attacker takes its own damage in the air, before it lands.
pub const DFA_DAMAGE_IN_AIR: u32 = 16777216;
/// Core pp.51, 127: a running unit's bare leg floods when it enters water.
pub const RUN_FLOODS_LEG: u32 = 134217728;
/// Core pp.41, 49: which units take a turn in the attack phases.
pub const ATTACK_TURN_ELIGIBILITY: u32 = 268435456;
/// Core pp.51, 63, 78: paths the menu does not offer still serve drops and charges.
pub const HIDDEN_PATHS: u32 = 536870912;
/// Core p.72: a declaration names the ammunition bin of each weapon.
pub const NAMED_BIN: u32 = 33554432;
/// Core p.76: charges and DFAs resolve in the order they were declared.
pub const CHARGE_DFA_ORDER: u32 = 67108864;
/// Core pp.51, 127: bare locations flood on a jump landing in water or a standing entry into Depth 2+.
pub const ENTRY_FLOODS: u32 = 1073741824;
/// Core pp.70, 203: a spotter with an active command console takes no +1.
pub const CONSOLE_SPOTTER: u32 = 2147483648;
const ALL: u32 = 33554431 | NAMED_BIN | CHARGE_DFA_ORDER | RUN_FLOODS_LEG | ATTACK_TURN_ELIGIBILITY | HIDDEN_PATHS | ENTRY_FLOODS | CONSOLE_SPOTTER;
// Every u32 bit may be a stage, so "not read yet" lies outside the u32 range
const UNSET: u64 = u64::MAX;

thread_local! {
    static COUNTS: Cell<[u32; N_COUNTS]> = const { Cell::new([0; N_COUNTS]) };
    static OPTIONS: Cell<Option<RulesOptions>> = const { Cell::new(None) };
}
// Read in inner loops: see thread_number.rs.
crate::thread_number! {
    static STAGES: u64 = UNSET;
    static PHYS_NO_CAP: bool = false;
}

#[inline]
fn stages() -> u32 {
    let v = STAGES.get();
    if v != UNSET {
        return v as u32;
    }
    stages_from_environment()
}

#[cold]
fn stages_from_environment() -> u32 {
    let v = if std::env::var("BOT_GAME_RULES_OFF").is_ok_and(|v| v == "1") {
        0
    } else {
        std::env::var("BOT_GAME_RULES").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(ALL) & ALL
    };
    STAGES.set(u64::from(v));
    v
}

/// True when stage `s` is on.
#[inline]
pub fn on(s: u32) -> bool {
    stages() & s != 0 && !crate::attack_rules::all_off()
}

/// True when the whole group is off.
#[inline]
pub fn all_off() -> bool {
    stages() == 0 || crate::attack_rules::all_off()
}

/// Switch the group off (true) or on (false) on this thread.
pub fn set_all_off(off: bool) {
    STAGES.with(|c| c.set(if off { 0 } else { u64::from(ALL) }));
}

/// Set the stage mask on this thread.
pub fn set_stages(mask: u32) {
    STAGES.with(|c| c.set(u64::from(mask & ALL)));
}

/// True while `alternating_turns::physical_turn_eligible` asks for target numbers above 12.
#[inline]
pub fn physical_no_cap() -> bool {
    PHYS_NO_CAP.with(|c| c.get())
}

/// Run `f` without the limit of 12 in the physical to-hit functions (turn eligibility only).
pub fn physical_uncapped<T>(f: impl FnOnce() -> T) -> T {
    let before = PHYS_NO_CAP.with(|c| c.replace(true));
    let r = f();
    PHYS_NO_CAP.with(|c| c.set(before));
    r
}

/// The stage mask in force on this thread (0 while `attack_rules` is off).
pub fn mask() -> u32 {
    if crate::attack_rules::all_off() { 0 } else { stages() }
}

/// A move took a path other than the menu's ordinary one to its end state.
pub const C_PATH_ALT: usize = 0;
/// A unit dropped prone voluntarily.
pub const C_DROP_PRONE: usize = 1;
/// A prone unit propped itself on the arm it would not use by default.
pub const C_PROP_ARM: usize = 2;
/// A minimum-movement stand was attempted.
pub const C_MIN_STAND: usize = 3;
/// A unit declared a spot order.
pub const C_SPOT_ORDER: usize = 4;
/// An indirect attack named its spotter.
pub const C_INDIRECT_NAMED: usize = 5;
/// A unit entered burning hexes, or stood in one in the Heat Phase.
pub const C_FIRE_HEAT: usize = 6;
/// A hex caught fire.
pub const C_HEX_IGNITED: usize = 7;
/// A unit walked on.
pub const C_WALK_ON: usize = 8;
/// A club attack.
pub const C_CLUB: usize = 9;
/// A weapon attacked a hex.
pub const C_HEX_ATTACK: usize = 10;
/// Command console role swaps chosen in the End Phase.
pub const C_CONSOLE_SWAP: usize = 11;
/// Weapons whose declaration names a bin, chosen among two or more.
pub const C_BIN_DECLARED: usize = 12;
/// A jump landing or a standing entry into Depth 2+ flooded a bare location.
pub const C_BREACH_WATER: usize = 15;
pub const N_COUNTS: usize = 16;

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

/// How fire declarations are made (Core pp.39, 56, 61).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declarations {
    Simultaneous = 0,
    Alternating = 1,
    /// Full Core commitments, visible only to their owner until resolution.
    BlindFire = 2,
}

/// How units enter the map (Core p.37).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deployment {
    /// Placed by the scenario before the first turn.
    Placed = 0,
    /// Walk on from the home edge in the first Movement Phase.
    WalkOn = 1,
}

/// The options of one game. Append new options with a default that keeps current play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RulesOptions {
    /// Layout version of this struct and its header.
    pub version: u16,
    /// The stages in force when the game starts.
    pub stages: u32,
    /// Fire and smoke rules (Core pp.102, 123-124).
    pub fire: bool,
    /// Wind (Core p.121): no smoke anywhere.
    pub wind: bool,
    /// Rain (Core p.123): nothing ignites.
    pub rain: bool,
    pub deployment: Deployment,
    pub declarations: Declarations,
    /// true = a hex set on fire heats a 'Mech in the same turn (Core p.136), false = from the next turn (p.102).
    pub fire_now: bool,
    /// Inferno IV under Rain (Core pp.123, 190): false = no fire. Not used by any modelled weapon.
    pub inferno4_rain: bool,
    /// Kinds of choice the menus can offer: bit k = stage k of this module; bits 16 charge, 17 DFA, 18 arm reversal.
    pub scope: u32,
}

impl RulesOptions {
    /// The options of the current switches, with Core defaults.
    pub fn from_switches() -> Self {
        let m = mask();
        let attack_rule = |s: u32| u32::from(crate::attack_rules::on(s));
        RulesOptions {
            version: 2,
            stages: m,
            fire: m & FIRE_AND_SMOKE != 0,
            wind: false,
            rain: false,
            // walk-on is set by the host; by default every unit is placed in advance
            deployment: Deployment::Placed,
            declarations: if m & ALTERNATING_FIRE != 0 { Declarations::Alternating } else { Declarations::Simultaneous },
            fire_now: false,
            inferno4_rain: false,
            scope: (m & (PATHS | DROP_PRONE | PROP_ARM_CHOICE | MINIMUM_STAND | SPOTTER_CHOICE | ALTERNATING_FIRE | CLUB_ATTACKS | NAMED_BIN))
                | attack_rule(crate::attack_rules::CHARGES) << 16 | attack_rule(crate::attack_rules::DFA) << 17 | attack_rule(crate::attack_rules::ARM_REVERSAL) << 18,
        }
    }

    /// These options with walk-on deployment (Core p.37) when its stage is on.
    pub fn with_walk_on(self) -> Self {
        if self.stages & WALK_ON_ENTRY == 0 {
            return self;
        }
        RulesOptions { deployment: Deployment::WalkOn, scope: self.scope | WALK_ON_ENTRY, ..self }
    }

    /// One line for a trace header: `version stages fire wind rain deployment declarations scope`, then `firenow` and
    /// `inf4rain`.
    pub fn header(&self) -> String {
        let v2 = if self.version >= 2 {
            format!(" firenow={} inf4rain={}", u8::from(self.fire_now), u8::from(self.inferno4_rain))
        } else {
            String::new()
        };
        format!("v{} stages={} fire={} wind={} rain={} deploy={} decl={} scope={}{v2}", self.version, self.stages,
            u8::from(self.fire), u8::from(self.wind), u8::from(self.rain), self.deployment as u8,
            self.declarations as u8, self.scope)
    }

    /// Inverse of `header`.
    pub fn parse(s: &str) -> Option<Self> {
        let mut it = s.split_whitespace();
        let version: u16 = it.next()?.strip_prefix('v')?.parse().ok()?;
        let mut kv = std::collections::HashMap::new();
        for p in it {
            let (k, v) = p.split_once('=')?;
            kv.insert(k, v.parse::<u32>().ok()?);
        }
        Some(RulesOptions {
            version,
            stages: *kv.get("stages")?,
            fire: *kv.get("fire")? != 0,
            wind: *kv.get("wind")? != 0,
            rain: *kv.get("rain")? != 0,
            deployment: if *kv.get("deploy")? == 1 { Deployment::WalkOn } else { Deployment::Placed },
            declarations: match *kv.get("decl")? {
                0 => Declarations::Simultaneous, 1 => Declarations::Alternating,
                2 => Declarations::BlindFire, _ => return None,
            },
            scope: *kv.get("scope")?,
            fire_now: kv.get("firenow").is_some_and(|&v| v != 0),
            inferno4_rain: kv.get("inf4rain").is_some_and(|&v| v != 0),
        })
    }
}

/// The options of the game on this thread (from the switches until a host sets them).
pub fn options() -> RulesOptions {
    OPTIONS.with(|c| c.get()).unwrap_or_else(RulesOptions::from_switches)
}

/// Set the options of the game on this thread; `None` returns to the switches.
pub fn set_options(o: Option<RulesOptions>) {
    OPTIONS.with(|c| c.set(o));
}

pub(crate) struct ScopeGuard {
    stages: u64,
    counts: [u32;N_COUNTS],
    options: Option<RulesOptions>,
    phys_no_cap: bool,
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        STAGES.with(|v| v.replace(std::mem::take(&mut self.stages)));
        COUNTS.with(|v| v.replace(std::mem::take(&mut self.counts)));
        OPTIONS.with(|v| v.replace(std::mem::take(&mut self.options)));
        PHYS_NO_CAP.with(|v| v.replace(std::mem::take(&mut self.phys_no_cap)));
    }
}
pub(crate) fn scoped(mask:u32, options:RulesOptions) -> ScopeGuard {
    ScopeGuard {
        stages: STAGES.with(|v| v.replace(mask.into())),
        counts: COUNTS.with(|v| v.replace([0;N_COUNTS])),
        options: OPTIONS.with(|v| v.replace(Some(options))),
        phys_no_cap: PHYS_NO_CAP.with(|v| v.replace(false)),
    }
}
