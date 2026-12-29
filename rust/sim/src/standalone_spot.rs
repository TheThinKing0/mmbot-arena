//! A standalone spot is useful when a friendly launcher cannot name this seat's
//! unit itself. Compare targets by the best still-available indirect attack per
//! friend. Use only public weapons, never another seat's unannounced plans.
use crate::combat::WeaponDeclaration as Shot;
use crate::hex::Board;
use crate::mech::Mech;
use crate::{alternating_turns, combat, fire6, quad6, spotter_plan, tag6};

pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::mek_groups::on("BOT_CORE_SPOT"))
}

pub fn choose(
    b: &Board,
    ms: &[Mech],
    i: usize,
    made: &[Shot],
    orders: &[crate::target6::SpotOrder],
) -> Option<usize> {
    let a = &ms[i];
    if a.charge.is_some()
        || a.shutdown
        || a.pilot_unconscious
        || a.tagged.is_some()
        || !a.alive
        || a.ally
        || orders.iter().any(|x| x.0 == i)
        || made.iter().any(|d| spotter_plan::named(d) == Some(i))
    {
        return None;
    }
    let enemies = || (0..ms.len()).filter(|&t| ms[t].team != a.team && ms[t].alive);
    // An independent order is a supplement to the regular volley planner:
    // never replace a useful shot or occupy a spotter needed elsewhere.
    if enemies().any(|t| {
        tag6::twists(a, quad6::twists(a)).iter().any(|&tw| {
            (0..a.num_weapons as usize).any(|w| {
                combat::weapon_to_hit_full(b, ms, i, t, w, tw, false).is_some_and(|v| v.0 <= 12)
            })
        })
    }) {
        return None;
    }
    let friends = alternating_turns::fire_pool(ms, a.team, made);
    let (mut best, mut top) = (None, 0.0);
    for t in enemies() {
        let mut value = 0.0;
        for &k in &friends {
            let m = &ms[k];
            if m.charge.is_some() || !spotter_plan::eligible(b, ms, k, i, t) {
                continue;
            }
            let mut d = Shot::hold(k);
            d.target_idx = t;
            d.weapon_mask = (1u32 << m.num_weapons) - 1;
            spotter_plan::set_named(&mut d, Some(i));
            let p = spotter_plan::plan(b, ms, &[d]);
            if p.indirect_mod(k, t).is_none() {
                continue;
            }
            let mut gain = 0.0f32;
            for &tw in tag6::twists(m, quad6::twists(m)) {
                for w in 0..m.num_weapons as usize {
                    if let Some((tn, _, true)) =
                        combat::weapon_to_hit_planned(b, ms, k, t, w, tw, false, &p)
                    {
                        gain = gain.max(
                            combat::prob_2d6(tn) * fire6::expected(b, ms, m, &ms[t], w, 0, true),
                        );
                    }
                }
            }
            value += gain;
        }
        if value > top {
            best = Some(t);
            top = value;
        }
    }
    best
}
