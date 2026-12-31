// L11.2. Input is the already projected movement or post-resolution view.
// The same source is compiled against the 0.1.4 replay library and the live league.
mod field11 {
    use bot_sim::{hex::{Board, Coord}, mech::*, movement::MoveCandidate};

    fn bits(out: &mut Vec<f32>, value: u32, width: usize) {
        out.extend((0..width).map(|k| ((value >> k) & 1) as f32));
    }
    fn kind(out: &mut Vec<f32>, value: u8, width: u8) {
        assert!(value <= width);
        out.extend((1..=width).map(|k| u8::from(value == k) as f32));
    }

    #[cfg(not(legacy014))]
    fn site(b: &Board, c: Coord, stand: u8, out: &mut Vec<f32>) {
        if !b.in_bounds(c) { out.extend([0.; 24]); return; }
        let h = b.site(c);
        kind(out, stand, 4);
        kind(out, h.bld.class, 6);
        kind(out, h.bld.kind, 2);
        out.extend([bot_sim::bld6::floor_at(b, c, stand) as f32, h.bld.levels as f32,
            h.bld.deck as f32, h.bld.doomed as f32, h.bld.heat as f32, h.rapids as f32]);
        // Signed sentinels preserve both unknown states. Version this codec before adoption.
        let exits = bot_sim::bldmove6::surface(h, stand).exits;
        match exits {
            bot_sim::x6::EXITS_UNKNOWN => out.extend([-1.; 6]),
            bot_sim::x6::NO_EXITS => out.extend([-2.; 6]),
            value => bits(out, value as u32, 6),
        }
    }

    #[cfg(not(legacy014))]
    fn current(b: &Board, m: &Mech, out: &mut Vec<f32>) {
        let x = m.x6();
        assert!(x.entity_kind <= 2 && x.big_version <= 1);
        let e = x.status();
        out.extend([m.is_tripod() as u8, m.is_superheavy() as u8, m.height_levels(),
            x.center_leg[0], x.center_leg[1], x.center_leg[2], x.center_leg[4], x.center_leg[5],
            x.crew_hits[0], x.crew_hits[1], x.crew_hits[2], x.backup_tech as u8,
            m.weather.wind_psr, m.weather.core_wind as u8, e.tsemp_hits, e.tsemp_fired as u8,
            e.taser_lock, e.taser_turns, e.taser_penalty, x.prototype_jets, x.prototype_sinks,
            x.prototype_leg_sinks, x.industrial_tsm as u8, x.jump_booster, x.tracked as u8,
            x.external_cooling].map(f32::from));
        out.push(m.weather.extreme as f32);
        kind(out, e.tsemp_effect, 3);
        for a in [x.center_leg[3], x.center_leg[6]] { bits(out, a as u32, 6); }
        for a in [x.crew_down, x.crew_pending, x.crew_new_ko] { bits(out, a as u32, 3); }
        for a in x.center_pods { bits(out, a as u32, 4); }
        bits(out, (x.mek_c1 >> 12) as u32, 4);
        bits(out, (x.mek_c2 >> 2) as u32, 6);
        bits(out, x.patchwork as u32, 8);
        bits(out, x.torso_tools as u32, 2);
        bits(out, x.rear_tools as u32, 2);
        site(b, m.pos, x.stand, out);
    }

    fn unit(b: &Board, m: &Mech, out: &mut Vec<f32>) {
        let x = m.x6();
        #[cfg(legacy014)]
        assert!(x.entity_kind <= 1);
        let h = if b.in_bounds(m.pos) { b.get(m.pos) } else { Default::default() };
        #[cfg(legacy014)] let wind = 0;
        #[cfg(not(legacy014))] let wind = h.wind as u8;
        out.extend([m.is_quad() as u8, m.spotting as u8, m.tagged.is_some() as u8,
            x.tag_used as u8, x.tag_posture as u8, x.turret_locked, x.sinks_off,
            x.cool_pods, x.rhs_uses, x.wing_hits, x.scm_hits, x.blue_turns,
            x.vibro_heat, x.bin_heat, h.snow as u8, h.rain as u8, wind].map(f32::from));
        out.extend(m.weather.shots.map(f32::from));
        out.extend([m.weather.balance, m.weather.cooling, m.weather.gravity].map(f32::from));
        for (v, n) in [(x.turret_facing,5), (x.ecm_kind,5), (x.gyro_kind,1),
                        (x.structure_kind,2), (x.armor_kind,8), (x.rhs,2), (x.wing,2),
                        (x.scm,2), (x.shield_raised,2), (x.charge_weapon,2)] { kind(out,v,n); }
        for v in m.melee_weapon { kind(out,v as u8,21); }
        for v in [x.sys_fitted,x.sys_on] { bits(out,v as u32,8); }
        for v in [x.structure_half,x.aes,x.spikes] { bits(out,v as u32,8); }
        bits(out,x.armor_half as u32,11);
        for v in [x.torpedo_bins,x.half_bins] { bits(out,v as u32,16); }
        for f in x.front_leg { out.extend([f.hip,f.actuators,f.foot,f.flooded].map(f32::from)); }
        for j in 0..2 {
            bits(out,x.talon[j] as u32,2);
            kind(out,x.shield_size[j],3);
            out.extend([x.shield_da[j] as f32,x.shield_dc[j] as f32]);
        }
        for j in 0..8 {
            kind(out,x.harjel[j],3);
            out.push(x.slot_armored[j].count_ones() as f32);
            bits(out,x.pods[j] as u32,4);
            bits(out,x.pods_new[j] as u32,4);
        }
        for d in x.pd {
            kind(out,d.kind,3);
            out.extend([d.destroyed as f32,d.used as f32]);
        }
        bits(out,x.pd_rear as u32,4);
        bits(out,x.pd_off as u32,4);
        #[cfg(not(legacy014))]
        current(b,m,out);
        #[cfg(legacy014)]
        out.extend([0.; 105]);

        // Keep the extra slots in the same order and units as the base equipment rows.
        for j in 20..28 {
            if j >= m.num_weapons as usize { out.extend([0.;10]); continue; }
            let w = m.weapons[j];
            out.extend([w.wtype as usize as f32 + 1., w.loc as f32, w.rear_mounted as u8 as f32,
                m.weapon_ready(j) as u8 as f32, w.destroyed as u8 as f32, w.ac_damaged as u8 as f32,
                w.has_artemis_iv as u8 as f32, w.has_apollo as u8 as f32,
                if w.wtype.spec().uses_ammo { m.ammo_for(w.wtype).min(200) as f32 } else { -1. },0.]);
        }
        for j in 12..16 {
            if j >= m.num_ammo as usize { out.extend([0.;5]); continue; }
            let a = m.ammo[j];
            out.extend([a.wtype as usize as f32 + 1.,a.munition as u8 as f32,a.loc as f32,
                a.shots as f32,a.destroyed as u8 as f32]);
        }
        for j in 0..28 {
            if j >= m.num_weapons as usize { out.extend([0.;16]); continue; }
            let w = x.mounts[j];
            bits(out,w.flags as u32,11);
            out.extend([w.charge as f32, (w.group != 0) as u8 as f32, ((x.weap_off >> j)&1) as f32,
                bot_sim::munition6::integral(m,j) as u8 as f32, (m.weapons[j].loc == 8) as u8 as f32]);
        }
    }

    pub fn write(b: &Board, ms: &[Mech], moves: &[(usize,MoveCandidate)], out: &mut Vec<f32>) {
        #[cfg(legacy014)]
        out.push(0.); // no industrial state in this release
        #[cfg(not(legacy014))]
        super::record_mek_a(b, ms, out);
        for m in ms {
            let at = out.len();
            unit(b,m,out);
            assert_eq!(out.len()-at, FIELD_WIDTH);
        }
        for &(_, ref mv) in moves {
            let x = mv.x6();
            out.push(x.unjam as u8 as f32);
            kind(out,x.charge_weapon,2);
            #[cfg(not(legacy014))]
            site(b,mv.dest,x.stand,out);
            #[cfg(legacy014)]
            out.extend([0.;24]);
        }
    }
    const FIELD_WIDTH: usize = 1000;
    const CURRENT: usize = 72;
    const INDUSTRIAL: usize = 116;

    /// Dense view of the extension after the optional calculated payload.
    /// Read only this row, leaving the caller positioned at the next header.
    pub struct Row {
        pub current: bool,
        pub known_history: bool,
        pub industrial: Vec<[u8; INDUSTRIAL]>,
        pub unit: Vec<[i16; CURRENT + FIELD_WIDTH]>,
        pub destination: Vec<[i16; 27]>,
    }

    fn take<const N: usize>(src: &mut &[f32]) -> Result<[i16; N], &'static str> {
        let (row, rest) = src.split_at_checked(N).ok_or("truncated field")?;
        if row.iter().any(|&x| x.abs() > 2048. || x.to_bits() != (x as i16 as f32).to_bits()) {
            return Err("noncanonical field number");
        }
        *src = rest;
        Ok(std::array::from_fn(|j| row[j] as i16))
    }

    pub fn read(src: &mut &[f32], n: usize, k: usize) -> Result<Row, &'static str> {
        if !(1..=16).contains(&n) || k > src.len()/27 { return Err("field dimensions"); }
        let current = matches!(src.first(), Some(-1. | -6. | -7.));
        let known_history = matches!(src.first(), Some(-1. | -6.));
        let mut unit = vec![[0; CURRENT + FIELD_WIDTH]; n];
        if current {
            *src = &src[1..];
            for row in &mut unit {
                let fields = take::<CURRENT>(src)?;
                if fields.iter().any(|&x| x < 0) || fields[16..].iter().any(|&x| x > 1) {
                    return Err("invalid current block");
                }
                row[..CURRENT].copy_from_slice(&fields);
            }
        }
        let (&word, rest) = src.split_first().ok_or("missing industrial mask")?;
        let mask = word as usize;
        if mask >= 1 << n || word.to_bits() != (mask as f32).to_bits() { return Err("industrial mask"); }
        *src = rest;
        let mut industrial = vec![[0; INDUSTRIAL]; n];
        for (i, row) in industrial.iter_mut().enumerate() {
            if mask & (1 << i) == 0 { continue; }
            let fields = take::<INDUSTRIAL>(src)?;
            if fields.iter().all(|&x| x == 0) || fields.iter().any(|&x| !(0..=255).contains(&x)) {
                return Err("invalid industrial row");
            }
            *row = fields.map(|x| x as u8);
        }
        for row in &mut unit {
            let fields = take::<FIELD_WIDTH>(src)?;
            for gun in fields[452..532].chunks_exact(10) {
                if (gun[0] == 0 && gun.iter().any(|&v| v != 0)) || !(0..=236).contains(&gun[0]) { return Err("invalid gun"); }
            }
            for bin in fields[532..552].chunks_exact(5) {
                if (bin[0] == 0 && bin.iter().any(|&v| v != 0)) || !(0..=236).contains(&bin[0]) || !(0..64).contains(&bin[1]) { return Err("invalid bin"); }
            }
            for mount in fields[552..].chunks_exact(16) {
                if [12,13,15].iter().any(|&i| !(0..2).contains(&mount[i])) || !(0..32).contains(&mount[14]) || mount[..11].iter().any(|&x| !(0..2).contains(&x)) {
                    return Err("invalid mount");
                }
            }
            row[CURRENT..].copy_from_slice(&fields);
        }
        let destination: Vec<[i16; 27]> = (0..k).map(|_| take::<27>(src)).collect::<Result<_,_>>()?;
        for row in &destination {
            if row[..15].iter().any(|&x| !(0..2).contains(&x))
                || [(1,3),(3,7),(7,13),(13,15)].iter().any(|&(a,b)| row[a..b].iter().sum::<i16>() > 1) {
                return Err("invalid destination");
            }
        }
        Ok(Row { current, known_history, industrial, unit, destination })
    }
}
