// One-ply movement and individual firing.
use bot_sim::{
    bot::{choose_listed, choose_weapon_declaration},
    combat::WeaponDeclaration,
    movement::MoveCandidate,
};
use move_planner::PublicState;

pub fn choose(s: &PublicState) -> MoveCandidate {
    choose_from(s, &s.legal())
}

pub fn choose_from(s: &PublicState, legal: &[MoveCandidate]) -> MoveCandidate {
    // Only the scorer collapses these variants. The ballot and the
    // authenticated legality check must keep the original indices.
    let mut settled;
    let choices = if s.board.has_bld() && legal.iter().any(|m| m.run_path.fails() != 0) {
        settled = legal.to_vec();
        bot_sim::bldmove6::settle_failures(&s.board, &s.mechs, s.actor(), &mut settled);
        &settled[..]
    } else {
        legal
    };
    let choice = choose_listed(&s.board, &s.mechs, s.actor(), choices, &super::vote_weighted::quick_salvos(s));
    #[cfg(feature = "check_hits")]
    bot_sim::movement::with_scratch(|sc| {
        let mut control = vec![];
        let old = bot_sim::bot::choose_move(&s.board, &s.mechs, s.actor(), sc, &mut control);
        assert_eq!(choices, &control[..]);
        assert_eq!(choice, old);
    });
    assert!(
        choices.contains(&choice),
        "movement not in freshly enumerated vector"
    );
    choice
}
pub fn fire(s: &PublicState, team: u8) -> Vec<WeaponDeclaration> {
    assert!(s.order.is_empty() && team < 2);
    s.mechs
        .iter()
        .enumerate()
        .filter(|(_, m)| m.alive && m.team == team)
        .map(|(i, _)| choose_weapon_declaration(&s.board, &s.mechs, i))
        .collect()
}
