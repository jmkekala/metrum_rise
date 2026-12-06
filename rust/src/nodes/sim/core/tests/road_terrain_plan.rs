// SPDX-License-Identifier: GPL-3.0-or-later

//! Road edit plan readiness, synchronous commit adoption and stale-dependency regressions.

use super::*;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::road_preview::road_tool_snapshot_from_core;
use crate::nodes::sim::core::RoadEditPlan;
use crate::simulation::network::roadbed::RoadbedSystem;
use godot::prelude::Vector2;

#[test]
fn cold_road_commit_completes_terrain_plan_before_mutation() {
    let mut core = test_core();
    core.precompute_road_mesh_data();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let edges_before = core.region_graph.edge_count();

    let outcome = core.commit_road(
        RoadCommitRequest {
            points: vec![Vector3::new(-48.0, 0.0, 0.0), Vector3::new(48.0, 0.0, 0.0)],
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );

    assert!(outcome.committed, "{}", outcome.rejection);
    assert_eq!(core.region_graph.edge_count(), edges_before + 1);
    assert!(!core.last_road_edit_metrics.preview_plan_reused);
    assert!(!core.transit_network.road_edit_is_staged());
}

fn prepare_with_lanes(
    core: &mut SimCore,
    points: Vec<Vector3>,
    fwd_lanes: i32,
    bkw_lanes: i32,
) -> RoadEditPlan {
    core.precompute_road_mesh_data();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let surface_generation = core.road_tool_surface_generation;
    RoadEditPlan::compile(
        core,
        RoadPreviewRequest {
            surface_generation,
            points,
            fwd_lanes,
            bkw_lanes,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        },
    )
}

pub(super) fn commit_ready(core: &mut SimCore, points: Vec<Vector3>) -> RoadEditPlan {
    commit_ready_with_lanes(core, points, 1, 1)
}

pub(super) fn commit_ready_with_lanes(
    core: &mut SimCore,
    points: Vec<Vector3>,
    fwd_lanes: i32,
    bkw_lanes: i32,
) -> RoadEditPlan {
    let plan = prepare_with_lanes(core, points.clone(), fwd_lanes, bkw_lanes);
    assert_eq!(plan.status(core), "ready", "{:?}", plan.validation());
    core.transit_network.begin_road_edit();
    core.transit_network.bulk_load = true;
    let added = core.add_road_internal_with_snap_and_validation(
        points,
        fwd_lanes,
        bkw_lanes,
        true,
        Some(&plan),
    );
    assert!(added.committed, "{}", core.last_road_timing);
    assert!(added.finalized_geometry.is_some());
    core.transit_network.bulk_load = false;
    assert!(
        core.validate_staged_road_render(),
        "{}",
        core.last_road_timing
    );
    assert!(!core.transit_network.road_edit_is_staged());
    plan
}

#[test]
fn kuopio_third_road_preserves_existing_junction_boundary_owners() {
    for (trunk_end_x, branch_end) in [
        (2_889.749_8, (3020.0, -8_622.83)),
        (2_889.749_5, (3020.73, -8_622.673)),
    ] {
        let mut core = test_core();
        core.load_world_definition_internal(
            KUOPIO_SOURCE_WORLD,
            crate::simulation::vegetation::VegetationConfig::default(),
        )
        .unwrap();
        // The first case reproduces road.log's exact missing outer-boundary coordinates;
        // the second exposes the same short-edge deletion in the third road's new junction.
        for (start, end) in [
            ((2_816.885_7, -8_504.609), (trunk_end_x, -9000.0)),
            ((2839.961, -8661.495), branch_end),
            ((2940.0, -8640.0), (2960.0, -8870.0)),
        ] {
            let points = [start, end]
                .map(|(x, z)| {
                    Vector3::new(
                        x,
                        core.get_world_surface_height_internal(Vector2::new(x, z)),
                        z,
                    )
                })
                .to_vec();
            commit_ready(&mut core, points);
        }
        assert_eq!(core.region_graph.edge_count(), 5);
    }
}

#[test]
fn ready_plan_atomically_adopts_crossings_extensions_and_close_double_t() {
    let mut core = test_core();
    core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 129, 0.0);
    core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
    // Each junction end needs half of its arm for the 3.5 m carriageway edge, the 2 m minimum
    // curb return and the 3 m crosswalk (D1, D8), so neighbouring junctions sit 18 m apart.
    for ends in [
        ((-60.0, 0.0), (60.0, 0.0)),
        ((0.0, -48.0), (0.0, 48.0)),
        ((60.0, 0.0), (100.0, 0.0)),
        ((24.0, -48.0), (24.0, 0.0)),
        ((42.0, 48.0), (42.0, 0.0)),
    ] {
        let points = [ends.0, ends.1]
            .map(|(x, z)| Vector3::new(x, 0.0, z))
            .to_vec();
        let plan = commit_ready(&mut core, points.clone());
        assert_ne!(plan.status(&core), "ready");
        let count = core.region_graph.edge_count();
        assert!(
            !core
                .add_road_internal_with_snap_and_validation(points, 1, 1, true, Some(&plan))
                .committed
        );
        assert_eq!(core.region_graph.edge_count(), count);
    }
}

#[test]
fn complete_readiness_rechecks_water_inputs_and_pending_dependencies() {
    let mut core = test_core();
    core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 129, 0.0);
    core.watermap = WaterSystem::new(257, 257);
    core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
    let points = vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)];
    let plan = prepare_with_lanes(&mut core, points.clone(), 1, 1);
    assert_eq!(plan.status(&core), "ready");
    let mut wrong = points.clone();
    wrong[0].y += 0.01;
    assert!(
        !core
            .add_road_internal_with_snap_and_validation(wrong, 1, 1, true, Some(&plan))
            .committed
    );
    assert_eq!(
        plan.status(&core),
        "ready",
        "an input mismatch must not consume the plan"
    );
    core.watermap
        .replace_baseline_depth_from_dense(&vec![2.0; 257 * 257])
        .unwrap();
    assert_eq!(plan.status(&core), "invalid");
    core.watermap
        .replace_baseline_depth_from_dense(&vec![0.0; 257 * 257])
        .unwrap();
    assert_eq!(plan.status(&core), "ready");
    core.heightmap.set_height(0, 0, 5.0);
    assert_eq!(plan.status(&core), "stale");
    core.precompute_road_mesh_data();
    let rebuilt = RoadEditPlan::compile(
        &core,
        RoadPreviewRequest {
            surface_generation: core.road_tool_surface_generation,
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        },
    );
    assert_eq!(rebuilt.status(&core), "ready");
    assert_eq!(core.region_graph.edge_count(), 0);
    assert!(core.undo_stack.is_empty());
}

// A parcel in a ready plan's corridor keeps the plan ready (`ZONE-09`): the player's commit
// takes it (decision D1). A caller that adds the road unstaged, which takes no land, is still
// refused by the parcel, with the graph unchanged.
#[test]
fn new_parcel_keeps_a_ready_plan_and_the_stroke_takes_it() {
    let mut core = test_core();
    core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 129, 0.0);
    core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
    commit_ready(
        &mut core,
        vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)],
    );
    let points = vec![Vector3::new(0.0, 0.0, -48.0), Vector3::ZERO];
    let plan = prepare_with_lanes(&mut core, points.clone(), 1, 1);
    assert_eq!(plan.status(&core), "ready");
    let profile = core
        .zoning
        .profiles
        .default_runtime_id_for_zone_type(ZoneType::Residential)
        .unwrap();
    let parcel = core
        .zoning
        .place_or_rezone_default_parcel_at(0.0, -20.0, profile, &core.region_graph)
        .unwrap();
    assert_eq!(plan.status(&core), "ready");
    let before = core.region_graph.edge_count();
    assert!(
        !core
            .add_road_internal_with_snap_and_validation(points.clone(), 1, 1, true, Some(&plan))
            .committed
    );
    assert_eq!(core.region_graph.edge_count(), before);
    assert!(core.zoning.parcel_by_raw_id(parcel.raw()).is_some());
    assert_eq!(commit_stroke(&mut core, &points), "");
    assert!(core.region_graph.edge_count() > before);
    assert!(core.zoning.parcel_by_raw_id(parcel.raw()).is_none());
}

// Commits one stroke through the player's path and returns its rejection reason, empty when
// the stroke was committed.
fn commit_stroke(core: &mut SimCore, points: &[Vector3]) -> String {
    core.precompute_road_mesh_data();
    core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    )
    .rejection_reason
}

// The road tool's preview of `points` on the view the core publishes now.
fn preview_validation(
    core: &mut SimCore,
    points: &[Vector3],
) -> crate::simulation::network::road_edit::RoadPreviewValidation {
    use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
    core.precompute_road_mesh_data();
    core.refresh_road_terrain_inputs();
    let view = road_tool_snapshot_from_core(core).expect("current roadbed");
    let mut context = RoadPreviewContext::capture(view);
    // The land the road tool's preview takes, as the simulation publishes it (`ZONE-09`).
    context.land = core.current_road_tool_land();
    context
        .preview_road(RoadPreviewRequest {
            surface_generation: core.road_tool_surface_generation,
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        })
        .validation
}

// Why the road tool would not submit `points`, empty when it would.
fn preview_refusal(core: &mut SimCore, points: &[Vector3]) -> &'static str {
    let validation = preview_validation(core, points);
    if validation.is_valid {
        ""
    } else {
        validation.invalid_reason
    }
}

// Fields and painted cells are tested against the pieces the commit installs (`ROAD-68` open
// question 1), so a plan stays ready and the commit refuses the edit, leaving the graph, the
// roadbed and the undo history as they were. The preview runs the same test on the view's
// indices and shows the refusal before the click (open question 25).
fn assert_reservation_refuses(core: &mut SimCore, points: &[Vector3], reason: &str) {
    let before = (
        core.region_graph.edge_count(),
        core.undo_stack.len(),
        core.transit_network.roadbed.generation(),
    );
    assert_eq!(preview_refusal(core, points), reason, "preview");
    assert_eq!(commit_stroke(core, points), reason);
    assert!(!core.transit_network.road_edit_is_staged());
    let after = (
        core.region_graph.edge_count(),
        core.undo_stack.len(),
        core.transit_network.roadbed.generation(),
    );
    assert_eq!((after.0, after.1), (before.0, before.1));
    assert!(core.transit_network.roadbed.failed_nodes().is_empty());
}

// A 256 m world sloped along +x at `grade`, and a 180 m stroke straight up the fall line through
// its centre at the ground's height.
fn fall_line_stroke_at(grade: f32) -> (SimCore, Vec<Vector3>) {
    let mut core = test_core();
    core.treasury.balance = 1.0e9;
    core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 64, 0.0);
    core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
    let height = |x: f32| 60.0 + x * grade;
    for z in 0..257 {
        for x in 0..257 {
            core.heightmap.set_height(
                x,
                z,
                height(x as f32 - 128.0),
            );
        }
    }
    let points = vec![
        Vector3::new(-90.0, height(-90.0), 0.0),
        Vector3::new(90.0, height(90.0), 0.0),
    ];
    (core, points)
}

// The maximum grade is 1:3, refused as `road_too_steep`; from 16% the tool warns without
// refusing (`ROAD-68` open question 37). The preview and the commit plan with the same function,
// so the preview shows the refusal before the click.
#[test]
fn a_road_up_to_one_in_three_commits_and_a_steeper_one_is_refused() {
    for (grade, warned) in [(0.20, true), (0.30, true), (0.10, false)] {
        let (mut core, points) = fall_line_stroke_at(grade);
        let preview = preview_validation(&mut core, &points);
        assert!(preview.is_valid, "{grade}: {}", preview.invalid_reason);
        assert!((preview.max_grade - grade).abs() < 0.02, "{grade}: {}", preview.max_grade);
        assert_eq!(preview.warning_reason == "road_steep", warned, "{grade}");
        assert_eq!(commit_stroke(&mut core, &points), "", "{grade}");
        for edge in core.region_graph.edges().iter().filter(|edge| !edge.deleted) {
            let steepest = crate::simulation::network::grade::steepest_grade(
                &edge.physical_geometry,
            )
            .unwrap();
            assert!(steepest.grade <= 1.0 / 3.0, "{grade}: {steepest:?}");
        }
    }
    let (mut core, points) = fall_line_stroke_at(0.40);
    let preview = preview_validation(&mut core, &points);
    assert_eq!(preview.invalid_reason, "road_too_steep");
    assert!((preview.geometry_measured - 0.40).abs() < 0.02, "{}", preview.geometry_measured);
    assert_eq!(preview.geometry_limit, 1.0 / 3.0);
    let edges = core.region_graph.edge_count();
    assert_eq!(commit_stroke(&mut core, &points), "road_too_steep");
    assert_eq!(core.region_graph.edge_count(), edges);
}

// A terrain edit may not leave a road steeper than 1:3 and steeper than before either
// (`ROAD-68-K15` (1), decided by the user 2026-10-26 for `TERRAIN-07-E`): a 20 m mound under a
// flat road is refused with `road_too_steep` and rolled back from its undo record, which
// restores the source terrain the roads and lots read, and the road as it was.
#[test]
fn a_terrain_edit_that_steepens_a_road_past_one_in_three_is_refused() {
    let mut core = test_core();
    core.benchmark_mode = false;
    commit_ready(
        &mut core,
        vec![Vector3::new(-48.0, 0.0, 0.0), Vector3::new(48.0, 0.0, 0.0)],
    );
    let source = core.heightmap.clone_source_dense();
    let profile = core.region_graph.edge(0).physical_geometry.clone();
    core.start_terrain_stroke_internal();
    core.sculpt_terrain_stroke_step_internal(
        Vector2::ZERO,
        12.0,
        20.0,
    );
    core.end_terrain_stroke_internal();
    assert_eq!(
        core.last_road_rejection
            .as_ref()
            .map(|rejection| rejection.reason.as_str()),
        Some("road_too_steep")
    );
    assert!(
        core.heightmap.clone_source_dense() == source,
        "the source terrain is restored"
    );
    assert_eq!(core.region_graph.edge(0).physical_geometry, profile);
}

// A large stroke's undo restores the terrain before it (`TERRAIN-07-E` round 3, asked after
// `TERRAIN-07-F` round 2 saw a 120 m stroke's mound stay after undo): a 10 m mound of 120 m
// radius over a road, gentle enough to keep the road under 1:3, is accepted, and undo restores
// the source and the visual terrain bit for bit, and the road.
#[test]
fn a_large_terrain_stroke_undoes_to_the_terrain_before_it() {
    let mut core = test_core();
    core.benchmark_mode = false;
    commit_ready(
        &mut core,
        vec![Vector3::new(-48.0, 0.0, 0.0), Vector3::new(48.0, 0.0, 0.0)],
    );
    let source = core.heightmap.clone_source_dense();
    let profile = core.region_graph.edge(0).physical_geometry.clone();
    let undo_count = core.undo_stack.len();
    core.start_terrain_stroke_internal();
    core.sculpt_terrain_stroke_step_internal(
        Vector2::new(0.0, 40.0),
        120.0,
        10.0,
    );
    assert!(core.end_terrain_stroke_internal());
    assert_eq!(
        core.undo_stack.len(),
        undo_count + 1,
        "the stroke is accepted"
    );
    assert!(core.heightmap.clone_source_dense() != source);
    assert!(core.undo_action_internal());
    assert!(
        core.heightmap.clone_source_dense() == source,
        "the source terrain is restored"
    );
    assert_eq!(core.region_graph.edge(0).physical_geometry, profile);
}

#[test]
fn new_field_rejects_ready_road_plan_and_releasing_land_restores_readiness() {
    let mut core = test_core();
    commit_ready(
        &mut core,
        vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)],
    );
    let points = vec![Vector3::new(0.0, 0.0, -48.0), Vector3::ZERO];
    let plan = prepare_with_lanes(&mut core, points.clone(), 1, 1);
    assert_eq!(plan.status(&core), "ready");
    let field = [
        godot::prelude::Vector2::new(-10.0, -40.0),
        godot::prelude::Vector2::new(10.0, -40.0),
        godot::prelude::Vector2::new(10.0, -15.0),
        godot::prelude::Vector2::new(-10.0, -15.0),
    ];
    core.allocator.field_clearance_mut().set(0, &field);
    assert_reservation_refuses(&mut core, &points, "field_overlap");
    core.allocator.field_clearance_mut().clear();
    assert_eq!(preview_refusal(&mut core, &points), "");
    assert_eq!(commit_stroke(&mut core, &points), "");
}

// A junction corner reaches beyond the corridors of both its roads: a field in the curb return
// of a T, clear of the side road's and the through road's corridors, refuses the side road.
#[test]
fn a_field_in_a_junction_corner_refuses_the_road() {
    let through = vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)];
    let side = vec![Vector3::new(0.0, 0.0, -48.0), Vector3::ZERO];
    // The corridor half width of a 1+1 road: what the replaced corridor checks covered.
    let corridor_m = crate::config::LANE_WIDTH + crate::config::SIDEWALK_WIDTH;
    let mut probe = test_core();
    commit_ready(&mut probe, through.clone());
    assert_eq!(commit_stroke(&mut probe, &side), "");
    let roadbed = &probe.transit_network.roadbed;
    // The covered point nearest the corner of the two corridors, in the side road's quadrant.
    let corner = (1..40)
        .map(|step| corridor_m + 0.05 * step as f32)
        .map(|offset| (offset, -offset))
        .find(|&(x, z)| roadbed.height_at(x, z).is_some())
        .expect("the junction piece covers the corner outside both corridors");
    let field = [
        Vector2::new(corner.0 - 0.02, corner.1 - 0.02),
        Vector2::new(corner.0 + 0.02, corner.1 - 0.02),
        Vector2::new(corner.0 + 0.02, corner.1 + 0.02),
        Vector2::new(corner.0 - 0.02, corner.1 + 0.02),
    ];
    let mut core = test_core();
    commit_ready(&mut core, through);
    core.allocator.field_clearance_mut().set(0, &field);
    assert!(
        !core
            .allocator
            .field_clearance
            .overlaps_road_corridor(&side, corridor_m)
    );
    assert_reservation_refuses(&mut core, &side, "field_overlap");
}

// Painted cells keep a ready plan ready (`ZONE-09`): the commit erases the paint of the cells its
// pieces cover, and undo paints them again.
#[test]
fn painted_cells_keep_a_ready_road_plan_and_the_stroke_erases_them() {
    use crate::simulation::zoning::cells::{CellBounds, CellSelectionShape};
    use glam::DVec2;
    let mut core = test_core();
    core.benchmark_mode = false;
    commit_ready(
        &mut core,
        vec![Vector3::new(-60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 0.0)],
    );
    let points = vec![Vector3::new(0.0, 0.0, -48.0), Vector3::ZERO];
    let plan = prepare_with_lanes(&mut core, points.clone(), 1, 1);
    assert_eq!(plan.status(&core), "ready");
    core.zoning.generate_cells(
        &core.region_graph,
        CellBounds {
            min: DVec2::splat(-100.0),
            max: DVec2::splat(100.0),
        },
        |_| false,
    );
    let point = DVec2::new(0.0, -25.0);
    let selection = core.zoning.cells.select(CellSelectionShape::Cell, &[point]);
    assert!(!selection.cells.is_empty());
    let painted = core.zoning.paint_cells(&selection, 1, |_| false).unwrap().paint;
    assert_eq!(plan.status(&core), "ready");
    assert_eq!(commit_stroke(&mut core, &points), "");
    for &(key, _) in &painted.previous {
        assert!(
            core.zoning.cells.profile(key).is_none_or(|profile| profile == 0),
            "{key:?} is erased"
        );
    }
    assert!(core.undo_action_internal());
    for &(key, _) in &painted.previous {
        assert_eq!(core.zoning.cells.profile(key), Some(1), "{key:?} is painted again");
    }
}

#[test]
fn structural_road_plans_adopt_with_and_without_terrain_cutouts() {
    for height in [-3.0, 10.0] {
        let mut core = test_core();
        core.heightmap = TerrainSystem::with_chunking(257, 257, 1.0, 129, 0.0);
        core.transit_network = TransitNetwork::new_with_surface_chunk_span(64.0);
        // The tunnel needs a visible portal; a wholly buried span has no display product
        // and is rejected by the existing surface compiler. The bridge has no cutouts.
        let points = if height < 0.0 {
            vec![
                Vector3::new(-60.0, 0.0, 0.0),
                Vector3::new(-40.0, height, 0.0),
                Vector3::new(60.0, height, 0.0),
            ]
        } else {
            vec![
                Vector3::new(-40.0, height, 0.0),
                Vector3::new(40.0, height, 0.0),
            ]
        };
        let plan = prepare_with_lanes(&mut core, points.clone(), 1, 1);
        assert_eq!(plan.status(&core), "ready");
        core.transit_network.begin_road_edit();
        core.transit_network.bulk_load = true;
        let added =
            core.add_road_internal_with_snap_and_validation(points, 1, 1, true, Some(&plan));
        assert!(added.committed);
        core.transit_network.bulk_load = false;
        assert!(
            core.validate_staged_road_render(),
            "height {height}: {}",
            core.last_road_timing
        );
    }
}

pub(super) const KUOPIO_REFERENCE_SAVE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
);
// The shipped Kuopio, the recorded strokes' source world.
const KUOPIO_SOURCE_WORLD: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../godot/bootstrap/worlds/kuopio_18432m_8m.sqlite"
);

// The shipped Kuopio (`kuopio_18432m_8m`, the DEM importer's world in metres at format 6, 2305 x
// 2305 samples at 8 m) loads its stored samples bitwise, and the reference save holds that terrain
// unedited.
#[test]
fn kuopio_source_world_loads_its_stored_metres() {
    let world = rusqlite::Connection::open_with_flags(
        KUOPIO_SOURCE_WORLD,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let (format, base, cell_m, chunk_m): (i64, f32, f32, f32) = world
        .query_row(
            "SELECT format_version, terrain_base_elevation_m, terrain_cell_m, terrain_chunk_m FROM world_definition_meta",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!((format, cell_m), (6, 8.0), "the shipped world is format 6 at 8 m");
    let core = kuopio_source_core();
    let (width, chunk) = (core.heightmap.width, (chunk_m / cell_m).ceil() as usize);
    assert_eq!((width, core.heightmap.height), (2305, 2305));
    let mut metres = vec![base; width * core.heightmap.height];
    let mut chunks = world
        .prepare("SELECT chunk_x, chunk_z, width_samples, height_samples, source_height_blob_f32_le FROM world_terrain_chunks")
        .unwrap();
    let mut rows = chunks.query([]).unwrap();
    while let Some(row) = rows.next().unwrap() {
        let [cx, cz, w, h] = [0, 1, 2, 3].map(|i| row.get::<_, i64>(i).unwrap() as usize);
        let blob: Vec<u8> = row.get(4).unwrap();
        for (i, bytes) in blob.as_chunks::<4>().0.iter().enumerate() {
            let (x, z) = (cx * chunk + i % w, cz * chunk + i / w);
            assert!(i / w < h);
            metres[z * width + x] = f32::from_le_bytes(*bytes);
        }
    }
    assert!(core.heightmap.clone_source_dense() == metres, "the world's heights");
    let mut saved = test_core();
    saved.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    assert!(saved.heightmap.clone_source_dense() == metres, "the save's heights");
}

// The shipped Kuopio's lakes in the runtime (grid alignment A4, narrow rivers dropped in A9): its
// fills flood exactly the importer's water samples (2,541,500, `water_report.json`), each wet
// sample's surface at the level of one of the world's fills: a fill leaking onto land would add
// wet samples.
#[test]
fn kuopio_source_world_floods_exactly_its_water() {
    let core = kuopio_source_core();
    let levels: Vec<f32> = core
        .world_lake_fills
        .iter()
        .map(|fill| fill.surface_elevation_m)
        .chain(core.world_open_water_fills.iter().map(|fill| fill.surface_elevation_m))
        .collect();
    assert_eq!(
        (core.world_lake_fills.len(), core.world_open_water_fills.len()),
        (95, 12)
    );
    let heights = core.heightmap.clone_source_dense();
    let depth = core.watermap.clone_baseline_depth_dense();
    let mut wet = 0;
    for (height, depth) in heights.iter().zip(&depth) {
        if *depth > 0.0 {
            wet += 1;
            let surface = height + depth;
            assert!(
                levels.iter().any(|level| (surface - level).abs() < 1e-3),
                "a wet sample's surface {surface} is no fill's level"
            );
        }
    }
    assert_eq!(wet, 2_541_500, "wet samples");
}

// Open questions 8 and 37: the reference save is re-recorded with today's code (question 38) and
// loads as saved: a load repairs nothing (save compatibility is not required, `ROAD-68-K21`),
// every saved control and physical point comes back bitwise and no node fails.
#[test]
fn kuopio_saved_reference_loads_as_saved() {
    let fixture = KUOPIO_REFERENCE_SAVE;
    let mut core = test_core();
    core.load_game_internal(fixture).unwrap();
    let connection =
        rusqlite::Connection::open_with_flags(fixture, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut statement = connection.prepare(
        "SELECT edge_id, point_index, x, y, z, physical FROM network_edge_geometry ORDER BY edge_id, physical, point_index",
    ).unwrap();
    let mut rows = statement.query([]).unwrap();
    while let Some(row) = rows.next().unwrap() {
        let edge_id: usize = row.get(0).unwrap();
        let point_index: usize = row.get(1).unwrap();
        let stored = Vector3::new(
            row.get(2).unwrap(),
            row.get(3).unwrap(),
            row.get(4).unwrap(),
        );
        let physical: bool = row.get(5).unwrap();
        let edge = core.region_graph.edge(edge_id);
        let restored = if physical {
            &edge.physical_geometry
        } else {
            &edge.geometry
        };
        assert_eq!(
            restored.get(point_index),
            Some(&stored),
            "saved geometry changed on load: edge {edge_id} point {point_index} physical {physical}"
        );
    }
    core.precompute_road_mesh_data();
    let roadbed = &core.transit_network.roadbed;
    assert!(
        roadbed.is_current() && roadbed.failed_nodes().is_empty(),
        "{:?}",
        roadbed.failed_nodes()
    );
}
// `TERRAIN-07-A` `T2` and `T7` on Kuopio: every road tile of the reference save baked at
// `GL0` and `GL1`; prints the conflict samples and row maxima.
#[test]
#[ignore = "manual Kuopio graded census"]
fn kuopio_graded_census() {
    let mut core = test_core();
    core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    core.precompute_road_mesh_data();
    for level in [
        crate::simulation::terrain::graded::Level::Gl0,
        crate::simulation::terrain::graded::Level::Gl1,
    ] {
        let census = crate::simulation::terrain::graded::tests::graded_census(
            &core.heightmap,
            &core.transit_network.roadbed,
            &core.allocator,
            level,
        );
        eprintln!("GRADED_CENSUS {}", serde_json::json!({"fixture": "kuopio", "census": census}));
    }
}

// `TERRAIN-79` census (diagnostics): the Kuopio reference save, and the saves named by
// `METRUM_EDGE_CENSUS_SAVES` (`label=path,...`), at every level, appended to
// `METRUM_EDGE_CENSUS` ([`crate::simulation::terrain::graded::edge_census::edge_census`]).
#[test]
#[ignore = "manual TERRAIN-79 census of saves"]
fn edge_census_of_saves() {
    use crate::simulation::terrain::graded::Level;
    let path = std::env::var("METRUM_EDGE_CENSUS").expect("METRUM_EDGE_CENSUS");
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("census file");
    let mut saves = vec![("kuopio".to_string(), KUOPIO_REFERENCE_SAVE.to_string())];
    for entry in std::env::var("METRUM_EDGE_CENSUS_SAVES").unwrap_or_default().split(',') {
        if let Some((label, save)) = entry.split_once('=') {
            saves.push((label.to_string(), save.to_string()));
        }
    }
    // The grid alignment's default world with its roads, built, not loaded.
    let mut core = super::grid_alignment::default_world_with_roads();
    if !core.allocator.building_site_query_index_ready() {
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
    }
    crate::simulation::terrain::graded::edge_census::edge_census(
        "default_world",
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &[
            Level::Gl0,
            Level::Gl1,
            Level::Gl2,
            Level::Gl3 { step: 2 },
            Level::Gl3 { step: 4 },
            Level::Gl3 { step: 8 },
        ],
        &mut out,
    );
    for (label, save) in saves {
        let mut core = test_core();
        crate::nodes::sim::core::scenario::install_bootstrap_assets(&mut core);
        core.load_game_internal(&save).unwrap();
        core.precompute_road_mesh_data();
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        crate::simulation::terrain::graded::edge_census::edge_census(
            &label,
            &core.heightmap,
            &core.transit_network.roadbed,
            &core.allocator,
            &[
            Level::Gl0,
            Level::Gl1,
            Level::Gl2,
            Level::Gl3 { step: 2 },
            Level::Gl3 { step: 4 },
            Level::Gl3 { step: 8 },
        ],
            &mut out,
        );
    }
}

// `TERRAIN-07-D` (`T7`): the slot rows of every tile a save's patches list, at every level and
// `GL3` step, baked one tile at a time as the residency bakes them: the largest seam and edge
// rows and every tile a level cannot represent. The save comes from `METRUM_GRADED_ROWS_SAVE`.
#[test]
#[ignore = "manual graded slot-row census"]
fn graded_slot_rows_census() {
    use crate::simulation::terrain::graded::{
        BakeError, Level, PatchTilesScratch, bake_tiles, graded_tiles_in_rect,
    };
    let path = std::env::var("METRUM_GRADED_ROWS_SAVE").expect("METRUM_GRADED_ROWS_SAVE");
    let mut core = test_core();
    // The sites' surfaces come from their assets: the bootstrap packs, as the game loads them.
    crate::nodes::sim::core::scenario::install_bootstrap_assets(&mut core);
    core.load_game_internal(&path).unwrap();
    core.precompute_road_mesh_data();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let (terrain, roadbed, sites) = (
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
    );
    let (mut scratch, mut listed, mut tiles) = (PatchTilesScratch::default(), Vec::new(), Vec::new());
    let mut patch_lists = Vec::new();
    for z in 0..terrain.render_patch_rows() {
        for x in 0..terrain.render_patch_cols() {
            let (a, b, c, d) = terrain.render_patch_world_bounds(x, z).unwrap();
            let rect = [a, b, c, d].map(f64::from);
            graded_tiles_in_rect(terrain, roadbed, sites, rect, &mut scratch, &mut listed).unwrap();
            tiles.extend_from_slice(&listed);
            patch_lists.push(listed.clone());
        }
    }
    tiles.sort();
    tiles.dedup();
    let levels = [
        Level::Gl0,
        Level::Gl1,
        Level::Gl2,
        Level::Gl3 { step: 2 },
        Level::Gl3 { step: 4 },
        Level::Gl3 { step: 8 },
    ];
    let mut out = Vec::new();
    for level in levels {
        let (mut seams_max, mut edges_max, mut failures) = (0usize, 0usize, Vec::new());
        // The extra candidate lists (T48 (a)): row texels, squares and longest list per tile.
        let (mut extras_max, mut squares_max, mut list_max) = (0usize, 0usize, 0usize);
        // Tiles flagged for the behind-the-road variant (T49 (c)).
        let mut behind = Vec::new();
        // Payload row bytes as packed (seams, edges, heights and the extra lists used), and the
        // single-tile bake time summed over the tiles (this census's own runs only).
        let (mut row_bytes, mut bake_s) = (0usize, 0.0f64);
        // Wall faces per tile, then per patch over the tiles it lists (an upper bound of the
        // faces the patch draws: each face draws in the patch holding its midpoint).
        let mut faces = std::collections::HashMap::new();
        // Every product of every tile in tile order, by its bits (`TERRAIN-07-G` round 9: a
        // bake change that must keep every payload bitwise compares this before and after).
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        for &tile in &tiles {
            let started = std::time::Instant::now();
            let baked = bake_tiles(terrain, roadbed, sites, &[tile], level, &mut out);
            bake_s += started.elapsed().as_secs_f64();
            match baked {
                Ok(()) => {
                    let payload = &out[0];
                    {
                        use std::hash::Hash;
                        let words = (payload.seam_heights.iter().flatten())
                            .chain(payload.extras.iter().flatten())
                            .map(|value| value.to_bits());
                        let digest = &mut digest;
                        crate::simulation::terrain::graded::tests::payload_digest([payload])
                            .hash(digest);
                        words.for_each(|word| word.hash(digest));
                        (&payload.square_extras, payload.behind).hash(digest);
                    }
                    row_bytes += 16
                        * (2 * payload.seams.len() + payload.edges.len() + payload.extras.len());
                    seams_max = seams_max.max(out[0].seams.len());
                    edges_max = edges_max.max(out[0].edges.len());
                    extras_max = extras_max.max(out[0].extras.len());
                    squares_max = squares_max.max(out[0].square_extras.len());
                    let lists = out[0].square_extras.iter();
                    let longest = lists.map(|&(_, first)| out[0].extras[first as usize][0] as usize);
                    list_max = list_max.max(longest.max().unwrap_or(0));
                    faces.insert(tile, out[0].walls.len());
                    if out[0].behind {
                        behind.push((tile.x, tile.z));
                    }
                }
                Err(BakeError::SeamCapacity { count, .. }) => {
                    seams_max = seams_max.max(count);
                    failures.push((tile.x, tile.z, "seams", count));
                }
                Err(BakeError::EdgeCapacity { count, .. }) => {
                    edges_max = edges_max.max(count);
                    failures.push((tile.x, tile.z, "edges", count));
                }
                Err(BakeError::ExtraCapacity { count, .. }) => {
                    extras_max = extras_max.max(count);
                    failures.push((tile.x, tile.z, "extras", count));
                }
                Err(error) => panic!("{error:?}"),
            }
        }
        let digest = format!("{:016x}", std::hash::Hasher::finish(&digest));
        eprintln!(
            "GRADED_ROWS {}",
            serde_json::json!({
                "level": format!("{level:?}"), "tiles": tiles.len(), "digest": digest,
                "seam_capacity": level.seam_capacity(), "edge_capacity": level.edge_capacity(),
                "row_seams_max": seams_max, "row_edges_max": edges_max,
                "extra_capacity": level.extra_capacity(), "row_extras_max": extras_max,
                "extra_squares_max": squares_max, "extra_list_max": list_max,
                "behind_tiles": behind.len(), "first_behind": &behind[..behind.len().min(12)],
                "row_bytes_mean": row_bytes / tiles.len().max(1), "bake_ms_mean": 1000.0 * bake_s / tiles.len().max(1) as f64,
                "patches": patch_lists.len(),
                "patches_listed": patch_lists.iter().filter(|list| !list.is_empty()).count(),
                "patch_wall_faces_max": patch_lists.iter().map(|list| list.iter().map(|tile| faces.get(tile).copied().unwrap_or(0)).sum::<usize>()).max(),
                "tile_wall_faces_max": faces.values().max(),
                "failures": failures.len(), "first_failures": &failures[..failures.len().min(12)],
            })
        );
    }
}

// `TERRAIN-07-D` round 6, T24: at `kuopio_t2_wall`'s plan-view pinholes, the nearest outer
// chain point, the road top there, and the hidden graded ground just inside and outside the
// chain: whether the terrain lies below the road top (the overlap's condition).
#[test]
#[ignore = "manual Kuopio plan-pinhole diagnostic"]
fn kuopio_plan_pinhole_sides() {
    use crate::simulation::terrain::graded::{GradedSurface, QueryScratch};
    let mut core = test_core();
    core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    core.precompute_road_mesh_data();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let roadbed = &core.transit_network.roadbed;
    let surface = GradedSurface {
        terrain: &core.heightmap,
        roadbed,
        sites: &core.allocator,
        query_index: Some(&core.terrain_query_index),
    };
    let mut scratch = QueryScratch::default();
    let mut segments = Vec::new();
    let spans = (0..core.region_graph.edge_count()).filter_map(|edge| roadbed.span_piece(edge));
    let nodes = (0..core.region_graph.node_count() as u32).filter_map(|node| roadbed.node_piece(node));
    for mesh in spans.map(|p| p.mesh()).chain(nodes.map(|p| p.mesh())) {
        for chain in mesh.outer_chains() {
            for pair in chain.vertices().windows(2) {
                let [a, b] = [pair[0], pair[1]].map(|v| mesh.positions()[v as usize]);
                segments.push([a.x, a.y, a.z, b.x, b.y, b.z]);
            }
        }
    }
    // Pixel centres of the B pinholes (plan view: 0.0375 m per pixel, centre (-16.3, 1182.8)).
    for (px, py) in [(496.0, 200.0), (768.0, 468.0), (1176.0, 870.0), (1230.0, 914.0)] {
        let p = [-16.3 + (px + 0.5 - 800.0) * 0.0375, 1182.8 + (py + 0.5 - 500.0) * 0.0375];
        let mut best = (f64::INFINITY, [0.0; 6], 0.0);
        for s in &segments {
            let (ax, az, bx, bz) = (s[0], s[2], s[3], s[5]);
            let (dx, dz) = (bx - ax, bz - az);
            let len2 = dx * dx + dz * dz;
            let t = if len2 > 0.0 { (((p[0] - ax) * dx + (p[1] - az) * dz) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let d = ((p[0] - ax - t * dx).powi(2) + (p[1] - az - t * dz).powi(2)).sqrt();
            if d < best.0 {
                best = (d, *s, t);
            }
        }
        let (d, s, t) = best;
        let q = [s[0] + t * (s[3] - s[0]), s[2] + t * (s[5] - s[2])];
        let top = s[1] + t * (s[4] - s[1]);
        // The road lies on the chain's left.
        let len = ((s[3] - s[0]).powi(2) + (s[5] - s[2]).powi(2)).sqrt();
        let left = [-(s[5] - s[2]) / len, (s[3] - s[0]) / len];
        let mut probes = Vec::new();
        for offset in [-0.04, -0.01, 0.0, 0.01, 0.04] {
            let x = q[0] + left[0] * offset;
            let z = q[1] + left[1] * offset;
            let ground = surface.ground_height_at(x, z, &mut scratch);
            let road = roadbed.height_at(x as f32, z as f32);
            probes.push(serde_json::json!({"inside_m": offset, "ground_minus_top": ground - top,
                "road_top": road, "base": surface.base_height_at(x, z, &mut scratch)}));
        }
        eprintln!(
            "PINHOLE {}",
            serde_json::json!({"pixel": [px, py], "world": p, "chain_distance": d,
                "chain_point": q, "road_top": top, "segment": s, "probes": probes})
        );
    }
}

// `TERRAIN-07-D` round 8: `kuopio_t2_wall`'s `close_corner` background sliver. Along every
// grounded outer chain within 40 m of the fixture's focus, the `GL0` surface on the chain (the
// terrain's cut edge, where the mask discards the road's side) against the chain's height, and
// whether a wall face of the chain's `GL0` tile covers that step (a face along the chain from
// below the chain to above the surface there).
#[test]
#[ignore = "manual Kuopio terrain-edge diagnostic"]
fn kuopio_t2_edge_steps() {
    use crate::simulation::terrain::graded::{
        GradedSurface, Level, QueryScratch, TILE_M, TileKey, bake_tiles,
    };
    let mut core = test_core();
    core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    core.precompute_road_mesh_data();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let roadbed = &core.transit_network.roadbed;
    let surface = GradedSurface {
        terrain: &core.heightmap,
        roadbed,
        sites: &core.allocator,
        query_index: Some(&core.terrain_query_index),
    };
    let mut scratch = QueryScratch::default();
    let focus = [-16.3f64, 1182.8f64];
    let mut faces = std::collections::HashMap::new();
    let mut out = Vec::new();
    let spans = (0..core.region_graph.edge_count()).filter_map(|edge| roadbed.span_piece(edge).map(|p| (format!("edge {edge}"), p.mesh())));
    let nodes = (0..core.region_graph.node_count() as u32).filter_map(|node| roadbed.node_piece(node).map(|p| (format!("node {node}"), p.mesh())));
    for (piece, mesh) in spans.chain(nodes) {
        for (chain_index, chain) in mesh.outer_chains().iter().enumerate() {
            let (mut samples, mut stepped, mut uncovered, mut worst) = (0, 0, 0, (0.0f64, [0.0f64; 2], 0usize, 0.0f64));
            for pair in chain.vertices().windows(2) {
                let [a, b] = [pair[0], pair[1]].map(|v| mesh.positions()[v as usize]);
                let (dx, dz) = (b.x - a.x, b.z - a.z);
                let len = (dx * dx + dz * dz).sqrt();
                let steps = (len / 0.02).ceil().max(1.0) as usize;
                for k in 0..=steps {
                    let t = k as f64 / steps as f64;
                    let p = [a.x + dx * t, a.z + dz * t];
                    if ((p[0] - focus[0]).powi(2) + (p[1] - focus[1]).powi(2)).sqrt() > 40.0 {
                        continue;
                    }
                    samples += 1;
                    let h = a.y + (b.y - a.y) * t;
                    let step = surface.ground_height_at(p[0], p[1], &mut scratch) - h;
                    if step <= 0.002 {
                        continue;
                    }
                    stepped += 1;
                    let tile = TileKey { x: (p[0] / TILE_M).floor() as i32, z: (p[1] / TILE_M).floor() as i32 };
                    let walls: &Vec<_> = faces.entry(tile).or_insert_with(|| {
                        bake_tiles(&core.heightmap, roadbed, &core.allocator, &[tile], Level::Gl0, &mut out).unwrap();
                        out[0].walls.clone()
                    });
                    let o = tile.origin();
                    let covered = walls.iter().any(|f| {
                        let fa = [o[0] + f64::from(f.a[0]), o[1] + f64::from(f.a[1])];
                        let fb = [o[0] + f64::from(f.b[0]), o[1] + f64::from(f.b[1])];
                        let (ex, ez) = (fb[0] - fa[0], fb[1] - fa[1]);
                        let l2 = ex * ex + ez * ez;
                        let s = if l2 > 0.0 { (((p[0] - fa[0]) * ex + (p[1] - fa[1]) * ez) / l2).clamp(0.0, 1.0) } else { 0.0 };
                        let d = ((p[0] - fa[0] - s * ex).powi(2) + (p[1] - fa[1] - s * ez).powi(2)).sqrt();
                        let bottom = f64::from(f.bottom[0]) + (f64::from(f.bottom[1]) - f64::from(f.bottom[0])) * s;
                        let top = f64::from(f.top[0]) + (f64::from(f.top[1]) - f64::from(f.top[0])) * s;
                        d < 1e-3 && bottom <= h + 1e-3 && top >= h + step - 1e-3
                    });
                    if !covered {
                        uncovered += 1;
                        if step > worst.0 {
                            worst = (step, p, walls.len(), h);
                        }
                    }
                }
            }
            if stepped > 0 {
                // The worst point's GL0 cell corners: their graded values, whether a road covers
                // them and its top there, against the chain's height at the point.
                let p = worst.1;
                let corners: Vec<_> = [[0.0, 0.0], [0.5, 0.0], [0.0, 0.5], [0.5, 0.5]]
                    .iter()
                    .map(|o| {
                        let q = [(p[0] / 0.5).floor() * 0.5 + o[0], (p[1] / 0.5).floor() * 0.5 + o[1]];
                        let g = surface.ground_height_at(q[0], q[1], &mut scratch);
                        let road = roadbed.height_at(q[0] as f32, q[1] as f32);
                        serde_json::json!({"at": q, "g": g, "road_top": road,
                            "base": surface.base_height_at(q[0], q[1], &mut scratch)})
                    })
                    .collect();
                eprintln!(
                    "EDGE_STEP {}",
                    serde_json::json!({"piece": piece, "chain": chain_index, "samples": samples,
                        "stepped": stepped, "uncovered": uncovered, "worst_step": worst.0,
                        "worst_at": worst.1, "chain_height": worst.3, "tile_faces": worst.2, "corners": corners})
                );
            }
        }
    }
}

// `TERRAIN-07-A` `T18` (a): the two-pass exact pruning on Kuopio's steepest road, the 4 x 4
// tiles around the dead end on a 1:2 side slope (`KUOPIO_DEAD_END`): pruned equals
// unpruned bitwise in any batch, order and worker count, with second-pass samples; and the
// lanes equal one point at a time on every road tile.
#[test]
fn kuopio_pruned_bake_equals_every_seam() {
    use crate::simulation::terrain::graded::tests::assert_lanes_equal_scalar_on_road_tiles;
    use crate::simulation::terrain::graded::{Level, TileKey};
    let mut core = test_core();
    core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    core.precompute_road_mesh_data();
    let tiles: Vec<TileKey> = (0..4)
        .flat_map(|x| (16..20).map(move |z| TileKey { x, z }))
        .collect();
    let gl0 = [TileKey { x: 1, z: 17 }, TileKey { x: 2, z: 16 }];
    let (_, second_pass) = crate::simulation::terrain::graded::tests::assert_exact_pruning(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &tiles,
        &gl0,
        "kuopio",
    );
    assert!(second_pass > 0, "Kuopio's cuts need the second pass");
    // The lanes against one point at a time on every Kuopio road tile.
    let checked = assert_lanes_equal_scalar_on_road_tiles(
        &core.heightmap,
        &core.transit_network.roadbed,
        Level::Gl0,
        "kuopio",
    );
    assert!(checked > 500, "every Kuopio road tile: {checked}");
}

// `TERRAIN-07-A` `T18`: the graded terrain stage of Kuopio road edits against the 3.0 ms budget
// (run on four workers). Every recorded stroke on the source world, each case alone; then
// `kuopio_12`'s strokes again after every other case, the edited neighbourhood fixed and the
// rest of the recorded city added, with the same tiles and texel bits; and on the reference
// save a T up a 1:4 hillside (`KUOPIO_HILLSIDE_T`) and the removal of the dead end beside a 1:2
// slope (`KUOPIO_DEAD_END`), both found by place.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_kuopio_graded_edits -- --ignored --nocapture"]
fn benchmark_kuopio_graded_edits() {
    use crate::simulation::terrain::graded::tests::graded_stage;
    let stage = |core: &SimCore, before: &RoadbedSystem| {
        graded_stage(
            &core.heightmap,
            before,
            &core.transit_network.roadbed,
            &core.allocator,
            &core.last_road_terrain_changes,
        )
    };
    let manifest = kuopio_manifest();
    let cases = manifest["cases"].as_array().unwrap();
    let neighbourhood = |case: &serde_json::Value| case["case_id"] == "kuopio_12";
    let mut alone = Vec::new();
    for case in cases {
        let mut core = kuopio_source_core();
        replay_kuopio_case(&mut core, case, |stroke, core, before| {
            let mut record = stage(core, before);
            record["case"] = case["case_id"].clone();
            record["attempt"] = stroke["attempt"].clone();
            record["background_edges"] = 0.into();
            eprintln!("GRADED_KUOPIO_EDIT {record}");
            if neighbourhood(case) {
                alone.push(record);
            }
        });
    }
    let mut core = kuopio_source_core();
    for case in cases.iter().filter(|case| {
        !case["case_id"]
            .as_str()
            .is_some_and(|id| id.starts_with("kuopio_12"))
    }) {
        replay_kuopio_case(&mut core, case, |_, _, _| {});
    }
    let background = core
        .region_graph
        .edges()
        .iter()
        .filter(|edge| !edge.deleted)
        .count();
    let case = cases.iter().find(|case| neighbourhood(case)).unwrap();
    let mut stroke_index = 0;
    replay_kuopio_case(&mut core, case, |stroke, core, before| {
        let mut record = stage(core, before);
        let local = &alone[stroke_index];
        stroke_index += 1;
        assert_eq!(record["tile_keys"], local["tile_keys"], "the same tiles");
        assert_eq!(record["digest"], local["digest"], "the same texel bits");
        record["case"] = case["case_id"].clone();
        record["attempt"] = stroke["attempt"].clone();
        record["background_edges"] = background.into();
        eprintln!("GRADED_KUOPIO_EDIT {record}");
    });

    let mut core = test_core();
    core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    core.precompute_road_mesh_data();
    drop(core.transit_network.roadbed.take_terrain_changes());
    let saved_edges = core.region_graph.edge_count();
    // The T: from the hillside road's middle vertex 60 m up the slope across it.
    let (road, ends) = KUOPIO_HILLSIDE_T;
    let road = kuopio_edge_at(&core, road);
    let start = Vector2::new(ends[0][0], ends[0][1]);
    let off_road = core
        .region_graph
        .edge(road)
        .physical_geometry
        .iter()
        .fold(f32::INFINITY, |d, p| {
            d.min(Vector2::new(p.x, p.z).distance_to(start))
        });
    assert!(
        off_road < 0.01,
        "the T starts on a vertex of edge {road}: {off_road} m off"
    );
    let before = core.transit_network.roadbed.snapshot();
    let points = road_tool_points(&mut core, ends);
    commit_ready_with_lanes(&mut core, points, 1, 1);
    let mut record = stage(&core, &before);
    record["edit"] = "hillside_t".into();
    record["edge"] = road.into();
    record["background_edges"] = saved_edges.into();
    eprintln!("GRADED_KUOPIO_EDIT {record}");
    // The removal of the dead end.
    let dead_end = kuopio_edge_at(&core, KUOPIO_DEAD_END);
    let before = core.transit_network.roadbed.snapshot();
    assert!(core.bulldoze_road_edge_for_test(dead_end));
    core.precompute_road_mesh_data();
    let changes = core.transit_network.roadbed.take_terrain_changes();
    let mut record = graded_stage(
        &core.heightmap,
        &before,
        &core.transit_network.roadbed,
        &core.allocator,
        &changes,
    );
    record["edit"] = "remove_dead_end".into();
    record["edge"] = dead_end.into();
    record["background_edges"] = saved_edges.into();
    eprintln!("GRADED_KUOPIO_EDIT {record}");
}

// `TERRAIN-07-E`'s frame paths on Kuopio (T20 (a), T27 (d)): every stroke of
// `benchmark_kuopio_graded_edits`'s cases replayed as a drag of eight poses growing from its
// start to its end on the road tool's preview, a frame a pose (`drag_and_click`): clicked at
// once after the last pose's frame and undone, then dragged again and converged (the catch-up
// frames after the last pose), clicked and undone. Per frame its graded terrain work (the
// selection and its share of the pose's tiles), the commits' (the shown tiles adopted where
// their inputs equal the committed ones, the rest baked) and the undos' (the kept tiles
// adopted), each the stage's wall-clock time on the shared pool. The stroke is then committed
// again (untimed) and the case goes on. Set the workers with RAYON_NUM_THREADS.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_kuopio_graded_drags -- --ignored --nocapture"]
fn benchmark_kuopio_graded_drags() {
    let manifest = kuopio_manifest();
    let workers = crate::thread_pools::install(rayon::current_num_threads);
    let mut worst = serde_json::Map::new();
    for case in manifest["cases"].as_array().unwrap() {
        let mut core = kuopio_source_core();
        for stroke in case["segments"].as_array().unwrap() {
            let mut record = graded_drag(&mut core, stroke);
            record["case"] = case["case_id"].clone();
            record["attempt"] = stroke["attempt"].clone();
            record["workers"] = workers.into();
            let paths = [
                ("frame_max_ms", record["frame_max_ms"].clone()),
                ("fast_commit_max_ms", record["fast_commit"]["ms"].clone()),
                ("commit_max_ms", record["commit"]["ms"].clone()),
                ("undo_max_ms", record["undo"]["ms"].clone()),
                ("catch_up_frames_max", record["catch_up_frames"].clone()),
            ];
            for (key, value) in paths {
                let value = value.as_f64().unwrap();
                let entry = worst.entry(key).or_insert(0.0.into());
                *entry = entry.as_f64().unwrap().max(value).into();
            }
            eprintln!("GRADED_KUOPIO_DRAG {record}");
        }
    }
    worst.insert("workers".into(), workers.into());
    eprintln!(
        "GRADED_KUOPIO_DRAG_SUMMARY {}",
        serde_json::Value::Object(worst)
    );
}

// `TERRAIN-14` on Kuopio: `kuopio_10`'s first stroke (14 tiles on a hillside) dragged in eight
// poses on the synchronous path shows the same sets in both drags' pose frames, converges in one
// catch-up frame to the set the commit adopts every tile of, and a click right after the drag
// bakes the rest and commits the same tiles, bitwise.
#[test]
fn a_kuopio_drag_converges_to_the_tiles_it_commits() {
    let manifest = kuopio_manifest();
    let case = manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["case_id"] == "kuopio_10")
        .expect("the case");
    let stroke = &case["segments"][0];
    let mut core = kuopio_source_core();
    let record = graded_drag(&mut core, stroke);
    let (commit, fast) = (&record["commit"], &record["fast_commit"]);
    let tiles = commit["tiles"].as_u64().unwrap() as usize;
    assert!(tiles > 1, "the stroke grades tiles: {tiles}");
    assert!(record["pose_frames_equal"].as_bool().unwrap(), "{record}");
    assert_eq!(record["catch_up_frames"].as_u64(), Some(1), "{record}");
    let last_pose = &record["frames"][7];
    assert_eq!(last_pose["pending"].as_u64(), Some(1), "{record}");
    assert_eq!(
        commit["adopted"].as_u64().unwrap() as usize,
        tiles,
        "{record}"
    );
    assert_eq!(record["converged_digest"], commit["digest"], "{record}");
    assert!(fast["baked"].as_u64().unwrap() > 0, "{record}");
    assert_eq!(fast["digest"], commit["digest"], "{record}");
    assert_eq!(
        record["fast_undo"]["digest"], record["undo"]["digest"],
        "{record}"
    );
}

// T27 (d) diagnostic: each tile of `METRUM_DRAG_CASE`'s stroke `METRUM_DRAG_ATTEMPT` (the
// case's earlier strokes committed first), baked alone at the stroke's full pose, a few times:
// a frame's share cannot be faster than its slowest tile.
#[test]
#[ignore = "manual Kuopio drag tile-cost diagnostic"]
fn kuopio_drag_tile_costs() {
    use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
    use crate::simulation::terrain::graded::{Level, bake_tiles};
    let manifest = kuopio_manifest();
    let case_id = std::env::var("METRUM_DRAG_CASE").unwrap();
    let attempt: i64 = std::env::var("METRUM_DRAG_ATTEMPT")
        .unwrap()
        .parse()
        .unwrap();
    let case = manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["case_id"] == case_id.as_str())
        .expect("the case");
    let mut core = kuopio_source_core();
    for stroke in case["segments"].as_array().unwrap() {
        if stroke["attempt"].as_i64() != Some(attempt) {
            commit_recorded_stroke(&mut core, stroke);
            continue;
        }
        let ends = ["start_xz", "end_xz"]
            .map(|key| [0, 1].map(|i| stroke[key][i].as_f64().unwrap() as f32));
        let lanes = ["fwd_lanes", "bkw_lanes"].map(|key| stroke[key].as_i64().unwrap() as i32);
        core.precompute_road_mesh_data();
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        let points = road_tool_points(&mut core, ends);
        core.refresh_road_terrain_inputs();
        let mut context = RoadPreviewContext::capture(
            road_tool_snapshot_from_core(&core).expect("current roadbed"),
        );
        let drag = super::graded_stage::drag(&mut context, &[points], lanes, true);
        let pieces = drag.preview.pieces.as_ref().expect("the pose's pieces");
        let stage = pieces.graded.stage.as_ref().expect("the pose's tiles");
        let end = ends[1];
        // `METRUM_DRAG_TILE_REPS` repeats each bake (a profile's samples), 7 by default.
        let reps: usize = std::env::var("METRUM_DRAG_TILE_REPS")
            .ok()
            .and_then(|reps| reps.parse().ok())
            .unwrap_or(7);
        for held in stage.tiles() {
            let mut out = Vec::new();
            let mut times = Vec::new();
            for _ in 0..reps {
                let start = std::time::Instant::now();
                bake_tiles(
                    &core.heightmap,
                    &pieces.roadbed,
                    &core.allocator,
                    &[held.tile],
                    Level::Gl0,
                    &mut out,
                )
                .expect("the tile bakes");
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(f64::total_cmp);
            let median = times[times.len() / 2];
            let [x, z] = held.tile.origin();
            eprintln!(
                "GRADED_TILE_COST {}",
                serde_json::json!({
                    "tile": [held.tile.x, held.tile.z], "median_ms": median, "min_ms": times[0],
                    "end_distance_m": ((x + 32.0 - f64::from(end[0])).hypot(z + 32.0 - f64::from(end[1]))),
                    "stats": format!("{:?}", out[0].stats), "walls": out[0].walls.len(),
                    "seams": out[0].seams.len(), "graded": out[0].graded,
                })
            );
        }
        return;
    }
}

// T65 option (c) spike (`ROAD-112` round G2): `METRUM_DRAG_CASE`'s stroke `METRUM_DRAG_ATTEMPT`
// (`kuopio_03` attempt 8 by default, the drag probe's junction frames), its case's earlier
// strokes committed first, dragged as `benchmark_kuopio_graded_drags` drags it with
// `METRUM_CUT_SPIKE` set: each frame's `cut` record (`graded_stage::cut_spike`).
#[test]
#[ignore = "manual T65 (c) spike: METRUM_CUT_SPIKE=1 cargo test --release --lib t65_cut_spike_kuopio -- --ignored --nocapture"]
fn t65_cut_spike_kuopio() {
    let manifest = kuopio_manifest();
    let case_id = std::env::var("METRUM_DRAG_CASE").unwrap_or_else(|_| "kuopio_03".into());
    let attempt: i64 = std::env::var("METRUM_DRAG_ATTEMPT")
        .ok()
        .and_then(|attempt| attempt.parse().ok())
        .unwrap_or(8);
    let case = manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["case_id"] == case_id.as_str())
        .expect("the case");
    let mut core = kuopio_source_core();
    for stroke in case["segments"].as_array().unwrap() {
        if stroke["attempt"].as_i64() != Some(attempt) {
            commit_recorded_stroke(&mut core, stroke);
            continue;
        }
        let record = graded_drag(&mut core, stroke);
        for frame in record["frames"].as_array().unwrap() {
            eprintln!("T65_CUT_FRAME {}", serde_json::json!({
                "pose": frame["pose"], "pending": frame["pending"], "frame_ms": frame["frame_ms"],
                "cut": frame["cut"],
            }));
            assert_eq!(frame["cut"]["open_outside"].as_u64().unwrap_or(0), 0, "{frame}");
        }
        return;
    }
    panic!("no stroke {attempt} in {case_id}");
}

// One recorded stroke as the drags and clicks of `drag_and_click`, then committed again (see
// `benchmark_kuopio_graded_drags`); the poses' ends at the heights the road tool picks.
fn graded_drag(core: &mut SimCore, stroke: &serde_json::Value) -> serde_json::Value {
    use super::graded_stage::drag_and_click;
    let ends =
        ["start_xz", "end_xz"].map(|key| [0, 1].map(|i| stroke[key][i].as_f64().unwrap() as f32));
    let lanes = ["fwd_lanes", "bkw_lanes"].map(|key| stroke[key].as_i64().unwrap() as i32);
    core.precompute_road_mesh_data();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let count = super::graded_stage::drag_pose_count();
    let poses: Vec<_> = (1..=count)
        .map(|step| {
            let u = step as f32 / count as f32;
            let end = [0, 1].map(|i| ends[0][i] + (ends[1][i] - ends[0][i]) * u);
            road_tool_points(core, [ends[0], end])
        })
        .collect();
    let record = drag_and_click(core, &poses, lanes);
    core.benchmark_mode = true;
    commit_recorded_stroke(core, stroke);
    record
}

// `TERRAIN-07-A` `T2` (c): the conflict walls on Kuopio and the five worst sites by wall height.
// With `METRUM_CONFLICT_DUMP_DIR` set, each site's graded samples, seams and top triangles are
// written there as `site-<rank>.json` for renders.
#[test]
#[ignore = "manual Kuopio graded-wall census"]
fn kuopio_wall_sites() {
    use crate::simulation::terrain::graded::tests::{dump_site, wall_sites};
    let mut core = test_core();
    core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    core.precompute_road_mesh_data();
    let (terrain, roadbed) = (&core.heightmap, &core.transit_network.roadbed);
    let sites = wall_sites(terrain, roadbed, 5);
    eprintln!("GRADED_WALLS {}", serde_json::json!({"fixture": "kuopio", "walls": sites}));
    if let Some(dir) = std::env::var_os("METRUM_CONFLICT_DUMP_DIR") {
        for (rank, site) in sites["sites"].as_array().unwrap().iter().enumerate() {
            let (x, z) = (site["x"].as_f64().unwrap(), site["z"].as_f64().unwrap());
            let path = std::path::Path::new(&dir).join(format!("site-{}.json", rank + 1));
            dump_site(terrain, roadbed, x, z, &path);
        }
    }
}

// `TERRAIN-07-C` (`T2` (c)): the conflict wall of the reference save (round 4's one site, where
// two roads leave node 50 at the 1:3 limit and the lower one is walled up to 0.37 m on the
// 18,000 m, 10 m world; 0.24 m on the shipped 8 m ground since grid alignment A4b) closes the
// step at every walled seam point, sampled every 5 cm.
#[test]
fn kuopio_conflict_wall_closes_the_step() {
    use crate::simulation::terrain::graded::{Level, TileKey, bake_tiles};
    let mut core = test_core();
    core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    core.precompute_road_mesh_data();
    let site = [-16.3, 1182.8];
    let (first, last) = (
        TileKey::at(site[0] - 40.0, site[1] - 40.0),
        TileKey::at(site[0] + 40.0, site[1] + 40.0),
    );
    let tiles: Vec<TileKey> = (first.x..=last.x)
        .flat_map(|x| (first.z..=last.z).map(move |z| TileKey { x, z }))
        .collect();
    let mut payloads = Vec::new();
    bake_tiles(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &tiles,
        Level::Gl0,
        &mut payloads,
    )
    .unwrap();
    use crate::simulation::terrain::graded::site_tests::assert_walls_close_the_step;
    let (walled, highest) = assert_walls_close_the_step(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &payloads,
    );
    assert!(
        walled > 100 && (highest - 0.24).abs() < 0.01,
        "{walled} walled samples, highest {highest}"
    );
}

fn kuopio_manifest() -> serde_json::Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/placements.json",
    )))
    .unwrap()
}

// A core on the recorded session's source world, before any road.
fn kuopio_source_core() -> SimCore {
    let mut core = test_core();
    core.load_world_definition_internal(
        KUOPIO_SOURCE_WORLD,
        crate::simulation::vegetation::VegetationConfig::default(),
    )
    .unwrap();
    core
}

// A stroke's points at XZ `ends`, each at the height the road tool picks there: a road's surface
// where the end lies on one, else the ground. Roads in a cut or on a fill lie off the terrain,
// and an end at terrain height beside them would read as a bridge or tunnel.
fn road_tool_points(core: &mut SimCore, ends: [[f32; 2]; 2]) -> Vec<Vector3> {
    core.precompute_road_mesh_data();
    ends.map(|[x, z]| {
        Vector3::new(
            x,
            core.get_world_surface_height_internal(Vector2::new(x, z)),
            z,
        )
    })
    .to_vec()
}

// One recorded stroke's points: its recovered XZ ends at the road tool's heights.
fn recorded_stroke_points(core: &mut SimCore, stroke: &serde_json::Value) -> Vec<Vector3> {
    let ends =
        ["start_xz", "end_xz"].map(|key| [0, 1].map(|i| stroke[key][i].as_f64().unwrap() as f32));
    road_tool_points(core, ends)
}

// The Kuopio edits `TERRAIN-07-A` makes on the reference save, by place rather than edge id, so a
// re-recorded or replaced save keeps them (`ROAD-68` open question 38): each road's midpoint on
// the network recorded 2026-09-08 (its edges 43 and 69; the re-recorded save of `ROAD-68-K14`
// keeps every edge's id and midpoint).
// The dead end beside a 1:2 side slope, removed.
const KUOPIO_DEAD_END: [f32; 2] = [116.03, 1091.28];
// The road a T climbs a 1:4 hillside from, and the T's ends: its middle vertex, then 60 m up.
const KUOPIO_HILLSIDE_T: ([f32; 2], [[f32; 2]; 2]) = (
    [-1366.95, 2476.65],
    [[-1367.94, 2492.99], [-1427.83, 2489.35]],
);

// The live road whose midpoint lies nearest `midpoint`, asserted within 1 m. Test-only linear
// scan.
fn kuopio_edge_at(core: &SimCore, [x, z]: [f32; 2]) -> usize {
    let graph = &core.region_graph;
    let distance = |id: usize| {
        BuildingAllocator::sample_pos_on_edge(graph, id, 0.5).distance_to(Vector2::new(x, z))
    };
    let edge = (0..graph.edge_count())
        .filter(|&id| {
            let edge = graph.edge(id);
            !edge.deleted && edge.primary_type == TransitType::Road
        })
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .unwrap();
    assert!(
        distance(edge) < 1.0,
        "no road at {x}, {z}: edge {edge} is {} m off",
        distance(edge)
    );
    edge
}

// Commits one recorded stroke at the heights `recorded_stroke_points` picks.
fn commit_recorded_stroke(core: &mut SimCore, stroke: &serde_json::Value) {
    let points = recorded_stroke_points(core, stroke);
    commit_ready_with_lanes(
        core,
        points,
        stroke["fwd_lanes"].as_i64().unwrap() as i32,
        stroke["bkw_lanes"].as_i64().unwrap() as i32,
    );
}

// Replays one recorded Kuopio case on `core`, stroke by stroke through the commit at the heights
// `recorded_stroke_points` picks, and hands each committed stroke to `after_stroke` with the
// roadbed before it (an `O(1)` snapshot).
fn replay_kuopio_case(
    core: &mut SimCore,
    case: &serde_json::Value,
    mut after_stroke: impl FnMut(&serde_json::Value, &mut SimCore, &RoadbedSystem),
) {
    for stroke in case["segments"].as_array().unwrap() {
        let points = recorded_stroke_points(core, stroke);
        let before = core.transit_network.roadbed.snapshot();
        commit_ready_with_lanes(
            core,
            points,
            stroke["fwd_lanes"].as_i64().unwrap() as i32,
            stroke["bkw_lanes"].as_i64().unwrap() as i32,
        );
        after_stroke(stroke, core, &before);
    }
}

// Replays every recorded Kuopio case on the source world, stroke by stroke through the commit,
// and hands each committed stroke to `after_stroke`.
fn replay_kuopio_recorded_cases(
    mut after_stroke: impl FnMut(&str, &serde_json::Value, &mut SimCore),
) {
    let manifest = kuopio_manifest();
    for case in manifest["cases"].as_array().unwrap() {
        let case_id = case["case_id"].as_str().unwrap();
        let mut core = kuopio_source_core();
        replay_kuopio_case(&mut core, case, |stroke, core, _| {
            after_stroke(case_id, stroke, core)
        });
    }
}

// The recorded session in one world: every stroke the session accepted, once, in attempt order
// (the cases share their opening strokes), committed through the commit on the source world.
// The reference save is this world, saved (`ROAD-68` open question 38).
fn replay_kuopio_accepted_strokes_in_one_world(
    mut after_stroke: impl FnMut(&serde_json::Value, &mut SimCore),
) -> SimCore {
    let manifest = kuopio_manifest();
    let mut strokes: Vec<&serde_json::Value> = manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|case| case["segments"].as_array().unwrap())
        .filter(|stroke| stroke["original_accepted"].as_bool().unwrap())
        .collect();
    strokes.sort_by_key(|stroke| stroke["attempt"].as_i64().unwrap());
    strokes.dedup_by_key(|stroke| stroke["attempt"].as_i64().unwrap());
    let mut core = kuopio_source_core();
    for stroke in strokes {
        commit_recorded_stroke(&mut core, stroke);
        after_stroke(stroke, &mut core);
    }
    core
}

// Re-records the Kuopio reference save (`ROAD-68` open question 38): the recorded session's
// accepted strokes replayed in one world with today's code and saved with `save_game_settled`,
// at the camera and the header time the current save holds, so a re-record of the same city
// writes the same bytes (`ROAD-68-K16`). An interim reference until the user's new save replaces
// it; either save is then pinned by the steps roads.md lists under question 38.
//
// With `KUOPIO_RESAVE` set, nothing is replayed: the reference itself is loaded and saved again
// as the game saves, for a save format step that only adds tables (`docs/simulation.md`, format
// 135): the step's new tables are put into the reference first, then this writes it as the new
// build writes that city.
#[test]
#[ignore = "manual fixture recorder: rewrites benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"]
fn record_kuopio_reference_save() {
    let connection = rusqlite::Connection::open_with_flags(
        KUOPIO_REFERENCE_SAVE,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let saved_at_unix: i64 = connection
        .query_row("SELECT saved_at_unix FROM save_meta", [], |row| row.get(0))
        .unwrap();
    let camera = {
        connection
            .query_row(
                "SELECT pivot_x, pivot_y, pivot_z, yaw, pitch, distance, orthogonal FROM camera_state WHERE singleton = 1",
                [],
                |row| {
                    Ok(crate::simulation::save::SavedCameraState {
                        pivot: [row.get(0)?, row.get(1)?, row.get(2)?],
                        yaw: row.get(3)?,
                        pitch: row.get(4)?,
                        distance: row.get(5)?,
                        orthogonal: row.get(6)?,
                    })
                },
            )
            .ok()
    };
    drop(connection);
    let mut core = test_core();
    if std::env::var_os("KUOPIO_RESAVE").is_some() {
        core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    } else {
        let mut replayed = replay_kuopio_accepted_strokes_in_one_world(|_, _| {});
        // Saved once and loaded, so the load builds the lanes and their connections the
        // replay's bulk commits defer, then saved as the game saves.
        let path = temp_save_path("kuopio_reference");
        replayed
            .save_game_settled_at(path.to_str().unwrap(), None, saved_at_unix)
            .unwrap();
        core.load_game_internal(path.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
    }
    core.precompute_road_mesh_data();
    core.save_game_settled_at(KUOPIO_REFERENCE_SAVE, camera, saved_at_unix)
        .unwrap();
}

// Every recorded stroke commits and leaves every node solved. `kuopio_05` attempt 14 ends on a
// road beyond the stroke's first ring of incidence: the solve re-derives the link from that
// road's T to attempt 13's T and must pin it at the far T from all of that node's arms, which
// the plan's excerpt lacked, so the far T failed `MouthOffPlane` (`ROAD-68` open question 8).
#[test]
fn kuopio_recorded_strokes_commit_with_every_node_solved() {
    let mut profile_count = 0;
    replay_kuopio_recorded_cases(|case_id, stroke, core| {
        let roadbed = &core.transit_network.roadbed;
        assert!(
            roadbed.failed_nodes().is_empty(),
            "{case_id} attempt {}: {:?}",
            stroke["attempt"],
            roadbed.failed_nodes()
        );
        profile_count += core
            .region_graph
            .edges()
            .iter()
            .filter(|edge| !edge.deleted)
            .count();
    });
    assert_eq!(
        profile_count, 158,
        "must exercise every recorded checkpoint"
    );
}

// The fixed quality gates of the rendered replay (`placements.json`'s `quality_limits`) on every
// live edge's physical profile: offset from the source terrain at most 5 m, grade at most 1.0 (by
// the road grade rule's one grade, `grade::steepest_grade`) and pitch change at most 30 degrees
// per knot. One line per edge over a limit.
fn profile_quality_failures(core: &SimCore) -> Vec<String> {
    let mut failures = Vec::new();
    for (edge_idx, edge) in core.region_graph.edges().iter().enumerate() {
        if edge.deleted {
            continue;
        }
        let mut offset = 0.0_f32;
        let grade = crate::simulation::network::grade::steepest_grade(&edge.physical_geometry)
            .map_or(0.0, |steepest| steepest.grade);
        let mut pitch_change = 0.0_f32;
        let mut last_pitch: Option<f32> = None;
        for point in &edge.physical_geometry {
            let source =
                core.heightmap.sample_height_world(point.x, point.z);
            offset = offset.max((point.y - source).abs());
        }
        for span in edge.physical_geometry.windows(2) {
            let run = (span[1].x - span[0].x).hypot(span[1].z - span[0].z);
            let dy = span[1].y - span[0].y;
            if run == 0.0 {
                assert_eq!(dy, 0.0, "edge {edge_idx}: vertical road span {span:?}");
                continue;
            }
            let pitch = dy.atan2(run).to_degrees();
            if let Some(previous) = last_pitch {
                pitch_change = pitch_change.max((pitch - previous).abs());
            }
            last_pitch = Some(pitch);
        }
        if offset > 5.0 || grade > 1.0 || pitch_change > 30.0 {
            failures.push(format!(
                "edge {edge_idx}: offset {offset}, grade {grade}, pitch change {pitch_change}"
            ));
        }
    }
    failures
}

// The quality gates across every live edge after each recorded edit. Beside steep junctions
// three profiles left the ground by 5.08-5.76 m while the plane was sampled 12 m out inside
// wider mouths (`ROAD-68` open question 31). Under the 1:3 maximum grade, the arms the stroke
// solve cuts to the source-delta limit on ground steeper than 33% left it by up to 0.36 m in
// their junction blends (`kuopio_04` attempt 10, `kuopio_06` attempts 17 and 18, `kuopio_08`
// attempt 22) until the blends kept the same band (open question 39).
#[test]
fn kuopio_recorded_profiles_preserve_quality_limits() {
    let mut failures = Vec::new();
    replay_kuopio_recorded_cases(|case_id, stroke, core| {
        for failure in profile_quality_failures(core) {
            failures.push(format!("{case_id} attempt {} {failure}", stroke["attempt"]));
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// The same gates on the reference save's own network, which no replay reads. The save before
// `ROAD-68-K14` held the recorded session's profiles, from the stroke solve before 2026-09-09
// (one 16% clamp for every span, pinned ends), which every load keeps as saved (open question
// 8): edges 13 and 14 leapt 27.1 m and 23.7 m within 5.9 m from their dead ends onto a four-way
// 29.4 m above the ground, the five tallest walls of the `TERRAIN-07-A` wall census (`ROAD-68`
// open question 38). The re-recorded save holds today's profiles, inside the source band beside
// its junctions too (question 39).
#[test]
fn kuopio_saved_reference_profiles_preserve_quality_limits() {
    let mut core = test_core();
    core.load_game_internal(KUOPIO_REFERENCE_SAVE).unwrap();
    let failures = profile_quality_failures(&core);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn orthogonal_zoning_block_terrain_previews_and_commits() {
    orthogonal_zoning_block_at_angle(0.0);
}

#[test]
fn rotated_orthogonal_zoning_block_terrain_previews_and_commits() {
    for angle in [0.35, -0.55, 0.8, 2.2] {
        orthogonal_zoning_block_at_angle(angle);
    }
}

fn orthogonal_zoning_block_at_angle(angle: f64) {
    let u = glam::DVec2::new(angle.cos(), angle.sin());
    let v = u.perp();
    let rotate = |x, z| u * x + v * z;
    let mut core = test_core();
    core.benchmark_mode = false;
    core.config = WorldConfig::new(2048.0, 2048.0, 50.0, 10.0)
        .with_terrain_resolution(8.0);
    core.heightmap = TerrainSystem::from_world_config(&core.config);
    core.watermap = WaterSystem::from_world_config(&core.config);
    core.transit_network = TransitNetwork::new_for_world(&core.config);
    core.zoning = ZoningSystem::new(&core.config);
    core.pollution = PollutionSystem::new(&core.config);
    core.noise = NoiseSystem::new(&core.config);
    for segment in [
        [(-100.0, -200.0), (-100.0, 200.0)],
        [(-100.0, -150.0), (200.0, -150.0)],
        [(30.0, -150.0), (30.0, 150.0)],
        [(-100.0, 150.0), (30.0, 150.0)],
    ] {
        commit_ready(
            &mut core,
            segment
                .map(|(x, z)| {
                    let p = rotate(x, z);
                    Vector3::new(p.x as f32, 0.0, p.y as f32)
                })
                .to_vec(),
        );
    }
    let corner = rotate(30.0, -150.0);
    let junction = core
        .region_graph
        // On the ground less the kerb step (`TERRAIN-77`).
        .find_node_within(
            Vector3::new(
                corner.x as f32,
                -crate::simulation::network::roadbed::CURB_STEP_HEIGHT_M,
                corner.y as f32,
            ),
            0.001,
        )
        .unwrap();
    if angle == 0.0 {
        assert_eq!(core.region_graph.node(junction).pos.x, 30.0);
    }
    let path = temp_save_path("orthogonal_road_frames");
    core.save_game_internal(path.to_str().unwrap(), None)
        .unwrap();
    let before: Vec<_> = core
        .zoning
        .cells
        .saved_road_alignments()
        .into_iter()
        .filter(|(id, _)| !core.region_graph.edge(*id).deleted)
        .map(|(_, alignment)| serde_json::to_value(alignment).unwrap())
        .collect();
    let original = assert_orthogonal_block_cells(&mut core, angle);
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    let after: Vec<_> = core
        .zoning
        .cells
        .saved_road_alignments()
        .into_iter()
        .map(|(_, alignment)| serde_json::to_value(alignment).unwrap())
        .collect();
    assert_eq!(after, before, "road choices survive compacted edge ids");
    assert!(core.prepare_cell_chunk_internal((0, -1)));
    assert!(core.prepare_cell_chunk_internal((-1, 0)));
    assert_eq!(
        assert_orthogonal_block_cells(&mut core, angle),
        original,
        "cold reload and different viewport order retain exact geometry"
    );
}

fn assert_orthogonal_block_cells(
    core: &mut SimCore,
    angle: f64,
) -> Vec<(crate::simulation::zoning::cells::GridFrame, i32, i32)> {
    let u = glam::DVec2::new(angle.cos(), angle.sin());
    let v = u.perp();
    let preview = core.preview_cell_selection_internal(
        crate::simulation::zoning::cells::CellSelectionShape::Brush { radius_m: 600.0 },
        &[glam::DVec2::ZERO],
    );
    assert!(!preview.selection.cells.is_empty());
    let mut frame = None;
    let mut missing = Vec::new();
    let mut mismatched = Vec::new();
    // The block's whole interior, its four corner cells included (`ZONE-16`).
    for x in 0..12 {
        for y in 0..29 {
            let point = u * (-90.0 + x as f64 * 10.0) + v * (-140.0 + y as f64 * 10.0);
            let Some(cell) = core.zoning.cells.pick(point) else {
                missing.push((x, y));
                continue;
            };
            if *frame.get_or_insert(cell.grid) != cell.grid {
                mismatched.push((x, y, cell.grid));
            }
        }
    }
    assert!(
        missing.is_empty() && mismatched.is_empty(),
        "block angle {angle}: missing={missing:?}, different grids={mismatched:?}, frames={:?}",
        core.zoning.cells.saved_frames().collect::<Vec<_>>()
    );
    let mut cells: Vec<_> = preview
        .selection
        .cells
        .into_iter()
        .map(|key| (core.zoning.cells.frame(key.grid).unwrap(), key.x, key.y))
        .collect();
    cells.sort_unstable();
    cells
}

#[test]
fn branch_from_existing_t_compiles_four_way_junction_on_flat_and_slope() {
    // The sloped benchmark leg ending at (-70.6, -44.4) put a shared carriageway vertex on
    // an exact half-millimetre height; f32 rounding split its bands into a false conflict.
    for slope_end_m in [0.0, 6.4] {
        let mut core = test_core();
        core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
            .unwrap();
        core.slope_terrain_internal(
            Vector2::ZERO,
            256.0,
            Vector2::new(-128.0, 0.0),
            0.0,
            Vector2::new(128.0, 0.0),
            slope_end_m,
            20.0,
        );
        let surface = |core: &SimCore, x: f32, z: f32| {
            Vector3::new(
                x,
                core.get_world_surface_height_internal(Vector2::new(x, z)),
                z,
            )
        };
        for ((ax, az), (bx, bz)) in [((-110.0, 0.0), (110.0, 0.0)), ((-65.0, 0.0), (-65.0, 60.0))] {
            let points = vec![surface(&core, ax, az), surface(&core, bx, bz)];
            assert!(
                core.add_road_internal_with_snap(points, 1, 1, true)
                    .committed
            );
        }
        core.precompute_road_mesh_data();
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        let snapshot = road_tool_snapshot_from_core(&core).unwrap();
        for step in 0..16 {
            let angle = std::f32::consts::TAU * step as f32 / 16.0;
            let (x, z) = (-60.0 + 15.0 * angle.cos(), -55.0 + 15.0 * angle.sin());
            let (_, validation) = snapshot.validate(&RoadPreviewRequest {
                surface_generation: snapshot.surface_generation,
                points: vec![surface(&core, -65.0, 0.0), surface(&core, x, z)],
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: true,
                profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                median: None,
                parking: crate::simulation::network::graph::RoadParking::NONE,
                attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            });
            assert!(
                validation.is_valid,
                "slope {slope_end_m} leg end ({x}, {z}): {validation:?}"
            );
        }
    }
}

// A west border trunk and `background` roads in render patches 500 m and more east of it,
// built in bulk and
// finished with the world terrain refresh, as the populated-city fixture and the in-game
// benchmark city build their roads (`ROAD-68-D` part 6).
fn bulk_trunk_world(background: usize) -> SimCore {
    let mut core = SimCore::new(WorldConfig::new(1536.0, 1536.0, 40.0, 10.0));
    core.precompute_road_mesh_data();
    core.transit_network.bulk_load = true;
    let edge_x = core.heightmap.half_world_extents().0 - 1.0;
    let mut add = |(x0, z0): (f32, f32), (x1, z1): (f32, f32)| {
        let outcome = core.add_road_internal(
            vec![Vector3::new(x0, 0.0, z0), Vector3::new(x1, 0.0, z1)],
            1,
            1,
        );
        assert!(outcome.committed, "{}", core.last_road_timing);
    };
    add((-edge_x, 0.0), (-300.0, 0.0));
    for k in 0..background {
        let z = -600.0 + 150.0 * k as f32;
        add((300.0, z), (700.0, z));
    }
    let core_ref = &mut core;
    core_ref
        .transit_network
        .finalize_bulk_load(&mut core_ref.region_graph, &mut core_ref.allocator);
    core.fit_lanes_to_road_surface();
    core.subsume_world_scale_road_changes();
    core.bump_global_terrain_payload_generation();
    core
}

// The graded tiles one T-branch commit on the trunk bakes.
fn tiles_graded_by_trunk_branch(core: &mut SimCore) -> Vec<(i32, i32)> {
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: vec![
                Vector3::new(-500.0, 0.0, 0.0),
                Vector3::new(-500.0, 0.0, 120.0),
            ],
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    let tiles = core.last_graded_tiles.as_ref().expect("the tiles bake");
    tiles
        .tiles()
        .iter()
        .map(|held| (held.tile.x, held.tile.z))
        .collect()
}

// The first commit after a world-scale road build grades only the terrain its own edit changed:
// roads built elsewhere before it (bulk load, load) are the world refresh's, not the commit's,
// so the tiles it stages do not grow with the city (`ROAD-68-D` part 6, the graded tiles since
// `TERRAIN-07-E`). Before, the roadbed kept every compile's changed piece bounds until a road
// edit took them, and the first commit at 100k residents graded every road patch of the city.
#[test]
fn the_first_commit_builds_only_its_own_terrain_as_the_city_grows() {
    let alone = tiles_graded_by_trunk_branch(&mut bulk_trunk_world(0));
    let in_city = tiles_graded_by_trunk_branch(&mut bulk_trunk_world(5));
    assert!(!alone.is_empty(), "the T must build the terrain around it");
    assert_eq!(
        alone, in_city,
        "background roads must not add terrain to the commit"
    );
}
