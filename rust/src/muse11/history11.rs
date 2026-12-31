// This is the last resolved ranged phase, never the proposals or private bins.
// A league game runs on its own thread. Indices remain in original roster order.
thread_local! {
    static LAST_FIRE: std::cell::RefCell<Vec<[u16; 12]>> = const { std::cell::RefCell::new(Vec::new()) };
}
pub(crate) fn resolved11(ms: &[Mech], declared: &[WeaponDeclaration], arrows: &bot_sim::arrow6::State) {
    use bot_sim::arrow6::Announcement;
    let mut rows = vec![[0u16; 12]; ms.len()];
    for d in declared {
        let i = d.attacker_idx;
        for w in 0..bot_sim::mech::MAX_WEAPONS {
            let (target, group) = if (d.weapon_mask >> w) & 1 != 0 {
                (d.target_idx, 0)
            } else if (d.secondary_weapon_mask >> w) & 1 != 0 {
                let group = (d.x6().targets[w] >> 8) as usize;
                (d.secondary_for(w).expect("missing secondary target"), group.clamp(1,3))
            } else { continue };
            rows[i][group] += 1;
            rows[target][4 + group] += 1;
        }
        if let Some(j) = bot_sim::spotter_plan::named(d) {
            rows[i][8] += 1;
            rows[j][9] += 1;
        }
    }
    for (spotter, _) in bot_sim::alternating_turns::spot_orders() {
        rows[spotter][9] = rows[spotter][9].max(1);
    }
    // Both sides know shooter and kind. Never look at either side's solution.
    for a in arrows.view(0) {
        let (i, kind) = match a {
            Announcement::Own(f) => (f.shooter, f.kind),
            Announcement::Incoming { shooter, kind, .. } => (shooter, kind),
            _ => unreachable!(),
        };
        rows[i][10 + usize::from(kind == bot_sim::mech::Munition::Homing)] += 1;
    }
    LAST_FIRE.with(|x| x.replace(rows));
}

pub(crate) fn live11(p: &PublicState, moves: &[(usize, MoveCandidate)], out: &mut Vec<f32>) {
    let mut order: Vec<_> = (0..p.mechs.len()).collect();
    order.sort_by_key(|&i| p.mechs[i].team);
    ordered11(p, moves, &order, out)
}

fn ordered11(p: &PublicState, moves: &[(usize, MoveCandidate)], order: &[usize], out: &mut Vec<f32>) {
    use bot_sim::arrow6::Announcement;
    out.push(0.); // no historic calculations

    LAST_FIRE.with(|last| {
        let last = last.borrow();
        let known = last.len() == p.mechs.len();
        out.push(if known { -6. } else { -7. });
        for &i in order {
            let m = &p.mechs[i];
            out.extend(last.get(i).copied().unwrap_or_default().map(f32::from));
            // Only the moving side gets distances to its own pending solutions.
            let mut near = [0u16; 4];
            if !moves.is_empty() {
                for a in &p.board.incoming {
                    if let Announcement::Own(f) = a {
                        assert_eq!(f.team, p.team());
                        let h = usize::from(f.kind == bot_sim::mech::Munition::Homing);
                        let d = m.pos.distance(f.aim);
                        near[2*h] += u16::from(d == 0);
                        near[2*h+1] += u16::from(d <= if h == 0 { 1 } else { 8 });
                    }
                }
            }
            out.extend(near.map(f32::from));
            // Lasers reuse the Artemis-off bit for the RISC module. Expose
            // both meanings explicitly instead of asking the model to infer it.
            for w in 0..28 {
                out.push((w < m.num_weapons as usize && bot_sim::mek_group_d::pulses(m,w)) as u8 as f32);
            }
            for w in 0..28 {
                out.push((w < m.num_weapons as usize && m.weapons[w].artemis_v) as u8 as f32);
            }
        }
    });
    let ms: Vec<_> = order.iter().map(|&i| p.mechs[i]).collect();
    field11::write(&p.board,&ms,moves,out);
}
