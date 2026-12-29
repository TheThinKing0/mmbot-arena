//! Contracts for the mixed simulator. Implement on a position adapter with board,
//! phase, roster and observer context. No default rules or new legality decisions.
use crate::armour6::HitClass;
use crate::los::Arc;
use crate::rng::Rng;
use crate::unit::{EntityId, EquipmentId, Location, Pose, Travel, UnitOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub from: Pose,
    pub to: Pose,
    pub mode: Travel,
    pub backwards: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Piloting,
    Driving,
    Flight,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepCost {
    pub mp: u16,
    pub checks: Vec<(Check, i16)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sight {
    pub base: i32,
    pub top: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub attacker: Option<EntityId>,
    pub victim: EntityId,
    pub equipment: Option<EquipmentId>,
    pub side: Arc,
    pub class: HitClass,
    pub points: u32,
    pub aimed: Option<Location>,
    pub jump_damage: bool,
}

/// Look up both participants by server id. The receiver owns the current position.
/// Ok(None) means an illegal step or charge. Err means unsupported or incomplete.
/// The hit table is a description for planning, never a pre-rolled outcome.
pub trait UnitRules {
    type Error;
    type HitTable;
    type Effects;
    type FireArc;
    type Charge;

    fn options(&self) -> UnitOptions;
    fn movement_modes(&self, actor: EntityId) -> Result<Vec<Travel>, Self::Error>;
    fn step_cost(&self, actor: EntityId, step: Step) -> Result<Option<StepCost>, Self::Error>;
    fn sight(&self, unit: EntityId) -> Result<Sight, Self::Error>;
    fn firing_arcs(
        &self,
        actor: EntityId,
        mount: EquipmentId,
    ) -> Result<Vec<Self::FireArc>, Self::Error>;
    fn charge(
        &self,
        actor: EntityId,
        target: EntityId,
        path: &[Step],
    ) -> Result<Option<Self::Charge>, Self::Error>;
    fn hit_table(&self, hit: &Hit) -> Result<Self::HitTable, Self::Error>;
    fn apply_hit(&mut self, hit: &Hit, rng: &mut Rng) -> Result<Self::Effects, Self::Error>;
}
