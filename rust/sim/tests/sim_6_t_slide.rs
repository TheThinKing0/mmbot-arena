//! T_SLIDE: a 'Mech that falls in snow beside a lower hex slides down and takes one fall where it ends (Core p.125 with errata E15,
//! pp.113-114, 131). Heights are those where the unit comes to rest, as MegaMek fix 0332.
use bot_sim::bld6::{BRIDGE, DECK, HARDENED, INSIDE, LIGHT, ROOF, UNDER, WALL};
use bot_sim::hex::{Board, Coord};
use bot_sim::mech::*;
use bot_sim::movement::{enumerate_moves, with_scratch, MoveCandidate};
use bot_sim::rng::Rng;
use bot_sim::equipment_switches::{EquipmentSwitches, AVALANCHE};
use bot_sim::x6::Bld;
use bot_sim::{bldfall6, bldmove6, combat, displace, terrain6};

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

/// 55 tons, Piloting 5, facing north: 6 points for each level and one more.
fn unit(id: u8, pos: Coord, prone: bool) -> Mech {
    let mut m = Mech::from_template(id, 0, 3);
    (m.tonnage, m.base_walk, m.piloting, m.active_jump_jets, m.has_tsm) = (55, 4, 5, 0, false);
    m.boosters = Default::default();
    (m.pos, m.facing, m.prone) = (pos, 0, prone);
    m.armor = [40; 11];
    m.armor[LOC_HD] = 9;
    m.max_armor = m.armor;
    m.ammo.iter_mut().for_each(|a| a.shots = 0);
    m
}

fn lost(m: &Mech) -> u32 {
    let of = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(x, y)| u32::from(x - y)).sum::<u32>();
    of(&m.max_armor, &m.armor) + of(&m.max_internal, &m.internal)
}

fn dice(want: impl Fn(&mut Rng) -> bool) -> Rng {
    (1..9_000_000).map(Rng::new).find(|r| want(&mut r.clone())).expect("no such dice")
}

fn stand_up(b: &Board, mechs: &[Mech]) -> MoveCandidate {
    let mut out = vec![];
    with_scratch(|s| enumerate_moves(b, mechs, 0, s, &mut out));
    out.into_iter().find(|c| c.attempt_stand && c.dest == mechs[0].pos && c.mode == MoveMode::Walk).expect("a stand attempt")
}

/// Unit 0 lies in 0305 and fails to stand up with a 3 against 4; `then`: the dice after the one for front or rear.
fn fail(b: &mut Board, mechs: &mut [Mech], then: impl Fn(&mut Rng) -> bool) {
    let mv = stand_up(b, mechs);
    let mut rng = dice(|r| r.roll_2d6() == 3 && r.d6() == 4 && then(r));
    combat::apply_move_recorded(b, mechs, 0, mv, &mut rng, &mut 0);
}

/// Where the unit ends and what the fall cost.
fn slide(hexes: &[&str], then: impl Fn(&mut Rng) -> bool) -> (Coord, u32) {
    let (mut b, mut u) = (board(hexes), [unit(0, at(3, 5), true)]);
    fail(&mut b, &mut u, then);
    assert!(u[0].prone && u[0].x6().slide == 0);
    (u[0].pos, lost(&u[0]))
}

#[test]
fn into_the_lower_hex_with_one_fall() {
    let hexes = ["0305 2 \"snow:1\"", "0304 1 \"\""];
    assert_eq!(slide(&hexes, |_| true), (at(3, 4), 12), "p.125: 0 + 1 levels");
    assert_eq!(slide(&["0305 2 \"snow:1\""], |_| true), (at(3, 5), 6), "no lower hex");
    assert_eq!(slide(&["0305 2 \"\"", "0304 1 \"snow:1\""], |_| true), (at(3, 5), 6), "it must fall in the snow");
    let mut b = board(&hexes);
    b.switches = EquipmentSwitches::NONE;
    let mut u = [unit(0, at(3, 5), true)];
    fail(&mut b, &mut u, |_| true);
    assert_eq!((u[0].pos, lost(&u[0])), (at(3, 5), 6), "without the switch");
}

#[test]
fn snow_first() {
    // One snow hex among three lower ones: no die for the direction.
    let hexes = ["0305 2 \"snow:1\"", "0304 0 \"\"", "0306 1 \"snow:1\"", "0204 0 \"\""];
    for side in 1..=6 {
        assert_eq!(slide(&hexes, |r| r.d6() == side), (at(3, 6), 12), "p.125");
    }
    let even = ["0305 2 \"snow:1\"", "0304 1 \"\"", "0306 1 \"\""];
    let ends = [0, 1].map(|k| slide(&even, |r| r.gen_range(2) == k).0);
    assert_eq!(ends, [at(3, 4), at(3, 6)], "else at random");
}

#[test]
fn on_down_the_slope_until_a_roll_holds() {
    let hexes = |end: &str| ["0305 3 \"snow:1\"".to_string(), "0304 2 \"snow:1\"".into(), format!("0303 0 \"{end}\"")];
    let run = |end: &str, roll: u8| {
        let h = hexes(end);
        slide(&h.iter().map(String::as_str).collect::<Vec<_>>(), |r| r.roll_2d6() == roll)
    };
    assert_eq!(run("woods:2", 3), (at(3, 3), 30), "0 + 3 levels + 1 for the heavy woods");
    assert_eq!(run("woods:2", 4), (at(3, 4), 12), "the roll keeps the number of the failed one: 5 - 1");
    assert_eq!(run("jungle:2", 3), (at(3, 3), 24), "p.125 names woods");
    assert_eq!(run("woods:1", 3), (at(3, 3), 24));
}

#[test]
fn an_automatic_fall_leaves_the_unit_s_own_number() {
    // Pushed two levels down into the snow (p.114): the next rolls are at Piloting 5.
    for (roll, end, points) in [(4, 2, 30), (5, 3, 24)] {
        let mut b = board(&["0304 3 \"snow:1\"", "0303 2 \"snow:1\"", "0302 1 \"\""]);
        let mut u = [unit(0, at(3, 6), false), unit(1, at(3, 5), false)];
        let mut rng = dice(|r| r.d6() == 4 && r.roll_2d6() == roll);
        displace::resolve_push(&mut b, &mut u, 0, 1, &mut rng);
        assert_eq!((u[1].pos, lost(&u[1])), (at(3, end), points), "2 levels and those of the slope");
        assert_eq!(u[0].pos, at(3, 5), "the pusher follows");
    }
}

#[test]
fn a_mech_in_the_way() {
    let mut b = board(&["0305 2 \"snow:1\"", "0304 1 \"\"", "0303 1 \"\""]);
    let mut u = [unit(0, at(3, 5), true), unit(1, at(3, 4), false)];
    fail(&mut b, &mut u, |r| r.roll_2d6() == 4);
    assert_eq!((u[1].pos, u[1].prone, lost(&u[1])), (at(3, 3), true, 6), "p.114: it rolled 4 against 5");
    assert_eq!((u[0].pos, lost(&u[0])), (at(3, 4), 12));
}

#[test]
fn the_bottom_of_water_is_lower() {
    assert!(terrain6::READ.slide_by_floor);
    assert_eq!(slide(&["0305 5 \"snow:1\"", "0304 5 \"water:1\""], |_| true), (at(3, 4), 6), "TER-R1; p.115: half of 12");
}

#[test]
fn a_wall_that_holds_ends_it() {
    let mut b = board(&["0305 2 \"snow:1\"", "0304 0 \"\""]);
    *b.bld_mut(at(3, 4)) = Bld { class: HARDENED, kind: WALL, levels: 6, ..Default::default() };
    let mut u = [unit(0, at(3, 5), true)];
    fail(&mut b, &mut u, |r| r.roll_2d6() == 5);
    assert_eq!((u[0].pos, lost(&u[0])), (at(3, 5), 12), "p.131: it stays, one level more");
}

#[test]
fn down_with_a_bridge_into_the_snow() {
    for (deck, prone_below, points) in [(3, false, 30), (1, true, 18)] {
        let mut b = board(&["0305 2 \"snow:1\"", "0304 1 \"\""]);
        *b.bld_mut(at(3, 5)) = Bld { class: LIGHT, kind: BRIDGE, deck, ..Default::default() };
        let mut u = vec![unit(0, at(3, 5), false)];
        u[0].x6_mut().stand = DECK;
        if prone_below {
            u.push(unit(1, at(3, 5), true));
            u[1].x6_mut().stand = UNDER;
        }
        bldfall6::collapse(&mut b, &mut u, at(3, 5), true, &mut Rng::new(5));
        assert_eq!((u[0].pos, u[0].prone, u[0].x6().slide, lost(&u[0])), (at(3, 4), true, 0, points), "deck {deck}: its levels and 1");
        assert!(u.iter().skip(1).all(|m| m.pos == at(3, 5)), "nobody is pushed out of a hex the other has left");
    }
}

#[test]
fn where_no_avalanche_starts() {
    let mut b = board(&["0305 2 \"snow:1\"", "0304 1 \"\""]);
    let levels = |b: &Board, stand: u8| {
        let mut m = unit(0, at(3, 5), false);
        m.x6_mut().stand = stand;
        terrain6::slide_levels(b, &m)
    };
    assert_eq!(levels(&b, 0), 1.0);
    *b.bld_mut(at(3, 5)) = Bld { class: LIGHT, levels: 2, ..Default::default() };
    assert_eq!((levels(&b, INSIDE), levels(&b, ROOF)), (0.0, 0.0));
    *b.bld_mut(at(3, 5)) = Bld { class: LIGHT, kind: BRIDGE, deck: 3, ..Default::default() };
    assert_eq!((levels(&b, UNDER), levels(&b, DECK)), (1.0, 0.0));
}

#[test]
fn the_calculator() {
    let (steep, flat) = (board(&["0305 3 \"snow:1\"", "0304 2 \"snow:1\"", "0303 0 \"woods:2\""]), board(&["0305 3 \"snow:1\""]));
    let m = unit(0, at(3, 5), true);
    // One level for certain, then 3 more if the roll at 5 fails (6 of 36).
    assert!((terrain6::slide_levels(&steep, &m) - 1.5).abs() < 1e-5);
    assert_eq!(terrain6::slide_levels(&flat, &m), 0.0);
    let cost = |b: &Board| bldmove6::quick(b, &[m], &m, &stand_up(b, &[m]));
    assert!(cost(&steep) > cost(&flat), "to stand up on a slope of snow is priced");
}

// Same faces replayed in the patched host by AvalancheParityTest. Use the real WVR
// when the Java fixtures are available. Keep the ordinary test independent of them.
#[test]
fn host_slide_vectors() {
    use bot_sim::equipment_switches::STRUCTURES;
    use std::fmt::Write;
    let mut log = String::new();
    let mut cases = vec![
        // name, north-to-south column, continuation/check totals, final row, damage
        ("snow-game", "0 snow:1|1 snow:1|1 snow:1", &[][..], 1, 12),
        ("chain", "0 snow:1|1 snow:1|2 snow:1|3 snow:1", &[3, 3], 1, 24),
        ("holds", "0 snow:1|1 snow:1|2 snow:1|3 snow:1", &[3, 4], 2, 18),
        ("woods", "0 snow:1;woods:2|2 snow:1|3 snow:1", &[3], 1, 30),
        ("water", "1 water:1|2 snow:1", &[], 1, 9),
        ("wall", "0 snow:1;building:5:0;bldg_cf:90;bldg_elev:4|2 snow:1", &[5], 2, 12),
        ("impassable", "0 snow:1;impassable:1|2 snow:1", &[], 2, 6),
        ("domino", "1 snow:1|1 snow:1|2 snow:1", &[4], 2, 12),
        ("building", "0 snow:1;building:1:0;bldg_cf:15;bldg_elev:2|1 snow:1", &[8, 6, 5, 9, 6], 1, 12),
        ("breaks", "0 snow:1;building:1:0;bldg_cf:15;bldg_elev:2|1 snow:1", &[5, 6, 8, 9, 8], 1, 16),
        ("roof", "0 snow:1|1 snow:1|2 snow:1;building:1:0;bldg_cf:15;bldg_elev:3", &[4], 1, 36),
        ("roof-holds", "0 snow:1|1 snow:1|2 snow:1;building:1:0;bldg_cf:15;bldg_elev:3", &[5], 2, 30),
    ];
    // Elevations and terrain from the 32x17 kit game, indexed from zero on the wire.
    // Each start has just one downhill neighbour. The diagonal crosses both column parities.
    let game = std::env::var_os("SLIDE_GAME").map(|path| std::fs::read_to_string(path).unwrap());
    if game.is_some() {
        cases.extend([
            ("recorded-south", "21,1", &[3][..], 4, 18),
            ("recorded-diagonal", "23,2", &[3][..], 4, 24),
            ("recorded-north", "18,10", &[3][..], 9, 18),
            ("recorded-hold", "23,12", &[4][..], 14, 12),
        ]);
    }
    for (name, column, totals, row, damage) in cases {
        let roof = name.starts_with("roof");
        let start = if name == "snow-game" { 2 } else { column.split('|').count() as i16 };
        let recorded = name.starts_with("recorded-");
        let mut b = if recorded {
            let mut board = Board::new_flat(32, 17);
            board.switches = EquipmentSwitches::of(STRUCTURES | AVALANCHE);
            for line in game.as_ref().unwrap().lines() {
                let f: Vec<_> = line.split('\t').collect();
                if !matches!(f[0], "HEX" | "SNOW") { continue; }
                let h = board.get_mut(Coord::new(f[1].parse().unwrap(), f[2].parse().unwrap()));
                if f[0] == "SNOW" { h.snow = true; } else {
                    h.elevation = f[3].parse().unwrap();
                    h.woods = f[4].parse().unwrap();
                    h.rough = f[6] == "1";
                    h.road = f[7] == "1";
                }
            }
            assert!(board.hexes.iter().all(|h| h.snow));
            board
        } else {
            let mut text = format!("size 1 {}\n", column.split('|').count());
            for (i, h) in column.split('|').enumerate() {
                let (level, terrain) = h.split_once(' ').unwrap();
                writeln!(text, "hex 01{:02} {level} \"{terrain}\" \"\"", i + 1).unwrap();
            }
            Board::from_megamek_board_str_under(&(text+"end\n"), EquipmentSwitches::of(STRUCTURES | AVALANCHE)).unwrap()
        };
        let make = |id: u8, y, prone| {
            let mut m = if let Some(file) = std::env::var_os("SLIDE_WVR") {
                bot_sim::mtf::parse_mtf_file(file, id, id).unwrap()
            } else {
                unit(id, at(1, y), prone)
            };
            (m.pos, m.prone, m.facing, m.piloting, m.team) = (at(1,y), prone, 0, 5, id);
            m
        };
        let mut ms = vec![make(0, start, !roof)];
        if recorded {
            let (x,y) = column.split_once(',').unwrap();
            ms[0].pos = Coord::new(x.parse().unwrap(), y.parse().unwrap());
        }
        if name == "domino" {
            ms.push(make(1, 2, false));
            ms[1].facing = 1;
        }
        // Choose the prefix before resolving. No scripted rule path, no post-selection on damage.
        let mut rng = dice(|r| {
            (roof || r.roll_2d6() == 3) && r.d6() == 4
                && totals.iter().all(|&x| r.roll_2d6() == x)
                && (0..11).all(|_| (3..=11).contains(&r.roll_2d6()))
        });
        let mut source = rng;
        if roof {
            ms[0].x6_mut().stand = ROOF;
            bldfall6::collapse(&mut b, &mut ms, at(1,start), true, &mut rng);
        } else {
            let mv = stand_up(&b, &ms);
            combat::apply_move(&mut b, &mut ms, 0, mv, &mut rng);
        }
        let next = rng.next_u64();
        let mut faces = String::new();
        while source.clone().next_u64() != next {
            assert!(faces.len() < 100);
            write!(faces, "{}", source.d6()).unwrap();
        }
        let mut result = Vec::new();
        for m in &ms {
            assert!(m.alive && m.prone && m.x6().slide == 0, "{name}");
            let parts = (0..11).map(|i| (m.max_armor[i] - m.armor[i]).to_string()).collect::<Vec<_>>().join(",");
            result.push(format!("{},{}:{}:{}:{}:{}", m.pos.x+1, m.pos.y+1, m.facing, m.pilot_hits, m.pilot_unconscious as u8, parts));
        }
        let structures: String = (1..=b.height).map(|y| if b.bld(at(1,y)).class != 0 { 'B' }
            else if b.get(at(1,y)).rubble { 'R' } else { '-' }).collect();
        writeln!(log, "{name}\t{column}\t{start}\t{faces}\t{structures}\t{}", result.join("/")).unwrap();
        let col = match name { "recorded-south" | "recorded-diagonal" => 22, "recorded-north" => 19, "recorded-hold" => 25, _ => 1 };
        assert_eq!((ms[0].pos, lost(&ms[0])), (at(col,row), damage), "{name} {faces}");
        if name == "domino" { assert_eq!((ms[1].pos, lost(&ms[1])), (at(1,1), 6)); }
    }
    if let Some(file) = std::env::var_os("SLIDE_LOG") { std::fs::write(file, log).unwrap(); }
}

#[test]
fn snow_prices_the_stand_and_both_sides_of_a_kick() {
    use bot_sim::combat::{kick_to_hit, prob_2d6, PhysicalKind};
    use bot_sim::melee6;
    let mut b = board(&["0303 1 \"snow:1\"", "0304 2 \"snow:1\"", "0305 2 \"\""]);
    let a = unit(0, at(3,5), false);
    let mut t = unit(1, at(3,4), false);
    t.team = 1;
    let kick = melee6::options(&b,&a,&t,0,1).into_iter().find(|x| x.kind == PhysicalKind::Kick).unwrap();
    let p = prob_2d6(kick_to_hit(&b,&a,&t).unwrap());
    let delta = |b: &Board, a: &Mech, t: &Mech| {
        let mut off = b.clone();
        off.switches = EquipmentSwitches::NONE;
        melee6::value(b,a,t,&kick) - melee6::value(&off,a,t,&kick)
    };
    // PSR 5 fails on six of 36, one additional level at 55 tons costs six.
    assert!((delta(&b,&a,&t) - p).abs() < 1e-5);
    let mut fallen = t;
    fallen.prone = true;
    let mv = stand_up(&b, &[fallen]);
    assert!((bldmove6::quick(&b,&[fallen],&fallen,&mv) - 6.0*3.0/36.0).abs() < 1e-5);
    b.get_mut(t.pos).snow = false;
    assert_eq!(delta(&b,&a,&t), 0.0);
    assert_eq!(bldmove6::quick(&b,&[fallen],&fallen,&mv), 0.0);
    b.get_mut(a.pos).snow = true;
    b.get_mut(at(3,6)).elevation = 1;
    assert!((delta(&b,&a,&t) + (1.0-p)*0.35*6.0).abs() < 1e-5);
}

#[test]
fn automatic_slides_follow_the_snow_not_the_theme() {
    let field = |terrain| Board::from_megamek_board_str(&format!(
        "size 1 2\nhex 0101 0 \"\" \"snow\"\nhex 0102 1 \"{terrain}\" \"\"\nend\n")).unwrap();
    let dry = field("");
    let snow = field("snow:1");
    let enabled = std::env::var_os("BOT_CORE_AVALANCHE").is_none_or(|v| v != "0");
    assert_eq!(snow.switches.on(AVALANCHE), enabled);
    assert_eq!(dry.switches, EquipmentSwitches::of_program());
    let mut b = snow;
    let mut ms = [unit(0, at(1,2), true)];
    fail(&mut b, &mut ms, |_| true);
    assert_eq!((ms[0].pos.y, lost(&ms[0])), if enabled { (0, 12) } else { (1, 6) });
}
