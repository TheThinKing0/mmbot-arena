//! Artemis IV fire control (Core pp.70, 180, 192, 197, 200): +2 on the cluster roll of the linked launcher.
//!
//! The bonus needs Artemis IV missiles, a line of sight, and no hostile ECM at the shooter or the target.

use crate::combat::is_under_enemy_ecm;
use crate::hex::Board;
use crate::mech::{CritSlot, Mech, MountedWeapon, Munition};

/// A fire-control slot whose launcher is not known yet.
pub(crate) const UNLINKED: u8 = u8::MAX;

impl MountedWeapon {
    /// The launcher's fire control can guide its missiles.
    pub const fn guided(&self) -> bool {
        let s = self.wtype.spec();
        self.has_artemis_iv && (s.is_lrm || s.is_srm) && !s.is_streak
    }

    /// Cluster roll modifier of a direct shot outside hostile ECM.
    pub const fn clear_cluster_mod(&self) -> i32 {
        self.wtype.spec().cluster_mod as i32 + if self.guided() { 2 } else { 0 }
    }
}

/// Hostile ECM takes the bonus from guided launchers of `a` that fire at `t`. False if `a` has none.
pub fn jammed(board: &Board, mechs: &[Mech], a: &Mech, t: &Mech) -> bool {
    a.weapons[..a.num_weapons as usize].iter().any(|w| w.guided())
        && (is_under_enemy_ecm(board, mechs, a.team, t.pos) || is_under_enemy_ecm(board, mechs, a.team, a.pos))
}

/// Cluster roll modifier of weapon `w` of `a` at `t`.
pub fn cluster_mod(board: &Board, mechs: &[Mech], a: &Mech, w: usize, t: &Mech, indirect: bool) -> i32 {
    let m = a.weapons[w];
    if m.guided() && !indirect && !jammed(board, mechs, a, t) {
        m.clear_cluster_mod()
    } else {
        i32::from(m.wtype.spec().cluster_mod)
    }
}

/// Links each system to the first free launcher of its location, as MegaMek does. Reports a design whose bins leave open
/// which missiles a guided launcher fires.
pub(crate) fn link(m: &mut Mech, refused: &mut Vec<String>) {
    for loc in 0..8 {
        for k in 0..m.crit_counts[loc] as usize {
            if m.crits[loc][k] != CritSlot::ArtemisIV(UNLINKED) {
                continue;
            }
            let free = (0..m.num_weapons as usize).find(|&i| {
                let (w, s) = (m.weapons[i], m.weapons[i].wtype.spec());
                w.loc as usize == loc && (s.is_lrm || s.is_srm) && !s.is_streak && !w.has_artemis_iv
            });
            match free {
                Some(i) => {
                    m.weapons[i].has_artemis_iv = true;
                    m.crits[loc][k] = CritSlot::ArtemisIV(i as u8);
                }
                None => refused.push("Artemis IV without a launcher in its location".into()),
            }
        }
    }
    let n = m.num_ammo as usize;
    for i in 0..m.num_weapons as usize {
        let w = m.weapons[i];
        if !w.has_artemis_iv {
            continue;
        }
        let bins = m.ammo[..n].iter().filter(|b| b.wtype == w.wtype);
        let capable = bins.clone().filter(|b| b.munition == Munition::ArtemisIv).count();
        if capable == 0 {
            m.weapons[i].has_artemis_iv = false; // Core p.197: other missiles gain nothing
        } else if capable != bins.count() {
            refused.push(format!("{}: Artemis IV and standard missiles", w.wtype.spec().name));
        }
    }
}
