//! Core pp.61, 64. The original mask pair remains the common case. Extra
//! destinations subdivide the secondary mask, so bins, heat, arms and rates
//! still see exactly one declaration. Public orders keep declaration order.
use crate::combat::{self, WeaponDeclaration as Shot};
use crate::hex::Board;
use crate::mech::{Mech, MAX_WEAPONS};
use crate::{fire6, mek_turrets, spotter_plan, stealth6};

pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::mek_groups::on("BOT_CORE_MULTI"))
}

impl Shot {
    #[inline]
    pub fn has_more(&self) -> bool {
        !self.x6_empty() && self.x6().targets.iter().any(|&v| v != 0)
    }

    pub fn secondary_for(&self, w: usize) -> Option<usize> {
        match self.x6().targets[w] as u8 {
            0 => self.secondary_target_idx,
            v => Some(usize::from(v - 1)),
        }
    }

    pub fn set_extra(&mut self, w: usize, group: usize, target: usize) {
        debug_assert!(group >= 2 && group < MAX_WEAPONS && target < 255);
        self.x6_mut().targets[w] = ((group as u16) << 8) | (target as u16 + 1);
    }

    pub fn valid_groups(&self, count: usize) -> bool {
        if !self.has_more() {
            return true;
        }
        let Some(second) = self.secondary_target_idx else {
            return false;
        };
        if self.attacker_idx >= count || self.target_idx >= count || second >= count
            || self.target_idx == second || self.weapon_mask == 0 {
            return false;
        }
        let mut used = 0;
        let mut groups = [0u8; MAX_WEAPONS];
        for (w, &tag) in self.x6().targets.iter().enumerate() {
            if tag == 0 {
                continue;
            }
            let group = (tag >> 8) as usize;
            let Some(t) = (tag as u8).checked_sub(1) else {
                return false;
            };
            if !(2..MAX_WEAPONS).contains(&group)
                || t as usize >= count
                || [second, self.target_idx].contains(&(t as usize))
                || (groups[group] != t + 1 && (groups[group] != 0 || groups.contains(&(t + 1))))
            {
                return false;
            }
            groups[group] = t + 1;
            used |= 1u32 << w;
        }
        used & !self.secondary_weapon_mask == 0 && self.secondary_weapon_mask & !used != 0
    }

    fn ordered_groups(&self) -> Vec<(usize, u32, bool)> {
        let mut out = vec![(self.target_idx, self.weapon_mask, false)];
        if let Some(second) = self.secondary_target_idx {
            let mut rest = self.secondary_weapon_mask & !self.weapon_mask;
            out.push((second, rest, true));
            if self.has_more() {
                let mut extra = [(0usize, 0u32); MAX_WEAPONS];
                for (w, &tag) in self.x6().targets.iter().enumerate() {
                    if tag == 0 || rest & (1 << w) == 0 {
                        continue;
                    }
                    let g = &mut extra[(tag >> 8) as usize];
                    g.0 = (tag as u8 - 1) as usize;
                    g.1 |= 1 << w;
                    rest &= !(1 << w);
                }
                out[1].1 = rest;
                out.extend(
                    extra
                        .into_iter()
                        .filter(|(_, mask)| *mask != 0)
                        .map(|(t, m)| (t, m, true)),
                );
            }
        }
        out
    }

    /// After withdrawing weapons, promote the first two surviving destinations
    /// and renumber the rest in declaration order, irrespective of mount order.
    pub(crate) fn compact_groups(&mut self) {
        let groups = self.ordered_groups();
        self.x6_mut().targets = [0; MAX_WEAPONS];
        self.secondary_target_idx = None;
        self.secondary_weapon_mask = 0;
        for (rank, (target, mut mask, _)) in groups.into_iter().filter(|g| g.1 != 0).enumerate() {
            if rank == 0 {
                self.target_idx = target;
                self.weapon_mask = mask;
                continue;
            }
            self.secondary_weapon_mask |= mask;
            if rank == 1 {
                self.secondary_target_idx = Some(target);
            } else {
                while mask != 0 {
                    self.set_extra(mask.trailing_zeros() as usize, rank, target);
                    mask &= mask - 1;
                }
            }
        }
    }

    /// First forward unit is primary. The other groups all receive exactly +1.
    pub fn groups(&self, ms: &[Mech]) -> Vec<(usize, u32, bool)> {
        let mut out = self.ordered_groups();
        let primary = out
            .iter()
            .find(|&&(t, m, _)| {
                m != 0 && mek_turrets::front(&ms[self.attacker_idx], self, ms[t].pos)
            })
            .map_or(self.target_idx, |g| g.0);
        for g in &mut out {
            g.2 = g.0 != primary;
        }
        out
    }
}

/// Improve a direct volley without changing the selected heat, bins, rates,
/// posture or firing limbs. Keep the existing primary. Count useful damage
/// only up to the target's remaining pips, so a spare gun can finish another
/// unit. Never draft a spotter, demote active stealth or open a fifth target.
pub fn refine(b: &Board, ms: &[Mech], d: &mut Shot, spots: &combat::SpotPlan) {
    let i = d.attacker_idx;
    let a = &ms[i];
    if d.has_more()
        || d.x6().launches != 0
        || a.prone
        || mek_turrets::independent(a)
        || d.x6().sequence != [0; MAX_WEAPONS]
        || d.weapon_mask == 0
        || d.secondary_weapon_mask == 0
        || spotter_plan::named(d).is_some()
        || spots.spots[i].is_some()
        || !mek_turrets::front(a, d, ms[d.target_idx].pos)
        || (d.weapon_mask | d.secondary_weapon_mask).count_ones() < 3
        // The launcher search chose its accompanying guns against this pair.
        || !crate::artillery_plan::arrows(b, ms, d).is_empty()
    {
        return;
    }
    let score = |w: usize, t: usize, secondary: bool| -> Option<f32> {
        let (tn, _, indirect) =
            combat::weapon_to_hit_planned(b, ms, i, t, w, d.posture(), secondary, spots)?;
        if indirect || tn > 12 {
            return None;
        }
        Some(combat::prob_2d6(tn) * fire6::expected(b, ms, a, &ms[t], w, d.x6().shots[w], false))
    };
    let mut groups = d.groups(ms);
    let mut applied = Vec::new();
    for group in 2..=3 {
        let mut best = None;
        let mut gain = 0.0;
        for (k, &(old, mask, secondary)) in groups.iter().enumerate().take(2) {
            if mask.count_ones() < 2 {
                continue;
            }
            let covered: f32 = (0..a.num_weapons as usize)
                .filter(|&w| mask >> w & 1 != 0)
                .filter_map(|w| score(w, old, secondary))
                .sum();
            let excess =
                (covered - (ms[old].total_armor() + ms[old].total_internal()) as f32).max(0.0);
            for w in 0..a.num_weapons as usize {
                if mask >> w & 1 == 0
                    || !fire6::plain(a, w)
                    || d.aim[w] != combat::AIM_NONE
                    || d.x6().level[w] != 0
                    || a.weapons[w].wtype.spec().uses_ammo
                {
                    continue;
                }
                let Some(was) = score(w, old, secondary) else {
                    continue;
                };
                for (t, u) in ms.iter().enumerate() {
                    if u.team == a.team
                        || !u.alive
                        || groups.iter().any(|g| g.0 == t)
                        || stealth6::no_secondary(u)
                    {
                        continue;
                    }
                    if let Some(new) = score(w, t, true) {
                        let delta = new.min((u.total_armor() + u.total_internal()) as f32)
                            - (was - excess).max(0.0);
                        if delta > gain {
                            gain = delta;
                            best = Some((k, w, t));
                        }
                    }
                }
            }
        }
        let Some((k, w, t)) = best else { break };
        groups[k].1 &= !(1 << w);
        groups.push((t, 1 << w, true));
        applied.push((group, w, t));
    }
    for (group, w, t) in applied {
        d.weapon_mask &= !(1 << w);
        d.secondary_weapon_mask |= 1 << w;
        d.set_extra(w, group, t);
    }
}
