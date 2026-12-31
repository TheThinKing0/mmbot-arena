//! Reuses only the weapon term. Kicks, armour exposure, line of sight, spotting and ECM are evaluated again in every
//! position.
use super::*;
use bot_sim::{los::LosResult, mech::WeaponType};

#[derive(PartialEq, Eq, Debug)]
struct Shooter {
    pos: Coord,
    facing: u8,
    prone: bool,
    charging: bool,
    gunnery: u8,
    sensors: u8,
    tc: bool,
    probe: i32,
    modifiers: [i32; 4],
    cooling: u64,
    mounts: Vec<(WeaponType, u8, bool, bool, u16, bool)>,
    /// Rounds of every load of the launchers whose load follows the distance.
    loads: Vec<u16>,
}
impl Shooter {
    fn new(a: &Mech, net: f64) -> Self {
        let mounts = (0..a.num_weapons as usize)
            .map(|i| {
                let w = a.weapons[i];
                (
                    w.wtype,
                    w.loc,
                    w.rear_mounted,
                    a.weapon_ready(i),
                    a.ammo_for(w.wtype),
                    w.guided(),
                )
            })
            .collect();
        Self {
            pos: a.pos,
            facing: a.facing,
            prone: a.prone,
            charging: a.charge.is_some(),
            gunnery: a.gunnery,
            sensors: a.sensor_hits,
            tc: a.has_targeting_computer,
            probe: bot_sim::probe::range(a),
            modifiers: [
                a.attacker_move_mod(),
                a.heat_fire_mod(),
                a.arm_fire_mod(LOC_LA),
                a.arm_fire_mod(LOC_RA),
            ],
            cooling: net.to_bits(),
            mounts,
            loads: a.weapons[..a.num_weapons as usize].iter().flat_map(|w| w.wtype.loads()).map(|&x| a.ammo_for(x)).collect(),
        }
    }
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub(super) struct Target {
    pos: Coord,
    prone: bool,
    immobile: bool,
    tmm: i32,
    stealth: bool,
    narc: bool,
    los: LosResult,
    spot: Option<i32>,
    ecm: bot_sim::ecm6::EcmFlags,
    guided: bool,
    /// What heat does to it, if the shooter has a plasma weapon: it follows the target's heat, guns and armour.
    heat: u64,
}
impl Target {
    pub(super) fn new(board: &Board, a: &Mech, b: &Mech, los: LosResult, spot: Option<i32>, ecm: bot_sim::ecm6::EcmFlags, guided: bool) -> Self {
        Self {
            pos: b.pos,
            prone: b.prone,
            immobile: b.is_immobile(),
            tmm: b.tmm(),
            stealth: b.stealth_active,
            narc: bot_sim::narc6::carries(b, bot_sim::narc6::HOMING),
            los,
            spot,
            ecm,
            guided,
            heat: if a.weapons[..a.num_weapons as usize].iter().any(|w| w.wtype.is_plasma()) {
                bot_sim::heat_worth::key(board, b)
            } else {
                0
            },
        }
    }
}

#[derive(Default)]
pub(super) struct Volley {
    shooter: Option<Shooter>,
    pub(super) targets: Vec<Option<(Target, f64)>>,
}
impl Volley {
    pub(super) fn prepare(&mut self, a: &Mech, net: f64, n: usize) {
        let shot = Shooter::new(a, net);
        if self.shooter.as_ref() != Some(&shot) {
            self.shooter = Some(shot);
            self.targets.clear();
        }
        self.targets.resize(n, None);
    }
}
