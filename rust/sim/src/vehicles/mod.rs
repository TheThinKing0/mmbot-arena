//! Full-sheet ground actors. The targets lane owns hit tables and victim effects.
#[cfg(test)]
mod checks;
pub mod design;
pub mod flight;
#[cfg(test)]
mod flight_checks;
pub mod plan;
pub mod round;
pub mod rules;
pub mod sideslip;
