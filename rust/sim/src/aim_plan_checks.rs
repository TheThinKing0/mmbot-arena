// Aimed shots at an immobile target (Core p.70): where `aim_plan` aims. BOT_TEST_MEKS names the mekfiles/meks folder.
use crate::bot::choose_weapon_declaration;
use crate::combat::*;
use crate::hex::Board;
use crate::mech::{WeaponType::*, *};
use crate::new_design_checks::{duel, plain, played, read};
use crate::queen_bot::choose_queen_weapon_declaration_with_focus as queen;
use crate::rng::Rng;

fn armed(guns: &[WeaponType], gunnery: u8) -> Mech {
    let mut m = read(&[], &[]).unwrap();
    for (k, &g) in guns.iter().enumerate() {
        m.add_weapon(g, [LOC_RT, LOC_LT, LOC_RA, LOC_LA][k % 4], false).unwrap();
        if g.spec().uses_ammo {
            m.add_ammo(g, LOC_LL, 1);
        }
    }
    m.gunnery = gunnery;
    m.active_heat_sinks = 30;
    m
}

/// `a` against a target that is shut down, 3 hexes away and facing it.
fn at_rest(a: Mech, mut t: Mech) -> (Board, Vec<Mech>) {
    crate::aim_plan::set_on(true);
    t.shutdown = true;
    duel(a, t, 3)
}

/// The locations that Pretender's and Queen's volleys aim at, one per fired weapon. Both agree, and each aim is legal.
fn aims(b: &Board, ms: &[Mech]) -> Vec<Option<usize>> {
    let all = [choose_weapon_declaration(b, ms, 0), queen(b, ms, 0, Some(1))].map(|d| {
        assert_eq!(crate::phase_history::check_volley(&ms[0], &d, &[]), Ok(()));
        let mut ms = ms.to_vec();
        let d = crate::loads::commit(&mut ms, d);
        (0..ms[0].num_weapons as usize).filter(|&w| d.weapon_mask >> w & 1 == 1).map(|w| {
            let (tn, cover, indirect) = weapon_to_hit_full(b, &ms, 0, 1, w, d.torso_twist, false).unwrap();
            let shots = rapid_fire_shots(&ms[0], w, d.single_mask >> w & 1 == 1);
            (d.aim[w] != AIM_NONE).then(|| {
                assert!(matches!(aimed_shot(b, &ms[0], &ms[1], w, d.aim[w], shots, tn, cover, indirect), AimedShot::At(..)));
                usize::from(d.aim[w])
            })
        }).collect::<Vec<_>>()
    });
    assert_eq!(all[0], all[1]);
    all[0].clone()
}

#[test]
fn it_is_on() {
    assert!(crate::aim_plan::on());
}

#[test]
fn the_head_with_a_gun_that_takes_it_off() {
    // 15 points destroy a head.
    for gunnery in [2, 4, 5] {
        let (b, ms) = at_rest(armed(&[GaussRifle], gunnery), plain());
        assert_eq!(aims(&b, &ms), [Some(LOC_HD)]);
    }
    let (b, ms) = at_rest(armed(&[MediumLaser], 5), plain());
    assert_eq!(aims(&b, &ms), [Some(LOC_CT)]);
    // Hard to hit: +3 instead of -4 leaves little of the shot.
    let (b, ms) = at_rest(armed(&[GaussRifle], 8), plain());
    assert_ne!(aims(&b, &ms), [Some(LOC_HD)]);
    // The same small lasers finish the centre torso where it is nearly gone, and leave the head alone.
    let mut t = plain();
    (t.armor[LOC_CT], t.internal[LOC_CT]) = (0, 5);
    let (b, ms) = at_rest(armed(&[MediumLaser, MediumLaser], 5), t);
    assert_eq!(aims(&b, &ms), [Some(LOC_CT); 2]);
}

#[test]
fn an_open_location_with_ammunition_or_a_hurt_engine() {
    let mut t = read(&[], &[(LOC_LT, "ISAC10", 7), (LOC_RT, "IS Ammo AC/10", 1)]).unwrap();
    t.armor[LOC_RT] = 0;
    let (b, mut ms) = at_rest(armed(&[MediumLaser], 4), t);
    // The explosion does 20 points, 13 to the side torso and 7 to the centre: too few, unless that is worn.
    assert_eq!(aims(&b, &ms), [Some(LOC_CT)]);
    ms[1].internal[LOC_CT] = 7;
    assert_eq!(aims(&b, &ms), [Some(LOC_RT)]);
    ms[1].has_case[LOC_RT] = true;
    assert_eq!(aims(&b, &ms), [Some(LOC_CT)]);
    let mut t = plain();
    (t.armor[LOC_CT], t.engine_hits) = (0, 2);
    t.armor[LOC_LT] = 0;
    let (b, ms) = at_rest(armed(&[MediumLaser, MediumLaser], 4), t);
    assert_eq!(aims(&b, &ms), [Some(LOC_CT); 2]);
}

#[test]
fn the_last_leg_when_it_can_be_shot_off() {
    let mut t = plain();
    destroy_location(&mut t, LOC_LL);
    (t.armor[LOC_RL], t.internal[LOC_RL]) = (0, 4);
    let (b, mut ms) = at_rest(armed(&[MediumLaser], 4), t);
    assert_eq!(aims(&b, &ms), [Some(LOC_RL)]);
    // Both legs flooded: nothing is gained by shooting one off.
    let dry = ms[1];
    ms[1].internal[LOC_LL] = 4;
    ms[1].leg_breached = [true; 2];
    assert!(ms[1].leg_unusable(LOC_LL) && ms[1].leg_unusable(LOC_RL));
    assert_eq!(aims(&b, &ms), [Some(LOC_CT)]);
    ms[1] = dry;
    // With the centre torso as open, the kill comes first.
    (ms[1].armor[LOC_CT], ms[1].internal[LOC_CT]) = (0, 4);
    assert_eq!(aims(&b, &ms), [Some(LOC_CT)]);
}

#[test]
fn what_cannot_be_aimed_or_should_not() {
    // A target that can move.
    let (b, mut ms) = at_rest(armed(&[GaussRifle], 2), plain());
    ms[1].shutdown = false;
    assert_eq!(aims(&b, &ms), [None]);
    // Missiles in clusters.
    let (b, ms) = at_rest(armed(&[SRM6], 2), plain());
    assert_eq!(aims(&b, &ms), [None]);
    // A head without the cockpit.
    let (b, mut ms) = at_rest(armed(&[GaussRifle], 2), plain());
    ms[1].cockpit = COCKPIT_TORSO;
    assert!(ms[1].torso_cockpit());
    assert_ne!(aims(&b, &ms), [Some(LOC_HD)]);
}

#[test]
fn an_lbx_autocannon_aims_its_slug() {
    let mut a = read(&[], &[(LOC_RT, "ISLBXAC20", 11), (LOC_LT, "IS LB 20-X AC Ammo", 1), (LOC_LT, "IS LB 20-X Cluster Ammo", 1)]).unwrap();
    a.gunnery = 2;
    let mut t = plain();
    // So open that an ordinary shot would be a cluster round.
    for l in [LOC_LT, LOC_RT, LOC_CT, LOC_LA, LOC_RA] {
        t.armor[l] = 0;
    }
    let (b, ms) = at_rest(a, t);
    assert!(aims(&b, &ms)[0].is_some());
}

// Queen's volley without aims, with the aim of release 0.1, and with this one: chance of a kill at once, volleys to a kill
// if the target can move again after the first, and if it stays immobile.
#[test]
#[ignore]
fn print_aims() {
    let all: Vec<Mech> = played().into_iter().map(|x| x.1).collect();
    for (gunnery, dist) in [(3, 3), (4, 7)] {
        for worn in [0, 1, 2, 3] {
            let mut sums = [[0.0f64; 3]; 3];
            let mut squares = [0.0f64; 3];
            let mut n = 0.0;
            for case in 0..700u64 {
                let mut r = Rng::new(case + 7919 * worn);
                let (mut a, mut t) = (all[r.gen_range(all.len())], all[r.gen_range(all.len())]);
                a.gunnery = gunnery;
                // Damage taken before: `worn` times 40 points in fives; the last case has one leg gone.
                for _ in 0..8 * (worn % 3) {
                    let (loc, rear, _) = roll_hit_location(crate::los::Arc::Front, &mut r);
                    apply_damage(&Board::new_flat(8, 8), &mut t, loc, rear, 5, false, false, false, &mut r);
                }
                if worn == 3 { // one leg gone, the other open
                    destroy_location(&mut t, LOC_LL);
                    t.armor[LOC_RL] = 0;
                }
                t.pilot_hits = t.pilot_hits.min(2);
                (t.pilot_unconscious, t.pending_con_roll, t.prone) = (false, false, false);
                if !t.alive || t.is_immobile() || a.num_weapons == 0 {
                    continue;
                }
                let (mut b, start) = duel(a, t, dist);
                let mut row = [[0.0f64; 3]; 3];
                for (p, out) in row.iter_mut().enumerate() {
                    for seed in 0..6 {
                        for (stay, column) in [(false, 1), (true, 2)] {
                            let mut dice = Rng::new(1000 * case + seed);
                            let mut ms = start.clone();
                            let mut k = 0;
                            while ms[1].alive && k < 60 {
                                let still = k == 0 || stay;
                                (ms[1].shutdown, ms[1].prone, ms[1].pilot_unconscious) = (still, false, false);
                                (ms[0].heat, ms[0].weapon_heat_this_turn) = (0, 0);
                                for bin in ms[0].ammo.iter_mut().filter(|x| x.shots > 0) { bin.shots = bin.shots.max(9); }
                                crate::aim_plan::set_on(p == 2);
                                let mut d = queen(&b, &ms, 0, Some(1));
                                if p == 0 { d.aim = NO_AIM; }
                                resolve_weapon_phase(&mut b, &mut ms, &[d], &mut dice);
                                end_attack_phase(&mut ms);
                                k += 1;
                                if k == 1 && !stay { out[0] += f64::from(!ms[1].alive) / 6.0; }
                            }
                            out[column] += f64::from(k) / 6.0;
                        }
                    }
                }
                n += 1.0;
                for p in 0..3 { for c in 0..3 { sums[p][c] += row[p][c]; } }
                for c in 0..3 { squares[c] += (row[2][c] - row[1][c]).powi(2); }
            }
            let mean = |p: usize, c: usize| sums[p][c] / n;
            let se = |c: usize| ((squares[c] / n - (mean(2, c) - mean(1, c)).powi(2)) / n).sqrt();
            println!("AIM gunnery {gunnery} range {dist} worn {}: {n} pairs | kill at once {:.1}% / {:.1}% / {:.1}% (se {:.1}) | one still volley {:.2} / {:.2} / {:.2} (se {:.2}) | stays still {:.2} / {:.2} / {:.2} (se {:.2})",
                [0, 40, 80, 0][worn as usize], 100.0 * mean(0, 0), 100.0 * mean(1, 0), 100.0 * mean(2, 0), 100.0 * se(0), mean(0, 1), mean(1, 1), mean(2, 1), se(1),
                mean(0, 2), mean(1, 2), mean(2, 2), se(2));
        }
    }
    crate::aim_plan::set_on(true);
}
