// SPDX-License-Identifier: GPL-3.0-or-later

//! Isolated populated-city planning benchmark; fixture construction is never timed.

use super::*;
use crate::nodes::sim::core::RoadEditPlan;
use crate::simulation::network::graph::SidewalkSides;
use godot::prelude::Vector2;
use std::time::Instant;
use crate::simulation::buildings::allocator::LandId;

mod memory;

// The measured stroke: the T's side road on flat ground, a tunnel through the hill south of the
// T, a road over that tunnel (`ROAD-61` round R8h), or a road under a bridge south of the T on
// flat ground (`ROAD-99`), or a road climbing from the ground to join that bridge mid-span
// (`ROAD-99` follow-up B1), or the T's side road with a 3 m kerbed grass median (`ROAD-80`) or
// with its one sidewalk on the left (`ROAD-107`); or no stroke: the T's side road, drawn, widened
// in place or given that median in place (`ROAD-80`), or that one side in place; or a stroke
// joined to a bare ring south of the T (`ROAD-62` round R7d); or a side road into the street 5 m
// from an empty joint, which dissolves (`ROAD-118` round JS2); or a side road into the street 5 m
// short of its dead end, whose stub goes, or 6 m from a T, which it joins (round JS3); or a road
// whose end makes a corner with the street's dead end, or that passes it, a T (round JS5c).
#[derive(Clone, Copy, PartialEq)]
enum Measured {
    Ground,
    SelfCrossing,
    Dissolve,
    StubGoes,
    EndJoin,
    Touching,
    Corner,
    Passing,
    Tunnel,
    OverTunnel,
    UnderBridge,
    JoinBridge,
    Divided,
    OneSided,
    LaneEdit,
    MedianEdit,
    TypeEdit,
    SideEdit,
    SidewalkWidthEdit,
    FootpathWidthEdit,
    PocketEdit,
    PocketStroke,
    Conversion,
    RingJoin,
    Zebra,
}

// The median of the divided measurements (`ROAD-80`).
const GRASS: crate::simulation::network::graph::RoadMedian =
    crate::simulation::network::graph::RoadMedian {
        style: crate::simulation::network::graph::MedianStyle::KerbedGrass,
        width_m: 3.0,
    };

// The one-sided measurements' road type (`ROAD-107`): the default's, its sidewalk on the left.
fn one_sided() -> crate::simulation::network::road_types::RoadAttributes {
    crate::simulation::network::road_types::RoadAttributes::new(50, SidewalkSides::LEFT, true)
}

#[derive(Clone, Copy, PartialEq)]
enum CellScenario {
    None,
    Placement,
    Snapshot,
    Memory,
}

#[test]
#[ignore = "unprofiled scaling measurement; run alone with --release --ignored --nocapture"]
fn populated_road_plan_scaling() {
    measure_populated_road_plan_scaling(false, false, false, CellScenario::None, Measured::Ground);
}

#[test]
#[ignore = "unprofiled crossing locality; run alone with --release --ignored --nocapture"]
fn populated_self_crossing_road_plan_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::SelfCrossing,
    );
}

#[test]
#[ignore = "unprofiled edit locality; run alone with --release --ignored --nocapture"]
fn populated_zebra_scaling() {
    crate::debug::work::set_city_checks(false);
    measure_populated_road_plan_scaling(false, false, false, CellScenario::None, Measured::Zebra);
    crate::debug::work::set_city_checks(true);
}

// `ROAD-118` round JS2 locality: a side road into the street 5 m from the joint where the street
// runs on, refused as drawn and planned again with the joint dissolved, as the remote city grows.
#[test]
#[ignore = "unprofiled dissolving-joint planning locality; run alone with --release --ignored --nocapture"]
fn populated_dissolving_road_plan_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::Dissolve,
    );
}

// `ROAD-118` round JS3 locality: a side road into the street 5 m short of its dead end, refused
// as drawn and planned again with the stub removed, as the remote city grows.
#[test]
#[ignore = "unprofiled stub-removal planning locality; run alone with --release --ignored --nocapture"]
fn populated_stub_road_plan_scaling() {
    measure_populated_road_plan_scaling(false, false, false, CellScenario::None, Measured::StubGoes);
}

// `ROAD-118` round JS3 locality: a side road into the street 6 m east of a T, refused as drawn
// and planned again with its end joined to the T, as the remote city grows.
#[test]
#[ignore = "unprofiled end-join planning locality; run alone with --release --ignored --nocapture"]
fn populated_joining_road_plan_scaling() {
    measure_populated_road_plan_scaling(false, false, false, CellScenario::None, Measured::EndJoin);
}

// `ROAD-118` round JS4a locality: a side road from the south ending 6 m short of the street's
// centreline, its cap on the street's side, carried on to the street and joined as a T, as the
// remote city grows.
#[test]
#[ignore = "unprofiled touching-end planning locality; run alone with --release --ignored --nocapture"]
fn populated_touching_road_plan_scaling() {
    measure_populated_road_plan_scaling(false, false, false, CellScenario::None, Measured::Touching);
}

// `ROAD-118` round JS5c locality: a road from the south ending 6 m east of the street's dead end
// and 6 m south of its line, its cap over the end's: the street grows 6 m on to the corner where
// the lines meet, as the remote city grows.
#[test]
#[ignore = "unprofiled corner planning locality; run alone with --release --ignored --nocapture"]
fn populated_corner_road_plan_scaling() {
    measure_populated_road_plan_scaling(false, false, false, CellScenario::None, Measured::Corner);
}

// `ROAD-118` round JS5c locality: a road running north 6 m east of the street's dead end, its side
// over the end's cap: the street grows 6 m on to it, a T, as the remote city grows.
#[test]
#[ignore = "unprofiled passing planning locality; run alone with --release --ignored --nocapture"]
fn populated_passing_road_plan_scaling() {
    measure_populated_road_plan_scaling(false, false, false, CellScenario::None, Measured::Passing);
}

// `ROAD-61` locality: a tunnel stroke through a hill beside the measured T, planned as the
// remote city grows.
#[test]
#[ignore = "unprofiled tunnel planning locality; run alone with --release --ignored --nocapture"]
fn populated_tunnel_road_plan_scaling() {
    measure_populated_road_plan_scaling(false, false, false, CellScenario::None, Measured::Tunnel);
}

// `ROAD-61` round R8h locality: a road over that tunnel, crossing its bore on the hill, planned as
// the remote city grows.
#[test]
#[ignore = "unprofiled road-over-tunnel planning locality; run alone with --release --ignored --nocapture"]
fn populated_road_over_tunnel_plan_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::OverTunnel,
    );
}

// `ROAD-99` locality: a road on the ground passing under a bridge 6 m over it, planned as the
// remote city grows.
#[test]
#[ignore = "unprofiled road-under-bridge planning locality; run alone with --release --ignored --nocapture"]
fn populated_road_under_bridge_plan_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::UnderBridge,
    );
}

// `ROAD-99` follow-up B1 locality: a road from the ground joining that bridge mid-span, which
// splits the bridge, planned as the remote city grows.
#[test]
#[ignore = "unprofiled mid-span bridge join locality; run alone with --release --ignored --nocapture"]
fn populated_bridge_join_plan_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::JoinBridge,
    );
}

// `ROAD-80` locality: the T's side road drawn with a 3 m kerbed grass median, planned as the
// remote city grows.
#[test]
#[ignore = "unprofiled divided-stroke planning locality; run alone with --release --ignored --nocapture"]
fn populated_divided_road_plan_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::Divided,
    );
}

// `ROAD-80` locality: the T's side road given a 3 m kerbed grass median in place.
#[test]
#[ignore = "unprofiled in-place median edit locality; run alone with --release --ignored --nocapture"]
fn populated_median_edit_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::MedianEdit,
    );
}

// `ROAD-107` locality: the T's side road drawn with one sidewalk, planned as the remote city grows.
#[test]
#[ignore = "unprofiled one-sided road planning locality; run alone with --release --ignored --nocapture"]
fn populated_one_sided_road_plan_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::OneSided,
    );
}

// `ROAD-107` locality: the T's side road's right sidewalk removed in place: its lanes rebuilt on
// one side, the walkers and entrances of that side moved.
#[test]
#[ignore = "unprofiled in-place sidewalk side edit locality; run alone with --release --ignored --nocapture"]
fn populated_road_side_edit_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::SideEdit,
    );
}

// Widen just the left sidewalk of the T's side road, with the right at 1.5 m.
#[test]
#[ignore = "unprofiled sidewalk width edit locality; run alone with --release --ignored --nocapture"]
fn populated_sidewalk_width_edit_scaling() {
    // The detached background sites are synthetic. As for the ring-join timing,
    // exclude the test-only whole-city attachment comparison from the measurements.
    crate::debug::work::set_city_checks(false);
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::SidewalkWidthEdit,
    );
    crate::debug::work::set_city_checks(true);
}

// The same fixed local T and remote city, with a 2 m walkway as its side arm.
#[test]
#[ignore = "unprofiled walkway width edit locality; run alone with --release --ignored --nocapture"]
fn populated_footpath_width_edit_scaling() {
    crate::debug::work::set_city_checks(false);
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::FootpathWidthEdit,
    );
    crate::debug::work::set_city_checks(true);
}

// `ROAD-101` locality: the T's side road given a rural road type's attributes in place: its
// sidewalks off and 80 km/h (lanes rebuilt without sidewalks, the routing cost recomputed).
#[test]
#[ignore = "unprofiled in-place road type edit locality; run alone with --release --ignored --nocapture"]
fn populated_road_type_edit_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::TypeEdit,
    );
}

#[test]
#[ignore = "unprofiled in-place lane edit locality; run alone with --release --ignored --nocapture"]
fn populated_lane_edit_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::LaneEdit,
    );
}

// `ROAD-62` round R7b: the T converted to a 36 m ring.
#[test]
#[ignore = "unprofiled roundabout conversion locality; run alone with --release --ignored --nocapture"]
fn populated_roundabout_conversion_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::Conversion,
    );
}

// `ROAD-62` round R7d: a 1 + 1 stroke joined to a bare 36 m ring near none of its nodes.
#[test]
#[ignore = "unprofiled ring join locality; run alone with --release --ignored --nocapture"]
fn populated_ring_join_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::RingJoin,
    );
}

#[test]
#[ignore = "unprofiled ROAD-128 hover locality; run alone with --release --ignored --nocapture"]
fn populated_road_type_pocket_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::PocketStroke,
    );
}

// `ROAD-95` round R5a2: a 40 m right turn pocket on the T's side road at the T.
#[test]
#[ignore = "unprofiled turn pocket edit locality; run alone with --release --ignored --nocapture"]
fn populated_pocket_edit_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::None,
        Measured::PocketEdit,
    );
}

#[test]
#[ignore = "unprofiled field reservation scaling; run alone with --release --ignored --nocapture"]
fn populated_field_road_plan_scaling() {
    measure_populated_road_plan_scaling(false, false, true, CellScenario::None, Measured::Ground);
}

#[test]
#[ignore = "unprofiled paved-site scaling measurement; run alone with --release --ignored --nocapture"]
fn populated_paved_road_plan_scaling() {
    measure_populated_road_plan_scaling(true, false, false, CellScenario::None, Measured::Ground);
}

#[test]
#[ignore = "unprofiled cached zoning feasibility scaling; run alone with --release --ignored --nocapture"]
fn populated_zoning_feasibility_scaling() {
    measure_populated_road_plan_scaling(true, true, false, CellScenario::None, Measured::Ground);
}

#[test]
#[ignore = "matched populated cell-reservation planning locality; run without competing work"]
fn populated_cell_road_plan_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::Placement,
        Measured::Ground,
    );
}

#[test]
#[ignore = "snapshot component diagnostic; run release alone without profiling"]
fn populated_cell_snapshot_scaling() {
    measure_populated_road_plan_scaling(
        false,
        false,
        false,
        CellScenario::Snapshot,
        Measured::Ground,
    );
}

fn measure_populated_road_plan_scaling(
    paved: bool,
    zoning_only: bool,
    fields: bool,
    scenario: CellScenario,
    measured: Measured,
) {
    let tunnel = measured == Measured::Tunnel;
    let mut memory_phase = 0;
    let mut previous_memory_products = None;
    let mut previous_mesh_products = None;
    if scenario == CellScenario::Memory {
        memory::calibrate(&mut memory_phase);
    }
    let cells = scenario != CellScenario::None;
    let mut core = test_core();
    if matches!(measured, Measured::Tunnel | Measured::OverTunnel) {
        // A 1:4 cone hill 25 m high south of the T: the measured stroke tunnels through it, or
        // crosses over the tunnel through it.
        let terrain = &mut core.heightmap;
        for gz in 0..terrain.height {
            for gx in 0..terrain.width {
                let (x, z) = terrain.grid_to_world_coords(gx, gz);
                if x.abs() > 110.0 || (z + 200.0).abs() > 110.0 {
                    continue;
                }
                let height = (0.25 * (100.0 - x.hypot(z + 200.0))).max(0.0);
                terrain.set_height(gx, gz, height);
            }
        }
        core.refresh_road_terrain_inputs();
    }
    road_terrain_plan::commit_ready(
        &mut core,
        vec![Vector3::new(-96.0, 0.0, 0.0), Vector3::new(96.0, 0.0, 0.0)],
    );
    if measured == Measured::Dissolve {
        // The street runs on east of its end: an empty joint at x 96.
        road_terrain_plan::commit_ready(
            &mut core,
            vec![Vector3::new(96.0, 0.0, 0.0), Vector3::new(150.0, 0.0, 0.0)],
        );
        core.precompute_road_mesh_data();
    }
    if measured == Measured::EndJoin {
        // A T at x 60, its side street north.
        road_terrain_plan::commit_ready(
            &mut core,
            vec![Vector3::new(60.0, 0.0, 0.0), Vector3::new(60.0, 0.0, 60.0)],
        );
        core.precompute_road_mesh_data();
    }
    let in_place = matches!(
        measured,
        Measured::LaneEdit
            | Measured::MedianEdit
            | Measured::TypeEdit
            | Measured::SideEdit
            | Measured::SidewalkWidthEdit
            | Measured::FootpathWidthEdit
            | Measured::PocketEdit
            | Measured::Conversion
            | Measured::RingJoin
            | Measured::Zebra
    );
    if in_place {
        let points = vec![Vector3::new(0.0, 0.0, -80.0), Vector3::new(0.0, 0.0, 0.0)];
        if measured == Measured::FootpathWidthEdit {
            road_terrain_plan::commit_ready_with_lanes(&mut core, points, 0, 0);
        } else {
            road_terrain_plan::commit_ready(&mut core, points);
        }
        core.precompute_road_mesh_data();
    }
    let mut previous_lane_products = None;
    if matches!(
        measured,
        Measured::OverTunnel | Measured::UnderBridge | Measured::JoinBridge
    ) {
        // The tunnel the measured road crosses over, or the bridge it passes under or joins.
        let (points, tunnel) = if measured == Measured::OverTunnel {
            let points = [(0.0, -320.0), (0.0, -80.0)].map(|(x, z)| Vector3::new(x, 0.0, z));
            (points, true)
        } else {
            let points = [(-30.0, -150.0), (30.0, -150.0)].map(|(x, z)| Vector3::new(x, 6.0, z));
            (points, false)
        };
        let outcome = core.commit_road(
            crate::nodes::sim::core::road_commit::RoadCommitRequest {
                points: points.to_vec(),
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: true,
                profile: crate::simulation::network::road_edit::RoadProfile::from_tunnel(tunnel),
                median: None,
                parking: crate::simulation::network::graph::RoadParking::NONE,
                attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                preview: None,
            },
            Instant::now(),
            Default::default(),
        );
        assert!(outcome.committed, "{}", outcome.rejection);
        core.precompute_road_mesh_data();
    }
    let asset = register_test_asset(&mut core.allocator, "scaling_site", ZoneType::Residential);
    if paved {
        let mut manifest = core
            .allocator
            .registry
            .get(&asset)
            .unwrap()
            .manifest
            .clone();
        // Only the fixed four local sites are paved; remote records retain the matched baseline.
        manifest.asset_id = "scaling_paved_site".into();
        manifest.site_surfaces = toml::from_str::<AssetManifest>(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../benchmarks/fixtures/kuopio-terrain/building-site.toml"
        )))
        .unwrap()
        .site_surfaces;
        core.allocator
            .registry
            .register("test", manifest, String::new());
    }
    add_test_complete_building(&mut core, asset, ZoneType::Residential);
    let template = core.allocator.buildings[0].clone();
    // Four unchanged occupied sites flank the measured T. These exercise real site
    // grading and parcel dependencies, even when the remote population is empty.
    core.allocator.buildings.clear();
    for x in [-72.0, -24.0, 24.0, 72.0] {
        let mut building = template.clone();
        if paved {
            building.asset_id = "test:scaling_paved_site".into();
        }
        building.center_x = x;
        building.center_y = 32.0;
        building.frontage_t = (x + 96.0) / 192.0;
        building.facing_dir = Vector2::new(0.0, -1.0);
        building.width_cells = 1;
        building.depth_cells = 1;
        if paved {
            building.width_cells = 2;
            building.depth_cells = 2;
        }
        building.occupancy = 6;
        insert_populated_site(&mut core, building);
    }
    let edge_template = core.region_graph.edge(0).clone();
    // The first remote street's id: after the street's extension where it has one.
    let background_base = if matches!(measured, Measured::Dissolve | Measured::EndJoin) {
        core.region_graph.edge_count()
    } else {
        1
    };
    let mut background_roads = 0;
    let mut previous_preview: Option<Vec<Vector3>> = None;
    let mut initial_site_solves = None;
    let mut background_cells = 0;
    let cell_grid = if cells {
        use crate::simulation::zoning::cells::{CellBounds, CellSelectionShape, GridFrame};
        use glam::DVec2;
        core.zoning.generate_cells(
            &core.region_graph,
            CellBounds {
                min: DVec2::splat(-200.0),
                max: DVec2::splat(200.0),
            },
            |_| false,
        );
        let selection = core
            .zoning
            .cells
            .select(CellSelectionShape::Cell, &[DVec2::new(55.0, -12.0)]);
        assert!(!selection.cells.is_empty());
        core.zoning.paint_cells(&selection, 1, |_| false).unwrap();
        let grid = core.zoning.cells.saved_frames().count() as u64 + 1;
        assert!(
            core.zoning
                .cells
                .restore_saved_frame(grid, GridFrame::new(DVec2::ZERO, DVec2::X, 10.0).unwrap())
        );
        grid
    } else {
        0
    };
    if fields {
        core.allocator.field_clearance_mut().set(
            0,
            &[
                Vector2::new(100.0, 60.0),
                Vector2::new(120.0, 60.0),
                Vector2::new(120.0, 80.0),
                Vector2::new(100.0, 80.0),
            ],
        );
    }
    for remote_buildings in [
        0usize,
        1_000,
        10_000,
        if matches!(measured, Measured::PocketStroke | Measured::SelfCrossing) {
            30_000
        } else {
            100_000
        },
    ] {
        // Detached fixture insertion uses indexed graph/parcel mutators. Each remote
        // street fronts a row of 256 lots, outside the measured edit's neighborhood.
        let target_roads = remote_buildings.div_ceil(256);
        while background_roads < target_roads {
            let x = -8204.0;
            let z = 1014.0 + background_roads as f32 * 20.0;
            let mut edge = edge_template.clone();
            edge.geometry = vec![Vector3::new(x, 0.0, z), Vector3::new(x + 6144.0, 0.0, z)];
            edge.physical_geometry = edge.geometry.clone();
            edge.start_node = core
                .region_graph
                .add_node(edge.geometry[0], NodeType::Junction);
            edge.end_node = core
                .region_graph
                .add_node(edge.geometry[1], NodeType::Junction);
            edge.start_clip = 0.0;
            edge.end_clip = 0.0;
            edge.physical_length = 6144.0;
            let id = core.region_graph.add_edge(edge);
            core.transit_network.roadbed.mark_edge_dirty(id);
            background_roads += 1;
        }
        while core.allocator.buildings.len() < remote_buildings + 4 {
            let index = core.allocator.buildings.len() - 4;
            let mut building = template.clone();
            building.center_x = -8192.0 + (index % 256) as f32 * 24.0;
            building.center_y = 1024.0 + (index / 256) as f32 * 20.0;
            building.width_cells = 1;
            building.depth_cells = 1;
            building.facing_dir = Vector2::new(0.0, -1.0);
            building.edge_idx = background_base + index / 256;
            building.frontage_t = ((index % 256) as f32 * 24.0 + 12.0) / 6144.0;
            // ROAD-128 holds roughly 30k agents at the largest tier, like commit locality.
            building.occupancy =
                if matches!(measured, Measured::PocketStroke | Measured::SelfCrossing) {
                    1
                } else {
                    6
                };
            if fields {
                let p = Vector2::new(building.center_x, building.center_y + 12.0);
                core.allocator.field_clearance_mut().set(
                    index + 4,
                    &[
                        p,
                        p + Vector2::new(8.0, 0.0),
                        p + Vector2::new(8.0, 4.0),
                        p + Vector2::new(0.0, 4.0),
                    ],
                );
            }
            insert_populated_site(&mut core, building);
        }
        if cells {
            // Reserved cells occupy separate distant land, outside the background parcels.
            for index in background_cells..remote_buildings {
                assert!(core.zoning.cells.restore_saved_cell(
                    crate::simulation::zoning::cells::CellKey {
                        grid: cell_grid,
                        x: 200 + (index % 700) as i32,
                        y: 200 + (index / 700) as i32,
                    },
                    1
                ));
            }
            background_cells = remote_buildings;
        }
        core.allocator.dirty_index = true;
        core.allocator
            .rebuild_building_site_clients(core.config.zone_cell_m);
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        core.precompute_road_mesh_data();
        assert!(core.transit_network.roadbed.is_current());
        if scenario == CellScenario::Memory {
            let products = memory::measure(&mut core, remote_buildings, &mut memory_phase);
            if let Some(previous) = &previous_memory_products {
                assert_eq!(
                    &products, previous,
                    "remote population changed local selections"
                );
            }
            previous_memory_products = Some(products);
            continue;
        }
        if scenario == CellScenario::Snapshot {
            measure_snapshot_components(&core, remote_buildings);
            continue;
        }
        if in_place {
            // Widened to 2 + 2, given the grass median at 1 + 1, or 1 + 1 without sidewalks at
            // 80 km/h.
            use crate::simulation::network::road_types::RoadAttributes;
            let section = match measured {
                Measured::LaneEdit => (2, 2, None, RoadAttributes::DEFAULT),
                Measured::MedianEdit => (1, 1, Some(GRASS), RoadAttributes::DEFAULT),
                Measured::SideEdit => (1, 1, None, one_sided()),
                Measured::SidewalkWidthEdit => {
                    use crate::simulation::network::graph::SidewalkWidths;
                    let widths = SidewalkWidths::new(4.0, 1.5).unwrap();
                    (
                        1,
                        1,
                        None,
                        RoadAttributes::DEFAULT.with_sidewalk_widths(widths),
                    )
                }
                Measured::FootpathWidthEdit => (
                    0,
                    0,
                    None,
                    RoadAttributes {
                        footpath_width_m: 5.0,
                        ..RoadAttributes::new(50, SidewalkSides::NONE, true)
                    },
                ),
                _ => (1, 1, None, RoadAttributes::new(80, SidewalkSides::NONE, true)),
            };
            let products = if measured == Measured::PocketEdit {
                measure_pocket_edit(&mut core, remote_buildings, background_roads)
            } else if measured == Measured::Conversion {
                measure_conversion(&mut core, remote_buildings, background_roads)
            } else if measured == Measured::RingJoin {
                measure_ring_join(&mut core, remote_buildings, background_roads)
            } else if measured == Measured::Zebra {
                measure_zebra(&mut core, remote_buildings, background_roads)
            } else {
                measure_lane_edit(&mut core, remote_buildings, background_roads, section)
            };
            if let Some(previous) = &previous_lane_products {
                assert_eq!(&products, previous, "remote state changed local products");
            }
            previous_lane_products = Some(products);
            continue;
        }
        if zoning_only {
            let geometry = core
                .zoning
                .preview_parcel_at(0.0, 16.0, 20.0, 20.0, &core.region_graph)
                .unwrap();
            let check = || {
                core.allocator.zoning_site_feasibility(
                    &geometry,
                    1,
                    &core.zoning,
                    &core.region_graph,
                    crate::simulation::buildings::allocator::BuildingSiteEnvironment {
                        road_surface: &core.transit_network.roadbed,
                        terrain: &core.heightmap,
                        parcels: None,
                    },
                )
            };
            let first = Instant::now();
            assert!(check().is_ok());
            let first_ms = first.elapsed().as_secs_f64() * 1000.0;
            let solves = core.allocator.site_feasibility_solve_count();
            assert_eq!(
                solves,
                *initial_site_solves.get_or_insert(solves),
                "remote edits repeated local geometry solving"
            );
            let mut samples = Vec::new();
            for _ in 0..300 {
                let start = Instant::now();
                std::hint::black_box(check()).unwrap();
                samples.push(start.elapsed().as_secs_f64() * 1e6);
            }
            samples.sort_by(f64::total_cmp);
            println!(
                "ZONING_FEASIBILITY_SCALING {}",
                serde_json::json!({
                    "remote_buildings": remote_buildings, "remote_roads": background_roads,
                    "agents": core.agents.len(), "parcels": core.zoning.parcels().len(),
                    "first_or_revalidate_ms": first_ms, "warm_p50_us": samples[150], "warm_p95_us": samples[284],
                    "local_solves": solves, "samples": samples.len(), "rayon_threads": rayon::current_num_threads(),
                })
            );
            continue;
        }
        let snapshot_start = Instant::now();
        let snapshot = road_tool_snapshot_from_core(&core).unwrap();
        let snapshot_ms = snapshot_start.elapsed().as_secs_f64() * 1000.0;
        let mut samples = Vec::new();
        let mut status_samples = Vec::new();
        let mut preview_samples = Vec::new();
        let generation = core.road_tool_surface_generation;
        let points = match measured {
            Measured::Ground | Measured::Divided | Measured::OneSided | Measured::PocketStroke => {
                vec![Vector3::new(0.0, 0.0, -80.0), Vector3::new(0.0, 0.0, 0.0)]
            }
            Measured::Dissolve | Measured::StubGoes => {
                vec![Vector3::new(91.0, 0.0, -80.0), Vector3::new(91.0, 0.0, 0.0)]
            }
            Measured::EndJoin => {
                vec![Vector3::new(66.0, 0.0, -80.0), Vector3::new(66.0, 0.0, 0.0)]
            }
            Measured::Touching => {
                vec![
                    Vector3::new(30.0, 0.0, -80.0),
                    Vector3::new(30.0, 0.0, -6.0),
                ]
            }
            Measured::Corner => {
                vec![
                    Vector3::new(102.0, 0.0, -80.0),
                    Vector3::new(102.0, 0.0, -6.0),
                ]
            }
            Measured::Passing => {
                vec![
                    Vector3::new(102.0, 0.0, -80.0),
                    Vector3::new(102.0, 0.0, 60.0),
                ]
            }
            Measured::SelfCrossing => super::road_stroke_crossings::SELF_CROSSING
                .map(|p| Vector3::new(p.x, 0.0, p.y - 180.0))
                .to_vec(),
            Measured::Tunnel => vec![
                Vector3::new(0.0, 0.0, -320.0),
                Vector3::new(0.0, 0.0, -80.0),
            ],
            Measured::OverTunnel => vec![
                Vector3::new(-30.0, 0.0, -250.0),
                Vector3::new(30.0, 0.0, -250.0),
            ],
            Measured::UnderBridge => vec![
                Vector3::new(0.0, 0.0, -180.0),
                Vector3::new(0.0, 0.0, -120.0),
            ],
            Measured::JoinBridge => vec![
                Vector3::new(0.0, 0.0, -210.0),
                Vector3::new(0.0, 6.0, -150.0),
            ],
            Measured::LaneEdit
            | Measured::MedianEdit
            | Measured::TypeEdit
            | Measured::SideEdit
            | Measured::SidewalkWidthEdit
            | Measured::FootpathWidthEdit
            | Measured::PocketEdit
            | Measured::Conversion
            | Measured::RingJoin
            | Measured::Zebra => {
                unreachable!("measured by measure_lane_edit or its siblings")
            }
        };
        let request = || RoadPreviewRequest {
            parking: Default::default(),
            surface_generation: generation,
            points: points.clone(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::from_tunnel(tunnel),
            median: (measured == Measured::Divided).then_some(GRASS),
            attributes: if measured == Measured::OneSided {
                one_sided()
            } else {
                crate::simulation::network::road_types::RoadAttributes::DEFAULT
            },
        };
        if matches!(measured, Measured::PocketStroke | Measured::SelfCrossing) {
            let capture = Instant::now();
            let mut context = crate::nodes::sim::core::RoadPreviewContext::capture(snapshot);
            let capture_ms = capture.elapsed().as_secs_f64() * 1000.0;
            for iteration in 0..103 {
                let start = Instant::now();
                let pose = if measured == Measured::SelfCrossing {
                    context.preview_road(request())
                } else {
                    context.preview_road_with_hue(
                        request(),
                        crate::simulation::network::road_types::RoadTypePockets {
                            left: false,
                            right: true,
                            body_m: 40.0,
                        },
                        None,
                    )
                };
                let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                assert!(
                    pose.validation.is_valid,
                    "{}",
                    pose.validation.invalid_reason
                );
                let pieces = pose.pieces.expect("compiled preview pieces");
                // Store only geometry: background ids differ, local vertex and triangle bits do not.
                let mut products: Vec<_> = pieces
                    .delta
                    .pieces()
                    .filter_map(|(_, mesh)| {
                        mesh.map(|mesh| format!("{:?} {:?}", mesh.positions(), mesh.triangles()))
                    })
                    .collect();
                products.sort();
                if let Some(previous) = &previous_mesh_products {
                    assert_eq!(&products, previous);
                } else {
                    previous_mesh_products = Some(products);
                }
                if iteration >= 3 {
                    samples.push(elapsed);
                }
            }
            samples.sort_by(f64::total_cmp);
            eprintln!(
                "{} {}",
                if measured == Measured::SelfCrossing {
                    "ROAD_SELF_CROSSING_SCALING"
                } else {
                    "ROAD_TYPE_POCKET_SCALING"
                },
                serde_json::json!({
                    "remote_buildings": remote_buildings, "remote_roads": background_roads,
                    "agents": core.agents.len(), "parcels": core.zoning.parcels().len(),
                    "snapshot_ms": snapshot_ms, "capture_ms": capture_ms,
                    "p50_ms": (samples[49] + samples[50]) * 0.5, "p95_ms": samples[94],
                    "samples": samples.len(), "identical_local_products": true,
                    "rayon_threads": rayon::current_num_threads(),
                })
            );
            continue;
        }
        for iteration in 0..103 {
            let start = Instant::now();
            let plan = RoadEditPlan::compile(&core, request());
            let compile_ms = start.elapsed().as_secs_f64() * 1000.0;
            let status_start = Instant::now();
            assert_eq!(plan.status(&core), "ready");
            let status_ms = status_start.elapsed().as_secs_f64() * 1000.0;
            // The measured join splits the bridge: its end is snapped onto the span.
            assert_eq!(
                plan.prepared().joined_spans[1].is_some(),
                measured == Measured::JoinBridge
            );
            assert_eq!(
                plan.topology_for(&core.region_graph)
                    .is_some_and(|topology| topology.dissolves_joints()),
                matches!(
                    measured,
                    Measured::Dissolve | Measured::StubGoes | Measured::Corner | Measured::Passing
                )
            );
            assert_eq!(
                plan.validation().joined_nodes[1].is_some(),
                measured == Measured::EndJoin
            );
            assert_eq!(
                plan.validation().contacts[1].is_some(),
                matches!(measured, Measured::Touching | Measured::Corner)
            );
            assert_eq!(
                plan.validation().growths[1].is_some(),
                measured == Measured::Corner
            );
            let preview_start = Instant::now();
            let (prepared, validation) = snapshot.validate(&request());
            let prepared_points = prepared.points;
            let preview_ms = preview_start.elapsed().as_secs_f64() * 1000.0;
            assert!(validation.is_valid);
            if let Some(previous) = &previous_preview {
                assert_eq!(
                    &prepared_points, previous,
                    "remote state changed local products"
                );
            } else {
                previous_preview = Some(prepared_points);
            }
            if iteration >= 3 {
                samples.push(compile_ms);
                status_samples.push(status_ms);
                preview_samples.push(preview_ms);
            }
        }
        samples.sort_by(f64::total_cmp);
        status_samples.sort_by(f64::total_cmp);
        preview_samples.sort_by(f64::total_cmp);
        println!(
            "ROAD_PLAN_SCALING {}",
            serde_json::json!({
                "remote_buildings": remote_buildings, "remote_roads": background_roads,
                "field_reservations": fields, "tunnel": tunnel,
                "over_tunnel": measured == Measured::OverTunnel,
                "under_bridge": measured == Measured::UnderBridge,
                "join_bridge": measured == Measured::JoinBridge,
                "dissolve": measured == Measured::Dissolve,
                "stub_goes": measured == Measured::StubGoes,
                "end_join": measured == Measured::EndJoin,
                "touching": measured == Measured::Touching,
                "corner": measured == Measured::Corner,
                "passing": measured == Measured::Passing,
                "divided": measured == Measured::Divided,
                "one_sided": measured == Measured::OneSided,
                "cell_reservations": cells, "remote_painted_cells": background_cells,
                "agents": core.agents.len(), "parcels": core.zoning.parcels.parcels().len(),
                "rayon_threads": rayon::current_num_threads(), "samples": samples.len(),
                "compile_p50_ms": (samples[49] + samples[50]) * 0.5, "compile_p95_ms": samples[94],
                "readiness_p50_ms": (status_samples[49] + status_samples[50]) * 0.5, "readiness_p95_ms": status_samples[94],
                "preview_p50_ms": (preview_samples[49] + preview_samples[50]) * 0.5, "preview_p95_ms": preview_samples[94],
                "snapshot_once_per_edit_ms": snapshot_ms,
                "identical_local_products": true,
            })
        );
    }
}

fn measure_zebra(core: &mut SimCore, buildings: usize, roads: usize) -> String {
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    core.allocator
        .rebuild_entrance_cache(&core.region_graph, &core.transit_network.lane_system);
    let point = Vector3::new(-57.37, 0.0, 0.0);
    let tail = core.region_graph.edge_count();
    let local = |core: &SimCore, edges: &[usize]| {
        let lanes = &core.transit_network.lane_system;
        let mut products = String::new();
        for &edge in edges {
            let piece = core.transit_network.roadbed.span_piece(edge).unwrap();
            products += &format!("{:?}\n", piece.mesh().positions());
            for &lane in &lanes.edge_lanes[&edge] {
                products += &format!("{:?}\n", lanes.lanes[lane].geometry);
            }
        }
        products
    };
    let mut products = String::new();
    // A removed zebra leaves one road point at its cut (decision D2 of the walkways merge: no cut
    // journal), so the first removal's road is the reference: every later cut there snaps onto
    // that point and rejoins it bitwise. The removal's road is a local product too.
    let mut removed = String::new();
    let mut timings: [Vec<f64>; 4] = Default::default();
    for iteration in 0..23 {
        let start = Instant::now();
        let preview = core.road_edit_site().preview_zebra(point);
        let add_plan = start.elapsed().as_secs_f64() * 1000.0;
        assert!(preview.rejection.is_none(), "{:?}", preview.rejection);
        let start = Instant::now();
        core.edit_zebra(point).unwrap();
        let add = start.elapsed().as_secs_f64() * 1000.0;
        let start = Instant::now();
        let preview = core.road_edit_site().preview_zebra(point);
        let remove_plan = start.elapsed().as_secs_f64() * 1000.0;
        assert!(preview.removing && preview.rejection.is_none());
        if iteration == 0 {
            products = local(core, &[0, tail]);
        }
        let start = Instant::now();
        core.edit_zebra(point).unwrap();
        let remove = start.elapsed().as_secs_f64() * 1000.0;
        if iteration == 0 {
            removed = local(core, &[0]);
            products += &removed;
        } else {
            assert_eq!(local(core, &[0]), removed);
        }
        if iteration >= 3 {
            for (samples, value) in timings.iter_mut().zip([add_plan, add, remove_plan, remove]) {
                samples.push(value);
            }
        }
    }
    let [add_plan, add, remove_plan, remove] = timings.map(|mut samples| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    });
    eprintln!(
        "ZEBRA_SCALING {}",
        serde_json::json!({
            "remote_buildings": buildings, "remote_roads": roads,
            "agents": core.agents.len(), "parcels": core.zoning.parcels().len(),
            "rayon_threads": rayon::current_num_threads(), "samples": 20,
            "add_plan_p50_ms": add_plan, "add_p50_ms": add,
            "remove_plan_p50_ms": remove_plan, "remove_p50_ms": remove
        })
    );
    products
}

// `ROAD-80`: the T's side road (south of the T) given `(fwd, bkw, median, attributes)` in place:
// widened from 1+1 to 2+2, given a median, or (`ROAD-101`) a road type's attributes. Times the
// verdict (the check, run and put back) over 100
// samples, then 20 commits each followed by its undo, then 20 toggles of the side arm's
// crossing (`ROAD-74`) with their undos; returns the local products after a commit: the T's span
// and node pieces and the side road's lanes, which must not depend on the remote city. The
// once-per-tier setup is not timed.
fn measure_lane_edit(
    core: &mut SimCore,
    remote_buildings: usize,
    remote_roads: usize,
    (fwd, bkw, median, attributes): (
        u8,
        u8,
        Option<crate::simulation::network::graph::RoadMedian>,
        crate::simulation::network::road_types::RoadAttributes,
    ),
) -> String {
    // The fixture commits without lanes; the edit rebuilds the lanes it touches, so they exist
    // before the first one, as in a game (setup, not timed). No agent is on a lane.
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    let node = core
        .region_graph
        .find_node_within(Vector3::ZERO, 1.0)
        .expect("the T");
    let side = core.get_hovered_edge_internal(0.0, -60.0);
    assert!(side >= 0);
    let local = |core: &SimCore| {
        let roadbed = &core.transit_network.roadbed;
        let mut out = String::new();
        for &edge in core.region_graph.node_adjacency(node) {
            let piece = roadbed.span_piece(edge).expect("a span");
            out += &format!("{edge} {:?}\n", piece.mesh().positions());
        }
        let piece = roadbed.node_piece(node).expect("the T's piece");
        out += &format!("{:?}\n", piece.mesh().positions());
        let lanes = &core.transit_network.lane_system;
        for &id in &lanes.edge_lanes[&(side as usize)] {
            out += &format!("{:?}\n", lanes.lanes[id].geometry);
        }
        out
    };
    let p50 = |samples: &mut Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let mut verdicts = Vec::new();
    for iteration in 0..103 {
        let start = Instant::now();
        let verdict =
            core.preview_edge_cross_section_internal(side, fwd, bkw, median, Default::default(), attributes);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        assert!(verdict.is_ok(), "{verdict:?}");
        if iteration >= 3 {
            verdicts.push(ms);
        }
    }
    let (mut commits, mut undos) = (Vec::new(), Vec::new());
    // The commit's chunk publication, as in the game: Godot acknowledged the city's chunks, so
    // it republishes the edit's chunks and those of the streets whose lights it re-spaces.
    let (mut publishes, mut published_chunks) = (Vec::new(), 0);
    let acknowledge = |core: &mut SimCore| {
        assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
    };
    core.precompute_road_mesh_data();
    acknowledge(core);
    let before = local(core);
    let mut products = String::new();
    for _ in 0..20 {
        let start = Instant::now();
        assert!(core.set_edge_cross_section_internal(side, fwd, bkw, median, Default::default(), attributes));
        commits.push(start.elapsed().as_secs_f64() * 1000.0);
        let start = Instant::now();
        core.precompute_road_mesh_data();
        publishes.push(start.elapsed().as_secs_f64() * 1000.0);
        published_chunks = core.pending_road_mesh_chunks.len();
        acknowledge(core);
        products = local(core);
        let start = Instant::now();
        assert!(core.undo_action_internal());
        undos.push(start.elapsed().as_secs_f64() * 1000.0);
        core.precompute_road_mesh_data();
        acknowledge(core);
        assert_eq!(local(core), before, "undo restores the T");
    }
    // The side arm's crossing toggled off and undone: its lanes rebuild locally too.
    let mut toggles = Vec::new();
    for _ in 0..if fwd + bkw == 0 { 0 } else { 20 } {
        let start = Instant::now();
        assert!(core.set_crosswalk_override_internal(node, side, false));
        toggles.push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(core.undo_action_internal());
        core.precompute_road_mesh_data();
        assert_eq!(local(core), before, "undo restores the crossing");
    }
    println!(
        "LANE_EDIT_SCALING {}",
        serde_json::json!({
            "remote_buildings": remote_buildings, "remote_roads": remote_roads,
            "agents": core.agents.len(), "parcels": core.zoning.parcels.parcels().len(),
            "rayon_threads": rayon::current_num_threads(), "median": median.is_some(),
            "sidewalks": attributes.sidewalks.bits(), "speed_ms": attributes.speed_ms,
            "verdict_p50_ms": p50(&mut verdicts), "verdict_samples": verdicts.len(),
            "commit_p50_ms": p50(&mut commits), "undo_p50_ms": p50(&mut undos),
            "toggle_p50_ms": (!toggles.is_empty()).then(|| p50(&mut toggles)),
            "publish_p50_ms": p50(&mut publishes), "published_chunks": published_chunks,
            "commit_samples": commits.len(), "identical_local_products": true,
        })
    );
    products
}

// `ROAD-95` round R5a2: the pocket edit's verdict over 100 samples, then 20 commits of a 40 m
// right pocket on the T's side road, each followed by its undo. Returns the local products after
// a commit: the T's and the transition's pieces, the spans of their arms and the pair's lanes,
// which must not depend on the remote city. The once-per-tier setup is not timed.
fn measure_pocket_edit(core: &mut SimCore, remote_buildings: usize, remote_roads: usize) -> String {
    use crate::simulation::network::pockets::PocketRequest;
    use crate::simulation::network::roadbed::EdgeEnd;
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    let node = core
        .region_graph
        .find_node_within(Vector3::ZERO, 1.0)
        .expect("the T");
    let side = core.get_hovered_edge_internal(0.0, -60.0);
    assert!(side >= 0);
    let side = side as usize;
    let end = if core.region_graph.edge(side).end_node == node {
        EdgeEnd::End
    } else {
        EdgeEnd::Start
    };
    let request = PocketRequest {
        edge: side,
        end,
        left: false,
        right: true,
        body_m: 40.0,
    };
    // Without ids: the added transition and edge take the next ids, which the remote roads move.
    let local = |core: &SimCore| {
        let roadbed = &core.transit_network.roadbed;
        let graph = &core.region_graph;
        let mut out = String::new();
        let mut nodes = vec![node];
        nodes.extend(
            graph
                .node_adjacency(node)
                .iter()
                .flat_map(|&edge| [graph.edge(edge).start_node, graph.edge(edge).end_node])
                .filter(|&other| graph.node(other).node_type == NodeType::LaneTransition),
        );
        for &at in &nodes {
            for &edge in graph.node_adjacency(at) {
                let piece = roadbed.span_piece(edge).expect("a span");
                out += &format!("{:?}\n", piece.mesh().positions());
                let lanes = &core.transit_network.lane_system;
                for &id in &lanes.edge_lanes[&edge] {
                    out += &format!("{:?}\n", lanes.lanes[id].geometry);
                }
            }
            let piece = roadbed.node_piece(at).expect("a node piece");
            out += &format!("{:?}\n", piece.mesh().positions());
        }
        out
    };
    let p50 = |samples: &mut Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let mut verdicts = Vec::new();
    for iteration in 0..103 {
        let start = Instant::now();
        let verdict = core.preview_road_pocket_internal(request);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        assert!(verdict.is_ok(), "{verdict:?}");
        if iteration >= 3 {
            verdicts.push(ms);
        }
    }
    let (mut commits, mut undos, mut publishes) = (Vec::new(), Vec::new(), Vec::new());
    let acknowledge = |core: &mut SimCore| {
        assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
    };
    core.precompute_road_mesh_data();
    acknowledge(core);
    let before = local(core);
    let mut products = String::new();
    for _ in 0..20 {
        let start = Instant::now();
        assert!(core.set_road_pocket_internal(request));
        commits.push(start.elapsed().as_secs_f64() * 1000.0);
        let start = Instant::now();
        core.precompute_road_mesh_data();
        publishes.push(start.elapsed().as_secs_f64() * 1000.0);
        acknowledge(core);
        products = local(core);
        let start = Instant::now();
        assert!(core.undo_action_internal());
        undos.push(start.elapsed().as_secs_f64() * 1000.0);
        core.precompute_road_mesh_data();
        acknowledge(core);
        assert_eq!(local(core), before, "undo restores the T");
    }
    println!(
        "POCKET_EDIT_SCALING {}",
        serde_json::json!({
            "remote_buildings": remote_buildings, "remote_roads": remote_roads,
            "agents": core.agents.len(), "parcels": core.zoning.parcels.parcels().len(),
            "rayon_threads": rayon::current_num_threads(),
            "verdict_p50_ms": p50(&mut verdicts), "verdict_samples": verdicts.len(),
            "commit_p50_ms": p50(&mut commits), "undo_p50_ms": p50(&mut undos),
            "publish_p50_ms": p50(&mut publishes), "commit_samples": commits.len(),
            "identical_local_products": true,
        })
    );
    products
}

// `ROAD-62` round R7b: the conversion's verdict over 100 samples, then 20 commits of the T into a
// 36 m ring, each followed by its undo. Returns the local products after a commit: the ring's and
// its arms' spans and lanes and the ring nodes' pieces, by position, which must not depend on the
// remote city (the ring's ids do, the remote roads moving the next id). The once-per-tier setup
// is not timed.
fn measure_conversion(core: &mut SimCore, remote_buildings: usize, remote_roads: usize) -> String {
    use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite, ring_walk};
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    let node = core
        .region_graph
        .find_node_within(Vector3::ZERO, 1.0)
        .expect("the T");
    let request = RoundaboutRequest {
        site: RoundaboutSite::Junction(node),
        diameter_m: 36.0,
    };
    // By position around the ring from its first new edge, the arms in order after it.
    let first_edge = core.region_graph.edge_count();
    let local = |core: &SimCore| {
        let roadbed = &core.transit_network.roadbed;
        let graph = &core.region_graph;
        let lanes = &core.transit_network.lane_system;
        let mut out = String::new();
        for (at, ring_edge) in ring_walk(graph, first_edge).expect("the ring") {
            out += &format!("{:?}\n", graph.node(at).pos);
            if let Some(piece) = roadbed.node_piece(at) {
                out += &format!("{:?}\n", piece.mesh().positions());
            }
            for &edge in graph.node_adjacency(at) {
                let same_ring = edge == ring_edge || graph.edge(edge).roundabout.is_none();
                if same_ring {
                    let piece = roadbed.span_piece(edge).expect("a span");
                    out += &format!("{:?}\n", piece.mesh().positions());
                    for &id in &lanes.edge_lanes[&edge] {
                        out += &format!("{:?}\n", lanes.lanes[id].geometry);
                    }
                }
            }
        }
        out
    };
    let unchanged = |core: &SimCore| {
        let graph = &core.region_graph;
        let arms = graph.node_adjacency(node).iter();
        arms.map(|&edge| format!("{:?}\n", graph.edge(edge).physical_geometry))
            .collect::<String>()
    };
    let p50 = |samples: &mut Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let mut verdicts = Vec::new();
    for iteration in 0..103 {
        let start = Instant::now();
        let verdict = core.preview_roundabout_internal(request);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        assert!(verdict.is_ok(), "{verdict:?}");
        if iteration >= 3 {
            verdicts.push(ms);
        }
    }
    let (mut commits, mut undos, mut publishes) = (Vec::new(), Vec::new(), Vec::new());
    let acknowledge = |core: &mut SimCore| {
        assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
    };
    core.precompute_road_mesh_data();
    acknowledge(core);
    let before = unchanged(core);
    let mut products = String::new();
    for _ in 0..20 {
        let start = Instant::now();
        assert!(core.place_roundabout_internal(request));
        commits.push(start.elapsed().as_secs_f64() * 1000.0);
        let start = Instant::now();
        core.precompute_road_mesh_data();
        publishes.push(start.elapsed().as_secs_f64() * 1000.0);
        acknowledge(core);
        products = local(core);
        let start = Instant::now();
        assert!(core.undo_action_internal());
        undos.push(start.elapsed().as_secs_f64() * 1000.0);
        core.precompute_road_mesh_data();
        acknowledge(core);
        assert_eq!(unchanged(core), before, "undo restores the T");
    }
    println!(
        "ROUNDABOUT_CONVERSION_SCALING {}",
        serde_json::json!({
            "remote_buildings": remote_buildings, "remote_roads": remote_roads,
            "agents": core.agents.len(), "parcels": core.zoning.parcels.parcels().len(),
            "rayon_threads": rayon::current_num_threads(),
            "verdict_p50_ms": p50(&mut verdicts), "verdict_samples": verdicts.len(),
            "commit_p50_ms": p50(&mut commits), "undo_p50_ms": p50(&mut undos),
            "publish_p50_ms": p50(&mut publishes), "commit_samples": commits.len(),
            "identical_local_products": true,
        })
    );
    products
}

// `ROAD-62` round R7d: a bare 36 m ring south of the T (per tier, setup, undone at the end) and a
// 1 + 1 stroke joined to it from the east, 40 degrees from any node, so the join slides one. Times
// the road tool's pose (the preview context's plan, pieces and payload) and the commit's plan over
// 100 samples, then 20 commits each followed by its publication and undo; returns the ring and its
// arm after a commit, which must not depend on the remote city. The context is once per edit.
fn measure_ring_join(core: &mut SimCore, remote_buildings: usize, remote_roads: usize) -> String {
    use crate::nodes::sim::core::road_commit::RoadCommitRequest;
    use crate::simulation::network::road_types::RoadAttributes;
    use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite, ring_walk};
    // A timing run: the commit's whole-city checks are `O(city)` by design, and this fixture's
    // detached sites would fail the attachment repair's, which assumes a road built them.
    crate::debug::work::set_city_checks(false);
    // A stroke keeps its undo outside benchmark mode, and pays for itself.
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e7;
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    let centre = Vector3::new(0.0, 0.0, -200.0);
    let first_edge = core.region_graph.edge_count();
    assert!(core.place_roundabout_internal(RoundaboutRequest {
        site: RoundaboutSite::Ground { centre, lanes: 1 },
        diameter_m: 36.0,
    }));
    let acknowledge = |core: &mut SimCore| {
        assert!(core.acknowledge_network_render_generation(core.cached_road_mesh_generation));
    };
    core.precompute_road_mesh_data();
    acknowledge(core);
    let radius_m = 0.5 * (36.0 - crate::config::LANE_WIDTH);
    let (sin, cos) = 40.0_f32.to_radians().sin_cos();
    let at = |r: f32| centre + Vector3::new(cos * r, 0.0, sin * r);
    let points = vec![at(radius_m + 80.0), at(radius_m)];
    let local = |core: &SimCore| {
        let roadbed = &core.transit_network.roadbed;
        let graph = &core.region_graph;
        let lanes = &core.transit_network.lane_system;
        let mut out = String::new();
        for (at, ring_edge) in ring_walk(graph, first_edge).expect("the ring") {
            out += &format!("{:?}\n", graph.node(at).pos);
            if let Some(piece) = roadbed.node_piece(at) {
                out += &format!("{:?}\n", piece.mesh().positions());
            }
            for &edge in graph.node_adjacency(at) {
                if edge == ring_edge || graph.edge(edge).roundabout.is_none() {
                    let piece = roadbed.span_piece(edge).expect("a span");
                    out += &format!("{:?}\n", piece.mesh().positions());
                    for &id in lanes.edge_lanes.get(&edge).map_or(&[][..], Vec::as_slice) {
                        out += &format!("{:?}\n", lanes.lanes[id].geometry);
                    }
                }
            }
        }
        out
    };
    let snapshot_start = Instant::now();
    let mut context = crate::nodes::sim::core::road_tool_context::RoadPreviewContext::capture(
        road_tool_snapshot_from_core(core).unwrap(),
    );
    let snapshot_ms = snapshot_start.elapsed().as_secs_f64() * 1000.0;
    let generation = context.view.surface_generation;
    let request = || RoadPreviewRequest {
        surface_generation: generation,
        points: points.clone(),
        fwd_lanes: 1,
        bkw_lanes: 1,
        snap_to_existing_roads: true,
        profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
        median: None,
        parking: Default::default(),
        attributes: RoadAttributes::DEFAULT,
    };
    let p50 = |samples: &mut Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let (mut poses, mut plans) = (Vec::new(), Vec::new());
    for iteration in 0..103 {
        let start = Instant::now();
        let preview = context.preview_road(request());
        let pose_ms = start.elapsed().as_secs_f64() * 1000.0;
        let validation = &preview.validation;
        assert!(validation.is_valid, "{}", validation.invalid_reason);
        assert!(preview.pieces.is_some(), "a valid pose compiles its pieces");
        let start = Instant::now();
        let plan = RoadEditPlan::compile(core, request());
        let plan_ms = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(plan.status(core), "ready");
        if iteration >= 3 {
            poses.push(pose_ms);
            plans.push(plan_ms);
        }
    }
    let before = local(core);
    let mut products = String::new();
    let (mut commits, mut undos, mut publishes) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..20 {
        let start = Instant::now();
        let outcome = core.commit_road(
            RoadCommitRequest {
                points: points.clone(),
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: true,
                profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                median: None,
                parking: Default::default(),
                attributes: RoadAttributes::DEFAULT,
                preview: None,
            },
            Instant::now(),
            Default::default(),
        );
        commits.push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(outcome.committed, "{}", outcome.rejection);
        let start = Instant::now();
        core.precompute_road_mesh_data();
        publishes.push(start.elapsed().as_secs_f64() * 1000.0);
        acknowledge(core);
        products = local(core);
        let start = Instant::now();
        assert!(core.undo_action_internal());
        undos.push(start.elapsed().as_secs_f64() * 1000.0);
        core.precompute_road_mesh_data();
        acknowledge(core);
        assert_eq!(local(core), before, "undo restores the bare ring");
    }
    assert!(core.undo_action_internal(), "the ring goes with the tier");
    core.precompute_road_mesh_data();
    acknowledge(core);
    println!(
        "RING_JOIN_SCALING {}",
        serde_json::json!({
            "remote_buildings": remote_buildings, "remote_roads": remote_roads,
            "agents": core.agents.len(), "parcels": core.zoning.parcels.parcels().len(),
            "rayon_threads": rayon::current_num_threads(),
            "pose_p50_ms": p50(&mut poses), "plan_p50_ms": p50(&mut plans), "pose_samples": poses.len(),
            "commit_p50_ms": p50(&mut commits), "undo_p50_ms": p50(&mut undos),
            "publish_p50_ms": p50(&mut publishes), "commit_samples": commits.len(),
            "snapshot_once_per_edit_ms": snapshot_ms, "identical_local_products": true,
        })
    );
    products
}

fn measure_snapshot_components(core: &SimCore, background: usize) {
    use std::hint::black_box;
    let mut samples: [Vec<f64>; 6] = std::array::from_fn(|_| Vec::with_capacity(21));
    for iteration in 0..24 {
        let start = Instant::now();
        let terrain = black_box(core.heightmap.clone());
        let terrain_us = start.elapsed().as_secs_f64() * 1_000_000.0;
        let start = Instant::now();
        let graph = black_box(core.region_graph.clone());
        let graph_us = start.elapsed().as_secs_f64() * 1_000_000.0;
        let start = Instant::now();
        let surface = black_box(core.transit_network.roadbed.clone());
        let surface_us = start.elapsed().as_secs_f64() * 1_000_000.0;
        let start = Instant::now();
        let water = black_box(core.watermap.clone());
        let water_us = start.elapsed().as_secs_f64() * 1_000_000.0;
        assert_eq!(graph.edge_count(), core.region_graph.edge_count());
        assert!(surface.is_current());
        drop((terrain, graph, surface, water));
        let start = Instant::now();
        let snapshot = black_box(road_tool_snapshot_from_core(core).unwrap());
        let snapshot_us = start.elapsed().as_secs_f64() * 1_000_000.0;
        let start = Instant::now();
        drop(snapshot);
        let release_us = start.elapsed().as_secs_f64() * 1_000_000.0;
        if iteration >= 3 {
            for (values, value) in samples.iter_mut().zip([
                terrain_us,
                graph_us,
                surface_us,
                water_us,
                snapshot_us,
                release_us,
            ]) {
                values.push(value);
            }
        }
    }
    let mut result = serde_json::json!({
        "background": background, "roads": core.region_graph.edge_count(),
        "agents": core.agents.len(), "parcels": core.zoning.parcels().len(),
        "samples": 21, "rayon_threads": rayon::current_num_threads(),
    });
    for (name, values) in [
        "terrain", "graph", "surface", "water", "snapshot", "release",
    ]
    .into_iter()
    .zip(samples.iter_mut())
    {
        values.sort_by(f64::total_cmp);
        result[name] = serde_json::json!({ "p50_us": values[10], "p95_us": values[19] });
    }
    println!("CELL_SNAPSHOT_COMPONENTS {result}");
}

fn insert_populated_site(core: &mut SimCore, mut building: Building) {
    let p = Vector2::new(building.center_x, building.center_y);
    let half = core.config.zone_cell_m * 0.5;
    building.parcel_id = LandId::from(core
        .zoning
        .parcels
        .insert_new(
            crate::simulation::zoning::ParcelGeometry {
                edge_idx: building.edge_idx,
                side: 1,
                frontage_center_t: building.frontage_t,
                frontage_m: half * 2.0,
                depth_m: half * 2.0,
                front_center: p - Vector2::new(0.0, half),
                center: p,
                tangent: Vector2::RIGHT,
                normal: Vector2::DOWN,
                corners: [
                    p + Vector2::new(-half, -half),
                    p + Vector2::new(half, -half),
                    p + Vector2::new(half, half),
                    p + Vector2::new(-half, half),
                ],
                aabb_min: p - Vector2::new(half, half),
                aabb_max: p + Vector2::new(half, half),
                corner_roads: Default::default(),
            },
            building.zone_profile_runtime_id,
        ));
    let id = core.allocator.buildings.len();
    assert!(core.zoning.occupy_parcel(building.parcel_id.raw(), id));
    for _ in 0..building.occupancy {
        core.agents.spawn_housed_agent(id, p.x, p.y);
    }
    core.allocator.buildings.push(building);
}

// The populated-map locality check of a gameplay terrain stroke's release, undo and redo
// (`TERRAIN-67`, `M7`): the street and four houses at the origin and a Raise beside them held
// fixed while 0, 10k and 30k houses on remote streets are added. The local products (the source
// samples around the stroke and the entrance revision) must match at every tier, and the
// release, undo and redo times must stay level: without "Roads follow" none of them rebuilds an
// entrance or visits a building outside the stroke. Fixture construction is never timed.
#[test]
#[ignore = "unprofiled locality measurement; run alone with --release --ignored --nocapture"]
fn populated_gameplay_terrain_stroke_scaling() {
    measure_gameplay_terrain_stroke_scaling(false);
}

// The same check with "Roads follow" on and the Raise on the street (`TERRAIN-68`, analysis
// L4): the release moves the street and rebuilds what stands on it locally, and re-seats the
// houses on it (`TERRAIN-75`); the local products (the samples, the street's profile, the
// houses' heights and the entrance revision's change) must match at every tier and the
// release, undo and redo times stay level.
#[test]
#[ignore = "unprofiled locality measurement; run alone with --release --ignored --nocapture"]
fn populated_gameplay_terrain_stroke_roads_follow_scaling() {
    measure_gameplay_terrain_stroke_scaling(true);
}

fn measure_gameplay_terrain_stroke_scaling(follow: bool) {
    use crate::nodes::sim::editing::TerrainBrushMode;

    let mut core = test_core();
    road_terrain_plan::commit_ready(
        &mut core,
        vec![Vector3::new(-96.0, 0.0, 0.0), Vector3::new(96.0, 0.0, 0.0)],
    );
    let asset = register_test_asset(&mut core.allocator, "scaling_site", ZoneType::Residential);
    add_test_complete_building(&mut core, asset, ZoneType::Residential);
    let template = core.allocator.buildings[0].clone();
    core.allocator.buildings.clear();
    for x in [-72.0, -24.0, 24.0, 72.0] {
        let mut building = template.clone();
        building.center_x = x;
        building.center_y = 32.0;
        building.frontage_t = (x + 96.0) / 192.0;
        building.facing_dir = Vector2::new(0.0, -1.0);
        building.width_cells = 1;
        building.depth_cells = 1;
        building.occupancy = 6;
        insert_populated_site(&mut core, building);
    }
    let edge_template = core.region_graph.edge(0).clone();
    let mut background_roads = 0;
    let mut previous_products = None;
    core.game_terrain_roads_follow = follow;
    // On the street, short of the houses' lots, when the street follows; otherwise over the two
    // middle houses' yards, which the brush reshapes up to their pads (`TERRAIN-74`).
    let (at, radius) = if follow {
        (Vector2::ZERO, 20.0)
    } else {
        (Vector2::new(0.0, 40.0), 30.0)
    };
    let street = |core: &SimCore| -> Vec<u32> {
        let edge = core.region_graph.edge(0);
        edge.geometry
            .iter()
            .chain(&edge.physical_geometry)
            .map(|p| p.y.to_bits())
            .collect()
    };
    let local = |core: &SimCore| {
        let (gx, gz) = core.heightmap.world_to_grid_coords(at.x, at.y);
        let reach = (60.0 / core.heightmap.cell_size_m()) as usize;
        let mut bits = Vec::new();
        for z in gz as usize - reach..=gz as usize + reach {
            for x in gx as usize - reach..=gx as usize + reach {
                bits.push(core.heightmap.get_height(x, z).to_bits());
            }
        }
        bits.extend(street(core));
        bits.extend(
            core.allocator.building_sites[..4]
                .iter()
                .map(|site| site.support_height_m.to_bits()),
        );
        bits
    };
    for remote_buildings in [0usize, 10_000, 30_000] {
        let target_roads = remote_buildings.div_ceil(256);
        while background_roads < target_roads {
            let x = -8204.0;
            let z = 1014.0 + background_roads as f32 * 20.0;
            let mut edge = edge_template.clone();
            edge.geometry = vec![Vector3::new(x, 0.0, z), Vector3::new(x + 6144.0, 0.0, z)];
            edge.physical_geometry = edge.geometry.clone();
            edge.start_node = core
                .region_graph
                .add_node(edge.geometry[0], NodeType::Junction);
            edge.end_node = core
                .region_graph
                .add_node(edge.geometry[1], NodeType::Junction);
            edge.start_clip = 0.0;
            edge.end_clip = 0.0;
            edge.physical_length = 6144.0;
            let id = core.region_graph.add_edge(edge);
            core.transit_network.roadbed.mark_edge_dirty(id);
            background_roads += 1;
        }
        while core.allocator.buildings.len() < remote_buildings + 4 {
            let index = core.allocator.buildings.len() - 4;
            let mut building = template.clone();
            building.center_x = -8192.0 + (index % 256) as f32 * 24.0;
            building.center_y = 1024.0 + (index / 256) as f32 * 20.0;
            building.width_cells = 1;
            building.depth_cells = 1;
            building.facing_dir = Vector2::new(0.0, -1.0);
            building.edge_idx = 1 + index / 256;
            building.frontage_t = ((index % 256) as f32 * 24.0 + 12.0) / 6144.0;
            building.occupancy = 1;
            insert_populated_site(&mut core, building);
        }
        core.region_graph.rebuild_adjacency_list();
        core.allocator.dirty_index = true;
        core.allocator
            .rebuild_building_site_clients(core.config.zone_cell_m);
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        core.precompute_road_mesh_data();
        core.rebuild_building_entrances_internal();
        assert!(core.transit_network.roadbed.is_current());
        let source = core.heightmap.clone_source_dense();
        let mut times = [Vec::new(), Vec::new(), Vec::new()];
        let mut products = None;
        let supports = |core: &SimCore| -> Vec<u32> {
            core.allocator.building_sites[..4]
                .iter()
                .map(|site| site.support_height_m.to_bits())
                .collect()
        };
        let mut reseated = 0;
        for round in 0..9 {
            let entrances = core.allocator.entrance_ref_revision();
            let flat_street = street(&core);
            let placed = supports(&core);
            core.begin_game_terrain_stroke(
                TerrainBrushMode::Raise,
                at,
                radius,
                1.0,
                Vector3::ZERO,
                Vector3::ZERO,
            );
            for _ in 0..30 {
                assert_eq!(core.game_terrain_stroke_step(at, 1.0 / 60.0), 0);
            }
            let start = Instant::now();
            assert!(core.finish_game_terrain_stroke());
            times[0].push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(core.game_terrain_rejection, None);
            assert_eq!(street(&core) != flat_street, follow, "the street followed");
            let raised = local(&core);
            reseated = supports(&core)
                .iter()
                .zip(&placed)
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(reseated > 0, follow, "the houses followed their street");
            let start = Instant::now();
            assert!(core.undo_action_internal());
            times[1].push(start.elapsed().as_secs_f64() * 1000.0);
            let start = Instant::now();
            assert!(core.redo_terrain_action_internal());
            times[2].push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(local(&core), raised);
            assert!(core.undo_action_internal());
            assert!(core.heightmap.clone_source_dense() == source);
            assert!(street(&core) == flat_street);
            assert!(supports(&core) == placed, "undo restores the houses' heights");
            let round_products = (raised, core.allocator.entrance_ref_revision() - entrances);
            if round == 0 {
                products = Some(round_products);
            } else {
                assert!(products.as_ref() == Some(&round_products));
            }
        }
        let products = products.unwrap();
        if !follow {
            assert_eq!(products.1, 0, "a stroke rebuilt entrances");
        }
        if let Some(previous) = &previous_products {
            assert!(previous == &products, "remote population changed local products");
        }
        previous_products = Some(products);
        let median = |values: &mut Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values[values.len() / 2]
        };
        println!(
            "GAMEPLAY_TERRAIN_STROKE_SCALING {}",
            serde_json::json!({
                "roads_follow": follow,
                "remote_buildings": remote_buildings,
                "buildings": core.allocator.buildings.len(),
                "reseated": reseated,
                "release_ms_p50": median(&mut times[0]),
                "undo_ms_p50": median(&mut times[1]),
                "redo_ms_p50": median(&mut times[2]),
            })
        );
    }
}
