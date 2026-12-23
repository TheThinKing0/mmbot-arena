// One-ply movement and individual firing.
use bot_sim::{
    bot::{choose_move, choose_weapon_declaration},
    combat::WeaponDeclaration,
    movement::{with_scratch, MoveCandidate},
};
use move_planner::PublicState;

pub fn choose(s: &PublicState) -> MoveCandidate {
    let mut choices = vec![];
    let choice = with_scratch(|sc| choose_move(&s.board, &s.mechs, s.actor(), sc, &mut choices));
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
