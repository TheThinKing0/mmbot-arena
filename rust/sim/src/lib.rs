#[macro_use]
pub mod thread_number;
pub mod bot;
pub mod charge;
pub mod combat;
pub mod c3net6;
mod design_name;
pub mod rows;
pub mod hex;
pub mod core_weather;
pub mod multi_fire;
pub mod standalone_spot;
pub mod los;
pub mod mech;
pub mod big_meks;
pub mod mek_c;
pub mod mek_turrets;
pub mod mek_group_d;
pub mod mek_mortars;
pub mod x6;
pub mod equipment_switches;
mod equipment_rows;
pub mod mek_groups;
mod mek_b_weapons;
mod mek_b_tools;
pub mod mek_b_records;
pub mod unit_file;
mod mek_coverage_a;
pub mod industrial;
#[cfg(test)]
mod mek_a_checks;
#[cfg(test)]
mod meks_on_checks;
pub mod unit;
pub mod unit_rules;
pub mod unit_wire;
pub mod blk;
pub mod vehicles;
pub mod other_targets;
pub mod battle_armor;
pub mod movement;
pub mod mtf;
pub mod queen_bot;
pub mod queen_planner;
pub mod rng;
pub mod displace;
pub mod move_window;
pub mod move_rules;
pub mod attack_rules;
pub mod charge_dfa;
pub mod game_rules;
pub mod move_paths;
mod menu_memo;
pub mod spotter_plan;
pub mod fire_smoke;
mod floating_crits;
pub mod equipment_rules;
pub mod ground;

/// Release safeguards shared by the simulator and the native turn planners.
pub fn stability() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BOT_STABILITY").as_deref() == Ok("1"))
}
pub mod mines6;
pub mod map_entry;
pub mod alternating_turns;
pub mod boosters;
pub mod direct;
pub mod kill_rolls;
pub mod fall_risk;

pub mod phase_history;
mod split_weapons;
pub mod guidance;
pub mod aim_plan;
pub mod ap_worth;
pub mod aiming;
pub mod probe;
mod jump_jets;
pub mod keyed_dice;
pub mod loads;
pub mod battle_value;
mod load_worth;
pub mod heat_worth;
#[cfg(test)]
mod aim_plan_checks;
#[cfg(test)]
mod batch_three_checks;
#[cfg(test)]
mod review_batch_three;
#[cfg(test)]
mod new_design_checks;
#[cfg(test)]
mod leg_bins_checks;
pub mod ac6;
pub mod area6;
pub mod artillery_plan;
pub mod artillery_log;
pub mod target6;
pub mod arrow6;
pub mod arrow_payload;
pub mod armour6;
pub mod bld6;
pub mod bldbridge6;
pub mod bldburn6;
pub mod bldcalc6;
pub mod bldcivil6;
pub mod bldfall6;
pub mod bldfire6;
pub mod bldhit6;
pub mod bldload6;
pub mod bldmove6;
pub mod bldsight6;
pub mod bldwire6;
pub mod build6;
pub mod cooling6;
pub mod ecm6;
pub mod fire6;
pub mod gear6;
pub mod heat6;
pub mod melee6;
pub mod munition6;
pub mod narc6;
pub mod pd6;
pub mod quad6;
pub mod sinks6;
pub mod shot_order;
pub mod special6;
pub mod stealth6;
pub mod steps6;
pub mod struct6;
pub mod table6;
pub mod tag6;
pub mod wet6;
pub mod dfahex6;
pub mod terrain6;
