fn eligible(s: &PublicState, i: usize) -> u32 {
    let m = &s.mechs[i];
    let mut mask = 0;
    for w in 0..m.num_weapons as usize {
        if s.mechs.iter().enumerate().any(|(j, t)| {
            t.alive
                && t.team != m.team
                && (-1..=1)
                    .any(|tw| weapon_to_hit_full(&s.board, &s.mechs, i, j, w, tw, false).is_some())
        }) {
            mask |= 1 << w
        }
    }
    mask
}
