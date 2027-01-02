//! Core pp.120–121. The host owns the switch, converts the terrain once at setup
//! and sends a versioned WEATHER suffix for effects that a modifier cannot express.
//! Older requests still take their original Tactical Operations modifiers.
use crate::hex::Board;
use crate::mech::Weather;

pub fn read(
    weather: &mut Weather,
    board: &mut Board,
    fields: &[String],
) -> Result<(), &'static str> {
    // The optional final flag also applies when wind and temperature need no extension.
    let fields = match fields {
        [rest @ .., flag] if flag == "EMI" => {
            weather.emi = true;
            rest
        }
        _ => fields,
    };
    if fields.is_empty() {
        return Ok(());
    }
    let [version, wind, level] = fields else {
        return Err("WEATHER extension");
    };
    let level = level.parse::<i8>().map_err(|_| "WEATHER temperature")?;
    if version != "C1"
        || !(-3..=3).contains(&level)
        || !matches!(wind.as_str(), "0" | "1")
        || weather.cooling != -2 * level
    {
        return Err("WEATHER Core values");
    }
    weather.extreme = level;
    weather.core_wind = wind == "1";
    if weather.core_wind {
        for h in board.hexes.iter_mut() {
            h.wind = true;
            h.smoke = 0;
            h.smoke_iv = 0;
            h.haze = 0;
        }
    }
    Ok(())
}

impl Weather {
    /// Each level changes avoidance by one. Automatic shutdown stays automatic.
    pub fn avoid(self, tn: u8) -> u8 {
        if tn == 99 {
            tn
        } else {
            tn.saturating_add_signed(self.extreme)
        }
    }

    /// Called only with damaged life support. Cold replaces the normal injury
    /// unless the cockpit is in the torso. Heat adds to each damaging band.
    pub fn life_support(self, heat: i16, torso: bool, ordinary: u8) -> u8 {
        match self.extreme {
            cold if cold < 0 && !torso => {
                let prevented = match heat {
                    21.. => 3,
                    11.. => 2,
                    5.. => 1,
                    _ => 0,
                };
                cold.unsigned_abs().saturating_sub(prevented)
            }
            hot if hot > 0 && ordinary > 0 => ordinary + hot as u8,
            _ => ordinary,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex::Coord;
    use crate::{combat, fire_smoke, ground, mech::Mech, move_rules, rng::Rng};

    #[test]
    fn weather_levels_change_avoidance_and_damaged_life_support() {
        let mut b = Board::new_flat(2, 2);
        for level in -3i8..=3 {
            let mut w = Weather {
                cooling: -2 * level,
                ..Default::default()
            };
            read(
                &mut w,
                &mut b,
                &["C1".into(), "0".into(), level.to_string()],
            )
            .unwrap();
            assert_eq!(w.avoid(4), (4 + level) as u8);
            assert_eq!(w.avoid(99), 99);
            assert_eq!(w.avoid(12), (12 + level) as u8);
        }
        let mut w = Weather {
            extreme: -3,
            ..Default::default()
        };
        for (heat, hits) in [(4, 3), (5, 2), (10, 2), (11, 1), (20, 1), (21, 0)] {
            assert_eq!(w.life_support(heat, false, 2), hits);
            assert_eq!(w.life_support(heat, true, 2), 2);
        }
        w.extreme = 2;
        assert_eq!(w.life_support(9, false, 0), 0);
        assert_eq!(w.life_support(20, false, 2), 4);
        assert!(read(&mut w, &mut b, &["C1".into(), "1".into(), "4".into()]).is_err());
    }

    #[test]
    fn emi_stops_probe_relief_but_keeps_the_sensor_roll() {
        let mut board = Board::new_flat(6, 1);
        let mut unit = Mech::from_template(0, 0, 0);
        unit.has_bap = true;
        unit.probe_range = 5;
        unit.obscured = 1;
        for suffix in [vec![], vec!["C1".into(), "0".into(), "0".into()]] {
            let mut fields = suffix;
            unit.weather = Weather::default();
            read(&mut unit.weather, &mut board, &fields).unwrap();
            assert_eq!(crate::probe::low_visibility(&unit, 5), 0);
            fields.push("EMI".into());
            read(&mut unit.weather, &mut board, &fields).unwrap();
            assert_eq!(crate::probe::low_visibility(&unit, 5), 1);
            assert_eq!(crate::probe::range(&unit), 0);
            unit.obscured = 2;
            assert_eq!(crate::probe::low_visibility(&unit, 5), 0);
            unit.obscured = 1;
            fields.push("EMI".into());
            assert!(read(&mut unit.weather, &mut board, &fields).is_err());
        }
    }

    #[test]
    fn cold_can_remove_carried_heat() {
        let b = Board::new_flat(2, 2);
        let mut m = Mech::from_template(0, 0, 0);
        m.pos = Coord::new(0, 0);
        m.heat = 12;
        m.weather.cooling = 4;
        let old = crate::cooling6::balance(&b, &m, 0, 0);
        m.weather.extreme = -2;
        assert_eq!(crate::cooling6::balance(&b, &m, 0, 0), old - 4);
    }

    #[test]
    fn wind_removes_smoke_and_requires_one_extra_landing_roll() {
        let mut b = Board::new_flat(3, 3);
        let mut m = Mech::from_template(0, 0, 0);
        m.pos = Coord::new(1, 1);
        m.piloting = 5;
        b.get_mut(m.pos).smoke = 2;
        m.weather.balance = 1;
        read(
            &mut m.weather,
            &mut b,
            &["C1".into(), "1".into(), "0".into()],
        )
        .unwrap();
        let h = b.get_mut(m.pos);
        h.fire = crate::hex::FIRE_NEW;
        fire_smoke::set_haze(h);
        assert_eq!((h.smoke, h.haze), (0, 0));
        let mut dice = (0..1000)
            .map(Rng::new)
            .find(|r| r.to_owned().roll_2d6() == 5)
            .unwrap();
        let old = m.total_armor() + m.total_internal();
        move_rules::roll_log_start();
        combat::jump_landing(&b, &mut m, false, &mut dice);
        let rolls = move_rules::roll_log_take();
        assert_eq!(rolls[0].2, 6);
        assert!(m.prone);
        assert_eq!(
            old - m.total_armor() - m.total_internal(),
            2 * u32::from(m.fall_damage_on_terra())
        );
        assert!(!ground::landing_rolls(b.get(m.pos), 1));
    }
}
