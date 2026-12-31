//! MegaMek's specialist Thunder loads. Core pp.156,193 specify only the
//! conventional load. Keep stock damage and settings separate from its groups.
use super::*;
pub(super) const VIBRA: u8 = 2;
const ACTIVE: u8 = 3;
const INFERNO: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stock {
    pub kind: u8,
    pub damage: u8,
    pub setting: u8,
}

impl Stock {
    pub(super) fn attacks(self, m: &Mech) -> bool {
        match self.kind {
            VIBRA => i32::from(m.tonnage) > i32::from(self.setting) - 10,
            // This hook resolves ground entry or a completed landing. MegaMek
            // tests active fields on airborne steps only (TWGameManager).
            ACTIVE => false,
            _ => true,
        }
    }
    fn trigger(self) -> u8 {
        if self.kind == ACTIVE || self.damage < 15 {
            9
        } else if self.damage < 25 {
            8
        } else {
            7
        }
    }
}

pub(super) fn stock_field(
    b: &Board,
    at: Coord,
    owner: u8,
    controller: i32,
    stock: Stock,
    read: Option<(u64, bool)>,
) -> Result<u64, &'static str> {
    if !b.switches.on(crate::equipment_switches::MINES)
        || !b.in_bounds(at)
        || owner > 1
        || controller < 0
        || !matches!(stock.kind, 0 | ACTIVE | VIBRA | INFERNO)
        || !(1..=30).contains(&stock.damage)
        || stock.kind != VIBRA && stock.setting != 0
    {
        return Err("invalid stock mine");
    }
    let mut fields = b.mines.write();
    if read.is_none() {
        if let Some(f) = fields.iter_mut().find(|f| {
            f.at == at
                && f.controller == controller
                && f.stock.is_some_and(|v| v.kind == stock.kind)
        }) {
            let v = f.stock.as_mut().unwrap();
            v.damage = (v.damage + stock.damage).min(30);
            f.groups = v.damage.div_ceil(5);
            f.tn = v.trigger();
            f.public = true;
            return Ok(f.id);
        }
    }
    let (id, public) = read.unwrap_or_else(|| (delivery_id(&fields), true));
    if id == 0
        || fields
            .iter()
            .any(|f| f.id == id || f.controller == controller && f.owner != owner)
    {
        return Err("invalid stock mine identity");
    }
    let seen = if read.is_some() && owner != 0 && !public {
        vec![0]
    } else {
        vec![]
    };
    fields.push(Field {
        at,
        id,
        controller,
        owner,
        groups: stock.damage.div_ceil(5),
        tn: stock.trigger(),
        public,
        seen,
        stock: Some(stock),
    });
    Ok(id)
}

pub(super) fn stock_hit(
    b: &Board,
    m: &mut Mech,
    f: &mut Field,
    mut v: Stock,
    immediate: bool,
    rng: &mut Rng,
) {
    if v.kind == INFERNO {
        m.outside_heat = m.outside_heat.saturating_add((v.damage / 2) * 2);
        if rng.roll_2d6() < f.tn {
            return;
        }
    } else {
        let mut left = v.damage;
        while left > 0 && m.alive {
            let loc = crate::quad6::kick_location(m, Arc::Front, rng);
            crate::combat::apply_damage_from(
                b,
                m,
                loc,
                false,
                u32::from(left.min(5)),
                HitClass::of(Source::Area),
                false,
                false,
                immediate,
                rng,
            );
            left = left.saturating_sub(5);
        }
    }
    v.damage = v.damage.saturating_sub(5);
    f.stock = Some(v);
    f.groups = v.damage.div_ceil(5);
    if v.kind != 0 {
        f.tn = v.trigger();
    }
}

fn setting(units: &[Mech], m: &Mech, at: Coord) -> u8 {
    let mut best = f32::NEG_INFINITY;
    let mut chosen = 20;
    for tons in (20..=100).step_by(10) {
        let mut score = 0.;
        for u in units.iter().filter(|u| u.alive && u.walk_on == 0) {
            let distance = at.distance(u.pos);
            let diff = i32::from(u.tonnage) - tons;
            if diff <= -10 || distance > 6 {
                continue;
            }
            let mut value = 1. / (1 + distance) as f32;
            if distance > 0 && diff / 10 >= distance {
                value *= 0.1;
            }
            score += if u.team == m.team { -value } else { value };
        }
        if score > best {
            chosen = tons;
            best = score;
        }
    }
    chosen as u8
}

pub(super) fn stock_impact(
    b: &Board,
    units: &[Mech],
    m: &Mech,
    a: &HexAttack,
    load: Munition,
    margin: i32,
    rng: &mut Rng,
) {
    let mut center = a.hex;
    let mut damage = m.weapons[a.w_idx].wtype.spec().cluster_rack;
    let kind = match load {
        Munition::ThunderAugmented => {
            damage = damage.div_ceil(2);
            0
        }
        Munition::ThunderActive => ACTIVE,
        Munition::ThunderVibrabomb => VIBRA,
        Munition::ThunderInferno => INFERNO,
        _ => return,
    };
    if margin > 0 {
        let dir = rng.d6() - 1;
        for _ in 0..margin {
            center = center.neighbor(dir);
        }
        damage = damage.saturating_sub(5);
    }
    if damage == 0 || !b.in_bounds(center) {
        return;
    }
    let sensitivity = if kind == VIBRA {
        setting(units, m, a.hex)
    } else {
        0
    };
    for at in
        std::iter::once(center).chain((0..6).filter(|_| kind == 0).map(|d| center.neighbor(d)))
    {
        let _ = stock_field(
            b,
            at,
            m.team,
            controller(m),
            Stock {
                kind,
                damage,
                setting: sensitivity,
            },
            None,
        );
    }
}

pub(super) fn stock_value(
    b: &Board,
    units: &[Mech],
    m: &Mech,
    gun: WeaponType,
    load: Munition,
    at: Coord,
) -> f32 {
    let rack = gun.spec().cluster_rack;
    let risk = |at: Coord| {
        if b.in_bounds(at) {
            traffic(units, m.team, at)
        } else {
            0.
        }
    };
    let pressure = match load {
        Munition::ThunderAugmented => {
            (risk(at) + (0..6).map(|d| risk(at.neighbor(d))).sum::<f32>()) * 0.5
        }
        Munition::ThunderActive => units
            .iter()
            .filter(|u| {
                u.alive
                    && u.effective_jump_mp() > 0
                    && u.pos.distance(at) <= i32::from(u.effective_jump_mp())
            })
            .map(|u| if u.team == m.team { -0.16 } else { 0.16 })
            .sum(),
        _ => risk(at),
    };
    let tn = if load == Munition::ThunderActive || rack < 15 {
        9
    } else {
        8
    };
    pressure
        * f32::from(rack)
        * if load == Munition::ThunderVibrabomb {
            1.
        } else {
            crate::combat::prob_2d6(tn)
        }
}
