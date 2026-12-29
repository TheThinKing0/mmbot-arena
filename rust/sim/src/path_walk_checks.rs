//! The walk along a path in words of 64 bits against the plain reading of its 40 fields, one MP after another.
use super::*;

fn plain_steps(p: RunPath, mut pos: Coord, mut facing: u8, up: bool) -> Vec<(Coord, u8, bool, u8)> {
    let mut out = vec![];
    if up { facing = (p.0 & 15) as u8; }
    for mp in if up { 2 } else { 0 }..RunPath::MAX_MP {
        let (action, marked) = ((p.0 >> (2 * mp)) & 3, p.1 >> mp & 1 != 0);
        match action {
            1 => { pos = pos.neighbor(if marked { opposite_facing(facing) } else { facing }); out.push((pos, facing, marked, mp)); }
            2 | 3 if marked => { pos = p.shifted(pos, facing, mp.into()); out.push((pos, facing, p.1 >> (mp + 1) & 1 != 0, mp + 1)); }
            2 => facing = rotate_facing(facing, -p.turn_size(mp.into())),
            3 => facing = rotate_facing(facing, p.turn_size(mp.into())),
            _ => {}
        }
    }
    out
}

fn plain_turns(p: RunPath, mut pos: Coord, mut facing: u8, up: bool) -> Vec<(Coord, u8, u8)> {
    let (mut out, mut turning) = (vec![], false);
    if up { facing = (p.0 & 15) as u8; }
    for mp in if up { 2 } else { 0 }..=RunPath::MAX_MP {
        let (action, marked) = ((p.0 >> (2 * mp)) & 3, p.1 >> mp & 1 != 0);
        if turning && (action < 2 || marked) { turning = false; out.push((pos, facing, mp)); }
        match action {
            1 => pos = pos.neighbor(if marked { opposite_facing(facing) } else { facing }),
            2 | 3 if marked => pos = p.shifted(pos, facing, mp.into()),
            0 => {}
            _ => { facing = rotate_facing(facing, p.turn_size(mp.into()) * if action == 2 { -1 } else { 1 }); turning = true; }
        }
    }
    out
}

#[test]
fn a_path_is_walked_as_its_fields_say() {
    let mut rng = crate::rng::Rng::new(7);
    let mut seen = [0usize; 3];
    for round in 0..20_000 {
        let (up, wide, budget) = (round % 5 == 0, round % 3 == 0, 3 + rng.gen_range(38));
        let mut p = RunPath::start(up, rng.gen_range(6) as u8);
        let mut mp = if up { 2 } else { 0 };
        while mp < budget {
            match rng.gen_range(8) {
                0..=2 => { p = p.forward(mp); mp += 1 + rng.gen_range(3); }
                3 => { p = p.backward(mp); mp += 1 + rng.gen_range(3); }
                4 if mp + 1 < budget => { p = p.shift(mp, rng.gen_range(2) == 0, rng.gen_range(2) == 0); mp += 2 + rng.gen_range(2); }
                _ => {
                    let n = if wide && mp < 12 { 1 + rng.gen_range(3) as i8 } else { 1 };
                    p = p.turn(mp, if rng.gen_range(2) == 0 { -n } else { n });
                    mp += 1;
                }
            }
        }
        let (at, facing) = (Coord::new(50, 50), rng.gen_range(6) as u8);
        let (steps, turns) = (plain_steps(p, at, facing, up), plain_turns(p, at, facing, up));
        assert_eq!(p.steps(at, facing, up).collect::<Vec<_>>(), steps, "{p:?}");
        assert_eq!(p.turns(at, facing, up).collect::<Vec<_>>(), turns, "{p:?}");
        seen[0] += steps.len();
        seen[1] += turns.len();
        seen[2] += usize::from(p.0 >> 64 != 0);
    }
    assert!(seen.iter().all(|&n| n > 1000), "{seen:?}");
}
