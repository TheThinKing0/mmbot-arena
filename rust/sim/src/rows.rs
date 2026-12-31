//! Core pp.39 and 203. Forecast public initiative and compare the two seating arrangements.
use crate::{mech::Mech, rng::Rng};

pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BOT_ROWS").as_deref() == Ok("1"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Initiative {
    /// The host already chose the highest ordinary bonus. Keep penalties signed.
    pub base: [i32; 2],
    pub die: Option<[u8; 2]>,
}

impl Initiative {
    /// Advance exactly once after a resolved turn, never after an intermediate tie.
    pub fn after(&mut self, loser: usize) {
        if let Some(pips) = &mut self.die {
            pips[loser] = (pips[loser] + 1).min(6);
            pips[1 - loser] = 0;
        }
    }

    pub fn roll(&mut self, rng: &mut Rng) -> (u8, u8) {
        if *self == Self::default() {
            return crate::combat::roll_initiative(rng);
        }
        let bonus = [0, 1].map(|i| i64::from(self.base[i]) + i64::from(self.die.unwrap_or_default()[i]));
        loop {
            let [a, b] = bonus.map(|v| v + i64::from(rng.roll_2d6()));
            if a != b {
                let loser = u8::from(a > b);
                self.after(loser as usize);
                return (loser, 1 - loser);
            }
        }
    }
}

pub fn other_skills(m: &Mech) -> [u8; 2] {
    match m.x6().console_skill {
        [g, p] if g > 0 && p > 0 => [g - 1, p - 1],
        _ => [m.gunnery, m.piloting],
    }
}

pub fn exchange_skills(m: &mut Mech) {
    if m.x6().console_skill != [0, 0] {
        let backup = other_skills(m);
        m.x6_mut().console_skill = [m.gunnery + 1, m.piloting + 1];
        [m.gunnery, m.piloting] = backup;
    }
}

/// Expected successes out of 36 for a typical shot (+4) and a piloting roll (+1).
/// Discount both for the chance of losing the pilot on the next wound. The other
/// seat is protected against feedback. Equal forecasts do not request a transfer.
pub fn prefer_secondary(m: &Mech) -> bool {
    fn value([g, p]: [u8; 2], hits: u8) -> u32 {
        let ways = |tn: u8| -> u32 {
            (2u8..=12).filter(|&n| n >= tn).map(|n| 6 - u32::from(n.abs_diff(7))).sum()
        };
        let survives = if hits >= 5 { 0 } else { ways(crate::combat::consciousness_tn(hits + 1)) };
        (ways(g.saturating_add(4)) + ways(p.saturating_add(1))) * (36 + survives)
    }
    value(other_skills(m), m.crew2.hits) > value([m.gunnery, m.piloting], m.pilot_hits)
}

/// Core p.41, host 0099. Sufficient condition in an ordinary elimination game.
/// Never infer permanent immobility from heat, temporary injury or turns without fire.
pub fn deadlock(board: &crate::hex::Board, units: &[Mech]) -> bool {
    use crate::mech::{LOC_LL, LOC_RL, MeleeWeapon};
    units.len() == 2 && units[0].team != units[1].team && units.iter().all(|m| {
        m.alive && m.prone && !m.shutdown && !m.pilot_unconscious && !m.is_quad() && !m.is_tripod()
            && !m.is_superheavy() && m.internal[LOC_LL] == 0 && m.internal[LOC_RL] == 0
            && m.base_jump == 0 && m.active_jump_jets == 0 && m.num_ammo == 0 && m.num_weapons != 0
            && m.weapons[..m.num_weapons as usize].iter().all(|w| w.destroyed)
            && m.melee_weapon == [MeleeWeapon::None; 3] && !m.claw.contains(&true)
            && m.walk_on == 0 && board.in_bounds(m.pos) && !m.mid_move() && m.charge.is_none()
            && !m.pending_con_roll && !m.crew2.pending_con && m.weather == Default::default()
            && m.heat == 0 && m.engine_hits == 0 && m.outside_heat == 0 && m.x6_empty()
    }) && board.incoming.is_empty() && board.encounter.is_none() && board.bystanders.is_none()
        && !board.has_records() && board.hexes.iter().all(|h| *h == Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_prone_bipeds_need_permanent_loss_and_no_attack_left() {
        let mut b = crate::hex::Board::new_flat(10, 10);
        let mut pair = [0, 1].map(|i| {
            let mut m = Mech::from_template(i, i, 1);
            m.pos = crate::hex::Coord::new(i as i16, 0);
            m.active_jump_jets = 0;
            m.base_jump = 0;
            m.prone = true;
            m.num_ammo = 0;
            m.internal[crate::mech::LOC_LL] = 0;
            m.internal[crate::mech::LOC_RL] = 0;
            for w in &mut m.weapons { w.destroyed = true; }
            m
        });
        for distance in [1, 2, 8] {
            pair[1].pos.x = distance;
            assert!(deadlock(&b, &pair));
        }
        pair[1].weapons[0].destroyed = false;
        assert!(!deadlock(&b, &pair));
        pair[1].weapons[0].destroyed = true;
        pair[1].shutdown = true;
        assert!(!deadlock(&b, &pair));
        pair[1].shutdown = false;
        b.get_mut(pair[0].pos).fire = 1;
        assert!(!deadlock(&b, &pair));
    }

    #[test]
    fn cumulative_die_tie_cap_and_reversal() {
        let seed = (0..5000).find(|&s| {
            let mut r = Rng::new(s);
            r.roll_2d6() + 4 == r.roll_2d6() && r.roll_2d6() + 4 < r.roll_2d6()
        }).unwrap();
        let mut rng = Rng::new(seed);
        let mut init = Initiative { base: [3, 0], die: Some([1, 0]) };
        assert_eq!(init.roll(&mut rng), (0, 1));
        assert_eq!(init.die, Some([2, 0]));
        let mut plain = Rng::new(seed);
        for _ in 0..4 { plain.roll_2d6(); }
        assert_eq!(rng.next_u64(), plain.next_u64());
        for _ in 0..9 { init.after(0); }
        assert_eq!(init.die, Some([6, 0]));
        init.after(1);
        assert_eq!(init.die, Some([0, 1]));
        init.die = None;
        init.base = [-12, 0];
        assert_eq!(init.roll(&mut rng), (0, 1));
        assert_eq!(init.die, None);
    }

    #[test]
    fn skills_can_outweigh_injuries_and_follow_the_warrior() {
        let mut m = Mech::from_template(0, 0, 1);
        m.cockpit = crate::mech::COCKPIT_CONSOLE;
        m.crew2 = Default::default();
        m.gunnery = 4;
        m.piloting = 5;
        m.crew2.hits = 1;
        assert!(!prefer_secondary(&m));
        m.x6_mut().console_skill = [3, 4];
        assert!(prefer_secondary(&m));
        assert!(crate::equipment_rules::crew_hits(&mut m, 6, false, &mut Rng::new(1), false));
        assert_eq!((m.gunnery, m.piloting, m.pilot_hits), (2, 3, 1));
        assert_eq!(other_skills(&m), [4, 5]);
    }
}
