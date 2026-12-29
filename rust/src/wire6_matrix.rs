// Independent, canonical request writer for the equipment state. A missing zero
// is observable when the design starts with a nonzero quantity or switch.
fn write_equipment(file: &Mech, m: &Mech) -> String {
    let mut fields = vec!["X6\t7\t2".to_string()];
    let x = m.x6();
    let mut add = |name: &str, value: String| fields.push(format!("{name}={value}"));
    if file.x6().slot_armored != [0; 8] {
        add("slot_armored", x.slot_armored.iter().map(u16::to_string).collect::<Vec<_>>().join(","));
    }
    if file.x6().harjel != [0; 8] { add("armor_hit_turn", x.armor_hit_turn.to_string()); }
    if file.x6().sys_fitted != 0 { add("sys_on", x.sys_on.to_string()); }
    if file.x6().cool_pods != 0 { add("cool_pods", x.cool_pods.to_string()); }
    if file.x6().shield_size != [0; 2] {
        add("shield_da", format!("{},{}", x.shield_da[0], x.shield_da[1]));
        add("shield_dc", format!("{},{}", x.shield_dc[0], x.shield_dc[1]));
    }
    for (name, numbers) in x.changed() {
        match name {
            "armor_half" | "structure_half" | "fired" | "heat_order" | "rhs" | "rhs_uses" |
            "blue_turns" | "shield_raised" | "turret_facing" | "turret_locked" | "pods" |
            "pods_new" | "woke" | "pd" => add(name, numbers.iter().map(u64::to_string).collect::<Vec<_>>().join(",")),
            "unjam" => add(name, "1".into()),
            _ => {}
        }
    }
    for w in 0..m.num_weapons as usize {
        let mount = m.mount(w);
        let mut field = |name: &str, v: u8| if v != 0 {
            add(&format!("w@{}.{name}", wire6_place(m, w as u8).unwrap()), v.to_string());
        };
        field("jammed", u8::from(mount.flags & MOUNT_JAMMED != 0));
        field("spent", u8::from(mount.flags & MOUNT_SPENT != 0));
        field("off", ((x.weap_off >> w) & 1) as u8);
        field("charge", mount.charge);
    }
    fields.join("\t")
}

fn cycle(file: Mech, change: impl FnOnce(&mut MechX6)) {
    let mut state = file;
    change(&mut state.x6_mut());
    let row = write_equipment(&file, &state);
    let mut snap = snap("STEP", vec![file], &[], &[]);
    for text in ["WIRE6\t2", &row, "STEP\tEnd"] {
        assert!(wire6_take(&text.split('\t').collect::<Vec<_>>(), &mut snap.meta, &mut snap.six).unwrap());
    }
    wire6_read(&mut snap).unwrap_or_else(|e| panic!("{row}: {e}"));
    assert_eq!(snap.units[0].x6(), state.x6(), "{row}");
    assert_eq!(write_equipment(&file, &snap.units[0]), row);
}

#[test]
fn roundtrip_all_24_items() {
    use bot_sim::mech::WeaponType::*;
    let gun = |kind| {
        let mut m = unit(|_| {});
        m.weapons[0].wtype = kind;
        m.weapons[0].loc = LOC_LA as u8;
        m
    };
    for (jam, clearing) in [(false,false), (true,false), (true,true)] {
        cycle(gun(RAC5), |x| {
            if jam { x.mounts[0].flags |= MOUNT_JAMMED; }
            x.unjam = u32::from(clearing);
        });
    }
    for active in [false, true] {
        for bit in [SYS_STEALTH, SYS_NULL, SYS_VOID, SYS_CHAMELEON, SYS_BLUE_SHIELD, SYS_POINT_DEFENCE] {
            let base = unit(|x| { x.sys_fitted = bit; x.sys_on = bit; });
            for turns in 0..=if bit == SYS_BLUE_SHIELD { u8::MAX } else { 0 } {
                cycle(base, |x| { x.sys_on = if active {bit} else {0}; x.blue_turns = turns; });
            }
        }
        for kind in [RocketLauncher10, RocketLauncher15, RocketLauncher20, MPod] {
            cycle(gun(kind), |x| if active { x.mounts[0].flags |= MOUNT_SPENT; });
        }
        for flag in [MOUNT_ONE_SHOT, MOUNT_IMPROVED_ONE_SHOT] {
            let mut m = gun(SRM6);
            m.x6_mut().mounts[0].flags |= flag;
            cycle(m, |x| if active { x.mounts[0].flags |= MOUNT_SPENT; });
        }
        for kind in [MGArray, LightMGArray, HeavyMGArray, Magshot, SilverBulletGauss] {
            cycle(gun(kind), |x| x.weap_off = u32::from(active));
        }
        for charge in 0..=2 {
            let mut ppc = gun(PPC);
            ppc.x6_mut().mounts[0].flags = MOUNT_CAPACITOR;
            for m in [ppc, gun(BombastLaser)] { cycle(m, |x| x.mounts[0].charge = charge); }
        }
        for kind in 1..=3 {
            for destroyed in 0..=1 {
                for used in 0..=2 {
                    let base = unit(|x| {
                        x.sys_fitted = SYS_POINT_DEFENCE;
                        x.pd[0] = PointDefence { kind, loc: 2, destroyed: 0, used: 0 };
                    });
                    cycle(base, |x| {
                        x.sys_on = if active { SYS_POINT_DEFENCE } else { 0 };
                        x.pd[0].destroyed = destroyed;
                        x.pd[0].used = used;
                    });
                }
            }
        }
        for facing in 0..6 {
            cycle(unit(|x| { x.entity_kind = QUAD; x.mounts[0].flags = MOUNT_QUAD_TURRET; }),
                |x| { x.turret_facing = facing; x.turret_locked = u8::from(active); });
        }
        for uses in 0..=255 {
            for status in [1, 2] {
                cycle(unit(|x| x.rhs = 1), |x| { x.rhs = status; x.rhs_uses = uses; x.fired = active; });
            }
        }
    }
    for mask in 0..=255 { cycle(unit(|x| x.structure_kind = 2), |x| x.structure_half = mask); }
    // A volley uses Java slot keys in the request but equipment ids on return.
    for rate in 1..=6 {
        for level in 1..=3 {
            let mut m = gun(RAC5);
            m.weapons[1].wtype = BombastLaser;
            m.num_ammo = 1;
            m.ammo[0] = bot_sim::mech::AmmoBin { wtype: RAC5, loc: LOC_LT as u8, shots: 20,
                munition: bot_sim::mech::Munition::Standard, destroyed: false };
            let k = if rate == 1 { String::new() } else { format!("\tk=4:0:{rate}") };
            let row = format!("DECL6\t7{k}\tl=5:0:{level}");
            let s = snap("FIRE", vec![m], &[], &["WIRE6\t2", &row]);
            let mut d = WeaponDeclaration { weapon_mask: 3, single_mask: u32::from(rate == 1), ..WeaponDeclaration::hold(0) };
            wire6_declared(&s, std::slice::from_mut(&mut d), &mut []).unwrap();
            assert_eq!((d.x6().shots[0], d.x6().level[1]), (rate, level));
            let out = wire6_fire(&s, 0, &d, &[Some(20), Some(21)], "FIRE".into()).unwrap();
            let prefix = if rate == 1 { "SINGLE\t20\tV6 ".into() } else { format!("V6 k=20:{rate};") };
            assert_eq!(out, format!("FIRE\t{prefix}l=21:{level}"));
        }
    }
    // Front legs travel as UNIT hits and breaches in the arm places.
    for (side, loc) in [LOC_LA, LOC_RA].into_iter().enumerate() {
        for mask in 0u16..16 {
            for flood in [false, true] {
                let mut m = unit(|x| x.entity_kind = QUAD);
                m.crits[loc][..4].copy_from_slice(&[CritSlot::Hip, CritSlot::UpperLeg, CritSlot::LowerLeg, CritSlot::Foot]);
                m.crit_counts[loc] = 4;
                let mut hits = [0; 8];
                hits[loc] = mask;
                let (armor, inside) = (m.armor, m.internal);
                damage(&Board::new_flat(8, 8), &mut m, armor, inside, hits, u8::from(flood) << loc);
                let leg = m.x6().front_leg[side];
                assert_eq!((leg.hip, leg.actuators, leg.foot, leg.flooded),
                    ((mask & 1) as u8, (mask & 6).count_ones() as u8, (mask >> 3) as u8, u8::from(flood)));
                let written = (0..4).fold(0u16, |bits, k| bits | (u16::from(m.crit_hit[loc][k]) << k));
                assert_eq!((written, m.leg_flooded(loc)), (mask, flood));
            }
        }
    }
    for mask in 0..2048 { cycle(unit(|x| x.armor_kind = ARMOR_KIND_HARDENED), |x| x.armor_half = mask); }
    for loc in 0..8 {
        for pod in 0..16 {
            for new in 0..16 {
                cycle(unit(|_| {}), |x| { x.pods[loc] = pod; x.pods_new[loc] = new; });
            }
        }
    }
    for pods in 0..=u8::MAX {
        for loc in 0..=8 {
            for order in 0..=3 {
                if (loc != 0 && order & 1 == 0) || (pods == 0 && order & 1 != 0) { continue; }
                cycle(unit(|x| { x.cool_pods = u8::MAX; x.rhs = 1; }), |x| {
                    x.cool_pods = pods; x.heat_order = (loc << 4) | order;
                });
            }
        }
    }
    for arm in 0..2 {
        for size in 1..=3 {
            for da in 0..=7 {
                for dc in 0..=25 {
                    for raised in [0, arm as u8 + 1] {
                        cycle(unit(|x| x.shield_size[arm] = size), |x| {
                            x.shield_da[arm] = da; x.shield_dc[arm] = dc; x.shield_raised = raised;
                        });
                    }
                }
            }
        }
    }
    // The active blade and kick leg live on PDECL, outside the unit record.
    use bot_sim::combat::PhysTable;
    for kind in [PhysicalKind::MeleeLeft, PhysicalKind::MeleeRight] {
        for table in [PhysTable::Full, PhysTable::Punch, PhysTable::Kick] {
            for active in [false, true] {
                let mut s = snap("PHYS", pair(|_| {}), &[], &[]);
                let mut d = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind, physical_twist: 0,
                    table, x6: PhysicalX6 { active, ..PhysicalX6::NONE } };
                if active { s.six.push(fields("WIRE6\t2")); }
                let write = |s: &Snap, d| wire6_strike(s, &s.units, d, false)
                    .unwrap_or_else(|| physical_line(s, d, false, None)).unwrap();
                let reply = write(&s, d);
                let history = reply.replacen("PHYS", "PDECL", 1);
                let row = history.split('\t').collect::<Vec<_>>();
                if !wire6_take(&row, &mut s.meta, &mut s.six).unwrap() { s.meta.push(fields(&history)); }
                d.x6 = wire6_struck(&s, 0, &s.units[0]).unwrap();
                assert_eq!(d.x6.active, active);
                assert_eq!(write(&s, d), reply);
            }
        }
    }
    roundtrip_shifts_every_facing();
}

/// Core pp.207-208. Re-import through the file, including an empty remaining mask.
#[test]
fn admit5_mask_matrix() {
    for loc in 0..8 {
        for bit in [1, 2, 16, 32] {
            let file = unit(|x| { x.slot_armored[loc] = bit; x.harjel[loc] = 2; });
            for left in [0, bit] {
                for hit in [0, 1 << loc] {
                    cycle(file, |x| { x.slot_armored[loc] = left; x.armor_hit_turn = hit; });
                }
            }
        }
    }
}

/// Core pp.78,194,196. Distinct charge orders share one path and a single choice of weapon.
#[test]
fn admit5_charge_menu_and_answer() {
    use bot_sim::{charge_dfa, melee6::{CHARGE_LANCE, CHARGE_SPIKES}, mech::MeleeWeapon};
    assert!(bot_sim::unit_file::admitted(Item::Lance) && bot_sim::unit_file::admitted(Item::Spikes));
    let mut ms = pair(|x| x.spikes = 1 << bot_sim::mech::LOC_CT);
    ms[0].melee_weapon[1] = MeleeWeapon::Lance;
    ms[0].pos = Coord::new(3, 6);
    ms[0].facing = 0;
    ms[1].id = 1;
    ms[1].moved_this_turn = true;
    let b = Board::new_flat(8, 8);
    let mut moves = vec![];
    bot_sim::movement::with_scratch(|sc| bot_sim::movement::enumerate_moves(&b, &ms, 0, sc, &mut moves));
    let mut kinds = std::collections::BTreeSet::new();
    for mv in moves.iter().filter(|mv| mv.run_path.attack() == Some((charge_dfa::CHARGE, 1))) {
        let choice = mv.x6().charge_weapon;
        kinds.insert(choice);
        let expected = if choice != 0 { format!("\tV6 w={choice}") } else { String::new() };
        assert_eq!(wire6_move(&snap("MOVE", ms.clone(), &[], &[]), 0, mv), Ok(expected));
        assert!(!routes(&b, &ms, 0, mv).is_empty());
        assert!(charge_dfa::forecast(&b, &ms, 0, mv).is_some());
    }
    assert_eq!(kinds, [0, CHARGE_LANCE, CHARGE_SPIKES].into_iter().collect());
    let lance = moves.iter().find(|m| m.x6().charge_weapon == CHARGE_LANCE).unwrap();
    let spikes = moves.iter().find(|m| m.run_path == lance.run_path && m.x6().charge_weapon == CHARGE_SPIKES).unwrap();
    assert!(!lance.same_end(spikes), "Council must not collapse the charge weapon choice");
}
