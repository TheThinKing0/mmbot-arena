// These known types occur on the newly admitted sheets but are absent from
// the historical feature library. Retain the live base and state, and omit
// that library's optional calculations. Other unknown variants still fail.
fn outside_pin(units: &[bot_sim::mech::Mech]) -> bool {
    use bot_sim::mech::{CritSlot as C, WeaponType as W};
    let unsupported = |w| matches!(w, W::ProtoAC8 | W::ClanRAC2 | W::HeavyMGArray | W::HeavyRifle |
        W::HeavyFlamer | W::Thunderbolt5 | W::Thunderbolt10 | W::RocketLauncher10 | W::RocketLauncher15);
    units.iter().any(|m| {
        m.weapons.iter().any(|w| unsupported(w.wtype)) ||
        m.ammo.iter().any(|a| unsupported(a.wtype)) ||
        m.crits.iter().flatten().any(|slot| matches!(slot,
            C::Inert | C::Capacitor(_) | C::Talon(_) | C::StealthSystem(_) | C::CoolantPod |
            C::PartialWing | C::QuadTurret | C::ExtendedFuelTank(_) | C::CompactPair |
            C::DisabledSink | C::DisabledPair))
    })
}

// Layout 11 appends a sparse unit block to each projected layout 10 row.
// The mask is exact in f32 for the 16-unit transport. No private orders.
fn record_mek_a(board: &bot_sim::hex::Board, units: &[bot_sim::mech::Mech], out: &mut Vec<f32>) {
    use bot_sim::industrial::{ICE, FUEL_CELL, FISSION};
    use bot_sim::mech::CritSlot;
    assert!(units.len() <= 16);
    let start = out.len();
    out.push(0.);
    let mut present = 0u16;
    for (i, m) in units.iter().enumerate() {
        if !m.alive { continue; }
        let x = m.x6();
        let depth = if m.walk_on == 0 && board.in_bounds(m.pos) && !bot_sim::charge_dfa::airborne(m) {
            board.get(m.pos).water
        } else { 0 };
        if x.mek_a_v1 == [0; 3] && x.sinks_off == 0 && depth == 0 { continue; }
        let flag = |v| u8::from(v);
        // Same order as layout11.COLUMNS. No raw enum or bitmask is a feature.
        let fields = [
            flag(x.drive() == ICE), flag(x.drive() == FUEL_CELL), flag(x.drive() == FISSION),
            flag(x.industrial()), flag(x.commercial()), flag(x.sealed()),
            flag(x.industrial_fire() == 1), flag(x.industrial_fire() == 2),
            flag(x.laser_sinks()), flag(x.compact_sinks()), x.sinks_off,
            flag(x.stalled()), flag(x.stall_new()), flag(x.thermal_shutdown()),
            flag(x.industrial_crit()), x.levels_fallen(), flag(x.water_entry()),
            flag(x.water_due()), depth, flag(depth >= 2 || depth == 1 && m.prone),
        ];
        present |= 1 << i;
        out.extend(fields.map(f32::from));
        for (loc, slots) in m.crits.iter().enumerate() {
            let working = x.sinks_off > 0 && m.internal[loc] > 0 && !m.bins_flooded(loc);
            out.extend(slots.iter().enumerate().map(|(k, slot)| {
                let off = matches!(slot, CritSlot::DisabledSink | CritSlot::DisabledPair);
                f32::from(flag(working && off && !m.crit_hit[loc][k]))
            }));
        }
    }
    out[start] = f32::from(present);
}
