// Audit first FIRE snapshots only. A possible attack is not a recommended attack.
use super::{parse_from, turn_pool, unit_files, Snap};
use bot_sim::{combat, quad6, spotter_plan, tag6};
use std::collections::BTreeSet;
use std::path::PathBuf;

// A distinct ready weapon per target under a single posture. Require TN <= 12
// even as secondary, so any front target may be made primary. Ignore heat,
// shared ammo depletion and competing arms. Count opportunities, not orders.
fn matches(masks: &[u32], used: u32, need: usize) -> bool {
    if need == 0 {
        return true;
    }
    for (i, &mask) in masks.iter().enumerate() {
        if masks.len() - i < need {
            break;
        }
        let mut bits = mask & !used;
        while bits != 0 {
            let w = bits & bits.wrapping_neg();
            if matches(&masks[i + 1..], used | w, need - 1) {
                return true;
            }
            bits ^= w;
        }
    }
    false
}

fn count(s: &Snap, out: &mut [usize; 7]) {
    let pool = turn_pool(s).unwrap().unwrap();
    let (b, ms) = (&s.b, &s.units);
    out[0] += 1;
    for &i in &pool {
        let a = &ms[i];
        if a.charge.is_some() || a.shutdown || a.pilot_unconscious {
            continue;
        }
        out[1] += 1;
        let mut shot = false;
        let mut split = [false; 2];
        let enemies = || (0..ms.len()).filter(|&t| ms[t].alive && ms[t].team != a.team);
        for &tw in tag6::twists(a, quad6::twists(a)) {
            let mut masks = vec![];
            for t in enemies() {
                let mut mask = 0;
                for w in 0..a.num_weapons as usize {
                    if let Some((tn, _, indirect)) =
                        combat::weapon_to_hit_full(b, ms, i, t, w, tw, false)
                    {
                        shot |= tn <= 12;
                        if tn < 12 && !indirect && !ms[t].stealth_active {
                            mask |= 1u32 << w;
                        }
                    }
                }
                if mask != 0 {
                    masks.push(mask);
                }
            }
            for (k, x) in split.iter_mut().enumerate() {
                *x |= matches(&masks, 0, k + 3);
            }
        }
        out[4] += usize::from(split[0]);
        out[5] += usize::from(split[1]);
        if a.tsm_active() {
            out[6] += 1;
        }
        if shot {
            continue;
        }
        out[2] += 1;
        let possible = pool.iter().any(|&k| {
            enemies().any(|t| {
                if !spotter_plan::eligible(b, ms, k, i, t) || ms[k].charge.is_some() {
                    return false;
                }
                let mut d = combat::WeaponDeclaration::hold(k);
                d.target_idx = t;
                d.weapon_mask = (1u32 << ms[k].num_weapons) - 1;
                spotter_plan::set_named(&mut d, Some(i));
                let plan = spotter_plan::plan(b, ms, &[d]);
                plan.indirect_mod(k, t).is_some()
                    && tag6::twists(&ms[k], quad6::twists(&ms[k]))
                        .iter()
                        .any(|&tw| {
                            (0..ms[k].num_weapons as usize).any(|w| {
                                combat::weapon_to_hit_planned(b, ms, k, t, w, tw, false, &plan)
                                    .is_some_and(|(tn, _, indirect)| indirect && tn <= 12)
                            })
                        })
            })
        });
        out[3] += usize::from(possible);
    }
}

#[test]
#[ignore = "requires a local list of recorded 0.1.4 requests"]
fn recorded_core_opportunities() {
    unit_files(&PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap())).unwrap();
    let list = std::fs::read_to_string(std::env::var_os("CORE_FIRE_LIST").unwrap()).unwrap();
    let mut seen = BTreeSet::new();
    let mut games = std::collections::BTreeMap::new();
    let mut failures = 0;
    for path in list.lines() {
        let path = PathBuf::from(path);
        let body = std::fs::read(&path).unwrap();
        let (_, raw) = body.split_at(body.iter().position(|&v| v == 10).unwrap() + 1);
        if !raw.starts_with(b"BOT2\tFIRE\t") {
            continue;
        }
        let game = path
            .ancestors()
            .nth(4)
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let s = match parse_from(
            &mut std::io::Cursor::new(raw),
            PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap()),
        ) {
            Ok(s) => s,
            Err(e) => {
                failures += 1;
                if failures < 4 {
                    println!("failed {e}");
                }
                continue;
            }
        };
        if seen.insert((game.clone(), s.round)) {
            count(&s, games.entry(game).or_insert([0; 7]));
        }
    }
    println!(
        "rounds, actors, no shot, spot, three, four, active myomer. Parse failures {failures}"
    );
    for (g, counts) in &games {
        println!("audit {g} {counts:?}");
    }
    assert!(!seen.is_empty());
}
