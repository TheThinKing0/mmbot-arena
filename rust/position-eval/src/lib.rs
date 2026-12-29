//! Reuses the choice of approach, and identical weapon calculations, for one post-movement board. Per-sample rolls
//! stay independent.
use bot_sim::{
    hex::{Coord, Hex},
    mech::{LOC_LL, LOC_RL},
    movement::MoveCandidate,
};
include!("evaluation.rs");

#[cfg(feature = "volley")]
mod volley;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mobility {
    facing: u8,
    prone: bool,
    immobile: bool,
    restricted: bool,
    gyro: bool,
    walk: u8,
    run: u8,
    launch: u8,
}
impl Mobility {
    fn of(board: &Board, m: &Mech) -> Self {
        Self {
            facing: m.facing,
            prone: m.prone,
            immobile: m.is_immobile(),
            restricted: m.has_hip_or_leg_level_restriction(),
            gyro: m.has_destroyed_gyro(),
            walk: m.effective_walk_mp(),
            run: m.effective_run_mp(),
            launch: launch_mp(m, bot_sim::bldbridge6::underfoot(board, m)),
        }
    }
}

// Roster order decides nearest-enemy ties and both occupancy masks. Compare the keys themselves, not a hash.
#[derive(Default)]
struct Approaches {
    #[cfg(feature = "volley")]
    volleys: Vec<volley::Volley>,
    roster: Vec<(bool, u8, Coord)>,
    by_actor: Vec<Option<(Mobility, Coord, Option<MoveCandidate>)>>,
    moves: Vec<MoveCandidate>,
    #[cfg(test)]
    hits: usize,
}
impl Approaches {
    fn pick(
        &mut self,
        board: &Board,
        units: &[Mech],
        i: usize,
        enemy: Coord,
    ) -> Option<MoveCandidate> {
        let current = units.iter().map(|m| (m.alive, m.team, m.pos));
        if !current.clone().eq(self.roster.iter().copied()) {
            self.roster.clear();
            self.roster.extend(current);
            self.by_actor.clear();
            self.by_actor.resize(units.len(), None);
        }
        let key = Mobility::of(board, &units[i]);
        if let Some((old, target, next)) = self.by_actor[i] {
            if old == key && enemy == target {
                #[cfg(test)]
                {
                    self.hits += 1;
                }
                return next;
            }
        }
        with_scratch(|sc| enumerate_moves(board, units, i, sc, &mut self.moves));
        let next = self
            .moves
            .iter()
            .filter(|m| !m.end_prone)
            .min_by_key(|m| {
                (
                    m.dest.distance(enemy),
                    m.dest.relative_angle_deg(m.facing, enemy).abs() as u32,
                    m.heat,
                    m.mp_spent,
                )
            })
            .copied();
        self.by_actor[i] = Some((key, enemy, next));
        next
    }
}

/// Over deep water a unit jumps from the deck and not from the bottom.
#[test]
fn a_unit_on_a_deck_jumps_dry() {
    use bot_sim::{bld6::{BRIDGE, DECK, HEAVY, UNDER}, x6::Bld};
    let mut m = Mech::from_template(0, 0, 0);
    (m.pos, m.active_jump_jets) = (Coord::new(3, 3), 4);
    let mut board = Board::new_flat(8, 8);
    board.get_mut(m.pos).water = 2;
    assert!(m.effective_jump_mp() > 0 && Mobility::of(&board, &m).launch == 0);
    *board.bld_mut(m.pos) = Bld { class: HEAVY, kind: BRIDGE, deck: 1, ..Default::default() };
    for (stand, launch) in [(UNDER, 0), (DECK, m.effective_jump_mp())] {
        m.x6_mut().stand = stand;
        assert_eq!(Mobility::of(&board, &m).launch, launch);
    }
}
