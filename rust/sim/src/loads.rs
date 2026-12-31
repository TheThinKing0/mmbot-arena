//! Weapons with a choice of ammunition from bins of their own (Core pp.72, 182-183, 186, 192): slugs or cluster rounds of
//! an LB-X autocannon; standard, extended-range or high-explosive missiles of an ATM; LRMs or SRMs of an MML.
//!
//! A mount's weapon type names the load in the gun, a bin's type its rounds: `LB10XSlug` fires the slug, `LB10X` the
//! cluster round. A declared shot has the load it was declared with (`set_load`). All other guns are loaded by
//! `settle_loads`, and for an estimate at some distance by `at_distance`.

use crate::combat::WeaponDeclaration;
use crate::los::Arc;
use crate::table6::one_shot;
use crate::mech::{Mech, Munition, WeaponClass, WeaponSpec, WeaponType};

impl WeaponType {
    /// The loads of this weapon, the one `settle_loads` prefers first; empty for a weapon without a choice.
    #[inline(always)]
    pub const fn loads(self) -> &'static [WeaponType] {
        if (self as usize) < crate::mech::LOADS.len() { crate::mech::LOADS[self as usize] } else { self.loads_made() }
    }
    pub(crate) const fn loads_made(self) -> &'static [WeaponType] {
        use WeaponType::*;
        match self {
            LB2X | LB2XSlug => &[LB2XSlug, LB2X],
            LB5X | LB5XSlug => &[LB5XSlug, LB5X],
            LB10X | LB10XSlug => &[LB10XSlug, LB10X],
            PrototypeLB10X | PrototypeLB10XSlug => &[PrototypeLB10XSlug, PrototypeLB10X],
            LB20X | LB20XSlug => &[LB20XSlug, LB20X],
            ClanLB2X | ClanLB2XSlug => &[ClanLB2XSlug, ClanLB2X],
            ClanLB5X | ClanLB5XSlug => &[ClanLB5XSlug, ClanLB5X],
            ClanLB10X | ClanLB10XSlug => &[ClanLB10XSlug, ClanLB10X],
            ClanLB20X | ClanLB20XSlug => &[ClanLB20XSlug, ClanLB20X],
            ATM3 | ATM3ER | ATM3HE => &[ATM3, ATM3ER, ATM3HE],
            IATM3 | IATM3ER | IATM3HE => &[IATM3, IATM3ER, IATM3HE],
            IATM6 | IATM6ER | IATM6HE => &[IATM6, IATM6ER, IATM6HE],
            IATM9 | IATM9ER | IATM9HE => &[IATM9, IATM9ER, IATM9HE],
            IATM12 | IATM12ER | IATM12HE => &[IATM12, IATM12ER, IATM12HE],
            ATM6 | ATM6ER | ATM6HE => &[ATM6, ATM6ER, ATM6HE],
            ATM9 | ATM9ER | ATM9HE => &[ATM9, ATM9ER, ATM9HE],
            ATM12 | ATM12ER | ATM12HE => &[ATM12, ATM12ER, ATM12HE],
            MML3 | MML3SRM => &[MML3, MML3SRM],
            MML5 | MML5SRM => &[MML5, MML5SRM],
            MML7 | MML7SRM => &[MML7, MML7SRM],
            MML9 | MML9SRM => &[MML9, MML9SRM],
            _ => &[],
        }
    }

    /// The load `steps` places after this one, around the list.
    fn load_after(self, steps: usize) -> WeaponType {
        let all = self.loads();
        let at = all.iter().position(|&w| w == self).expect("a gun with one load");
        all[(at + steps) % all.len()]
    }
}

/// The row of a slug, made from that of the cluster round: one hit of the rating, no modifier.
pub(crate) const fn slug(mut s: WeaponSpec) -> WeaponSpec {
    assert!(s.is_lbx && matches!(s.class, WeaponClass::Ballistic));
    s.damage = s.cluster_rack;
    s.cluster_rack = 0;
    s.cluster_group = 0;
    s.to_hit_mod = 0;
    s.is_lbx = false;
    s
}

/// The guns of a unit that get another load: the next in `WeaponType::loads`, or the one after it.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Reload {
    pub one: u32,
    pub two: u32,
}

impl Reload {
    pub const NONE: Reload = Reload { one: 0, two: 0 };

    fn gun(w: usize, steps: usize) -> Reload {
        match steps {
            0 => Reload::NONE,
            1 => Reload { one: 1 << w, two: 0 },
            _ => Reload { one: 0, two: 1 << w },
        }
    }

    pub fn is_none(self) -> bool {
        self == Reload::NONE
    }

    pub fn only(self, mask: u32) -> Reload {
        Reload { one: self.one & mask, two: self.two & mask }
    }

    fn steps(self, w: usize) -> usize {
        (self.one >> w & 1) as usize + 2 * (self.two >> w & 1) as usize
    }

    /// This change, then `more`, for unit `a`.
    pub fn then(self, more: Reload, a: &Mech) -> Reload {
        let mut out = self;
        for w in (0..a.num_weapons as usize).filter(|w| (more.one | more.two) >> w & 1 == 1) {
            out = out.only(!(1 << w)) | Reload::gun(w, (self.steps(w) + more.steps(w)) % a.weapons[w].wtype.loads().len());
        }
        out
    }
}

impl std::ops::BitOr for Reload {
    type Output = Reload;
    fn bitor(self, o: Reload) -> Reload {
        Reload { one: self.one | o.one, two: self.two | o.two }
    }
}

impl std::ops::BitOrAssign for Reload {
    fn bitor_assign(&mut self, o: Reload) {
        *self = *self | o;
    }
}

impl Mech {
    /// Loads the first load of the list that has a round for each gun sharing it: what a gun holds between two phases. The
    /// bots' choice for a shot is `better_load`.
    pub fn settle_loads(&mut self) {
        for w in 0..self.num_weapons as usize {
            let all = self.weapons[w].wtype.loads();
            // Core pp.182, 186. An OS launcher keeps its built-in load.
            if all.is_empty() || one_shot(self, w) {
                continue;
            }
            let before = |load: WeaponType| self.weapons[..w].iter().enumerate()
                .filter(|&(i, x)| x.wtype == load && !x.destroyed && !one_shot(self, i)).count() as u16;
            let enough = all.iter().find(|&&x| self.ammo_for(x) > before(x));
            let some = || all.iter().rev().find(|&&x| self.ammo_for(x) > 0);
            self.weapons[w].wtype = *enough.or_else(some).unwrap_or(&all[0]);
        }
    }

    /// What bin `b` holds, by its place in `WeaponType::loads`: a player may load it with other rounds before the game.
    /// False if there is no such load. Call `settle_loads` after the last one.
    pub fn set_rounds(&mut self, b: usize, load: usize) -> bool {
        let bin = &mut self.ammo[b];
        let Some(&rounds) = bin.wtype.loads().get(load) else { return false };
        if bin.wtype != rounds {
            bin.wtype = rounds;
            bin.munition = if rounds.spec().is_lbx { Munition::Cluster } else { Munition::Standard };
        }
        true
    }

    fn reload(&mut self, r: Reload) {
        for w in (0..self.num_weapons as usize).filter(|w| (r.one | r.two) >> w & 1 == 1) {
            if !one_shot(self, w) {
                self.weapons[w].wtype = self.weapons[w].wtype.load_after(r.steps(w));
            }
        }
    }

    /// Puts the declared load in gun `w`, by its place in `WeaponType::loads`. False if there is no such load.
    pub fn set_load(&mut self, w: usize, load: usize) -> bool {
        if one_shot(self, w) { return false; }
        let gun = &mut self.weapons[w];
        let Some(&load) = gun.wtype.loads().get(load) else { return false };
        gun.wtype = load;
        true
    }

    /// The longest range of weapon `w` with the rounds that are left.
    pub fn reach(&self, w: usize) -> i32 {
        let now = self.weapons[w].wtype;
        if one_shot(self, w) { return now.spec().long_range; }
        now.loads().iter().filter(|&&x| self.ammo_for(x) > 0).map(|x| x.spec().long_range).max().unwrap_or(now.spec().long_range)
    }
}

/// `a` with the missiles in its ATMs and MMLs that do most at `dist` hexes, for estimates that choose no load.
pub fn at_distance(a: &Mech, dist: i32) -> std::borrow::Cow<'_, Mech> {
    at_range(a, dist, crate::ecm6::EcmFlags::NONE)
}

pub fn at_range(a: &Mech, dist: i32, pair: crate::ecm6::EcmFlags) -> std::borrow::Cow<'_, Mech> {
    let mut out = std::borrow::Cow::Borrowed(a);
    for w in 0..a.num_weapons as usize {
        let gun = a.weapons[w];
        let all = gun.wtype.loads();
        if gun.wtype.spec().cluster_rack == 0 || gun.wtype.spec().is_lbx || all.is_empty() || one_shot(a, w) {
            continue;
        }
        let worth = |x: WeaponType| crate::c3net6::range(x, dist, false, false, pair).filter(|_| a.ammo_for(x) > 0).map_or(0.0, |r|
            crate::combat::prob_2d6(i32::from(a.gunnery) + 3 + r) * x.expected_damage_on_hit());
        let mut best = (worth(gun.wtype), gun.wtype);
        for &x in all {
            let v = worth(x);
            if v > best.0 {
                best = (v, x);
            }
        }
        if best.1 != gun.wtype {
            out.to_mut().weapons[w].wtype = best.1;
        }
    }
    out
}

/// How the load of a shot is chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// Slugs while there are any.
    Slugs,
    /// Damage, and this many points for each roll for critical hits: on a location without armour, on a lucky 2, and for a
    /// hit on the head.
    Flat(f32),
    /// `load_worth`: what each of these does to this target. The number scales it against damage.
    Counted(f32),
}
pub const FLAT: Choice = Choice::Flat(3.0);
/// A fifth of the armour and structure left: 0.1 to 0.25 needed the fewest volleys to a kill in duels.
pub const COUNTED: Choice = Choice::Counted(0.2);

thread_local! {
    static CHOICE: std::cell::Cell<Choice> = std::cell::Cell::new(match std::env::var("BOT_LOAD_CHOICE").as_deref() {
        Ok("0") => Choice::Slugs,
        Ok("flat") => FLAT,
        _ => COUNTED,
    });
}

/// Another setting on this thread, for tests and comparisons. BOT_LOAD_CHOICE sets it for a program: 0 or flat.
pub fn set_choice(c: Choice) {
    CHOICE.with(|x| x.set(c));
}

pub fn choice() -> Choice { CHOICE.with(|c| c.get()) }

/// An attacker whose guns may change their load, for its shots at one target.
pub struct Loads {
    /// The attacker with the guns of the mask turned this many loads on.
    units: Vec<(usize, u32, Mech)>,
    worth: crate::load_worth::Worth,
}

/// Unit `a` with each other load in every gun that may fire it, and the mask of those guns. A gun may only if a round is
/// left for each gun that fires that load or, being listed before it, could.
pub fn other_loads(a: &Mech, target: &Mech, arc: Arc) -> Option<Loads> {
    let n = a.num_weapons as usize;
    let most = a.weapons[..n].iter().map(|w| w.wtype.loads().len()).max().unwrap_or(0);
    if most < 2 { return None; }
    let choice = CHOICE.with(|c| c.get());
    if choice == Choice::Slugs { return None; }
    let mut units = vec![];
    for steps in 1..most {
        // The guns are found on `a` as it is; the copy with the other loads is made only if there is such a gun.
        let mut guns = 0u32;
        for (w, gun) in a.weapons[..n].iter().enumerate() {
            let all = gun.wtype.loads();
            if steps >= all.len() || one_shot(a, w) {
                continue;
            }
            let other = gun.wtype.load_after(steps);
            let asking = a.weapons[..n].iter().enumerate().filter(|&(k, x)| k != w && !x.destroyed && !one_shot(a, k)
                && (x.wtype == other || k < w && all.contains(&x.wtype))).count();
            if usize::from(a.ammo_for(other)) > asking {
                guns |= 1 << w;
            }
        }
        if guns != 0 {
            let mut unit = *a;
            for w in (0..n).filter(|w| guns >> w & 1 == 1) {
                unit.weapons[w].wtype = a.weapons[w].wtype.load_after(steps);
            }
            units.push((steps, guns, unit));
        }
    }
    (!units.is_empty()).then(|| Loads { units, worth: crate::load_worth::Worth::new(target, arc, choice) })
}

/// Of the loads of gun `w`, the one whose shot at `target` is worth most: chance to hit times `Worth::of`. Returns the unit
/// with that load, its shot as `shot` gives it, and the change. Ties keep the present load.
pub fn better_load<'a>(
    a: &'a Mech, other: &'a Option<Loads>, w: usize, shot: impl Fn(&Mech) -> Option<(i32, bool, bool)>,
) -> (&'a Mech, Option<(i32, bool, bool)>, Reload) {
    let mut best = (a, shot(a), Reload::NONE);
    let Some(o) = other else { return best };
    let worth = |m: &Mech, s: Option<(i32, bool, bool)>| s.map_or(0.0, |(tn, cover, _)|
        crate::combat::prob_2d6(tn) * o.worth.of(m.weapons[w].wtype, cover));
    for (steps, _, unit) in o.units.iter().filter(|u| u.1 >> w & 1 == 1) {
        let then = shot(unit);
        if worth(unit, then) > worth(best.0, best.1) {
            best = (unit, then, Reload::gun(w, *steps));
        }
    }
    best
}

impl Loads {
    /// The copies of the attacker with other loads: one, or two for an ATM.
    pub(crate) fn mechs(&self) -> impl Iterator<Item = &Mech> {
        self.units.iter().map(|u| &u.2)
    }

    /// Place of a unit that `better_load` hands out: 0 for the attacker as it is, then the copies in the order of `mechs`.
    pub(crate) fn place(&self, a: &Mech) -> usize {
        self.mechs().position(|m| std::ptr::eq(m, a)).map_or(0, |k| k + 1)
    }
}

/// What the guns of `a` may fire: no change first, then each step of `other_loads` with its guns.
pub fn turns(other: &Option<Loads>) -> Vec<Reload> {
    let units = other.iter().flat_map(|o| &o.units);
    let all = units.map(|&(steps, guns, _)| if steps == 1 { Reload { one: guns, two: 0 } } else { Reload { one: 0, two: guns } });
    std::iter::once(Reload::NONE).chain(all).collect()
}

/// `mechs` with the change `r` in the guns of unit `i`.
pub fn switched(mechs: &[Mech], i: usize, r: Reload) -> std::borrow::Cow<'_, [Mech]> {
    if r.is_none() {
        return mechs.into();
    }
    let mut out = mechs.to_vec();
    out[i].reload(r);
    out.into()
}

/// Puts the loads of proposal `d` in its guns; the declaration is then like any other.
pub fn commit(mechs: &mut [Mech], mut d: WeaponDeclaration) -> WeaponDeclaration {
    mechs[d.attacker_idx].reload(d.other_load);
    d.other_load = Reload::NONE;
    d
}
