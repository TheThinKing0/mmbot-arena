//! LB-X autocannons (Core pp.182-183, 192): slugs, or cluster rounds from bins of their own.
//!
//! A mount's weapon type names the load in the gun, a bin's type its rounds: `LB10XSlug` fires the slug, `LB10X` the
//! cluster round. A declared shot has the load it was declared with (`load_cluster`). All other guns are loaded by
//! `settle_loads`.

use crate::combat::WeaponDeclaration;
use crate::los::Arc;
use crate::mech::{Mech, Munition, WeaponClass, WeaponSpec, WeaponType};

impl WeaponType {
    /// The same LB-X autocannon with its other load; `None` for all other weapons.
    pub const fn other_load(self) -> Option<WeaponType> {
        use WeaponType::*;
        Some(match self {
            LB2X => LB2XSlug,
            LB5X => LB5XSlug,
            LB10X => LB10XSlug,
            LB20X => LB20XSlug,
            ClanLB2X => ClanLB2XSlug,
            ClanLB5X => ClanLB5XSlug,
            ClanLB10X => ClanLB10XSlug,
            ClanLB20X => ClanLB20XSlug,
            LB2XSlug => LB2X,
            LB5XSlug => LB5X,
            LB10XSlug => LB10X,
            LB20XSlug => LB20X,
            ClanLB2XSlug => ClanLB2X,
            ClanLB5XSlug => ClanLB5X,
            ClanLB10XSlug => ClanLB10X,
            ClanLB20XSlug => ClanLB20X,
            _ => return None,
        })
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

impl Mech {
    /// Loads slugs while there are any, one for each gun that shares them, else cluster rounds: what a gun holds between
    /// two phases. The bots' choice for a shot is `better_load`.
    pub fn settle_loads(&mut self) {
        for w in 0..self.num_weapons as usize {
            let now = self.weapons[w].wtype;
            let Some(other) = now.other_load() else { continue };
            let (slug, cluster) = if now.spec().is_lbx { (other, now) } else { (now, other) };
            let before = self.weapons[..w].iter().filter(|x| x.wtype == slug && !x.destroyed).count() as u16;
            let empty = self.ammo_for(slug) <= before && self.ammo_for(cluster) > 0;
            self.weapons[w].wtype = if empty { cluster } else { slug };
        }
    }

    /// What bin `b` holds: a player may load it with the other rounds before the game. False if it is no bin of an LB-X
    /// autocannon. Call `settle_loads` after the last one.
    pub fn set_rounds(&mut self, b: usize, cluster: bool) -> bool {
        let bin = &mut self.ammo[b];
        let Some(other) = bin.wtype.other_load() else { return false };
        if bin.wtype.spec().is_lbx != cluster {
            bin.wtype = other;
            bin.munition = if cluster { Munition::Cluster } else { Munition::Standard };
        }
        true
    }

    fn switch_loads(&mut self, mask: u32) {
        for gun in (0..self.num_weapons as usize).filter(|w| mask >> w & 1 == 1) {
            self.weapons[gun].wtype = self.weapons[gun].wtype.other_load().expect("a gun with one load");
        }
    }

    /// Puts the declared load in gun `w`. False if it is no LB-X autocannon.
    pub fn load_cluster(&mut self, w: usize, cluster: bool) -> bool {
        let gun = &mut self.weapons[w];
        let Some(other) = gun.wtype.other_load() else { return false };
        if gun.wtype.spec().is_lbx != cluster {
            gun.wtype = other;
        }
        true
    }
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

/// An attacker whose LB-X autocannons may change their load, for its shots at one target.
pub struct Loads {
    /// The attacker with the other load in the guns of the mask.
    unit: Mech,
    guns: u32,
    worth: crate::load_worth::Worth,
}

/// Unit `a` with the other load in every LB-X autocannon that may fire it, and the mask of those guns. A gun may only if
/// a round is left for each gun that fires that load or, being listed before it, could.
pub fn other_loads(a: &Mech, target: &Mech, arc: Arc) -> Option<Loads> {
    let n = a.num_weapons as usize;
    a.weapons[..n].iter().find(|w| w.wtype.other_load().is_some())?;
    let choice = CHOICE.with(|c| c.get());
    if choice == Choice::Slugs {
        return None;
    }
    let (mut unit, mut guns) = (*a, 0);
    for (w, gun) in a.weapons[..n].iter().enumerate() {
        let Some(other) = gun.wtype.other_load() else { continue };
        let asking = a.weapons[..n].iter().enumerate().filter(|&(k, x)| k != w && !x.destroyed
            && (x.wtype == other || k < w && x.wtype.other_load() == Some(other))).count();
        if usize::from(a.ammo_for(other)) > asking {
            unit.weapons[w].wtype = other;
            guns |= 1 << w;
        }
    }
    (guns != 0).then(|| Loads { unit, guns, worth: crate::load_worth::Worth::new(target, arc, choice) })
}

/// Of the two loads of gun `w`, the one whose shot at `target` is worth more: chance to hit times `Worth::of`. Returns the
/// unit with that load, its shot as `shot` gives it, and the gun's bit if it is the other load. Ties keep the present one.
pub fn better_load<'a>(
    a: &'a Mech, other: &'a Option<Loads>, w: usize, shot: impl Fn(&Mech) -> Option<(i32, bool, bool)>,
) -> (&'a Mech, Option<(i32, bool, bool)>, u32) {
    let now = shot(a);
    let Some(o) = other.as_ref().filter(|o| o.guns >> w & 1 == 1) else { return (a, now, 0) };
    let then = shot(&o.unit);
    let worth = |m: &Mech, s: Option<(i32, bool, bool)>| s.map_or(0.0, |(tn, cover, _)|
        crate::combat::prob_2d6(tn) * o.worth.of(m.weapons[w].wtype, cover));
    if worth(&o.unit, then) > worth(a, now) { (&o.unit, then, 1 << w) } else { (a, now, 0) }
}

/// The guns whose load may change.
pub fn guns(other: &Option<Loads>) -> u32 {
    other.as_ref().map_or(0, |o| o.guns)
}

/// `mechs` with the other load in the guns `mask` of unit `i`.
pub fn switched(mechs: &[Mech], i: usize, mask: u32) -> std::borrow::Cow<'_, [Mech]> {
    if mask == 0 {
        return mechs.into();
    }
    let mut out = mechs.to_vec();
    out[i].switch_loads(mask);
    out.into()
}

/// Puts the loads of proposal `d` in its guns; the declaration is then like any other.
pub fn commit(mechs: &mut [Mech], mut d: WeaponDeclaration) -> WeaponDeclaration {
    mechs[d.attacker_idx].switch_loads(d.other_load);
    d.other_load = 0;
    d
}
