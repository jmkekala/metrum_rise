// SPDX-License-Identifier: GPL-3.0-or-later

//! Demand-driven daily growth pass built from authored baseline tuning.

mod admission;
mod building_actions;
mod config;
mod credits;
mod diagnostics;
mod display;
mod execution;
mod queued;
mod setup;
mod snapshot;
mod spawn_need;
pub mod supply;
mod system;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod fixtures;
#[cfg(test)]
pub(crate) mod tests;
mod types;
mod viability;
mod workforce;

use metrum_rise_sim::simulation::economy::demand::actions;
#[cfg(any(test, feature = "test-support"))]
pub use actions::demand_building_action_key;
pub use actions::{
    DemandBuildingActionKey, DemandBuildingActionPlan, DemandLevelChangeAction, DemandSpawnAction,
    DemandSpawnCandidate, DemandSpawnCandidatesByUse, DemandUseActionPlan, PlanningSlot,
};
#[cfg(test)]
pub(crate) use actions::SpawnSiteAvailability;
pub use diagnostics::{
    BuildingActionDiagnosticsByUse, HouseholdAdmissionDiagnostics, HouseholdRemovalDiagnostics,
};
pub use execution::{
    ConstructionPermit, LevelChangeRefusal, QueuedLevelChange, SpawnPermit, StartRefusal,
};
pub(crate) use execution::DemandLevelChangeGuard;
#[cfg(any(test, feature = "test-support"))]
pub use execution::{door_digest, level_change_permit};
pub use display::{GrowthDisplay, GrowthDisplayKey};
pub(crate) use snapshot::SavedDemandSnapshot;
pub use spawn_need::retain_setup_store_spawns;
#[cfg(test)]
pub(crate) use spawn_need::StoreSizes;
pub(crate) use spawn_need::WantedShop;
#[cfg(any(test, feature = "test-support"))]
pub use supply::ProjectProof;
pub use supply::SavedParcelOwners;
pub use system::DemandSystem;
pub use system::PlanningPreparation;
#[cfg(any(test, feature = "test-support"))]
pub use system::VERIFY_LIVE_PASSES;
pub(crate) use types::UseTuningF32;

#[cfg(test)]
use crate::simulation::economy::definitions::load_runtime_economy_tuning;
#[cfg(test)]
use crate::simulation::network::types::NodeType;
#[cfg(test)]
use crate::simulation::zoning::ZoneType;
#[cfg(test)]
use config::load_builtin_demand_config;
#[cfg(test)]
use snapshot::{DailyDemandSnapshot, ResidentialOccupantSnapshot};
#[cfg(test)]
use spawn_need::{residential_missing_household_slots, select_residential_spawns};
