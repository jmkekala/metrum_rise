// SPDX-License-Identifier: GPL-3.0-or-later

//! Yards on a curved street: the verge a rigid lot's paving crosses to the road, and the hedge
//! two neighbouring parcels share down the line between them.

use super::*;
use crate::simulation::buildings::allocator::geometry::{front_gap_at, lot_front_gaps};
use crate::simulation::vegetation::edits::AuthoredPlant;
use crate::simulation::zoning::{ParcelGeometry, ZoningSystem};

const RADIUS_M: f32 = 60.0;
// Road half-width plus sidewalk for one lane each way.
const OUTER_M: f32 = 3.5 + crate::config::SIDEWALK_WIDTH;

// A road bending round the origin at `RADIUS_M`, from -40 to 40 degrees about +X.
fn curved_road() -> RegionGraph {
    let mut zoning = ZoningSystem::new(&WorldConfig::default());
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
        &mut zoning,
        &mut allocator,
    );
    assert_eq!(
        graph.edge(0).width * 0.5 + crate::config::SIDEWALK_WIDTH,
        OUTER_M
    );
    graph
}

// A 20 x 30 m rigid lot on the outside of the curve whose front line touches the road's outer
// edge at angle `deg`.
fn outside_lot(deg: f32) -> ParcelGeometry {
    let a = deg.to_radians();
    let normal = Vector2::new(a.cos(), a.sin());
    let tangent = normal.orthogonal();
    let front_center = normal * (RADIUS_M + OUTER_M);
    let (half, depth) = (10.0, 30.0);
    let corners = [
        front_center - tangent * half,
        front_center + tangent * half,
        front_center + tangent * half + normal * depth,
        front_center - tangent * half + normal * depth,
    ];
    let min = corners
        .iter()
        .fold(Vector2::splat(f32::INFINITY), |m, c| m.coord_min(*c));
    let max = corners
        .iter()
        .fold(Vector2::splat(f32::NEG_INFINITY), |m, c| m.coord_max(*c));
    ParcelGeometry {
        edge_idx: 0,
        side: 1,
        frontage_center_t: 0.5,
        frontage_m: 2.0 * half,
        depth_m: depth,
        front_center,
        center: front_center + normal * (depth * 0.5),
        tangent,
        normal,
        corners,
        aabb_min: min,
        aabb_max: max,
        corner_roads: Default::default(),
    }
}

#[test]
fn lot_front_gaps_measure_the_verge_a_curve_leaves_before_the_road() {
    let graph = curved_road();
    let lot = outside_lot(0.0);
    let gaps = lot_front_gaps(&graph, lot.center, -lot.normal, 10.0, 15.0);
    // A chord of 20 m on the road's 65 m outer edge clears it by sqrt(65^2 + 10^2) - 65 at its
    // ends and touches it in the middle; the polyline's 1 degree facets add under a centimetre.
    let end = ((RADIUS_M + OUTER_M).powi(2) + 100.0).sqrt() - (RADIUS_M + OUTER_M);
    for (got, want) in gaps.iter().zip([end, 0.0, end]) {
        assert!((got - want).abs() < 0.02, "gaps {gaps:?}, want ends {end}");
    }
    let quarter = ((RADIUS_M + OUTER_M).powi(2) + 25.0).sqrt() - (RADIUS_M + OUTER_M);
    assert!((front_gap_at(gaps, 0.5) - quarter).abs() < 0.02);
    // Turned so its front line runs off the end of the road, a corner fronts nothing.
    let past_end = outside_lot(46.0);
    let gaps = lot_front_gaps(&graph, past_end.center, -past_end.normal, 10.0, 15.0);
    assert_eq!(gaps[2], 0.0, "{gaps:?}");
}

// Houses of the frozen pack on neighbouring parcels of one street side (`PARCEL-12`, round
// p12-P1-4): `curved_road`'s bend (or a straight street along +x) laid in a blank world, its outer
// side (+z for the straight one) zoned for houses by one Street stroke, then houses built on the
// free parcels holding the points `at` in order, each on its own parcel, until `n` stand. The
// core and the hedge modules each house's yard laid, by house.
fn houses_on_a_street(
    curved: bool,
    n: usize,
    at: impl Iterator<Item = Vector2>,
) -> (crate::nodes::sim::core::SimCore, Vec<Vec<AuthoredPlant>>) {
    use crate::nodes::sim::core::street_scene::{
        add_street, blank_world, free_parcel_at, place_on_free_parcel,
    };
    use crate::simulation::buildings::allocator::parcel_slot_tests::{
        HOUSE, install_stock,
    };
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::parcels::land_use::LandUse;
    let mut core = blank_world(|_| {});
    install_stock(&mut core);
    let polar = |r: f32, deg: f32| Vector2::new(r * deg.to_radians().cos(), r * deg.to_radians().sin());
    let (street, stroke) = if curved {
        let street: Vec<Vector2> = (-40..=40).map(|d| polar(RADIUS_M, d as f32)).collect();
        (street, [polar(RADIUS_M + 12.0, -40.0), polar(RADIUS_M + 12.0, 40.0)])
    } else {
        let street = vec![Vector2::new(-100.0, 0.0), Vector2::new(100.0, 0.0)];
        (street, [Vector2::new(-100.0, 12.0), Vector2::new(100.0, 12.0)])
    };
    add_street(&mut core, &street).expect("the street");
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    let mm = |p: Vector2| [(p.x * 1000.0).round() as i64, (p.y * 1000.0).round() as i64];
    let zoned = core.zone_stretch(
        mm(stroke[0]),
        mm(stroke[1]),
        LineValue::Land(LandUse::ResidentialLow),
    );
    assert!(matches!(zoned, Some(Ok(_))), "the stroke: {zoned:?}");
    let mut tried = Vec::new();
    let mut houses = Vec::new();
    for point in at {
        let Some(key) = free_parcel_at(&mut core, point) else {
            continue;
        };
        if tried.contains(&key) {
            continue;
        }
        tried.push(key);
        if let Ok(index) = place_on_free_parcel(&mut core, HOUSE, key) {
            houses.push(index);
        }
        if houses.len() == n {
            break;
        }
    }
    assert_eq!(houses.len(), n, "houses on neighbouring parcels");
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    let hedges = (houses.iter())
        .map(|&i| {
            let b = &core.allocator.buildings[i];
            let [hedge, _] = core.vegetation_edits.yard_record((b.parcel_id.raw(), b.build_generation));
            hedge.map(|m| m.iter().map(|(_, p)| *p).collect()).unwrap_or_default()
        })
        .collect();
    (core, hedges)
}

// On parcels the strips of a Street stroke on the bend share their side line: the first house
// borders it and the second lays nothing where that hedge runs (`YARD_SHARE_M`), so one hedge
// stands down the line between them, straight, and never two side by side.
#[test]
fn lots_splayed_by_a_curve_share_one_hedge_down_the_wedge_between_them() {
    let ring = RADIUS_M + OUTER_M + 15.0;
    let at = (0..=60).map(|i| {
        let a = (-30.0 + i as f32).to_radians();
        Vector2::new(ring * a.cos(), ring * a.sin())
    });
    let (core, hedges) = houses_on_a_street(true, 2, at);
    assert!(hedges.iter().all(|h| !h.is_empty()), "both yards hedged");
    let angle = |x: f32, z: f32| z.atan2(x);
    let [a, b] = [0, 1].map(|k| {
        let b = &core.allocator.buildings[core.allocator.buildings.len() - 2 + k];
        angle(b.center_x, b.center_y)
    });
    let (lo, hi) = (a.min(b), a.max(b));
    // the modules between the two houses, off the front and rear rows
    let front = RADIUS_M + OUTER_M;
    let between: Vec<&AuthoredPlant> = (hedges.iter().flatten())
        .filter(|p| {
            let r = Vector2::new(p.x, p.z).length();
            let t = angle(p.x, p.z);
            t > lo && t < hi && r > front + 5.0 && r < front + 25.0
        })
        .collect();
    assert!(between.len() >= 4, "a hedge down the line between them: {between:?}");
    // one straight row: every module within 0.3 m of the line through the nearest and the
    // farthest from the road
    let by_r = |p: &&AuthoredPlant| Vector2::new(p.x, p.z).length();
    let near = **between.iter().min_by(|p, q| by_r(p).total_cmp(&by_r(q))).unwrap();
    let far = **between.iter().max_by(|p, q| by_r(p).total_cmp(&by_r(q))).unwrap();
    let dir = (Vector2::new(far.x - near.x, far.z - near.z)).normalized();
    for p in &between {
        let off = Vector2::new(p.x - near.x, p.z - near.z).cross(dir).abs();
        assert!(off < 0.3, "a module {off} m off the shared hedge: {p:?}");
    }
    // never two hedges side by side
    for pa in &hedges[0] {
        for pb in &hedges[1] {
            let along = Vector2::from_angle(-pa.yaw);
            let d = Vector2::new(pb.x - pa.x, pb.z - pa.z);
            let doubled = (pa.yaw - pb.yaw).sin().abs() < 0.02
                && d.dot(along).abs() < 0.5
                && d.cross(along).abs() < 2.45;
            assert!(!doubled, "two hedges at {pa:?} and {pb:?}");
        }
    }
}

// On a straight street a neighbour built beside a hedged house moves none of its modules: each
// stays where it was laid with no neighbour.
#[test]
fn lots_on_a_straight_street_keep_their_hedges_where_they_were_planned() {
    let at = || (0..=120).map(|i| Vector2::new(-60.0 + i as f32, 30.0));
    let (_, alone) = houses_on_a_street(false, 1, at());
    let (_, both) = houses_on_a_street(false, 2, at());
    assert!(!alone[0].is_empty(), "the house is hedged");
    let bits = |p: &AuthoredPlant| [p.x, p.z, p.yaw].map(f32::to_bits);
    assert_eq!(
        both[0].iter().map(bits).collect::<Vec<_>>(),
        alone[0].iter().map(bits).collect::<Vec<_>>(),
        "the first house's hedge where it was planned"
    );
    assert!(!both[1].is_empty(), "the neighbour is hedged");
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
