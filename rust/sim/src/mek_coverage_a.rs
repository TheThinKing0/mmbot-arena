//! Group A equipment used outside Core. BOT_MEKS_A=0 refuses it for the process.

use crate::mech::{CritSlot, Mech};
use crate::unit_file::{new, Builder, Item, Part};

pub(crate) const FUEL_BLAST: u32 = 20;

pub(super) fn add_admitted(items: &mut Vec<Item>) {
    if crate::mek_groups::on("BOT_MEKS_A") {
        items.extend([
            Item::AdvancedSinks,
            Item::IndustrialMek,
            Item::UnloadedWorkGear,
            Item::ExtendedFuelTank,
        ]);
    }
}

pub(super) fn register_slots(table: &mut Builder) {
    let sinks = new(Item::AdvancedSinks);
    table.add(sinks, "laserheatsink cllaserheatsink 1compactheatsink ~1compactheatsink", Part::Sink);
    table.add(sinks, "2compactheatsinks ~2compactheatsinks", Part::Slot(CritSlot::CompactPair));
    table.add(
        new(Item::UnloadedWorkGear),
        "dumperfront dumperrear dumperleft dumperright fluidsuctionsystemlightmech lightfluidsuctionsystemmech",
        Part::Slot(CritSlot::Inert),
    );
    table.add(
        new(Item::ExtendedFuelTank),
        "extendedfueltank extendedfueltank1ton extendedfueltank05tons extendedfueltank15tons extendedfueltank2tons \
         extendedfueltank25tons extendedfueltank3tons extendedfueltank35tons extendedfueltank4tons",
        Part::Slot(CritSlot::ExtendedFuelTank(0)),
    );
}

/// TechManual p.244 and MegaMek's `Engine` table. MegaMek sizes the tank
/// from the engine, even when an old MTF lookup name includes a tonnage.
fn fuel_slots(engine: &str, engine_word: &str) -> Option<usize> {
    const ENGINE_QUARTER_TONS: [u16; 101] = [
        0, 1, 2, 2, 2, 2, 4, 4, 4, 4, 6, 6, 6, 8, 8, 8, 10, 10, 12, 12, 12, 14, 14, 16, 16, 16, 18,
        18, 20, 20, 22, 22, 24, 24, 24, 28, 28, 30, 30, 32, 34, 34, 36, 38, 40, 40, 42, 44, 46, 48,
        50, 52, 54, 56, 58, 62, 64, 66, 70, 72, 76, 78, 82, 86, 90, 94, 98, 102, 108, 114, 118,
        126, 132, 138, 146, 154, 164, 174, 184, 196, 210, 226, 244, 266, 290, 318, 350, 388, 430,
        478, 534, 600, 674, 760, 858, 972, 1102, 1252, 1424, 1622, 1850,
    ];
    let rating = engine.split_whitespace().next()?.parse::<usize>().ok()?;
    let base = usize::from(*ENGINE_QUARTER_TONS.get(rating.div_ceil(5))?);
    let half_tons = match engine_word {
        "fusionengine" => base.div_ceil(2),
        "xlengine" => base.div_ceil(4),
        "lightengine" => (base * 3).div_ceil(8),
        "compactengine" => (base * 3).div_ceil(4),
        "xxlengine" | "largexxlengine" => base.div_ceil(6),
        "iceengine" | "internalcombustionengine" => base,
        "fuelcellengine" => (base * 3).div_ceil(5),
        "fissionengine" => (base * 7).div_ceil(8).max(10),
        _ => return None,
    };
    let slots = half_tons.div_ceil(20);
    (slots > 0 && slots <= 12).then_some(slots)
}

/// The MTF lists a fuel tank once per critical slot. Every mount fits in one
/// location and takes the engine's computed number of consecutive slots.
pub(super) fn link_fuel_tanks(
    m: &mut Mech,
    engine: &str,
    engine_word: &str,
) -> Result<(), &'static str> {
    if !m
        .crits
        .iter()
        .flatten()
        .any(|s| matches!(s, CritSlot::ExtendedFuelTank(_)))
    {
        return Ok(());
    }
    let width = fuel_slots(engine, engine_word).ok_or("cannot size extended fuel tank")?;
    for slots in &mut m.crits {
        let mut start = 0;
        while start < slots.len() {
            if slots[start] != CritSlot::ExtendedFuelTank(0) {
                start += 1;
                continue;
            }
            let mount = slots
                .get_mut(start..start + width)
                .ok_or("incomplete extended fuel tank")?;
            if !mount.iter().all(|&s| s == CritSlot::ExtendedFuelTank(0)) {
                return Err("incomplete extended fuel tank");
            }
            mount.fill(CritSlot::ExtendedFuelTank(start as u8));
            start += width;
        }
    }
    Ok(())
}

/// Hitting another slot of an already hit tank cannot produce a second blast.
pub(crate) fn fuel_available(m: &Mech, loc: usize, first: u8) -> bool {
    !m.hull_breached(loc)
        && !m.leg_flooded(loc)
        && !m.crits[loc]
            .iter()
            .zip(&m.crit_hit[loc])
            .any(|(&slot, &hit)| hit && slot == CritSlot::ExtendedFuelTank(first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::{apply_single_crit, live_spent_crit};
    use crate::hex::Board;
    use crate::mech::{LOC_LA, LOC_LT, LOC_RT};
    use crate::rng::Rng;
    use crate::unit_file::parse_admitting;

    const MTF: &str = include_str!("../tests/fixtures/group_a.mtf");
    const ITEMS: &[Item] = &[Item::ExtendedFuelTank, Item::UnloadedWorkGear];

    #[test]
    fn admission_requires_each_family_and_preserves_slot_layout() {
        for items in [&[][..], &ITEMS[..1], &ITEMS[1..]] {
            assert!(parse_admitting(MTF, 0, 0, items).is_err());
        }
        let m = parse_admitting(MTF, 0, 0, ITEMS).unwrap();
        assert_eq!(m.crits[LOC_LA][4], CritSlot::Inert);
        assert_eq!(m.crits[LOC_RT][0], CritSlot::Inert);
        assert_eq!(&m.crits[LOC_LT][..2], &[CritSlot::ExtendedFuelTank(0); 2]);
        assert!(parse_admitting(
            &MTF.replacen("Extended Fuel Tank", "-Empty-", 1),
            0,
            0,
            ITEMS
        )
        .is_err());
    }

    #[test]
    fn groups_match_fusion_ice_and_fuel_cell_engine_sizing() {
        assert_eq!(fuel_slots("300 Fusion Engine", "fusionengine"), Some(2));
        assert_eq!(fuel_slots("100 ICE Engine", "iceengine"), Some(1));
        assert_eq!(
            fuel_slots("320 Fuel Cell Engine", "fuelcellengine"),
            Some(3)
        );
        let file = MTF.replace(
            "Extended Fuel Tank\n-Empty-\n-Empty-",
            "Extended Fuel Tank\nExtended Fuel Tank\nExtended Fuel Tank",
        );
        let m = parse_admitting(&file, 0, 0, ITEMS).unwrap();
        assert_eq!(
            &m.crits[LOC_LT][..4],
            &[
                CritSlot::ExtendedFuelTank(0),
                CritSlot::ExtendedFuelTank(0),
                CritSlot::ExtendedFuelTank(2),
                CritSlot::ExtendedFuelTank(2)
            ]
        );
    }

    #[test]
    fn same_slots_and_critical_orders_as_megamek() {
        let mut m = parse_admitting(MTF, 0, 0, ITEMS).unwrap();
        let board = Board::new_flat(2, 2);
        let mut rng = Rng::new(1);
        let internal = m.internal;
        apply_single_crit(&board, &mut m, LOC_RT, 0, false, &mut rng);
        assert!(m.crit_hit[LOC_RT][0]);
        assert_eq!(m.internal, internal);
        assert_eq!(m.pilot_hits, 0);
        for slot in 0..2 {
            apply_single_crit(&board, &mut m, LOC_LT, slot, false, &mut rng);
            assert!(m.crit_hit[LOC_LT][slot]);
            assert_eq!(m.internal[LOC_LT], 1);
            assert_eq!(m.pilot_hits, 1);
        }
        apply_single_crit(&board, &mut m, LOC_LA, 4, false, &mut rng);
        assert!(m.crit_hit[LOC_LA][4]);
        assert_eq!(m.internal[LOC_LA], internal[LOC_LA]);
        assert_eq!(m.pilot_hits, 1);
    }

    #[test]
    fn live_mask_does_not_repeat_a_recorded_explosion() {
        let mut m = parse_admitting(MTF, 0, 0, ITEMS).unwrap();
        let board = Board::new_flat(2, 2);
        let internal = m.internal;
        live_spent_crit(&board, &mut m, LOC_LT, 1);
        assert!(m.crit_hit[LOC_LT][1]);
        assert!(!fuel_available(&m, LOC_LT, 0));
        assert_eq!(m.internal, internal);
        assert_eq!(m.pilot_hits, 0);
    }

    #[test]
    fn a_breached_tank_does_not_explode() {
        let mut m = parse_admitting(MTF, 0, 0, ITEMS).unwrap();
        let board = Board::new_flat(2, 2);
        crate::combat::live_flood_hull(&mut m, LOC_LT);
        apply_single_crit(&board, &mut m, LOC_LT, 0, false, &mut Rng::new(1));
        assert_eq!(m.internal[LOC_LT], 21);
        assert_eq!(m.pilot_hits, 0);
    }
}
