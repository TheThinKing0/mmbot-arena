//! Core pp.236-237, 240. Only the design reader opts a unit into these rules.
use crate::los::Arc;
use crate::mech::*;
use crate::rng::Rng;

pub const CL: usize = 8; // location, never an index in the legacy armour array
pub const TRIPOD: u8 = 2;
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::mek_groups::on("BOT_BIG_MEKS"))
}

impl Mech {
    pub fn is_superheavy(&self) -> bool {
        self.tonnage > 100 && self.x6().big_version == 1
    }
    pub fn is_tripod(&self) -> bool {
        self.x6().entity_kind == TRIPOD
    }
    pub fn height_levels(&self) -> u8 {
        2 + u8::from(self.is_superheavy()) - u8::from(self.prone)
    }
    pub fn shelter(&self, hex: crate::hex::Hex) -> u8 {
        if self.is_superheavy() && hex.low {
            hex.haze
        } else {
            hex.shelter(self.prone)
        }
    }
    pub fn water_cover(&self, depth: u8) -> bool {
        !self.prone && depth + 1 == self.height_levels()
    }
    pub fn slot_width(&self, normal: u8) -> u8 {
        if self.is_superheavy() {
            normal.div_ceil(2)
        } else {
            normal
        }
    }
    pub fn engine_limit(&self) -> u8 {
        if self.is_superheavy() && self.engine_type == EngineType::Compact {
            2
        } else {
            3
        }
    }
    /// Shared head and heat injuries only kill the crew when the last
    /// surviving member dies. Internal feedback hits just the pilot.
    pub fn shared_hits_to_death(&self) -> u8 {
        let hits = if self.is_tripod() {
            self.x6().crew_hits[..if self.is_superheavy() { 3 } else { 2 }]
                .iter()
                .copied()
                .min()
                .unwrap_or(6)
        } else {
            self.pilot_hits
        };
        6u8.saturating_sub(hits)
    }

    pub fn feedback_kills(&self) -> bool {
        if !self.is_tripod() {
            return self.pilot_hits >= 5;
        }
        let x = self.x6();
        (0..3).all(|k| {
            seats(self) & (1 << k) == 0
                || x.crew_hits[k] >= 6 - u8::from(k == x.crew_pilot as usize)
        })
    }

    pub fn pilot_bonus(&self) -> i32 {
        if !self.is_tripod() {
            0
        } else if self.x6().crew_down & 1 == 0 {
            -1
        } else {
            2
        }
    }
    pub fn gunner(&self) -> bool {
        self.is_tripod() && self.x6().crew_down & 2 == 0
    }
    pub fn tech_bonus(&self) -> u8 {
        if self.is_tripod() && self.is_superheavy() && self.x6().crew_down & 4 == 0 {
            2
        } else {
            0
        }
    }
    pub fn physical_mod(&self, target: &Self) -> i32 {
        self.pilot_bonus() + i32::from(self.is_superheavy()) - i32::from(target.is_superheavy())
    }
    pub fn center_damage(&self) -> crate::quad6::Leg {
        let mask = self.x6().center_leg[3];
        crate::quad6::Leg {
            hip: mask & 1 != 0,
            actuators: (mask & 6).count_ones() as u8,
            foot: mask & 8 != 0,
        }
    }
    pub fn tripod_stable(&self) -> bool {
        self.is_tripod() && crate::quad6::legs_lost(self) == 0
    }
    pub fn tripod_props(&self) -> bool {
        self.tripod_stable() && !self.center_damage().hip && !self.leg_hip_hit.contains(&true)
    }
    pub fn twist_limit(&self, twist: i8) -> i8 {
        if self.is_tripod() {
            twist.clamp(-2, 3)
        } else {
            twist.clamp(-1, 1)
        }
    }
    pub fn physical_twists(&self) -> &'static [i8] {
        if self.is_tripod() {
            &[0, -1, 1, -2, 2, 3]
        } else {
            &[0, -1, 1]
        }
    }
    pub fn turn_cost(&self, delta: i8) -> u8 {
        // Core p.98 caps the turn at one hexside even on a tripod.
        if self.tripod_stable() && !self.has_destroyed_gyro() && delta != 0 {
            1
        } else {
            delta.unsigned_abs()
        }
    }
    pub fn turns_available(&self, mp: usize) -> &'static [i8] {
        if mp < 12 && self.tripod_stable() {
            &[-1, 1, -2, 2, 3]
        } else {
            &[-1, 1]
        }
    }
}

pub fn leg(arc: Arc, die: u8) -> usize {
    match die as i8
        + match arc {
            Arc::Left => 1,
            Arc::Right => -1,
            _ => 0,
        } {
        0..=2 => LOC_RL,
        3..=4 => CL,
        _ => LOC_LL,
    }
}

/// Independent of the table that produced the original leg result.
pub fn reroll(m: &Mech, arc: Arc, loc: usize, rng: &mut Rng) -> usize {
    if m.is_tripod() && m.is_leg(loc) {
        leg(arc, rng.d6())
    } else {
        loc
    }
}

/// Different Levels, p.240. A same-level attack keeps its usual rule.
pub fn contact(
    prone: bool,
    delta: i32,
    kind: crate::combat::PhysicalKind,
) -> Option<crate::combat::PhysTable> {
    use crate::combat::{PhysTable as T, PhysicalKind::*};
    let punch = matches!(kind, PunchLeft | PunchRight | PunchBoth);
    let kick = matches!(kind, Kick | MuleKick);
    let weapon = matches!(kind, MeleeLeft | MeleeRight | Club);
    let normal = if punch {
        T::Punch
    } else if kick && !prone {
        T::Kick
    } else {
        T::Full
    };
    match (prone, delta) {
        (false, 1) if punch || weapon || kind == Charge => Some(T::Kick),
        (true, 1) if punch || weapon => Some(normal),
        (_, -1) if punch || weapon || kick || kind == Charge => Some(normal),
        (false, -2) if kick || weapon => Some(T::Punch),
        (false, -2) if kind == Charge => Some(T::Full),
        _ => Option::None,
    }
}

/// The supported sheets carry only the four actuators, filler and pods here.
/// Record the physical slot, including a spent pod. Overflow always enters CT.
pub(crate) fn center_hit(m: &mut Mech, damage: u32, floating: bool, rng: &mut Rng) -> u32 {
    let mut cl = m.x6().center_leg;
    let after = damage.saturating_sub(u32::from(cl[0]));
    cl[0] = u32::from(cl[0]).saturating_sub(damage) as u8;
    let overflow = after.saturating_sub(u32::from(cl[1]));
    if after > 0 && cl[1] > 0 {
        cl[1] = u32::from(cl[1]).saturating_sub(after) as u8;
        m.x6_mut().center_leg = cl;
        // No explosive slots here to check before a floating critical transfers (p.95).
        if !floating || overflow == 0 {
            center_check(m, 0, rng);
        }
        return overflow;
    }
    m.x6_mut().center_leg = cl;
    overflow
}

pub(crate) fn center_check(m: &mut Mech, modifier: i32, rng: &mut Rng) {
    let mut cl = m.x6().center_leg;
    let roll = i32::from(rng.roll_2d6()) + modifier;
    if roll >= 12 {
        cl[0] = 0;
        cl[1] = 0;
    }
    if cl[1] > 0 {
        for _ in 0..match roll {
            8 | 9 => 1,
            10 | 11 => 2,
            _ => 0,
        } {
            if cl[6] & !cl[3] == 0 {
                break;
            }
            loop {
                let bit = 1 << (rng.d6() - 1);
                if bit & cl[6] & !cl[3] != 0 {
                    cl[3] |= bit;
                    break;
                }
            }
        }
    }
    m.x6_mut().center_leg = cl;
}

pub fn seats(m: &Mech) -> u8 {
    if m.is_superheavy() {
        7
    } else {
        3
    }
}
pub fn sync(m: &mut Mech) {
    let x = *m.x6();
    let available = seats(m) & !x.crew_down;
    // MegaMek Crew.activeStatusChanged: default pilot, configured backup,
    // then the first conscious crew member. No change when nobody can take over.
    let pilot = if available == 0 {
        x.crew_pilot
    } else if available & 1 == 0 && x.backup_tech && available & 4 != 0 {
        2
    } else {
        available.trailing_zeros() as u8
    };
    if pilot != x.crew_pilot {
        m.x6_mut().crew_pilot = pilot;
    }
    m.pilot_hits = x.crew_hits[pilot as usize];
    m.pilot_unconscious = available == 0;
    m.pending_con_roll = x.crew_pending != 0;
    m.pilot_ko_this_round = x.crew_new_ko != 0;
    if (0..3).all(|k| seats(m) & (1 << k) == 0 || x.crew_hits[k] >= 6) {
        m.alive = false;
    }
}
pub(crate) fn consciousness(m: &mut Mech, wake: bool, rng: &mut Rng) {
    let mut x = m.x6_mut();
    let mut mask = if wake {
        x.crew_down & !x.crew_new_ko
    } else {
        x.crew_pending & !x.crew_down
    };
    if wake {
        x.crew_new_ko = 0;
    } else {
        x.crew_pending = 0;
    }
    while mask != 0 {
        let k = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        if x.crew_hits[k] >= 6 {
            continue;
        }
        let pass = rng.roll_2d6() >= crate::combat::consciousness_tn(x.crew_hits[k]);
        if wake && pass {
            x.crew_down &= !(1 << k);
        }
        if !wake && !pass {
            x.crew_down |= 1 << k;
            x.crew_new_ko |= 1 << k;
        }
    }
    drop(x);
    sync(m);
}
pub(crate) fn injury(m: &mut Mech, mask: u8, hits: u8, now: bool, rng: &mut Rng) {
    let mut x = m.x6_mut();
    for k in 0..3 {
        if mask & (1 << k) == 0 {
            continue;
        }
        x.crew_hits[k] = (x.crew_hits[k] + hits).min(6);
        if x.crew_hits[k] == 6 {
            x.crew_down |= 1 << k;
            x.crew_pending &= !(1 << k);
            x.crew_new_ko &= !(1 << k);
        } else if x.crew_down & (1 << k) == 0 {
            x.crew_pending |= 1 << k;
        }
    }
    drop(x);
    if now {
        consciousness(m, false, rng);
    } else {
        sync(m);
    }
}
pub(crate) fn fall(m: &mut Mech, tn: i32, forced: bool, now: bool, rng: &mut Rng) {
    let mut injured = 0;
    for k in 0..3 {
        // Core pp.117, 237. The only seatbelt modifier is height. A
        // dead or missing crewmember neither rolls nor takes another hit.
        if seats(m) & (1 << k) != 0
            && m.x6().crew_hits[k] < 6
            && (forced
                || tn > 12
                || m.x6().crew_down & (1 << k) != 0
                || i32::from(rng.roll_2d6()) < tn)
        {
            injured |= 1 << k;
        }
    }
    injury(m, injured, 1, now, rng);
}

/// Versioned 'big' row. Validate before publishing anything to the simulator.
pub fn read_state(m: &mut Mech, v: &[u64]) -> Result<(), &'static str> {
    if m.x6().big_version != 1 {
        return Err("unexpected chassis");
    }
    if !m.is_tripod() {
        return if v == [1] {
            Ok(())
        } else {
            Err("superheavy version")
        };
    }
    let (data, pilot, backup) = match v {
        [1, rest @ ..] if rest.len() == 11 => (rest, 0, 1),
        [2, rest @ .., pilot, backup]
            if rest.len() == 11
                && *pilot <= 2
                && matches!(*backup, 1 | 2)
                && (m.is_superheavy() || *pilot < 2 && *backup < 2) =>
        {
            (rest, *pilot as u8, *backup as u8)
        }
        _ => return Err("tripod version or width"),
    };
    let [armor, inside, mask, flooded, fired, p, g, t, down, pending, ko] = *data else {
        unreachable!()
    };
    let mut cl = m.x6().center_leg;
    if armor > u64::from(cl[2])
        || inside > u64::from(m.max_internal[LOC_LL])
        || mask > 63
        || flooded > 1
        || fired > 1
        || p > 6
        || g > 6
        || t > 6
        || !m.is_superheavy() && t != 0
        || (down | pending | ko) > u64::from(seats(m))
    {
        return Err("invalid tripod state");
    }
    let hits = [p as u8, g as u8, t as u8];
    if (0..3).any(|k| hits[k] == 6 && down & (1 << k) == 0) {
        return Err("active casualty");
    }
    cl[0] = armor as u8;
    cl[1] = inside as u8;
    cl[3] = mask as u8;
    cl[4] = flooded as u8;
    cl[5] = fired as u8;
    let mut x = m.x6_mut();
    x.center_leg = cl;
    x.crew_hits = hits;
    x.crew_down = down as u8;
    x.crew_pending = pending as u8;
    x.crew_new_ko = ko as u8;
    x.crew_pilot = pilot;
    x.backup_tech = backup == 2;
    drop(x);
    sync(m);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::{PhysTable as T, PhysicalKind as K};
    use crate::hex::{Board, Coord};
    fn tripod() -> Mech {
        let mut m = Mech::from_template(1, 1, 0);
        m.pos = Coord::new(3, 3);
        m.tonnage = 135;
        m.x6_mut().big_version = 1;
        m.x6_mut().entity_kind = TRIPOD;
        m.x6_mut().center_leg = [10, 4, 10, 0, 0, 0, 63];
        m
    }
    #[test]
    fn wire_round_trip() {
        let mut m = tripod();
        let row = [1, 10, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0];
        read_state(&mut m, &row).unwrap();
        assert_eq!(m.center_damage().actuators, 1);
        assert_eq!(m.psr_damage_mod(), -1);
        let snapshot = *m.x6();
        assert!(read_state(&mut m, &[1, 11, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
        assert_eq!(snapshot, *m.x6());
    }

    #[test]
    fn all_leg_faces() {
        for (arc, counts) in [
            (Arc::Left, [1, 2, 3]),
            (Arc::Right, [3, 2, 1]),
            (Arc::Front, [2, 2, 2]),
            (Arc::Rear, [2, 2, 2]),
        ] {
            assert_eq!(
                [LOC_RL, CL, LOC_LL].map(|l| (1..=6).filter(|&n| leg(arc, n) == l).count()),
                counts
            );
        }
    }
    #[test]
    fn cover_and_transfer() {
        let b = Board::new_flat(7, 7);
        let mut m = tripod();
        let mut rng = Rng::new(83);
        let ct = m.armor[LOC_CT];
        let rear = m.armor[ARMOR_CTR];
        crate::combat::apply_damage(&b, &mut m, CL, false, 16, false, true, false, &mut rng);
        assert_eq!(m.x6().center_leg[0], 10);
        crate::combat::apply_damage(&b, &mut m, CL, false, 16, false, false, false, &mut rng);
        assert_eq!(
            (
                m.armor[LOC_CT],
                m.armor[ARMOR_CTR],
                m.damage_taken_this_phase
            ),
            (ct - 2, rear, 16)
        );
        assert_eq!(m.effective_walk_mp(), 1);
        assert!(!crate::quad6::can_shift(&m));
        m.internal[LOC_LL] = 0;
        assert!(m.is_immobile());
    }
    #[test]
    fn heights_and_water() {
        let mut b = Board::new_flat(7, 7);
        let mut a = Mech::from_template(0, 0, 0);
        let mut t = tripod();
        a.pos = Coord::new(3, 0);
        for prone in [false, true] {
            t.prone = prone;
            assert_eq!(t.height_levels(), if prone { 2 } else { 3 });
            for depth in 0..=3 {
                b.get_mut(t.pos).water = depth;
                assert_eq!(
                    crate::los::combat_los(&b, &a, &t).partial_cover,
                    !prone && depth == 2
                );
                assert_eq!(
                    crate::combat::is_location_submerged(&b, &t, LOC_CT),
                    depth >= t.height_levels()
                );
            }
        }
        b.get_mut(t.pos).water = 0;
        b.get_mut(t.pos).woods = 1;
        b.get_mut(t.pos).low = true;
        assert_eq!(crate::los::combat_los(&b, &a, &t).modifier, 0);
        b.get_mut(t.pos).low = false;
        assert_eq!(crate::los::combat_los(&b, &a, &t).modifier, 1);
        t.prone = false;
        for n in 1..=3 {
            b.get_mut(Coord::new(3, 2)).elevation = n;
            let los = crate::los::fire_los(&b, &a, &t);
            assert_eq!((los.has_los, los.partial_cover), (n < 3, n == 2));
        }
    }
    #[test]
    fn superheavy_passage_is_separate_from_ending_in_the_hex() {
        use crate::movement::{prepare_occupancy, MoveScratch};
        let b = Board::new_flat(7, 7);
        let mut scratch = MoveScratch::new(49);
        for (moving, resident, enemy, barred) in [
            (55, 55, false, false), (55, 135, false, true), (135, 55, false, true),
            (55, 135, true, true), (135, 135, true, true),
        ] {
            let mut a = tripod();
            a.tonnage = moving;
            let mut t = tripod();
            t.id = 2;
            t.team = if enemy { 0 } else { a.team };
            t.tonnage = resident;
            t.shutdown = true;
            t.pos = a.pos.neighbor(0);
            let h = b.index(t.pos);
            prepare_occupancy(&b, &[a, t], 0, &mut scratch);
            assert!(scratch.occupied_any[h]);
            assert_eq!(scratch.occupied_enemy[h], barred);
        }
    }
    #[test]
    fn passage_uses_one_level_per_resident() {
        use crate::bld6::{BRIDGE, DECK, HEAVY, INSIDE, ROOF, UNDER};
        use crate::movement::{prepare_occupancy, MoveScratch};
        use crate::x6::Bld;
        let mut a = tripod();
        let at = a.pos.neighbor(0);
        let mut b = Board::new_flat(7,7);
        let mut scratch = MoveScratch::new(49);
        let k = b.index(at);
        for (kind,levels,upper,lower,overlap) in [
            (BRIDGE,2,DECK,UNDER,false), (BRIDGE,3,DECK,UNDER,false),
            (0,2,ROOF,INSIDE,true), (0,3,ROOF,INSIDE,false),
        ] {
            *b.bld_mut(at) = Bld { class: HEAVY, kind, levels, deck: levels, ..Default::default() };
            let mut above = tripod();
            above.id = 2;
            above.pos = at;
            above.x6_mut().stand = upper;
            above.shutdown = true;
            above.team = 0;
            let mut below = above;
            below.id = 3;
            below.tonnage = 55;
            below.x6_mut().stand = lower;
            for residents in [[a,above,below],[a,below,above]] {
                prepare_occupancy(&b,&residents,0,&mut scratch);
                assert!(scratch.upper_enemy[k] && scratch.occupied_any[k]);
                assert_eq!(scratch.occupied_enemy[k],overlap);
            }
            above.team = a.team;
            above.tonnage = 55;
            prepare_occupancy(&b,&[a,above],0,&mut scratch);
            assert_eq!(scratch.occupied_any[k],overlap);
            assert_eq!(scratch.occupied_enemy[k],overlap);
            a.tonnage = 55;
            prepare_occupancy(&b,&[a,above],0,&mut scratch);
            assert!(!scratch.occupied_enemy[k]);
            a.tonnage = 135;
        }
    }

    #[test]
    fn destroyed_gyro_limits_prone_tripod_to_one_hexside() {
        use crate::move_window::{window_menu, MoveWindow, NO_DIR};
        let b = Board::new_flat(1, 3);
        let mut m = tripod();
        m.tonnage = 75;
        m.base_walk = 4;
        m.pos = Coord::new(0, 2);
        m.facing = 0;
        m.gyro_hits = 2;
        m.prone = true;
        m.move_mode = MoveMode::Run;
        m.mwin = Some(MoveWindow { paid: 2, backward: false, entered: NO_DIR });
        let mut moves = vec![];
        window_menu(&b, &[m], 0, &mut Default::default(), &mut moves);
        assert!(moves.iter().any(|c| c.facing == 1 && c.mp_spent == 3));
        assert!(moves.iter().all(|c| matches!(c.facing, 0 | 1 | 5)));
    }

    #[test]
    fn turns_and_costs() {
        use crate::movement::*;
        let mut b = Board::new_flat(7, 7);
        let mut a = tripod();
        a.facing = 0;
        a.base_walk = 2;
        let dest = a.pos.neighbor(3);
        b.get_mut(dest).woods = 1;
        assert_eq!(plain_step(b.get(a.pos), b.get(dest), 2, &a), Some(1));
        let mut moves = vec![];
        enumerate_moves(&b, &[a], 0, &mut MoveScratch::new(49), &mut moves);
        let mv = moves
            .iter()
            .find(|x| x.dest == dest && x.facing == 3 && x.mp_spent == 2)
            .unwrap();
        assert_eq!(
            mv.run_path.entries(a.pos, 0, false).collect::<Vec<_>>(),
            [(dest, 3)]
        );
        assert_eq!(mv.run_path.end_facing(0), 3);
        assert_eq!(crate::quad6::shifts(&a).len(), 4);
    }
    #[test]
    fn floating_leg_checks_respect_cover_and_do_not_reach_the_rear_torso() {
        let mut b = Board::new_flat(7, 7);
        b.floating_crits = true;
        let mut rng = Rng::new(49);
        let mut unit = tripod();
        let mut center = false;
        for _ in 0..12000 {
            let (at, _, tac) =
                crate::combat::roll_on_with_cover(&b, &unit, Arc::Front, true, &mut rng);
            assert!(!tac || !unit.is_leg(at));
            let (at, _, tac) =
                crate::combat::roll_on_with_cover(&b, &unit, Arc::Front, false, &mut rng);
            center |= tac && at == CL;
        }
        assert!(center);
        let seed = (1..1000)
            .find(|&seed| Rng::new(seed).roll_2d6() == 12)
            .unwrap();
        let ct = unit.armor[ARMOR_CTR];
        crate::combat::apply_damage(
            &b,
            &mut unit,
            CL,
            true,
            1,
            true,
            false,
            false,
            &mut Rng::new(seed),
        );
        assert_eq!(&unit.x6().center_leg[..2], &[0, 0]);
        assert_eq!(unit.armor[ARMOR_CTR], ct);
        crate::combat::apply_damage(&b, &mut unit, CL, true, 1, false, false, false, &mut rng);
        assert_eq!(unit.armor[ARMOR_CTR], ct - 1);
    }

    #[test]
    fn shared_damage_and_pilot_only_feedback() {
        let mut m = tripod();
        let mut rng = Rng::new(17);
        let b = Board::new_flat(7, 7);
        crate::combat::apply_damage(&b, &mut m, LOC_HD, false, 1, false, false, false, &mut rng);
        assert_eq!(m.x6().crew_hits, [1; 3]);
        assert_eq!(m.x6().crew_pending, 7);
        // An unconscious pilot and a technical officer assigned as backup.
        read_state(&mut m, &[2, 10, 4, 0, 0, 0, 1, 1, 1, 1, 0, 0, 2, 2]).unwrap();
        crate::combat::apply_internal_explosion(&b, &mut m, LOC_LT, 1, false, &mut rng);
        assert_eq!(m.x6().crew_hits, [1, 1, 2]);
        assert_eq!(m.pilot_hits, 2);
        assert_eq!(m.x6().crew_pending, 4);
        assert_eq!(m.shared_hits_to_death(), 5);
        assert!(!m.feedback_kills());
        injury(&mut m, 4, 4, false, &mut rng);
        assert!(m.alive);
        assert_eq!(m.x6().crew_pilot, 1);
        assert_eq!(m.pilot_hits, 1);
        assert_eq!(m.tech_bonus(), 0);
    }

    #[test]
    fn falls_use_only_height_and_recover_separately() {
        for seed in 1..=128 {
            let mut m = tripod();
            let mut actual = Rng::new(seed);
            let mut dice = Rng::new(seed);
            let expected = [0, 1, 2].map(|_| u8::from(dice.roll_2d6() < 6));
            fall(&mut m, 6, false, false, &mut actual);
            assert_eq!(m.x6().crew_hits, expected);
            assert_eq!(actual.next_u64(), dice.next_u64());
        }
        let mut m = tripod();
        read_state(&mut m, &[2, 10, 4, 0, 0, 0, 0, 0, 6, 7, 0, 1, 1, 1]).unwrap();
        let mut rng = Rng::new(1);
        crate::combat::recover_end_pilots(
            std::slice::from_mut(&mut m),
            crate::equipment_switches::EquipmentSwitches::NONE,
            &mut rng,
        );
        // Old KO wakes on a 2+, dead seat stays dead, this round's KO must wait.
        assert_eq!(m.x6().crew_down, 5);
        assert_eq!(m.x6().crew_new_ko, 0);
        assert_eq!(m.x6().crew_pilot, 1);
        fall(&mut m, 2, false, false, &mut rng);
        assert_eq!(m.x6().crew_hits, [1, 0, 6]);
    }

    #[test]
    fn heat_saves_and_spotting_follow_the_technical_officer() {
        use crate::heat_worth::{explosion_for, shutdown_for};
        let mut m = tripod();
        assert!(crate::equipment_rules::console_active(&m));
        assert_eq!(shutdown_for(&m, 14), 0.0);
        assert_eq!(shutdown_for(&m, 30), 1.0);
        assert_eq!(explosion_for(&m, 19), 0.0);
        m.x6_mut().crew_down = 4;
        assert!(!crate::equipment_rules::console_active(&m));
        assert_eq!(shutdown_for(&m, 14), crate::heat_worth::shutdown_chance(14));
        assert_eq!(
            explosion_for(&m, 19),
            crate::heat_worth::explosion_chance(19)
        );
    }

    #[test]
    fn paired_slot_is_spent_once() {
        let Some(root) = std::env::var_os("BOT_TEST_MEKS") else {
            return;
        };
        if !enabled() {
            return;
        }
        let file = std::path::Path::new(&root).join("3145/Republic/Ares ARS-V1 Zeus.mtf");
        let text = std::fs::read_to_string(file).unwrap();
        for shots in [1, 2, 30] {
            let mut m = crate::unit_file::parse(&text, 0, 0).unwrap();
            let CritSlot::Ammo(idx) = m.crits[LOC_RA][7] else {
                panic!("paired slot")
            };
            assert_eq!(m.ammo[idx as usize].shots, 30);
            for bin in &mut m.ammo {
                bin.shots = 0;
            }
            m.ammo[idx as usize].shots = shots;
            assert_eq!(crate::combat::heat_explosion_bin(&m), Some(idx as usize));
            let mut rng = Rng::new(4);
            let b = Board::new_flat(7, 7);
            crate::combat::apply_single_crit(&b, &mut m, LOC_RA, 7, false, &mut rng);
            assert_eq!(m.x6().crew_hits, [1, 0, 0]);
            assert!(m.crit_hit[LOC_RA][7] && m.ammo[idx as usize].destroyed);
            assert_eq!(m.ammo[idx as usize].shots, 0);
            assert_eq!(m.internal[LOC_RA], m.max_internal[LOC_RA] - 1);
            assert_eq!(crate::combat::heat_explosion_bin(&m), None);
        }
    }

    #[test]
    fn positions_and_crew() {
        let mut m = tripod();
        let mut rng = Rng::new(123);
        assert_eq!(
            (m.psr_damage_mod(), m.tech_bonus(), m.gunner()),
            (-2, 2, true)
        );
        injury(&mut m, 1, 6, false, &mut rng);
        assert!(m.alive && !m.pilot_unconscious && m.gunner());
        assert_eq!(m.psr_damage_mod(), 1);
        injury(&mut m, 2, 6, false, &mut rng);
        assert!(m.alive && !m.gunner());
        injury(&mut m, 4, 6, false, &mut rng);
        assert!(!m.alive);
    }
    #[test]
    fn different_levels() {
        assert!(matches!(contact(false, 1, K::Charge), Some(T::Kick)));
        assert!(matches!(contact(false, -1, K::Kick), Some(T::Kick)));
        assert!(matches!(contact(false, -2, K::Kick), Some(T::Punch)));
        assert!(matches!(contact(false, -2, K::Charge), Some(T::Full)));
        assert!(contact(false, -2, K::PunchLeft).is_none());
        assert!(contact(true, 1, K::Charge).is_none());
        assert!(matches!(contact(true, -1, K::Charge), Some(T::Full)));
        assert!(contact(true, -2, K::Club).is_none());
    }
    #[test]
    fn compact_engine() {
        let mut m = tripod();
        m.engine_type = EngineType::Compact;
        m.record_engine_damage(LOC_CT, false);
        assert!(m.alive);
        m.record_engine_damage(LOC_CT, false);
        assert!(!m.alive);
    }
    #[test]
    fn roster() {
        let Some(root) = std::env::var_os("BOT_TEST_MEKS") else {
            return;
        };
        let mut admitted = 0;
        for file in [
            "Dominions Divided (April)/Ares ARS-V1E Apollo.mtf",
            "3145/Republic/Ares ARS-V1 Aphrodite.mtf",
            "3145/Republic/Ares ARS-V1 Hades.mtf",
            "3145/Republic/Ares ARS-V1 Hephaestus.mtf",
            "3145/Republic/Ares ARS-V1 Hera.mtf",
            "3145/Republic/Ares ARS-V1 Zeus.mtf",
            "3145/Republic/Poseidon PSD-V2.mtf",
            "XTRs/RISC/'Battle Tripod' R_H3L-2X.mtf",
            "XTRs/RISC/'Harvester Tripod' R_H3L-3X.mtf",
            "XTRs/RISC/'Scout Tripod' R_H3L-1X.mtf",
            "XTRs/Republic III/Triskelion TRK-4V.mtf",
            "Jihad Final Reckoning/OMEGA SHP-4X.mtf",
            "3145/NTNU RS/NTNU/Omega SHP-5R.mtf",
            "XTRs/Republic II/Orca OC-1X.mtf",
        ] {
            let text = std::fs::read_to_string(std::path::Path::new(&root).join(file)).unwrap();
            let read = crate::mtf::parse_mtf_str(&text, 0, 0);
            // The Orca carries a Sniper cannon.
            if !enabled() || file.contains("Orca") && !crate::area6::enabled() {
                assert!(read.is_err(), "{file} should be refused");
                continue;
            }
            let m = read.unwrap_or_else(|e| panic!("{file} {e:?}"));
            assert!(
                crate::unit_file::unrecorded(&text, &m, crate::unit_file::active_admission()).is_empty(),
                "{file}"
            );
            assert_eq!(m.is_tripod(), !file.to_lowercase().contains("omega") && !file.contains("Orca"));
            assert_eq!(m.is_superheavy(), m.tonnage > 100);
            if file.contains("Zeus") {
                assert_eq!(m.num_weapons, 15);
                assert_eq!(m.num_ammo, 4);
                assert_eq!(m.x6().center_leg, [56, 28, 56, 0, 0, 0, 63]);
                assert_eq!(
                    m.total_armor(),
                    m.armor.iter().map(|&x| u32::from(x)).sum::<u32>() + 56
                );
            }
            admitted += 1;
        }
        assert_eq!(admitted, if enabled() { 13 + usize::from(crate::area6::enabled()) } else { 0 });
    }
}
