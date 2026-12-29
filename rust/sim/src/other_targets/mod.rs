//! Full-sheet targets. Random choices are explicit so that server traces can be replayed.
use crate::unit::*;
use crate::unit_rules::Sight;

pub mod forecast;
pub mod resolve;
pub mod round;
pub mod weapons;
pub mod wire;

pub fn sight(surface: i32, pose: Pose) -> Sight {
    let base = surface + i32::from(pose.elevation);
    Sight {
        base,
        top: base + i32::from(pose.height),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Impact {
    pub index: u8,
    pub critical: bool,
    pub through_armor: bool,
    pub motive: bool,
    pub modifier: i8,
}

/// Normal table. Side is a Tank face (1 front, 2 right, 3 left, 4 rear), not a Mek arc.
pub fn vehicle_hit(air: bool, turrets: u8, side: u8, roll: u8, die: u8, effective: bool) -> Impact {
    let flank = matches!(side, 2 | 3);
    let index = match roll {
        3 | 10..=12 if air => 5,
        4 if air => {
            if turrets == 0 {
                5
            } else {
                6
            }
        }
        5 if flank => 1,
        5 if side == 4 && !air => 3,
        5 => 2,
        9 if flank => 4,
        9 if side == 4 && !air => 2,
        9 => 3,
        10..=12
            if turrets == 2
                && die
                    <= match side {
                        1 => 5,
                        4 => 1,
                        _ => 3,
                    } =>
        {
            6
        }
        10..=12 if turrets > 0 => 5,
        _ => side,
    };
    let motive = if air {
        index == 5
    } else {
        matches!(roll, 3..=5) || roll == 9 && !effective
    };
    Impact {
        index,
        critical: matches!(roll, 2 | 12) || roll == 8 && flank && !effective,
        through_armor: roll == 2,
        motive,
        modifier: if !motive || effective || air {
            0
        } else if flank {
            2
        } else if side == 4 {
            1
        } else {
            0
        },
    }
}

/// TWGameManager.vehicleMotiveDamage, including the different jump source adjustment.
pub fn grade(
    drive: Drive,
    side_mod: i8,
    effective: bool,
    jump: bool,
    armored: bool,
    roll: u8,
) -> u8 {
    let mut bonus = side_mod
        + match (drive, jump) {
            (Drive::Tracked, false) => 0,
            (Drive::Tracked, true) => 2,
            (Drive::Wheeled, false) => 2,
            (Drive::Wheeled, true) => 1,
            (Drive::Hover, false) => 3,
            (Drive::Hover, true) => -1,
        };
    if effective && !jump {
        bonus = (bonus - 1).max(0);
    }
    if armored {
        bonus -= 2;
    }
    match roll as i8 + bonus {
        ..=5 => 0,
        6..=7 => 1,
        8..=9 => 2,
        10..=11 => 3,
        _ => 4,
    }
}

pub fn movement_damage(m: &mut Motive, base: u16, level: u8) {
    let flag = match level {
        1 => &mut m.minor,
        2 => {
            m.mp_loss = m.mp_loss.saturating_add(1);
            &mut m.moderate
        }
        3 => {
            m.mp_loss += base.saturating_sub(m.mp_loss) / 2;
            &mut m.heavy
        }
        4 => {
            m.mp_loss = base;
            m.pending_immobilisation = true;
            return;
        }
        _ => return,
    };
    if !*flag {
        *flag = true;
        m.check_modifier += i16::from(level);
    }
}

pub fn suit(s: &Squad, die: u8) -> Option<u8> {
    let section = &s.suits.get(usize::from(die.checked_sub(1)?))?.section;
    (section.internal > 0 && !section.destroyed && !section.pending_destruction).then_some(die)
}

/// Compute.directBlowInfantryDamage, one attack, class after any shift.
/// The caller supplies the burst or missile dice sum (including MG array multiplicity).
pub fn infantry_damage(
    points: u32,
    class: i8,
    dice: u32,
    mechanised: bool,
    through_building: bool,
) -> u32 {
    let damage = match class {
        -2 => return points * 2,
        -1 => return points,
        0..=2 => points.div_ceil(10) + class as u32,
        3..=6 => points.div_ceil(5) + dice,
        7..=14 => {
            dice.div_ceil((if class == 7 { 2 } else { 1 }) * if through_building { 2 } else { 1 })
        }
        _ => return 0,
    };
    if !mechanised {
        damage
    } else if class < 7 {
        damage * 2
    } else {
        damage / 2
    }
}

pub fn losses(p: &Platoon, damage: u32, open: bool) -> u16 {
    let (num, den) = p.damage_divisor;
    (u64::from(damage) * if open { 2 } else { 1 } * u64::from(den))
        .div_ceil(u64::from(num))
        .min(p.men.into()) as u16
}

fn section_mut(b: &mut Body, loc: Location) -> Option<&mut Section> {
    use Location::*;
    match b {
        crate::unit::Body::BattleArmor(s) => {
            if let Suit(n @ 1..=6) = loc {
                Some(&mut s.suits.get_mut(n as usize - 1)?.section)
            } else {
                None
            }
        }
        crate::unit::Body::Vtol(_, f) if loc == Rotor => Some(&mut f.rotor),
        crate::unit::Body::Ground(_, v) | crate::unit::Body::Vtol(v, _) => Some(match loc {
            Front => &mut v.front,
            Right => &mut v.right,
            Left => &mut v.left,
            Rear => &mut v.rear,
            Turret => &mut v.turret.as_mut()?.section,
            Turret2 => &mut v.turret2.as_mut()?.section,
            _ => return None,
        }),
        _ => None,
    }
}

/// One damage group after weapon/armour adjustments. No Mek transfer. Return points applied.
/// Keep current shooting strength until the phase boundary, even on lethal suit hits.
pub fn damage(b: &mut Body, loc: Location, points: u32, physical: bool) -> Option<u32> {
    let section = section_mut(b, loc)?;
    if section.pending_destruction || section.destroyed || section.internal == 0 {
        return None;
    }
    let points = if loc == Location::Rotor && !physical {
        points.div_ceil(10)
    } else {
        points
    };
    let armor = points.min(section.armor.into());
    let structure = (points - armor).min(section.internal.into());
    section.armor -= armor as u16;
    section.internal -= structure as u16;
    section.pending_destruction = section.internal == 0;
    Some(armor + structure)
}

pub fn area_ba(s: &mut Squad, points: u32) -> u32 {
    let mut total = 0;
    for suit in &mut s.suits {
        let a = &mut suit.section;
        if a.internal == 0 || a.destroyed || a.pending_destruction {
            continue;
        }
        let armor = points.min(a.armor.into());
        let structure = (points - armor).min(a.internal.into());
        a.armor -= armor as u16;
        a.internal -= structure as u16;
        a.pending_destruction = a.internal == 0;
        total += armor + structure;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_server() {
        let Some(path) = std::env::var_os("TARGET_ORACLE") else {
            return;
        };
        let mut counts = [0; 3];
        for row in std::fs::read_to_string(path).unwrap().lines() {
            let mut it = row.split('\t');
            let kind = it.next().unwrap();
            let v: Vec<u8> = it.map(|x| x.parse().unwrap()).collect();
            match kind {
                "hit" => {
                    let h = vehicle_hit(v[1] != 0, v[2], v[3], v[4], v[5], v[0] != 0);
                    assert_eq!(
                        [
                            h.index,
                            h.critical as u8 + 2 * h.motive as u8 + 4 * h.through_armor as u8,
                            h.modifier as u8
                        ],
                        v[6..],
                        "{row}"
                    );
                    counts[0] += 1;
                }
                "ba" => {
                    let mut s = Squad {
                        suits: vec![Suit::default(); 4],
                        shooting_strength: 4,
                        anti_mek: true,
                        movement: "jump".into(),
                    };
                    for t in &mut s.suits {
                        t.section.internal = 1;
                    }
                    s.suits[1].section.pending_destruction = true;
                    let first = suit(&s, v[1]);
                    assert_eq!(
                        [
                            first.or_else(|| suit(&s, 3)).unwrap(),
                            1 + first.is_none() as u8
                        ],
                        v[2..],
                        "{row}"
                    );
                    counts[1] += 1;
                }
                "inf" => {
                    let n = match v[0] {
                        4..=6 => v[0] - 3,
                        7 => 1,
                        8..=14 => v[0] - 7,
                        _ => 0,
                    };
                    assert_eq!(
                        infantry_damage(11, v[0] as i8, 3 * u32::from(n), v[1] != 0, v[2] != 0),
                        u32::from(v[3]),
                        "{row}"
                    );
                    counts[2] += 1;
                }
                _ => panic!("{row}"),
            }
        }
        assert_eq!(counts, [880, 12, 60]);
    }

    #[test]
    fn repeated_motive_and_casualties() {
        let mut m = Motive::default();
        for n in [2, 2, 3, 3] {
            movement_damage(&mut m, 9, n);
        }
        assert_eq!((m.check_modifier, m.mp_loss), (5, 7));
        assert_eq!(grade(Drive::Hover, 2, false, false, false, 7), 4);
        assert_eq!(grade(Drive::Hover, 0, true, false, false, 7), 2);
        let mut s = Squad {
            suits: vec![Suit::default(); 4],
            shooting_strength: 4,
            anti_mek: true,
            movement: "jump".into(),
        };
        for t in &mut s.suits {
            t.section.internal = 1;
            t.section.armor = 4;
        }
        let mut b = Body::BattleArmor(s);
        assert_eq!(damage(&mut b, Location::Suit(1), 20, false), Some(5));
        let Body::BattleArmor(s) = &mut b else {
            unreachable!()
        };
        assert_eq!(suit(s, 1), None);
        assert_eq!(area_ba(s, 3), 9);
        assert_eq!(s.shooting_strength, 4);
    }
}
