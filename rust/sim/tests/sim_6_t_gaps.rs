//! T_GAPS: avalanches between and outside the attack phases, on the game's own board; what the snow is worth to the bots (Core pp.103,
//! 105, 110, 125, 133).
use bot_sim::bld6::{CIVILIAN, INSIDE, LIGHT, ROOF};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::rng::Rng;
use bot_sim::steps6::{self, Question, Step};
use bot_sim::equipment_switches::{EquipmentSwitches, AVALANCHE};
use bot_sim::x6::Bld;
use bot_sim::{bldfall6, combat, displace, sinks6, special6, terrain6};

fn at(col: i16, row: i16) -> Coord {
    Coord::new(col - 1, row - 1)
}

/// A plateau of level 5, but for these hexes.
fn board(hexes: &[&str]) -> Board {
    let mut text = "size 5 7\n".to_string();
    for (x, y) in (1..=5).flat_map(|x| (1..=7).map(move |y| (x, y))) {
        let name = format!("{x:02}{y:02}");
        match hexes.iter().find(|h| h.starts_with(&name)) {
            Some(h) => text.push_str(&format!("hex {h} \"\"\n")),
            None => text.push_str(&format!("hex {name} 5 \"\" \"\"\n")),
        }
    }
    Board::from_megamek_board_str_under(&(text + "end\n"), EquipmentSwitches::of(AVALANCHE)).unwrap()
}

fn unit(id: u8, team: u8, pos: Coord, facing: u8) -> Mech {
    let mut m = Mech::from_template(id, team, 3);
    (m.tonnage, m.base_walk, m.piloting, m.has_tsm) = (55, 4, 5, false);
    m.boosters = Default::default();
    (m.pos, m.facing) = (pos, facing);
    m.armor = [40; 11];
    m.armor[LOC_HD] = 9;
    m.max_armor = m.armor;
    m
}

/// Overheated beyond every Avoid Number, with a small explosion waiting and a strong frame round it.
fn powder_keg() -> Mech {
    let mut m = unit(0, 0, at(3, 5), 0);
    m.heat = 60;
    m.internal = m.internal.map(|x| x.max(60));
    m.max_internal = m.internal;
    let live = (0..m.num_ammo as usize).find(|&b| m.ammo[b].wtype.ammo_explosion_dmg_per_shot() > 0).expect("ammunition");
    for b in 0..m.num_ammo as usize {
        m.ammo[b].shots = if b == live { 30u32.div_ceil(m.ammo[b].wtype.ammo_explosion_dmg_per_shot() as u32) as _ } else { 0 };
    }
    m
}

#[test]
fn a_slide_in_the_heat_phase_breaks_the_building_on_the_board() {
    let mut b = board(&["0305 2 \"snow:1\"", "0304 0 \"\""]);
    *b.bld_mut(at(3, 4)) = Bld { class: CIVILIAN, levels: 4, ..Default::default() };
    let mut slides = 0;
    for seed in 1..60 {
        let (mut own, mut u, mut v) = (b.clone(), [powder_keg()], [powder_keg()]);
        combat::resolve_end_phase_on(&mut own, &mut u, &mut Rng::new(seed));
        combat::resolve_end_phase(&b, &mut v, &mut Rng::new(seed));
        assert_eq!((u[0].pos, u[0].armor, u[0].internal, u[0].x6().slide), (v[0].pos, v[0].armor, v[0].internal, 0), "the same dice");
        if u[0].pos == at(3, 4) {
            slides += 1;
            assert!(own.bld(at(3, 4)).class == 0 && own.get(at(3, 4)).rubble, "p.132: it has come down, seed {seed}");
            assert_eq!(b.bld(at(3, 4)).class, CIVILIAN, "the reading form changes nothing");
        }
    }
    assert!(slides > 0, "an explosion of 20 points fells a 'Mech that is shut down (pp.105, 110)");
}

#[test]
fn down_with_a_building_into_the_snow() {
    // p.137 has one sentence for a roof and a bridge, p.125 follows; as MegaMek fix 0332.
    let lost = |m: &Mech| {
        let of = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(x, y)| u32::from(x - y)).sum::<u32>();
        of(&m.max_armor, &m.armor) + of(&m.max_internal, &m.internal)
    };
    for (terrain, end, points) in [("snow:1", at(3, 4), 30), ("", at(3, 5), 24)] {
        let mut b = board(&[&format!("0305 2 \"{terrain}\""), "0304 1 \"\""]);
        *b.bld_mut(at(3, 5)) = Bld { class: LIGHT, levels: 3, ..Default::default() };
        let mut u = [unit(0, 0, at(3, 5), 0)];
        u[0].x6_mut().stand = ROOF;
        u[0].ammo.iter_mut().for_each(|a| a.shots = 0);
        bldfall6::collapse(&mut b, &mut u, at(3, 5), true, &mut Rng::new(5));
        assert_eq!((u[0].pos, u[0].prone, u[0].x6().slide, lost(&u[0])), (end, true, 0, points), "3 levels, and 1 of the slope: {terrain}");
        assert!(b.bld(at(3, 5)).class == 0 && b.get(at(3, 5)).rubble);
    }
    // Who stands inside as it comes down does not fall, and the snow stays outside.
    let mut b = board(&["0305 2 \"snow:1\"", "0304 1 \"\""]);
    *b.bld_mut(at(3, 5)) = Bld { class: LIGHT, levels: 3, ..Default::default() };
    let mut u = [unit(0, 0, at(3, 5), 0)];
    u[0].x6_mut().stand = INSIDE;
    bldfall6::collapse(&mut b, &mut u, at(3, 5), true, &mut Rng::new(5));
    assert_eq!((u[0].pos, u[0].prone), (at(3, 5), false));
}

#[test]
fn snow_in_the_forecasts_of_heat() {
    let (snow, bare) = (board(&["0305 5 \"snow:1\""]), board(&[]));
    let mut m = unit(0, 0, at(3, 5), 0);
    m.heat = 12;
    let ms = [m, unit(1, 1, at(3, 1), 3)];
    for off in 0..=m.active_heat_sinks.min(4) {
        let asked = |b: &Board| steps6::value(Step::End, b, &ms, 0, Question::Sinks, off);
        assert_eq!(asked(&bare), sinks6::off_value(&ms, 0, off));
        assert_eq!(asked(&snow), sinks6::off_value_in(&ms, 0, off, 2), "p.103");
    }
    assert!(special6::laser_ams_value_in(&ms, 0, true, 2) >= special6::laser_ams_value(&ms, 0, true), "cooler is never dearer");
}

#[test]
fn an_enemy_on_a_slope_is_worth_a_push_and_a_kick() {
    // The push leads into snow of the same level, from where it goes 3 levels down.
    let slope = board(&["0304 5 \"snow:1\"", "0303 2 \"\""]);
    let level = board(&["0303 2 \"\""]);
    let ms = [unit(0, 0, at(3, 6), 0), unit(1, 1, at(3, 5), 3)];
    assert!(displace::push_value(&slope, &ms, 0, 1) > displace::push_value(&level, &ms, 0, 1) + 1.0);
    let on_it = unit(1, 1, at(3, 4), 3);
    let kicker = unit(0, 0, at(3, 5), 0);
    assert!(terrain6::kick_gain(&slope, &kicker, &on_it, 0.8) > 1.0);
    assert_eq!(terrain6::kick_gain(&level, &kicker, &on_it, 0.8), 0.0);
    assert!(terrain6::kick_gain(&slope, &on_it, &kicker, 0.5) < 0.0, "a miss fells the kicker on the slope");
    let mut lying = on_it;
    lying.prone = true;
    assert_eq!(terrain6::kick_gain(&slope, &kicker, &lying, 1.0), 0.0);
}
