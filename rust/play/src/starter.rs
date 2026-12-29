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
        let target = nearest_enemy(turn.units, me);
        let enemy = target.pos;
        // In town a prone enemy may be unable to rise (Core pp.51, 98).
        // After holding fire, close for a kick. One turn of facing used to
        // outweigh all the distance gained on a two-hex approach.
        let close = turn.board.has_bld() && self.range == 1 && target.prone
            && !me.prone && me.pos.distance(enemy) == 2;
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
        if close && moves.iter().any(|m| !m.end_prone && m.dest.distance(enemy) == 1) {
            moves.retain(|m| !m.end_prone && m.dest.distance(enemy) == 1);
        }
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
                    if !bot_sim::area6::safe(turn.board, turn.units, unit, me, turn.units[target].pos, me.weapons[weapon].wtype) {
                        continue;
                    }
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

#[cfg(test)]
#[test]
fn close_on_a_prone_unit_that_cannot_rise() {
    use bot_sim::{bld6::LIGHT, hex::Board, x6::Bld};
    let mut board = Board::new_flat(8, 8);
    *board.bld_mut(Coord::new(0, 7)) = Bld { class: LIGHT, levels: 1, ..Default::default() };
    let mut units = [Mech::from_template(1, 0, 0), Mech::from_template(2, 1, 0)];
    units[0].pos = Coord::new(5, 0);
    units[0].facing = 2;
    units[1].pos = Coord::new(7, 0);
    units[1].prone = true;
    units[1].gyro_hits = 2;
    let mut bot = Starter { range: 1 };
    let turn = MoveTurn { board: &board, units: &units, round: 50, side: 0, ready: &[0], turns: &[0] };
    let (_, mv) = bot.movement(&turn);
    assert_eq!(mv.dest.distance(units[1].pos), 1);
    assert!(!turn.moves(1).iter().any(|m| m.attempt_stand));
}

#[test]
fn cannon_starter_does_not_fire_into_a_friendly_ring() {
    use bot_sim::{hex::Board, mech::{EngineType, LOC_RT, LOC_LT, WeaponType::LongTomCannon}};
    let board = Board::new_flat(12,16);
    let mut a = Mech::new_empty(0,0,0,"gun",100,1000,false,EngineType::Standard,false,4,0,24,[50;11],[true;2],[true;2]);
    a.pos = Coord::new(5,10);
    a.add_weapon(LongTomCannon,LOC_RT,false);
    a.add_ammo(LongTomCannon,LOC_LT,1);
    let mut t = a;
    t.team = 1;
    t.id = 1;
    t.pos.y = 5;
    let mut friend = a;
    friend.id = 2;
    friend.pos.y = 6;
    let fire = |units: &[Mech]| Starter::new().firing(&FireTurn {
        board: &board, units, side:0, round:1, ready:&[0], declared:&[],
    }).weapon_mask;
    assert_eq!(fire(&[a,t]),1);
    assert_eq!(fire(&[a,t,friend]),0);
}
