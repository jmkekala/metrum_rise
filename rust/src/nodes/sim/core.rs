// SPDX-License-Identifier: GPL-3.0-or-later

//! Background simulation thread, `SimCore` state bundle, and `RenderSnapshot`.
//!
//! `SimCore` owns all simulation state. The background thread continuously ticks
//! it at ~60 Hz, writes a `RenderSnapshot` after every tick, and never touches
//! Godot objects. The Godot main thread reads render snapshots and locks the core
//! briefly for mutations. Interpolated off-lane vehicle poses also use a nonblocking
//! read of local surface indices; a busy core falls back to supported snapshot poses.

mod budget;
mod demand_requests;
mod entity_days;
mod entity_phases;
mod forest_patches;
mod forest_roads;
mod frame;
pub(crate) mod garbage;
pub(crate) mod service_fleet;
mod graded_edits;
mod graded_stage;
mod household_requests;
mod book_adoption;
pub(crate) mod lot_edges;
pub(crate) mod lot_fences;
mod parking;
#[cfg(all(test, debug_assertions))]
pub(crate) use parking::pause_parking_audit;
mod populated_city;
mod road_batch;
mod road_commit;
mod road_edit_plan;
mod road_edit_site;
mod road_preview;
mod road_rejection;
mod road_terrain_inputs;
mod road_tool_context;
mod road_tool_land;
mod scenario;
mod schedule;
pub(crate) mod street_scene;
mod snapshot;
mod state;
mod thread;
mod trips;
mod turnstile;
mod water_preview;
pub(crate) mod yard_outline;
mod yard_paving;

pub(crate) use budget::CityServicePolicy;
pub use budget::CityTreasury;
pub use lot_fences::grave_row_build;
pub use populated_city::{EconomyHourTimes, PopulatedCity, PopulatedCityBuildTimes};
pub(crate) use frame::FRAME_DT_S;
pub(crate) use populated_city::day_record;
pub(crate) use graded_edits::{GradedEdit, GradedEditJournal, GradedEditSelection, GradedInstallTiles};
pub(crate) use graded_stage::{GradedPose, GradedPreview, GradedUndo, ShownChanges};
pub(crate) use road_commit::RoadCommitAck;
pub(crate) use road_edit_plan::{CoreLand, RoadEditPlan, RoadLandSource, RoadLandTake};
pub(crate) use road_edit_site::{
    RoadEditSite, TriedGraphEdit, compile_closure, edge_grade, steepened_profile,
};
pub(crate) use road_rejection::{RejectedBy, RoadAttempt, RoadRejection};
#[cfg(test)]
pub(crate) use scenario::{install_bootstrap_assets, install_town_assets};
pub use scenario::{
    GrowthBusinessCashFlow, GrowthBusinessOutcome, GrowthDayRecord, GrowthReport, GrowthScenario,
};
#[cfg(test)]
pub(crate) use scenario::city_pack_folders;
pub(crate) use populated_city::stock::stock_entries;
pub(crate) use scenario::{fixture_entries, use_fixture_repository};
pub(crate) use schedule::SimEvent;
pub use snapshot::RenderSnapshot;
pub use state::SimCore;
pub(crate) use thread::SimCommand;

pub(crate) use budget::{
    DailyBudgetLedgerEntry, RoadUpkeepRoll, SERVICE_BUILD_COST_PER_LOT_CELL,
    SERVICE_POLICY_ELECTRICITY,
};
pub(crate) use road_preview::{
    GroundKey, RoadCorridorClearance, RoadPreviewRequest, RoadPreviewTimes, RoadToolQuerySnapshot,
    StrokePieces, ViewGround,
};
#[cfg(test)]
pub(crate) use road_preview::RoadPreview;
pub(crate) use road_terrain_inputs::RoadTerrainInputsLog;
pub(crate) use road_tool_context::{RoadPreviewContext, RoadToolPublisher, RoadToolShared};
pub(crate) use snapshot::{
    BuildingRemovalUndo, FrameQueries, SimulationRuntimeSnapshot, SimulationSnapshot, SurfaceView, VegetationEditUndo,
    WaterRuntimeSnapshot, access_phase_target,
};
pub(crate) use state::PendingDemandSpawnAction;
pub(crate) use thread::run_sim_thread;
pub(crate) use turnstile::CoreTurnstile;
pub(crate) use water_preview::{
    AuthoredWaterPatchFillDebug, WorldLakeFillPreview, WorldLakeFillPreviewStatus,
    WorldWaterFillKind,
};

pub(crate) use road_batch::{
    BATCH_TOO_LARGE_REASON, BatchPreview, BatchVerdict, RoadBatchRequest, polyline_length_m,
};
pub(crate) use forest_patches::WorkAreaPlants;
pub(crate) use forest_roads::{ForestRoadOffer, ForestRoadsAnswer, ForestRoadsRequest};
pub(crate) use road_commit::RoadCommitRequest;
#[cfg(test)]
pub(crate) use road_preview::road_tool_snapshot_from_core;
#[cfg(test)]
use snapshot::pedestrian_lane_surface_height;
#[cfg(test)]
use state::{
    absolute_operational_minute, demand_plan_has_non_spawn_actions, demand_plan_without_spawns,
};

#[cfg(test)]
mod tests;
