// A small correction to the mixed search for a Mek beside its squads.
// Compare the public threat to the rear with the cost of departing from
// the searched plan. Preserve the original end hex, stance and travel mode.
use super::*;
use bot_sim::{los::{self, Arc}, mech::{ARMOR_CTR, LOC_CT}, unit::Body};

fn exposure(s: &Snap, mv: &MoveCandidate) -> f64 {
    let me = &s.units[s.actor];
    let margin = f64::from(me.armor[ARMOR_CTR]) + f64::from(me.internal[LOC_CT]);
    let mut risk = 0.;
    for foe in s.units.iter().filter(|m| m.alive && m.team != me.team) {
        let d = mv.dest.distance(foe.pos);
        let reach = if foe.moved_this_turn || foe.is_immobile() { 0 }
            else { i32::from(foe.effective_run_mp().max(foe.effective_jump_mp())) };
        let rear = mv.dest.neighbor((mv.facing + 3) % 6);
        let can_flank = s.b.in_bounds(rear) && rear.distance(foe.pos) <= reach;
        let open = los::hit_arc(mv.dest, mv.facing, foe.pos) == Arc::Rear;
        let sight = los::compute_los(&s.b, mv.dest, mv.end_prone, foe.pos, foe.prone);
        let kick = if can_flank { f64::from(foe.tonnage) / 5. } else { 0. };
        let guns = if open && sight.has_los {
            foe.weapons[..foe.num_weapons as usize].iter().enumerate()
                .filter(|(i,w)| foe.weapon_ready(*i) && w.wtype.range_modifier(d).is_some())
                .map(|(_,w)| f64::from(w.wtype.expected_damage_on_hit_with_mod(d, 0))).sum::<f64>()
        } else { 0. };
        risk += (kick + 0.45 * guns) * (1. + 8. / margin.max(1.)) / (1. + 0.35 * f64::from(mv.tmm()));
    }
    if let Some(sheets) = &s.targets {
        for u in &sheets.others {
            let (Body::BattleArmor(ba), Some(at)) = (&u.body, u.pose.hex) else { continue };
            if u.team != 1 || !u.alive || u.doomed || at == mv.dest { continue; }
            if los::hit_arc(mv.dest, mv.facing, at) == Arc::Rear
                && los::target_los_from(&s.b, (mv.dest, mv.x6().stand), mv.end_prone, me.is_superheavy(), u.pose).has_los {
                risk += 2. * f64::from(ba.shooting_strength) / f64::from(mv.dest.distance(at));
            }
        }
    }
    risk
}

pub(super) fn weigh(s: &Snap, state: &PublicState, plan: MoveCandidate) -> MoveCandidate {
    let Some(enc) = &state.board.encounter else { return plan };
    if plan.run_path.attack().is_some() || plan.end_prone || s.units[s.actor].mid_move() { return plan; }
    let mut cost = exposure(s, &plan);
    let mut best = plan;
    if cost <= 0. { return best; }
    let mut own = state.clone();
    own.order = vec![s.actor];
    for mv in own.legal() {
        if mv.dest != plan.dest || mv.facing == plan.facing || mv.mode != plan.mode
            || mv.run_path.attack().is_some() || mv.end_prone || mv.boost != plan.boost
            || mv.entered_water != plan.entered_water || mv.x6().stand != plan.x6().stand
            || !enc.clear(&s.units[s.actor], &mv) { continue; }
        let turn = mv.facing.abs_diff(plan.facing);
        let price = exposure(s, &mv) + 2.5 * f64::from(turn.min(6-turn))
            + 4. * f64::from((plan.tmm() - mv.tmm()).max(0));
        if price < cost { cost = price; best = mv; }
    }
    best
}
