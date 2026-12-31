//! Choices made outside the movement, fire and physical menus: equipment switches, raised shields, heat orders.
//! Initiative orders the prompts (Core p.39). End choices take effect together (owner ruling, 26 Dec).
//!
//! Every loop that plays a round calls the same four functions: `before_movement`, `before_fire`, `before_physical` and
//! `end_round`. A loop that begins inside a round starts with the next one. Where nobody can be asked (`idle`: every
//! roster of release 0.1.3 without a switch) each returns after a look at the units: no dice, no memory, no change.
use crate::hex::Board;
use crate::mech::*;
use crate::equipment_switches::{EquipmentSwitches, SINKS_OFF};
use crate::tag6::TagShot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// After the first Initiative roll, before the first move.
    Start,
    /// The start of the Movement, Ranged Attack and Physical Attack Phase.
    Movement,
    Ranged,
    Physical,
    /// The start of the Heat Phase.
    Heat,
    /// After the Heat Phase, shutdown and recovery.
    End,
}

/// One thing a unit decides. Its answer is a `u8` from `options`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// `SYS_*` bit: 0 off, 1 on.
    System(u16),
    /// A separate APDS or laser AMS on a Mek with several (Core p.206).
    Defence(u8),
    /// Weapon: 0 off, 1 on.
    Weapon(u8),
    /// Heat sinks off.
    Sinks,
    /// Capacitor or Bombast laser: 0 empty, 2 charged.
    Charge(u8),
    /// 0 none, 1 left arm, 2 right arm.
    Shield,
    /// 0 none, 1 coolant pod, 2 radical heat sinks.
    HeatOrder,
    /// Artemis IV or V of a launcher (Core pp.180, 197): 0 off, 1 on.
    Guidance(u8),
    /// Core pp.180,198. Zero is the primary computer.
    Computer(u8),
}

/// Core pp.103–104,117, 0461. Also applies when reverting a provisional heat order.
pub fn eligible(m: &Mech, q: Question) -> bool {
    m.alive && !m.pilot_unconscious && !m.x6().woke && (!m.shutdown || q == Question::Sinks)
}

/// What `m` decides at `step`. Nothing for a unit of a released design while no switch is on.
pub fn questions(step: Step, switches: EquipmentSwitches, m: &Mech) -> Vec<Question> {
    let mut out = Vec::new();
    if !switches.asks() && !crate::fire6::settles(m) {
        return out;
    }
    // Core p.103
    let choose_sinks = switches.on(SINKS_OFF) || m.x6().laser_sinks() || m.x6().compact_sinks();
    if m.active_heat_sinks > 0 && matches!(step, Step::Start | Step::End) && choose_sinks && eligible(m, Question::Sinks) {
        out.push(Question::Sinks);
    }
    if !eligible(m, Question::HeatOrder) { return out; }
    // Core p.208
    if step == Step::Heat && (m.x6().cool_pods > 0 || m.x6().rhs == crate::cooling6::RHS_WORKS) {
        out.push(Question::HeatOrder);
    }
    if matches!(step, Step::Start | Step::End) {
        if switches.on(crate::equipment_switches::C3) && m.x6().c3_kind != 0 {
            out.push(Question::Computer(0));
            for (i, &kind) in m.x6().c3_local.iter().enumerate() {
                if kind != 0 { out.push(Question::Computer(i as u8 + 1)); }
            }
        }
        out.extend(crate::ecm6::switches(switches, m).into_iter().map(Question::System));
    }
    // Gauss rifles (GAUSS) and arrays (E8)
    if matches!(step, Step::Start | Step::End) {
        let offered = crate::table6::switches(switches, m);
        out.extend((0..m.num_weapons).filter(|w| offered >> w & 1 != 0).map(Question::Weapon));
    }
    crate::special6::questions(step, switches, m, &mut out);
    if matches!(step, Step::Start | Step::End) {
        out.extend(crate::stealth6::switches(m).into_iter().map(Question::System));
    }
    if m.x6().shield_size != [0; 2] && phase(step) && crate::melee6::may_raise(m) {
        out.push(Question::Shield);
    }
    out
}

/// The pilot came to in this End Phase: no other action in it (Core p.117). Noted only where a question depends on it,
/// so that other units keep their records.
pub(crate) fn woke(m: &mut Mech, switches: EquipmentSwitches) {
    if !questions(Step::End, switches, m).is_empty() {
        m.x6_mut().woke = true;
    }
}

/// The order in which units make a choice outside the phases' own turns: as in a phase, the side that lost Initiative
/// first (Core p.39).
pub fn choice_order(mechs: &[Mech], loser: u8, asked: impl Fn(&Mech) -> bool) -> Vec<usize> {
    crate::combat::team_order(mechs, loser, 1 - loser, |m| !m.pilot_unconscious && !m.x6().woke && asked(m))
}

impl Question {
    pub fn get(self, m: &Mech) -> u8 {
        match self {
            Question::System(bit) if bit & crate::ecm6::SYS_WATCHDOG != 0 => (!crate::ecm6::switched_off(m, bit)).into(),
            Question::System(bit) => (m.x6().sys_on & bit != 0).into(),
            Question::Defence(k) => crate::pd6::powered(m, k as usize).into(),
            Question::Computer(0) => (!m.x6().c3_off).into(),
            Question::Computer(k) => (!m.x6().c3_local_off[k as usize - 1]).into(),
            Question::Weapon(w) => (m.x6().weap_off >> w & 1 == 0).into(),
            Question::Sinks => m.x6().sinks_off,
            Question::Charge(w) => m.mount(w as usize).charge,
            Question::Shield => m.x6().shield_raised,
            Question::HeatOrder => m.x6().heat_order,
            Question::Guidance(w) => (m.mount(w as usize).flags & MOUNT_FCS_OFF == 0).into(),
        }
    }

    pub fn set(self, m: &mut Mech, v: u8) {
        match self {
            // A suite or probe gets its bit with its first turn off; until then it is on, and the unit has no record of it.
            Question::System(bit) if bit & crate::ecm6::SYS_WATCHDOG != 0 => {
                let fitted = m.x6().sys_fitted | if v == 0 { bit } else { 0 };
                let on = m.x6().sys_on & !bit | if v == 0 { 0 } else { fitted & bit };
                if (fitted, on) != (m.x6().sys_fitted, m.x6().sys_on) {
                    let mut x = m.x6_mut();
                    (x.sys_fitted, x.sys_on) = (fitted, on);
                }
            }
            Question::Defence(k) => crate::pd6::set_power(m, k as usize, v != 0),
            Question::System(bit) => m.x6_mut().sys_on = m.x6().sys_on & !bit | if v == 0 { 0 } else { bit },
            Question::Computer(k) => crate::c3net6::power(m, k, v != 0),
            Question::Weapon(w) => m.x6_mut().weap_off = m.x6().weap_off & !(1 << w) | u32::from(v == 0) << w,
            Question::Sinks => {
                if m.x6().individual_sinks() {
                    crate::sinks6::set_slot_masks(m, &[0; 8]);
                }
                m.x6_mut().sinks_off = v;
            }
            Question::Charge(w) => m.x6_mut().mounts[w as usize].charge = v,
            Question::Shield => m.x6_mut().shield_raised = v,
            Question::HeatOrder => m.x6_mut().heat_order = v,
            Question::Guidance(w) => {
                let flags = m.mount(w as usize).flags & !MOUNT_FCS_OFF | if v == 0 { MOUNT_FCS_OFF } else { 0 };
                m.x6_mut().mounts[w as usize].flags = flags;
            }
        }
    }

    pub fn options(self, m: &Mech) -> Vec<u8> {
        match self {
            Question::System(SYS_STEALTH) if m.x6().sys_on & SYS_ECM == 0 => vec![0],
            Question::System(_) | Question::Defence(_) | Question::Weapon(_) | Question::Computer(_) | Question::Guidance(_) => vec![0, 1],
            Question::Sinks => (0..=m.active_heat_sinks).collect(),
            Question::Charge(_) => vec![0, 2],
            Question::Shield => {
                let whole = |arm: usize| crate::melee6::shield(m, arm);
                [(0, true), (1, whole(0)), (2, whole(1))].into_iter().filter(|o| o.1).map(|o| o.0).collect()
            }
            Question::HeatOrder => crate::cooling6::orders(m),
        }
    }
}

/// The shared calculator: expected gain of answer `v` for unit `i`, in points of damage. No dice. A stage gives its
/// question a line that returns early; until then every answer is worth the same and the present state stays.
#[allow(unused_variables)]
pub fn value(step: Step, board: &Board, mechs: &[Mech], i: usize, q: Question, v: u8) -> f32 {
    let snow = i32::from(crate::terrain6::snow_cooling(board, &mechs[i]));
    if q == Question::Sinks {
        return crate::sinks6::off_value_in(mechs, i, v, snow);
    }
    if let Question::System(SYS_ECM | SYS_PROBE | crate::ecm6::SYS_WATCHDOG) = q {
        if mechs[i].x6().ecm_kind == ECM_NOVA && q != Question::System(SYS_PROBE) {
            return crate::mek_c::nova_value(board, mechs, i, v);
        }
        return crate::ecm6::switch_value(v);
    }
    if let Question::Weapon(w) = q {
        return crate::table6::switch_on_board(Some(board), mechs, i, w as usize, v != 0);
    }
    match q {
        Question::Charge(w) => return crate::special6::charge_on_board(Some(board), mechs, i, w as usize, v, snow),
        Question::Guidance(w) => return crate::special6::guidance_value(mechs, i, w as usize, v != 0),
        Question::Defence(k) => return crate::special6::defence_value(mechs, i, mechs[i].x6().pd[k as usize].kind, v != 0, snow),
        Question::System(SYS_POINT_DEFENCE) => return crate::special6::laser_ams_value_in(mechs, i, v != 0, snow),
        _ => {}
    }
    if let Question::System(bit @ (SYS_STEALTH | SYS_NULL | SYS_VOID | SYS_CHAMELEON)) = q {
        return crate::stealth6::switch_value(board, mechs, i, bit, v);
    }
    if q == Question::HeatOrder {
        return crate::cooling6::order_value(board, mechs, i, v);
    }
    if q == Question::System(SYS_BLUE_SHIELD) {
        return crate::pd6::shield_value(mechs, i, v != 0);
    }
    if q == Question::Shield {
        return crate::melee6::raise_ev(step, board, mechs, i, v);
    }
    0.0
}

pub trait Policy {
    /// Index into `options`.
    fn answer(&mut self, step: Step, board: &Board, mechs: &[Mech], i: usize, q: Question, options: &[u8]) -> usize {
        best(step, board, mechs, i, q, options)
    }

    /// The TAG turn of one unit of `pool`; `made` holds the turns before it.
    fn tag(&mut self, board: &Board, mechs: &[Mech], _made: &[TagShot], pool: &[usize]) -> TagShot {
        crate::tag6::choose(board, mechs, pool)
    }
}

/// The policy of every bot that does not search.
pub struct Shared;
impl Policy for Shared {}

/// The answer worth most; the present state wins ties.
pub fn best(step: Step, board: &Board, mechs: &[Mech], i: usize, q: Question, options: &[u8]) -> usize {
    let now = q.get(&mechs[i]);
    let mut at = options.iter().position(|&v| v == now).unwrap_or(0);
    let mut top = value(step, board, mechs, i, q, options[at]);
    for (k, &v) in options.iter().enumerate() {
        let e = value(step, board, mechs, i, q, v);
        if e > top {
            (at, top) = (k, e);
        }
    }
    at
}

/// No step does anything: no switch is on that asks a unit (`EquipmentSwitches::asks`; the avalanche counts as one), no unit has new
/// equipment. A switch for what a board may hold leaves the board idle, with structures on it too while no unit stands in or on one (its place is a record).
#[inline]
pub fn idle(board: &Board, mechs: &[Mech]) -> bool {
    !board.switches.asks() && !mechs.iter().any(crate::fire6::settles)
}

/// After the Initiative roll, before the first move. `first`: the first round of the game.
pub fn before_movement(first: bool, board: &Board, mechs: &mut [Mech], loser: u8, policy: &mut dyn Policy) {
    if idle(board, mechs) {
        return;
    }
    if first {
        run(Step::Start, board, mechs, loser, policy);
        for m in mechs.iter_mut() { crate::c3net6::begin(m); }
    }
    run(Step::Movement, board, mechs, loser, policy);
}

/// After the last move, before the first volley is planned: the TAG step, then the start of the Ranged Attack Phase. The roll for 20
/// points of damage in the Movement Phase (p.110) belongs to its last move (`combat::apply_move_recorded`).
pub fn before_fire(board: &mut Board, mechs: &mut [Mech], loser: u8, policy: &mut dyn Policy, rng: &mut crate::rng::Rng) {
    if idle(board, mechs) {
        return;
    }
    after_movement(board, mechs, loser, policy, rng);
    run(Step::Ranged, board, mechs, loser, policy);
}

/// After the last shot, before the first physical attack is planned.
pub fn before_physical(board: &Board, mechs: &mut [Mech], loser: u8, policy: &mut dyn Policy) {
    run(Step::Physical, board, mechs, loser, policy);
}

/// Before the Heat Phase, for a loop that plays no End Phase after it; `end_round` has it too.
pub fn before_heat(board: &Board, mechs: &mut [Mech], loser: u8, policy: &mut dyn Policy) {
    if idle(board, mechs) {
        return;
    }
    crate::melee6::lower_shields(mechs);
    run(Step::Heat, board, mechs, loser, policy);
}

/// `combat::resolve_end_phase` with the Heat step before the Heat Phase and the End step after the pilots woke up, unless
/// the game is over. `board` is the game's own: a structure that an avalanche breaks falls there too (Core p.125).
pub fn end_round(board: &mut Board, mechs: &mut [Mech], loser: u8, policy: &mut dyn Policy, rng: &mut crate::rng::Rng) {
    crate::combat::end_phases(crate::terrain6::Land::own(board), mechs, rng, Some((loser, policy)));
}

/// What the units of `team` answer at `step` (`ask` says which answers), in the order of their turns, for a host that carries it
/// out itself: the live game, where each side answers for its own units. End orders share one pre-decision view.
pub fn answers(step: Step, board: &Board, mechs: &[Mech], loser: u8, team: u8, policy: &mut dyn Policy) -> Vec<(usize, Question, u8)> {
    let mut out = vec![];
    if idle(board, mechs) {
        return out;
    }
    let mut units = mechs.to_vec();
    if phase(step) {
        crate::melee6::lower_shields(&mut units);
    }
    for i in choice_order(&units, loser, |m| m.team == team && !questions(step, board.switches, m).is_empty()) {
        ask(step, board, &mut units, i, policy, &mut |q, v| out.push((i, q, v)));
        if step == Step::End { units[i] = mechs[i]; }
    }
    out
}

/// All questions of unit `i`; `told` hears each answer that changes something, and every heat order: it holds for one Heat
/// Phase, while the modes that carry it in MegaMek stay.
fn ask(step: Step, board: &Board, mechs: &mut [Mech], i: usize, policy: &mut dyn Policy, told: &mut dyn FnMut(Question, u8)) {
    // The fitted bit counts too: a suite or probe gets it with its first turn off.
    let systems = |m: &Mech| (m.x6().sys_fitted, m.x6().sys_on);
    let before = systems(&mechs[i]);
    for q in questions(step, board.switches, &mechs[i]) {
        let options = q.options(&mechs[i]);
        let now = q.get(&mechs[i]);
        let pending = step == Step::End && match q {
            Question::System(bit) => mechs[i].x6().sys_pending & bit != 0,
            Question::Defence(_) => mechs[i].x6().sys_pending & SYS_POINT_DEFENCE != 0,
            _ => false,
        };
        if !pending && options.len() < 2 && options.contains(&now) {
            continue;
        }
        // An answer that is none of the options leaves things as they are, or takes the first legal one.
        let kept = if options.contains(&now) { now } else { options[0] };
        let v = options.get(policy.answer(step, board, mechs, i, q, &options)).copied().unwrap_or(kept);
        q.set(&mut mechs[i], v);
        if pending || v != now || q == Question::HeatOrder {
            told(q, v);
        }
    }
    if step == Step::End {
        if mechs[i].x6().sys_pending != 0 { mechs[i].x6_mut().sys_pending = 0; }
    } else if systems(&mechs[i]) != before {
        crate::combat::refresh_pods(board, mechs);
    }
}

fn phase(step: Step) -> bool {
    matches!(step, Step::Movement | Step::Ranged | Step::Physical)
}

/// Plays one step. `loser` lost Initiative this turn. No dice, and no work beyond a look at each unit where nobody is asked.
pub fn run(step: Step, board: &Board, mechs: &mut [Mech], loser: u8, policy: &mut dyn Policy) {
    if idle(board, mechs) {
        return;
    }
    if phase(step) {
        crate::melee6::lower_shields(mechs);
    }
    let order = choice_order(mechs, loser, |m| !questions(step, board.switches, m).is_empty());
    if step == Step::End && !order.is_empty() {
        // Each pilot may plan dependent switches together (ECM and stealth),
        // but sees no other pilot's answers until the simultaneous commit.
        let mut view = mechs.to_vec();
        for i in order {
            ask(step, board, &mut view, i, policy, &mut |_, _| {});
            std::mem::swap(&mut view[i], &mut mechs[i]);
        }
        crate::combat::refresh_pods(board, mechs);
    } else {
        for i in order { ask(step, board, mechs, i, policy, &mut |_, _| {}); }
    }
}

/// Between the Movement and the Ranged Attack Phase: TAG (Core p.53).
pub fn after_movement(board: &Board, mechs: &mut [Mech], loser: u8, policy: &mut dyn Policy, rng: &mut crate::rng::Rng) {
    crate::narc6::end_phase(mechs);
    if board.switches.on(crate::equipment_switches::TAG_STEP) {
        crate::tag6::step(board, mechs, loser, rng, &mut |board, mechs, made, pool| policy.tag(board, mechs, made, pool));
    }
}
