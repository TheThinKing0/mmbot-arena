//! Limits of the release reader and its extended records. Each bot process
//! reads one setting for its entire lifetime, including cached designs.
use std::sync::OnceLock;

pub const OLD_WEAPONS: usize = 20;
pub const OLD_BINS: usize = 12;

pub fn wide() -> bool {
    static WIDE: OnceLock<bool> = OnceLock::new();
    *WIDE.get_or_init(|| crate::mek_groups::on("BOT_MEK_B_WIDE"))
}

pub fn weapons() -> usize {
    if wide() { crate::mech::MAX_WEAPONS } else { OLD_WEAPONS }
}

pub fn bins() -> usize {
    if wide() { crate::mech::MAX_AMMO_BINS } else { OLD_BINS }
}

pub fn movement() -> u8 {
    if wide() { crate::movement::RunPath::MAX_MP } else { 32 }
}
