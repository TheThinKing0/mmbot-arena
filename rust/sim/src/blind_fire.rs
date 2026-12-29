//! MegaMek simultaneous_firing. The host can interleave arrivals arbitrarily.
//! During a declaration even the thread-local calculators must see just that seat.
use super::{fire_turn_taker, Dealt, Mech, Orders, CLUBS, FIRE, HEX, SPOTS};
use crate::game_rules::{self, Declarations};

pub fn on() -> bool {
    game_rules::options().declarations == Declarations::BlindFire
}

pub fn empty_history() -> impl Sized + 'static {
    super::scoped(&[], &[], &[], &[])
}

pub fn enable() {
    game_rules::set_options(Some(game_rules::RulesOptions {
        declarations: Declarations::BlindFire,
        ..game_rules::options()
    }));
}

/// Private slots, independent of how many packets the other seat has sent.
/// Initiative remains a separate input to physical combat and the end phase.
pub fn schedule(ms: &[Mech], side: u8) -> Option<Dealt> {
    if !on() { return None; }
    let mut turns: Vec<_> = ms.iter().filter(|m| fire_turn_taker(m)).map(|m| m.team).collect();
    turns.sort_by_key(|&t| t != side);
    Some(Dealt::new(&turns).expect("two sides within roster limit"))
}

impl Orders {
    fn install(&self) {
        FIRE.with(|c| c.borrow_mut().clone_from(&self.0));
        HEX.with(|c| c.borrow_mut().clone_from(&self.1));
        CLUBS.with(|c| c.borrow_mut().clone_from(&self.2));
        SPOTS.with(|c| c.borrow_mut().clone_from(&self.3));
        super::ARROW_SPOTS.with(|c| c.borrow_mut().clone_from(&self.4));
    }

    fn append_new(&mut self, old: &Self, new: &Self) {
        assert_eq!(new.0.len(), old.0.len() + 1);
        self.0.extend_from_slice(new.0.strip_prefix(old.0.as_slice()).unwrap());
        self.1.extend_from_slice(new.1.strip_prefix(old.1.as_slice()).unwrap());
        self.2.extend_from_slice(new.2.strip_prefix(old.2.as_slice()).unwrap());
        self.3.extend_from_slice(new.3.strip_prefix(old.3.as_slice()).unwrap());
        self.4.extend_from_slice(new.4.strip_prefix(old.4.as_slice()).unwrap());
    }
}

/// A publication can reload a weapon, pick up a club and remove a loose limb
/// from *another* unit. Keep both private copies until all orders are sealed.
pub struct Phase {
    seats: [(Vec<Mech>, Orders); 2],
    received: Orders,
    current: Option<usize>,
}

impl Phase {
    pub fn start(ms: &[Mech]) -> Option<Self> {
        on().then(|| {
            assert!(super::declared().is_empty());
            Self {
                seats: std::array::from_fn(|_| (ms.to_vec(), Orders::now())),
                received: Orders::now(),
                current: None,
            }
        })
    }

    fn save(&mut self, ms: &[Mech]) {
        if let Some(side) = self.current.take() {
            let (units, orders) = &mut self.seats[side];
            let now = Orders::now();
            self.received.append_new(orders, &now);
            assert_eq!(ms[now.0.last().unwrap().attacker_idx].team as usize, side);
            *orders = now;
            units.copy_from_slice(ms);
        }
    }

    pub fn enter(&mut self, ms: &mut [Mech], side: u8) {
        self.save(ms);
        let (units, orders) = &self.seats[side as usize];
        ms.copy_from_slice(units);
        orders.install();
        self.current = Some(side as usize);
    }

    pub fn finish(mut self, ms: &mut [Mech]) {
        self.save(ms);
        for (i, m) in ms.iter_mut().enumerate() {
            *m = self.seats[m.team as usize].0[i];
            for (limb, other) in m.limbs_left.iter_mut().zip(self.seats[1-m.team as usize].0[i].limbs_left) {
                if other.is_none() { *limb = None; }
            }
        }
        self.received.install();
    }
}
