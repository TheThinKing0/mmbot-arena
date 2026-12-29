//! Jump jets, standard and improved (Core pp.45, 98, 253).

use crate::mech::{CritSlot, Mech};

impl Mech {
    /// Heat of a jump of `hexes` (Core p.45): one a hex, with improved jets half of that rounded up; at least 3.
    #[inline]
    pub fn jump_heat(&self, hexes: u8) -> u8 {
        if self.has_mechanical_jump() { return 0; }
        if self.x6().prototype_jets == 2 { return hexes.saturating_mul(2).max(6); }
        (if self.improved_jets { hexes.div_ceil(2) } else { hexes }).max(3)
    }

    /// Slots of one jet. The slots of an improved jet follow each other.
    fn jet_slots(&self) -> usize {
        1 + usize::from(self.improved_jets)
    }

    /// The first slot of the jet that holds `slot` of location `loc`.
    fn jet_start(&self, loc: usize, slot: usize) -> usize {
        let before = self.crits[loc][..slot].iter().filter(|&&c| c == CritSlot::JumpJet).count();
        slot - before % self.jet_slots()
    }

    fn jet_works(&self, loc: usize, start: usize) -> bool {
        !self.crit_hit[loc][start..start + self.jet_slots()].contains(&true)
    }

    /// Working jets in location `loc`.
    pub fn working_jets(&self, loc: usize) -> u8 {
        (0..self.crit_counts[loc] as usize)
            .filter(|&k| self.crits[loc][k] == CritSlot::JumpJet && self.jet_start(loc, k) == k && self.jet_works(loc, k))
            .count() as u8
    }

    /// The first hit on a jet takes its Jumping MP.
    pub(crate) fn hit_jet_slot(&mut self, loc: usize, slot: usize) {
        self.crit_hit[loc][slot] = false;
        if self.jet_works(loc, self.jet_start(loc, slot)) {
            self.active_jump_jets = self.active_jump_jets.saturating_sub(1);
        }
        self.crit_hit[loc][slot] = true;
    }
}
