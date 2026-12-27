//! Rotary autocannons: rate of fire, jams, clearing a jam. LB-X, light and ProtoMech autocannons are rows and loads only.
use crate::combat::{prob_2d6, WeaponDeclaration, AIM_NONE};
use crate::fire6;
use crate::hex::Board;
use crate::mech::*;
use crate::movement::MoveCandidate;
use crate::rng::Rng;

pub const MAX_RATE: u8 = 6;
/// Rotary autocannons one unit's salvo search handles.
const GUNS: usize = 4;
/// Heat cap a rate is chosen under when the planner gave none.
pub const HEAT_CAP: i32 = 13;

pub const fn is_rotary(w: WeaponType) -> bool {
    matches!(w, WeaponType::RAC2 | WeaponType::RAC5 | WeaponType::ClanRAC2 | WeaponType::ClanRAC5)
}

/// Weapon `w` is a rotary autocannon with a declared rate.
#[inline]
pub fn rotary(m: &Mech, w: usize) -> bool {
    is_rotary(m.weapons[w].wtype)
}

/// Rounds one burst of weapon `w` can take from `bin`: all of one munition.
fn burst_rounds(m: &Mech, w: usize, bin: u8) -> u16 {
    fire6::rounds_of(m, w, fire6::munition(m, w, bin))
}

/// Highest natural attack roll that jams the gun, 0 for none (Core pp.183, 242).
pub const fn jam_roll(shots: u8) -> i32 {
    match shots {
        0 | 1 => 0,
        2 | 3 => 2,
        4 | 5 => 3,
        _ => 4,
    }
}

/// Rounds weapon `w` fires in this declaration.
pub fn shots(m: &Mech, w: usize, d: &WeaponDeclaration) -> u8 {
    let single = d.single_mask >> w & 1 == 1;
    if !rotary(m, w) {
        return crate::combat::rapid_fire_shots(m, w, single);
    }
    let named = if single { 1 } else { d.x6().shots[w].clamp(1, MAX_RATE) };
    u16::from(named).min(burst_rounds(m, w, d.bin[w])).max(1) as u8
}

/// A rate is named for every rotary autocannon that fires, and for nothing else.
pub fn check(m: &Mech, w: usize, fired: bool, d: &WeaponDeclaration) -> Result<(), &'static str> {
    let rate = d.x6().shots[w];
    if !fired || w >= m.num_weapons as usize || !rotary(m, w) {
        return if rate == 0 { Ok(()) } else { Err("rate on a weapon that has none") };
    }
    if rate == 0 || rate > MAX_RATE || d.single_mask >> w & 1 == 1 {
        return Err("missing or invalid rate");
    }
    if u16::from(rate) > burst_rounds(m, w, d.bin[w]) {
        return Err("rate above the rounds left");
    }
    Ok(())
}

/// The dice of an attack that cannot hit are rolled where a jam depends on them (Core pp.183, 242).
pub fn rolls_for_jam(m: &Mech, w: usize, shots: u8) -> bool {
    shots > 1 && rotary(m, w)
}

pub fn jam(m: &mut Mech, w: usize, roll: i32, shots: u8) {
    // One round never jams, whatever the roll (Core p.183).
    if shots > 1 && roll <= jam_roll(shots) && rotary(m, w) {
        m.x6_mut().mounts[w].flags |= MOUNT_JAMMED;
    }
}

fn clear_chance(m: &Mech) -> f32 {
    prob_2d6(i32::from(m.gunnery) + 3)
}

/// Expected damage of `rate` shots less what a jam costs: the damage of a full burst on every turn until the gun is
/// expected to be clear. `hit` = chance to hit times the damage of a round.
pub fn rate_value(m: &Mech, hit: f32, rate: u8) -> f32 {
    let burst = |k: u8| expected_cluster_hits(k, 0) * hit;
    let jam = match jam_roll(rate) {
        0 => 0.0,
        r => 1.0 - prob_2d6(r + 1),
    };
    burst(rate) - jam * (1.0 / clear_chance(m).max(0.01)).min(4.0) * burst(MAX_RATE)
}

/// The bots' largest rate with `rounds` left: with rounds for fewer than `bot::UAC_SCARCE_VOLLEYS` full bursts of every such
/// gun, a shot worse than `bot::UAC_SCARCE_TN` spends no more than keeps that many volleys. As the Ultra gun's second shot.
pub fn useful_rate(m: &Mech, w: usize, tn: i32, rounds: u16) -> u8 {
    let most = rounds.min(u16::from(MAX_RATE)) as u8;
    let guns = (0..m.num_weapons as usize).filter(|&k| m.weapons[k].wtype == m.weapons[w].wtype && m.weapon_ready(k)).count().max(1) as u16;
    let volleys = crate::bot::UAC_SCARCE_VOLLEYS as u16 * guns;
    let left = m.ammo_for(m.weapons[w].wtype);
    if tn <= crate::bot::UAC_SCARCE_TN || left >= volleys * u16::from(MAX_RATE) {
        return most;
    }
    most.min((left / volleys).max(1) as u8)
}

/// One row of the rate step (option type 6): rounds, aimed location or `AIM_NONE`, target number, expected damage less the
/// jam's cost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateRow {
    pub shots: u8,
    pub aim: u8,
    pub tn: i32,
    pub value: f32,
}

/// Every legal rate of gun `w` for a shot that is legal at `tn`, with `rounds` not yet promised, then one round aimed at each legal
/// location. None is left out for being poor.
pub fn rate_options(board: &Board, a: &Mech, t: &Mech, w: usize, tn: i32, cover: bool, rounds: u16) -> Vec<RateRow> {
    if !rotary(a, w) {
        return vec![];
    }
    let damage = f32::from(a.weapons[w].wtype.spec().damage);
    let mut out: Vec<RateRow> = (1..=rounds.min(u16::from(MAX_RATE)) as u8)
        .map(|k| RateRow { shots: k, aim: AIM_NONE, tn, value: rate_value(a, prob_2d6(tn) * damage, k) }).collect();
    if !out.is_empty() {
        out.extend((0..8u8).filter_map(|loc| match crate::combat::aimed_shot(board, a, t, w, loc, 1, tn, cover, false) {
            crate::combat::AimedShot::At(_, tn) => Some(RateRow { shots: 1, aim: loc, tn, value: prob_2d6(tn) * damage }),
            _ => None,
        }));
    }
    out
}

/// The unjam step (option type 7) after a move is picked: both answers where the declaration is legal, else no step.
pub fn unjam_options(m: &Mech, mv: &MoveCandidate) -> &'static [bool] {
    if may_unjam(m, mv) { &[false, true] } else { &[] }
}

/// The rotary autocannons of one salvo: for each amount of heat (1 a round) the best rates that spend it.
pub struct Salvo {
    n: usize,
    guns: [usize; GUNS],
    /// `best[h]`: value and rate of each gun; no entry spends more than `h`.
    best: [(f32, [u8; GUNS]); GUNS * MAX_RATE as usize + 1],
}
impl Default for Salvo {
    fn default() -> Self {
        Self { n: 0, guns: [0; GUNS], best: [(0.0, [0; GUNS]); GUNS * MAX_RATE as usize + 1] }
    }
}
impl Salvo {
    /// Adds gun `w` with `rounds` free for it, at target number `tn`; `hit` as in `rate_value`.
    pub fn offer(&mut self, m: &Mech, w: usize, hit: f32, tn: i32, rounds: u16) {
        if self.n == GUNS {
            return;
        }
        let k = self.n;
        self.guns[k] = w;
        self.n += 1;
        let most = usize::from(useful_rate(m, w, tn, rounds));
        let heat = usize::from(m.weapons[w].wtype.spec().heat.max(1));
        for h in (heat..self.best.len()).rev() {
            for rate in 1..=most.min(h / heat) {
                let v = rate_value(m, hit, rate as u8);
                let rest = self.best[h - rate * heat];
                // The search's own worth of a round.
                if v >= 0.35 && rest.0 + v > self.best[h].0 {
                    self.best[h] = (rest.0 + v, rest.1);
                    self.best[h].1[k] = rate as u8;
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Heat worth trying under `cap`: 0 for a salvo without such guns.
    pub fn heats(&self, cap: i32) -> i32 {
        ((self.n * MAX_RATE as usize) as i32).min(cap)
    }

    pub fn value(&self, heat: i32) -> f32 {
        self.best[heat as usize].0
    }

    pub fn mask(&self, heat: i32) -> u32 {
        (0..self.n).filter(|&k| self.best[heat as usize].1[k] > 0).fold(0, |m, k| m | 1 << self.guns[k])
    }

    pub fn rates(&self, heat: i32) -> [u8; MAX_WEAPONS] {
        let mut out = [0; MAX_WEAPONS];
        for k in 0..self.n {
            out[self.guns[k]] = self.best[heat as usize].1[k];
        }
        out
    }

    /// Heat the chosen rates make.
    pub fn spent(&self, heat: i32) -> i32 {
        self.best[heat as usize].1.iter().map(|&r| i32::from(r)).sum()
    }
}

/// Heat left for weapon `w` beside the other weapons of `d` under the heat cap `cap`.
fn heat_room(board: &Board, m: &Mech, d: &WeaponDeclaration, w: usize, cap: i32) -> i32 {
    let wet = crate::sinks6::cooling_around(board, m);
    let fired = d.weapon_mask | d.secondary_weapon_mask;
    let others: i32 = (0..m.num_weapons as usize).filter(|&k| k != w && fired >> k & 1 == 1)
        .map(|k| i32::from(m.weapons[k].wtype.spec().heat) * i32::from(shots(m, k, d))).sum();
    crate::munition6::heat_cap(m, cap) + i32::from(m.base_cooling()) + i32::from(wet) - i32::from(m.heat) - i32::from(m.movement_heat)
        - 5 * i32::from(m.engine_hits) - if m.stealth_active { 10 } else { 0 } - i32::from(crate::stealth6::heat(m)) - i32::from(m.x6().bin_heat) - others
}

/// Names the rate of gun `w` at target number `tn` where `d` does not, within the `free` rounds of its load. An aimed gun fires one
/// round (Core p.70).
pub fn settle(board: &Board, m: &Mech, d: &mut WeaponDeclaration, w: usize, tn: i32, free: u16, cap: i32) {
    if !rotary(m, w) {
        return;
    }
    let bit = 1u32 << w;
    if d.single_mask & bit != 0 || d.x6().shots[w] == 0 && d.aim[w] != AIM_NONE {
        d.single_mask &= !bit;
        d.x6_mut().shots[w] = 1;
    }
    if d.x6().shots[w] == 0 {
        let hit = prob_2d6(tn) * f32::from(m.weapons[w].wtype.spec().damage);
        let most = heat_room(board, m, d, w, cap).clamp(1, i32::from(useful_rate(m, w, tn, free).max(1))) as u8;
        let value = |k: u8| rate_value(m, hit, k);
        d.x6_mut().shots[w] = (1..=most).max_by(|&a, &b| value(a).total_cmp(&value(b)).then(b.cmp(&a))).unwrap_or(1);
    }
    d.x6_mut().shots[w] = u16::from(d.x6().shots[w].min(MAX_RATE)).min(free).max(1) as u8;
}

/// Names the open rates of a planner's volley under its own heat cap; `fire6::settle` would take `HEAT_CAP`.
pub fn name_rates(board: &Board, mechs: &[Mech], d: &mut WeaponDeclaration, cap: i32) {
    let m = &mechs[d.attacker_idx];
    for w in 0..m.num_weapons as usize {
        if (d.weapon_mask | d.secondary_weapon_mask) >> w & 1 == 0 || d.x6().shots[w] != 0 || !rotary(m, w) {
            continue;
        }
        let (t, secondary) = fire6::aimed_at(mechs, d, w);
        let units = fire6::firing(mechs, d.attacker_idx, w, d.bin[w]);
        let tn = crate::combat::weapon_to_hit_full(board, &units, d.attacker_idx, t, w, d.posture(), secondary).map_or(12, |x| x.0);
        let free = burst_rounds(m, w, d.bin[w]);
        settle(board, m, d, w, tn, free, cap);
    }
}

/// Jammed guns that could be cleared.
pub fn jammed(m: &Mech) -> u32 {
    if m.x6_empty() {
        return 0;
    }
    (0..m.num_weapons as usize).filter(|&w| {
        let x = &m.weapons[w];
        m.mount(w).flags & (MOUNT_JAMMED | MOUNT_FEED_BROKEN) == MOUNT_JAMMED && !x.destroyed && m.internal[x.loc as usize] > 0
            && x.second_loc().is_none_or(|l| m.internal[l] > 0)
    }).fold(0, |a, w| a | 1 << w)
}

/// May the unit declare the unjam with this move? Standing still or Walking MP only (Core p.183); not without legs,
/// which leaves no movement selection (E5-R1).
pub fn may_unjam(m: &Mech, mv: &MoveCandidate) -> bool {
    matches!(mv.mode, MoveMode::Stationary | MoveMode::Walk) && mv.boost == 0 && jammed(m) != 0
        && m.alive && !m.shutdown && !m.pilot_unconscious && !m.all_legs_lost()
}

/// The declaration, made with the move and kept if the move is cut short.
pub fn declare_unjam(m: &mut Mech, mv: &MoveCandidate) {
    if mv.x6().unjam && may_unjam(m, mv) {
        m.x6_mut().unjam |= jammed(m);
    }
}

/// End of the Ranged Attack Phase: one roll at Gunnery +3 for each gun that was jammed when the unjam was declared
/// (Core p.183; E5-R3).
pub fn resolve_unjam(m: &mut Mech, rng: &mut Rng) {
    if m.x6().unjam == 0 {
        return;
    }
    // Core pp.104, 117: no action without a conscious MechWarrior or with the power off.
    if m.alive && !m.pilot_unconscious && !m.shutdown {
        for w in 0..m.num_weapons as usize {
            if m.x6().unjam & jammed(m) & 1 << w != 0 && i32::from(rng.roll_2d6()) >= i32::from(m.gunnery) + 3 {
                m.x6_mut().mounts[w].flags &= !MOUNT_JAMMED;
            }
        }
    }
    m.x6_mut().unjam = 0;
}

/// The unjam goes with every move that allows it (`enumerate_moves` calls this), since it costs nothing once the move is
/// chosen: the unit "can otherwise act as normal" (Core p.183). What it is worth
/// against a move that does not allow it is `unjam_value`.
pub fn plan_unjam(m: &Mech, moves: &mut [MoveCandidate]) {
    if jammed(m) != 0 {
        for mv in moves {
            let clears = may_unjam(m, mv);
            mv.x6_mut().unjam = clears;
        }
    }
}

/// Chance to clear each gun that still has rounds times two turns of its full burst at target number 7, in points of damage.
pub fn unjam_value(m: &Mech, mv: &MoveCandidate) -> f32 {
    if !mv.x6().unjam {
        return 0.0;
    }
    let guns = jammed(m);
    let burst: f32 = (0..m.num_weapons as usize).filter(|&w| guns >> w & 1 == 1 && m.ammo_for(m.weapons[w].wtype) > 0)
        .map(|w| expected_cluster_hits(MAX_RATE, 0) * f32::from(m.weapons[w].wtype.spec().damage)).sum();
    2.0 * prob_2d6(7) * clear_chance(m) * burst
}
