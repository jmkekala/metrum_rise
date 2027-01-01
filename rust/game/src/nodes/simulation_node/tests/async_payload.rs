// SPDX-License-Identifier: GPL-3.0-or-later

//! Async Payload regression tests for the simulation-node bridge.

use super::*;

// A request for the payload of patch (0, 0) at what `core` holds now.
fn water_request(core: &SimCore) -> PayloadRequest<(u64, u64)> {
    let generation = (core.watermap.render_generation(), core.cached_road_mesh_generation);
    PayloadRequest { at: (0, 0), id: 1, generation }
}

fn terrain_request(core: &SimCore, at: (usize, usize)) -> PayloadRequest<u64> {
    let generation = core.terrain_payload_generation_for_patch(at.0, at.1);
    PayloadRequest { at, id: 2, generation }
}

#[test]
fn payload_workers_release_rayon_when_simulation_core_is_busy() {
    use std::sync::mpsc;
    use std::time::Duration;

    let core = Arc::new(Mutex::new(test_core_with_flat_terrain(0.0)));
    let guard = core.lock().unwrap();
    let (terrain, water) = (terrain_request(&guard, (0, 0)), water_request(&guard));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let worker_core = Arc::clone(&core);
    pool.spawn(move || {
        let (built, ended) = build_sources::<TerrainPatchPayload>(&worker_core, vec![terrain]);
        let (water_built, water_ended) =
            build_sources::<WaterPatchPayload>(&worker_core, vec![water]);
        tx.send((built.len() + water_built.len(), ended, water_ended))
            .unwrap();
    });
    // Release the guard before asserting, so a regression cannot leave the test worker blocked.
    let result = rx.recv_timeout(Duration::from_secs(2));
    drop(guard);
    let (built, ended, water_ended) =
        result.expect("payload snapshots must yield the worker while SimCore is held");
    assert_eq!(built, 0);
    assert_eq!(ended, [(terrain, PayloadDeferral::Retry)]);
    assert_eq!(water_ended, [(water, PayloadDeferral::Retry)]);
    pool.install(|| {
        let (built, ended) = build_sources::<TerrainPatchPayload>(&core, vec![terrain]);
        assert!(ended.is_empty() && built.len() == 1);
        let (built, ended) = build_sources::<WaterPatchPayload>(&core, vec![water]);
        assert!(ended.is_empty() && built.len() == 1);
    });
}

#[test]
fn water_queries_wait_for_matching_surface_publication() {
    let mut core = test_core_with_flat_terrain(0.0);
    let request = water_request(&core);
    assert!(
        WaterPatchPayload::build(&mut core, request).is_ok(),
        "the matching empty-road generation should produce a water payload"
    );
    assert!(
        SimulationNode::water_patch_mesh_key_for_request(&core, 0, 0, 1).is_some(),
        "the matching empty-road generation should produce a water mesh input"
    );

    // Any pending roadbed work leaves the published surface behind the graph.
    core.transit_network.roadbed.mark_node_dirty(0);

    assert!(
        WaterPatchPayload::build(&mut core, request).is_err(),
        "water payload clipping must not combine the current graph with stale road surfaces"
    );
    assert!(
        SimulationNode::water_patch_mesh_key_for_request(&core, 0, 0, 1).is_none(),
        "water mesh clipping must wait for matching road surface publication"
    );
}

#[test]
fn blank_world_reset_publishes_empty_road_surface_for_water_payloads() {
    let mut core = test_core_with_flat_terrain(0.0);
    core.create_blank_world_internal(128.0, 128.0, 8.0, 0.0)
        .expect("the blank-world reset should succeed");

    assert!(
        core.transit_network.roadbed.is_current(),
        "the replacement empty network must be compiled before renderer refresh"
    );
    assert_eq!(
        core.cached_road_mesh_generation, core.road_tool_surface_generation,
        "the replacement empty network must publish the current render generation"
    );

    let request = water_request(&core);
    assert!(
        WaterPatchPayload::build(&mut core, request).is_ok(),
        "water payloads must remain available immediately after a blank-world reset"
    );
    assert!(
        SimulationNode::water_patch_mesh_key_for_request(&core, 0, 0, 1).is_some(),
        "water meshes must remain available immediately after a blank-world reset"
    );
}

#[test]
fn water_only_query_generation_change_keeps_published_surface_payloads_available() {
    let mut core = test_core_with_flat_terrain(0.0);
    let published_surface_generation = core.cached_road_mesh_generation;

    core.rebuild_authored_water_preview_internal()
        .expect("the authored-water rebuild should succeed");

    assert!(
        core.road_tool_surface_generation > published_surface_generation,
        "authored water must advance the road-tool query snapshot"
    );
    assert_eq!(
        core.cached_road_mesh_generation, published_surface_generation,
        "water-only changes must not relabel or rebuild unchanged road geometry"
    );

    let request = water_request(&core);
    assert!(
        WaterPatchPayload::build(&mut core, request).is_ok(),
        "water-only query changes must not invalidate matching road-clipped payloads"
    );
    assert!(
        SimulationNode::water_patch_mesh_key_for_request(&core, 0, 0, 1).is_some(),
        "water-only query changes must not invalidate matching road-clipped meshes"
    );
}

// T32 (a): a road across a flooded patch drops exactly the mesh cells its top triangles meet,
// the builder emits the rest, and the mesh key follows the patch's terrain payload generation.
#[test]
fn water_meshes_drop_the_cells_a_road_meets_keyed_by_the_patch_generation() {
    use crate::simulation::network::graph::RegionGraph;
    use crate::simulation::network::roadbed::fixtures::{connect, point};
    use crate::simulation::network::types::NodeType;

    let mut core = test_core_with_flat_terrain(0.0);
    core.create_blank_world_internal(128.0, 128.0, 8.0, 0.0)
        .expect("the blank-world reset should succeed");
    let (width, height) = (core.watermap.width, core.watermap.height);
    core.watermap
        .replace_baseline_depth_from_dense(&vec![1.0; width * height])
        .expect("the flood fills every sample");
    // A 7 m road along z = 0 across the 128 m world, centred on the origin: its top triangles lie
    // within the two middle rows of 8 m cells and reach into no other row.
    let mut graph = RegionGraph::new();
    let west = graph.add_node(point(-70.0, 0.0, false), NodeType::Junction);
    let east = graph.add_node(point(70.0, 0.0, false), NodeType::Junction);
    connect(&mut graph, west, east, 7.0, false);
    graph.rebuild_intersection_clips();
    core.region_graph = graph;
    core.transit_network.roadbed.clear();
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let cell_m = core.config.zone_cell_m;
    core.allocator.prepare_building_site_query_index(cell_m);

    let (key, patch) = SimulationNode::water_patch_mesh_key_for_request(&core, 0, 0, 1)
        .expect("the flooded patch has a mesh key");
    assert_eq!(key.cover_generation, core.terrain_payload_generation_for_patch(0, 0));
    let input = SimulationNode::water_patch_mesh_build_input(&core, key, patch);
    let rows: Vec<Vec<bool>> = input.dropped.chunks(16).map(<[bool]>::to_vec).collect();
    let expected: Vec<Vec<bool>> = (0..16).map(|row| vec![row == 7 || row == 8; 16]).collect();
    assert_eq!(rows, expected, "the road drops the two middle rows");
    let [mesh] = SimCore::build_water_patch_mesh_cache_entries(vec![input])
        .try_into()
        .expect("one water mesh");
    assert_eq!(mesh.stats.road_clipped_cells, 32);
    assert_eq!(mesh.stats.emitted_triangles, 448);
    assert!(
        mesh.vertices
            .iter()
            .all(|vertex| vertex.z.abs() >= 8.0),
        "only the outer rows are emitted"
    );

    core.bump_terrain_payload_patch_generations(&[(0, 0)]);
    let (bumped, _) = SimulationNode::water_patch_mesh_key_for_request(&core, 0, 0, 1)
        .expect("the flooded patch has a mesh key");
    assert_ne!(bumped, key, "a new patch generation misses the cached mesh");
}

#[test]
fn plain_terrain_payload_is_served_for_every_patch() {
    // TERRAIN-07-D item 4: every patch renders its plain payload and the graded tiles draw the
    // road's terrain over it. Refusing it left the road's patches uninstalled forever.
    let mut core = test_core_with_flat_terrain(0.0);
    let request = terrain_request(&core, (0, 0));
    assert!(TerrainPatchPayload::build(&mut core, request).is_ok());
    // Another generation than the patch's is no fault: it is asked for again.
    let stale = PayloadRequest { generation: request.generation + 1, ..request };
    assert!(
        TerrainPatchPayload::build(&mut core, stale)
            .is_err_and(|deferral| deferral == PayloadDeferral::Retry),
    );
}

#[test]
fn a_request_outside_the_world_is_refused_not_retried() {
    // TERRAIN-07-D round 4: a refusal by contract is reported apart from the transient retries,
    // so it is logged and not asked again every frame.
    let mut core = test_core_with_flat_terrain(0.0);
    let request = terrain_request(&core, (999, 999));
    assert!(
        TerrainPatchPayload::build(&mut core, request)
            .is_err_and(|deferral| deferral == PayloadDeferral::Refused("patch_outside_world")),
    );
}
