// SPDX-License-Identifier: GPL-3.0-or-later

//! Yards on a curved street: the verge a rigid lot's paving crosses to the road, and the hedge
//! two neighbouring parcels share down the line between them.

use crate::simulation::core::config::WorldConfig;
use super::*;
use crate::simulation::buildings::allocator::geometry::{front_gap_at, lot_front_gaps};
use super::curved_yards_fixtures::{OUTER_M, RADIUS_M};

// A road bending round the origin at `RADIUS_M`, from -40 to 40 degrees about +X.
fn curved_road() -> RegionGraph {
    let zone_config = WorldConfig::default();
    let mut allocator = BuildingAllocator::new();
    let mut graph = RegionGraph::new();
    let mut network = TransitNetwork::new();
    let points = (-40..=40)
        .map(|deg| {
            let a = (deg as f32).to_radians();
            Vector3::new(RADIUS_M * a.cos(), 0.0, RADIUS_M * a.sin())
        })
        .collect();
    network.add_road(
        &mut graph,
        points,
        1,
        1,
        crate::simulation::network::types::EdgeClass::Standard,
        zone_config.zone_cell_m,
        &mut allocator,
    );
    assert_eq!(
        graph.edge(0).width * 0.5 + crate::config::SIDEWALK_WIDTH,
        OUTER_M
    );
    graph
}

// A 20 x 30 m rigid lot on the outside of the curve whose front line touches the road's outer
// edge at angle `deg`: its centre and its outward normal.
fn outside_lot(deg: f32) -> (Vector2, Vector2) {
    let a = deg.to_radians();
    let normal = Vector2::new(a.cos(), a.sin());
    let front_center = normal * (RADIUS_M + OUTER_M);
    (front_center + normal * 15.0, normal)
}

#[test]
fn lot_front_gaps_measure_the_verge_a_curve_leaves_before_the_road() {
    let graph = curved_road();
    let (center, normal) = outside_lot(0.0);
    let gaps = lot_front_gaps(&graph, center, -normal, 10.0, 15.0);
    // A chord of 20 m on the road's 65 m outer edge clears it by sqrt(65^2 + 10^2) - 65 at its
    // ends and touches it in the middle; the polyline's 1 degree facets add under a centimetre.
    let end = ((RADIUS_M + OUTER_M).powi(2) + 100.0).sqrt() - (RADIUS_M + OUTER_M);
    for (got, want) in gaps.iter().zip([end, 0.0, end]) {
        assert!((got - want).abs() < 0.02, "gaps {gaps:?}, want ends {end}");
    }
    let quarter = ((RADIUS_M + OUTER_M).powi(2) + 25.0).sqrt() - (RADIUS_M + OUTER_M);
    assert!((front_gap_at(gaps, 0.5) - quarter).abs() < 0.02);
    // Turned so its front line runs off the end of the road, a corner fronts nothing.
    let (center, normal) = outside_lot(46.0);
    let gaps = lot_front_gaps(&graph, center, -normal, 10.0, 15.0);
    assert_eq!(gaps[2], 0.0, "{gaps:?}");
}

#[test]
fn paving_drawn_to_the_lot_line_runs_on_across_the_verge_to_the_road() {
    let manifest: crate::assets::AssetManifest = toml::from_str(
        r#"
asset_id = "building.test.curved_driveway"
display_name = "Curved driveway"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
lot_width_cells = 2
lot_depth_cells = 3
frontage_forward = [0, 0, 1]
[[site_surfaces]]
material = "asphalt"
vertices = [[-3, 8], [2, 8], [2, 15], [-3, 15]]
"#,
    )
    .unwrap();
    let mut allocator = BuildingAllocator::new();
    allocator.registry.register("base", manifest, String::new());
    let mut building = support::indexed_test_building(
        "base:building.test.curved_driveway".to_owned(),
        ZoneType::Residential,
        0,
    );
    (building.center_x, building.center_y) = (0.0, 0.0);
    building.facing_dir = Vector2::new(0.0, 1.0);
    (building.width_cells, building.depth_cells) = (2, 3);
    let driveway = |allocator: &mut BuildingAllocator, gaps: [f32; 3]| {
        allocator.buildings = vec![Building {
            front_gap_m: gaps,
            ..building.clone()
        }];
        allocator.rebuild_building_site_clients(10.0);
        allocator.building_sites[0].surfaces[0]
            .vertices_world
            .clone()
    };
    // The road bends away 1 m at both lot corners and touches the lot line at its centre.
    let curved = driveway(&mut allocator, [1.0, 0.0, 1.0]);
    let want = |x: f32| 15.0 + (x / 10.0).powi(2) + 0.1;
    for (got, want) in curved.iter().zip([
        Vector2::new(-3.0, 8.0),
        Vector2::new(2.0, 8.0),
        Vector2::new(2.0, want(2.0)),
        Vector2::new(-3.0, want(-3.0)),
    ]) {
        assert!(got.distance_to(want) < 1e-4, "{curved:?}");
    }
    // Along a straight road the lot line is the sidewalk's edge and nothing moves.
    let straight = driveway(&mut allocator, [0.0; 3]);
    assert_eq!(straight[2], Vector2::new(2.0, 15.0));
}
