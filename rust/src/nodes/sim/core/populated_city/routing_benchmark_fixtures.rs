// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `routing_benchmark` that other test modules use too.

use crate::nodes::sim::core::populated_city::PopulatedCity;
use crate::nodes::sim::core::populated_city::frame_budget::preemption::RunQueueWaits;
use crate::nodes::sim::core::populated_city::frame_budget_fixtures::PREEMPTED_WAIT_MS;
use crate::simulation::pathing::cch::CchGraph;
use rayon::prelude::*;
use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

// Optional perf --control FIFO excludes fixture construction from sampled attribution.
// Only ignored manual benchmarks use it; ordinary test execution needs no external tools.
pub(super) fn profile_control(command: &str) {
    if let Ok(path) = std::env::var("METRUM_ECON_PERF_CONTROL") {
        let mut pipe = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        writeln!(pipe, "{command}").unwrap();
    }
}

// A 1 + 1 stroke from `start` to `end` in eight poses (`METRUM_DRAG_POSES`), each pose's end on
// the ground under its point; the last pose ends at `end` itself, so its commit is the stroke's.
pub(super) fn branch_poses(
    core: &crate::nodes::sim::core::state::SimCore,
    start: godot::prelude::Vector3,
    end: godot::prelude::Vector3,
) -> Vec<Vec<godot::prelude::Vector3>> {
    let count = crate::nodes::sim::core::tests::graded_stage_fixtures::drag_pose_count();
    (1..=count)
        .map(|step| {
            let mut point = if step == count {
                end
            } else {
                start.lerp(end, step as f32 / count as f32)
            };
            point.y = core.heightmap.sample_height_world(point.x, point.z);
            vec![start, point]
        })
        .collect()
}

// The tier's city and its `COMMIT_FIXTURE` record. Tier 0's street grid is built in the run. A
// populated tier loads this binary's snapshot from `METRUM_PERF_CACHE` (the perf contract's
// cache), generating and checking it first when there is none (`generated`, else `loaded`);
// `METRUM_COMMIT_CITIES=built` builds every city in the run instead, as before `ROAD-68-K22`.
pub(super) fn commit_city(residents: u32) -> (crate::nodes::sim::core::state::SimCore, serde_json::Value) {
    let built = || serde_json::json!({"residents": residents, "source": "built"});
    if residents == 0 {
        return (super::street_grid(super::side_m_for(1_300)).0, built());
    }
    match std::env::var("METRUM_COMMIT_CITIES").as_deref() {
        Ok("built") => return (PopulatedCity::build(residents).core, built()),
        Ok("saved") | Err(_) => {}
        Ok(other) => panic!("METRUM_COMMIT_CITIES must be saved or built, not {other}"),
    }
    let cache_dir = crate::nodes::sim::core::populated_city::contract_fixtures::cache_dir();
    let (prepared, key) = crate::nodes::sim::core::populated_city::snapshot_fixtures::ensure_commit_snapshot(residents, &cache_dir);
    let generation = prepared.generation;
    let load = Instant::now();
    let city = crate::nodes::sim::core::populated_city::snapshot_fixtures::load_commit_snapshot(residents, &cache_dir);
    let fixture = serde_json::json!({
        "residents": residents,
        "source": if generation.is_some() { "generated" } else { "loaded" },
        "key": key,
        "generation_s": generation.map(|value| value.as_secs_f64()),
        "load_s": load.elapsed().as_secs_f64(),
    });
    (city.core, fixture)
}

// The road payload's vertices over every chunk of the city's road mesh.
fn road_vertices(core: &crate::nodes::sim::core::state::SimCore) -> usize {
    core.cached_road_mesh_chunks
        .values()
        .map(|mesh| mesh.vertex_count())
        .sum()
}

// The tier's commits, stage by stage; returns the products that must not depend on where the
// city came from (`ROAD-68-K22`), and logs the untimed setup's phases as `COMMIT_SETUP`. After
// the commits a middle building is removed for the graded site stage when `remove_site` is set
// (not in the locality fixture, where the middle building is a background one).
pub(super) fn profile_commits(
    residents: u32,
    core: &mut crate::nodes::sim::core::state::SimCore,
    remove_site: bool,
) -> serde_json::Value {
    use crate::nodes::sim::core::frame::FRAME_DT_S;

    // Seconds since the previous lap, for the setup record.
    let mut lap = {
        let mut last = Instant::now();
        move || {
            let seconds = last.elapsed().as_secs_f64();
            last = Instant::now();
            seconds
        }
    };
    core.transit_network
        .rebuild_pathing_if_dirty(&mut core.region_graph);
    if core.time.speed_multiplier <= 0.0 {
        core.time.speed_multiplier = 1.0;
    }
    // Two ordinary frames: the flow fields are current and the second is the reference frame.
    core.step_frame(FRAME_DT_S);
    let reference = core.step_frame(FRAME_DT_S);
    // The player's commit records undo and charges the treasury.
    core.benchmark_mode = false;
    let starts = trunk_branch_starts(core);
    let header = serde_json::json!({
        "residents": residents,
        "buildings": core.allocator.buildings.len(),
        "households": core.households.households.len(),
        "agents": core.agents.len(),
        "nodes": core.region_graph.node_count(),
        "edges": core.region_graph.edge_count(),
        "lanes": core.transit_network.lane_system.lanes.len(),
        "reference_frame_ms": reference.pathing_ms + reference.agent_ms + reference.minute_ms,
        "reference_pathing_ms": reference.pathing_ms,
        "reference_agent_ms": reference.agent_ms,
    });
    eprintln!("COMMIT_CITY {header}");
    let frames_s = lap();
    // Godot uploaded and acknowledged the city's road chunks long before the click, so a commit
    // republishes only the chunks it changes (`acknowledge_network_render`).
    core.precompute_road_mesh_data();
    assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
    // The game publishes the road tool's first view through the publisher at start-up, so every
    // commit below publishes incrementally from it, as a commit in the game does.
    let published = crate::nodes::sim::core::RoadToolShared::from_publication(
        core.publish_road_tool_view().expect("the fixture roadbed is current"),
    );
    let initial_road_vertices = road_vertices(core);
    let mesh_s = lap();
    prepare_graded_sites(core);
    let census = crate::simulation::terrain::graded::fixtures::graded_census(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        crate::simulation::terrain::graded::Level::Gl0,
    );
    eprintln!("GRADED_CENSUS {}", serde_json::json!({"residents": residents, "census": census}));
    let graded_census_s = lap();
    let walls = crate::simulation::terrain::graded::fixtures::wall_sites(
        &core.heightmap,
        &core.transit_network.roadbed,
        5,
    );
    eprintln!("GRADED_WALLS {}", serde_json::json!({"residents": residents, "walls": walls}));
    let graded_walls_s = lap();
    // The census's counts are products; its bake time is not.
    let mut census_counts = census.clone();
    if let Some(counts) = census_counts.as_object_mut() {
        counts.remove("bake_s");
        counts.remove("ms_per_tile_per_worker");
    }
    let mut sample_products = Vec::new();
    // Each commit row records the largest run-queue wait one of its threads gained from the
    // click to the acknowledgement, read outside both timed spans, so a comparison can tell the
    // rows another task preempted from the commit's own work (`PERF-07`'s reading, `TERRAIN-78`
    // round R2b).
    let mut waits = RunQueueWaits::record_pool_and_caller();
    // `METRUM_COMMIT_PHASES` logs the commit's cell-lot regions (`economy_phases`).
    let phases = std::env::var_os("METRUM_COMMIT_PHASES").is_some();
    // `METRUM_COMMIT_PREVIEW` drags each stroke in eight poses on the road tool's preview before
    // its commit, untimed, and commits with the last pose's preview, as the game does
    // (`TERRAIN-07-E`): the graded stage then adopts the pose's tiles instead of baking the edit.
    let preview_mode = std::env::var_os("METRUM_COMMIT_PREVIEW").is_some();
    let next_tick_frame = match std::env::var("METRUM_COMMIT_NEXT_TICK").as_deref() {
        Ok("frame") => true,
        Ok("once") | Err(_) => false,
        Ok(other) => panic!("METRUM_COMMIT_NEXT_TICK must be once or frame, not {other}"),
    };
    for (sample, start) in starts.into_iter().enumerate() {
        // Godot also uploads and acknowledges every terrain patch dirtied before the click
        // (`acknowledge_uploads`), so the commit publishes only the terrain patches it dirties.
        let terrain = core.terrain_dirty_patch_states();
        core.acknowledge_terrain_render_patches(&terrain);
        // The roadbed before the commit, for the graded terrain's dirty tiles (`O(1)`).
        let before_roadbed = core.transit_network.roadbed.snapshot();
        let preview = preview_mode.then(|| {
            use crate::nodes::sim::core::road_preview::road_tool_snapshot_from_core;
            use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
            use crate::nodes::sim::core::tests::graded_stage_fixtures::drag_with_pockets;
            // Dragged and converged (T27 (d)): the click adopts every tile.
            let poses = branch_poses(core, start, trunk_branch_end(core, start));
            core.refresh_road_terrain_inputs();
            let snapshot = road_tool_snapshot_from_core(core).expect("current roadbed");
            let drag = drag_with_pockets(
                &mut RoadPreviewContext::capture(snapshot),
                &poses,
                [1, 1],
                true,
                commit_pockets(),
            );
            eprintln!(
                "COMMIT_POSES {}",
                serde_json::json!({"residents": residents, "sample": sample,
                    "frame_max_ms": drag.frame_max_ms, "catch_up_frames": drag.catch_up_frames,
                    "frames": drag.frames})
            );
            std::sync::Arc::new(drag.preview)
        });
        crate::debug::Channel::EconomyPhases.set_enabled(phases);
        profile_control("enable");
        crate::thread_pools::spans::start();
        waits.start();
        let road_total = Instant::now();
        let outcome = commit_trunk_branch(core, start, road_total, preview);
        let commit_end = Instant::now();
        let commit_ms = commit_end.duration_since(road_total).as_secs_f64() * 1e3;
        profile_control("disable");
        crate::debug::Channel::EconomyPhases.set_enabled(false);
        assert!(
            outcome.committed,
            "commit {sample} rejected: {}",
            outcome.rejection_reason
        );
        // The sim thread publishes the tool snapshot outside the core, dropping the previous.
        let publish = Instant::now();
        if let Some(publication) = outcome.road_snapshot {
            published.publish(publication);
        }
        let publish_ms = publish.elapsed().as_secs_f64() * 1e3;
        // Godot uploads the republished chunks (not timed here) and acknowledges them.
        let published_chunks = core.pending_road_mesh_chunks.len();
        assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
        let click_to_ack_ms = road_total.elapsed().as_secs_f64() * 1e3;
        let wait_ms = waits.largest_growth_ms();
        // The first frame adopts the commit's deferred cell lots (`ROAD-68-G` part 7). It is
        // the routing hold's, which advances nothing, so the zoning products after it are the
        // commit's, as a build that plans the lots in the commit leaves them before any frame.
        if next_tick_frame {
            let tick = commit_end + std::time::Duration::from_micros(16_667);
            std::thread::sleep(tick.saturating_duration_since(Instant::now()));
        }
        let adopt = Instant::now();
        let first = core.step_frame(FRAME_DT_S);
        let first_frame_ms = adopt.elapsed().as_secs_f64() * 1e3;
        let m = &core.last_road_edit_metrics;
        let stages = serde_json::json!({
            "plan_ms": m.road_plan_ms, "undo_ms": m.undo_ms, "topology_ms": m.topology_ms,
            "zoning_ms": m.zoning_ms, "add_ms": m.add_ms, "surface_ms": m.surface_ms,
            "surface_roadbed_ms": m.surface_roadbed_ms,
            "surface_overlap_ms": m.surface_overlap_ms,
            "surface_land_ms": m.surface_land_ms,
            "surface_graded_ms": m.surface_graded_ms, "graded_select_ms": m.graded_select_ms,
            "graded_bake_ms": m.graded_bake_ms,
            "graded_adopted": m.graded_adopted, "graded_baked": m.graded_baked,
            "preview_reused": m.preview_plan_reused,
            "terrain_query_index_ms": core.terrain_query_index_update_us as f64 / 1000.0,
            "agent_invalidate_ms": m.agent_invalidate_ms,
            "lanes_and_reattach_ms": m.lanes_and_reattach_ms, "buildings_ms": m.buildings_ms,
            "routing_ms": m.routing_ms, "finalize_ms": m.finalize_ms, "mesh_ms": m.mesh_ms,
            "snapshot_ms": m.snapshot_ms,
            "core_work_ms": m.core_work_ms, "dirty_edges": m.dirty_edges,
        });
        // Frames until the rebuilt hierarchy is adopted (D7), then the adoption frame, which
        // refreshes the flow fields on it and serves the routes that waited.
        let rest = Instant::now();
        let mut held_frames = usize::from(first.routing_held);
        let next = if first.routing_held {
            loop {
                let frame = core.step_frame(FRAME_DT_S);
                if !frame.routing_held {
                    break frame;
                }
                held_frames += 1;
            }
        } else {
            first
        };
        let adoption_latency_ms = first_frame_ms + rest.elapsed().as_secs_f64() * 1e3;
        let after = core.step_frame(FRAME_DT_S);
        // Test builds: the commit paused the parking audit; every door after its frames.
        crate::nodes::sim::core::populated_city::commit_locality_fixtures::audit_after_commit(core);
        // `TERRAIN-07-E`: the kept tiles' job (the undo record's replaced tiles, baked off the
        // frame on the shared pool) against the commit's stages and the frames after it, in
        // milliseconds since the click.
        let since_click = |at: Instant| at.saturating_duration_since(road_total).as_secs_f64() * 1e3;
        let frames_end_ms = since_click(Instant::now());
        let kept_job = core
            .undo_stack
            .back()
            .and_then(|record| record.graded.as_ref())
            .and_then(|graded| graded.wait().ok().and(graded.span()))
            .map(|(start, end)| [since_click(start), since_click(end)]);
        let jobs: Vec<_> = crate::thread_pools::spans::take()
            .into_iter()
            .map(|(at, start, end)| {
                let file = at.file().rsplit('/').next().unwrap_or(at.file());
                serde_json::json!([format!("{file}:{}", at.line()), since_click(start),
                    since_click(end)])
            })
            .collect();
        // Isolated costs, after the measured path: the snapshot's clones and the hierarchy.
        let time = |run: &mut dyn FnMut()| {
            let begin = Instant::now();
            run();
            begin.elapsed().as_secs_f64() * 1e3
        };
        let terrain_clone_ms = time(&mut || drop(black_box(core.heightmap.clone())));
        let graph_clone_ms = time(&mut || drop(black_box(core.region_graph.clone())));
        // What dropping the previous snapshot's graph, which the live core no longer shares,
        // costs the publication.
        let graph = black_box(core.region_graph.clone());
        let begin = Instant::now();
        drop(black_box(graph));
        let graph_drop_ms = begin.elapsed().as_secs_f64() * 1e3;
        let roadbed_clone_ms =
            time(&mut || drop(black_box(core.transit_network.roadbed.clone())));
        let water_clone_ms = time(&mut || drop(black_box(core.watermap.clone())));
        let cch_build_ms = time(&mut || drop(black_box(CchGraph::build(&core.region_graph))));
        // The local publication left no lane off its surface: a full sync would move none.
        let lanes_off_surface = core
            .transit_network
            .lane_system
            .lanes_off_surface(&core.region_graph, &core.transit_network.roadbed);
        let mut record = serde_json::json!({
            "residents": residents, "sample": sample, "commit_ms": commit_ms,
            "publish_ms": publish_ms, "click_to_ack_ms": click_to_ack_ms,
            "published_chunks": published_chunks, "stages": stages,
            "wait_ms": wait_ms, "preempted": wait_ms >= PREEMPTED_WAIT_MS,
            "preemption_threads": waits.len(),
            "held_frames": held_frames, "adoption_wait_ms": next.adoption_ms,
            "lots_frame_ms": first_frame_ms,
            "next_tick": if next_tick_frame { "frame" } else { "once" },
            "adoption_latency_ms": adoption_latency_ms,
            "adoption_frame_pathing_ms": next.pathing_ms,
            "adoption_frame_agent_ms": next.agent_ms,
            "adoption_frame_minute_ms": next.minute_ms,
            "following_frame_pathing_ms": after.pathing_ms,
            "following_frame_agent_ms": after.agent_ms,
            "adoption_start_ms": since_click(adopt), "frames_end_ms": frames_end_ms,
            "kept_job_ms": kept_job, "jobs": jobs,
            "terrain_clone_ms": terrain_clone_ms, "graph_clone_ms": graph_clone_ms,
            "graph_drop_ms": graph_drop_ms,
            "roadbed_clone_ms": roadbed_clone_ms, "water_clone_ms": water_clone_ms,
            "cch_build_ms": cch_build_ms,
            "lanes_off_surface": lanes_off_surface,
        });
        // The parcel book's job and its adoption in that frame (`PARCEL-12` round D-LOC-1).
        let book = first.book;
        record["book_job_ms"] = book.job_ms.into();
        record["book_adopt_ms"] = book.adopt_ms.into();
        record["book_in_place_ms"] = book.in_place_ms.into();
        eprintln!("COMMIT_BREAKDOWN {record}");
        prepare_graded_sites(core);
        let graded = graded_tiles(residents, sample, core, &before_roadbed);
        sample_products.push(serde_json::json!({
            "sample": sample, "published_chunks": published_chunks,
            "road_vertices": road_vertices(core), "lanes_off_surface": lanes_off_surface,
            "graded_digest": graded["digest"], "graded_tile_keys": graded["tile_keys"],
            "graded_changed_pieces": graded["changed_pieces"],
            "graded_changed_segments": graded["changed_segments"],
        }));
    }
    let samples_s = lap();
    let removal = remove_site
        .then(|| graded_site_removal(residents, core))
        .flatten();
    let site_removal_s = lap();
    eprintln!(
        "COMMIT_SETUP {}",
        serde_json::json!({"residents": residents, "frames_s": frames_s, "mesh_s": mesh_s,
            "graded_census_s": graded_census_s,
            "graded_walls_s": graded_walls_s, "samples_s": samples_s,
            "site_removal_s": site_removal_s})
    );
    serde_json::json!({
        "residents": residents, "buildings": header["buildings"],
        "households": header["households"], "agents": header["agents"],
        "nodes": header["nodes"], "edges": header["edges"], "lanes": header["lanes"],
        "road_vertices": initial_road_vertices, "census": census_counts, "walls": walls,
        "samples": sample_products,
        "site_removal_digest": removal.as_ref().map(|record| record["digest"].clone()),
        "site_removal_tile_keys": removal.map(|record| record["tile_keys"].clone()),
    })
}

// `TERRAIN-07-C`: the graded terrain stage of one building's removal in the city (site change
// selection and the `GL0` bake, median of 7, `site_stage`), with every selected tile within the
// cap and band of the removed site's bounds, whatever the size of the city around it.
fn graded_site_removal(
    residents: u32,
    core: &mut crate::nodes::sim::core::state::SimCore,
) -> Option<serde_json::Value> {
    use crate::simulation::terrain::graded::{CAP_M, TileKey};
    if core.allocator.buildings.is_empty() {
        return None;
    }
    let building_idx = core.allocator.buildings.len() / 2;
    // The removal publishes its own site change: the next publication replaces the record.
    assert!(core.bulldoze_building(building_idx), "the building is removed");
    prepare_graded_sites(core);
    let changes = core.last_site_terrain_changes.clone();
    assert!(!changes.is_empty(), "the removal records its site");
    let mut record = crate::simulation::terrain::graded::site_fixtures::site_stage(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &changes,
    );
    // The bound: the cap and the `GL0` band past the removed site's bounds, plus the apron.
    let reach = f64::from(CAP_M as f32) + 2.0 + 0.5 + 1.0;
    let within = |key: &serde_json::Value| {
        let (x, z) = (key[0].as_i64().unwrap() as i32, key[1].as_i64().unwrap() as i32);
        changes.iter().any(|change| {
            let b = change.bounds.map(f64::from);
            let (first, last) = (
                TileKey::at(b[0] - reach, b[1] - reach),
                TileKey::at(b[2] + reach, b[3] + reach),
            );
            (first.x..=last.x).contains(&x) && (first.z..=last.z).contains(&z)
        })
    };
    assert!(
        record["tile_keys"].as_array().unwrap().iter().all(within),
        "every selected tile lies within the removal's bound"
    );
    record["residents"] = residents.into();
    record["buildings"] = core.allocator.buildings.len().into();
    eprintln!("GRADED_SITE_REMOVAL {record}");
    Some(record)
}

// The site chunk index the graded bakes read (`TERRAIN-07-C`), rebuilt only when stale.
pub(super) fn prepare_graded_sites(core: &mut crate::nodes::sim::core::state::SimCore) {
    if !core.allocator.building_site_query_index_ready() {
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
    }
}

// `TERRAIN-07-A`: the graded terrain stage of the same commit on the same core, after it
// (`graded_stage`: dirty tile selection and the `GL0` bake, median of 7); the exact cut's
// `surface_ms` of the commit is the same-run control.
fn graded_tiles(
    residents: u32,
    sample: usize,
    core: &crate::nodes::sim::core::state::SimCore,
    before: &crate::simulation::network::roadbed::RoadbedSystem,
) -> serde_json::Value {
    let mut record = crate::simulation::terrain::graded::fixtures::graded_stage(
        &core.heightmap,
        before,
        &core.transit_network.roadbed,
        &core.allocator,
        &core.last_road_terrain_changes,
    );
    record["residents"] = residents.into();
    record["sample"] = sample.into();
    record["surface_ms"] = core.last_road_edit_metrics.surface_ms.into();
    eprintln!("GRADED_TILES_COMMIT {record}");
    record
}

/// Points on a west border trunk outside the painted grid, 100, 250 and 400 m west of it,
/// trunk nearest the middle first. A branch there splits the trunk into a T junction and
/// crosses no zoned cell.
pub(super) fn trunk_branch_starts(
    core: &crate::nodes::sim::core::state::SimCore,
) -> Vec<godot::prelude::Vector3> {
    trunk_branch_starts_at(core, &[100.0, 250.0, 400.0])
}

/// The starts of branches off the border trunk west of the grid, `offsets` metres west of its
/// westmost node, on the ground.
pub(super) fn trunk_branch_starts_at(
    core: &crate::nodes::sim::core::state::SimCore,
    offsets: &[f32],
) -> Vec<godot::prelude::Vector3> {
    use godot::prelude::Vector3;
    let graph = &core.region_graph;
    let (half_world, _) = core.heightmap.half_world_extents();
    let live = |node: u32| {
        (node as usize) < graph.node_adjacency_count()
            && graph
                .node_adjacency(node)
                .iter()
                .any(|&edge| !graph.edge(edge).deleted)
    };
    let nodes: Vec<Vector3> = (0..graph.node_count() as u32)
        .filter(|&node| live(node))
        .map(|node| graph.node(node).pos)
        .collect();
    let west_x = nodes
        .iter()
        .filter(|pos| pos.x > 50.0 - half_world)
        .map(|pos| pos.x)
        .fold(f32::MAX, f32::min);
    // West trunks end at border nodes on the world's west edge.
    let mut trunk_z: Vec<f32> = nodes
        .iter()
        .filter(|pos| pos.x <= 50.0 - half_world)
        .map(|pos| pos.z)
        .collect();
    trunk_z.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    let z = trunk_z[0];
    offsets
        .iter()
        .map(|offset| {
            let x = west_x - offset;
            Vector3::new(x, core.heightmap.sample_height_world(x, z), z)
        })
        .collect()
}

/// The end of the 120 m branch north from `start`, on the ground.
pub(super) fn trunk_branch_end(
    core: &crate::nodes::sim::core::state::SimCore,
    start: godot::prelude::Vector3,
) -> godot::prelude::Vector3 {
    let mut end = start + godot::prelude::Vector3::new(0.0, 0.0, 120.0);
    end.y = core.heightmap.sample_height_world(end.x, end.z);
    end
}

/// Commits a 120 m two-lane road north from `start` on a trunk through the player's path, with
/// the preview of the same stroke when the tool previewed it.
pub(super) fn commit_trunk_branch(
    core: &mut crate::nodes::sim::core::state::SimCore,
    start: godot::prelude::Vector3,
    road_total: Instant,
    preview: Option<std::sync::Arc<crate::nodes::sim::core::road_preview::RoadPreview>>,
) -> crate::nodes::sim::core::road_commit::RoadCommitOutcome {
    use crate::nodes::sim::core::road_commit::RoadCommitRequest;
    let pockets = commit_pockets();
    let outcome = core.commit_road_with_pockets(
        RoadCommitRequest {
            points: vec![start, trunk_branch_end(core, start)],
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview,
        },
        pockets,
        road_total,
        Default::default(),
    );
    assert!(
        outcome.pocket_refusals.is_empty(),
        "the benchmark approach must get its pockets"
    );
    outcome
}

// Optional built-in pockets for the existing stroke and populated locality fixtures.
fn commit_pockets() -> crate::simulation::network::road_types::RoadTypePockets {
    match std::env::var("METRUM_COMMIT_POCKETS").as_deref() {
        Ok("both") => crate::simulation::network::road_types::RoadTypePockets {
            left: true,
            right: true,
            body_m: 40.0,
        },
        Err(_) => Default::default(),
        Ok(other) => panic!("METRUM_COMMIT_POCKETS must be both, not {other}"),
    }
}
