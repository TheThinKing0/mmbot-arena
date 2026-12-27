//! What heat from outside does to a target (Core pp.102-106, 189), in points of damage: the value of a hit with a plasma
//! weapon beside its damage.
//!
//! The heat counts from where the target will end the turn by itself. A Mek with heat sinks to spare takes some of it for
//! nothing. The rest costs fire in the next turn, modifiers to hit, MP, and at worst a shutdown or an explosion.

use crate::hex::Board;
use crate::mech::{Mech, WeaponType};

/// Share of a target that is lost with a turn of shutdown, and what a whole target is worth against its armour and
/// structure left: the scale of `load_worth`.
const SHUTDOWN: f32 = 0.35;
const WHOLE: f32 = 0.2;
/// Share of its shots that hit, of its damage lost per +1 to hit, and lost per MP.
const HITS: f32 = 0.5;
const PER_MODIFIER: f32 = 0.15;
const PER_MP: f32 = 0.06;
/// Heat at which a turn ends without an effect (Core p.104).
const FREE: i32 = 4;

impl WeaponType {
    /// Heat that a hit inflicts, with its chances in 36ths: 1D6 of a plasma rifle (1D3 light, 2D6 heavy), 2D6 of a
    /// plasma cannon.
    fn heat_dealt(self) -> &'static [(u8, u8)] {
        match self {
            WeaponType::PlasmaRifle => &[(1, 6), (2, 6), (3, 6), (4, 6), (5, 6), (6, 6)],
            WeaponType::LightPlasmaRifle => &[(1, 12), (2, 12), (3, 12)],
            WeaponType::ClanPlasmaCannon | WeaponType::HeavyPlasmaRifle => &[(2, 1), (3, 2), (4, 3), (5, 4), (6, 5), (7, 6), (8, 5), (9, 4), (10, 3), (11, 2), (12, 1)],
            _ => &[],
        }
    }

    /// Its hits roll dice for heat (Core p.189).
    #[inline]
    pub fn rolls_heat(self) -> bool {
        self.is_plasma() || matches!(self, WeaponType::LightPlasmaRifle | WeaponType::HeavyPlasmaRifle)
    }

    /// The mean heat of a hit, flamers included.
    pub fn mean_heat(self) -> f32 {
        match self {
            WeaponType::PlasmaRifle => 3.5,
            WeaponType::ClanPlasmaCannon | WeaponType::HeavyPlasmaRifle => 7.0,
            WeaponType::LightPlasmaRifle => 2.0,
            _ if self.spec().is_flamer => f32::from(self.spec().target_heat),
            _ => 0.0,
        }
    }
}

/// One target before any more heat.
struct Target<'a> {
    unit: &'a Mech,
    /// Heat at the end of the turn without outside heat; below 0 with heat sinks to spare.
    own: i32,
    cooling: i32,
    /// Damage and heat of all its weapons in a turn.
    fire: f32,
    guns: i32,
    whole: f32,
}

/// Chance of less than `tn` on 2D6.
fn fails(tn: i32) -> f32 {
    1.0 - crate::combat::prob_2d6(tn)
}

impl Target<'_> {
    fn new<'a>(board: &Board, t: &'a Mech) -> Target<'a> {
        let (base, cooling) = crate::queen_planner::heat_base_and_cooling(board, t);
        let (mut fire, mut guns) = (0.0, 0);
        for w in (0..t.num_weapons as usize).filter(|&w| t.weapon_ready(w)) {
            let kind = t.weapons[w].wtype;
            fire += HITS * kind.expected_damage_on_hit();
            guns += i32::from(kind.spec().heat) * i32::from(kind.spec().max_shots.max(1));
        }
        // State tracks capped outside heat separately, including any shots already taken.
        let idle = base - crate::direct::outside_heat(board, t) - cooling;
        // It fires all it can without ending above 4.
        let own = if t.shutdown || t.pilot_unconscious { idle } else { (idle + guns).min(FREE).max(idle) };
        let left = t.total_armor() + t.internal.iter().map(|&x| u32::from(x)).sum::<u32>();
        Target { unit: t, own, cooling, fire, guns, whole: WHOLE * left as f32 }
    }

    /// What it costs the target to end the turn at `heat`.
    fn cost(&self, heat: i32) -> f32 {
        let step = |at: &[i32]| at.iter().filter(|&&x| heat >= x).count() as f32;
        // Next turn it walks, and fires what it can sink beside the heat that is left.
        let over = (heat + 1 + self.guns - self.cooling - FREE).clamp(0, self.guns);
        let silent = if self.guns > 0 { over as f32 / self.guns as f32 } else { 0.0 };
        let mut out = self.fire * ((1.0 - silent) * PER_MODIFIER * step(&[8, 13, 17, 24]) + silent + PER_MP * step(&[5, 10, 15, 20, 25]));
        if !self.unit.shutdown {
            out += shutdown_chance(heat) * SHUTDOWN * self.whole;
        }
        if self.unit.has_live_ammo() {
            out += explosion_chance(heat) * self.whole;
        }
        out
    }
}

/// Chance that a unit that ends the Heat Phase at `heat` shuts down (Core p.104).
pub fn shutdown_chance(heat: i32) -> f32 {
    match heat { 30.. => 1.0, 26.. => fails(10), 22.. => fails(8), 18.. => fails(6), 14.. => fails(4), _ => 0.0 }
}

/// Chance that ammunition of a unit that ends the Heat Phase at `heat` explodes, if it has any that can (Core p.107).
pub fn explosion_chance(heat: i32) -> f32 {
    match heat { 28.. => fails(8), 23.. => fails(6), 19.. => fails(4), _ => 0.0 }
}

/// What the heat that it ends the turn with costs the unit that made it, one turn ahead (`direct::HEAT_SCALE`). Not the price
/// of heat put on an enemy: that one takes the enemy to cool down at once. Here the heat carried is next turn's budget.
pub struct Own<'a> {
    unit: Target<'a>,
    /// What an ammunition explosion from heat would cost: the points of the bin that explodes as they reach the structure, or all
    /// the unit has left if that destroys it.
    blast: f32,
}

impl<'a> Own<'a> {
    pub fn of(board: &Board, m: &'a Mech) -> Own<'a> {
        let left = crate::displace::remaining_points(m);
        let blast = crate::combat::heat_explosion_bin(m).map_or(0.0, |b| {
            let bin = m.ammo[b];
            let (loc, points) = (bin.loc as usize, crate::fire6::explosion_per_shot(&bin) * u32::from(bin.shots));
            if crate::struct6::counts_pips(m) { return crate::struct6::blast_cost(m, loc, points); }
            if crate::aim_plan::blast_kills(m, loc, points) { left } else { (crate::aim_plan::blast(m, loc, points) as f32).min(left) }
        });
        Own { unit: Target::new(board, m), blast }
    }

    /// The cost of ending the turn at `heat`, in the caller's points. `next`: what the unit can fire in the next turn with that
    /// heat carried; `fire`: what all its weapons are worth in a turn. From the chances of the heat scale:
    /// - the fire of the next turn, less 0.15 of it for each +1 to hit, and none of it if the unit shuts down; times
    ///   `direct::heat_next`, what a shot that may not be there next turn counts for beside one that is there now;
    /// - 0.06 of its fire for each MP lost;
    /// - a turn shut down, immobile as a target: the share of the unit that the enemy's price of a shutdown uses;
    /// - the ammunition explosion.
    /// Only the difference between two heats means anything.
    pub fn cost(&self, heat: i32, next: f32, fire: f32) -> f32 {
        let h = heat.max(0);
        let step = |at: &[i32]| at.iter().filter(|&&x| h >= x).count() as f32;
        let next = crate::direct::heat_next() * next * (1.0 - PER_MODIFIER * step(&[8, 13, 17, 24])).max(0.0);
        let down = shutdown_chance(h);
        -(1.0 - down) * next + fire * PER_MP * step(&[5, 10, 15, 20, 25]) + down * SHUTDOWN * self.unit.whole + explosion_chance(h) * self.blast
    }
}

const MOST: usize = crate::fire_smoke::OUTSIDE_CAP as usize;

/// The heat of several shots at one target. Outside heat ends at 15 a turn (Core p.103), so each further hit is worth less.
#[derive(Clone)]
pub struct Heats<'a> {
    board: &'a Board,
    unit: &'a Mech,
    /// Only once a plasma weapon asks.
    now: Option<State>,
}

#[derive(Clone, Copy)]
struct State {
    /// What each amount of outside heat costs the target, and its chance after the shots so far.
    cost: [f32; MOST + 1],
    chance: [f32; MOST + 1],
}

impl State {
    fn new(board: &Board, t: &Mech) -> State {
        let target = Target::new(board, t);
        let mut chance = [0.0; MOST + 1];
        let (outside, magma) = if crate::direct::outside_heat(board, t) != 0 {
            let (capped, magma, _) = crate::fire_smoke::outside_parts(board, t);
            (capped, magma)
        } else { (t.outside_heat, 0) };
        chance[usize::from(outside).min(MOST)] = 1.0;
        // Heat-dissipating armour keeps all of it out (Core p.202).
        let felt = |h: usize| if crate::armour6::fireproof(t) { 0 } else { h as i32 };
        State { cost: std::array::from_fn(|h| target.cost((target.own + i32::from(magma) + felt(h)).max(0))), chance }
    }

    fn after(&self, w: WeaponType, hit: f32) -> State {
        let mut next = *self;
        for (h, &p) in self.chance.iter().enumerate().filter(|x| *x.1 > 0.0) {
            next.chance[h] -= p * hit;
            for &(more, n) in w.heat_dealt() {
                next.chance[(h + usize::from(more)).min(MOST)] += p * hit * f32::from(n) / 36.0;
            }
        }
        next
    }

    fn worth(&self) -> f32 {
        self.cost.iter().zip(&self.chance).map(|(c, p)| c * p).sum()
    }
}

impl<'a> Heats<'a> {
    pub fn on(board: &'a Board, unit: &'a Mech) -> Heats<'a> {
        Heats { board, unit, now: None }
    }

    /// The same, worked out already, to be copied for many volleys.
    pub fn ready(board: &'a Board, unit: &'a Mech) -> Heats<'a> {
        Heats { board, unit, now: Some(State::new(board, unit)) }
    }

    /// What one more shot with `w` adds in points of damage, `hit` being its chance to hit; 0 for a weapon without plasma.
    pub fn next(&mut self, w: WeaponType, hit: f32) -> f32 {
        if !w.rolls_heat() {
            return 0.0;
        }
        let now = self.now.get_or_insert_with(|| State::new(self.board, self.unit));
        now.after(w, hit).worth() - now.worth()
    }

    /// The same, and the shot is fired.
    pub fn add(&mut self, w: WeaponType, hit: f32) -> f32 {
        let more = self.next(w, hit);
        if let Some(now) = self.now.as_mut().filter(|_| w.rolls_heat()) {
            *now = now.after(w, hit);
        }
        more
    }
}

/// Worth of the heat of one hit with `w` on `t`, in points of damage; 0 for a weapon that inflicts none.
pub fn of(board: &Board, w: WeaponType, t: &Mech) -> f32 {
    Heats::on(board, t).next(w, 1.0)
}

/// The same target at the same TMM can have a different movement or outside
/// heat total. Both plasma and Inferno use it when valuing a hit (pp.189, 192).
#[inline]
pub fn uses_target_heat(shooter: &Mech) -> bool {
    shooter.weapons[..shooter.num_weapons as usize].iter().any(|w| w.wtype.rolls_heat())
        || crate::munition6::has_inferno_shot(shooter)
}

/// Tells apart targets on which heat has another worth, for the caches of the planners.
pub fn key(board: &Board, t: &Mech) -> u64 {
    // Every field is named: a new one does not compile until it is part of the key.
    let State { cost, chance } = State::new(board, t);
    cost.iter().chain(&chance).fold(0xcbf2_9ce4_8422_2325, |h, x| (h ^ u64::from(x.to_bits())).wrapping_mul(0x0100_0000_01b3))
}

/// An item of the salvo searches: weapon, points, heat, points per heat.
pub(crate) type Item = (usize, f32, u8, f32);

/// Prices item `i` after the shots already chosen, and moves it back while a later one is worth more for its heat. `plasma`
/// holds the chance to hit and the points of the plasma shots.
pub(crate) fn reprice(items: &mut [Item], i: usize, plasma: &[Option<(f32, f32)>], heats: &mut Heats, kind: impl Fn(usize) -> WeaponType) {
    while let Some((hit, points)) = plasma.get(items[i].0).copied().flatten() {
        let (w, _, heat, _) = items[i];
        let now = points + heats.next(kind(w), hit);
        items[i] = (w, now, heat, now / (f32::from(heat) + 0.25));
        let to = i + items[i + 1..].iter().take_while(|x| x.3 > items[i].3).count();
        if to == i {
            break;
        }
        items[i..=to].rotate_left(1);
    }
}

/// Rolls the heat of a hit.
pub(crate) fn roll(w: WeaponType, rng: &mut crate::rng::Rng) -> u8 {
    match w {
        WeaponType::PlasmaRifle => rng.d6(),
        WeaponType::LightPlasmaRifle => rng.d6().div_ceil(2),
        WeaponType::ClanPlasmaCannon | WeaponType::HeavyPlasmaRifle => rng.roll_2d6(),
        _ => 0,
    }
}
