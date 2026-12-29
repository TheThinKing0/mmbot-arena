// What a bot is given, and what it must answer. A bot of your own implements `Player`; see starter.rs for an example.
use bot_sim::{
    combat::{self, PhysicalDeclaration, PhysicalKind, WeaponDeclaration},
    hex::Board,
    mech::Mech,
    movement::{self, MoveCandidate},
    phase_history::{self, PhysicalPrefix},
};

/// The bots of this file's `new_player`, by the name used on the command line.
pub const OWN: [&str; 1] = ["starter"];

/// A new bot for each game. Add a line here for your own. `seed` is for bots that want random numbers: use it, and not
/// the clock, or a game cannot be played again.
pub fn new_player(name: &str, _seed: u64) -> Option<Box<dyn Player>> {
    match name {
        "starter" => Some(Box::new(super::starter::Starter::new())),
        _ => None,
    }
}

/// Units are named by their place in `units`. Both sides see everything, except that a unit of the other side that
/// passed its firing or physical turn is not announced.
pub trait Player {
    /// Move one unit of `turn.ready`. Called again for the same unit if it falls and has MP left.
    fn movement(&mut self, turn: &MoveTurn) -> (usize, MoveCandidate);
    /// Fire with one unit of `turn.ready`, or `WeaponDeclaration::hold(unit)`.
    fn firing(&mut self, turn: &FireTurn) -> WeaponDeclaration;
    /// Core pp.182,190. Called for the just selected actor. The player sees
    /// its own launch solutions and only public announcements for the enemy.
    fn arrows(&mut self, _turn: &FireTurn, _shot: &WeaponDeclaration,
              _due: &[bot_sim::arrow6::Announcement]) -> Vec<bot_sim::arrow6::Order> { vec![] }
    fn home(&mut self, _flight: bot_sim::arrow6::Flight, eligible: &[usize]) -> Option<usize> {
        eligible.first().copied()
    }
    /// Make a physical attack with one unit of `turn.ready`, or `turn.hold(unit)`.
    fn physical(&mut self, turn: &PhysicalTurn) -> PhysicalDeclaration;
}

pub struct MoveTurn<'a> {
    pub board: &'a Board,
    pub units: &'a [Mech],
    /// Your side, 0 or 1: `units[i].team`.
    pub side: u8,
    pub round: u32,
    /// Your units that may move now.
    pub ready: &'a [usize],
    /// Sides of the movement turns still to come this round, yours first.
    pub turns: &'a [u8],
}

impl MoveTurn<'_> {
    /// Every legal move of a unit, standing still included. A move whose `run_path.attack()` is set is a charge or a
    /// death from above.
    pub fn moves(&self, unit: usize) -> Vec<MoveCandidate> {
        let mut out = vec![];
        movement::with_scratch(|s| movement::enumerate_moves(self.board, self.units, unit, s, &mut out));
        out
    }
}

pub struct FireTurn<'a> {
    pub board: &'a Board,
    pub units: &'a [Mech],
    pub side: u8,
    pub round: u32,
    pub ready: &'a [usize],
    /// Shots both sides have declared this round. They are resolved together after the last one.
    pub declared: &'a [WeaponDeclaration],
}

impl FireTurn<'_> {
    /// The number to roll with two dice for weapon `weapon` of `unit` at `target`, or None if it cannot hit. `twist` is
    /// the torso twist: -1 left, 0, 1 right.
    pub fn to_hit(&self, unit: usize, target: usize, weapon: usize, twist: i8) -> Option<i32> {
        combat::weapon_to_hit_full(self.board, self.units, unit, target, weapon, twist, false)
            .map(|(number, _, _)| number)
            .filter(|&number| number <= 12)
    }
    /// Why the rules refuse a declaration.
    pub fn check(&self, shot: &WeaponDeclaration) -> Result<(), &'static str> {
        check_shot(self.board, self.units, self.ready, shot)
    }
}

pub struct PhysicalTurn<'a> {
    pub board: &'a Board,
    pub units: &'a [Mech],
    pub side: u8,
    pub round: u32,
    pub ready: &'a [usize],
    pub(super) before: &'a PhysicalPrefix,
    pub(super) orders: &'a [PhysicalDeclaration],
    pub(super) twists: &'a [usize],
}

impl PhysicalTurn<'_> {
    pub fn hold(&self, unit: usize) -> PhysicalDeclaration {
        let physical_twist = self.units[unit].torso_twist;
        PhysicalDeclaration { attacker_idx: unit, target_idx: unit, kind: PhysicalKind::None, physical_twist, table: bot_sim::combat::PhysTable::Full, x6: Default::default() }
    }
    /// Every legal attack of a unit and the number to roll with two dice; for two punches, the higher of the two.
    pub fn attacks(&self, unit: usize) -> Vec<(PhysicalDeclaration, i32)> {
        let (a, mut out) = (&self.units[unit], vec![]);
        for (target_idx, t) in self.units.iter().enumerate().filter(|(_, t)| t.alive && t.team != self.side) {
            // Core pp.81, 196. Keep the old menu order (also the starter's tie breaker),
            // expanding each attack in place into the same choices the bots use.
            let options = bot_sim::melee6::options(self.board, a, t, unit, target_idx);
            for physical_twist in [-1i8, 0, 1] {
                let punch = |arm| combat::punch_to_hit_with_twist(self.board, a, t, arm, physical_twist);
                let facing = physical_twist == a.torso_twist;
                use bot_sim::combat::PhysTable::{Full, Kick, Punch};
                let built_in = [PhysicalKind::MeleeLeft, PhysicalKind::MeleeRight].into_iter().flat_map(|kind| [Full, Punch, Kick].map(|table|
                    (kind, table, combat::melee_to_hit_on(self.board, a, t, kind.weapon().unwrap(), physical_twist, table))));
                let others = [
                    (bot_sim::quad6::kick_kind(a, t), if facing { combat::kick_to_hit(self.board, a, t) } else { None }),
                    (PhysicalKind::PunchLeft, punch(0)),
                    (PhysicalKind::PunchRight, punch(1)),
                    (PhysicalKind::PunchBoth, punch(0).zip(punch(1)).map(|(l, r)| l.max(r))),
                    (PhysicalKind::Push, if facing { phase_history::push_to_hit_after(self.board, self.units, self.before, unit, target_idx) } else { None }),
                    // A tree or a torn-off limb picked up in an earlier firing turn.
                    (PhysicalKind::Club, phase_history::found_club_tn(self.board, a, t, physical_twist)),
                ].map(|(kind, number)| (kind, Full, number));
                for (kind, table, number) in others.into_iter().chain(built_in) {
                    let attack = PhysicalDeclaration { attacker_idx: unit, target_idx, kind, physical_twist, table, x6: Default::default() };
                    if let Some(number) = number.filter(|&n| n <= 12) {
                        let choices = options.iter().copied().filter(|d|
                            d.kind == kind && d.physical_twist == physical_twist && d.table == table);
                        // Push depends on prior orders and is not in the pair's melee options.
                        for d in choices.chain((kind == PhysicalKind::Push).then_some(attack)) {
                            if self.check(&d).is_ok() && !out.contains(&(d, number)) {
                                out.push((d, number));
                            }
                        }
                    }
                }
            }
        }
        out
    }
    pub fn check(&self, attack: &PhysicalDeclaration) -> Result<(), &'static str> {
        check_attack(self, attack)
    }
}

fn check_shot(board: &Board, units: &[Mech], ready: &[usize], d: &WeaponDeclaration) -> Result<(), &'static str> {
    if !ready.contains(&d.attacker_idx) {
        return Err("this unit has no firing turn now");
    }
    let side = units[d.attacker_idx].team;
    let enemy = |t: usize| units.get(t).is_some_and(|u| u.alive && u.team != side);
    if d.weapon_mask != 0 && !enemy(d.target_idx) || d.weapon_mask == 0 && !enemy(d.target_idx) && d.target_idx != d.attacker_idx {
        return Err("the target is not an enemy unit on the map");
    }
    match d.secondary_target_idx {
        Some(t) if !enemy(t) || t == d.target_idx => return Err("the second target must be another enemy unit"),
        None if d.secondary_weapon_mask != 0 => return Err("shots at a second target without a second target"),
        _ => {}
    }
    // A rate, a level or a munition left open is named as the host names it.
    phase_history::check_volley(&units[d.attacker_idx], &phase_history::settled(board, units, *d), &[])
}

fn check_attack(turn: &PhysicalTurn, d: &PhysicalDeclaration) -> Result<(), &'static str> {
    if !turn.ready.contains(&d.attacker_idx) {
        return Err("this unit has no physical turn now");
    }
    let (mut orders, mut twists) = (turn.orders.to_vec(), turn.twists.to_vec());
    orders.push(*d);
    if phase_history::selected_twist(turn.units, d) {
        twists.push(d.attacker_idx);
    }
    phase_history::project_physical_with_postures(turn.board, turn.units, turn.side, turn.before.initiative_loser(), &orders, &twists).map(|_| ())
}

#[cfg(test)]
mod equipment_checks {
    include!("equipment_checks.rs");
}
