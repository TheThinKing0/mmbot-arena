//! Fire in structures (Core pp.102, 123-124, 131, 135-136, 189, 192) and quads on them (p.239).
use crate::bld6::{self, BRIDGE, CIVILIAN, ROOF};
use crate::bldfire6::{attack_in, full_damage, shot_row, Ledger};
use crate::combat::prob_2d6;
use crate::fire6;
use crate::fire_smoke::{HexAttack, BURN_HEAT};
use crate::hex::{Board, Coord, FIRE_NEW};
use crate::mech::*;
use crate::rng::Rng;
use crate::x6::{HexAttackX6, Site};
use std::cell::RefCell;

// Reading F-R2: heat that strikes the cover of a unit is not dealt to the building (p.123: a hex must be attacked directly).
// `Ledger::strike` books damage alone.

/// p.136: the heat that sets the structure of the hex on fire within one phase, the class value for each level; `None` if it
/// cannot burn. Owner, 22 Dec: a bridge burns as any building (p.53). Its levels are those above the ground under it; over water above
/// the surface, which is the level of the hex (p.47; p.136 "not including underlying levels"), and at least one.
pub fn heat_needed(h: Site) -> Option<u32> {
    let levels = match (h.bld.class, h.bld.kind) {
        (0 | CIVILIAN, _) => return None,
        (_, BRIDGE) => u32::from(h.bld.deck.max(1)),
        _ => u32::from(h.bld.levels),
    };
    Some(bld6::row(h.bld.class).fire_heat * levels)
}

/// The fire of a structure heats the units in the hex in the turn it starts: inside, on the roof, on a deck and under it (p.136;
/// ruling Q4).
#[inline]
pub fn burns_at_once(board: &Board, hex: Coord) -> bool {
    board.has_bld() && board.bld(hex).class != 0
}

/// p.136: where a structure stands, an attack on the hex is an attack on the structure, and what else grows there burns only with
/// it (Mixed Hexes). A bridge too: it follows the rules of buildings (p.53).
#[inline]
pub fn owns_hex(board: &Board, hex: Coord) -> bool {
    board.has_bld() && board.in_bounds(hex) && board.bld(hex).class != 0
}

// ---- the heat of a weapon ----

/// Heat of one attack that hits a structure: points and dice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heat {
    pub points: u32,
    pub dice: HeatDice,
}

impl Heat {
    pub const fn any(self) -> bool {
        self.points > 0 || !matches!(self.dice, HeatDice::None)
    }

    pub fn roll(self, rng: &mut Rng) -> u32 {
        self.points + match self.dice {
            HeatDice::None => 0,
            HeatDice::D3 => u32::from(rng.d6().div_ceil(2)),
            HeatDice::D6 => u32::from(rng.d6()),
            HeatDice::TwoD6 => u32::from(rng.roll_2d6()),
        }
    }

    pub fn mean(self) -> f32 {
        self.odds().iter().map(|(h, p)| *h as f32 * p).sum()
    }

    /// (heat, chance).
    fn odds(self) -> Vec<(u32, f32)> {
        let faces = |n: u32| (1..=n).map(|k| (self.points + k, 1.0 / n as f32)).collect();
        match self.dice {
            HeatDice::None => vec![(self.points, 1.0)],
            HeatDice::D3 => faces(3),
            HeatDice::D6 => faces(6),
            HeatDice::TwoD6 => (2..=12u32).map(|k| (self.points + k, (6 - k.abs_diff(7)) as f32 / 36.0)).collect(),
        }
    }
}

/// What the shot `x` does to a structure if it hits: damage, with every missile and shot (p.135), and heat, the value
/// against 'Mechs (p.123). `m`: the unit before it fires; `fired`: the shots of a rapid-fire weapon.
pub fn effect(m: &Mech, w: usize, x: &HexAttackX6, dist: i32, fired: u8) -> (u32, Heat) {
    let Some(s) = shot_row(m, w, x) else { return (0, Heat { points: 0, dice: HeatDice::None }) };
    // An inferno missile has no Damage Value and 2 points of heat (p.192).
    let points = u32::from(s.target_heat) * u32::from(s.cluster_rack.max(1));
    (full_damage(&s, m.weapons[w].wtype, dist, fired), Heat { points, dice: s.heat_dice })
}

/// `a` with each munition that its weapon can choose (pp.61, 72), by its bin; `a` itself where there is no choice.
pub fn by_munition(m: &Mech, a: HexAttack) -> Vec<HexAttack> {
    let kinds = if fire6::special(m) { fire6::munitions(m, a.w_idx) } else { vec![] };
    if kinds.len() < 2 {
        return vec![a];
    }
    kinds.into_iter().filter_map(|k| fire6::bin_of(m, a.w_idx, k)).map(|b| HexAttack { x6: HexAttackX6 { bin: b + 1, ..*a.x6() }, ..a }).collect()
}

// ---- the heat of a phase ----

thread_local! {
    /// `Ledger::heated` of the last Ranged Attack Phase, until it ends.
    static DEALT: RefCell<Vec<(Coord, u32)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn swap(rows: Vec<(Coord, u32)>) -> Vec<(Coord, u32)> {
    DEALT.with(|d| d.replace(rows))
}

/// Every attack of the phase is resolved: keeps the heat until `light`.
pub fn note(ledger: &Ledger) {
    swap(ledger.heated().to_vec());
}

/// End of the Ranged Attack Phase, after its collapses: the structures that enough heat struck burn (p.136). A hex whose
/// structure fell in the phase does not. No terrain modification keeps one from burning, Rain does.
pub fn light(board: &mut Board) -> Vec<Coord> {
    if !board.has_bld() {
        return vec![];
    }
    let mut lit = vec![];
    for (c, heat) in swap(vec![]) {
        let site = board.site(c);
        if site.fire == 0 && !site.rain && !crate::game_rules::options().rain && heat_needed(site).is_some_and(|n| heat >= n) {
            let h = board.get_mut(c);
            h.fire = FIRE_NEW;
            crate::fire_smoke::set_haze(h);
            crate::game_rules::count(crate::game_rules::C_HEX_IGNITED);
            lit.push(c);
        }
    }
    lit
}

// ---- quads (p.239) ----

/// The weight class that a roof or deck has to carry: a quad counts as one class lighter.
pub fn carried_class(m: &Mech) -> u8 {
    bld6::weight_class(m.tonnage) - u8::from(m.is_quad())
}

// ---- calculator: no dice, no change of state ----

/// Untuned: chance that a friend who could add heat to the same building does.
const HELP: f32 = 0.6;
/// Untuned: worth of one point of to-hit modifier that the smoke gives a unit that is not inside.
const SMOKE: f32 = 1.0;

/// Chance of each heat total from 0, the last place holding `needed` and more.
type Totals = Vec<f32>;

fn add(totals: &Totals, p: f32, heat: Heat) -> Totals {
    let last = totals.len() - 1;
    let mut out: Totals = totals.iter().map(|c| c * (1.0 - p)).collect();
    for (points, q) in heat.odds() {
        for (d, c) in totals.iter().enumerate() {
            out[(d + points as usize).min(last)] += c * p * q;
        }
    }
    out
}

/// What it means for a side to set the building in one hex on fire in this phase.
pub struct Blaze {
    /// Heat that others are expected to deal; empty if the hex cannot be lit.
    others: Totals,
    /// Points for the side if it burns.
    pub worth: f32,
}

impl Blaze {
    pub fn new(board: &Board, mechs: &[Mech], i: usize, hex: Coord) -> Self {
        let none = Self { others: vec![], worth: 0.0 };
        let h = board.site(hex);
        let team = mechs[i].team;
        let Some(needed) = heat_needed(h).filter(|_| h.fire == 0) else { return none };
        if !crate::game_rules::on(crate::game_rules::FIRE_AND_SMOKE) || h.rain || crate::game_rules::options().rain {
            return none;
        }
        let worth = mechs.iter().filter(|m| m.alive && m.pos == hex).map(|m| {
            // The heat of this turn, and of the turns it is expected to stay; none for heat-dissipating armour (p.202).
            let heat = if crate::armour6::fireproof(m) { 0.0 } else { f32::from(BURN_HEAT) * (1.0 + crate::fire_smoke::stay_turns(m)) };
            let v = heat - if matches!(m.x6().stand, ROOF | bld6::DECK | bld6::UNDER) { SMOKE } else { 0.0 };
            if m.team == team { -v } else { v }
        }).sum();
        let mut others = vec![0.0; needed as usize + 1];
        others[0] = 1.0;
        let declared = crate::alternating_turns::declared();
        for a in crate::alternating_turns::hex_attacks().iter().filter(|a| a.hex == hex && a.attacker != i) {
            let m = &mechs[a.attacker];
            let heat = effect(m, a.w_idx, a.x6(), m.pos.distance(hex), 1).1;
            if let Some(tn) = attack_in(mechs, board, m, a).filter(|_| heat.any()) {
                others = add(&others, prob_2d6(tn), heat);
            }
        }
        let open = |k: usize, m: &Mech| k != i && m.team == team && m.alive && !m.shutdown && !m.pilot_unconscious && m.charge.is_none()
            && !m.sensors_blind() && !declared.iter().any(|d| d.attacker_idx == k);
        for (k, m) in mechs.iter().enumerate().filter(|&(k, m)| open(k, m)) {
            for (tn, heat) in burners(board, mechs, m, k, hex) {
                others = add(&others, HELP * prob_2d6(tn), heat);
            }
        }
        Self { others, worth }
    }

    pub fn can_start(&self) -> bool {
        !self.others.is_empty()
    }

    /// What the unit's own shots, each (chance to hit, heat), add to the chance of a fire.
    pub fn p_lit(&self, shots: &[(f32, Heat)]) -> f32 {
        let Some(&before) = self.others.last() else { return 0.0 };
        let after = shots.iter().filter(|s| s.1.any()).fold(self.others.clone(), |t, s| add(&t, s.0, s.1));
        after[after.len() - 1] - before
    }
}

/// The unit's weapons that can heat the building in `hex`, each at its best posture and munition: (target number, heat).
fn burners(board: &Board, mechs: &[Mech], m: &Mech, i: usize, hex: Coord) -> Vec<(i32, Heat)> {
    let Some(kind) = crate::bldfire6::target_kind(board, hex).filter(|_| hex != m.pos) else { return vec![] };
    let expected = |s: &(i32, Heat)| prob_2d6(s.0) * s.1.mean();
    (0..m.num_weapons as usize).filter(|&w| m.weapon_ready(w)).filter_map(|w| {
        let plain = HexAttack { attacker: i, w_idx: w, hex, secondary: false, twist: 0, x6: HexAttackX6 { kind, ..Default::default() } };
        by_munition(m, plain).into_iter().filter_map(|a| {
            let heat = effect(m, w, a.x6(), m.pos.distance(hex), 1).1;
            if !heat.any() {
                return None;
            }
            let tn = crate::quad6::twists(m).iter().filter_map(|&twist| attack_in(mechs, board, m, &HexAttack { twist, ..a })).min()?;
            Some((tn, heat))
        }).max_by(|x, y| expected(x).total_cmp(&expected(y)))
    }).collect()
}
