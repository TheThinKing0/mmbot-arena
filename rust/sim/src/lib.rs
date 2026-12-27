#[macro_use]
pub mod thread_number;
pub mod bot;
pub mod charge;
pub mod combat;
pub mod hex;
pub mod los;
pub mod mech;
pub mod x6;
pub mod equipment_switches;
mod equipment_rows;
pub mod unit_file;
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
pub mod spotter_plan;
pub mod fire_smoke;
pub mod equipment_rules;
pub mod ground;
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
pub mod armour6;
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
pub mod special6;
pub mod stealth6;
pub mod steps6;
pub mod struct6;
pub mod table6;
pub mod tag6;
pub mod wet6;
