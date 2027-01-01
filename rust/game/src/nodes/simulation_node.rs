// SPDX-License-Identifier: GPL-3.0-or-later

//! dedicated background thread. The render thread reads only from a
//! `RenderSnapshot` that the sim thread writes after each tick.
//!
//! ### Method Mapping
//!
//! | Category | Method | Godot Caller |
//! |----------|--------|--------------|
//! | **System** | `undo_action` | `input_manager.gd` |
//! | | `create_blank_world` | future world-editor UI |
//! | | `save_game` | `input_manager.gd`, `main.gd` |
//! | | `load_game` | `input_manager.gd`, `main.gd` |
//! | | `save_world_definition` | future world-editor UI |
//! | | `load_world_definition` | future world-editor UI |
//! | | `start_new_game` | `input_manager.gd` |
//! | | `get_perf_stats` | `debug_panel.gd` |
//! | | `get_economy_overview` | `economy_overview.gd` |
//! | | `get_population_overview` | `economy_overview.gd` |
//! | | `get_education_overview` | `economy_overview.gd` |
//! | | `get_burial_warnings` | `city_to_do.gd` |
//! | | `get_schooling_warnings` | `city_to_do.gd` |
//! | | `get_care_warnings` | `city_to_do.gd` |
//! | | `get_city_calls` | `city_to_do.gd` |
//! | | `set_economy_service_funding` | `economy_overview.gd` |
//! | | `get_growth_overview` | `main_ui.gd` |
//! | | `apply_money_and_max_demand_cheat` | `input_manager.gd` |
//! | | `get_treasury_balance` | `main_ui.gd` |
//! | | `get_agent_count` | `main_ui.gd` |
//! | **World Editor** | `is_world_editor_mode` | `world_editor.gd` |
//! | | `create_blank_world` | `world_editor.gd` |
//! | | `save_world_definition` | `world_editor.gd` |
//! | | `load_world_definition` | `world_editor.gd` |
//! | | `begin_world_lake_fill_preview` | `world_editor.gd` |
//! | | `update_world_lake_fill_preview` | `world_editor.gd` |
//! | | `get_world_lake_fill_preview` | `world_editor.gd` |
//! | | `commit_world_lake_fill_preview` | `world_editor.gd` |
//! | | `cancel_world_lake_fill_preview` | `world_editor.gd` |
//! | | `paint_world_deposit` | `world_editor.gd` |
//! | | `erase_world_deposit` | `world_editor.gd` |
//! | | `get_world_deposit_overlay_data` | `terrain.gd` |
//! | | `get_coal_pit_overlay_data` | `terrain_work_area_mask.gd` |
//! | | `get_coal_pit_overlay_size` | `terrain_work_area_mask.gd` |
//! | | `get_coal_pit_overlay_world_bounds` | `terrain_work_area_mask.gd` |
//! | | `get_coal_pit_overlay_revision` | `terrain.gd` |
//! | | `get_agriculture_field_overlay_data` | `terrain_work_area_mask.gd` |
//! | | `get_agriculture_field_overlay_size` | `terrain_work_area_mask.gd` |
//! | | `get_agriculture_field_overlay_world_bounds` | `terrain_work_area_mask.gd` |
//! | | `get_agriculture_field_overlay_revision` | `terrain.gd` |
//! | | `get_biome_at` | debug probes |
//! | | `get_biome_debug_map` | `terrain.gd` (debug view `biome`) |
//! | | `get_biome_patch` | `terrain.gd` (patch materials, grass) |
//! | | `get_biome_grid` | none yet (the forest floor's CPU stamping) |
//! | | `get_biome_map_revision` | `terrain.gd`, `terrain_biome_debug.gd` |
//! | | `get_biome_edit_generation`, `get_biome_patch_generation` | `terrain.gd`, `terrain_biome_debug.gd` (live painting) |
//! | | `paint_biome`, `end_biome_stroke`, `get_biome_brush_max_radius` | `biome_brush_tool.gd` |
//! | | `get_biome_debug_colors` | `biome_brush_tool.gd` |
//! | | `get_peat_field_overlay_data` | `terrain_work_area_mask.gd` |
//! | | `get_peat_field_overlay_size` | `terrain_work_area_mask.gd` |
//! | | `get_peat_field_overlay_world_bounds` | `terrain_work_area_mask.gd` |
//! | | `get_peat_field_overlay_strip_table` | `terrain.gd` |
//! | | `get_felled_ground_data` | `terrain_work_area_mask.gd` |
//! | | `get_felled_ground_size` | `terrain_work_area_mask.gd` |
//! | | `get_felled_ground_world_bounds` | `terrain_work_area_mask.gd` |
//! | | `get_felled_ground_revision` | `terrain.gd` |
//! | **Environment** | `get_environment_image` | `terrain.gd` |
//! | | `get_environment_legend` | `view_legend.gd` |
//! | **Terrain** | `sculpt_terrain` | `terrain_tool.gd` |
//! | | `smooth_terrain` | `world_editor.gd` |
//! | | `slope_terrain` | `world_editor.gd` |
//! | | `is_terrain_dirty` | `terrain.gd` |
//! | | `acknowledge_terrain_patches` | `terrain.gd` |
//! | | `get_terrain_patch_layout` | `terrain.gd`, `water.gd` |
//! | | `get_dirty_terrain_patch_payload_states` | `terrain.gd` |
//! | | `request_terrain_patch_payloads` | `terrain.gd` |
//! | | `poll_ready_terrain_patch_payloads` | `terrain.gd` |
//! | | `get_terrain_border_loop` | `terrain.gd`, `water.gd` |
//! | | `get_height_at` | `road_tool.gd`, `building_tool.gd` |
//! | | `intersect_terrain` | `world_editor.gd`, `terrain.gd` (authored base) |
//! | | `get_world_surface_height` | `road_tool.gd` |
//! | | `intersect_world_surface` | `road_tool.gd`, `select_tool.gd`, `input_manager.gd` |
//! | **Water** | `is_water_dirty` | `water.gd` |
//! | | `acknowledge_water_patches` | `water.gd` |
//! | | `get_dirty_water_patch_payload_states` | `water.gd` |
//! | | `request_water_patch_payloads` | `water.gd` |
//! | | `poll_ready_water_patch_payloads` | `water.gd` |
//! | | `request_water_patch_meshes` | `water.gd` |
//! | | `poll_ready_water_patch_meshes` | `water.gd` |
//! | | `clear_water_patch_mesh_cache`, `drop_unrequested_water_patch_meshes` | `water.gd` |
//! | | `get_water_patch_debug` | `water.gd` |
//! | | `get_water_patch_authored_fill_debug` | `water.gd` |
//! | | `get_water_border_depths` | `water.gd` |
//! | **Network** | `add_road` | `road_tool.gd` |
//! | | `is_network_dirty` | `network_renderer.gd` |
//! | | `get_network_render_generation` | `network_renderer.gd` |
//! | | `acknowledge_network_render` | `network_renderer.gd` |
//! | | `get_road_mesh_data` | `network_tool.gd` (coordinated by `network_renderer.gd`) |
//! | | `request_preview_road_surface` | `road_tool.gd` |
//! | | `get_preview_road_surface_result` | `road_tool.gd` |
//! | | `get_road_surface_debug_data` | `network_tool.gd` |
//! | | `get_road_surface_probe_debug` | `network_tool.gd` |
//! | | `road_tool_pointer`, `road_tool_pointer_at` | `road_tool.gd` |
//! | | `road_tool_tick`, `road_tool_press`, `road_tool_action`, `road_tool_set_flag` | `road_tool.gd` |
//! | | `check_border_candidate` | `road_tool.gd` |
//! | | `set_border_connection` | `road_tool.gd` |
//! | | `get_bulldoze_target_at` | `bulldoze_tool.gd` |
//! | | `bulldoze_at` | `bulldoze_tool.gd` |
//! | **Services** | `get_service_building_assets` | `main_ui.gd` |
//! | | `get_service_building_placement_preview` | `service_building_tool.gd` |
//! | | `place_service_building` | `service_building_tool.gd` |
//! | **Zoning** | `get_zone_profiles` | `zoning_tool.gd`, `asset_editor.gd` |
//! | **Parcel paint** | `paint_begin`, `paint_move`, `paint_commit`, `paint_cancel` | `paint_tool.gd` |
//! | | `paint_values` | `build_menu/zoning_page.gd` |
//! | **Agents** | `advance_agent_frame` | `agents.gd` (installs the frame a background job prepared, starts the next; `RENDER-47`) |
//! | | `get_agent_draw_distances` | `agents.gd` (the fade bands of the agents' shaders) |
//! | | `get_car_render_data` | `agents.gd` |
//! | | `smooth_car_render_data` | `vehicle_ground_support_test.gd`, `agent_inspector_test.gd` (the same frame, synchronous) |
//! | | `ground_car_transforms` | `vehicle_ground_support_test.gd` |
//! | | `get_changed_car_buckets` | `vehicle_ground_support_test.gd` (the car buckets to upload) |
//! | | `update_agent_view` | `agents.gd` (culling rectangle from the camera) |
//! | | `set_camera_aabb` | tests (culling update) |

use godot::classes::{INode3D, Node3D};
use godot::prelude::*;

use crate::config;
use crate::nodes::sim::core::{
    CoreTurnstile, RenderSnapshot, RoadPreviewRequest, RoadToolShared, SERVICE_POLICY_ELECTRICITY,
    SimCommand, SimCore, run_sim_thread,
};
use crate::simulation::economy::city_books::DailyBudgetLedgerEntry;
#[cfg(test)]
use crate::nodes::sim::core::road_tool_snapshot_from_core;
use crate::nodes::sim::core::{
    WorldLakeFillPreview, WorldLakeFillPreviewStatus, WorldWaterFillKind,
};
use crate::nodes::sim::render::water::{
    CachedWaterPatchMesh, WaterPatchMeshBuildInput, WaterPatchMeshCacheKey,
    water_patch_depth_signature,
};
use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::road_edit::RoadPreviewValidation;
use crate::simulation::terrain::TerrainPatchSnapshot;
use crate::simulation::vegetation::VegetationConfig;
use crate::simulation::water::WaterPatchSnapshot;

use crate::debug_log;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

mod agent_frame_api;
mod agent_inspection_api;
mod gutter_api;
mod road_paint_api;
mod bins_api;
mod chimney_smoke_api;
mod near_buildings_api;
mod road_bodies_api;
mod hearse_api;
mod service_api;
mod taxi_api;
mod asset_api;
pub(crate) mod async_backdrop;
mod async_clear_poles;
pub(crate) mod async_horizon;
mod async_jobs;
mod async_terrain;
mod biome_api;
mod building_lod_api;
mod cell_zoning_api;
mod core_lock_stats;
mod economy_api;
pub(crate) mod graded_tiles_api;
mod gridlock_api;
mod junction_debug_api;
mod network_api;
mod paint_api;
mod parcel_draw_api;
mod parking_api;
mod road_hydration_api;
mod system_api;
mod terrain_api;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;
mod variant_export;
pub(crate) mod vegetation_api;
mod water_api;
mod world_api;
mod forest_roads_api;
mod zoning_api;

use async_terrain::{
    TerrainPatchPayload, TerrainPatchPayloadAsyncState, TerrainPatchPayloadData,
    TerrainPatchPayloadRequest, TerrainPatchPayloadRequestState, TerrainPayloadWorkerPerf,
    WaterPatchMeshAsyncState, WaterPatchPayload, WaterPatchPayloadAsyncState,
    WaterPatchPayloadRequest,
};
use variant_export::budget_ledger_entry_dict;

const CHEAT_MONEY_GRANT_AMOUNT: f64 = 1_000_000.0;

#[derive(GodotClass)]
#[class(base=Node3D)]
/// The central simulation node exposed to Godot.
///
/// All simulation state is in [`SimCore`] behind an `Arc<Mutex<>>`. This struct
/// holds only Godot-facing fields plus the handles needed to communicate with the
/// background sim thread.
pub struct SimulationNode {
    /// All simulation state — ticked by the background thread.
    pub(crate) core: Arc<Mutex<SimCore>>,
    player_vehicle: Arc<Mutex<Vec<crate::simulation::economy::agents::RoadBody>>>,
    /// Puts a call that waits for the core ahead of the sim thread's next frame (`CODE-25`).
    pub(crate) core_turnstile: Arc<CoreTurnstile>,
    /// Latest pre-computed rendering data from the sim thread.
    pub(crate) snapshot: Arc<RwLock<RenderSnapshot>>,
    /// Background sim thread handle.
    pub(crate) sim_thread: Option<std::thread::JoinHandle<()>>,
    /// Channel to send commands (speed changes, quit) to the sim thread.
    pub(crate) cmd_tx: std::sync::mpsc::Sender<SimCommand>,
    /// Receiver held here until `ready()` transfers it to the background thread.
    pub(crate) cmd_rx: Option<std::sync::mpsc::Receiver<SimCommand>>,
    /// Identity of the latest placement whose single completion may be polled by the editor.
    pub(crate) road_commit_request_id: i64,
    /// One bounded completion receiver; replacing it abandons feedback, never the queued edit.
    pub(crate) road_commit_result:
        Option<std::sync::mpsc::Receiver<crate::nodes::sim::core::RoadCommitAck>>,
    /// The industry tool's roads offered with a forest area (`ECON-82`).
    pub(crate) forest_roads: forest_roads_api::ForestRoadsBridge,
    /// The answer to the last undo or redo queued, and whether it was a redo (round X1): read
    /// once by `take_undo_answer`, replaced by the next one.
    pub(crate) undo_answer: Option<(
        std::sync::mpsc::Receiver<crate::nodes::sim::undo::UndoOutcome>,
        bool,
    )>,
    /// The road tool's published view (cursor picking, hover, terrain jobs) and its preview
    /// context, both read without locking SimCore (`ROAD-68-E`).
    pub(crate) road_tool: Arc<RoadToolShared>,
    /// The road tool session (`ROAD-112`): cursor, stroke, chain and commit of the drawing modes
    /// it drives, the tool's intent (road type, lanes, median, parking, attributes, options; the
    /// one copy, round R2-6) and the preview the bridge ran for its stroke. Main thread only.
    pub(crate) road_tool_session: network_api::road_tool::RoadToolBridge,
    /// The parcel paint tool's gesture and its preview's buffers (`PARCEL-09` part 2): a
    /// gesture in progress, never in `SimCore`, a save or the undo stack. Main thread only.
    paint: paint_api::PaintBridge,
    /// The roundabout tool's node markers' buffers (`ROAD-112` R2-8). Main thread only.
    node_markers: network_api::NodeMarkers,
    /// The player's road types (`ROAD-101`), read from `user://road_types.json` on first use:
    /// tool configuration, never in `SimCore`, a save or the undo stack.
    pub(crate) road_types:
        Mutex<Option<crate::simulation::network::road_types::library::RoadTypeLibrary>>,
    /// Water mesh jobs currently being prepared outside the Godot frame.
    pub(crate) water_patch_mesh_jobs: Arc<Mutex<WaterPatchMeshAsyncState>>,
    /// Main-thread presentation cache; never serialized or used by simulation decisions.
    pub(crate) building_lods: crate::nodes::sim::render::building_lod::spatial::SpatialBatches,
    /// The smoking chimneys by building chunk (`CIV-07`); presentation state like
    /// `building_lods`.
    pub(crate) chimney_smoke: crate::nodes::sim::render::chimney_smoke::ChimneySmoke,
    /// What the last pack load read, so a world load does not read it again (`RENDER-96`).
    pub(crate) loaded_packs: Option<asset_api::LoadedPacks>,
    /// The building LOD batches' `RenderingServer` slots (`RENDER-32-L`), once
    /// `building_lods.gd` gave the scenario; presentation state like `building_lods`.
    pub(crate) building_draw: Option<building_lod_api::BuildingDraw>,
    /// The network a load's road chunks hydrate from (`RENDER-32-P`), until the hydration ends;
    /// presentation state like `building_lods`.
    pub(crate) road_hydration: Option<road_hydration_api::RoadHydrationSource>,
    /// The agents' frame (walkers, smoothed cars, parked publication, caster candidates)
    /// between the main thread and its background job (`RENDER-47`); presentation state, never
    /// serialized or read by the simulation.
    agent_lane: crate::nodes::sim::render::agent_frame::AgentFrameLane,
    // The cars the player shoved, for the next frame, and what the installed one said of them.
    car_shoves: crate::nodes::sim::render::car_shoves::CarShoves,
    /// The installed frame's outputs: the drawn car buffers by bucket and the buckets it
    /// changed, the drawn walker buffers by type and the types it changed (`RENDER-28`), its
    /// split, and where the watched car was drawn.
    car_buffers: VarDictionary,
    changed_car_buckets: PackedInt64Array,
    // The vehicle catalogue revision of the installed frame's snapshot (`RENDER-65`).
    vehicle_revision: u64,
    walker_buffers: VarDictionary,
    changed_walker_buckets: PackedInt64Array,
    agent_parts: agent_frame_api::AgentParts,
    watched_origin: Option<(i64, glam::Vec3)>,
    /// The render ID whose drawn origin the next frame reports (the agent inspector's).
    watched_car: std::cell::Cell<i64>,
    /// The doors near the player on foot and the people of the player's jobs (`RENDER-149`).
    doors_near: std::cell::RefCell<crate::nodes::sim::core::DoorsNear>,
    /// The last answer of `get_world_surface_height` (`PERF-53`).
    ground_asked: std::cell::RefCell<crate::nodes::sim::core::GroundAsked>,
    /// The caster candidates handed to the stream node's shadow-only twins (`RENDER-15`).
    agent_caster_feed: crate::nodes::sim::render::agent_frame::SharedCasterFeed,
    /// Last camera origin reported with agent culling, shared by interpolated vehicle grounding.
    pub(crate) render_camera_position: Option<Vector2>,
    /// The camera's position with it, the eye the caster candidates are kept about.
    render_eye: Option<Vector3>,
    /// Stuck-at-junction detector; exists only while the `junction_connectors` view is on.
    junction_stalls:
        Option<crate::simulation::economy::agents::junction_stalls::JunctionStallDetector>,
    terrain_patch_payload_jobs: Arc<Mutex<TerrainPatchPayloadAsyncState>>,
    /// Graded terrain residency work in flight and waiting for Godot's poll (`TERRAIN-07-D`).
    graded_jobs: Arc<Mutex<graded_tiles_api::GradedResidencyJobs>>,
    /// Vegetation patch products prepared on the background pool (`RENDER-32-D`).
    vegetation_jobs: Arc<Mutex<vegetation_api::VegetationJobs>>,
    /// Stale terrain land covers rebuilt on the background pool (`RENDER-40`).
    land_cover_jobs: Arc<Mutex<vegetation_api::LandCoverJobs>>,
    /// What the forest floor's chunks read, read on the background pool (`RENDER-155`).
    floor_readings: Arc<Mutex<vegetation_api::FloorReadings>>,
    /// The shore's water plant field, built in blocks as read (`VEG-47`).
    water_plants: Mutex<crate::simulation::water::plants::WaterPlantCache>,
    /// The far water tint's window of that field, read on the background pool (`RENDER-135`).
    water_plant_window: Arc<vegetation_api::WaterPlantWindow>,
    /// The backdrop's product and its sampling job's memory (`TERRAIN-41` D1).
    backdrop: Arc<crate::nodes::sim::render::stream::layers::backdrop::BackdropShared>,
    /// The graded edit journal's latest serial (`T61 (2)`), read without the core lock.
    graded_edit_serial: Arc<std::sync::atomic::AtomicU64>,
    water_patch_payload_jobs: Arc<Mutex<WaterPatchPayloadAsyncState>>,
    /// Payload and mesh jobs in flight on Rayon's pool, waited for when the node is freed.
    async_jobs: Arc<async_jobs::AsyncJobs>,
    /// True when running in headless benchmark mode.
    pub(crate) benchmark_mode: bool,
    /// True when launched with `--asset-editor`. Sim thread is not started;
    /// the node runs a 512 m sandbox for preview only.
    pub(crate) asset_editor_mode: bool,
    /// True when launched with `--world-editor`. The node boots the blank-world
    /// authoring shell and keeps the simulation thread available for terrain /
    /// future water authoring workflows.
    pub(crate) world_editor_mode: bool,
    /// Incremented every Godot frame in benchmark mode.
    pub(crate) benchmark_tick_count: u32,
    /// Last day for which benchmark CSV has been written.
    pub(crate) last_logged_day: u32,
    /// Accumulated Godot render time (unused by sim, kept for potential UI use).
    pub(crate) time_passed: f64,
    /// Why the last world replacement (load, new game, blank world) was refused, as the
    /// player reads it; empty after one that succeeded.
    world_load_error: String,
    world_load_notice: String,
    base: Base<Node3D>,
}

impl SimulationNode {
    // ── Lifecycle ──

    /// Acquires the sim-core mutex: at once when it is free, else when the sim thread's frame
    /// or edit in progress ends, ahead of its next one (`CODE-25`, [`CoreTurnstile`]).
    ///
    /// Poisoning is an authoritative simulation failure: callers must not expose
    /// potentially partial state after a failed phase.
    #[inline]
    #[track_caller]
    fn lock_core(&self) -> CoreGuard<'_> {
        CoreGuard::new(
            Self::wait_for_shared_core(&self.core_turnstile, &self.core),
            &self.snapshot,
        )
    }

    /// [`Self::lock_core`] for a caller that holds its own reference to the core.
    #[track_caller]
    fn wait_for_shared_core<'a>(
        turnstile: &CoreTurnstile,
        core: &'a Mutex<SimCore>,
    ) -> std::sync::MutexGuard<'a, SimCore> {
        // The perf channel's main-thread counts (`CODE-26`): one relaxed load when off.
        let start = core_lock_stats::enabled().then(std::time::Instant::now);
        let guard = turnstile
            .wait_for(core)
            .expect("simulation core lock poisoned by a failed authoritative phase");
        if let Some(start) = start {
            core_lock_stats::note_wait(std::panic::Location::caller(), start);
        }
        guard
    }

    /// Non-blocking mutex acquire. Returns `None` if the sim thread currently holds
    /// the lock (e.g., during `add_road_internal`). Used for per-frame read-only
    /// calls (terrain raycast, network snap) so the Godot main thread never stalls
    /// waiting for an in-progress road placement.
    #[inline]
    #[track_caller]
    fn try_lock_core(&self) -> Option<CoreGuard<'_>> {
        Self::try_lock_shared_core(&self.core).map(|guard| CoreGuard::new(guard, &self.snapshot))
    }

    /// [`Self::lock_core`] when `wait`, else [`Self::try_lock_core`]: a per-frame query that
    /// one-shot callers (a click, a test reading the answer) ask to wait for the core
    /// (`CODE-20`). Under load the simulation thread can hold the core for long runs of frames.
    #[inline]
    #[track_caller]
    fn lock_core_if(&self, wait: bool) -> Option<CoreGuard<'_>> {
        if wait {
            Some(self.lock_core())
        } else {
            self.try_lock_core()
        }
    }

    #[track_caller]
    fn try_lock_shared_core(core: &Mutex<SimCore>) -> Option<std::sync::MutexGuard<'_, SimCore>> {
        let result = core.try_lock();
        // The perf channel's main-thread counts (`CODE-26`): one relaxed load when off.
        if core_lock_stats::enabled() {
            core_lock_stats::note_try(
                std::panic::Location::caller(),
                matches!(result, Err(std::sync::TryLockError::WouldBlock)),
            );
        }
        match result {
            Ok(g) => Some(g),
            Err(std::sync::TryLockError::WouldBlock) => None,
            Err(std::sync::TryLockError::Poisoned(_)) => {
                panic!("simulation core lock poisoned by a failed authoritative phase")
            }
        }
    }
    // Whether `pos` lies within `threshold` of the map's edge (the road tool's rule, `pick.rs`).
    fn road_tool_is_near_border(pos: Vector3, half_w: f32, half_h: f32, threshold: f32) -> bool {
        crate::nodes::sim::road_tool::pick::is_near_border(pos, half_w, half_h, threshold)
    }

    /// Returns the dimensions of the heightmap.
    pub fn get_heightmap_size_internal(&self) -> Vector2 {
        let core = self.lock_core();
        Vector2::new(core.heightmap.width as f32, core.heightmap.height as f32)
    }

    /// Spawns the background simulation thread.
    fn start_sim_thread(&mut self) {
        if let Some(rx) = self.cmd_rx.take() {
            let _ = self.cmd_tx.send(SimCommand::PlayerVehicle(Arc::clone(&self.player_vehicle)));
            let core = Arc::clone(&self.core);
            let turnstile = Arc::clone(&self.core_turnstile);
            let snap = Arc::clone(&self.snapshot);
            let road_query = Arc::clone(&self.road_tool);
            self.sim_thread = Some(std::thread::spawn(move || {
                run_sim_thread(core, turnstile, snap, road_query, rx);
            }));
        }
    }

    /// The latest publication of the values per-frame queries read (`CODE-26`): never the
    /// core lock, O(1).
    fn frame_queries(&self) -> crate::nodes::sim::core::FrameQueries {
        self.snapshot.read().unwrap().queries.clone()
    }

    /// Rebuilds the render snapshot immediately from the current core state.
    fn refresh_snapshot_from_core(&self) {
        let (snapshot, road_tool_publication, road_tool_land) = {
            let mut core = self.lock_core();
            let snapshot = core.build_snapshot();
            let road_tool_publication = core.publish_road_tool_view();
            (snapshot, road_tool_publication, core.refresh_road_tool_land())
        };
        snapshot.install(&self.snapshot);
        if let Some(publication) = road_tool_publication {
            self.road_tool.publish(publication);
        }
        if let Some(land) = road_tool_land {
            self.road_tool.publish_land(land);
        }
    }
}

/// The core, held by a bridge call on Godot's thread. Releasing it republishes the values the
/// per-frame queries read when the call changed them (`CODE-26`), so an edit is visible to the
/// frame that made it: the key compare is `O(1)` and allocation-free while nothing changed.
/// The core is released before the snapshot is written.
pub(crate) struct CoreGuard<'a> {
    // Fields drop in order: the core first, then the publication.
    core: std::sync::MutexGuard<'a, SimCore>,
    publication: FrameQueriesPublication<'a>,
}

// The publication a released core guard leaves for the render snapshot.
struct FrameQueriesPublication<'a> {
    snapshot: &'a RwLock<RenderSnapshot>,
    pending: Option<crate::nodes::sim::core::FrameQueries>,
}

impl<'a> CoreGuard<'a> {
    fn new(core: std::sync::MutexGuard<'a, SimCore>, snapshot: &'a RwLock<RenderSnapshot>) -> Self {
        Self {
            core,
            publication: FrameQueriesPublication {
                snapshot,
                pending: None,
            },
        }
    }
}

impl std::ops::Deref for CoreGuard<'_> {
    type Target = SimCore;

    fn deref(&self) -> &SimCore {
        &self.core
    }
}

impl std::ops::DerefMut for CoreGuard<'_> {
    fn deref_mut(&mut self) -> &mut SimCore {
        &mut self.core
    }
}

impl Drop for CoreGuard<'_> {
    fn drop(&mut self) {
        // A failed authoritative phase poisoned the core: publish nothing from it.
        if !std::thread::panicking() {
            self.publication.pending = self.core.refresh_frame_queries();
        }
    }
}

impl Drop for FrameQueriesPublication<'_> {
    fn drop(&mut self) {
        if let Some(queries) = self.pending.take() {
            let mut snapshot = self.snapshot.write().expect("render snapshot lock poisoned");
            if queries.newer(&snapshot.queries) {
                snapshot.queries = queries;
            }
        }
    }
}

#[godot_api]
impl SimulationNode {}

impl Drop for SimulationNode {
    fn drop(&mut self) {
        stop_workers(&self.cmd_tx, self.sim_thread.take(), &self.async_jobs);
    }
}

// Godot unloads the library soon after it frees its nodes. The node's thread and payload jobs
// run extension code and may own the last `SimCore` reference, so they must end before the node
// is gone, leaving its own reference to free the core (CODE-17).
fn stop_workers(
    commands: &std::sync::mpsc::Sender<SimCommand>,
    sim_thread: Option<std::thread::JoinHandle<()>>,
    jobs: &async_jobs::AsyncJobs,
) {
    let _ = commands.send(SimCommand::Stop);
    if let Some(thread) = sim_thread {
        // A panicked thread already reported its panic; there is nothing left to stop.
        let _ = thread.join();
    }
    jobs.wait();
}

#[godot_api]
impl INode3D for SimulationNode {
    fn init(base: Base<Node3D>) -> Self {
        debug_log!("init", "Simulation Engine Initialized");

        let args = godot::classes::Os::singleton().get_cmdline_user_args();
        let mut generate_benchmark = false;
        let mut run_benchmark = false;
        let mut asset_editor_mode = false;
        let mut world_editor_mode = false;
        for arg in args.as_slice() {
            match arg.to_string().as_str() {
                "--huge-map" | "--benchmark" => {
                    run_benchmark = true;
                }
                "--generate-benchmark" => {
                    generate_benchmark = true;
                }
                "--asset-editor" => {
                    asset_editor_mode = true;
                    // Always enable debug logging in the asset editor so creators
                    // can follow export/validation output in the terminal.
                    crate::debug::enable_debug_channels();
                }
                "--world-editor" => {
                    world_editor_mode = true;
                }
                _ => {}
            }
        }

        let config = if asset_editor_mode || world_editor_mode {
            WorldConfig::editor_sandbox()
        } else {
            WorldConfig::gameplay_default()
        };

        let benchmark_mode = run_benchmark || generate_benchmark;

        let mut core = SimCore::new(config);
        core.benchmark_mode = benchmark_mode;

        core.precompute_road_mesh_data();
        let initial_snapshot = core.build_snapshot();
        let road_tool = core
            .publish_road_tool_view()
            .expect("the initial roadbed generation must be publishable");
        let road_tool = Arc::new(RoadToolShared::from_publication(road_tool));
        let water_patch_mesh_jobs = Arc::new(Mutex::new(WaterPatchMeshAsyncState::new()));
        let terrain_patch_payload_jobs = Arc::new(Mutex::new(TerrainPatchPayloadAsyncState::new()));
        let water_patch_payload_jobs = Arc::new(Mutex::new(WaterPatchPayloadAsyncState::new()));
        let graded_edit_serial = core.graded_edit_serial();
        let core_arc = Arc::new(Mutex::new(core));

        let snapshot = Arc::new(RwLock::new(initial_snapshot));
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();

        if generate_benchmark {
            godot_print!("BENCHMARK GENERATION MODE — will build city, save, and exit");
        } else if run_benchmark {
            godot_print!("BENCHMARK RUN MODE — will load benchmark.sav and simulate");
        }

        Self {
            core: core_arc,
            player_vehicle: Default::default(),
            core_turnstile: Default::default(),
            snapshot,
            sim_thread: None,
            cmd_tx,
            cmd_rx: Some(cmd_rx),
            road_commit_request_id: 0,
            road_commit_result: None,
            forest_roads: Default::default(),
            undo_answer: None,
            road_tool,
            road_tool_session: Default::default(),
            paint: Default::default(),
            node_markers: Default::default(),
            road_types: Mutex::new(None),
            water_patch_mesh_jobs,
            building_lods: Default::default(),
            chimney_smoke: Default::default(),
            loaded_packs: None,
            building_draw: None,
            road_hydration: None,
            agent_lane: Default::default(),
            car_shoves: Default::default(),
            car_buffers: VarDictionary::new(),
            changed_car_buckets: PackedInt64Array::new(),
            vehicle_revision: 0,
            walker_buffers: VarDictionary::new(),
            changed_walker_buckets: PackedInt64Array::new(),
            agent_parts: Default::default(),
            watched_origin: None,
            watched_car: std::cell::Cell::new(-1),
            doors_near: std::cell::RefCell::default(),
            ground_asked: std::cell::RefCell::default(),
            agent_caster_feed: Default::default(),
            render_camera_position: None,
            render_eye: None,
            junction_stalls: None,
            terrain_patch_payload_jobs,
            graded_jobs: Default::default(),
            vegetation_jobs: Default::default(),
            land_cover_jobs: Default::default(),
            floor_readings: Default::default(),
            water_plants: Default::default(),
            water_plant_window: Default::default(),
            backdrop: Default::default(),
            graded_edit_serial,
            water_patch_payload_jobs,
            async_jobs: Default::default(),
            benchmark_mode,
            asset_editor_mode,
            world_editor_mode,
            benchmark_tick_count: 0,
            last_logged_day: 0,
            time_passed: 0.0,
            world_load_error: String::new(),
            world_load_notice: String::new(),
            base,
        }
    }

    fn ready(&mut self) {
        let args = godot::classes::Os::singleton().get_cmdline_user_args();
        let generate = args
            .as_slice()
            .iter()
            .any(|a| a.to_string() == "--generate-benchmark");
        let run = args
            .as_slice()
            .iter()
            .any(|a| matches!(a.to_string().as_str(), "--benchmark" | "--huge-map"));

        if generate {
            self.generate_benchmark_map();
            return; // generate_benchmark_map() calls quit() — never reaches thread spawn
        } else if run {
            self.run_benchmark_from_save();
        }

        // Asset editor mode: sandbox only — no simulation thread.
        if self.asset_editor_mode {
            godot_print!(
                "[asset-editor] sandbox ready — {:.0} m world, no simulation thread",
                WorldConfig::EDITOR_SANDBOX_WIDTH_M
            );
            debug_log!("asset-editor", "sandbox ready");
            return;
        }
        if self.world_editor_mode {
            godot_print!(
                "[world-editor] shell ready — blank-world authoring runtime, simulation thread available"
            );
            debug_log!("world-editor", "shell ready");
        }

        // Start the background simulation thread.
        self.start_sim_thread();
    }

    // The building batches' slots are `RenderingServer` objects no node owns: they are freed as
    // the node leaves the tree, before the scene's nodes and the looks' meshes are deleted
    // (`RENDER-41`); `Drop` may come after `building_lods.gd` freed the meshes.
    fn exit_tree(&mut self) {
        self.reset_building_draw();
    }

    fn process(&mut self, delta: f64) {
        self.time_passed += delta;

        if self.benchmark_mode {
            self.benchmark_tick_count += 1;

            // Periodic console log every 600 frames.
            if self.benchmark_tick_count.is_multiple_of(600) {
                let snap = self.snapshot.read().unwrap();
                godot_print!(
                    "[bench] frame={} agents={} agent_tick_us={} sim_tick_ms={:.2} pathfinds={} RSS={}MB",
                    self.benchmark_tick_count,
                    snap.agent_count,
                    snap.last_agent_tick_us,
                    snap.last_tick_ms,
                    snap.pathfind_count,
                    crate::nodes::sim::benchmark::rss_mb()
                );
            }

            // CSV log once per in-game day.
            {
                let day = self.snapshot.read().unwrap().current_day;
                if day > self.last_logged_day {
                    self.last_logged_day = day;
                    self.log_benchmark_to_csv();
                }
            }

            if self.benchmark_tick_count >= 3000 {
                godot_print!("[bench] DONE — 3000 frames complete. See benchmark_results.csv.");
                self.base_mut().get_tree().unwrap().quit();
            }
        }
    }
}
