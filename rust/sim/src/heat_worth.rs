//! What heat from outside does to a target (Core pp.102-106, 189), in points of damage: the value of a hit with a plasma
//! weapon or flamer beside its damage.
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

/// On: under Core a flamer always does damage and heat (p. 183). `BOT_FLAMER_HEAT=0` gives the choice of fire of 0.1.4.
fn value_flamers() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("BOT_FLAMER_HEAT").as_deref() != Ok("0"))
}

/// Whether the fire planners value a weapon's outside heat.
pub(crate) fn values_heat(w: WeaponType) -> bool {
    w.rolls_heat() || value_flamers() && w.spec().is_flamer
}

/// A flamer hit that strikes partial cover puts no heat on the Mek (Core pp.66, 183).
pub(crate) fn flamer_cover(w: WeaponType, partial_cover: bool) -> bool {
    partial_cover && value_flamers() && w.spec().is_flamer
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
        let left = t.total_armor() + t.total_internal();
        Target { unit: t, own, cooling, fire, guns, whole: WHOLE * left as f32 }
    }

    /// What it costs the target to end the turn at `heat`.
    fn cost(&self, heat: i32) -> f32 {
        let next = crate::mek_group_d::carried(self.unit, heat);
        let step = |at: &[i32]| at.iter().filter(|&&x| next >= x).count() as f32;
        // Next turn it walks, and fires what it can sink beside the heat that is left.
        let over = (next + 1 + self.guns - self.cooling - FREE).clamp(0, self.guns);
        let silent = if self.guns > 0 { over as f32 / self.guns as f32 } else { 0.0 };
        let mut out = self.fire * ((1.0 - silent) * PER_MODIFIER * step(&[8, 13, 17, 24]) + silent + PER_MP * step(&[5, 10, 15, 20, 25]));
        if !self.unit.shutdown {
            out += crate::mek_c::shutdown_risk(self.unit, heat) * SHUTDOWN * self.whole;
        }
        if self.unit.has_live_ammo() {
            out += explosion_for(self.unit, heat) * self.whole;
        }
        out
    }
}

/// Chance that a unit that ends the Heat Phase at `heat` shuts down (Core p.104).
pub fn shutdown_chance(heat: i32) -> f32 {
    match heat { 30.. => 1.0, 26.. => fails(10), 22.. => fails(8), 18.. => fails(6), 14.. => fails(4), _ => 0.0 }
}

/// Chance that ammunition of a unit that ends the Heat Phase at `heat` explodes, if it has any that can (Core p.107).
pub fn ammo_risk(m: &Mech, heat: i32) -> f32 {
    let bonus = m.tech_bonus() + u8::from(m.x6().laser_sinks());
    if bonus == 0 && m.weather.extreme == 0 { return explosion_chance(heat); }
    crate::combat::ammo_tn(heat.clamp(0,i16::MAX.into()) as i16)
        .map_or(0.0, |tn| fails(i32::from(m.weather.avoid(tn)) - i32::from(bonus)))
}


pub fn explosion_chance(heat: i32) -> f32 {
    match heat { 28.. => fails(8), 23.. => fails(6), 19.. => fails(4), _ => 0.0 }
}

/// Core pp.104, 107, 236. Only a functioning technical officer modifies
/// the roll, and an extreme temperature (p.120). A mandatory shutdown at heat 30 still has no roll.
pub fn shutdown_for(m:&Mech, heat:i32)->f32 {
    if m.tech_bonus()==0 && m.weather.extreme==0 || heat>=30 {return shutdown_chance(heat);}
    crate::combat::shutdown_tn(heat.max(0) as i16).map_or(0.0, |tn| fails(i32::from(m.weather.avoid(tn))-i32::from(m.tech_bonus())))
}

pub fn explosion_for(m:&Mech, heat:i32)->f32 {
    ammo_risk(m,heat)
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
        let after = crate::mek_group_d::carried(self.unit.unit, h);
        let step = |at: &[i32]| at.iter().filter(|&&x| after >= x).count() as f32;
        let next = crate::direct::heat_next() * next * (1.0 - PER_MODIFIER * step(&[8, 13, 17, 24])).max(0.0);
        let down = crate::mek_c::shutdown_risk(self.unit.unit, h);
        -(1.0 - down) * next + fire * PER_MP * step(&[5, 10, 15, 20, 25]) + down * SHUTDOWN * self.unit.whole + explosion_for(self.unit.unit, h) * self.blast
    }

    /// `cost` with the unit's own guns: next turn it fires what it can sink beside the heat that is left.
    pub fn after(&self, heat: i32) -> f32 {
        let t = &self.unit;
        let over = (heat.max(0) + 1 + t.guns - t.cooling - FREE).clamp(0, t.guns);
        let silent = if t.guns > 0 { over as f32 / t.guns as f32 } else { 0.0 };
        self.cost(heat, t.fire * (1.0 - silent), t.fire)
    }
}

const MOST: usize = crate::fire_smoke::OUTSIDE_CAP as usize;

/// The heat of several shots at one target. Outside heat ends at 15 a turn (Core p.103), so each further hit is worth less.
#[derive(Clone)]
pub struct Heats<'a> {
    board: &'a Board,
    unit: &'a Mech,
    /// Only once a weapon that adds heat to the estimate asks.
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
        // Even a planner without HEAT_SUM must reserve the fire underfoot.
        let (outside, magma) = if (t.moved_this_turn || t.movement_heat == 0) && board.in_bounds(t.pos) {
            let (capped, magma, _) = crate::fire_smoke::outside_parts(board, t);
            (capped, magma)
        } else { (t.outside_heat, 0) };
        chance[usize::from(outside).min(MOST)] = 1.0;
        // Heat-dissipating armour keeps all of it out (Core p.202).
        let room = if crate::armour6::fireproof(t) { 0 } else { usize::from(crate::fire_smoke::outside_room(t)) };
        let felt = |h: usize| h.min(room) as i32;
        State { cost: std::array::from_fn(|h| target.cost((target.own + i32::from(magma) + felt(h)).max(0))), chance }
    }

    fn after(&self, w: WeaponType, hit: f32) -> State {
        let mut next = *self;
        let spec = w.spec();
        let fixed = [(spec.target_heat, 36)];
        let heat = if spec.is_flamer { &fixed[..] } else { w.heat_dealt() };
        for (h, &p) in self.chance.iter().enumerate().filter(|x| *x.1 > 0.0) {
            next.chance[h] -= p * hit;
            for &(more, n) in heat {
                next.chance[(h + usize::from(more)).min(MOST)] += p * hit * f32::from(n) / 36.0;
            }
        }
        next
    }

    fn worth(&self) -> f32 {
        self.cost.iter().zip(&self.chance).map(|(c, p)| c * p).sum()
    }
}

/// A fixed outside heat packet, using the same cap, armour and target forecast as flamers.
pub(crate) fn fixed(board: &Board, t: &Mech, heat: usize) -> f32 {
    let now = State::new(board, t);
    now.chance.iter().enumerate().map(|(h, p)| p * (now.cost[(h + heat).min(MOST)] - now.cost[h])).sum()
}

impl<'a> Heats<'a> {
    pub fn on(board: &'a Board, unit: &'a Mech) -> Heats<'a> {
        Heats { board, unit, now: None }
    }

    /// The same, worked out already, to be copied for many volleys.
    pub fn ready(board: &'a Board, unit: &'a Mech) -> Heats<'a> {
        Heats { board, unit, now: Some(State::new(board, unit)) }
    }

    /// What one more shot with `w` adds in points of damage. `hit` is the chance it puts heat on the target.
    pub fn next(&mut self, w: WeaponType, hit: f32) -> f32 {
        if !values_heat(w) {
            return 0.0;
        }
        let now = self.now.get_or_insert_with(|| State::new(self.board, self.unit));
        now.after(w, hit).worth() - now.worth()
    }

    /// The same, and the shot is fired.
    pub fn add(&mut self, w: WeaponType, hit: f32) -> f32 {
        let more = self.next(w, hit);
        if let Some(now) = self.now.as_mut().filter(|_| values_heat(w)) {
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
/// heat total. The fire search uses it when valuing an outside heat weapon (pp.183–184, 189, 192).
#[inline]
pub fn uses_target_heat(shooter: &Mech) -> bool {
    shooter.weapons[..shooter.num_weapons as usize].iter().any(|w| values_heat(w.wtype))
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

#[cfg(test)]
mod flamer_checks {
    use super::*;

    #[test]
    fn flamer_heat_changes_the_low_budget_salvo_only_when_enabled() {
        use crate::hex::Coord;
        use crate::mech::{EngineType, LOC_LA, LOC_RA};

        let make = |team, y| {
            let mut unit = Mech::new_empty(team, team, 0, "Test", 100, 2000, false, EngineType::Standard,
                false, 4, 0, 10, [25; 11], [true; 2], [true; 2]);
            unit.pos = Coord::new(3, y);
            unit.facing = 3 * team;
            unit.gunnery = 4;
            unit
        };
        let mut shooter = make(0, 4);
        shooter.heat = i16::from(shooter.base_cooling());
        shooter.add_weapon(WeaponType::MediumLaser, LOC_RA, false).unwrap();
        shooter.add_weapon(WeaponType::Flamer, LOC_LA, false).unwrap();
        let mut target = make(1, 3);
        target.heat = 27;
        let board = Board::new_flat(8, 8);
        let enabled = std::env::var("BOT_FLAMER_HEAT").as_deref() != Ok("0");
        let scored = Heats::on(&board, &target).next(WeaponType::Flamer, 1.0);
        assert_eq!(scored > 3.0, enabled, "outside heat value at the 18-point shutdown threshold");
        let mask = crate::bot::best_salvo_vs_target_full(&board, &[shooter, target], 0, None, 1, None, 3, None).1;
        assert_eq!(mask, if enabled { 2 } else { 1 });
    }

    #[test]
    fn fixed_flamer_heat_uses_hit_chance_and_the_outside_cap() {
        let mut empty = State { cost: std::array::from_fn(|h| h as f32), chance: [0.0; MOST + 1] };
        empty.chance[0] = 1.0;
        for w in [WeaponType::Flamer, WeaponType::ClanFlamer, WeaponType::ERFlamer, WeaponType::HeavyFlamer] {
            let warmed = empty.after(w, 0.5);
            assert_eq!(warmed.chance[0], 0.5);
            assert_eq!(warmed.chance[usize::from(w.spec().target_heat)], 0.5);
        }

        let mut almost_full = empty;
        almost_full.chance[0] = 0.0;
        almost_full.chance[MOST - 1] = 1.0;
        let warmed = almost_full.after(WeaponType::HeavyFlamer, 0.5);
        assert_eq!(warmed.worth(), MOST as f32 - 0.5);
        let capped = warmed.after(WeaponType::Flamer, 1.0);
        assert_eq!(capped.chance[MOST], 1.0);
        assert_eq!(capped.after(WeaponType::Flamer, 1.0).worth(), capped.worth());
    }
}
