// SPDX-License-Identifier: GPL-3.0-or-later

//! Regression tests for simulation state, snapshots, demand cadence, and budget behavior.

mod biome_paint;
mod border_connection;
mod building_lod_fixture;
mod stream_pond_fixture;
mod building_site_terrain;
mod commute_bounds;
mod construction_throughput;
mod graded_edits_fixtures;
mod graded_edits;
mod gridlock_fixture;
mod graded_queries;
mod grid_alignment_fixtures;
mod grid_alignment;
mod junction_connector_sweep;
pub(super) mod fields_fixtures;
pub(super) mod fields;
mod forest_areas_fixtures;
mod flares_fixtures;
mod forest_areas;
mod forest_roads;
pub(super) mod graded_stage_fixtures;
pub(super) mod graded_stage;
pub(in crate::nodes::sim::core) mod parking_fixtures;
pub(in crate::nodes::sim::core) mod parking;
mod road_edit_order_fixtures;
mod road_edit_order;
mod road_families;
mod road_grade_separation;
mod road_gravel_fixtures;
mod road_gravel;
mod road_gravel_level_fixtures;
mod road_gravel_level;
mod road_mesh_seams_fixtures;
mod road_mesh_seams;
mod road_crosswalks_fixtures;
mod road_crosswalks;
mod road_in_place_fixtures;
mod road_in_place;
mod road_junction_spacing_fixtures;
mod road_junction_spacing;
mod road_stroke_crossings_fixtures;
mod road_stroke_crossings;
mod road_reference_probe_fixtures;
mod road_reference_probe;
mod road_plan_scaling;
mod road_plan_scaling_fixtures;
mod road_pockets;
mod road_roundabouts_fixtures;
mod road_roundabouts;
mod road_preview_fixtures;
mod road_preview;
mod road_profiles;
mod road_terrain_plan_fixtures;
mod road_terrain_plan;
mod road_over_tunnels_fixtures;
mod road_over_tunnels;
mod road_over_zoning_fixtures;
mod road_over_zoning;
mod surface_over_tunnels;
mod road_tunnels_fixtures;
mod road_tunnels;
mod chimney_smoke;
mod garbage;
mod service_rounds_fixtures;
mod service_rounds;
mod road_turning_circles;
mod strand_dump_fixtures;
mod strand_dump;
mod stranded_fixture;
mod starting_roads;
mod terrain_edit_bounds;
mod routing_adoption;

use super::{
    RenderSnapshot, RoadPreviewRequest, SimCore, absolute_operational_minute,
    demand_plan_has_non_spawn_actions, demand_plan_without_spawns, pedestrian_lane_surface_height,
    road_tool_snapshot_from_core,
};
use crate::simulation::economy::city_books::{CityTreasury, DailyBudgetLedgerEntry};
use crate::assets::AssetManifest;
use crate::assets::asset::{Anchor, AnchorType, BuildingData, MeshPart, PlacementMode, ZoneClass};
use crate::simulation::agriculture::AgricultureSystem;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::core::scheduler::{SLOTS_PER_HOUR, SLOTS_PER_MINUTE};
use crate::simulation::economy::agents::{
    AgentSystem, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS,
};
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::economy::demand::{
    DemandBuildingActionKey, DemandBuildingActionPlan, DemandSpawnAction, PlanningSlot,
};
use crate::simulation::grid::noise::NoiseSystem;
use crate::simulation::grid::pollution::PollutionSystem;
use crate::simulation::network::lanes::{Lane, LaneType};
use crate::simulation::network::roadbed::{CURB_STEP_HEIGHT_M, Level};
use crate::simulation::network::types::{
    EdgeClass, NodeType, TransitFlags, TransitType, VehicleFrontageAccess,
};
use crate::simulation::network::{TransitNetwork, graph::Edge};
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::water::WaterSystem;
use crate::simulation::zoning::{ZoneType};
use godot::prelude::Vector3;
use std::collections::HashSet;
use crate::simulation::buildings::allocator::LandId;
use crate::simulation::economy::building_lifecycle::BuildingLifecycle as _;

fn temp_save_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "metrum_rise_{name}_{}_{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock before unix epoch")
            .as_nanos()
    ))
}

// Saves `core` and loads the save into a test core whose network equals the running one
// (`SAVE-11`, `ROAD-124`): ids, merged and retired holes, aliases, the node grid and the lanes.
fn saved_and_loaded(core: &mut SimCore, name: &str) -> SimCore {
    let path = temp_save_path(name);
    core.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .expect("save");
    let mut loaded = test_core();
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    crate::nodes::sim::core::scenario::save_fixtures::assert_same_network(core, &loaded, name);
    loaded
}

// Canonical nodes without a road that are not retired holes: a player's road ends, saved and
// snapped to (`SAVE-11`); a tool's own node never stays one (`ROAD-124`).
fn roadless_nodes(core: &SimCore) -> Vec<u32> {
    let graph = &core.region_graph;
    (0..graph.node_count() as u32)
        .filter(|&node| {
            graph.get_valid_node(node) == node
                && !graph.is_retired_node(node)
                && !graph.node_has_live_incident_edge(node)
        })
        .collect()
}

// Every node and edge slot bit for bit, holes included (a hole's whole record, which only an
// undo reads), with the aliases, the adjacency and the node grid: an undo's and a repeated
// edit's comparison (`ROAD-124`).
fn network_record(core: &SimCore) -> String {
    let graph = &core.region_graph;
    let mut out = String::new();
    for (id, node) in graph.nodes().iter().enumerate() {
        let id = id as u32;
        let mut overrides: Vec<_> = node.crosswalk_overrides.iter().collect();
        overrides.sort();
        // The turn rules as sets: a lane rebuild re-derives the pedestrian ones in its own order.
        let mut rules: Vec<_> = node
            .lane_connections
            .iter()
            .map(|(from, to)| {
                let mut to = to.clone();
                to.sort_unstable();
                (from, to)
            })
            .collect();
        rules.sort();
        // Undo restores adjacency ascending, as a load builds it.
        let mut arms = graph.node_adjacency(id).to_vec();
        arms.sort_unstable();
        out += &format!(
            "{id} {} {:?} {:?} {} {overrides:?} {rules:?} {arms:?}\n",
            graph.get_valid_node(id),
            node.pos.to_array().map(f32::to_bits),
            node.node_type,
            node.retired,
        );
    }
    for (id, edge) in graph.edges().iter().enumerate() {
        out += &format!(
            "{id} {} {} {} {:?} {:?}\n",
            edge.deleted,
            edge.start_node,
            edge.end_node,
            edge.geometry,
            edge.physical_geometry
        );
    }
    out + &format!("{:?}", graph.node_grid_cells())
}

// `a == b` for two `network_record`s, naming the first slot that differs.
fn assert_same_record(a: &str, b: &str, what: &str) {
    if let Some((x, y)) = a.lines().zip(b.lines()).find(|(x, y)| x != y) {
        panic!("{what}: {x}\n  against {y}");
    }
    assert_eq!(a.lines().count(), b.lines().count(), "{what}: slot count");
}

// A road end found where a stroke's end snaps (`road_edit::input`), if any.
fn snapped_node(core: &SimCore, at: Vector3) -> Option<u32> {
    core.region_graph
        .find_node_within(at, crate::config::SNAP_TOLERANCE)
}

// `SAVE-11`, `ROAD-124`: a bulldozed road's ends are the player's road ends, kept on purpose:
// saved at their ids and still snapped to, live and after a load, where a new stroke ending
// there takes the same node.
#[test]
fn a_bulldozed_road_end_stays_saved_and_snapped_to() {
    let mut core = test_core();
    core.treasury.balance = 1.0e7;
    let (a, b) = (Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0));
    assert!(core.add_road_internal(vec![a, b], 1, 1).committed);
    let road = (0..core.region_graph.edge_count())
        .find(|&edge| !core.region_graph.edge(edge).deleted)
        .unwrap();
    let ends = {
        let edge = core.region_graph.edge(road);
        [edge.start_node, edge.end_node]
    };
    assert!(core.bulldoze_road_edge_for_test(road));
    assert_eq!(roadless_nodes(&core), ends.to_vec());
    let mut loaded = saved_and_loaded(&mut core, "bulldozed_road_end");
    let stroke = vec![Vector3::new(-60.0, 0.0, 80.0), a];
    for (game, label) in [(&mut core, "running"), (&mut loaded, "loaded")] {
        assert_eq!(roadless_nodes(game), ends.to_vec(), "{label}");
        assert_eq!(snapped_node(game, a), Some(ends[0]), "{label}");
        assert!(game.add_road_internal(stroke.clone(), 1, 1).committed, "{label}");
        let graph = &game.region_graph;
        assert!(graph.node_has_live_incident_edge(ends[0]), "{label}: the stroke took the end");
    }
    crate::nodes::sim::core::scenario::save_fixtures::assert_same_network(&core, &loaded, "after the stroke");
}

// The first slot of the hour after the clock's.
fn next_hour_slot(core: &SimCore) -> u64 {
    (core.time.absolute_slot() / SLOTS_PER_HOUR + 1) * SLOTS_PER_HOUR
}

fn test_core() -> SimCore {
    super::street_scene::scene_core()
}

#[test]
fn agent_commute_estimate_uses_active_world_clock() {
    use crate::simulation::economy::agents::tick::estimate_building_origin_trip_seconds;

    let mut core = test_core();
    add_test_border_road(&mut core);
    for (asset, zone) in [
        ("clock_home", ZoneType::Residential),
        ("clock_work", ZoneType::Commercial),
    ] {
        let id = register_test_asset(&mut core.allocator, asset, zone);
        add_test_complete_building(&mut core, id, zone);
    }
    core.allocator.buildings[0].frontage_t = 0.25;
    core.allocator.buildings[1].frontage_t = 0.75;
    core.allocator
        .recompute_derived_transforms(&core.region_graph, core.config.zone_cell_m)
        .unwrap();
    core.allocator
        .rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
    let physical_seconds = estimate_building_origin_trip_seconds(
        0,
        1,
        false,
        &core.allocator,
        &core.transit_network,
        &core.region_graph,
        &core.agents.pathfind_count,
        None,
    )
    .expect("the clock fixture must have a feasible walking commute");
    assert!(physical_seconds > 1);
    let tuning = core.demand.runtime_tuning().operational_clock.clone();
    // The first clock's minute is a second, so its commute reads the seconds of the resident's own
    // walk (`ROAD-154`), near those of the mean walk priced above.
    let mut own_seconds = 0;
    let real_minutes = f64::from(crate::simulation::core::time::MINUTES_PER_DAY);
    for duration in [real_minutes, tuning.seconds_per_day * 0.5, tuning.seconds_per_day * 2.0] {
        // This is the live clock retained by save/load, independently of current tuning.
        core.time.seconds_per_day = duration;
        core.agents = AgentSystem::new();
        let home = &core.allocator.buildings[0];
        let agent = core
            .agents
            .spawn_housed_agent(0, home.center_x, home.center_y);
        core.agents.has_car[agent] = false;
        core.agents.assign_work_building(agent, 1, 0);
        core.agents.tick(
            &core.allocator,
            &mut core.transit_network,
            &mut core.region_graph,
            0.1,
            &core.time,
        );
        if own_seconds == 0 {
            own_seconds = core.agents.cached_commute_minutes[agent];
            let pace = f64::from(own_seconds) / f64::from(physical_seconds);
            assert!((0.75..1.35).contains(&pace), "{own_seconds} s for {physical_seconds} s");
        }
        let expected_minutes = (f64::from(own_seconds) / core.time.seconds_per_minute())
            .ceil()
            .clamp(1.0, f64::from(u16::MAX)) as u16;
        assert_eq!(core.agents.cached_commute_minutes[agent], expected_minutes);
        assert_eq!(
            core.agents.next_commute_refresh_time[agent],
            core.agents.sim_time
                + (f64::from(tuning.travel_estimate_refresh_minutes)
                    * core.time.seconds_per_minute()) as f32
        );
    }
}

#[test]
fn service_funding_rejects_nonfinite_changes_without_mutating_policy() {
    let mut core = test_core();
    add_test_border_road(&mut core);
    let id = register_test_asset(&mut core.allocator, "funding_test", ZoneType::Industrial);
    let mut manifest = core.allocator.registry.get(&id).unwrap().manifest.clone();
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.zone_type = None;
    building.density = None;
    building.economy_profile = Some("power_plant_basic".into());
    manifest.validate().unwrap();
    core.allocator
        .registry
        .register("test", manifest, String::new());
    add_test_complete_building(&mut core, id, ZoneType::Industrial);
    core.allocator.buildings[0].economy_profile_runtime_id = core
        .demand
        .runtime_catalog()
        .profile_for_id("power_plant_basic")
        .unwrap()
        .runtime_id;
    let building = &core.allocator.buildings[0];
    let (x, z) = (building.center_x, building.center_y);
    let service = super::SERVICE_POLICY_ELECTRICITY;
    assert!(core.set_service_funding(service, 0.4));
    assert!(core.set_building_service_funding_override_at(x, z, service, 0.6));
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!core.set_service_funding(service, invalid));
        assert!(!core.set_building_service_funding_override_at(x, z, service, invalid));
        assert!(!core.set_building_service_funding_override_at(invalid, z, service, 0.0));
        assert!(!core.set_building_service_funding_override_at(x, invalid, service, 0.0));
        assert_eq!(core.service_policy.electricity_funding, 0.4);
        assert_eq!(core.allocator.buildings[0].service_funding_override, 0.6);
    }
    assert!(!core.set_service_funding("unknown", 0.0));
    assert!(core.set_service_funding(service, 2.0));
    assert!(core.set_building_service_funding_override_at(x, z, service, -2.0));
    assert_eq!(core.service_policy.electricity_funding, 1.0);
    assert_eq!(core.allocator.buildings[0].service_funding_override, 0.0);
}

#[test]
fn fiscal_policy_api_clamps_values_and_rejects_unknown_ids() {
    let mut core = test_core();

    assert!(
        core.set_fiscal_policy_value(crate::simulation::economy::fiscal::POLICY_INCOME_TAX, 3.0,)
    );
    assert!((core.fiscal_policy.income_tax_rate - 0.75).abs() < f32::EPSILON);

    assert!(core.set_fiscal_policy_value(
        crate::simulation::economy::fiscal::POLICY_UNEMPLOYMENT_MAX_DAYS,
        -10.0,
    ));
    assert_eq!(core.fiscal_policy.unemployment_max_days, 0);

    assert!(!core.set_fiscal_policy_value("unknown_policy", 1.0));
}

#[test]
fn test_core_uses_terrain_render_span_for_road_surface_chunks() {
    let core = test_core();
    assert_eq!(
        core.transit_network.roadbed.chunk_span_m(),
        core.heightmap.chunk_span_m()
    );
    assert_eq!(
        core.heightmap.chunk_span_m(),
        core.config.terrain_render_chunk_span_m()
    );
    assert_eq!(
        core.heightmap.chunk_span_m(),
        core.config.terrain_cell_m * core.heightmap.render_patch_interval_cells() as f32,
        "advertised render span must equal the physical terrain-patch interval span"
    );
    assert_eq!(
        core.transit_network.roadbed.chunk_origin_m(),
        core.config.terrain_world_origin_m(),
        "road render chunks must start at the terrain world minimum"
    );
}
#[test]
fn stale_terrain_acknowledgement_preserves_newer_patch_dirtiness() {
    let mut core = test_core();
    core.heightmap.mark_render_patch_dirty(0, 0);
    let stale_generation = core.terrain_payload_generation_for_patch(0, 0);
    core.bump_terrain_payload_patch_generations(&[(0, 0)]);

    assert!(!core.acknowledge_terrain_render_patch(0, 0, stale_generation));
    assert!(core.heightmap.dirty_render_patches().contains(&(0, 0)));

    let current_generation = core.terrain_payload_generation_for_patch(0, 0);
    assert!(core.acknowledge_terrain_render_patch(0, 0, current_generation));
    assert!(!core.heightmap.dirty_render_patches().contains(&(0, 0)));
}

#[test]
fn stale_terrain_batch_acknowledgement_reports_remaining_dirtiness() {
    let mut core = test_core();
    core.heightmap.mark_render_patch_dirty(0, 0);
    let stale_generation = core.terrain_payload_generation_for_patch(0, 0);
    core.bump_terrain_payload_patch_generations(&[(0, 0)]);

    assert!(!core.acknowledge_terrain_render_patches(&[(0, 0, stale_generation)]));
    assert!(core.terrain_dirty);
    assert!(core.heightmap.dirty_render_patches().contains(&(0, 0)));

    let current_generation = core.terrain_payload_generation_for_patch(0, 0);
    assert!(core.acknowledge_terrain_render_patches(&[(0, 0, current_generation)]));
    assert!(!core.terrain_dirty);
    assert!(!core.heightmap.dirty_render_patches().contains(&(0, 0)));
}

#[test]
fn terrain_stroke_steps_advance_touched_patch_revisions() {
    let mut core = test_core();
    for (patch_x, patch_z, generation) in core.terrain_dirty_patch_states() {
        core.acknowledge_terrain_render_patch(patch_x, patch_z, generation);
    }

    core.start_terrain_stroke_internal();
    core.sculpt_terrain_stroke_step_internal(godot::prelude::Vector2::ZERO, 12.0, 2.0);
    let first_states = core.terrain_dirty_patch_states();
    let &(patch_x, patch_z, stale_generation) = first_states
        .first()
        .expect("terrain stroke should dirty at least one render patch");

    core.sculpt_terrain_stroke_step_internal(godot::prelude::Vector2::ZERO, 12.0, 2.0);
    let current_generation = core.terrain_payload_generation_for_patch(patch_x, patch_z);

    assert!(current_generation > stale_generation);
    assert!(!core.acknowledge_terrain_render_patch(patch_x, patch_z, stale_generation));
    assert!(
        core.heightmap
            .dirty_render_patches()
            .contains(&(patch_x, patch_z))
    );
}

#[test]
fn stale_network_acknowledgement_preserves_newer_render_revision() {
    let mut core = test_core();
    core.mark_network_render_dirty();
    let stale_generation = core.road_tool_surface_generation;
    core.mark_network_render_dirty();
    core.pending_road_mesh_chunks =
        std::sync::Arc::new(std::collections::BTreeSet::from([(1, 2), (3, 4)]));
    core.published_road_mesh_chunks = std::sync::Arc::new(std::collections::BTreeMap::from([(
        (1, 2),
        std::sync::Arc::new(crate::simulation::network::NetworkMeshData::new()),
    )]));

    assert!(!core.acknowledge_network_render_generation(stale_generation));
    assert!(core.network_dirty);
    assert_eq!(core.pending_road_mesh_chunks.len(), 2);
    assert_eq!(core.published_road_mesh_chunks.len(), 1);
    assert!(core.road_mesh_full_replace);

    let current_generation = core.road_tool_surface_generation;
    assert!(core.acknowledge_network_render_generation(current_generation));
    assert!(!core.network_dirty);
    assert!(core.pending_road_mesh_chunks.is_empty());
    assert!(core.published_road_mesh_chunks.is_empty());
    assert!(!core.road_mesh_full_replace);
}

#[test]
fn removed_road_publishes_chunk_tombstones_without_rebuilding_the_world() {
    let mut core = test_core();
    add_test_border_road(&mut core);
    core.mark_network_render_dirty();
    core.precompute_road_mesh_data();
    let old_chunks = core
        .cached_road_mesh_chunks
        .keys()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    assert!(!old_chunks.is_empty());
    assert!(core.acknowledge_network_render_generation(core.road_tool_surface_generation));

    let edge = core.region_graph.edge(0);
    let endpoints = [edge.start_node, edge.end_node];
    core.region_graph.edge_mut(0).deleted = true;
    core.region_graph.rebuild_adjacency_list();
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    core.transit_network.roadbed.mark_edge_dirty(0);
    for node_id in endpoints {
        core.transit_network.roadbed.mark_node_dirty(node_id);
    }
    core.mark_local_network_render_dirty();
    core.precompute_road_mesh_data();

    assert!(core.cached_road_mesh_chunks.is_empty());
    assert!(
        old_chunks
            .iter()
            .all(|chunk| core.pending_road_mesh_chunks.contains(chunk)),
        "every removed cache entry must stay in the pending ledger as a Godot tombstone"
    );
    assert!(!core.road_mesh_full_replace);
}

#[test]
fn local_road_precompute_reuses_distant_chunk_mesh_allocation() {
    let mut core = test_core();
    for (start, end) in [
        (
            Vector3::new(-1_000.0, 0.0, 64.0),
            Vector3::new(-900.0, 0.0, 64.0),
        ),
        (
            Vector3::new(900.0, 0.0, 64.0),
            Vector3::new(1_000.0, 0.0, 64.0),
        ),
    ] {
        let start_node = core.region_graph.add_node(start, NodeType::Junction);
        let end_node = core.region_graph.add_node(end, NodeType::Junction);
        core.region_graph
            .add_edge(test_road_edge(start_node, end_node, vec![start, end]));
    }
    core.region_graph.rebuild_adjacency_list();
    core.region_graph.rebuild_intersection_clips();
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    core.mark_network_render_dirty();
    core.precompute_road_mesh_data();
    assert!(core.acknowledge_network_render_generation(core.road_tool_surface_generation));

    let distant_chunk = core.transit_network.roadbed.chunk_key_at(950.0, 64.0);
    let distant_mesh = std::sync::Arc::clone(
        core.cached_road_mesh_chunks
            .get(&distant_chunk)
            .expect("distant road mesh chunk"),
    );

    core.transit_network.roadbed.mark_edge_dirty(0);
    core.mark_local_network_render_dirty();
    core.precompute_road_mesh_data();

    assert!(std::sync::Arc::ptr_eq(
        core.cached_road_mesh_chunks
            .get(&distant_chunk)
            .expect("unaffected distant chunk must remain cached"),
        &distant_mesh
    ));
    assert!(!core.pending_road_mesh_chunks.contains(&distant_chunk));
}

#[test]
fn unacknowledged_local_road_generations_accumulate_chunk_payloads() {
    let mut core = test_core();
    for (start, end) in [
        (
            Vector3::new(-1_000.0, 0.0, 64.0),
            Vector3::new(-900.0, 0.0, 64.0),
        ),
        (
            Vector3::new(900.0, 0.0, 64.0),
            Vector3::new(1_000.0, 0.0, 64.0),
        ),
    ] {
        let start_node = core.region_graph.add_node(start, NodeType::Junction);
        let end_node = core.region_graph.add_node(end, NodeType::Junction);
        core.region_graph
            .add_edge(test_road_edge(start_node, end_node, vec![start, end]));
    }
    core.region_graph.rebuild_adjacency_list();
    core.region_graph.rebuild_intersection_clips();
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    core.mark_network_render_dirty();
    core.precompute_road_mesh_data();
    assert!(core.acknowledge_network_render_generation(core.road_tool_surface_generation));

    core.transit_network.roadbed.mark_edge_dirty(0);
    core.mark_local_network_render_dirty();
    core.precompute_road_mesh_data();
    let first_generation = core.cached_road_mesh_generation;
    let first_pending = core.pending_road_mesh_chunks.as_ref().clone();
    let first_payloads = core.published_road_mesh_chunks.as_ref().clone();
    assert!(!first_pending.is_empty());
    assert!(!first_payloads.is_empty());

    core.transit_network.roadbed.mark_edge_dirty(1);
    core.mark_local_network_render_dirty();
    core.precompute_road_mesh_data();

    assert!(core.cached_road_mesh_generation > first_generation);
    assert!(first_pending.is_subset(&core.pending_road_mesh_chunks));
    assert!(first_payloads.iter().all(|(chunk, mesh)| {
        std::sync::Arc::ptr_eq(
            core.published_road_mesh_chunks
                .get(chunk)
                .expect("a skipped generation must retain its pending upsert"),
            mesh,
        )
    }));
    assert!(core.pending_road_mesh_chunks.len() > first_pending.len());

    assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
    assert!(core.pending_road_mesh_chunks.is_empty());
    assert!(core.published_road_mesh_chunks.is_empty());
    // Uploaded streets stay readable: the wheels ask them about the gutters.
    let snapshot = core.build_snapshot();
    assert!(snapshot.road_mesh_chunks.is_empty());
    assert!(first_payloads.keys().all(|chunk| snapshot.road_surface_chunks.contains_key(chunk)));
}

#[test]
fn local_network_render_invalidation_preserves_unrelated_terrain_generation() {
    let mut core = test_core();
    core.cached_road_mesh_chunks = [(
        (0, 0),
        std::sync::Arc::new(crate::simulation::network::NetworkMeshData::new()),
    )]
    .into_iter()
    .collect();
    core.cached_road_mesh_generation = core.road_tool_surface_generation;
    let previous_mesh = std::sync::Arc::clone(
        core.cached_road_mesh_chunks
            .get(&(0, 0))
            .expect("seeded road mesh chunk"),
    );
    let unchanged_generation = core.terrain_payload_generation_for_patch(9, 9);
    let road_query_generation = core.road_tool_surface_generation;

    core.bump_terrain_payload_patch_generations(&[(1, 2)]);
    core.mark_local_network_render_dirty();

    assert!(
        core.terrain_payload_generation_for_patch(1, 2) > unchanged_generation,
        "the road-touched patch must advance"
    );
    assert_eq!(
        core.terrain_payload_generation_for_patch(9, 9),
        unchanged_generation,
        "a local road edit must not cancel unrelated terrain payload work"
    );
    assert!(core.road_tool_surface_generation > road_query_generation);
    assert!(core.network_dirty);
    assert!(std::sync::Arc::ptr_eq(
        core.cached_road_mesh_chunks
            .get(&(0, 0))
            .expect("local invalidation must retain the cached chunk"),
        &previous_mesh
    ));
    let snapshot = core.build_snapshot();
    assert_eq!(
        snapshot.network_generation, road_query_generation,
        "a retained mesh must keep its last-successful generation token"
    );

    core.mark_network_render_dirty();
    assert!(
        core.cached_road_mesh_chunks.is_empty() && core.road_mesh_full_replace,
        "world-wide invalidation must discard a mesh from the previous world generation"
    );
}

#[test]
fn build_snapshot_publishes_terrain_layout_before_first_tick() {
    let mut core = test_core();
    let expected_width = core.heightmap.width;
    let expected_height = core.heightmap.height;
    let expected_world_size = core.heightmap.world_size();

    let snapshot = core.build_snapshot();

    assert_eq!(snapshot.heightmap_width, expected_width);
    assert_eq!(snapshot.heightmap_height, expected_height);
    assert_eq!(
        snapshot.terrain_world_size,
        godot::prelude::Vector2::new(expected_world_size.0, expected_world_size.1)
    );
    assert!(snapshot.terrain_patch_cols > 0);
    assert!(snapshot.terrain_patch_rows > 0);
}

#[test]
fn recycled_snapshot_keeps_capacity_without_stale_instances() {
    let mut core = test_core();
    let mut recycled = RenderSnapshot::default();
    let mut transforms = Vec::with_capacity(64);
    transforms.extend_from_slice(&[1.0; 16]);
    recycled.pedestrian_transforms.insert(7, transforms);
    let original_capacity = recycled.pedestrian_transforms[&7].capacity();

    let snapshot = core.build_snapshot_reusing(recycled);

    assert!(snapshot.pedestrian_transforms[&7].is_empty());
    assert_eq!(
        snapshot.pedestrian_transforms[&7].capacity(),
        original_capacity
    );
}

#[test]
fn road_preview_rejects_a_mismatched_surface_generation() {
    let mut core = test_core();
    core.precompute_road_mesh_data();
    let snapshot =
        road_tool_snapshot_from_core(&core).expect("the initial surface must be publishable");
    let (_, validation) = snapshot.validate(&RoadPreviewRequest {
        surface_generation: snapshot.surface_generation.wrapping_add(1),
        points: vec![Vector3::new(-5.0, 0.0, 0.0), Vector3::new(5.0, 0.0, 0.0)],
        fwd_lanes: 1,
        bkw_lanes: 1,
        snap_to_existing_roads: true,
        profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
        median: None,
        parking: crate::simulation::network::graph::RoadParking::NONE,
        attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
    });

    assert!(!validation.is_valid);
    assert_eq!(validation.invalid_reason, "stale_surface_generation");
}

#[test]
fn failed_junction_publishes_a_gap_not_its_previous_mesh() {
    let mut core = test_core();
    let center_pos = Vector3::ZERO;
    let center = core.region_graph.add_node(center_pos, NodeType::Junction);
    let mut endpoints = Vec::new();
    let mut edge_ids = Vec::new();
    for (endpoint_pos, starts_at_center) in [
        (Vector3::new(-80.0, 0.0, 0.0), false),
        (Vector3::new(80.0, 0.0, 0.0), true),
        (Vector3::new(0.0, 0.0, -80.0), false),
        (Vector3::new(0.0, 0.0, 80.0), true),
    ] {
        let endpoint = core.region_graph.add_node(endpoint_pos, NodeType::Junction);
        let (start, end, points) = if starts_at_center {
            (center, endpoint, vec![center_pos, endpoint_pos])
        } else {
            (endpoint, center, vec![endpoint_pos, center_pos])
        };
        endpoints.push(endpoint);
        edge_ids.push(
            core.region_graph
                .add_edge(test_road_edge(start, end, points)),
        );
    }
    core.region_graph.rebuild_adjacency_list();
    core.region_graph.rebuild_intersection_clips();
    core.precompute_road_mesh_data();

    let published_mesh = std::sync::Arc::clone(&core.published_road_mesh_chunks);
    assert!(
        !published_mesh.is_empty(),
        "the flat four-way junction must publish a baseline mesh"
    );
    let published_generation = core.cached_road_mesh_generation;
    assert!(
        road_tool_snapshot_from_core(&core).is_some(),
        "the baseline road-tool source must be publishable"
    );

    for (&endpoint, height_m) in endpoints.iter().zip([80.0, -80.0, 64.0, -64.0]) {
        let mut pos = core.region_graph.node(endpoint).pos;
        pos.y = height_m;
        core.region_graph.set_node_pos(endpoint, pos);
    }
    for &edge_idx in &edge_ids {
        let edge = core.region_graph.edge(edge_idx);
        let points = vec![
            core.region_graph.node(edge.start_node).pos,
            core.region_graph.node(edge.end_node).pos,
        ];
        let edge = core.region_graph.edge_mut(edge_idx);
        edge.geometry = points.clone();
        edge.physical_geometry = points;
    }
    core.region_graph
        .finalize_junction_endpoint_profiles(
            &HashSet::from([center]),
            Some(&core.heightmap),
            &mut HashSet::new(),
        );
    // Steep planar roads alone are not a contradiction. Break the actual shared seam.
    core.region_graph
        .edge_mut(edge_ids[0])
        .physical_geometry
        .last_mut()
        .unwrap()
        .y += 1.0;
    core.region_graph.rebuild_intersection_clips();
    for &edge_idx in &edge_ids {
        core.transit_network.roadbed.mark_edge_dirty(edge_idx);
    }
    core.transit_network.roadbed.mark_node_dirty(center);
    core.mark_local_network_render_dirty();
    core.precompute_road_mesh_data();

    assert!(
        !core.transit_network.roadbed.failed_nodes().is_empty(),
        "the contradictory JunctionN must exercise the failed-production path"
    );
    // The failed junction publishes as a gap: its previous mesh must not stay on screen.
    assert!(
        core.transit_network.roadbed.height_at(0.0, 0.0).is_none(),
        "the failed junction must have no surface"
    );
    assert_ne!(
        core.cached_road_mesh_generation, published_generation,
        "a failed node must not hold the previous mesh generation"
    );
    assert!(
        published_mesh.iter().any(|(chunk, mesh)| !core
            .cached_road_mesh_chunks
            .get(chunk)
            .is_some_and(|current| std::sync::Arc::ptr_eq(current, mesh))),
        "the chunks under the failed junction must be republished"
    );
    assert!(
        road_tool_snapshot_from_core(&core).is_some(),
        "the road tool must see the current roadbed, gap included"
    );
    let failed_snapshot = core.build_snapshot();
    assert_eq!(
        failed_snapshot.network_generation,
        core.cached_road_mesh_generation
    );
    assert!(std::sync::Arc::ptr_eq(
        &failed_snapshot.road_mesh_chunks,
        &core.published_road_mesh_chunks
    ));
}

#[test]
fn bulk_road_finalizer_solves_profiles_before_surface_compile() {
    let mut core = test_core();
    let center_pos = Vector3::new(0.0, 10.0, 0.0);
    let west_pos = Vector3::new(-48.0, 10.0, 0.0);
    let north_pos = Vector3::new(0.0, 22.0, 48.0);
    let center = core.region_graph.add_node(center_pos, NodeType::Junction);
    let west = core.region_graph.add_node(west_pos, NodeType::Junction);
    let north = core.region_graph.add_node(north_pos, NodeType::Junction);

    let stable_edge =
        core.region_graph
            .add_edge(test_road_edge(west, center, vec![west_pos, center_pos]));
    let new_edge =
        core.region_graph
            .add_edge(test_road_edge(center, north, vec![center_pos, north_pos]));

    core.transit_network.bulk_dirty_edges.insert(new_edge);
    core.transit_network.roadbed.mark_edge_dirty(new_edge);
    core.transit_network.roadbed.mark_node_dirty(center);
    core.transit_network.roadbed.mark_node_dirty(north);

    let stable_before = core.region_graph.edge(stable_edge).geometry.clone();
    let finalized = core.finalize_bulk_road_geometry_for_dirty_edges();

    assert!(finalized.affected_nodes.contains(&center));
    assert!(finalized.dirty_edges.contains(&new_edge));
    assert!(core.transit_network.bulk_dirty_edges.is_empty());
    assert_eq!(
        core.region_graph.edge(stable_edge).geometry,
        stable_before,
        "stable bend authority edge must not be rewritten by bulk finalization"
    );
    assert!(
        core.region_graph
            .edge(new_edge)
            .physical_geometry
            .iter()
            .all(|point| { (point.y - (10.0 + point.z * 0.25)).abs() < 1.0e-4 }),
        "the supported bend must retain its hillside grade instead of adding a flat platform"
    );
    assert!(
        core.transit_network
            .roadbed
            .dirty_edges()
            .contains(&new_edge),
        "changed profile edge must stay marked for the following road-surface compile"
    );
}

// A commit refused after its planned topology mutation restores the split's dependents. Since
// `TERRAIN-07-E` no terrain failure refuses a road, so a field reserved under the new road after
// the plan is the refusal.
#[test]
fn planned_topology_rejection_restores_split_dependents() {
    use crate::simulation::buildings::allocator::EdgeOccupancy;
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 10_000.0;
    assert!(
        core.add_road_internal(
            vec![
                Vector3::new(-100.0, 0.0, 0.0),
                Vector3::new(100.0, 0.0, 0.0)
            ],
            1,
            1,
        )
        .committed
    );
    core.precompute_road_mesh_data();
    let asset = register_test_asset(&mut core.allocator, "plan-rollback", ZoneType::Residential);
    add_test_complete_building(&mut core, asset, ZoneType::Residential);
    let building = &mut core.allocator.buildings[0];
    building.cell_x = 20;
    building.frontage_t = 0.85;
    core.allocator
        .recompute_derived_transforms(&core.region_graph, core.config.zone_cell_m)
        .unwrap();
    core.allocator
        .rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
    let original = core.allocator.buildings[0].clone();
    core.allocator.edge_occupancy.insert(
        0,
        EdgeOccupancy {
            cells_long: 32,
            left: vec![false; 32],
            right: vec![true; 32],
        },
    );
    let profile = core.region_graph.edge(0).physical_geometry.clone();
    let terrain_before = core
        .heightmap
        .render_patch_keys_for_world_bounds(-120.0, -100.0, 120.0, 120.0)
        .into_iter()
        .map(|(x, z)| ((x, z), core.heightmap.source_patch_snapshot(x, z)))
        .collect::<Vec<_>>();
    let undo_count = core.undo_stack.len();
    let lane_count = core.transit_network.lane_system.lanes.len();
    let points = vec![Vector3::new(0.0, 0.0, -80.0), Vector3::ZERO];
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let plan = super::RoadEditPlan::compile(
        &core,
        RoadPreviewRequest {
            surface_generation: core.road_tool_surface_generation,
            points: points.clone(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        },
    );
    assert!(plan.topology_for(&core.region_graph).is_some());
    assert_eq!(plan.status(&core), "ready", "{:?}", plan.validation());
    core.transit_network.begin_road_edit();
    core.transit_network.bulk_load = true;
    let result = core.add_road_internal_with_snap_and_validation(points, 1, 1, true, Some(&plan));
    assert!(result.committed && result.finalized_geometry.is_some());
    assert_ne!(core.allocator.buildings[0].edge_idx, original.edge_idx);
    core.transit_network.bulk_load = false;
    core.allocator.field_clearance_mut().set(
        0,
        &[
            godot::prelude::Vector2::new(-0.5, -40.5),
            godot::prelude::Vector2::new(0.5, -40.5),
            godot::prelude::Vector2::new(0.5, -39.5),
            godot::prelude::Vector2::new(-0.5, -39.5),
        ],
    );
    assert!(!core.validate_staged_road_render());
    assert!(core.last_road_timing.contains("field_overlap"));
    assert_eq!(core.region_graph.edge_count(), 1);
    assert_eq!(core.region_graph.edge(0).physical_geometry, profile);
    let restored = &core.allocator.buildings[0];
    assert_eq!(
        (restored.edge_idx, restored.cell_x, restored.frontage_t),
        (original.edge_idx, original.cell_x, original.frontage_t)
    );
    assert_eq!(core.allocator.edge_occupancy[&0].cells_long, 32);
    assert_eq!(core.allocator.edge_occupancy[&0].right, vec![true; 32]);
    assert_eq!(core.allocator.edge_occupancy.len(), 1);
    assert_eq!(core.undo_stack.len(), undo_count);
    assert_eq!(core.transit_network.lane_system.lanes.len(), lane_count);
    assert_eq!(core.treasury.balance, 10_000.0);
    assert!(!core.transit_network.road_edit_is_staged());
    for ((x, z), before) in terrain_before {
        assert_eq!(core.heightmap.source_patch_snapshot(x, z), before);
    }
}

#[test]
fn stale_topology_plan_is_rejected_before_authoritative_mutation() {
    let mut core = test_core();
    core.precompute_road_mesh_data();
    let points = vec![Vector3::new(-24.0, 0.0, 0.0), Vector3::new(24.0, 0.0, 0.0)];
    let plan = super::RoadEditPlan::compile(
        &core,
        RoadPreviewRequest {
            surface_generation: core.road_tool_surface_generation,
            points: points.clone(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        },
    );
    assert!(plan.topology_for(&core.region_graph).is_some());
    core.road_tool_surface_generation += 1;
    core.transit_network.bulk_load = true;
    let result = core.add_road_internal_with_snap_and_validation(points, 1, 1, true, Some(&plan));
    assert!(!result.committed);
    assert!(result.finalized_geometry.is_none());
    assert!(core.transit_network.bulk_dirty_edges.is_empty());
    assert_eq!(core.region_graph.edge_count(), 0);
}

fn add_test_border_road(core: &mut SimCore) {
    let border = core
        .region_graph
        .add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Border);
    let junction = core
        .region_graph
        .add_node(Vector3::new(180.0, 0.0, 0.0), NodeType::Junction);
    core.region_graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        start_node: border,
        end_node: junction,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 13.89,
        base_cost: 180.0,
        physical_length: 180.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(180.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(180.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access: VehicleFrontageAccess::BothSides,
        median: None,
        parking: crate::simulation::network::graph::RoadParking::NONE,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
}

fn add_test_complete_building(core: &mut SimCore, asset_id: String, zone_type: ZoneType) {
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let zone_profile_runtime_id = core.zone_profiles
        .default_runtime_id_for_zone_type(zone_type)
        .expect("test zone profile");
    core.allocator.buildings.push(Building {
        build_generation: 0,
        center_x: 0.0,
        center_y: 0.0,
        support_height_m: 0.0,
        width_cells: 2,
        depth_cells: 2,
        zone_profile_runtime_id,
        parcel_id: LandId::NONE,
        applicant_seed: 0,
        zone_type,
        facing_dir: godot::prelude::Vector2::ZERO,
        frontage_t: 0.5,
        side_offset: 0.0,
        front_gap_m: [0.0; 3],
        budget_distress: false,
        plot_choice: None,
        is_deserted: false,
        edge_idx: 0,
        side: 1,
        cell_x: 3,
        cell_y: 0,
        occupancy: 0,
        worker_count: 0,
        schooled_workers: [0; 2],
        ill_workers: 0,
        enrolled: 0,
        patients: 0,
        service_funding_override: -1.0,
        asset_id,
        level: 1,
        construction_total_hours: 0,
        construction_complete_slot: 0,
        broken: false,
        economy_profile_runtime_id: 0,
        economy_broken: false,
        resource_inventory: vec![0.0; catalog.resource_count()],
        revenue: 0.0,
        operating_budget: 0.0,
        profit_tax_budget_baseline: 0.0,
        last_day_profit: 0.0,
        shipment_cooldown_until_slot: 0,
        daily_owa_input_value: 0.0,
        daily_local_input_value: 0.0,
        daily_city_funded_input_cost: 0.0,
        daily_household_sales_value: 0.0,
        daily_power_service_units: 0.0,
        daily_electricity: Default::default(),
        recent_electricity: Default::default(),
        hourly_economy_activity: 0.0,
        daily_activity_hours: 0.0,
        recent_activity: 0.0,
        daily_power_served_units: 0.0,
        recent_power_service_units: 0.0,
        recent_power_served_units: 0.0,
        paid_workers_in_window: 0,
        funded_job_capacity: 0,
        unpaid_cash_wages_in_window: 0,
        recent_household_sales_value: 0.0,
        commercial_activity_floor_scale: 0.0,
        service_sales_capacity: 0.0,
        service_sales_profile_runtime_id: 0,
        funded_activity: 0.0,
        work_area_scale: 1.0,
        pending_redevelopment: false,
        rezone_grace_days_remaining: 0,
    });
    core.allocator
        .recompute_derived_transforms(&core.region_graph, core.config.zone_cell_m)
        .expect("test building transforms");
    core.allocator
        .rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
}

#[test]
fn load_game_rebuilds_entrances_after_registry_restore() {
    let mut source = test_core();
    add_test_border_road(&mut source);
    let asset_id = register_test_asset(
        &mut source.allocator,
        "load_registry_residential",
        ZoneType::Residential,
    );
    add_test_complete_building(&mut source, asset_id, ZoneType::Residential);
    source.budget_history.push_back(DailyBudgetLedgerEntry {
        day_index: 7,
        income: 300.0,
        expenses: 125.0,
        net: 175.0,
        treasury: 1_175.0,
        power_coverage: 0.8,
        ..DailyBudgetLedgerEntry::default()
    });

    let save_path = temp_save_path("load_registry_entrances");
    source
        .save_game_internal(save_path.to_str().expect("utf-8 temp path"), None)
        .expect("save test world");

    let mut loaded = test_core();
    register_test_asset(
        &mut loaded.allocator,
        "load_registry_residential",
        ZoneType::Residential,
    );
    loaded.sculpt_terrain_stroke_step_internal(godot::prelude::Vector2::ZERO, 16.0, 10.0);
    assert!(loaded.terrain_stroke_active && loaded.terrain_stroke_has_changes);
    loaded.last_tick_duration = 123.0;
    loaded.last_agent_tick_us = 456;
    loaded.last_road_timing = "previous world".to_owned();
    loaded.last_surface_debug_edges.push(0);
    loaded.camera_aabb = (-100.0, -100.0, 100.0, 100.0);
    loaded
        .load_game_internal(save_path.to_str().expect("utf-8 temp path"))
        .expect("load test world");
    let _ = std::fs::remove_file(save_path);

    assert_eq!(loaded.allocator.entrances.len(), 1);
    assert!(loaded.allocator.household_capacity(0) > 0);
    assert_eq!(
        loaded.allocator.first_rehousing_vacancy(|_| true),
        Some(0),
        "loaded vacancies must use the restored registry before the first tick"
    );
    let entrance = &loaded.allocator.entrances[0];
    assert_ne!(entrance.foot_lane_fwd, usize::MAX);
    assert_ne!(entrance.foot_lane_bkw, usize::MAX);
    assert_ne!(entrance.car_lane_fwd, usize::MAX);
    assert_ne!(entrance.car_lane_bkw, usize::MAX);
    assert_eq!(loaded.allocator.building_sites.len(), 1);
    assert_eq!(loaded.budget_history.len(), 1);
    assert_eq!(loaded.budget_history[0].day_index, 7);
    assert_eq!(loaded.budget_history[0].net, 175.0);
    assert!(
        !loaded.end_terrain_stroke_internal(),
        "old brush cancellation must not rebuild the loaded world"
    );
    assert_eq!(loaded.last_tick_duration, 0.0);
    assert_eq!(loaded.last_agent_tick_us, 0);
    assert!(loaded.last_road_timing.is_empty());
    assert!(loaded.last_surface_debug_edges.is_empty());
    assert_eq!(loaded.camera_aabb, (0.0, 0.0, 0.0, 0.0));
}

// The loader's retry timer: a resident at home whose departure fails (its workplace stands on a
// road with no connection to its home's) waits out `BUILDING_REPLAN_DELAY_S` (30 s) before it
// tries again. Saved mid-backoff and loaded, it retries at the same tick as in the unsaved city.
#[test]
fn a_failed_departure_retries_on_its_saved_backoff_after_a_load() {
    use crate::simulation::economy::agents::ACTIVITY_WORK;
    let mut core = test_core();
    add_test_border_road(&mut core);
    // A second road, 300 m north of the first and joined to nothing.
    let (a, b) = (
        Vector3::new(0.0, 0.0, 300.0),
        Vector3::new(180.0, 0.0, 300.0),
    );
    let start = core.region_graph.add_node(a, NodeType::Junction);
    let end = core.region_graph.add_node(b, NodeType::Junction);
    let mut edge = core.region_graph.edge(0).clone();
    edge.start_node = start;
    edge.end_node = end;
    edge.geometry = vec![a, b];
    edge.physical_geometry = vec![a, b];
    core.region_graph.add_edge(edge);
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    let assets = [
        ("retry_home", ZoneType::Residential),
        ("retry_work", ZoneType::Commercial),
    ];
    for (asset, zone) in assets {
        let id = register_test_asset(&mut core.allocator, asset, zone);
        add_test_complete_building(&mut core, id, zone);
    }
    core.allocator.buildings[1].edge_idx = 1;
    core.allocator
        .recompute_derived_transforms(&core.region_graph, core.config.zone_cell_m)
        .unwrap();
    core.allocator
        .rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
    let home = &core.allocator.buildings[0];
    let agent = core
        .agents
        .spawn_housed_agent(0, home.center_x, home.center_y);
    core.agents.has_car[agent] = false;
    core.agents.assign_work_building(agent, 1, 0);
    core.agents.planned_target_building[agent] = 1;
    core.agents.planned_activity[agent] = ACTIVITY_WORK;
    let tick = |core: &mut SimCore| {
        core.agents.tick(
            &core.allocator,
            &mut core.transit_network,
            &mut core.region_graph,
            0.1,
            &core.time,
        )
    };
    tick(&mut core);
    let retry_at = core.agents.next_replan_time[agent];
    assert!(
        retry_at > core.agents.sim_time,
        "the departure fails and waits: {retry_at}"
    );
    // Mid-backoff, 10 s in.
    for _ in 0..100 {
        tick(&mut core);
    }
    let path = temp_save_path("departure_backoff");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .unwrap();
    let mut loaded = test_core();
    for (asset, zone) in assets {
        register_test_asset(&mut loaded.allocator, asset, zone);
    }
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let state = |core: &SimCore| {
        let agents = &core.agents;
        (
            agents.sim_time.to_bits(),
            agents.next_replan_time[agent].to_bits(),
            agents.transit[agent],
            agents.planned_target_building[agent],
        )
    };
    assert_eq!(
        state(&loaded),
        state(&core),
        "the backoff survives the load"
    );
    // Past the retry at 30 s, which fails again and waits another 30 s.
    while core.agents.next_replan_time[agent] == retry_at {
        tick(&mut core);
        tick(&mut loaded);
        assert_eq!(state(&loaded), state(&core));
    }
    assert!(core.agents.next_replan_time[agent] > retry_at);
}

#[test]
#[ignore = "isolated release measurement of blank-world replacement with retained assets"]
fn benchmark_blank_world_reset_with_assets() {
    use std::time::Instant;

    for asset_count in [128, 4096] {
        let mut core = test_core();
        for index in 0..asset_count {
            register_test_asset(
                &mut core.allocator,
                &format!("reset_asset_{index}"),
                ZoneType::Residential,
            );
        }
        let first = core
            .allocator
            .registry
            .get("test:reset_asset_0")
            .unwrap()
            .manifest
            .clone();
        let revision = core.allocator.registry.revision();
        let mut samples = Vec::with_capacity(11);
        // The benchmark measures replacement itself. Asset registration and the initial
        // test world are outside timing; all measured worlds have the same empty layout.
        for sample in 0..14 {
            let start = Instant::now();
            for _ in 0..5 {
                core.create_blank_world_internal(256.0, 256.0, 8.0, 1000.0)
                    .unwrap();
            }
            let milliseconds = start.elapsed().as_secs_f64() * 1000.0 / 5.0;
            if sample >= 3 {
                samples.push(milliseconds);
            }
        }
        assert_eq!(core.allocator.registry.len(), asset_count);
        assert_eq!(core.allocator.registry.revision(), revision);
        assert_eq!(
            core.allocator
                .registry
                .get("test:reset_asset_0")
                .unwrap()
                .manifest
                .asset_id,
            first.asset_id
        );
        assert_eq!(
            core.allocator
                .registry
                .household_capacity("test:reset_asset_0"),
            6
        );
        assert_eq!(core.heightmap.sample_height_world(0.0, 0.0), 1000.0);
        assert!(core.allocator.buildings.is_empty() && core.region_graph.edges().is_empty());
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "blank_world_reset assets={asset_count} median_ms={:.6}",
            samples[samples.len() / 2]
        );
    }
}

fn test_road_edge(start_node: u32, end_node: u32, geometry: Vec<Vector3>) -> Edge {
    let physical_length = geometry
        .windows(2)
        .map(|points| points[0].distance_to(points[1]))
        .sum();
    Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        start_node,
        end_node,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 13.89,
        base_cost: physical_length,
        physical_length,
        start_clip: 0.0,
        end_clip: 0.0,
        physical_geometry: geometry.clone(),
        geometry,
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access: VehicleFrontageAccess::BothSides,
        median: None,
        parking: crate::simulation::network::graph::RoadParking::NONE,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    }
}

fn register_test_asset(
    allocator: &mut BuildingAllocator,
    asset_id: &str,
    zone_type: ZoneType,
) -> String {
    register_test_asset_with(allocator, asset_id, zone_type, None)
}

// `register_test_asset` with a 6 m x 8 m structure box behind the door, so the land use's
// recipe makes the asset's plots and it can stand on a parcel as on a lot (`PARCEL-12` rounds
// p12-P1-2 and p12-P1-3: an asset with no box gets no plot, so no parcel offers it).
fn register_parcel_test_asset(
    allocator: &mut BuildingAllocator,
    asset_id: &str,
    zone_type: ZoneType,
) -> String {
    register_test_asset_with(
        allocator,
        asset_id,
        zone_type,
        Some([[-3.0, 0.0, -7.5], [3.0, 6.0, 0.5]]),
    )
}

fn register_test_asset_with(
    allocator: &mut BuildingAllocator,
    asset_id: &str,
    zone_type: ZoneType,
    structure_box: Option<[[f32; 3]; 2]>,
) -> String {
    let (zone_class, household_capacity, worker_capacity, economy_profile) = match zone_type {
        ZoneType::Residential => (ZoneClass::Residential, Some(6), None, None),
        ZoneType::Commercial => (
            ZoneClass::Commercial,
            None,
            Some(4),
            Some("grocery_basic".to_owned()),
        ),
        ZoneType::Industrial => (
            ZoneClass::Industrial,
            None,
            Some(4),
            Some("food_processor_basic".to_owned()),
        ),
        _ => panic!("test asset requires a baseline private-use zone"),
    };
    let manifest = AssetManifest {
        asset_id: asset_id.to_owned(),
        display_name: "Test".to_owned(),
        asset_set: None,
        tags: vec![],
        thumbnail: None,
        icon: None,
        lods: vec![],
        mesh_parts: vec![MeshPart {
            imported_bounds: structure_box,
            ..MeshPart::single_lod0("main", "lod0.glb")
        }],
        anchors: vec![Anchor {
            anchor_type: AnchorType::Entrance,
            name: "main".to_owned(),
            position: [0.0, 0.0, 0.5],
            forward: [0.0, 0.0, 1.0],
            width_m: None,
            length_m: None,
            vehicle_class: None,
            exit: None,
            route_in: Vec::new(),
            route_out: Vec::new(),
            stand: None,
            street: None,
            steps: Vec::new(),
        }],
        site_surfaces: vec![],
        building: Some(BuildingData {
            window_brightness: 3.0,
            appearance: None,
            flat_size_m2: household_capacity.map(|_| 80.0),
            placement_mode: PlacementMode::ZonedPrivate,
            zone_type: Some(zone_class),
            density: Some("low".to_owned()),
            lot_width_cells: 2,
            lot_depth_cells: 2,
            frontage_forward: None,
            min_zone_width_cells: None,
            min_zone_depth_cells: None,
            level: 1,
            household_capacity,
            worker_capacity,
            service_class: None,
            economy_profile,
            extractor: None,
            field: None,
            yard_hedge: None,
            yard_planting: Vec::new(),
            private_business: false,
            yard_set: None,
            grave_beds: Vec::new(),
            pile_bed: None,
            pull_over: None,
            corner_side: None,
        }),
        prop: None,
        vehicle: None,
        character: None,
    };
    allocator.registry.register("test", manifest, String::new());
    format!("test:{asset_id}")
}

// Zones the -z side of `add_test_border_road` from `start_x` to `end_x` with `zone_type`'s low
// land use (the test assets' density) by a Street stroke through the game's line step
// (`SimCore::zone_stretch`, `PARCEL-12` round p12-P1-3): free parcels of the book where the old
// helper wrote a run of 20 m x 30 m lots. The test road is laid straight into the graph with no
// publication, so the first stroke makes the book from the roads, as a load makes it.
fn place_test_parcel_run(core: &mut SimCore, zone_type: ZoneType, start_x: f32, end_x: f32) {
    place_test_parcel_run_at(core, zone_type, start_x, end_x, -20.0);
}

// `place_test_parcel_run` along the line `z` (world metres): the street side nearest it.
fn place_test_parcel_run_at(
    core: &mut SimCore,
    zone_type: ZoneType,
    start_x: f32,
    end_x: f32,
    z: f32,
) {
    use crate::simulation::parcels::blocks::{APRON_DEPTH_MM, WorldFrame};
    use crate::simulation::parcels::book::ParcelBook;
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::parcels::land_use::LandUse;
    use crate::simulation::zoning::profiles::ZoneDensity;
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let at = |x: f32| [mm(x), mm(z)];
    core.adopt_book_and_seal_take();
    let open = (core.parcels.store()).open_street_near(at(start_x), APRON_DEPTH_MM, &mut Vec::new());
    if open.is_none() {
        core.transit_network.roadbed.compile_dirty(&core.region_graph);
        let world = WorldFrame::of_world(&core.config);
        core.parcels =
            ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    }
    let land_use = LandUse::of_zoning(zone_type, ZoneDensity::Low).expect("a Street land use");
    let written = core.zone_stretch(at(start_x), at(end_x), LineValue::Land(land_use));
    assert!(matches!(written, Some(Ok(n)) if n > 0), "test parcel run: {written:?}");
}

// The free parcels `place_test_parcel_run` cut with `zone_type`'s low land use on which growth
// gives `asset` a plot (on the houses' strips one of a side's hashed widths often falls short of
// the test house's need, rule 21.3 of `docs/parcels.md`), as growth's spawn actions name them,
// by block and then the cut's order. `O(P)` plot picks for the book's `P` free parcels.
fn test_free_land(core: &SimCore, zone_type: ZoneType, asset: &str) -> Vec<LandId> {
    use crate::simulation::buildings::allocator::{free_land_plot, parcel_need};
    use crate::simulation::parcels::land_use::LandUse;
    use crate::simulation::parcels::rect::RectScratch;
    use crate::simulation::zoning::profiles::ZoneDensity;
    let land_use = LandUse::of_zoning(zone_type, ZoneDensity::Low).expect("a Street land use");
    let need = parcel_need(core.allocator.registry.get(asset).unwrap(), land_use).unwrap();
    let book = &core.parcels;
    let mut scratch = RectScratch::default();
    (book.painted_blocks())
        .flat_map(|(_, block)| block.keys.iter().copied())
        .filter(|&key| book.free_parcel(key).is_some_and(|p| p.land_use == Some(land_use)))
        .filter(|&key| free_land_plot(book, key, &need, &mut scratch).is_some())
        .map(LandId::free)
        .collect()
}

// Takes the free parcel `land` away by unzoning its frontage on its side of the test road (a
// Street stroke of Erase through `SimCore::zone_stretch` over the parcel's extent along x): the
// parcels' twin of removing a lot (`PARCEL-12` round p12-P1-3). The other side's parcels keep
// their keys.
fn erase_test_free_parcel(core: &mut SimCore, land: LandId) {
    use crate::simulation::parcels::frontage::LineValue;
    core.adopt_book_and_seal_take();
    let found = core.parcels.free_parcel(land.raw()).expect("a free parcel");
    let world = (core.parcels)
        .to_world(found.block, &found.parcel.polygon)
        .expect("its block");
    let (x0, x1) = (world.iter().map(|p| p[0]).min(), world.iter().map(|p| p[0]).max());
    // the middle of its depth: its own street's curb is the nearest, on either test road
    let (z0, z1) = (world.iter().map(|p| p[1]).min(), world.iter().map(|p| p[1]).max());
    let z = (z0.unwrap() + z1.unwrap()) / 2;
    let written = core.zone_stretch([x0.unwrap(), z], [x1.unwrap(), z], LineValue::Erase);
    assert!(matches!(written, Some(Ok(n)) if n > 0), "erase: {written:?}");
    core.adopt_book_and_seal_take();
    assert!(core.parcels.free_parcel(land.raw()).is_none(), "the parcel is gone");
}

#[test]
fn absolute_operational_minute_is_day_stable() {
    assert_eq!(absolute_operational_minute(1, 0), 0);
    assert_eq!(absolute_operational_minute(1, 1439), 1439);
    assert_eq!(absolute_operational_minute(2, 0), 1440);
    assert_eq!(absolute_operational_minute(3, 60), 2940);
}

#[test]
fn immediate_demand_plan_strips_spawns_only() {
    let mut plan = DemandBuildingActionPlan::default();
    plan.residential.spawns.push(DemandSpawnAction {
        parcel_id: LandId::from_raw(7),
        asset_id: "building.residential.test".to_owned(),
    });
    plan.residential.despawns.push(DemandBuildingActionKey {
        parcel_id: LandId::from_raw(8),
        edge_idx: 1,
        side: 1,
        cell_x: 2,
        width_cells: 3,
        depth_cells: 4,
        level: 1,
        asset_id: "building.residential.old".to_owned(),
    });

    let immediate = demand_plan_without_spawns(&plan);

    assert!(immediate.residential.spawns.is_empty());
    assert_eq!(immediate.residential.despawns.len(), 1);
    assert!(demand_plan_has_non_spawn_actions(&immediate));
}

#[test]
fn max_demand_cheat_runtime_queues_and_executes_rci_spawns() {
    crate::simulation::economy::definitions::fixture_economy_catalog().unwrap();
    let mut core = test_core();
    add_test_border_road(&mut core);
    register_parcel_test_asset(&mut core.allocator, "residential", ZoneType::Residential);
    register_parcel_test_asset(&mut core.allocator, "commercial", ZoneType::Commercial);
    register_parcel_test_asset(&mut core.allocator, "industrial", ZoneType::Industrial);
    place_test_parcel_run(&mut core, ZoneType::Residential, 10.0, 50.0);
    place_test_parcel_run(&mut core, ZoneType::Commercial, 60.0, 100.0);
    place_test_parcel_run(&mut core, ZoneType::Industrial, 110.0, 150.0);

    core.apply_money_and_max_demand_cheat(1_000_000.0);
    // The next hour's planning slots, through its actions slot, which queues the spawns.
    let hour = next_hour_slot(&core);
    core.run_slots_through_for_test(hour + PlanningSlot::Actions as u64);

    assert!(
        core.pending_demand_spawns
            .iter()
            .any(|pending| pending.zone_type == ZoneType::Residential)
    );
    assert!(
        core.pending_demand_spawns
            .iter()
            .any(|pending| pending.zone_type == ZoneType::Commercial)
    );
    assert!(
        core.pending_demand_spawns
            .iter()
            .any(|pending| pending.zone_type == ZoneType::Industrial)
    );

    // One start a minute, each at its construction-start event, within the hour.
    let queued_spawn_count = core.pending_demand_spawns.len() as u64;
    assert!(queued_spawn_count < 56);
    core.run_slots_through_for_test(
        hour + PlanningSlot::Actions as u64 + (queued_spawn_count + 1) * SLOTS_PER_MINUTE,
    );
    assert!(core.pending_demand_spawns.is_empty());
    assert!(
        core.allocator
            .buildings
            .iter()
            .any(|building| building.zone_type == ZoneType::Residential)
    );
    assert!(
        core.allocator
            .buildings
            .iter()
            .any(|building| building.zone_type == ZoneType::Commercial)
    );
    assert!(
        core.allocator
            .buildings
            .iter()
            .any(|building| building.zone_type == ZoneType::Industrial)
    );
}

// Loading rebuilds the entrance cache, the site clients and the zone index at once; the first
// building appended after it must not copy them (`SIM-02-K`).
#[test]
fn rebuilt_building_tables_keep_spare_rows_for_the_next_building() {
    let mut core = test_core();
    add_test_border_road(&mut core);
    let home = register_test_asset(&mut core.allocator, "spare_home", ZoneType::Residential);
    for _ in 0..16 {
        add_test_complete_building(&mut core, home.clone(), ZoneType::Residential);
    }
    let allocator = &mut core.allocator;
    allocator.rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
    allocator.rebuild_building_site_clients(core.config.zone_cell_m);
    allocator.rebuild_zone_index();
    let len = allocator.buildings.len();
    assert_eq!(allocator.entrances.len(), len);
    assert_eq!(allocator.building_sites.len(), len);
    assert_eq!(allocator.vacancy_pos.len(), len);
    assert!(allocator.entrances.capacity() > len);
    assert!(allocator.building_sites.capacity() > len);
    assert!(allocator.vacancy_pos.capacity() > len);
}

#[test]
fn hourly_planning_does_not_queue_the_same_parcel_twice() {
    let mut core = test_core();
    add_test_border_road(&mut core);
    register_parcel_test_asset(
        &mut core.allocator,
        "queued_residential",
        ZoneType::Residential,
    );
    register_parcel_test_asset(
        &mut core.allocator,
        "queued_industrial",
        ZoneType::Industrial,
    );
    place_test_parcel_run(&mut core, ZoneType::Residential, 10.0, 50.0);
    place_test_parcel_run(&mut core, ZoneType::Industrial, 110.0, 150.0);
    core.apply_money_and_max_demand_cheat(1_000_000.0);
    let hour = next_hour_slot(&core);
    core.run_slots_through_for_test(hour + PlanningSlot::Actions as u64);
    assert!(!core.pending_demand_spawns.is_empty());
    // Keep the first batch queued while another hour plans. Other parcels may still grow.
    for pending in &mut core.pending_demand_spawns {
        pending.due_minute += 120;
    }
    core.reschedule_construction_events();
    core.run_slots_through_for_test(hour + SLOTS_PER_HOUR + PlanningSlot::Actions as u64);
    let mut parcels: Vec<_> = core
        .pending_demand_spawns
        .iter()
        .map(|pending| pending.action.parcel_id)
        .collect();
    parcels.sort_unstable();
    assert!(parcels.windows(2).all(|pair| pair[0] != pair[1]));
}

#[test]
fn hourly_passes_read_the_previous_hours_demand_sweep() {
    let mut core = test_core();
    add_test_border_road(&mut core);
    let home = register_test_asset(&mut core.allocator, "swept_home", ZoneType::Residential);
    for _ in 0..2 {
        add_test_complete_building(&mut core, home.clone(), ZoneType::Residential);
    }
    let capacity = core.allocator.household_capacity(0);
    assert_eq!(core.allocator.household_capacity(1), capacity);
    let vacant = |core: &SimCore| {
        core.demand
            .last_admission_debug_summary()
            .vacant_household_slots
    };
    core.align_events_to_clock();
    let mut slot = core.time.absolute_slot();
    let hour = slot.div_ceil(SLOTS_PER_HOUR) * SLOTS_PER_HOUR;
    let mut report = super::frame::FrameStepReport::default();
    let mut step_to = |core: &mut SimCore, end: u64| {
        while slot < end {
            slot += 1;
            core.step_slot(slot, &mut report, &mut ());
        }
    };
    // The hour's admission is planned at its actions slot, slot 3 (`SIM-02-I`).
    let actions = PlanningSlot::Actions as u64;
    // The first pass has no front and builds one from the city.
    step_to(&mut core, hour + actions);
    assert_eq!(vacant(&core), 2 * capacity);
    // A home that fails after its chunk of the sweep counts until the next hour's sweep.
    step_to(&mut core, hour + 600);
    core.allocator.buildings[0].broken = true;
    step_to(&mut core, hour + SLOTS_PER_HOUR + actions);
    assert_eq!(vacant(&core), 2 * capacity);
    step_to(&mut core, hour + 2 * SLOTS_PER_HOUR + actions);
    assert_eq!(vacant(&core), capacity);
}

fn construction_execution_fixture() -> (SimCore, Vec<DemandSpawnAction>, Vec<DemandSpawnAction>) {
    construction_execution_fixture_on(&[0.0])
}

// The second test road of `construction_execution_two_road_fixture`: its line `z`, 160 m from
// the first. A street's open land reaches 60.5 m from its curb (`APRON_DEPTH_MM`), so two
// streets 160 m apart (curbs about 150 m apart) leave land between their aprons and their
// blocks do not meet.
const SECOND_TEST_ROAD_Z: f32 = 160.0;

// `construction_execution_fixture` on two parallel test roads, both sides of each zoned like
// the first's: four homes' and four factories' plots for the tests that need more than the
// street's two sides give the test house (`PARCEL-12` round p12-P1-3b: one street side offers
// one plot of the six-household house). The first road's plots come first.
fn construction_execution_two_road_fixture()
-> (SimCore, Vec<DemandSpawnAction>, Vec<DemandSpawnAction>) {
    construction_execution_fixture_on(&[0.0, SECOND_TEST_ROAD_Z])
}

// The x of the cross road joining the second test road to the first: 85 m past the zoned
// runs' end (170 m), so a stroke's end lies outside its curb's 60.5 m reach and every stroke
// takes the curb of its own road (with the cross road at the first road's end, 180 m, the
// stroke ending at 170 m took the cross road's curb and ran round the corner).
const TEST_CROSS_ROAD_X: f32 = 260.0;

// Lays the second test road along the line `z`: the first road carried on from its far
// junction (180, 0) to (`TEST_CROSS_ROAD_X`, 0), a cross road to (`TEST_CROSS_ROAD_X`, `z`)
// and the road back to (0, `z`), parallel to the first, so the graph routes between every pair
// of plots. The first road is `add_test_border_road`'s.
fn add_test_parallel_road(core: &mut SimCore, z: f32) {
    let x = TEST_CROSS_ROAD_X;
    let points = [
        Vector3::new(180.0, 0.0, 0.0),
        Vector3::new(x, 0.0, 0.0),
        Vector3::new(x, 0.0, z),
        Vector3::new(0.0, 0.0, z),
    ];
    let far = (core.region_graph.nodes().iter())
        .position(|node| node.pos == points[0])
        .expect("the first test road's junction") as u32;
    let mut nodes = vec![far];
    for &p in &points[1..] {
        nodes.push(core.region_graph.add_node(p, NodeType::Junction));
    }
    for (ends, line) in nodes.windows(2).zip(points.windows(2)) {
        (core.region_graph).add_edge(test_road_edge(ends[0], ends[1], line.to_vec()));
    }
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
}

// The construction fixture with a test road at each line of `roads` (the first `0.0`, the
// first road's), both sides of each zoned: homes along x 10..90 m, factories along 110..170 m.
fn construction_execution_fixture_on(
    roads: &[f32],
) -> (SimCore, Vec<DemandSpawnAction>, Vec<DemandSpawnAction>) {
    crate::simulation::economy::definitions::fixture_economy_catalog().unwrap();
    let mut core = test_core();
    add_test_border_road(&mut core);
    for &z in &roads[1..] {
        add_test_parallel_road(&mut core, z);
    }
    let home = register_parcel_test_asset(&mut core.allocator, "execution_home", ZoneType::Residential);
    let factory = register_parcel_test_asset(
        &mut core.allocator,
        "execution_factory",
        ZoneType::Industrial,
    );
    // Both sides of each street: one side's strips give the test house one plot in 80 m.
    for &road in roads {
        for z in [road - 20.0, road + 20.0] {
            place_test_parcel_run_at(&mut core, ZoneType::Residential, 10.0, 90.0, z);
            place_test_parcel_run_at(&mut core, ZoneType::Industrial, 110.0, 170.0, z);
        }
    }
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    // One plot of a block for the need, as growth's scan offers it (`docs/parcels.md` 19.21,
    // step 1): the further street sides' strips are all narrower than the test house, and their
    // joined plots share parcels, so a block's second plot would not stand beside its first.
    // The first road's sides give one plot each, so its list is the one-road fixture's.
    let mut blocks = Vec::new();
    let actions = |zone, asset: &String, blocks: &mut Vec<u64>| {
        blocks.clear();
        (test_free_land(&core, zone, asset).into_iter())
            .filter(|land| {
                let block = core.parcels.free_parcel(land.raw()).expect("free land").block;
                !blocks.contains(&block) && {
                    blocks.push(block);
                    true
                }
            })
            .map(|parcel_id| DemandSpawnAction {
                parcel_id,
                asset_id: asset.clone(),
            })
            .collect::<Vec<_>>()
    };
    // The first road's plots first, in the one-road fixture's order, then the second road's
    // (beside the four homes no factory on the second road was funded in round p12-P1-3b's
    // runs; the tests start the first road's).
    let road_of = |action: &DemandSpawnAction| {
        let found = core.parcels.free_parcel(action.parcel_id.raw()).expect("free land");
        let world = core.parcels.to_world(found.block, &found.parcel.polygon).expect("its block");
        let middle = world.iter().map(|p| p[1]).sum::<i64>() / world.len() as i64;
        (roads.iter().map(|&z| (middle - (f64::from(z) * 1000.0) as i64).abs()))
            .enumerate()
            .min_by_key(|&(_, d)| d)
            .map(|(road, _)| road)
    };
    let mut homes = actions(ZoneType::Residential, &home, &mut blocks);
    let mut factories = actions(ZoneType::Industrial, &factory, &mut blocks);
    homes.sort_by_key(road_of);
    factories.sort_by_key(road_of);
    assert!(homes.len() >= 2 && factories.len() >= 2);
    (core, homes, factories)
}

fn execute_test_construction(
    core: &mut SimCore,
    action: &DemandSpawnAction,
    zone: ZoneType,
    minute: u16,
) {
    queue_test_spawn(core, u64::from(minute), zone, action);
    // A planning slot proves a business spawn's permit before its start (`SIM-02-I`).
    if zone != ZoneType::Residential {
        core.prove_construction_permits_for_test(1, minute - 1);
    }
    assert_eq!(core.execute_pending_demand_spawns_for_minute(1, minute), 1);
}

#[test]
fn completed_homes_rehouse_existing_residents_before_hourly_arrivals() {
    use crate::simulation::economy::agents::{AGE_ADULT, HouseholdAgeComposition};
    use crate::simulation::economy::definitions::load_runtime_economy_tuning;

    let (mut core, homes, _) = construction_execution_fixture();
    execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
    let slots = core
        .allocator
        .registry
        .household_capacity(&homes[0].asset_id);
    core.allocator.buildings[0].set_construction_hours_left(1);
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    for _ in 0..slots {
        let household = core.households.admit_immigrant_household(
            &catalog,
            &tuning,
            usize::MAX,
            1,
            HouseholdAgeComposition {
                adult_count: 1,
                ..Default::default()
            },
        );
        // Existing displaced residents have savings; immigrant seed cash alone need not
        // meet the ordinary relocation reserve requirement.
        core.households.households[household].budget = 1_000.0;
        let agent = core
            .agents
            .spawn_housed_agent_with_age_group(usize::MAX, 0.0, 0.0, AGE_ADULT);
        core.agents.assign_household_id(agent, household);
    }
    // The home completes at its slot, before the hour whose phases rehouse its residents.
    core.allocator.complete_construction(0);
    let hour = next_hour_slot(&core);
    core.run_slots_through_for_test(hour + SLOTS_PER_HOUR - 1);
    assert!(!core.allocator.buildings[0].is_under_construction());
    assert_eq!(core.allocator.buildings[0].occupancy, slots);
    assert!(
        core.households
            .households
            .iter()
            .all(|household| household.home_building_id == 0)
    );
    assert!(core.agents.home_building.iter().all(|&home| home == 0));
    assert_eq!(core.households.pending_arrivals.households, 0);
}

// Lets `count` elders without a home wait for one; each takes a place of the homes to come and
// brings no worker.
fn admit_unhoused_elders(core: &mut SimCore, count: usize) {
    use crate::simulation::economy::agents::HouseholdAgeComposition;
    use crate::simulation::economy::definitions::load_runtime_economy_tuning;

    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    for _ in 0..count {
        let household = core.households.admit_immigrant_household(
            &catalog,
            &tuning,
            usize::MAX,
            1,
            HouseholdAgeComposition {
                elder_count: 1,
                ..Default::default()
            },
        );
        core.households.households[household].budget = 10_000.0;
    }
}

#[test]
fn future_homes_rehouse_nonworkers_before_funding_factory_construction() {
    let (mut core, homes, factories) = construction_execution_two_road_fixture();
    admit_unhoused_elders(&mut core, 6);
    // The six elders take the first home's six places; the second home's staff a shift of the
    // factory (`ECON-44`).
    execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
    execute_test_construction(&mut core, &factories[0], ZoneType::Industrial, 2);
    assert_eq!(
        core.allocator.buildings.len(),
        1,
        "six displaced nonworker households leave no prospective worker"
    );
    assert!(
        core.allocator
            .buildings
            .iter()
            .all(|building| building.operating_budget == 0.0)
    );
    execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 3);
    execute_test_construction(&mut core, &factories[0], ZoneType::Industrial, 4);
    assert_eq!(core.allocator.buildings.len(), 3);
    assert_eq!(core.allocator.buildings[2].worker_count, 0);
    assert!(core.allocator.buildings[2].operating_budget > 0.0);
}

// Homes and factories queued in one batch: the planning slot's permits count the queued
// homes' applicants as the planner does, and the second factory cannot reuse the first one's
// workers; the next slot replays the placed factory as construction (`SIM-02-I`).
#[test]
fn queued_customers_count_queued_homes_and_reserve_labour_once() {
    let (mut core, homes, factories) = construction_execution_fixture();
    let queue = |core: &mut SimCore, spawns: &[(u64, ZoneType, &DemandSpawnAction)]| {
        for &(due_minute, zone_type, action) in spawns {
            core.pending_demand_spawns
                .push_back(crate::simulation::economy::city_books::PendingDemandSpawnAction {
                    id: 0,
                    due_minute,
                    zone_type,
                    action: action.clone(),
                    planned_day_index: 1,
                    planned_minute_of_day: 0,
                    permit: Default::default(),
                    counted: false,
                });
        }
    };
    queue(
        &mut core,
        &[
            (1, ZoneType::Residential, &homes[0]),
            (2, ZoneType::Residential, &homes[1]),
            (3, ZoneType::Industrial, &factories[0]),
            (4, ZoneType::Industrial, &factories[1]),
        ],
    );
    core.prove_construction_permits_for_test(1, 0);
    let permits: Vec<_> = core
        .pending_demand_spawns
        .iter()
        .map(|pending| pending.permit.granted().is_some())
        .collect();
    assert_eq!(
        permits,
        [false, false, true, false],
        "queued homes back the first buyer, whose workers the second cannot reuse"
    );
    for minute in 1..=4 {
        assert_eq!(core.execute_pending_demand_spawns_for_minute(1, minute), 1);
    }
    assert_eq!(core.allocator.buildings.len(), 3);
    assert!(core.allocator.buildings[2].operating_budget > 0.0);
    queue(&mut core, &[(5, ZoneType::Industrial, &factories[1])]);
    core.prove_construction_permits_for_test(1, 4);
    assert!(
        core.pending_demand_spawns[0].permit.granted().is_none(),
        "placed construction keeps its labour after its queue entry retires"
    );
}

#[test]
fn queued_customer_permits_survive_a_load_before_their_start() {
    let mut outcomes = Vec::new();
    for reload in [false, true] {
        let (mut core, homes, factories) = construction_execution_fixture();
        execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
        execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 2);
        for (index, action) in factories.iter().take(2).enumerate() {
            core.pending_demand_spawns
                .push_back(crate::simulation::economy::city_books::PendingDemandSpawnAction {
                    id: 0,
                    due_minute: 3 + index as u64,
                    zone_type: ZoneType::Industrial,
                    action: action.clone(),
                    planned_day_index: 1,
                    planned_minute_of_day: 0,
                    permit: Default::default(),
                    counted: false,
                });
        }
        core.time.minute_of_day = 2;
        core.prove_construction_permits_for_test(1, 2);
        // Queue priority: the earlier buyer holds the workers before either has started.
        assert!(core.pending_demand_spawns[0].permit.granted().is_some());
        assert!(core.pending_demand_spawns[1].permit.granted().is_none());
        if reload {
            let path = temp_save_path("queued_customer_reservations");
            core.save_game_internal(path.to_str().unwrap(), None)
                .unwrap();
            let (mut loaded, _, _) = construction_execution_fixture();
            loaded.load_game_internal(path.to_str().unwrap()).unwrap();
            std::fs::remove_file(path).unwrap();
            core = loaded;
        }
        assert_eq!(core.execute_pending_demand_spawns_for_minute(1, 3), 1);
        assert_eq!(core.execute_pending_demand_spawns_for_minute(1, 4), 1);
        assert!(core.pending_demand_spawns.is_empty());
        assert_eq!(core.allocator.buildings.len(), 3);
        let firm = &core.allocator.buildings[2];
        outcomes.push((
            firm.parcel_id,
            firm.asset_id.clone(),
            firm.operating_budget.to_bits(),
            firm.construction_complete_slot,
            core.treasury.balance.to_bits(),
        ));
    }
    assert_eq!(outcomes[0], outcomes[1]);
}

#[test]
// Permits are proved at the planning slot, before any edit. A start places only with a
// permit for its current door: an edit that moves a queued factory's door rejects it, a price
// change alone does not, and a load keeps every permit and decision (`SIM-02-I`).
fn queued_projects_start_only_at_their_permitted_doors_through_placement_and_reload() {
    for edit in [
        "unchanged",
        "future-door",
        "frontage-policy",
        "frontage-recovery",
        "road-split",
    ] {
        let mut outcomes = Vec::new();
        for reload in [false, true] {
            // The two-road parcel fixture (`PARCEL-12`, round p12-P1-LO): four homes' and four
            // factories' plots, the first road's first. Its land is gameplay land (Street
            // strokes), so the road edit below reconciles it as play does.
            let (mut core, homes, mut factories) = construction_execution_two_road_fixture();
            core.transit_network
                .rebuild_cch_and_check(&core.region_graph);
            assert!(homes.len() >= 4 && factories.len() >= 3);
            factories[1].asset_id = register_parcel_test_asset(
                &mut core.allocator,
                "execution_middle_factory",
                ZoneType::Industrial,
            );
            if edit == "road-split" {
                // The road edit runs its gameplay reconciliation.
                core.benchmark_mode = false;
            }
            // Applicants for these four homes' places, seeded by their parcel ids (`DEM-03`),
            // bring their adults (`DEM-02-C`): on the cells' lots 29 or 30, two factories'
            // workers; on this fixture's parcels 34, three. The permits staff as many factories
            // as those adults fill, as the planner's workforce bound counts a constructing home
            // (`applicant_places`, whose adults `applicant_workers` sums), against the workers a
            // factory needs (its profile's `worker_capacity`, `BuildingAllocator::worker_capacity_for_asset_with_catalog`).
            for (index, home) in homes.iter().take(4).enumerate() {
                execute_test_construction(&mut core, home, ZoneType::Residential, index as u16 + 1);
            }
            let adults: u32 = (0..core.allocator.buildings.len())
                .map(|index| {
                    crate::simulation::economy::households::applicant_workers(
                        core.allocator.flat_size_m2(index),
                        core.allocator.applicant_seed(index),
                        0..core
                            .allocator
                            .registry
                            .household_capacity(&core.allocator.buildings[index].asset_id),
                    )
                })
                .sum();
            let crew = core
                .allocator
                .worker_capacity_for_asset_with_catalog(
                    &factories[0].asset_id,
                    core.demand.runtime_catalog(),
                )
                .unwrap();
            let staffed = ((adults / crew) as usize).min(3);
            for (index, action) in factories.iter().take(3).enumerate() {
                core.pending_demand_spawns
                    .push_back(crate::simulation::economy::city_books::PendingDemandSpawnAction {
                        id: 0,
                        due_minute: 5 + index as u64,
                        zone_type: ZoneType::Industrial,
                        action: action.clone(),
                        planned_day_index: 1,
                        planned_minute_of_day: 0,
                        permit: Default::default(),
                        counted: false,
                    });
            }
            core.prove_construction_permits_for_test(1, 4);
            let permits: Vec<_> = core
                .pending_demand_spawns
                .iter()
                .map(|pending| pending.permit.granted())
                .collect();
            assert!(
                permits.iter().take(staffed).all(Option::is_some)
                    && permits[staffed..].iter().all(Option::is_none),
                "{edit}: {adults} adults staff {staffed} factories of {crew} workers"
            );
            if edit == "future-door" {
                // Only the second project changes; the warm queue still holds its old door.
                let mut manifest = core
                    .allocator
                    .registry
                    .get(&factories[1].asset_id)
                    .unwrap()
                    .manifest
                    .clone();
                manifest.anchors.clear();
                core.allocator
                    .registry
                    .register("test", manifest, String::new());
            } else if edit == "frontage-policy" {
                let before = core.allocator.demand_site_entrance(
                    factories[1].parcel_id,
                    &factories[1].asset_id,
                    Some(&core.parcels),
                    &core.region_graph,
                    &core.transit_network.lane_system,
                );
                core.set_vehicle_frontage_access_internal(0, 0);
                assert_ne!(
                    before,
                    core.allocator.demand_site_entrance(
                        factories[1].parcel_id,
                        &factories[1].asset_id,
                        Some(&core.parcels),
                        &core.region_graph,
                        &core.transit_network.lane_system
                    )
                );
            } else if edit == "road-split" {
                // The future project's frontage is its door on the book's land (the cells read
                // the lot's edge).
                let door = |core: &SimCore| {
                    core.allocator.demand_site_entrance(
                        factories[1].parcel_id,
                        &factories[1].asset_id,
                        Some(&core.parcels),
                        &core.region_graph,
                        &core.transit_network.lane_system,
                    )
                };
                let before = door(&core);
                assert!(before.is_some());
                crate::nodes::sim::core::tests::road_terrain_plan_fixtures::commit_ready(
                    &mut core,
                    vec![
                        Vector3::new(100.0, 0.0, 0.0),
                        Vector3::new(100.0, 0.0, 90.0),
                    ],
                );
                core.transit_network
                    .lane_system
                    .rebuild(&mut core.region_graph);
                core.transit_network
                    .rebuild_cch_and_check(&core.region_graph);
                core.rebuild_building_entrances_internal();
                core.adopt_book_and_seal_take();
                assert_ne!(
                    door(&core),
                    before,
                    "the actual road edit must remap the future project's frontage"
                );
            }
            // A permitted factory whose door the edit left unchanged places.
            let expected: Vec<_> = factories
                .iter()
                .take(3)
                .zip(&permits)
                .filter(|(action, permit)| {
                    permit.is_some_and(|permit| {
                        let entrance = core.allocator.demand_site_entrance(
                            action.parcel_id,
                            &action.asset_id,
                            Some(&core.parcels),
                            &core.region_graph,
                            &core.transit_network.lane_system,
                        );
                        crate::simulation::economy::demand::door_digest(
                            entrance.as_ref(),
                            &core.region_graph,
                            &core.transit_network.lane_system,
                        ) == permit.door
                    })
                })
                .map(|(action, _)| action.parcel_id)
                .collect();
            match edit {
                "unchanged" | "frontage-recovery" => assert_eq!(
                    expected,
                    (factories.iter().take(staffed))
                        .map(|action| action.parcel_id)
                        .collect::<Vec<_>>(),
                    "{edit}: prices alone leave the permitted doors"
                ),
                _ => assert!(
                    !expected.contains(&factories[1].parcel_id),
                    "{edit}: the edit moves the second factory's door"
                ),
            }
            let mut sequence = Vec::new();
            for minute in 5..=7 {
                if edit == "frontage-recovery" && minute >= 6 {
                    for lane in &mut core.transit_network.lane_system.lanes {
                        lane.frontage_delay_penalty_s = if minute == 6 { 1_000_000.0 } else { 0.0 };
                    }
                    core.transit_network.frontage_delay_revision += 1;
                }
                core.time.day_index = 1;
                core.time.minute_of_day = minute - 1;
                if reload {
                    // Loading reconstructs every queue door and financial book from current
                    // inputs. Compare that fresh census with ordinary in-order warm execution.
                    let path = temp_save_path("queued_edits_and_recovery");
                    core.save_game_internal(path.to_str().unwrap(), None)
                        .unwrap();
                    let mut loaded = test_core();
                    loaded.allocator.registry = core.allocator.registry.clone();
                    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
                    std::fs::remove_file(path).unwrap();
                    assert_eq!(
                        loaded.allocator.buildings.len(),
                        core.allocator.buildings.len(),
                        "{edit}, minute={minute}: valid supporting homes and placed firms must survive reload"
                    );
                    core = loaded;
                }
                assert_eq!(core.execute_pending_demand_spawns_for_minute(1, minute), 1);
                sequence.push((
                    core.allocator
                        .buildings
                        .iter()
                        .map(|building| {
                            (
                                building.parcel_id,
                                building.asset_id.clone(),
                                building.operating_budget.to_bits(),
                                building.construction_complete_slot,
                                building.worker_count,
                            )
                        })
                        .collect::<Vec<_>>(),
                    core.treasury.balance.to_bits(),
                ));
            }
            assert!(core.pending_demand_spawns.is_empty());
            let firms: Vec<_> = core
                .allocator
                .buildings
                .iter()
                .filter(|building| building.zone_type == ZoneType::Industrial)
                .collect();
            // A firm's land is the built parcel its placement recorded; the free parcel it was
            // placed on is its applicant seed (round p12-P1-LO; a cell lot kept its id).
            assert_eq!(
                firms.iter().map(|firm| firm.applicant_seed).collect::<Vec<_>>(),
                expected.iter().map(|land| land.raw()).collect::<Vec<_>>(),
                "{edit}, reload={reload}"
            );
            let profile = core
                .demand
                .runtime_catalog()
                .profile_for_id("food_processor_basic")
                .unwrap();
            let capital = profile.zoned_startup_budget(
                core.demand.runtime_catalog(),
                core.demand.runtime_tuning().owa_import_price_multiplier,
            );
            assert!(firms.iter().all(|firm| firm.operating_budget == capital
                && firm.worker_count == 0
                && firm.is_under_construction()));
            outcomes.push(sequence);
        }
        assert_eq!(
            outcomes[0], outcomes[1],
            "{edit}: reload must preserve each placement and equity decision"
        );
    }
}

#[test]
fn failed_supporting_housing_prevents_owner_funding_and_labor_is_not_reused() {
    let (mut core, homes, factories) = construction_execution_fixture();
    // Five of the placed home's six places are the elders': the one left brings two workers at
    // most, and a shift needs four (`ECON-44`).
    admit_unhoused_elders(&mut core, 5);
    let mut failed_home = homes[1].clone();
    failed_home.asset_id = "missing:home".to_owned();
    execute_test_construction(&mut core, &failed_home, ZoneType::Residential, 1);
    execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 2);
    assert_eq!(core.allocator.buildings.len(), 1);
    execute_test_construction(&mut core, &factories[0], ZoneType::Industrial, 3);
    assert_eq!(
        core.allocator.buildings.len(),
        1,
        "the workers of a home that failed to place staff no shift"
    );
    assert_eq!(
        core.allocator
            .buildings
            .iter()
            .map(|b| b.operating_budget)
            .sum::<f32>(),
        0.0
    );

    execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 4);
    execute_test_construction(&mut core, &factories[0], ZoneType::Industrial, 5);
    assert_eq!(core.allocator.buildings.len(), 3);
    execute_test_construction(&mut core, &factories[1], ZoneType::Industrial, 6);
    let industry: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .filter(|b| b.zone_type == ZoneType::Industrial)
        .collect();
    assert_eq!(
        industry.len(),
        1,
        "a second factory cannot reuse the first factory's workforce"
    );
    let catalog = core.demand.runtime_catalog();
    let profile = catalog.profile_for_id("food_processor_basic").unwrap();
    assert_eq!(
        industry[0].operating_budget,
        profile.zoned_startup_budget(
            catalog,
            core.demand.runtime_tuning().owa_import_price_multiplier
        )
    );
}

// Queues `action` as the hour's planning pass would, with a fresh spawn id.
fn queue_test_spawn(
    core: &mut SimCore,
    due_minute: u64,
    zone_type: ZoneType,
    action: &DemandSpawnAction,
) {
    let id = core.next_spawn_id;
    core.next_spawn_id += 1;
    core.pending_demand_spawns
        .push_back(crate::simulation::economy::city_books::PendingDemandSpawnAction {
            id,
            due_minute,
            zone_type,
            action: action.clone(),
            planned_day_index: 1,
            planned_minute_of_day: 0,
            permit: Default::default(),
            counted: false,
        });
}

// A home that fails to place voids the queued business permits, which counted its applicants:
// the factory it backed waits for the next planning slot, which proves it again on the city
// without that home, instead of spending its equity on workers that will not come
// (`SIM-02-I`).
#[test]
fn a_failed_home_voids_the_business_permits_its_applicants_backed() {
    use crate::simulation::economy::demand::SpawnPermit;
    let (mut core, homes, factories) = construction_execution_fixture();
    // The elders leave one place in the first home that stands: two workers at most, below a
    // shift's four (`ECON-44`).
    admit_unhoused_elders(&mut core, 5);
    queue_test_spawn(&mut core, 1, ZoneType::Residential, &homes[0]);
    queue_test_spawn(&mut core, 2, ZoneType::Residential, &homes[1]);
    queue_test_spawn(&mut core, 3, ZoneType::Industrial, &factories[0]);
    core.prove_construction_permits_for_test(1, 0);
    assert!(core.pending_demand_spawns[2].permit.granted().is_some());
    // The second home's land is gone by its start.
    erase_test_free_parcel(&mut core, homes[1].parcel_id);
    for minute in 1..=2 {
        assert_eq!(core.execute_pending_demand_spawns_for_minute(1, minute), 1);
    }
    assert_eq!(core.pending_demand_spawns[0].permit, SpawnPermit::Voided);
    assert_eq!(
        core.execute_pending_demand_spawns_for_minute(1, 3),
        0,
        "the factory waits for the next planning slot"
    );
    assert_eq!(core.pending_demand_spawns.len(), 1);
    assert_eq!(core.pending_demand_spawns[0].due_minute, 61);
    assert_eq!(core.allocator.buildings.len(), 1);
    // The next planning slot proves it again on the one placed home, which cannot staff it.
    core.prove_construction_permits_for_test(1, 60);
    assert_eq!(core.pending_demand_spawns[0].permit, SpawnPermit::Denied);
    assert_eq!(core.execute_pending_demand_spawns_for_minute(1, 61), 1);
    assert_eq!(core.allocator.buildings.len(), 1);
    assert_eq!(core.allocator.buildings[0].zone_type, ZoneType::Residential);
}

// Every home's applicant stream is seeded by a stable identity (`SIM-02-I`): its parcel id,
// which its proposal is counted with, its queue entry keeps and it keeps once placed. So the
// pass that proposes a home, planning and permits while it is queued, and the workforce
// calendar once it stands all credit the same families (`DEM-03`: a queued home redrawn by
// its spawn id brought other families than its proposal counted, and the town overbuilt).
// An earlier spawn that fails to place shifts no other home's seed.
#[test]
fn homes_credit_the_same_families_proposed_queued_and_placed() {
    use crate::simulation::economy::households::applicant_places;
    let (mut core, homes, factories) = construction_execution_two_road_fixture();
    assert!(homes.len() >= 4);
    // Spawn ids run apart from parcel ids, as in a city with earlier spawns.
    core.next_spawn_id = 1_000;
    let queue = [
        (ZoneType::Residential, &homes[0]),
        (ZoneType::Residential, &homes[1]),
        (ZoneType::Residential, &homes[2]),
        (ZoneType::Residential, &homes[3]),
        (ZoneType::Industrial, &factories[0]),
    ];
    let proposed: Vec<_> = [0, 1, 2, 3]
        .map(|position| {
            core.demand
                .proposed_home_estimate_for_test(&core.allocator, queue[position].1)
                .unwrap()
        })
        .into();
    for (minute, &(zone_type, action)) in queue.iter().enumerate() {
        queue_test_spawn(&mut core, minute as u64 + 1, zone_type, action);
    }
    let ids: Vec<_> = core
        .pending_demand_spawns
        .iter()
        .map(|pending| pending.id)
        .collect();
    core.prove_construction_permits_for_test(1, 0);
    let queued: Vec<_> = [0, 1, 2, 3]
        .map(|position| {
            core.demand
                .queued_home_estimate_for_test(ids[position], queue[position].1.parcel_id)
                .unwrap()
        })
        .into();
    assert_eq!(queued, proposed, "a queued home credits its proposal's families");
    // A building on free land names its built parcel, not the free key it was queued on: each
    // home's land is found again by its middle, inside the built parcel that took it.
    let middles: Vec<_> = [0, 1, 2, 3]
        .map(|position| {
            let found = core.parcels.free_parcel(queue[position].1.parcel_id.raw()).unwrap();
            let world = core.parcels.to_world(found.block, &found.parcel.polygon).unwrap();
            let n = world.len() as i64;
            let sum = |axis: usize| world.iter().map(|p| p[axis]).sum::<i64>() / n;
            [sum(0), sum(1)]
        })
        .into();
    // The second home's lot is gone by its start: the later homes keep their seeds.
    erase_test_free_parcel(&mut core, homes[1].parcel_id);
    for minute in 1..=queue.len() as u16 {
        core.execute_pending_demand_spawns_for_minute(1, minute);
    }
    for (position, (seed, workers, members)) in [0, 1, 2, 3].into_iter().zip(proposed) {
        let home = queue[position].1;
        assert_eq!(seed, home.parcel_id.raw() as usize);
        let on_land = |building: &crate::simulation::buildings::allocator::Building| {
            use crate::simulation::buildings::allocator::LandKind;
            let LandKind::Built(id) = building.parcel_id.kind() else {
                return false;
            };
            let record = core.parcels.built().get(id).expect("its built parcel");
            let m = middles[position];
            let spans = |axis: usize| {
                let along = record.polygon.iter().map(|p| p[axis]);
                (along.clone().min().unwrap()..=along.max().unwrap()).contains(&m[axis])
            };
            spans(0) && spans(1)
        };
        let Some(placed) = core.allocator.buildings.iter().position(on_land) else {
            assert_eq!(position, 1, "only the home without a lot fails to place");
            continue;
        };
        assert_eq!(
            core.allocator.buildings[placed].applicant_seed,
            home.parcel_id.raw()
        );
        let places = applicant_places(
            core.allocator.flat_size_m2(placed),
            core.allocator.applicant_seed(placed),
            0..core.allocator.registry.household_capacity(&home.asset_id),
            core.demand.arrival_shares(),
        );
        assert_eq!(
            (workers, members),
            (places.workers.iter().sum::<u32>(), places.members),
            "a placed home draws the families its proposal was counted with"
        );
    }
}

// A factory short only of workers opens with those the town can house, at least one shift's crew
// (`ECON-44`): four of the fixture factory's ten; each test home houses six. While it wants the
// rest of its crew, no second factory opens on the workers it left or will need.
#[test]
fn one_factory_at_a_time_opens_with_the_shift_the_town_can_house() {
    use crate::simulation::economy::demand::SpawnPermit;
    let (mut core, homes, factories) = construction_execution_two_road_fixture();
    assert!(homes.len() >= 3 && factories.len() >= 2);
    execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
    // The second home completes days after the first factory and before the second one, whose
    // later deadline alone would count its six workers.
    let day = 24 * 60;
    queue_test_spawn(&mut core, 3, ZoneType::Industrial, &factories[0]);
    queue_test_spawn(&mut core, 10 * day, ZoneType::Residential, &homes[1]);
    queue_test_spawn(&mut core, 20 * day, ZoneType::Industrial, &factories[1]);
    core.prove_construction_permits_for_test(1, 2);
    assert!(
        core.pending_demand_spawns[0].permit.granted().is_some(),
        "six workers staff a shift of four"
    );
    assert_eq!(
        core.pending_demand_spawns[2].permit,
        SpawnPermit::Denied,
        "the second factory waits while the first wants four more"
    );
    core.pending_demand_spawns.truncate(1);
    assert_eq!(core.execute_pending_demand_spawns_for_minute(1, 3), 1);
    let factory = &core.allocator.buildings[1];
    assert_eq!(factory.zone_type, ZoneType::Industrial);
    let catalog = core.demand.runtime_catalog();
    let profile = catalog.profile_for_id("food_processor_basic").unwrap();
    assert_eq!((profile.worker_capacity, profile.least_opening_crew()), (10, 4));
    assert_eq!(
        factory.operating_budget,
        profile.zoned_startup_budget(
            catalog,
            core.demand.runtime_tuning().owa_import_price_multiplier
        ),
        "a part crew receives the ordinary opening equity"
    );
    // Twelve housed workers, ten of them the first factory's: two staff no shift. Eighteen: eight
    // open the second.
    execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 4);
    execute_test_construction(&mut core, &factories[1], ZoneType::Industrial, 5);
    assert_eq!(core.allocator.buildings.len(), 3, "two workers staff no shift");
    execute_test_construction(&mut core, &homes[2], ZoneType::Residential, 6);
    execute_test_construction(&mut core, &factories[1], ZoneType::Industrial, 7);
    assert_eq!(core.allocator.buildings.len(), 5);
}

// ECON-35: the same home and factory, whose jobs all need higher schooling: it is not built for
// adults who may not hold them, and is once the home's applicants are schooled.
#[test]
fn a_factory_with_higher_jobs_waits_for_adults_who_may_hold_them() {
    use crate::simulation::economy::definitions::SchoolingShares;
    let higher = |percent| SchoolingShares { higher: percent, secondary: 0 };
    for (jobs, arrivals, opens) in
        [(0, 0, true), (100, 0, false), (100, 100, true), (0, 100, true)]
    {
        let (mut core, homes, factories) = construction_execution_two_road_fixture();
        core.demand.set_schooling_for_test("food_processor_basic", higher(jobs), higher(arrivals));
        execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
        queue_test_spawn(&mut core, 3, ZoneType::Industrial, &factories[0]);
        core.prove_construction_permits_for_test(1, 2);
        assert_eq!(
            core.pending_demand_spawns[0].permit.granted().is_some(),
            opens,
            "{jobs} % higher jobs, {arrivals} % higher arrivals"
        );
    }
}

#[test]
fn independent_factories_can_start_together_when_each_has_its_own_workforce() {
    let (mut core, homes, factories) = construction_execution_two_road_fixture();
    assert!(homes.len() >= 4);
    for (index, home) in homes.iter().take(4).enumerate() {
        execute_test_construction(&mut core, home, ZoneType::Residential, index as u16 + 1);
    }
    execute_test_construction(&mut core, &factories[0], ZoneType::Industrial, 5);
    execute_test_construction(&mut core, &factories[1], ZoneType::Industrial, 6);
    let industry: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .filter(|building| building.zone_type == ZoneType::Industrial)
        .collect();
    assert_eq!(
        industry.len(),
        2,
        "the first unfinished factory cannot veto an independent entrant"
    );
    assert!(
        industry
            .iter()
            .all(|building| building.is_under_construction()
                && building.worker_count == 0
                && building.revenue == 0.0)
    );
}

#[test]
fn business_planning_prices_the_actual_freight_route() {
    for expensive in [false, true] {
        let (mut core, _, _) = construction_execution_fixture();
        // The hour's census start publishes the live delays as prices.
        if expensive {
            for lane in &mut core.transit_network.lane_system.lanes {
                lane.live_frontage_delay_s = 1_000_000.0;
            }
        }
        let hour = next_hour_slot(&core);
        core.run_slots_through_for_test(hour + PlanningSlot::Actions as u64);
        let factories = core
            .pending_demand_spawns
            .iter()
            .filter(|pending| pending.zone_type == ZoneType::Industrial)
            .count();
        if expensive {
            assert_eq!(
                factories, 0,
                "exports cannot fund the proposed site's freight bill"
            );
        } else {
            assert!(
                factories > 0,
                "a reachable, profitable site must still grow"
            );
        }
    }
}

// The planning slot proves each queued factory's permit with one census and epoch; a start
// checks only its permit against its current door, profile and level (`SIM-02-I`), so the
// warm check stays local however many buildings the city has.
#[test]
#[ignore = "manual release locality of queued-project start checks; setup and planning slot timed separately"]
fn benchmark_queued_project_validation() {
    use std::hint::black_box;
    use std::time::{Duration, Instant};

    const WARM_CHECKS: usize = 1_024;
    const PUBLISHED_CHECKS: usize = 16;
    for background in [0, 2_048, 16_384, 131_072] {
        let (mut core, homes, factories) = construction_execution_fixture();
        execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
        execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 2);
        // Only the census consumes these background records. Do not run physical placement,
        // agent movement or indexed building queries on this deliberately isolated fixture.
        let background_home = core.allocator.buildings[0].clone();
        core.allocator
            .buildings
            .resize(background + 2, background_home);
        let balance = core.treasury.balance;
        let mut samples = [[0.0_f64; 3]; 9];
        for round in 0..12 {
            let start = Instant::now();
            let permits: Vec<_> = factories
                .iter()
                .map(|factory| {
                    black_box(core.permit_for_test(factory, ZoneType::Industrial, 1, 2))
                        .expect("each factory alone has the workers it needs")
                })
                .collect();
            let slot_ms = start.elapsed().as_secs_f64() * 1_000.0 / factories.len() as f64;
            let mut warm = Duration::ZERO;
            for index in 0..WARM_CHECKS {
                // Checks neither spend owner money nor claim workers or customers nor count the
                // city; a live revision changes no price a permit read.
                queued_check_live_revision(&mut core, index);
                let start = Instant::now();
                assert!(black_box(queued_permit_check(&core, &factories, &permits, index)).is_ok());
                warm += start.elapsed();
            }
            let mut published = Duration::ZERO;
            for index in 0..PUBLISHED_CHECKS {
                queued_check_live_revision(&mut core, index);
                core.transit_network.publish_frontage_prices();
                let start = Instant::now();
                assert!(black_box(queued_permit_check(&core, &factories, &permits, index)).is_ok());
                published += start.elapsed();
            }
            assert_eq!(core.treasury.balance, balance);
            assert_eq!(core.allocator.buildings.len(), background + 2);
            if round >= 3 {
                samples[round - 3] = [
                    slot_ms,
                    warm.as_secs_f64() * 1_000.0,
                    published.as_secs_f64() * 1_000.0 / PUBLISHED_CHECKS as f64,
                ];
            }
        }
        let median = |column| {
            let mut values = samples.map(|sample| sample[column]);
            values.sort_by(f64::total_cmp);
            values[4]
        };
        eprintln!(
            "queued_validation background={background} census_and_permit_ms={:.3} \
             warm_checks_after_live_revisions={WARM_CHECKS}_ms={:.3} \
             check_after_published_revision_ms={:.3}",
            median(0),
            median(1),
            median(2)
        );
    }
}

// One simulated second of the live delay cache from a check-specific congestion state: every
// vehicle lane changes, as in a busy city's per-second update.
fn queued_check_live_revision(core: &mut SimCore, index: usize) {
    for lane in &mut core.transit_network.lane_system.lanes {
        lane.live_frontage_delay_s = 1.0 + (index % 17) as f32;
    }
    core.agents
        .update_frontage_delay_cache(&mut core.transit_network, &core.region_graph, 1.0);
}

// The start's check of a queued factory's permit, cycling over `factories`.
fn queued_permit_check(
    core: &SimCore,
    factories: &[DemandSpawnAction],
    permits: &[crate::simulation::economy::demand::ConstructionPermit],
    index: usize,
) -> Result<(), crate::simulation::economy::demand::StartRefusal> {
    let index = index % factories.len();
    core.demand.check_construction_permit(
        ZoneType::Industrial,
        &factories[index],
        crate::simulation::economy::demand::SpawnPermit::Granted(permits[index]),
        &core.allocator,
        // The fixture's land is parcels (`PARCEL-12`, round p12-P1-3): the start reads the book,
        // as the game's start does.
        Some(&core.parcels),
        &core.region_graph,
        &core.transit_network,
    )
}

#[test]
#[ignore = "short PERF-01 locality acceptance; setup and planning slot timed separately"]
fn perf_contract_queued_locality() {
    use std::hint::black_box;
    use std::time::Instant;

    // One fixed batch per tier: the former ~1 ms batch was dominated by timing noise.
    const WARM_CHECKS: usize = 131_072;
    let construction_epochs = crate::debug::work::Work::ConstructionEpochs as usize;
    let census_buildings = crate::debug::work::Work::CensusBuildings as usize;
    let mut results = Vec::new();

    for background in [16_384, 131_072] {
        let setup = Instant::now();
        let (mut core, homes, factories) = construction_execution_fixture();
        execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
        execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 2);
        let background_home = core.allocator.buildings[0].clone();
        core.allocator
            .buildings
            .resize(background + 2, background_home);
        let setup_ms = setup.elapsed().as_secs_f64() * 1_000.0;

        // The planning slot: one census and one epoch prove the permit.
        let cold = Instant::now();
        let permits: Vec<_> = factories
            .iter()
            .map(|factory| {
                black_box(core.permit_for_test(factory, ZoneType::Industrial, 1, 2))
                    .expect("each factory alone has the workers it needs")
            })
            .collect();
        let cold_ms = cold.elapsed().as_secs_f64() * 1_000.0 / factories.len() as f64;

        let revision = core.transit_network.frontage_delay_revision;
        queued_check_live_revision(&mut core, 0);
        core.transit_network.publish_frontage_prices();
        assert_ne!(
            core.transit_network.frontage_delay_revision, revision,
            "the locality check must exercise a published frontage revision"
        );
        let published = Instant::now();
        assert!(black_box(queued_permit_check(&core, &factories, &permits, 0)).is_ok());
        let published_ms = published.elapsed().as_secs_f64() * 1_000.0;

        for index in 0..1_024 {
            queued_check_live_revision(&mut core, index);
            assert!(black_box(queued_permit_check(&core, &factories, &permits, index)).is_ok());
        }
        let before = crate::debug::work::snapshot();
        let mut warm = std::time::Duration::ZERO;
        for index in 0..WARM_CHECKS {
            queued_check_live_revision(&mut core, index);
            let started = Instant::now();
            let result = black_box(queued_permit_check(&core, &factories, &permits, index));
            warm += started.elapsed();
            assert!(result.is_ok());
        }
        let warm_batch_ms = warm.as_secs_f64() * 1_000.0;
        let after = crate::debug::work::snapshot();
        assert_eq!(
            after[construction_epochs], before[construction_epochs],
            "warm queued checks opened a construction epoch"
        );
        assert_eq!(
            after[census_buildings], before[census_buildings],
            "warm queued checks counted census rows"
        );
        results.push(serde_json::json!({
            "background": background,
            "setup_ms": setup_ms,
            "cold_ms": cold_ms,
            "published_revision_ms": published_ms,
            "warm_checks": WARM_CHECKS,
            "warm_batch_ms": warm_batch_ms,
            "warm_check_ms": warm_batch_ms / WARM_CHECKS as f64,
        }));
    }

    let small = results[0]["warm_batch_ms"].as_f64().unwrap();
    let large = results[1]["warm_batch_ms"].as_f64().unwrap();
    eprintln!(
        "PERF_LOCALITY {}",
        serde_json::json!({ "kind": "queued", "results": results })
    );
    assert!(
        large <= small * 1.2,
        "warm queued locality exceeded PERF-01 bound: 16k={small:.3} ms, 131k={large:.3} ms"
    );
}

// Planning slots price published frontage delays only: per-second congestion leaves a queued
// factory's permit unchanged until the operational hour publishes it (`SIM-02-I`).
#[test]
fn live_frontage_delay_reaches_queued_checks_only_when_published() {
    let (mut core, homes, factories) = construction_execution_fixture();
    execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
    execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 2);
    let permit =
        |core: &mut SimCore| core.permit_for_test(&factories[0], ZoneType::Industrial, 1, 2);
    assert!(permit(&mut core).is_some());
    let revision = core.transit_network.frontage_delay_revision;
    // Per-second congestion anywhere, including the project's own frontage, leaves every
    // price-keyed cache and the permit unchanged until the operational hour publishes it.
    for lane in &mut core.transit_network.lane_system.lanes {
        lane.live_frontage_delay_s = 1_000_000.0;
    }
    core.agents
        .update_frontage_delay_cache(&mut core.transit_network, &core.region_graph, 1.0);
    assert_eq!(core.transit_network.frontage_delay_revision, revision);
    assert!(permit(&mut core).is_some());
    core.transit_network.publish_frontage_prices();
    assert_ne!(core.transit_network.frontage_delay_revision, revision);
    assert!(
        permit(&mut core).is_none(),
        "the market cannot fund the operation at the published delay"
    );
    // Publishing unchanged prices is not a revision.
    let revision = core.transit_network.frontage_delay_revision;
    core.transit_network.publish_frontage_prices();
    assert_eq!(core.transit_network.frontage_delay_revision, revision);
}

// Each planning slot reprices a queued factory's freight before its start can spend owner
// money: no permit at a price the market cannot fund, and the permitted door's carrier quote
// is the one live hiring and dispatch pay (`SIM-02-I`).
#[test]
fn queued_business_reprices_freight_before_owner_funding() {
    let (mut core, homes, factories) = construction_execution_fixture();
    execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
    execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 2);
    let action = &factories[0];
    let permit = |core: &mut SimCore| core.permit_for_test(action, ZoneType::Industrial, 1, 2);
    assert!(permit(&mut core).is_some());
    let before = core.allocator.buildings.len();
    for lane in &mut core.transit_network.lane_system.lanes {
        lane.frontage_delay_penalty_s = 1_000_000.0;
    }
    core.transit_network.frontage_delay_revision += 1;
    assert!(permit(&mut core).is_none());
    execute_test_construction(&mut core, action, ZoneType::Industrial, 3);
    assert_eq!(core.allocator.buildings.len(), before);
    assert!(
        core.allocator
            .buildings
            .iter()
            .all(|b| b.operating_budget == 0.0)
    );
    for lane in &mut core.transit_network.lane_system.lanes {
        lane.frontage_delay_penalty_s = 0.0;
    }
    core.transit_network.frontage_delay_revision += 1;
    // the street the factory's free parcel fronts
    let edge = core
        .allocator
        .demand_site_entrance(
            action.parcel_id,
            &action.asset_id,
            Some(&core.parcels),
            &core.region_graph,
            &core.transit_network.lane_system,
        )
        .unwrap()
        .edge_idx;
    core.region_graph.edge_mut(edge).allowed_types = TransitFlags::FOOT;
    core.region_graph.edge_mut(edge).sidewalks =
        crate::simulation::network::graph::SidewalkSides::NONE;
    assert!(
        permit(&mut core).is_none(),
        "a gateway elsewhere cannot supply an entrance without vehicle access"
    );
    core.region_graph.edge_mut(edge).allowed_types = TransitFlags::FOOT | TransitFlags::CAR;
    core.region_graph.edge_mut(edge).sidewalks =
        crate::simulation::network::graph::SidewalkSides::BOTH;
    let entrance = core
        .allocator
        .demand_site_entrance(
            action.parcel_id,
            &action.asset_id,
            Some(&core.parcels),
            &core.region_graph,
            &core.transit_network.lane_system,
        )
        .unwrap();
    let borders = [0]; // add_test_border_road marks its first endpoint as the gateway.
    let quote = core
        .logistics
        .site_carrier_quote(
            &entrance,
            None,
            &core.transit_network,
            &core.region_graph,
            &borders,
            core.demand.runtime_tuning(),
        )
        .unwrap();
    execute_test_construction(&mut core, action, ZoneType::Industrial, 4);
    assert_eq!(core.allocator.buildings.len(), before + 1);
    let placed = &core.allocator.entrances[before];
    assert_eq!(entrance.door_pos, placed.door_pos);
    assert_eq!(entrance.car_lane_fwd, placed.car_lane_fwd);
    assert_eq!(entrance.car_lane_bkw, placed.car_lane_bkw);
    let mut quotes = vec![None; core.allocator.buildings.len()];
    core.logistics.write_border_carrier_quotes(
        &core.allocator,
        &core.transit_network,
        &core.region_graph,
        &borders,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
        &mut quotes,
    );
    assert_eq!(
        quotes[before],
        Some(quote),
        "the proposed price must equal live hiring/dispatch"
    );
}

// A queued factory's permit stands for its planning slot's hour; the next slot proves it again
// on the city without the bulldozed home that backed it (`SIM-02-I`).
#[test]
fn construction_execution_revalidates_after_a_supporting_home_is_bulldozed() {
    let (mut core, homes, factories) = construction_execution_fixture();
    // The elders leave one place in the home that stays: two workers at most, below a shift's
    // four (`ECON-44`).
    admit_unhoused_elders(&mut core, 5);
    execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 1);
    execute_test_construction(&mut core, &homes[1], ZoneType::Residential, 2);
    core.pending_demand_spawns
        .push_back(crate::simulation::economy::city_books::PendingDemandSpawnAction {
            id: 0,
            due_minute: 3,
            zone_type: ZoneType::Industrial,
            action: factories[0].clone(),
            planned_day_index: 1,
            planned_minute_of_day: 0,
            permit: Default::default(),
            counted: false,
        });
    core.prove_construction_permits_for_test(1, 2);
    assert!(core.pending_demand_spawns[0].permit.granted().is_some());
    assert!(core.allocator.remove_building_for_bulldoze(
        0,
        &mut core.agents,
        &mut core.households,
        &mut core.logistics,
        &mut core.treasury.balance,
        core.time.day_index,
    ));
    // the frame adopts before each minute event (rule of access, `docs/parcels.md` 19.2)
    core.adopt_book_and_seal_take();
    core.prove_construction_permits_for_test(1, 2);
    assert!(core.pending_demand_spawns[0].permit.granted().is_none());
    assert_eq!(core.execute_pending_demand_spawns_for_minute(1, 3), 1);
    assert_eq!(core.allocator.buildings.len(), 1);
    assert_eq!(core.allocator.buildings[0].zone_type, ZoneType::Residential);
    execute_test_construction(&mut core, &homes[0], ZoneType::Residential, 4);
    execute_test_construction(&mut core, &factories[0], ZoneType::Industrial, 5);
    assert_eq!(
        core.allocator.buildings.len(),
        3,
        "replacement housing restores the independent opportunity"
    );
}

#[test]
fn pedestrian_lane_surface_height_matches_lane_semantics() {
    let sidewalk = Lane {
        edge_id: 7,
        lane_idx: 100,
        lane_type: LaneType::Foot,
        walk_level: Level::Raised,
        ..Lane::default()
    };
    assert_eq!(
        pedestrian_lane_surface_height(&sidewalk, 4.0),
        4.0 + CURB_STEP_HEIGHT_M
    );

    let crosswalk = Lane {
        edge_id: usize::MAX,
        lane_type: LaneType::Foot,
        ..Lane::default()
    };
    assert_eq!(pedestrian_lane_surface_height(&crosswalk, 4.0), 4.0);

    let footpath = Lane {
        edge_id: 7,
        lane_idx: 0,
        lane_type: LaneType::Foot,
        ..Lane::default()
    };
    assert_eq!(pedestrian_lane_surface_height(&footpath, 4.0), 4.0);
}
fn lane_change_snapshot_fixture(direction: f32) -> SimCore {
    use crate::simulation::network::lanes::{Lane, LaneType};
    let mut core = test_core();
    let length = Vector3::new(80.0, 8.0, 0.0).length();
    for lateral in [0.0, 3.5] {
        core.transit_network.lane_system.lanes.push(Lane {
            geometry: vec![
                Vector3::new(0.0, 0.0, direction * lateral),
                Vector3::new(direction * 80.0, 8.0, direction * lateral),
            ],
            length,
            cum_dist: vec![0.0, length],
            lane_type: LaneType::Vehicle,
            edge_id: 0,
            is_fwd: direction > 0.0,
            ..Default::default()
        });
    }
    core
}

#[test]
fn car_snapshot_keeps_lane_change_curve_in_both_directions() {
    use crate::simulation::economy::agents::{MODE_CAR, TRANSIT_NETWORK};

    for direction in [-1.0, 1.0] {
        let mut core = lane_change_snapshot_fixture(direction);
        let length = core.transit_network.lane_system.lanes[0].length;
        let id = core.agents.spawn_housed_agent(0, 0.0, 0.0);
        core.agents.transit[id] = TRANSIT_NETWORK;
        core.agents.transit_mode[id] = MODE_CAR;
        core.agents.current_lane_id[id] = 1;
        core.agents.lane_change_from_lane_id[id] = 0;
        core.agents.lane_change_start_d[id] = length * 0.125;
        core.agents.lane_change_length_m[id] = length * 0.5;
        for (fraction, lateral) in [(0.125, 0.0), (0.375, 1.75), (0.625, 3.5)] {
            core.agents.lane_distance[id] = length * fraction;
            let snapshot = core.build_snapshot();
            let (&key, pose) = snapshot.car_transforms.iter().next().unwrap();
            assert_eq!(pose.len(), 12);
            assert!((pose[3] - direction * 80.0 * fraction).abs() < 0.001);
            assert!((pose[7] - 8.0 * fraction - 0.02).abs() < 0.001);
            assert!((pose[11] - direction * lateral).abs() < 0.001);
            assert_eq!(snapshot.car_ground_flags[&key], [0]);
            if lateral == 1.75 {
                assert!(
                    pose[10] * direction < -0.01,
                    "car must turn into the lane change"
                );
            }
        }
        // A remapped/unrelated source lane must not bend a car away from its current road.
        core.transit_network.lane_system.lanes[0].edge_id = 1;
        core.agents.lane_distance[id] = length * 0.375;
        let snapshot = core.build_snapshot();
        let pose = snapshot.car_transforms.values().next().unwrap();
        assert!((pose[11] - direction * 3.5).abs() < 0.001);
    }
}

#[test]
fn culled_snapshot_matches_full_pose_through_lane_changes() {
    use crate::simulation::economy::agents::{MODE_CAR, TRANSIT_NETWORK};

    // Key, transform bits, render ids and ground flags of one car bucket.
    type CarBucket = (u8, Vec<u32>, Vec<i64>, Vec<u8>);

    // Car instances by bucket, as bits, ignoring empty recycled buckets.
    fn cars(snapshot: &RenderSnapshot) -> Vec<CarBucket> {
        let mut out: Vec<_> = snapshot
            .car_transforms
            .iter()
            .filter(|(_, transforms)| !transforms.is_empty())
            .map(|(&key, transforms)| {
                (
                    key,
                    transforms.iter().map(|v| v.to_bits()).collect(),
                    snapshot.car_render_ids[&key].clone(),
                    snapshot.car_ground_flags[&key].clone(),
                )
            })
            .collect();
        out.sort_by_key(|bucket| bucket.0);
        out
    }

    for direction in [-1.0_f32, 1.0] {
        let mut core = lane_change_snapshot_fixture(direction);
        let length = core.transit_network.lane_system.lanes[0].length;
        // Cars before, inside and after their lane-change blend, both ways between the lanes.
        for k in 0..240 {
            let id = core.agents.spawn_housed_agent(0, 0.0, 0.0);
            core.agents.transit[id] = TRANSIT_NETWORK;
            core.agents.transit_mode[id] = MODE_CAR;
            core.agents.current_lane_id[id] = k % 2;
            core.agents.lane_change_from_lane_id[id] = (1 - k % 2) as u32;
            core.agents.lane_change_start_d[id] = length * (k % 7) as f32 / 10.0;
            core.agents.lane_change_length_m[id] = length * 0.3;
            core.agents.lane_distance[id] = length * k as f32 / 240.0;
        }
        let mut culled = RenderSnapshot::default();
        let mut full = RenderSnapshot::default();
        let mut instances = 0;
        // Camera edges every 2.5 m along the road and across and beyond both lanes.
        for step in 0..34 {
            let x = direction * step as f32 * 2.5;
            for z in [-1.5, -0.5, 0.3, 1.75, 2.9, 3.6, 4.6] {
                let z = direction * z;
                for camera in [
                    (
                        x.min(x + direction * 30.0),
                        x.max(x + direction * 30.0),
                        -10.0,
                        z,
                    ),
                    (
                        x.min(x + direction * 30.0),
                        x.max(x + direction * 30.0),
                        z,
                        10.0,
                    ),
                    (-100.0, x, z.min(0.0), z.max(0.0)),
                ] {
                    core.camera_aabb = camera;
                    core.agent_instances_both_ways(&mut culled, &mut full);
                    assert_eq!(cars(&culled), cars(&full), "camera {camera:?}");
                    instances += culled.car_render_ids.values().map(Vec::len).sum::<usize>();
                }
            }
        }
        assert!(instances > 0);
    }
}

#[test]
fn draw_distances_cut_agents_beyond_their_reach_and_match_the_full_pose() {
    use crate::config::{AGENT_CULL_PADDING_M, CAR_DRAW_DISTANCE_M, WALKER_DRAW_DISTANCE_M};
    use crate::simulation::economy::agents::{MODE_CAR, MODE_WALK, TRANSIT_NETWORK};

    // Every bucket of both kinds as bits, ignoring empty recycled buckets.
    fn instances(snapshot: &RenderSnapshot) -> Vec<(bool, u8, Vec<u32>)> {
        let mut out: Vec<_> = [
            (false, &snapshot.pedestrian_transforms),
            (true, &snapshot.car_transforms),
        ]
        .into_iter()
        .flat_map(|(car, buckets)| {
            buckets
                .iter()
                .filter(|(_, buffer)| !buffer.is_empty())
                .map(move |(&key, buffer)| (car, key, buffer.iter().map(|v| v.to_bits()).collect()))
        })
        .collect();
        out.sort();
        out
    }

    let mut core = lane_change_snapshot_fixture(1.0);
    let length = core.transit_network.lane_system.lanes[0].length;
    // Walkers and cars along both lanes (an 8 m climb), and off-lane ones at stored positions.
    let mut counts = [0_u32; 2];
    for k in 0..160 {
        let id = core.agents.spawn_housed_agent(0, k as f32 * 0.5, 12.0);
        let car = k % 2 == 1;
        core.agents.transit[id] = TRANSIT_NETWORK;
        core.agents.transit_mode[id] = if car { MODE_CAR } else { MODE_WALK };
        core.agents.lane_change_from_lane_id[id] = u32::MAX;
        if k % 5 == 4 {
            core.agents.current_lane_id[id] = usize::MAX;
        } else {
            core.agents.current_lane_id[id] = (k / 2) % 2;
            core.agents.lane_distance[id] = length * k as f32 / 160.0;
        }
        counts[usize::from(car)] += 1;
    }
    let mut culled = RenderSnapshot::default();
    let mut full = RenderSnapshot::default();
    // The camera at each kind's reach from the agents' span, behind them (-x), level and above.
    let mut partial = [0; 2];
    for (kind, reach) in [
        WALKER_DRAW_DISTANCE_M + AGENT_CULL_PADDING_M,
        CAR_DRAW_DISTANCE_M + AGENT_CULL_PADDING_M,
    ]
    .into_iter()
    .enumerate()
    {
        for step in -8..48 {
            for height in [0.0, 120.0] {
                let back = (reach * reach - height * height).sqrt();
                core.agent_draw_eye = Some(Vector3::new(step as f32 * 2.5 - back, height, 0.4));
                for camera in [(0.0, 0.0, 0.0, 0.0), (-10.0, 60.0, -20.0, 20.0)] {
                    core.camera_aabb = camera;
                    core.agent_instances_both_ways(&mut culled, &mut full);
                    assert_eq!(
                        instances(&culled),
                        instances(&full),
                        "eye {:?} camera {camera:?}",
                        core.agent_draw_eye
                    );
                }
                // With the last (rectangle) camera; then "show all": drawn and cut add up.
                core.camera_aabb = (0.0, 0.0, 0.0, 0.0);
                core.agent_instances_both_ways(&mut culled, &mut full);
                let drawn = [
                    culled
                        .pedestrian_transforms
                        .values()
                        .map(Vec::len)
                        .sum::<usize>()
                        / 16,
                    culled.car_render_ids.values().map(Vec::len).sum::<usize>(),
                ];
                for k in 0..2 {
                    assert_eq!(drawn[k] as u32 + culled.agent_draw_cut[k], counts[k]);
                }
                if drawn[kind] > 0 && culled.agent_draw_cut[kind] > 0 {
                    partial[kind] += 1;
                }
            }
        }
    }
    assert!(
        partial.iter().all(|&eyes| eyes > 10),
        "reach not swept: {partial:?}"
    );
    // Without an eye nothing is cut.
    core.agent_draw_eye = None;
    core.agent_instances_both_ways(&mut culled, &mut full);
    assert_eq!(culled.agent_draw_cut, [0, 0]);
    assert_eq!(instances(&culled), instances(&full));
}

#[test]
#[ignore = "unprofiled lane-change snapshot measurement; run alone with --release --ignored --nocapture"]
fn lane_change_snapshot_benchmark() {
    use crate::simulation::economy::agents::{MODE_CAR, TRANSIT_NETWORK};

    for count in [100, 1_000, 10_000] {
        let mut core = lane_change_snapshot_fixture(1.0);
        let length = core.transit_network.lane_system.lanes[0].length;
        for _ in 0..count {
            let id = core.agents.spawn_housed_agent(0, 0.0, 0.0);
            core.agents.transit[id] = TRANSIT_NETWORK;
            core.agents.transit_mode[id] = MODE_CAR;
            core.agents.current_lane_id[id] = 1;
            core.agents.lane_distance[id] = length * 0.375;
            core.agents.lane_change_start_d[id] = length * 0.125;
            core.agents.lane_change_length_m[id] = length * 0.5;
        }
        for active in [false, true] {
            core.agents
                .lane_change_from_lane_id
                .fill(if active { 0 } else { u32::MAX });
            let mut snapshot = core.build_snapshot();
            for _ in 0..10 {
                snapshot = core.build_snapshot_reusing(snapshot);
            }
            let mut samples = Vec::with_capacity(100);
            for _ in 0..100 {
                let start = std::time::Instant::now();
                snapshot = std::hint::black_box(core.build_snapshot_reusing(snapshot));
                samples.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            samples.sort_by(f64::total_cmp);
            eprintln!(
                "lane_change_snapshot: cars={count} active={active} p50_ms={:.4} p90_ms={:.4}",
                samples[50], samples[90]
            );
        }
    }
}

// On parcels since round LC (`PARCEL-12`): the two-road fixture, the groceries' land on both
// sides of its cross road, and the replacement run as the game runs it (the driver's queue
// applies it with the book; the direct execution reads none and refuses a change on a
// generated plot, `docs/parcels.md` 21.12).
#[test]
fn queued_buyers_and_supplier_replacement_survive_reload_at_every_step() {
    use crate::simulation::economy::agents::HouseholdAgeComposition;
    use crate::simulation::economy::definitions::load_runtime_economy_tuning;
    use crate::simulation::economy::demand::{DemandLevelChangeAction, demand_building_action_key};

    let mut outcomes = Vec::new();
    for reload in [false, true] {
        let (mut core, homes, factories) = construction_execution_two_road_fixture();
        core.transit_network
            .rebuild_cch_and_check(&core.region_graph);
        // The live processor gains a level-2 tier, so its replacement must revalidate the
        // queued groceries that buy its packaged food.
        let mut manifest = core
            .allocator
            .registry
            .get(&factories[0].asset_id)
            .unwrap()
            .manifest
            .clone();
        manifest.asset_set = Some("execution_processor".to_owned());
        core.allocator
            .registry
            .register("test", manifest.clone(), String::new());
        manifest.asset_id = "execution_factory_l2".to_owned();
        let tier = manifest.building.as_mut().unwrap();
        tier.level = 2;
        tier.worker_capacity = Some(8);
        core.allocator
            .registry
            .register("test", manifest, String::new());
        let target = "test:execution_factory_l2".to_owned();
        let shop =
            register_parcel_test_asset(&mut core.allocator, "execution_shop", ZoneType::Commercial);
        // The groceries' land: both sides of the cross road, between the two test roads' aprons.
        {
            use crate::simulation::parcels::frontage::LineValue;
            use crate::simulation::parcels::land_use::LandUse;
            use crate::simulation::zoning::profiles::ZoneDensity;
            let land_use = LandUse::of_zoning(ZoneType::Commercial, ZoneDensity::Low).unwrap();
            let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
            for x in [TEST_CROSS_ROAD_X - 20.0, TEST_CROSS_ROAD_X + 20.0] {
                let written = core.zone_stretch(
                    [mm(x), mm(30.0)],
                    [mm(x), mm(130.0)],
                    LineValue::Land(land_use),
                );
                assert!(matches!(written, Some(Ok(n)) if n > 0), "shop run: {written:?}");
            }
        }
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        let shops: Vec<_> = test_free_land(&core, ZoneType::Commercial, &shop)
            .into_iter()
            .map(|parcel_id| DemandSpawnAction {
                parcel_id,
                asset_id: shop.clone(),
            })
            .take(3)
            .collect();
        assert_eq!(shops.len(), 3);
        for (index, home) in homes.iter().take(4).enumerate() {
            execute_test_construction(&mut core, home, ZoneType::Residential, index as u16 + 1);
        }
        execute_test_construction(&mut core, &factories[0], ZoneType::Industrial, 5);
        let supplier = core.allocator.buildings.len() - 1;
        for building in &mut core.allocator.buildings {
            building.construction_complete_slot = 0;
        }
        core.allocator.buildings[supplier].worker_count = 4;
        core.allocator.buildings[supplier].operating_budget = 1_000_000.0;
        let catalog = load_runtime_economy_catalog().unwrap();
        let tuning = load_runtime_economy_tuning().unwrap();
        for home in 0..4 {
            for _ in 0..3 {
                let household = core.households.admit_immigrant_household(
                    &catalog,
                    &tuning,
                    home,
                    2,
                    HouseholdAgeComposition {
                        adult_count: 2,
                        ..Default::default()
                    },
                );
                let family = &mut core.households.households[household];
                family.budget = 10_000.0;
                family.gross_daily_wages = 600.0;
                family.employed_adults = 1;
                family.shopping_has_car = true;
                core.allocator.buildings[home].occupancy += 1;
            }
        }
        // The fields set above change the vacancies the spawns indexed; the level change queue
        // keeps a current index.
        core.allocator.rebuild_zone_index();
        for (index, action) in shops.iter().enumerate() {
            core.pending_demand_spawns
                .push_back(crate::simulation::economy::city_books::PendingDemandSpawnAction {
                    id: 0,
                    due_minute: 8 + index as u64,
                    zone_type: ZoneType::Commercial,
                    action: action.clone(),
                    planned_day_index: 1,
                    planned_minute_of_day: 0,
                    permit: Default::default(),
                    counted: false,
                });
        }
        core.refresh_demand_construction_queue(1, 6);
        let mut sequence = Vec::new();
        for minute in 7..=10 {
            core.time.day_index = 1;
            core.time.minute_of_day = minute - 1;
            if reload {
                // Loading keeps every queued permit and rebuilds the supplier books cold from
                // persisted buildings, zoning and the queue.
                let path = temp_save_path("queued_supplier_replacement");
                core.save_game_internal(path.to_str().unwrap(), None)
                    .unwrap();
                let mut loaded = test_core();
                loaded.allocator.registry = core.allocator.registry.clone();
                loaded.load_game_internal(path.to_str().unwrap()).unwrap();
                std::fs::remove_file(path).unwrap();
                core = loaded;
            }
            // Minute 7 is a planning slot: it proves the queued groceries' permits and runs the
            // processor's replacement in the same epoch. Later minutes start on those permits.
            let mut proofs = Vec::new();
            if minute == 7 {
                let mut plan = DemandBuildingActionPlan::default();
                plan.industrial.upgrades.push(DemandLevelChangeAction {
                    building: demand_building_action_key(&core.allocator.buildings[supplier]),
                    target_asset_id: target.clone(),
                });
                // A business plan's probe of the last grocery's free land keeps its door
                // (`PERF-38`), as the hour's plans do before the actions slot.
                core.demand.keep_free_land_door_for_test(
                    shops[2].parcel_id,
                    &shop,
                    &core.allocator,
                    &core.parcels,
                    &core.transit_network,
                    &core.region_graph,
                );
                // Loading warms the free lots' doors as well (`PERF-45`), so a reloaded city keeps
                // more of them than the one probed here.
                let kept = core.demand.kept_free_land_doors_for_test();
                assert!(kept >= 1 && (reload || kept == 1), "reload={reload}: {kept}");
                proofs = core.run_planning_slot_actions_for_test(&plan, 1, minute);
                assert_eq!(
                    core.allocator.buildings[supplier].asset_id, target,
                    "reload={reload}"
                );
                // The replacement's proof reads the book as the hour's plans do, so the kept
                // doors stand; a proof without the book drops every free parcel's door.
                assert_eq!(
                    core.demand.kept_free_land_doors_for_test(),
                    kept,
                    "reload={reload}"
                );
                let first = proofs[0]
                    .as_ref()
                    .expect("the slot's epoch proves the queued grocery");
                assert!(
                    first
                        .2
                        .iter()
                        .any(|&(_, source, ..)| source == Some(supplier)),
                    "the queued grocery's packaged food comes from the processor it replaces"
                );
            } else {
                assert_eq!(core.execute_pending_demand_spawns_for_minute(1, minute), 1);
            }
            let permits: Vec<_> = core
                .pending_demand_spawns
                .iter()
                .map(|pending| pending.permit.granted())
                .collect();
            if minute == 7 {
                // Each queued grocery the slot proved has its permit; the town funds one.
                assert!(
                    permits
                        .iter()
                        .zip(&proofs)
                        .all(|(permit, proof)| permit.is_some() == proof.is_some()),
                    "reload={reload}"
                );
            }
            sequence.push((
                core.allocator
                    .buildings
                    .iter()
                    .map(|building| {
                        (
                            building.parcel_id,
                            building.asset_id.clone(),
                            building.operating_budget.to_bits(),
                            building.construction_complete_slot,
                            building.worker_count,
                        )
                    })
                    .collect::<Vec<_>>(),
                core.treasury.balance.to_bits(),
                proofs,
                permits,
            ));
        }
        assert!(
            core.allocator
                .buildings
                .iter()
                .any(|building| building.zone_type == ZoneType::Commercial)
        );
        outcomes.push(sequence);
    }
    assert_eq!(
        outcomes[0], outcomes[1],
        "reload must preserve each replacement, placement and queued permit"
    );
}

// `BUILD-08`: an asset that keeps its id but changes its lot takes a saved building of the old lot
// through the missing-asset path. The building loads broken and the day's cleanup clears it,
// freeing its lot. A building whose asset's lot is unchanged loads whole and stays.
#[test]
fn a_saved_building_whose_asset_changed_its_lot_is_cleared_by_the_days_cleanup() {
    // on parcels since round p12-P1-3 (`PARCEL-12`): the test assets have a structure box, so
    // their recipe makes their plots; the grown asset's need outgrows its built parcel
    use super::street_scene::{add_street, blank_world, free_parcel_at, place_kind_at};
    use crate::simulation::core::scheduler::SLOTS_PER_DAY;
    use godot::prelude::Vector2;

    let mut core = blank_world(|_| {});
    add_street(
        &mut core,
        &[Vector2::new(-150.0, 0.0), Vector2::new(150.0, 0.0)],
    )
    .unwrap();
    let street = (0..core.region_graph.edge_count())
        .find(|&edge| !core.region_graph.edge(edge).deleted)
        .expect("the street");
    let grown = register_parcel_test_asset(&mut core.allocator, "lot_grows", ZoneType::Residential);
    let kept = register_parcel_test_asset(&mut core.allocator, "lot_kept", ZoneType::Residential);
    for (asset, along_m) in [(&grown, -40.0), (&kept, 40.0)] {
        place_kind_at(&mut core, asset, street, along_m, -1.0, None).expect("a built parcel");
    }
    let at = |core: &SimCore, asset: &str| {
        core.allocator
            .buildings
            .iter()
            .find(|building| building.asset_id == asset)
            .map(|building| Vector2::new(building.center_x, building.center_y))
    };
    let grown_lot = at(&core, &grown).unwrap();
    let path = std::env::temp_dir().join(format!("metrum-build-08-{}.sqlite", std::process::id()));
    core.save_game_settled(path.to_str().unwrap(), None).unwrap();

    // The pack's asset keeps its id and its structure grows wider than its built parcel (the
    // station's stroke, a metre wider than the old need): its recipe rectangle leaves it.
    let mut manifest = core.allocator.registry.get(&grown).unwrap().manifest.clone();
    manifest.building.as_mut().unwrap().lot_depth_cells += 1;
    manifest.mesh_parts[0].imported_bounds = Some([[-15.0, 0.0, -7.5], [15.0, 6.0, 0.5]]);
    core.allocator
        .registry
        .register("test", manifest, String::new());
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    let broken = |core: &SimCore, asset: &str| {
        core.allocator
            .buildings
            .iter()
            .find(|building| building.asset_id == asset)
            .map(|building| building.broken)
    };
    assert_eq!(broken(&core, &grown), Some(true), "loads as a missing asset");
    assert_eq!(broken(&core, &kept), Some(false));

    // Every building's daily phase falls within a day.
    core.run_slots_through_for_test(core.time.absolute_slot() + SLOTS_PER_DAY);
    assert_eq!(at(&core, &grown), None, "the day's cleanup clears it");
    assert!(at(&core, &kept).is_some(), "an unchanged lot keeps its building");
    assert!(
        free_parcel_at(&mut core, grown_lot).is_some(),
        "its land is free land again"
    );
}

// The forest floor's revision over a square (`VEG-64`) moves when a terrain patch it touches is
// bumped, as a road, pad or grading edit bumps it, and not for a patch it does not touch.
#[test]
fn floor_revision_follows_the_patches_under_it() {
    let mut core = test_core();
    core.refresh_frame_queries();
    let (min_x, min_z, max_x, max_z) = core
        .heightmap
        .render_patch_world_bounds(0, 0)
        .expect("patch (0, 0) exists");
    // Well inside patch (0, 0), clear of its neighbours' shared edges.
    let inset = (max_x - min_x) * 0.25;
    let min = godot::prelude::Vector2::new(min_x + inset, min_z + inset);
    let max = godot::prelude::Vector2::new(max_x - inset, max_z - inset);
    let before = core.frame_queries().floor_revision(min, max);

    core.bump_terrain_payload_patch_generations(&[(2, 2)]);
    core.refresh_frame_queries();
    assert_eq!(
        core.frame_queries().floor_revision(min, max),
        before,
        "a patch away"
    );

    core.bump_terrain_payload_patch_generations(&[(0, 0)]);
    core.refresh_frame_queries();
    assert_ne!(
        core.frame_queries().floor_revision(min, max),
        before,
        "the patch under it"
    );
}

// A water fill edit replaces the water whole (`VEG-64`): each replacement moves the floor
// revision over the water and the epoch the floor polls, never back to an earlier value.
#[test]
fn floor_revision_follows_water_replacements() {
    let mut core = test_core();
    core.refresh_frame_queries();
    let (min_x, min_z, max_x, max_z) = core
        .heightmap
        .render_patch_world_bounds(0, 0)
        .expect("patch (0, 0) exists");
    let min = godot::prelude::Vector2::new(min_x, min_z);
    let max = godot::prelude::Vector2::new(max_x, max_z);
    let read = |core: &SimCore| {
        let queries = core.frame_queries();
        (queries.floor_revision(min, max), queries.land_cover_epoch)
    };
    let mut seen = vec![read(&core)];
    for _ in 0..3 {
        core.rebuild_authored_water_preview_internal()
            .expect("the water rebuilds");
        core.refresh_frame_queries();
        let now = read(&core);
        assert!(
            seen.iter().all(|s| s.0 != now.0),
            "floor revision repeated: {seen:?} {now:?}"
        );
        assert!(
            seen.iter().all(|s| s.1 != now.1),
            "epoch repeated: {seen:?} {now:?}"
        );
        seen.push(now);
    }
}
