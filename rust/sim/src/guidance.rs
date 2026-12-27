//! Artemis IV and V fire control (Core pp.70, 180, 192, 197, 200): +2 on the cluster roll of the linked launcher, with
//! Artemis V +3 and -1 to hit.
//!
//! The bonus needs the system's own missiles, a line of sight, and no hostile ECM at the shooter or the target.

use crate::ecm6::EcmFlags;
use crate::hex::Board;
use crate::mech::{CritSlot, Mech, MountedWeapon, Munition, MOUNT_FCS_OFF};

/// A fire-control slot whose launcher is not known yet.
pub(crate) const UNLINKED: u8 = u8::MAX;

impl MountedWeapon {
    /// The launcher's fire control can guide its missiles.
    pub const fn guided(&self) -> bool {
        let s = self.wtype.spec();
        (self.has_artemis_iv || self.artemis_v) && (s.is_lrm || s.is_srm) && !s.is_streak
    }

    /// What its fire control adds to the cluster roll.
    pub const fn guidance_bonus(&self) -> i32 {
        if self.artemis_v { 3 } else { 2 }
    }

    /// Cluster roll modifier of a direct shot outside hostile ECM.
    pub const fn clear_cluster_mod(&self) -> i32 {
        self.wtype.spec().cluster_mod as i32 + if self.guided() { self.guidance_bonus() } else { 0 }
    }
}

impl MountedWeapon {
    /// Cluster roll modifier of a shot whose guidance works or not: an ATM's own +2 goes with it (Core p.186).
    pub const fn direct_cluster_mod(&self, guided: bool) -> i32 {
        if guided {
            self.clear_cluster_mod()
        } else if self.wtype.spec().is_atm {
            0
        } else {
            self.wtype.spec().cluster_mod as i32
        }
    }
}

/// The fire control of weapon `w` guides its missiles, or the launcher guides itself (ATM). Its pilot can switch Artemis off
/// (Core pp.180, 197; E3-R2).
pub fn guides(m: &Mech, w: usize) -> bool {
    let gun = &m.weapons[w];
    gun.guided() && m.mount(w).flags & MOUNT_FCS_OFF == 0 || gun.wtype.spec().is_atm
}

/// Hostile ECM takes the bonus from guided launchers and ATMs of `a` that fire at `t`. False if `a` has none.
pub fn jammed(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech) -> bool {
    a.weapons[..a.num_weapons as usize].iter().any(|w| w.guided() || w.wtype.spec().is_atm)
        && crate::ecm6::pair(board, mechs, a, t).any()
}

/// Whether hostile ECM changes target numbers of `a`'s missiles at `t`: those of Artemis V, or at a target with a Narc pod.
pub fn ecm_counts(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech) -> bool {
    crate::narc6::carries(t, crate::narc6::HOMING) && crate::ecm6::pair(board, mechs, a, t).target()
        || a.weapons[..a.num_weapons as usize].iter().any(|w| w.artemis_v) && jammed(board, mechs, a, t)
}

/// Cluster roll modifier of weapon `w` of `a` at `t`.
pub fn cluster_mod(board: &Board, mechs: &[Mech], a: &Mech, w: usize, t: &Mech, indirect: bool) -> i32 {
    let ecm = if guides(a, w) && !indirect { crate::ecm6::pair(board, mechs, a, t) } else { EcmFlags::NONE };
    cluster_mod_in(a, w, indirect, ecm)
}

/// The same where the ECM of the attack is known.
pub fn cluster_mod_in(a: &Mech, w: usize, indirect: bool, ecm: EcmFlags) -> i32 {
    a.weapons[w].direct_cluster_mod(guides(a, w) && !indirect && !ecm.any())
}

/// Links each system to the first free launcher of its location, as MegaMek does. Reports a design whose bins leave open
/// which missiles a guided launcher fires.
pub(crate) fn link(m: &mut Mech, refused: &mut Vec<String>) {
    for loc in 0..8 {
        let mut k = 0;
        while k < m.crit_counts[loc] as usize {
            // One slot, or two of an Artemis V.
            let (five, size) = match m.crits[loc][k] {
                CritSlot::ArtemisIV(UNLINKED) => (false, 1),
                CritSlot::ArtemisV(UNLINKED) => (true, 2),
                _ => {
                    k += 1;
                    continue;
                }
            };
            let free = (0..m.num_weapons as usize).find(|&i| {
                let (w, s) = (m.weapons[i], m.weapons[i].wtype.spec());
                w.loc as usize == loc && (s.is_lrm || s.is_srm) && !s.is_streak && !w.has_artemis_iv && !w.artemis_v
            });
            match free {
                Some(i) if five => {
                    if let Some(slots) = m.crits[loc].get_mut(k..k + size) {
                        m.weapons[i].artemis_v = true;
                        slots.fill(CritSlot::ArtemisV(i as u8));
                    } else {
                        refused.push("incomplete Artemis V in last slot".into());
                    }
                }
                Some(i) => {
                    m.weapons[i].has_artemis_iv = true;
                    m.crits[loc][k] = CritSlot::ArtemisIV(i as u8);
                }
                None => refused.push(format!("Artemis {} without a launcher in its location", if five { "V" } else { "IV" })),
            }
            k += size;
        }
    }
    for i in 0..m.num_weapons as usize {
        if m.weapons[i].guided() && refresh(m, i) {
            refused.push(format!("{}: Artemis and standard missiles", m.weapons[i].wtype.spec().name));
        }
    }
}

/// Core pp.192,197. A load changes eligibility, not the physical link left by
/// link(). Never restore a system that has since taken a critical hit.
/// Return whether the design mixes capable and ordinary rounds for this system.
pub(crate) fn refresh(m: &mut Mech, w: usize) -> bool {
    let gun = m.weapons[w];
    let loc = gun.loc as usize;
    if !gun.wtype.spec().is_lrm && !gun.wtype.spec().is_srm { return false; }
    let mut iv = false;
    let mut v = 0;
    for k in 0..m.crit_counts[loc] as usize {
        if m.crit_hit[loc][k] || m.hull_breached(loc) { continue; }
        match m.crits[loc][k] {
            CritSlot::ArtemisIV(i) if i as usize == w => iv = true,
            CritSlot::ArtemisV(i) if i as usize == w => v += 1,
            _ => {}
        }
    }
    let kind = if iv { Munition::ArtemisIv } else { Munition::ArtemisV };
    let (mut capable, mut other) = (false, false);
    if crate::table6::one_shot(m, w) {
        capable = crate::munition6::integral(m, w) == kind;
    } else if iv || v == 2 {
        for (i, b) in m.ammo[..m.num_ammo as usize].iter().enumerate() {
            if (b.wtype == gun.wtype || gun.wtype.loads().contains(&b.wtype))
                && (m.x6().torpedo_bins >> i & 1 == 1) == crate::table6::is_torpedo(m, w) {
                capable |= b.munition == kind;
                other |= b.munition != kind;
            }
        }
    }
    m.weapons[w].has_artemis_iv = iv && capable;
    m.weapons[w].artemis_v = v == 2 && capable;
    capable && other
}
