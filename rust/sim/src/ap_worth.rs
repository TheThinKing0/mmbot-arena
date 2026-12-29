//! What armour-piercing ammunition is worth beside its damage (Core p. 191): the critical check of a shell that damages
//! armour only, and the special armours that do not blunt it. For the bots' choice of fire and of ammunition.
use crate::armour6::{absorb, HitClass};
use crate::hex::Board;
use crate::mech::*;

/// Structure and guns of a middling Mek: the unit of `size`.
const TONS: f32 = 60.0;
const FIRE: f32 = 25.0;

/// On. `BOT_AP_CHECK=0` gives the choice of 0.1.4, for which these shells were standard ones.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BOT_AP_CHECK").as_deref() != Ok("0"))
}

/// How much a blow to the Mek as a whole matters: its weight and the fire it can still give, 1 for a middling one.
fn size(t: &Mech) -> f32 {
    let fire: f32 = (0..usize::from(t.num_weapons)).filter(|&w| t.weapon_ready(w)).map(|w| t.weapons[w].wtype.expected_damage_on_hit()).sum();
    0.5 * f32::from(t.tonnage) / TONS + 0.5 * fire / FIRE
}

/// Mean worth of one critical hit in `loc`, in points of damage, over the slots that can still be hit. `None`: none is left.
fn crit(t: &Mech, loc: usize, size: f32) -> Option<f32> {
    let (mut sum, mut n) = (0.0f32, 0.0f32);
    for k in 0..usize::from(t.crit_counts[loc]) {
        if t.crit_hit[loc][k] || t.crits[loc][k] == CritSlot::Empty {
            continue;
        }
        n += 1.0;
        sum += match t.crits[loc][k] {
            CritSlot::Cockpit => 30.0 * size,
            CritSlot::Engine | CritSlot::Gyro => 10.0 * size,
            CritSlot::Sensors | CritSlot::Hip | CritSlot::Shoulder => 4.0 * size,
            CritSlot::Weapon(w) => {
                let w = usize::from(w);
                if t.weapons[w].destroyed { 0.0 } else { t.weapons[w].wtype.expected_damage_on_hit() + blast(t, loc, crate::table6::blast(t, w), size) }
            }
            CritSlot::Ammo(b) => {
                let bin = &t.ammo[usize::from(b)];
                if bin.destroyed { 0.0 } else { blast(t, loc, u32::from(bin.shots) * crate::fire6::explosion_per_shot(bin), size) }
            }
            _ => 2.0,
        };
    }
    (n > 0.0).then(|| sum / n)
}

/// An explosion inside (Core pp. 96-97): 20 points at most, 10 with CASE, 1 with CASE II, and the location where it breaks.
fn blast(t: &Mech, loc: usize, points: u32, size: f32) -> f32 {
    let points = points.min(if t.has_case_ii[loc] { 1 } else if t.has_case[loc] { 10 } else { 20 });
    points as f32 + if points > 0 && points >= u32::from(t.internal[loc]) { crate::melee6::loss_worth(t, loc) * size } else { 0.0 }
}

/// Chances in 36 of a total of `least` or more on two dice.
fn at_least(least: i32) -> f32 {
    (least.max(2)..=12).map(|n| (6 - (n - 7).abs()) as f32).sum::<f32>() / 36.0
}

/// Worth of the check of one shell of `points` with modifier `ap`, in points of damage. Nothing where the armour is gone or
/// does not hold the shell, for the ordinary check follows there with any ammunition; nothing on armour that stops it.
pub fn check(board: &Board, a: &Mech, t: &Mech, ap: i32, points: u32) -> f32 {
    if ap == 0 || crate::munition6::stops_ap(t) {
        return 0.0;
    }
    let arc = crate::los::combat_arc(board, a, t);
    let rear = arc == crate::los::Arc::Rear;
    let modifier = ap + crate::struct6::check_mod(t);
    let size = size(t);
    let hit = HitClass { ap: ap as i8, ..HitClass::weapon(WeaponType::AC10) };
    let mut sum = 0.0;
    for (at, share) in crate::aiming::shares(arc).into_iter().enumerate() {
        let mut loc = at;
        while t.structure_at(loc) == 0 {
            match inward_location(loc) {
                Some(next) => loc = next,
                None => break,
            }
        }
        let (armor, kind) = crate::armour6::struck(t, loc, rear);
        if t.structure_at(loc) == 0 || !crate::armour6::ap_check(t, loc, rear) || absorb(kind, hit, u32::from(armor), false, points).1 > 0 {
            continue;
        }
        let limb = matches!(loc, LOC_HD | LOC_LA | LOC_RA | LOC_LL | LOC_RL);
        let off = at_least(12 - modifier);
        // A location without a slot to hit passes the critical hit inward.
        let mut struck = Some(loc);
        let mut one = None;
        while let (None, Some(l)) = (one, struck) {
            one = crit(t, l, size);
            struck = inward_location(l);
        }
        let hits = at_least(8 - modifier) + at_least(10 - modifier) + if limb { -2.0 * off } else { off };
        sum += share * (hits * one.unwrap_or(0.0) + if limb { off * crate::melee6::loss_worth(t, loc) * size } else { 0.0 });
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::x6::{ARMOR_KIND_BALLISTIC_REINFORCED, ARMOR_KIND_HARDENED};
    use crate::hex::Coord;
    use crate::combat::{AIM_NONE, BIN_AUTO, WeaponDeclaration};

    const GUN: WeaponType = WeaponType::AC10;

    fn mek(team: u8, tons: u8, y: i16) -> Mech {
        let mut m = Mech::new_empty(team, team, 255, "AP", tons, 1000, false, EngineType::Standard, false, 4, 0, 20,
            [9, 30, 24, 24, 20, 20, 24, 24, 10, 8, 8], [true; 2], [true; 2]);
        (m.pos, m.facing) = (Coord::new(4, y), 3 * team);
        for (loc, slots) in [(LOC_CT, &[CritSlot::Engine, CritSlot::Gyro, CritSlot::Engine, CritSlot::Gyro][..]), (LOC_HD, &[CritSlot::Cockpit, CritSlot::Sensors]),
            (LOC_LA, &[CritSlot::Shoulder, CritSlot::UpperArm]), (LOC_RA, &[CritSlot::Shoulder, CritSlot::UpperArm]),
            (LOC_LL, &[CritSlot::Hip, CritSlot::Foot]), (LOC_RL, &[CritSlot::Hip, CritSlot::Foot])] {
            m.crits[loc][..slots.len()].copy_from_slice(slots);
            m.crit_counts[loc] = slots.len() as u8;
        }
        m
    }
    fn shooter(first: Munition, second: Munition) -> Mech {
        let mut m = mek(0, 60, 12);
        m.add_weapon(GUN, LOC_RT, false).unwrap();
        for (i, kind) in [first, second].into_iter().enumerate() {
            m.add_ammo(GUN, LOC_RA, 1);
            m.ammo[i].munition = kind;
        }
        m
    }
    fn chosen(first: Munition, second: Munition, target: Mech) -> Munition {
        let ms = [shooter(first, second), target];
        let mut d = WeaponDeclaration { target_idx: 1, weapon_mask: 1, ..WeaponDeclaration::hold(0) };
        assert_eq!((d.bin[0], d.aim[0]), (BIN_AUTO, AIM_NONE));
        crate::munition6::plan_loads(&Board::new_flat(12, 20), &ms, &mut d);
        crate::fire6::munition(&ms[0], 0, d.bin[0])
    }
    fn worth(t: &Mech) -> f32 {
        check(&Board::new_flat(12, 20), &shooter(Munition::ArmorPiercing, Munition::Standard), t, -1, 10)
    }

    #[test]
    fn the_shell_is_chosen_where_its_check_can_come() {
        use Munition::{ArmorPiercing as Ap, Standard as Plain};
        if !on() { return; }
        let whole = mek(1, 60, 6);
        for order in [(Ap, Plain), (Plain, Ap)] {
            assert_eq!(chosen(order.0, order.1, whole), Ap);
        }
        // Without armour the ordinary check comes with either shell: a tie, and the first bin serves.
        let mut bare = whole;
        bare.armor = [0; 11];
        assert_eq!(worth(&bare), 0.0);
        assert_eq!(chosen(Plain, Ap, bare), Plain);
        // Armour too thin to hold the shell makes no check either.
        let mut thin = whole;
        thin.armor = [9; 11];
        assert_eq!(worth(&thin), 0.0);
        thin.armor = [10; 11];
        assert!(worth(&thin) > 0.0);
    }

    #[test]
    fn hard_armours_stop_the_check_and_not_the_damage() {
        use Munition::{ArmorPiercing as Ap, Standard as Plain};
        if !on() { return; }
        for kind in [ARMOR_KIND_HARDENED, ARMOR_KIND_BALLISTIC_REINFORCED] {
            let mut t = mek(1, 60, 6);
            t.x6_mut().armor_kind = kind;
            assert_eq!(worth(&t), 0.0);
            assert_eq!(chosen(Plain, Ap, t), Ap, "armour {kind}");
        }
    }

    #[test]
    fn a_dangerous_mek_is_worth_more_than_a_stripped_one() {
        let small = mek(1, 25, 6);
        let big = mek(1, 100, 6);
        assert!(worth(&big) > 1.2 * worth(&small));
        let mut armed = big;
        armed.add_weapon(WeaponType::AC20, LOC_RT, false).unwrap();
        armed.add_ammo(WeaponType::AC20, LOC_RT, 2);
        assert!(worth(&armed) > 1.2 * worth(&big));
        let mut spent = armed;
        for b in &mut spent.ammo { b.shots = 0; }
        assert!(worth(&spent) < worth(&armed), "live rounds");
        let mut cased = armed;
        cased.has_case_ii = [true; 8];
        assert!(worth(&cased) < worth(&armed), "CASE II");
        let mut stripped = armed;
        for (loc, n) in stripped.crit_counts.into_iter().enumerate() {
            for k in 0..usize::from(n) { stripped.crit_hit[loc][k] = true; }
        }
        assert!(worth(&stripped) < 0.2 * worth(&armed), "nothing left to hit");
        // The better the modifier the more it is worth: AC/2 -3, AC/5 -2, AC/10 -1.
        let b = Board::new_flat(12, 20);
        let of = |ap, points| check(&b, &shooter(Munition::ArmorPiercing, Munition::Standard), &armed, ap, points);
        assert!(of(-1, 10) > of(-2, 5) && of(-2, 5) > of(-3, 2) && of(-3, 2) > 0.0);
        eprintln!("worth of the check of an AC/10: 25 t {:.2}, 100 t {:.2}, armed {:.2}, spent {:.2}, stripped {:.2}", worth(&small), worth(&big), worth(&armed), worth(&spent), worth(&stripped));
    }
}
