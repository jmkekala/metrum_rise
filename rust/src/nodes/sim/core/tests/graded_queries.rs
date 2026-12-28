// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-07-D` item 4: Godot's surface queries (`get_world_surface_height`,
//! `intersect_world_surface`) answer from the graded surface the tiles render, on the sloped
//! reference T: the road's height on the road, the graded ground beside it, and a vertical ray
//! lands on the same surface.

use super::SimCore;
use super::road_edit_order_fixtures::committed;
use super::road_reference_probe_fixtures::reference_fixtures;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::simulation::terrain::graded::{GradedSurface, QueryScratch};
use godot::prelude::{Vector2, Vector3};

fn graded_height(core: &SimCore, x: f32, z: f32) -> f32 {
    let surface = GradedSurface {
        terrain: &core.heightmap,
        roadbed: &core.transit_network.roadbed,
        sites: &core.allocator,
        query_index: Some(&core.terrain_query_index),
    };
    surface.surface_height_at(f64::from(x), f64::from(z), &mut QueryScratch::default()) as f32
}

#[test]
fn surface_queries_answer_from_the_graded_surface() {
    let (_, strokes, order) = reference_fixtures().swap_remove(0);
    let mut core = committed(&strokes, &order, true);
    let (mut on_road, mut graded) = (0, 0);
    // Across the east arm and beside the side road: road, curb returns, cones and natural ground.
    for i in 0..60 {
        for j in 0..12 {
            let (x, z) = (-30.0 + 1.07 * i as f32, -14.0 + 2.31 * j as f32);
            let expected = graded_height(&core, x, z);
            let cell_m = core.config.zone_cell_m;
            core.allocator.prepare_building_site_query_index(cell_m);
            let height = core.get_world_surface_height_internal(Vector2::new(x, z));
            assert_eq!(height.to_bits(), expected.to_bits(), "({x}, {z})");
            match core.transit_network.roadbed.height_at(x, z) {
                Some(road) => {
                    assert_eq!(height.to_bits(), road.to_bits(), "road at ({x}, {z})");
                    on_road += 1;
                }
                None => {
                    let base =
                        core.heightmap.sample_height_world(x, z);
                    // On this flat ground with its street at the kerb line (`TERRAIN-77`) the
                    // graded ground departs from the base only within the last half metre before
                    // a road edge, by millimetres since the hidden samples continue the ground
                    // through it (`TERRAIN-79`; up to 6 cm before).
                    graded += usize::from((height - base).abs() > 1e-6);
                }
            }
            // A vertical ray meets the same surface at the same point (one plane, two
            // evaluation orders: f32 rounding apart).
            let hit = core
                .intersect_world_surface_internal(
                    Vector3::new(x, 200.0, z),
                    Vector3::new(0.0, -1.0, 0.0),
                )
                .expect("a vertical ray meets the surface");
            assert_eq!((hit.x, hit.z), (x, z));
            assert!(
                (hit.y - height).abs() <= 1e-4,
                "({x}, {z}): ray {} query {height}",
                hit.y
            );
        }
    }
    assert!(
        on_road > 0 && graded > 0,
        "road {on_road}, graded ground {graded}"
    );
}

fn reset_and_commit(core: &mut SimCore, fixture: usize, rise_m: f32) {
    core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
        .expect("blank world");
    core.treasury.balance = 1.0e9;
    if rise_m > 0.0 {
        core.slope_terrain_internal(
            Vector2::ZERO,
            256.0,
            Vector2::new(-128.0, 0.0),
            0.0,
            Vector2::new(128.0, 0.0),
            rise_m,
            20.0,
        );
    }
    let (_, strokes, order) = reference_fixtures().swap_remove(fixture);
    for index in order {
        let (ends, lanes) = strokes[index];
        let points = ends
            .map(|point| {
                Vector3::new(
                    point.x,
                    core.get_world_surface_height_internal(point),
                    point.y,
                )
            })
            .to_vec();
        let outcome = core.commit_road(
            RoadCommitRequest {
                points,
                fwd_lanes: lanes,
                bkw_lanes: lanes,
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
        assert!(outcome.committed, "stroke {index}: {}", outcome.rejection);
    }
}

#[test]
fn steep_t_near_query_matches_the_canonical_grade_at_the_south_reach() {
    let (_, strokes, order) = reference_fixtures().swap_remove(0);
    let mut core = committed(&strokes, &order, false);
    reset_and_commit(&mut core, 0, 20.48);
    let surface = GradedSurface {
        terrain: &core.heightmap,
        roadbed: &core.transit_network.roadbed,
        sites: &core.allocator,
        query_index: Some(&core.terrain_query_index),
    };
    let mut scratch = QueryScratch::default();
    let (x, z) = (29.180_641_174_316_406, -96.002_975_463_867_19);
    // A window gathered around another point may hold no seam: that says nothing about this
    // point's own tile, which the steep T's south reach grades (round 1's stale `quiet()`).
    surface.gather_near(x + 6.0, z + 6.0, 6.01, &mut scratch);
    let near = surface.ground_height_near(x, z, &mut scratch);
    let reference = GradedSurface {
        query_index: None,
        ..surface
    }
    .ground_height_at(x, z, &mut QueryScratch::default());
    assert_eq!(
        near.to_bits(),
        reference.to_bits(),
        "near {near}, at {reference}"
    );
}

// `TERRAIN-19`: a tile's interpolation choice in the shared query index is the gather's own
// (`quiet()`): no road or pad seam whose box comes within the cap and window pad of the tile's
// apron rectangle, by Euclidean box distance. A road ending diagonally off a tile's corner, its
// seams inside the axis-aligned cap window but all farther than that, leaves the tile on its
// bilinear base, so `ground_height_near` answers what `ground_height_at` and the gather reference
// do. Before round R5d3 the index counted every seam the window met, and on a curved base the
// two disagreed by micrometres: the debug-only check panicked loading the user's save
// ((34.68, -416.08), 145.0654401 against 145.0654313).
#[test]
fn a_road_beyond_the_cap_off_a_tiles_corner_leaves_it_on_its_base() {
    let (_, strokes, order) = reference_fixtures().swap_remove(0);
    let mut core = committed(&strokes, &order, false);
    core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
        .expect("blank world");
    core.treasury.balance = 1.0e9;
    // A curved base over the tile [0, 64]^2, where the GL0 triangles leave the bilinear base.
    core.sculpt_terrain_internal(Vector2::new(32.0, 32.0), 40.0, 80.0);
    let points = [Vector2::new(126.0, 126.0), Vector2::new(220.0, 220.0)]
        .map(|p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
        .to_vec();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: Default::default(),
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    // The precondition: the cap window of the tile's apron meets the road's seams, every one
    // more than the cap and window pad from the apron.
    let apron = [-0.5, -0.5, 64.5, 64.5];
    let reach = crate::simulation::terrain::graded::CAP_M + 1.0;
    let window = [-0.5 - reach, -0.5 - reach, 64.5 + reach, 64.5 + reach];
    let roadbed = &core.transit_network.roadbed;
    let (mut pieces, mut seams) = (Vec::new(), Vec::new());
    roadbed.grounded_pieces_in_bounds(window, &mut pieces);
    roadbed.grounded_seams_from_pieces(window, &pieces, &mut seams);
    assert!(!seams.is_empty(), "the window meets the road's seams");
    for ([a, b], _) in &seams {
        let dx = (a.x.min(b.x) - apron[2])
            .max(apron[0] - a.x.max(b.x))
            .max(0.0);
        let dz = (a.z.min(b.z) - apron[3])
            .max(apron[1] - a.z.max(b.z))
            .max(0.0);
        assert!(dx.hypot(dz) > reach, "a seam {} m off", dx.hypot(dz));
    }
    let cell_m = core.config.zone_cell_m;
    core.allocator.prepare_building_site_query_index(cell_m);
    let surface = GradedSurface {
        terrain: &core.heightmap,
        roadbed: &core.transit_network.roadbed,
        sites: &core.allocator,
        query_index: Some(&core.terrain_query_index),
    };
    let reference = GradedSurface {
        query_index: None,
        ..surface
    };
    for i in 0..16 {
        for j in 0..16 {
            let (x, z) = (2.13 + 3.71 * f64::from(i), 1.37 + 3.83 * f64::from(j));
            let base = reference.base_height_at(x, z, &mut QueryScratch::default());
            let expected = reference.ground_height_at(x, z, &mut QueryScratch::default());
            assert_eq!(
                expected.to_bits(),
                base.to_bits(),
                "({x}, {z}): the bilinear base"
            );
            let mut scratch = QueryScratch::default();
            surface.gather_near(x, z, 1.0, &mut scratch);
            let near = surface.ground_height_near(x, z, &mut scratch);
            let at = surface.ground_height_at(x, z, &mut QueryScratch::default());
            let (rendered, _) =
                surface.surface_height_and_normal_near(x, z, &mut QueryScratch::default());
            for (name, value) in [("near", near), ("at", at), ("surface near", rendered)] {
                assert_eq!(
                    value.to_bits(),
                    expected.to_bits(),
                    "({x}, {z}): {name} {value}, base {expected}"
                );
            }
        }
    }
}

// `ROAD-116`: a query rectangle inside one tile's apron (a ray's tile grown by its lattice
// apron, a point's cell) reads that tile's inputs alone, and the indexed preparation sorts only
// the seams it lists. On the sloped reference T, whose roads cross the tile corner at the
// origin, rays over every tile around it and points along the tile lines answer bitwise as the
// index-free gather does, through one scratch reused across queries as the road tool's pick
// reuses its own.
#[test]
fn single_tile_reads_answer_as_the_index_free_gather() {
    let (_, strokes, order) = reference_fixtures().swap_remove(0);
    let mut core = committed(&strokes, &order, false);
    reset_and_commit(&mut core, 0, 20.48);
    let cell_m = core.config.zone_cell_m;
    core.allocator.prepare_building_site_query_index(cell_m);
    let surface = GradedSurface {
        terrain: &core.heightmap,
        roadbed: &core.transit_network.roadbed,
        sites: &core.allocator,
        query_index: Some(&core.terrain_query_index),
    };
    let reference = GradedSurface {
        query_index: None,
        ..surface
    };
    let mut scratch = QueryScratch::default();
    let mut hits = 0;
    for i in 0..24 {
        for j in 0..24 {
            let origin = [-150.0 + 13.1 * f64::from(i), 90.0, -150.0 + 12.7 * f64::from(j)];
            let direction = [0.45 - 0.04 * f64::from(j), -0.6, 0.4 - 0.035 * f64::from(i)];
            let indexed = surface.raycast_surface(origin, direction, &mut scratch);
            let expected =
                reference.raycast_surface(origin, direction, &mut QueryScratch::default());
            assert_eq!(
                indexed.map(|hit| hit.map(f64::to_bits)),
                expected.map(|hit| hit.map(f64::to_bits)),
                "ray from {origin:?} along {direction:?}"
            );
            hits += usize::from(indexed.is_some());
        }
    }
    assert!(hits > 400, "{hits} rays hit the surface");
    for line in [-64.0, 0.0, 64.0] {
        for k in 0..80 {
            let along = -100.0 + 2.53 * f64::from(k);
            for offset in [-0.6, -0.5, -0.2, 0.0, 0.3, 0.5, 0.7] {
                for (x, z) in [(line + offset, along), (along, line + offset)] {
                    let indexed = surface.ground_height_at(x, z, &mut scratch);
                    let expected = reference.ground_height_at(x, z, &mut QueryScratch::default());
                    assert_eq!(indexed.to_bits(), expected.to_bits(), "({x}, {z})");
                }
            }
        }
    }
}

// `TERRAIN-90`, the user's entrance road (edge 4 of the 2026-12-04 save): a road drawn on ground
// that falls across it and then made a bridge, its deck at most a few decimetres above the
// ground on its centreline and below it on the uphill side. No `GL0` lattice point under the
// deck has graded ground above the deck's visible surface (`exposed_height_at`), by the
// production queries and by the bake, which agree bitwise; before, the base stood above it over
// the uphill half of the carriageway.
#[test]
fn a_low_bridge_on_cross_sloped_ground_keeps_the_ground_under_its_deck() {
    use crate::simulation::network::types::EdgeClass;
    use crate::simulation::terrain::graded::{Level, TILE_M, TileKey, bake_tiles};
    let (_, strokes, order) = reference_fixtures().swap_remove(0);
    let mut core = committed(&strokes, &order, false);
    core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
        .expect("blank world");
    core.treasury.balance = 1.0e9;
    // The ground rises 6 % towards +z.
    core.slope_terrain_internal(
        Vector2::ZERO,
        256.0,
        Vector2::new(0.0, -128.0),
        0.0,
        Vector2::new(0.0, 128.0),
        15.36,
        20.0,
    );
    let points = [Vector2::new(-90.0, 0.0), Vector2::new(90.0, 0.0)]
        .map(|p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
        .to_vec();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 2,
            bkw_lanes: 2,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: Default::default(),
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    let edge = (0..core.region_graph.edge_count())
        .find(|&e| core.region_graph.edge(e).class == EdgeClass::Standard)
        .expect("the road's edge");
    assert!(core.set_edge_class_internal(edge as i32, 1), "made a bridge");
    core.precompute_road_mesh_data();
    let roadbed = &core.transit_network.roadbed;
    let surface = GradedSurface {
        terrain: &core.heightmap,
        roadbed,
        sites: &core.allocator,
        query_index: Some(&core.terrain_query_index),
    };
    let tiles: Vec<TileKey> = (-2..2)
        .flat_map(|x| [-1, 0].map(|z| TileKey { x, z }))
        .collect();
    let mut payloads = Vec::new();
    bake_tiles(&core.heightmap, roadbed, &core.allocator, &tiles, Level::Gl0, &mut payloads)
        .expect("tiles bake");
    let mut scratch = QueryScratch::default();
    let (mut under, mut above_before) = (0, 0);
    for payload in &payloads {
        let [ox, oz] = payload.tile.origin();
        let width = payload.samples[0];
        for j in 0..=128 {
            for i in 0..=128 {
                let (x, z) = (ox + 0.5 * i as f64, oz + 0.5 * j as f64);
                if x >= ox + TILE_M || z >= oz + TILE_M {
                    continue;
                }
                let (Some(deck), None) = (
                    roadbed.exposed_height_at(x as f32, z as f32),
                    roadbed.grounded_height_at(x as f32, z as f32),
                ) else {
                    continue;
                };
                under += 1;
                let base = surface.base_height_at(x, z, &mut scratch);
                above_before += usize::from(base > f64::from(deck));
                let drawn = base + f64::from(payload.texels[(j + 1) * width + i + 1][0]);
                let query = surface.ground_height_at(x, z, &mut scratch);
                assert_eq!(drawn.to_bits(), query.to_bits(), "({x}, {z})");
                assert!(drawn <= f64::from(deck), "({x}, {z}): {drawn} over {deck}");
            }
        }
    }
    assert!(under > 5000 && above_before > 500, "{under} under, {above_before} above before");
}
