// A small complete bot: it walks to a middle distance, fires what it can without overheating, and kicks or punches.
// It looks at nothing but the next action, so there is much to improve.
use super::player::{FireTurn, MoveTurn, PhysicalTurn, Player};
use bot_sim::{
    combat::{PhysicalDeclaration, PhysicalKind, WeaponDeclaration},
    hex::Coord,
    mech::Mech,
    movement::MoveCandidate,
};

/// The distance it likes, in hexes.
const RANGE: i32 = 5;
/// It fires until its heat at the end of the round would pass this.
const HEAT: i32 = 6;

pub struct Starter {
    /// The distance it wants now. What a bot keeps here lasts until the end of the game.
    range: i32,
}

impl Starter {
    pub fn new() -> Self {
        Starter { range: RANGE }
    }
}

impl Player for Starter {
    fn movement(&mut self, turn: &MoveTurn) -> (usize, MoveCandidate) {
        let unit = turn.ready[0];
        let me = &turn.units[unit];
        let enemy = nearest_enemy(turn.units, me).pos;
        let score = |m: &MoveCandidate| {
            let distance = m.dest.distance(enemy);
            let cover = f64::from(turn.board.get(m.dest).woods);
            let mut score = f64::from(m.tmm()) + 0.5 * cover - 0.5 * f64::from((distance - self.range).abs());
            score -= 1.5 * f64::from(turns_away(m.dest, m.facing, enemy));
            score -= 0.2 * f64::from(m.heat);
            if m.end_prone {
                score -= 5.0;
            }
            if m.entered_water {
                score -= 2.0;
            }
            score
        };
        let mut moves = turn.moves(unit);
        // No charges and no deaths from above. A unit in the middle of a move always has another choice.
        moves.retain(|m| m.run_path.attack().is_none());
        let mut best = moves[0];
        for m in moves {
            if score(&m) > score(&best) {
                best = m;
            }
        }
        (unit, best)
    }

    fn firing(&mut self, turn: &FireTurn) -> WeaponDeclaration {
        let unit = turn.ready[0];
        let me = &turn.units[unit];
        let mut best = (0.0, WeaponDeclaration::hold(unit));
        for (target, _) in turn.units.iter().enumerate().filter(|(_, u)| u.alive && u.team != turn.side) {
            for twist in [0, -1, 1] {
                // Every weapon that can hit, best expected damage first.
                let mut shots = vec![];
                for weapon in 0..me.num_weapons as usize {
                    if let Some(number) = turn.to_hit(unit, target, weapon, twist) {
                        let damage = f64::from(me.weapons[weapon].wtype.expected_damage_on_hit());
                        shots.push((chance(number) * damage, weapon));
                    }
                }
                shots.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));

                let mut shot = WeaponDeclaration { target_idx: target, torso_twist: twist, ..WeaponDeclaration::hold(unit) };
                let mut heat = i32::from(me.heat) + i32::from(me.movement_heat) - i32::from(me.base_cooling());
                let mut value = 0.0;
                for (damage, weapon) in shots {
                    let spec = me.weapons[weapon].wtype.spec();
                    let more = i32::from(spec.heat) * i32::from(spec.max_shots);
                    let with = WeaponDeclaration { weapon_mask: shot.weapon_mask | 1 << weapon, ..shot };
                    // The check fails when the ammunition does not last for all the shots.
                    if damage > 0.0 && (more == 0 || heat + more <= HEAT) && turn.check(&with).is_ok() {
                        shot = with;
                        heat += more;
                        value += damage;
                    }
                }
                if value > best.0 {
                    best = (value, shot);
                }
            }
        }
        // Nothing to shoot at: come closer until there is.
        self.range = if best.1.weapon_mask == 0 { 1 } else { RANGE };
        best.1
    }

    fn physical(&mut self, turn: &PhysicalTurn) -> PhysicalDeclaration {
        let unit = turn.ready[0];
        let me = &turn.units[unit];
        let mut best = (0.0, turn.hold(unit));
        for (attack, number) in turn.attacks(unit) {
            let damage = match attack.kind {
                PhysicalKind::Kick => me.kick_damage(),
                PhysicalKind::PunchLeft => me.punch_damage(0),
                PhysicalKind::PunchRight => me.punch_damage(1),
                PhysicalKind::PunchBoth => me.punch_damage(0) + me.punch_damage(1),
                _ => 0,
            };
            // A missed kick can make the kicker fall.
            let risk = if attack.kind == PhysicalKind::Kick { 3.0 * (1.0 - chance(number)) } else { 0.0 };
            let value = chance(number) * f64::from(damage) - risk;
            if value > best.0 {
                best = (value, attack);
            }
        }
        best.1
    }
}

fn nearest_enemy<'a>(units: &'a [Mech], me: &Mech) -> &'a Mech {
    units.iter().filter(|u| u.alive && u.team != me.team).min_by_key(|u| u.pos.distance(me.pos)).unwrap()
}

/// How many hexsides a unit at `from` would have to turn to look at `to`: 0 to 3.
fn turns_away(from: Coord, facing: u8, to: Coord) -> u8 {
    let d = facing.abs_diff(from.direction_to(to));
    d.min(6 - d)
}

/// The chance to roll `number` or more with two dice.
fn chance(number: i32) -> f64 {
    let ways = (1..=6).flat_map(|a| (1..=6).map(move |b| a + b)).filter(|&sum| sum >= number).count();
    ways as f64 / 36.0
}
