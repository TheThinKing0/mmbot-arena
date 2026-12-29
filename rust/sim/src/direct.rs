//! Figures that the rules give, in the planners in place of a stand-in (docs/ideas/DIRECT_CALCULATIONS.md). Each has a key of its
//! own: a part `name=1` of a search plan, or a name in BOT_DIRECT (names separated by commas). All are off by default, and then
//! every answer is as it was.
use crate::combat::{prob_2d6, weapon_to_hit_full, weapon_to_hit_precomputed, WeaponDeclaration};
use crate::hex::{Board, Coord};
use crate::ecm6::EcmFlags;
use crate::los::LosResult;
use crate::mech::{cluster_hits, Mech, WeaponClass, WeaponSpec};

/// `heatsum`: the planners' forecast of the Heat Phase counts double heat sinks under water and the heat of fire, magma and enemy
/// plasma as the phase does.
pub const HEAT_SUM: u8 = 1;
/// `ams`: the expected damage of a missile volley allows for the target's anti-missile systems.
pub const AMS: u8 = 2;
/// `heatscale`: a volley's own heat is charged by the heat scale, with the table that prices heat put on an enemy.
pub const HEAT_SCALE: u8 = 4;
/// `twenty`: the fall from 20 points of damage in a phase by its chance, taken and dealt.
pub const TWENTY: u8 = 8;
/// `kill24`: the ranking's best 24 moves get the calculated chance of a kill, given and taken.
pub const KILL24: u8 = 16;
/// `killrolls`: the chance of a kill (`kill24`, and `kills=1` of the shot planner) counts critical hits roll by roll and the fall
/// after 20 points (`kill_rolls`), in place of `aim_plan`'s own count.
pub const KILL_ROLLS: u8 = 32;
/// With `KILL_ROLLS` (`killrolls=2` in a plan, `killrolls2` by name): only in the decision itself. Inside the simulated rounds
/// of a search (`in_rounds`) the released count stands, which is many times cheaper and is asked far more often there.
pub const KILL_ROLLS_TOP: u8 = 64;
pub const KEYS: [(&str, u8); 7] = [
    ("heatsum", HEAT_SUM), ("ams", AMS), ("heatscale", HEAT_SCALE), ("twenty", TWENTY), ("kill24", KILL24), ("killrolls", KILL_ROLLS),
    ("killrolls2", KILL_ROLLS | KILL_ROLLS_TOP),
];
const SET: u8 = 0x80;

crate::thread_number! {
    /// 0: the environment decides; else `SET` and the keys that are on in this thread.
    static ON: u8 = 0;
    /// `KILL24`: the ranking is scoring one of its best moves again, with calculated kill chances.
    static KILLS_NOW: bool = false;
    /// `HEAT_SCALE`: what the fire of the next turn counts for beside this turn's, in percent, plus 1; 0: BOT_HEAT_NEXT or 100.
    static HEAT_NEXT: u8 = 0;
    /// This thread is playing a simulated round of a bot's search.
    static IN_ROUNDS: bool = false;
}

/// While it lives, the thread counts as inside a simulated round.
pub struct InRounds(bool);
pub fn in_rounds() -> InRounds {
    InRounds(IN_ROUNDS.replace(true))
}
impl Drop for InRounds {
    fn drop(&mut self) {
        IN_ROUNDS.set(self.0);
    }
}

/// Whether the chance of a kill is counted roll by roll here (`kill_rolls`), by the keys and the place of the question.
#[inline]
pub fn kill_by_rolls() -> bool {
    let keys = mask();
    keys & KILL_ROLLS != 0 && !(keys & KILL_ROLLS_TOP != 0 && IN_ROUNDS.get())
}

/// Sets what next turn's fire counts for with `HEAT_SCALE`, in percent (a part `heatnext=60` of a search plan), or leaves it to
/// BOT_HEAT_NEXT; returns what was set.
pub fn swap_heat_next(v: Option<u8>) -> Option<u8> {
    let was = HEAT_NEXT.replace(v.map_or(0, |p| p.min(100) + 1));
    (was != 0).then(|| was - 1)
}

/// The share of its worth that next turn's fire counts for: 1 unless set lower. A shot now is certain; next turn's may not be there.
pub fn heat_next() -> f32 {
    static E: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let percent = match HEAT_NEXT.get() {
        0 => *E.get_or_init(|| std::env::var("BOT_HEAT_NEXT").ok().and_then(|x| x.parse().ok()).unwrap_or(100).min(100)),
        v => v - 1,
    };
    f32::from(percent) / 100.0
}

/// Sets the keys of this thread, or leaves them to the environment; returns what was set.
pub fn swap(v: Option<u8>) -> Option<u8> {
    let was = ON.replace(v.map_or(0, |m| m | SET));
    (was != 0).then_some(was & !SET)
}

/// The key of a name, 0 for none.
pub fn key(name: &str) -> u8 {
    KEYS.iter().find(|k| k.0 == name).map_or(0, |k| k.1)
}

/// The keys that are on: those of the thread's plan, or without one those of BOT_COUNCIL_PLAN, and always those of BOT_DIRECT.
pub fn mask() -> u8 {
    static E: std::sync::OnceLock<[u8; 2]> = std::sync::OnceLock::new();
    let [named, plan] = *E.get_or_init(|| {
        let plan = std::env::var("BOT_COUNCIL_PLAN").unwrap_or_default();
        [std::env::var("BOT_DIRECT").unwrap_or_default().split(',').fold(0, |m, x| m | key(x.trim())),
            plan.split(';').filter_map(|x| if x == "killrolls=2" { Some("killrolls2") } else { x.strip_suffix("=1") }).fold(0, |m, x| m | key(x))]
    });
    named | match ON.get() { 0 => plan, v => v & !SET }
}

#[inline]
pub fn on(k: u8) -> bool {
    mask() & k != 0
}

/// What the leg heat sinks of a unit standing in Depth 1 add to its cooling in a planner's forecast. The planners have always
/// counted 1 a sink; the Heat Phase gives a double heat sink 2 (Core p.103).
#[inline]
pub fn leg_sinks_in_water(m: &Mech) -> u8 {
    if m.x6().laser_sinks() || m.x6().compact_sinks() || on(HEAT_SUM) { m.submerged_leg_sink_cooling() } else { m.leg_heat_sinks.min(6) }
}

/// Heat from outside that the Heat Phase will add and a planner's sum does not hold yet (Core pp.102-103): burning hexes entered,
/// a burning or molten hex under the unit, hits of plasma weapons and flamers so far. 0 without `HEAT_SUM`. A move that is only
/// tried out carries this heat in its movement heat (`fire_smoke::price_menu`), so it is added only for a unit that has moved, or
/// that makes no movement heat.
#[inline]
pub fn outside_heat(board: &Board, m: &Mech) -> i32 {
    if on(HEAT_SUM) && (m.moved_this_turn || m.movement_heat == 0) { i32::from(crate::fire_smoke::outside_due(board, m)) } else { 0 }
}

/// Expected number of missiles of a flight that an anti-missile system has engaged (Core p.206): 4 off the cluster roll, and a
/// result below 2 is no missile at all. A Streak flight takes the 7 row.
pub fn engaged_cluster_hits(rack: u8, roll_mod: i32, streak: bool) -> f32 {
    if streak {
        return f32::from(cluster_hits(rack, 7));
    }
    const WAYS: [f32; 11] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0];
    (0..11).map(|i| {
        let roll = i as i32 + 2 + roll_mod - 4;
        if roll < 2 { 0.0 } else { WAYS[i] * f32::from(cluster_hits(rack, roll)) }
    }).sum::<f32>() / 36.0
}

/// Whether an anti-missile system can engage a weapon of this kind (`combat::resolve_fire`).
#[inline]
pub fn ams_engages(spec: &WeaponSpec) -> bool {
    matches!(spec.class, WeaponClass::Missile) && spec.cluster_rack != 0
}

/// What the anti-missile systems of `t` can do this phase against flights from `from` that hit: how many they engage, two for each
/// working system that covers the attack, and how many rounds they may still fire. (0, 0) without `AMS`.
pub fn ams_reach(t: &Mech, from: Coord) -> (usize, usize) {
    if !on(AMS) || !t.has_ams() || t.shutdown || t.pilot_unconscious || t.ams_ammo == 0 {
        return (0, 0);
    }
    let systems = crate::equipment_rules::ams_covering(t, from).count_ones() as usize;
    let rounds = usize::from(t.ams_ammo).min(usize::from((2 * t.num_ams()).saturating_sub(t.ams_shots_this_turn)));
    if systems == 0 || rounds == 0 { (0, 0) } else { (2 * systems, rounds) }
}

/// A missile flight at a target with an anti-missile system.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flight {
    /// Chance that it hits.
    pub hit: f32,
    /// The systems take the flights that hit in this order, greatest first (`combat::resolve_fire`): the expected damage of a hit
    /// with the launcher's own cluster modifier and its guidance.
    pub priority: f32,
    /// What a hit loses if a system engages it, in the planner's points.
    pub loss: f32,
}

/// For each flight, in the order of the attacker's weapons, the chance that a system engages it if it hits. Of the flights that
/// hit, the `engage` of greatest priority are taken, flights of equal priority in their order; then the rounds go to those in the
/// order of the weapons while `rounds` last (`equipment_rules::engaged`, `allot_ams`).
pub fn engaged_chances(flights: &[Flight], (engage, rounds): (usize, usize), out: &mut [f32]) {
    let n = flights.len().min(crate::mech::MAX_WEAPONS);
    let mut order = [0usize; crate::mech::MAX_WEAPONS];
    for (k, o) in order[..n].iter_mut().enumerate() {
        *o = k;
    }
    order[..n].sort_by(|&a, &b| flights[b].priority.total_cmp(&flights[a].priority));
    if rounds < engage && n <= 10 {
        // Too few rounds for all that are taken: every set of flights that hit, by its chance.
        out[..n].fill(0.0);
        for set in 1u32..1 << n {
            let chance: f32 = (0..n).map(|k| if set >> k & 1 == 1 { flights[k].hit } else { 1.0 - flights[k].hit }).product();
            let mut taken = 0u32;
            for &k in order[..n].iter().filter(|&&k| set >> k & 1 == 1).take(engage) {
                taken |= 1 << k;
            }
            for k in (0..n).filter(|&k| taken >> k & 1 == 1).take(rounds) {
                out[k] += chance;
            }
        }
        for k in 0..n {
            if flights[k].hit > 0.0 { out[k] /= flights[k].hit; }
        }
        return;
    }
    // A flight is taken if fewer than `engage` of those before it hit. Chance of 0, 1, ... hits so far, the last place for more.
    let mut hits = [0.0f32; 2 * crate::mech::MAX_AMS + 1];
    let reach = engage.min(rounds).min(hits.len() - 1);
    hits[0] = 1.0;
    for &k in &order[..n] {
        out[k] = hits[..reach].iter().sum();
        let p = flights[k].hit;
        for c in (0..reach).rev() {
            let moved = hits[c] * p;
            hits[c] -= moved;
            hits[c + 1] += moved;
        }
    }
}

/// Whether a planner's cache of volleys must not serve attacker `a`: its heat from outside is no part of what the cache tells
/// volleys apart by.
#[inline]
pub fn outside_counts(board: &Board, a: &Mech) -> bool {
    on(HEAT_SUM) && crate::fire_smoke::outside_due(board, a) != 0
}

/// Whether a volley at `t` depends on the way `t` faces though it has no partial cover: its anti-missile systems have arcs.
#[inline]
pub fn ams_faces(t: &Mech) -> bool {
    on(AMS) && t.has_ams()
}

/// The modifier of the cluster roll that the planners give a launcher (`combat::resolve_fire`): Apollo, its guidance, a Narc pod on
/// the target, and hostile ECM, which takes them away.
#[inline]
pub fn planned_cluster_mod(a: &Mech, mount: usize, t: &Mech, ecm: EcmFlags, indirect: bool) -> i32 {
    cluster_mod_for(a, mount, t, ecm, indirect, crate::fire6::altered(a, mount, crate::combat::BIN_AUTO))
}

/// The salvo search already knows whether the ammunition changes this shot.
#[inline]
pub(crate) fn cluster_mod_for(a: &Mech, mount: usize, t: &Mech, ecm: EcmFlags, indirect: bool, altered: Option<crate::fire6::Shot>) -> i32 {
    if let Some(shot) = altered {
        return shot.cluster_mod(t, indirect, ecm);
    }
    let w = &a.weapons[mount];
    let spec = w.wtype.spec();
    let mut cmod = if spec.is_mrm && w.has_apollo {
        0
    } else {
        spec.cluster_mod as i32
    };
    if !ecm.any() {
        if !indirect && w.guided() && crate::guidance::guides(a, mount) {
            cmod += w.guidance_bonus();
        } else if crate::narc6::guides(a, mount, t, indirect) {
            cmod += 2;
        }
    } else if spec.is_atm {
        cmod = 0;
    }
    cmod
}

/// Chances of the points of damage that the weapons do to one unit in one phase: 0 to 19, and 20 or more, which force a piloting
/// roll at +1 (Core p.110). Exact for every weapon: each group of a missile flight, each shot of a rapid-fire weapon, and the
/// groups that partial cover takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Twenty(pub [f32; 21]);

impl Default for Twenty {
    fn default() -> Self {
        let mut p = [0.0; 21];
        p[0] = 1.0;
        Twenty(p)
    }
}

const WAYS: [f32; 11] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0];

/// What a hit of weapon `w` of `a` may do: (chance, points, size of the groups they come in), and how many such outcomes. `range`
/// the distance its damage is taken at, `cmod` its cluster modifier, `shots` how many it fires (`combat::resolve_fire`).
#[allow(clippy::too_many_arguments)]
pub fn outcomes(a: &Mech, w: usize, t: &Mech, range: i32, cmod: i32, shots: u8, ecm: EcmFlags, level: u8) -> ([(f32, usize, usize); 11], usize) {
    let kind = a.weapons[w].wtype;
    let altered = crate::fire6::altered(a, w, crate::combat::BIN_AUTO);
    let spec = crate::special6::at_range(altered.as_ref().map_or_else(|| kind.spec(), |s| s.spec), range);
    let per = altered.map_or_else(|| kind.damage_at_range(range), |s| s.spec.damage);
    let per = crate::pd6::damped(t, kind, u32::from(per) + u32::from(crate::special6::extra(a, w, level))) as usize;
    let mut out = [(0.0, 0, 1); 11];
    if per == 0 {
        return (out, 0);
    }
    let size = if spec.cluster_rack > 0 { usize::from(spec.cluster_group.max(1)) } else { per };
    let rolled = |rack: u8, modifier: i32, out: &mut [(f32, usize, usize); 11]| {
        let mut n = 0;
        for (i, ways) in WAYS.iter().enumerate() {
            let points = usize::from(cluster_hits(rack, i as i32 + 2 + modifier)) * per;
            match out[..n].iter_mut().find(|x| x.1 == points) {
                Some(x) => x.0 += ways / 36.0,
                None => { out[n] = (ways / 36.0, points, size); n += 1; }
            }
        }
        n
    };
    let n = if spec.cluster_rack > 0 && (!spec.is_streak || ecm.breaks_streak()) {
        rolled(spec.cluster_rack, cmod + kind.range_cluster_mod(range), &mut out)
    } else if spec.cluster_rack > 0 {
        out[0] = (1.0, usize::from(spec.cluster_rack) * per, size);
        1
    } else if shots > 1 {
        rolled(shots, 0, &mut out)
    } else {
        out[0] = (1.0, per, size);
        1
    };
    (out, n)
}

impl Twenty {
    /// For the fall that a move risks: `Some` with `TWENTY`.
    pub fn taken() -> Option<Twenty> {
        on(TWENTY).then(Twenty::default)
    }

    /// Chance of 20 points or more.
    pub fn chance(&self) -> f32 {
        self.0[20]
    }

    /// One group of `points` that does its damage with chance `p`.
    pub fn group(&mut self, p: f32, points: usize) {
        if p <= 0.0 || points == 0 {
            return;
        }
        for k in (0..20).rev() {
            let moved = self.0[k] * p;
            self.0[k] -= moved;
            self.0[(k + points).min(20)] += moved;
        }
    }

    /// `points` in groups of `size`, each of which does its damage with chance `keep`.
    fn groups(&mut self, points: usize, size: usize, keep: f32) {
        if keep >= 1.0 {
            return self.group(1.0, points);
        }
        for _ in 0..points / size {
            self.group(keep, size);
        }
        self.group(keep, points % size);
    }

    /// Apply the same hit distribution that the roll-by-roll kill calculation uses.
    pub(crate) fn weapon(&mut self, ways: &[(f32, usize, usize)], hit: f32, keep: f32) {
        if hit <= 0.0 || ways.is_empty() {
            return;
        }
        let before = *self;
        let mut after = before.0.map(|x| x * (1.0 - hit));
        for &(chance, points, size) in ways {
            let mut then = before;
            then.groups(points, size, keep);
            for k in 0..21 {
                after[k] += hit * chance * then.0[k];
            }
        }
        self.0 = after;
    }

    /// The weapons of `mask` of `a`, twisted by `twist`, at `t`, with the line of sight, spotter and ECM that the planner found
    /// for the volley. Rapid-fire weapons of `single` fire one shot.
    #[allow(clippy::too_many_arguments)]
    pub fn volley(&mut self, board: &Board, a: &Mech, t: &Mech, mask: u32, single: u32, twist: i8, los: LosResult, spot: Option<i32>, ecm: impl Into<crate::ecm6::EcmFlags>) {
        let ecm = ecm.into();
        if mask == 0 {
            return;
        }
        let legs = crate::quad6::leg_hit_frac(t, crate::los::hit_arc(t.pos, t.facing, a.pos));
        for w in (0..a.num_weapons as usize).filter(|w| mask >> w & 1 == 1) {
            let Some((tn, cover, indirect)) = weapon_to_hit_precomputed(board, a, t, w, twist, false, los, spot, ecm) else { continue };
            self.shot(board, a, t, w, tn, cover, indirect, ecm, crate::combat::rapid_fire_shots(a, w, single >> w & 1 == 1), 0, legs);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shot(&mut self, board: &Board, a: &Mech, t: &Mech, w: usize, tn: i32, cover: bool, indirect: bool, ecm: EcmFlags, shots: u8, level: u8, legs: f32) {
        let cmod = planned_cluster_mod(a, w, t, ecm, indirect);
        let range = crate::combat::damage_distance(board, a, w, t);
        let (ways, n) = outcomes(a, w, t, range, cmod, shots, ecm, level);
        self.weapon(&ways[..n], prob_2d6(tn), if cover { 1.0 - legs } else { 1.0 });
    }

    /// The weapons that declaration `d` fires at its first target.
    pub fn declared(&mut self, board: &Board, mechs: &[Mech], d: &WeaponDeclaration) {
        let loaded = crate::loads::switched(mechs, d.attacker_idx, d.other_load);
        let (a, t) = (&loaded[d.attacker_idx], &loaded[d.target_idx]);
        let legs = crate::quad6::leg_hit_frac(t, crate::los::hit_arc(t.pos, t.facing, a.pos));
        let ecm = crate::ecm6::pair(board, &loaded, a, t);
        for w in (0..a.num_weapons as usize).filter(|w| d.weapon_mask >> w & 1 == 1) {
            let firing = crate::fire6::firing(&loaded, d.attacker_idx, w, d.bin[w]);
            let a = &firing[d.attacker_idx];
            let Some((tn, cover, indirect)) = weapon_to_hit_full(board, &firing, d.attacker_idx, d.target_idx, w, d.posture(), false) else { continue };
            let level = d.x6().level[w];
            let tn = tn + crate::special6::level_mod(a, w, level);
            self.shot(board, a, t, w, tn, cover, indirect, ecm, crate::ac6::shots(a, w, d), level, legs);
        }
    }
}

/// Chance that `m` fails the roll that 20 points of damage force, where it stands (Core pp.110-111): +1, and what its hex adds.
pub fn fails_after_twenty(board: &Board, mechs: &[Mech], m: &Mech) -> f32 {
    if m.is_immobile() {
        return 1.0;
    }
    let hex = board.get(m.pos);
    1.0 - prob_2d6(i32::from(m.piloting) + crate::combat::psr_forecast_at(board, mechs, m) + 1 + i32::from(hex.ice.is_some()) + crate::ground::current(hex))
}

/// What a fall in its own hex costs `m`, in points of damage: the damage of the fall as the game counts it (Core pp.115, 121),
/// and what `fall_risk` charges beside it.
pub fn fall_cost(board: &Board, m: &Mech) -> f32 {
    let base = u32::from(m.fall_damage_on_terra());
    crate::armour6::fall(m, m.weather.fall(if board.get(m.pos).water > 0 { base / 2 } else { base }) as f32)
        + crate::boosters::fall_loss_beside_damage(m, crate::displace::remaining_points(m))
}

/// Expected loss of `m` from the fall that the damage counted in `taken` may bring.
pub fn fall_from_twenty(board: &Board, mechs: &[Mech], m: &Mech, taken: &Twenty) -> f32 {
    if m.prone || !m.alive {
        return 0.0;
    }
    taken.chance() * fails_after_twenty(board, mechs, m) * fall_cost(board, m)
}

/// With `TWENTY`: what a planner's volley of `a` at `t` gains by the chance to knock `t` down with 20 points of its own. Else 0.
#[allow(clippy::too_many_arguments)]
pub fn knock_down(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech, mask: u32, twist: i8, los: LosResult, spot: Option<i32>, ecm: impl Into<EcmFlags>) -> f32 {
    if !on(TWENTY) || mask == 0 || t.prone {
        return 0.0;
    }
    let mut dealt = Twenty::default();
    dealt.volley(board, a, t, mask, 0, twist, los, spot, ecm);
    fall_from_twenty(board, mechs, t, &dealt)
}

/// The same for a declaration: what it adds to the chance that the target takes 20 points, beside the volleys that its own side
/// has declared at that target in this phase already (the 20 points are counted for the phase, whoever fires).
pub fn knock_down_declared(board: &Board, mechs: &[Mech], d: &WeaponDeclaration) -> f32 {
    if !on(TWENTY) || d.weapon_mask == 0 || mechs[d.target_idx].prone {
        return 0.0;
    }
    let team = mechs[d.attacker_idx].team;
    let mut before = Twenty::default();
    for other in crate::alternating_turns::declared() {
        if other.attacker_idx != d.attacker_idx && other.target_idx == d.target_idx && other.weapon_mask != 0
            && mechs.get(other.attacker_idx).is_some_and(|m| m.alive && m.team == team) {
            before.declared(board, mechs, &other);
        }
    }
    let mut dealt = before;
    dealt.declared(board, mechs, d);
    let target = &mechs[d.target_idx];
    (dealt.chance() - before.chance()) * fails_after_twenty(board, mechs, target) * fall_cost(board, target)
}

/// While it lives, the ranking scores a move with calculated kill chances (`KILL24`).
pub struct KillsNow(bool);
pub fn kills_now() -> KillsNow {
    KillsNow(KILLS_NOW.replace(true))
}
impl Drop for KillsNow {
    fn drop(&mut self) {
        KILLS_NOW.set(self.0);
    }
}

/// Chance that the weapons of `mask` of unit `a`, placed as `from`, destroy unit `t`, placed as `at`, this turn
/// (`aim_plan::kill_chance`: every location, ammunition, engine and cockpit hits, through armor too).
#[allow(clippy::too_many_arguments)]
pub fn kill_chance_between(board: &Board, mechs: &[Mech], a: usize, from: &Mech, t: usize, at: &Mech, mask: u32, twist: i8) -> f32 {
    if mask == 0 {
        return 0.0;
    }
    let mut placed = mechs.to_vec();
    (placed[a], placed[t]) = (*from, *at);
    crate::aim_plan::kill_chance(board, &placed, a, t, twist, mask, 0)
}

/// While `kills_now`: the worth of the chance that the volley kills its target, in points of damage: the chance times what the
/// target has left, as the planners value a unit pushed off the map. Else `None`, and the planner's own bonus stands.
#[allow(clippy::too_many_arguments)]
pub fn kill_given(board: &Board, mechs: &[Mech], a: usize, from: &Mech, t: usize, at: &Mech, mask: u32, twist: i8) -> Option<f32> {
    KILLS_NOW.get().then(|| kill_chance_between(board, mechs, a, from, t, at, mask, twist) * crate::displace::remaining_points(at))
}

/// While `kills_now`: `so_far`, the chance that an enemy volley kills the mover, with one more volley. Else `so_far`.
#[allow(clippy::too_many_arguments)]
pub fn kill_taken(so_far: f32, board: &Board, mechs: &[Mech], a: usize, from: &Mech, t: usize, at: &Mech, mask: u32, twist: i8) -> f32 {
    if !KILLS_NOW.get() {
        return so_far;
    }
    1.0 - (1.0 - so_far) * (1.0 - kill_chance_between(board, mechs, a, from, t, at, mask, twist))
}

#[cfg(test)]
#[path = "direct_checks.rs"]
mod direct_checks;
