//! Public battlefield state and move choice shared by the bots.
use bot_sim::{
    combat::WeaponDeclaration,
    hex::Board,
    mech::Mech,
    movement::{enumerate_moves, with_scratch, MoveCandidate},
    queen_planner::{choose_planned_weapons, PlannerConfig},
};

pub mod evaluator;
pub mod proposer;

/// Full public battlefield state. The order is empty after the Movement Phase.
#[derive(Clone, Debug)]
pub struct PublicState {
    pub board: Board,
    pub mechs: Vec<Mech>,
    pub order: Vec<usize>,
    pub focus: [Option<usize>; 2],
}

impl PublicState {
    /// This position after the last move with the TAG step and the start of the Ranged Attack Phase played, for an evaluator
    /// that plans the volleys from it. `None` where no unit has anything to decide, as in every game of release 0.1.3. The
    /// loser of the Initiative is not known here: the seed picks one, the same for both sides.
    pub fn before_fire(&self, seed: u64) -> Option<Self> {
        use bot_sim::{rng::Rng, steps6};
        if steps6::idle(&self.board, &self.mechs) {
            return None;
        }
        let mut s = self.clone();
        steps6::before_fire(&mut s.board, &mut s.mechs, (seed & 1) as u8, &mut steps6::Shared, &mut Rng::new(seed ^ 0x7461_6753_7465_7036));
        Some(s)
    }

    pub fn target(&self, team: u8) -> Option<usize> {
        self.focus.get(team as usize).copied().flatten()
            .filter(|&i| self.mechs.get(i).is_some_and(|m| m.alive && m.team != team))
    }
    pub fn actor(&self) -> usize {
        self.order[0]
    }
    pub fn team(&self) -> u8 {
        self.mechs[self.actor()].team
    }

    /// Teams still to select a unit, in order: public information.
    pub fn slots(&self) -> Vec<u8> {
        self.order.iter().map(|&i| self.mechs[i].team).collect()
    }

    /// Units the side on move may select now, ascending.
    pub fn eligible(&self) -> Vec<usize> {
        let Some(&a) = self.order.first() else { return vec![] };
        let t = self.mechs[a].team;
        let mut v: Vec<usize> = self.order.iter().copied().filter(|&i| self.mechs[i].team == t).collect();
        v.sort_unstable();
        v
    }

    /// The side on move selects `unit`. Its other units keep their slots in ascending order; the opponent's entries
    /// do not change.
    pub fn set_actor(&mut self, unit: usize) {
        let pool = self.eligible();
        assert!(pool.contains(&unit), "unit {unit} is not eligible to move");
        let t = self.mechs[unit].team;
        let mut rest = pool.into_iter().filter(|&i| i != unit);
        let mut first = true;
        for slot in self.order.iter_mut() {
            if self.mechs[*slot].team == t {
                *slot = if first { unit } else { rest.next().unwrap() };
                first = false;
            }
        }
    }

    /// Of those, the units this bot moves itself: other players may have units on its side.
    pub fn own(&self) -> Vec<usize> {
        bot_sim::alternating_turns::in_seat(self.eligible())
    }

    /// The unit `rule` selects for the side on move. Uses public state only.
    pub fn pick(&self, rule: Activation) -> usize {
        self.pick_from(&self.eligible(), rule)
    }

    /// The unit `rule` selects from `pool`.
    pub fn pick_from(&self, pool: &[usize], rule: Activation) -> usize {
        // A unit in the middle of its move goes on (Core pp.51, 204).
        if activation_index() || pool.is_empty() || self.mechs[self.actor()].mid_move() {
            return self.actor();
        }
        if pool.len() == 1 {
            return pool[0];
        }
        match rule {
            Activation::Index => pool[0],
            // Least mobile first, ties to the lowest unit.
            Activation::LeastMobile => *pool
                .iter()
                .min_by_key(|&&i| {
                    let m = &self.mechs[i];
                    (m.effective_run_mp().max(m.effective_jump_mp() + 1) as i32, i as i32)
                })
                .unwrap(),
            // MegaMek's Princess.getEntityToMove for 'Mechs: highest distance to the closest enemy / fastest MP,
            // prone x1.1, ties to the later unit.
            Activation::Princess => {
                let mut best: Option<(usize, f64)> = None;
                for &i in pool {
                    let u = &self.mechs[i];
                    let speed = u.effective_run_mp().max(u.effective_jump_mp());
                    let Some(closest) = self
                        .mechs
                        .iter()
                        .filter(|v| v.team != u.team && v.alive)
                        .min_by_key(|v| {
                            u.pos.distance(v.pos)
                                + if v.moved_this_turn || v.is_immobile() { 0 } else { i32::from(v.effective_walk_mp()) }
                        })
                    else {
                        return pool[0];
                    };
                    let distance = f64::from(u.pos.distance(closest.pos));
                    let mut score = if speed == 0 { distance * 2.0 } else { distance / f64::from(speed) };
                    if u.prone {
                        score *= 1.1;
                    }
                    if best.is_none_or(|(_, prior)| score >= prior) {
                        best = Some((i, score));
                    }
                }
                best.unwrap().0
            }
        }
    }

    /// Select by `rule`; returns (position in the pool, pool size).
    pub fn activate(&mut self, rule: Activation) -> (usize, usize) {
        let pool = self.eligible();
        let unit = self.pick(rule);
        if unit != self.actor() {
            self.set_actor(unit);
        }
        (pool.iter().position(|&i| i == unit).unwrap_or(0), pool.len())
    }

    /// `activate` for the bot's own decision: only units it moves itself.
    pub fn activate_own(&mut self, rule: Activation) {
        let unit = self.pick_from(&self.own(), rule);
        if unit != self.actor() {
            self.set_actor(unit);
        }
    }

    /// Ids are indices into the ordered legal moves.
    pub fn legal(&self) -> Vec<MoveCandidate> {
        let mut out = vec![];
        if let Some(&actor) = self.order.first() {
            with_scratch(|sc| enumerate_moves(&self.board, &self.mechs, actor, sc, &mut out));
        }
        out
    }

    pub fn validate(&self) -> Result<(), String> {
        for (i, &id) in self.order.iter().enumerate() {
            if id >= self.mechs.len() || self.order[..i].contains(&id) || !self.mechs[id].alive {
                return Err(format!("invalid activation {id}"));
            }
        }
        for focus in self.focus.into_iter().flatten() {
            if focus >= self.mechs.len() {
                return Err("invalid focus".into());
            }
        }
        if self.mechs.iter().any(|m| {
            m.team > 1
                || (m.alive
                    && (m.pos.x < 0
                        || m.pos.y < 0
                        || m.pos.x >= self.board.width
                        || m.pos.y >= self.board.height
                        || m.facing >= 6))
        }) {
            return Err("invalid public unit state".into());
        }
        Ok(())
    }
}

/// Public rules for choosing which unit moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    /// Lowest unit index.
    Index,
    /// Least mobile first.
    LeastMobile,
    /// As MegaMek's Princess.getEntityToMove.
    Princess,
}

pub fn activation_index() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("BOT_ACTIVATION").is_ok_and(|v| v == "index"))
}

/// Model 1 (Pretender) activates as MegaMek's Princess, every other model least mobile first.
pub fn activation_rule(role: u8) -> Activation {
    if role == 1 { Activation::Princess } else { Activation::LeastMobile }
}

pub fn queen_config() -> PlannerConfig {
    PlannerConfig::parse("roll=3").unwrap()
}

#[derive(Clone, Debug)]
pub struct ShotOrders {
    pub teams: [Vec<WeaponDeclaration>; 2],
}

impl ShotOrders {
    pub fn queen(s: &PublicState) -> Self {
        let cfg = queen_config();
        let teams = std::array::from_fn(|t| {
            let mut orders = vec![];
            choose_planned_weapons(
                &cfg,
                &s.board,
                &s.mechs,
                t as u8,
                s.target(t as u8),
                &mut orders,
            );
            orders
        });
        Self { teams }
    }
    pub fn sorted(&self) -> Vec<WeaponDeclaration> {
        let mut orders = self.teams.iter().flatten().copied().collect::<Vec<_>>();
        orders.sort_by_key(|d| d.attacker_idx);
        orders
    }
}
