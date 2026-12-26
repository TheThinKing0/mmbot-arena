//! Artemis IV and V fire control (Core pp.70, 180, 192, 197, 200): +2 on the cluster roll of the linked launcher, with
//! Artemis V +3 and -1 to hit.
//!
//! The bonus needs the system's own missiles, a line of sight, and no hostile ECM at the shooter or the target.

use crate::combat::is_under_enemy_ecm;
use crate::hex::Board;
use crate::mech::{CritSlot, Mech, MountedWeapon, Munition};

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

/// Hostile ECM takes the bonus from guided launchers and ATMs of `a` that fire at `t`. False if `a` has none.
pub fn jammed(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech) -> bool {
    a.weapons[..a.num_weapons as usize].iter().any(|w| w.guided() || w.wtype.spec().is_atm)
        && (is_under_enemy_ecm(board, mechs, a.team, t.pos) || is_under_enemy_ecm(board, mechs, a.team, a.pos))
}

/// Whether hostile ECM changes target numbers of `a`'s missiles at `t`: those of Artemis V, or at a target with a Narc pod.
pub fn ecm_counts(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech) -> bool {
    t.narc_attached && is_under_enemy_ecm(board, mechs, a.team, t.pos)
        || a.weapons[..a.num_weapons as usize].iter().any(|w| w.artemis_v) && jammed(board, mechs, a, t)
}

/// Cluster roll modifier of weapon `w` of `a` at `t`.
pub fn cluster_mod(board: &Board, mechs: &[Mech], a: &Mech, w: usize, t: &Mech, indirect: bool) -> i32 {
    let m = a.weapons[w];
    let guides = m.guided() || m.wtype.spec().is_atm;
    m.direct_cluster_mod(guides && !indirect && !jammed(board, mechs, a, t))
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
    let n = m.num_ammo as usize;
    for i in 0..m.num_weapons as usize {
        let w = m.weapons[i];
        if !w.has_artemis_iv && !w.artemis_v {
            continue;
        }
        let bins = m.ammo[..n].iter().filter(|b| b.wtype == w.wtype || w.wtype.loads().contains(&b.wtype));
        let capable = bins.clone().filter(|b| b.munition == if w.artemis_v { Munition::ArtemisV } else { Munition::ArtemisIv }).count();
        if capable == 0 {
            (m.weapons[i].has_artemis_iv, m.weapons[i].artemis_v) = (false, false); // Core p.197: other missiles gain nothing
        } else if capable != bins.count() {
            refused.push(format!("{}: Artemis and standard missiles", w.wtype.spec().name));
        }
    }
}
