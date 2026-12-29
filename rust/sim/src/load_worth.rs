//! What a hit with one of the loads of a weapon does to one target, in points of damage: the damage,
//! and as shares of what the target has left the critical hits (Core pp.86-90), the injuries of its MechWarrior (p.117) and
//! its destruction at once.
use crate::aim_plan::{blast, blast_kills, hits_per_roll, lethal};
use crate::combat::{consciousness_tn, prob_2d6, PhysTable};
use crate::hex::Board;
use crate::loads::Choice;
use crate::los::Arc;
use crate::mech::{
    inward_location, CritSlot, Mech, WeaponType, ARMOR_CTR, ARMOR_LTR, ARMOR_RTR, LOC_CT, LOC_HD, LOC_LA, LOC_LL, LOC_LT, LOC_RA,
    LOC_RL, LOC_RT,
};

/// Share of a target that is lost while its MechWarrior is unconscious.
const OUT: f32 = 0.35;
/// Share lost with all its guns, and with a leg.
const GUNS: f32 = 0.5;
const LEG: f32 = 0.3;

#[derive(Clone, Copy, Default)]
struct Place {
    /// Chance that a hit lands here, damage to destroyed locations outside it included.
    share: f32,
    armor: u8,
    left: u8,
    lethal: bool,
    /// Worth of one roll for critical hits, in points.
    roll: f32,
    leg: bool,
}

pub(crate) struct Worth {
    flat: Option<f32>,
    /// All a target is worth, in points.
    all: f32,
    places: [Place; 8],
    legs: f32,
    /// Worth of a roll on the location of a lucky 2, and of an injury.
    tac: f32,
    injury: f32,
}

/// Mean number of pellets beyond the first `n`, and the chance of `n` or more, if `mean` are expected.
fn beyond(mean: f32, n: u8) -> (f32, f32) {
    if n == 0 {
        return (mean, 1.0);
    }
    if f32::from(n) > 3.0 * mean + 5.0 {
        return (0.0, 0.0);
    }
    // The mean beyond n is the sum of the chances of n + 1, n + 2, ... or more.
    let (mut term, mut below, mut within) = ((-mean).exp(), 0.0, 0.0);
    for k in 0..n {
        below += term;
        within += 1.0 - below;
        term *= mean / f32::from(k + 1);
    }
    ((mean - within).max(0.0), (1.0 - below).max(0.0))
}

/// The share of `t` that one critical hit in `l` takes.
fn critical(t: &Mech, l: usize, all: f32, injury: f32) -> f32 {
    let guns: f32 = (0..t.num_weapons as usize).filter(|&w| t.weapon_ready(w)).map(|w| t.weapons[w].wtype.expected_damage_on_hit()).sum();
    let (mut slots, mut sum) = (0.0f32, 0.0f32);
    let explosion = |points: u32| if points == 0 { 0.0 } else if blast_kills(t, l, points) { 1.0 }
        else { (blast(t, l, points) as f32 + injury) / all };
    for k in (0..t.crit_counts[l] as usize).filter(|&k| !t.crit_hit[l][k] && t.crits[l][k] != CritSlot::Empty) {
        slots += 1.0;
        sum += match t.crits[l][k] {
            CritSlot::Cockpit => 1.0,
            CritSlot::Engine => match t.engine_hits { 0 => 0.15, 1 => 0.3, _ => 1.0 },
            CritSlot::Gyro => if t.gyro_hits == 0 { 0.2 } else { 0.6 },
            CritSlot::ExtendedFuelTank(first) if crate::mek_coverage_a::fuel_available(t, l, first) => {
                explosion(crate::mek_coverage_a::FUEL_BLAST)
            }
            CritSlot::Ammo(b) => {
                let b = t.ammo[b as usize];
                if b.destroyed { 0.0 } else { explosion(u32::from(b.shots) * b.wtype.ammo_explosion_dmg_per_shot()) }
            }
            CritSlot::Weapon(w) if t.weapon_ready(w as usize) => {
                let gun = &t.weapons[w as usize];
                let spec = gun.wtype.spec();
                let part = if guns > 0.0 { GUNS * gun.wtype.expected_damage_on_hit() / guns } else { 0.0 };
                let lost = if gun.wtype.is_autocannon() && !gun.ac_damaged { 0.5 } else { 1.0 };
                lost * part + if spec.explosive { explosion(2 * u32::from(t.slot_width(spec.crit_slots))) } else { 0.0 }
            }
            CritSlot::Sensors => if t.sensor_hits == 0 { 0.05 } else { 0.3 },
            CritSlot::Hip => 0.1,
            CritSlot::UpperLeg | CritSlot::LowerLeg | CritSlot::Foot => 0.04,
            CritSlot::Shoulder | CritSlot::JumpJet | CritSlot::LifeSupport => 0.02,
            _ => 0.01,
        };
    }
    sum.min(slots) / slots.max(1.0)
}

impl Worth {
    pub(crate) fn new(t: &Mech, arc: Arc, choice: Choice) -> Worth {
        Self::on(t, arc, choice, crate::aiming::shares(arc), true)
    }

    /// With other shares of the locations; `chance` if the table has a 2 that rolls for critical hits.
    fn on(t: &Mech, arc: Arc, choice: Choice, shares: [f32; 8], chance: bool) -> Worth {
        let scale = if let Choice::Counted(s) = choice { s } else { 1.0 };
        let all = (scale * (t.total_armor() + t.internal.iter().map(|&x| u32::from(x)).sum::<u32>()) as f32).max(1.0);
        let mut w = Worth {
            flat: if let Choice::Flat(r) = choice { Some(r) } else { None },
            all, places: Default::default(), legs: if t.is_quad() { crate::quad6::leg_hit_frac(t, arc) } else { shares[LOC_LL] + shares[LOC_RL] }, tac: 0.0, injury: 0.0,
        };
        if w.flat.is_none() && !t.torso_cockpit() {
            // The next injury: it kills at six, and may knock the MechWarrior out.
            let hits = t.pilot_hits.min(5);
            let out = if t.pilot_unconscious { 0.0 } else { OUT * (1.0 - prob_2d6(i32::from(consciousness_tn(hits + 1)))) };
            w.injury = all * if hits == 5 { 1.0 } else { out + 1.0 / f32::from(6 - hits).powi(2) };
        }
        let inward = |l: usize| {
            let mut at = Some(l);
            while at.is_some_and(|l| t.internal[l] == 0) {
                at = at.and_then(inward_location);
            }
            at
        };
        for l in 0..8 {
            w.places[l].leg = t.is_leg(l);
            let Some(at) = inward(l) else { continue };
            w.places[at].share += shares[l];
        }
        for (l, p) in w.places.iter_mut().enumerate().filter(|(l, _)| t.internal[*l] > 0) {
            p.armor = t.armor[match l {
                LOC_CT if arc == Arc::Rear => ARMOR_CTR,
                LOC_LT if arc == Arc::Rear => ARMOR_LTR,
                LOC_RT if arc == Arc::Rear => ARMOR_RTR,
                _ => l,
            }];
            p.left = p.armor + crate::struct6::structure_points(t, l) as u8;
            p.lethal = lethal(t, l);
            if w.flat.is_none() {
                // On a 12 a limb is blown off.
                let limb = match l {
                    LOC_CT | LOC_LT | LOC_RT | LOC_HD => 0.0,
                    // Reinforced structure: no 12 is reached.
                    _ if crate::struct6::check_mod(t) != 0 => 0.0,
                    _ if t.is_leg(l) => LEG / 36.0,
                    _ => GUNS * crate::aiming::part(t, l) / 36.0,
                };
                p.roll = all * (hits_per_roll(t) * critical(t, l, all, w.injury) + limb);
            }
        }
        let lucky = match arc { Arc::Left => LOC_LT, Arc::Right => LOC_RT, _ => LOC_CT };
        w.tac = if chance { inward(lucky).map_or(0.0, |l| w.places[l].roll) } else { 0.0 };
        w
    }

    /// One attack with `wtype` that hits.
    pub(crate) fn of(&self, wtype: WeaponType, cover: bool) -> f32 {
        let spec = wtype.spec();
        // Groups of a cluster hit, all counted as full ones, or a single hit.
        let clusters = spec.cluster_rack > 0;
        let points = if clusters { spec.cluster_group.min(spec.cluster_rack * spec.damage) } else { spec.damage };
        let hits = if clusters { wtype.expected_damage_on_hit() / f32::from(points) } else { 1.0 };
        self.hit(points, hits, clusters, cover)
    }

    fn hit(&self, points: u8, hits: f32, clusters: bool, cover: bool) -> f32 {
        let lands = if cover { 1.0 - self.legs } else { 1.0 };
        let mut sum = hits * f32::from(points) * lands;
        // Behind cover the shares of the legs count as nothing; a destroyed leg's go with them.
        let places = self.places.iter().enumerate().filter(|(_, p)| !(cover && p.leg));
        if let Some(roll) = self.flat {
            let open: f32 = places.filter(|(_, p)| p.armor < points).map(|(_, p)| p.share).sum();
            return sum + hits * roll * (open + 2.0 / 36.0);
        }
        sum += hits / 36.0 * self.tac;
        for (l, p) in places {
            let mean = hits * p.share;
            let (rolls, gone) = if clusters {
                (beyond(mean, p.armor / points).0, beyond(mean, p.left.div_ceil(points)).1)
            } else {
                (if points > p.armor { mean } else { 0.0 }, if points >= p.left { mean } else { 0.0 })
            };
            if p.lethal && p.left > 0 {
                // Its loss counts as the whole target, not as a roll as well.
                sum += gone * (self.all - p.roll).max(0.0);
            }
            sum += rolls * p.roll;
            if l == LOC_HD {
                sum += mean * self.injury;
            }
        }
        sum
    }
}

/// Shares of the locations on the Punch or Kick Location Table (Core p.81), or a quad's (p.239).
fn physical_shares(t: &Mech, table: PhysTable, arc: Arc) -> [f32; 8] {
    if t.is_quad() {
        if table == PhysTable::Kick {
            return crate::wet6::kick_shares(t, arc);
        }
        // As `quad6::punch_location`.
        let row = match arc {
            Arc::Front => [LOC_RA, LOC_RT, LOC_CT, LOC_LT, LOC_LA, LOC_HD],
            Arc::Rear => [LOC_RL, LOC_RT, LOC_CT, LOC_LT, LOC_LL, LOC_HD],
            Arc::Left => [LOC_LT, LOC_LT, LOC_CT, LOC_LA, LOC_LL, LOC_HD],
            Arc::Right => [LOC_RT, LOC_RT, LOC_CT, LOC_RA, LOC_RL, LOC_HD],
        };
        let mut s = [0.0; 8];
        row.iter().for_each(|&l| s[l] += 1.0 / 6.0);
        return s;
    }
    let on: &[(usize, f32)] = match (table, arc) {
        (PhysTable::Kick, Arc::Left) => &[(LOC_LL, 6.0)],
        (PhysTable::Kick, Arc::Right) => &[(LOC_RL, 6.0)],
        (PhysTable::Kick, _) => &[(LOC_LL, 3.0), (LOC_RL, 3.0)],
        (_, Arc::Left) => &[(LOC_LT, 2.0), (LOC_CT, 1.0), (LOC_LA, 2.0), (LOC_HD, 1.0)],
        (_, Arc::Right) => &[(LOC_RT, 2.0), (LOC_CT, 1.0), (LOC_RA, 2.0), (LOC_HD, 1.0)],
        _ => &[(LOC_RA, 1.0), (LOC_RT, 1.0), (LOC_CT, 1.0), (LOC_LT, 1.0), (LOC_LA, 1.0), (LOC_HD, 1.0)],
    };
    let mut s = [0.0; 8];
    on.iter().for_each(|&(l, n)| s[l] = n / 6.0);
    s
}

/// What a hit of `points` is worth more on the called table than on the full one: heads and legs do not take damage alike.
pub(crate) fn called_table(board: &Board, a: &Mech, t: &Mech, table: PhysTable, points: u8) -> f32 {
    if table == PhysTable::Full {
        return 0.0;
    }
    let arc = crate::los::combat_arc(board, a, t);
    let worth = |w: Worth| w.hit(points, 1.0, false, false);
    worth(Worth::on(t, arc, crate::loads::COUNTED, physical_shares(t, table, arc), false)) - worth(Worth::new(t, arc, crate::loads::COUNTED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mech::COCKPIT_TORSO;

    #[test]
    fn pellets_beyond_the_armor() {
        assert_eq!(beyond(2.0, 0), (2.0, 1.0));
        let (more, chance) = beyond(1.0, 1);
        assert!((more - (-1.0f32).exp()).abs() < 1e-5 && (chance - 1.0 + (-1.0f32).exp()).abs() < 1e-5);
        assert_eq!(beyond(1.0, 30), (0.0, 0.0));
    }

    #[test]
    fn a_slug_of_twenty_takes_a_head_off() {
        let root = std::path::PathBuf::from(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
        let text = std::fs::read_to_string(root.join("3039u/Champion CHP-1N2.mtf")).unwrap();
        let mut t = crate::mtf::parse_mtf_str(&text, 0, 1).unwrap();
        t.armor[LOC_HD] = 9;
        let worth = |t: &Mech, w| Worth::new(t, Arc::Front, Choice::Counted(0.2)).of(w, false);
        let (big, small) = (worth(&t, WeaponType::LB20XSlug), worth(&t, WeaponType::LB10XSlug));
        t.cockpit = COCKPIT_TORSO;
        let all = Worth::new(&t, Arc::Front, Choice::Counted(0.2)).all;
        // 12 points take it off: 20 do, 10 do not.
        assert!(big - worth(&t, WeaponType::LB20XSlug) > 0.8 * all / 36.0);
        assert!(small - worth(&t, WeaponType::LB10XSlug) < 0.5 * all / 36.0);
    }
}
