// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-07-A` acceptance: exact pruning, batch, order and worker independence, shared
//! border and level samples, coverage against the roadbed's own query, an open chain's
//! locality, the straight-edge seam height, dirty tile selection, and the benchmarks.

use super::tile::{Evaluation, bake_tiles_with, lattice};
use super::*;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::fixtures::{
    SLOPE, connect, point, road_edge, t_junction,
};
use crate::simulation::network::roadbed::{GroundedPieceScratch, PieceId, RoadbedSystem};
use crate::simulation::network::types::NodeType;
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector3;
use std::sync::Arc;
use std::time::Instant;
use super::fixtures::{
    LEVELS, assert_exact_pruning, assert_lanes_equal_scalar, assert_same, bake, compiled, conflict,
    fixtures, hub, terrain, texel_bits, window_tiles,
};

// The fixtures whose cones conflict or whose terrain is not the road plane.
fn conflict_fixtures() -> Vec<(&'static str, RegionGraph, TerrainSystem)> {
    fixtures()
        .into_iter()
        .filter(|(name, ..)| ["t_slope", "conflict_8", "t_mound"].contains(name))
        .collect()
}

#[test]
fn lanes_equal_one_point_at_a_time_on_every_fixture_and_level() {
    let tiles = window_tiles();
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        for level in LEVELS {
            let lanes = bake(&terrain, &roadbed, &tiles, level, Evaluation::Lanes);
            assert_lanes_equal_scalar(&terrain, &roadbed, &NoSites, &tiles, level, &lanes, name);
        }
    }
}

#[test]
fn a_seam_in_lanes_equals_the_seam_at_each_point() {
    // Interior projections, both clamps, a point on the seam and a zero-length seam.
    let seams = [
        super::seams::Seam {
            a: [-3.25, 1.5, 2.0],
            b: [7.75, -0.375, -4.5],
            kind: SeamKind::Road,
            retained: false,
        },
        super::seams::Seam {
            a: [0.1, 2.0, 0.3],
            b: [0.1, 2.0, 0.3],
            kind: SeamKind::Road,
            retained: false,
        },
    ];
    for seam in &seams {
        for row in -40..40 {
            let z = f64::from(row) * 0.37 - 0.01;
            for start in -40..40 {
                let xs: [f64; 4] =
                    std::array::from_fn(|lane| f64::from(start * 4 + lane as i32) * 0.29);
                let (distance, height) = seam.at_lanes(&xs, z);
                let (four_distance, four_height) = seam.at_four(wide::f64x4::new(xs), z);
                let (four_distance, four_height) = (four_distance.to_array(), four_height.to_array());
                for lane in 0..4 {
                    let at = seam.at(xs[lane], z);
                    assert_eq!(distance[lane].to_bits(), at.distance.to_bits());
                    assert_eq!(height[lane].to_bits(), at.height.to_bits());
                    assert_eq!(four_distance[lane].to_bits(), at.distance.to_bits());
                    assert_eq!(four_height[lane].to_bits(), at.height.to_bits());
                }
            }
        }
    }
}

// `TERRAIN-14`: the four-lane kernel against one point at a time and against the scalar lanes on
// the two paths it hands to scalar code: two road seams at the same distance from a lane (the
// nearest seam's tie order) and lanes past a portal row (the hidden cones), with ground, covered
// and pad lanes, troughs on and off and a retained seam.
#[test]
fn four_lanes_equal_one_point_at_a_time_at_ties_and_past_a_portal_row() {
    use super::portal::PortalWindow;
    use super::sample::{Listed, Value, evaluate, evaluate_four, evaluate_lanes};
    use super::seams::Seam;
    let seam = |a, b, kind, retained| Seam {
        a,
        b,
        kind,
        retained,
    };
    let seams = [
        // Two roads at different heights, point mirrors about the origin, each nearest to a
        // point on `x = 0` at its end 1.5 m from it (for `|z| <= 3.375`): such a point lies at
        // the same distance from both, bitwise, and their line distances order the tie.
        seam([-1.5, 1.0, 0.0], [-6.0, 1.0, -2.0], SeamKind::Road, false),
        seam([1.5, 3.0, 0.0], [6.0, 3.0, 2.0], SeamKind::Road, false),
        seam([-8.0, 0.5, -6.0], [8.0, 0.5, -6.0], SeamKind::Pad, false),
        // A retained approach seam across the rows (only with troughs, as the bake lists it).
        seam([-30.0, 2.5, 0.25], [30.0, 2.0, 0.25], SeamKind::Road, true),
    ];
    // The row's line is `x = z`: a point with `x > z` lies past it.
    let window = PortalWindow::of_rows(&[([-20.0, -20.0], [20.0, 20.0])]);
    let bits = |value: &Value| {
        (
            [value.height, value.sdf, value.nearest_distance, value.cones.lower, value.cones.upper]
                .map(f64::to_bits),
            (value.nearest, value.conflict, value.ground, value.evaluated),
        )
    };
    let (mut ties, mut past, mut points) = (0, 0, 0);
    for (count, troughs) in [(3, false), (3, true), (4, true)] {
        let seams = &seams[..count];
        let all = || (0..count as u32).map(Listed::unbounded);
        for portals in [None, window.active()] {
            for row in -12..=12 {
                let z = f64::from(row) * 0.5;
                for start in -8..=4 {
                    let xs: [f64; 4] =
                        std::array::from_fn(|lane| f64::from(start + lane as i32) * 0.5);
                    let bases = xs.map(|x| 2.0 + 0.1 * x - 0.05 * z);
                    // A covered lane and a pad lane that move along the row.
                    let at = |lane: usize, every: i32| (start + lane as i32).rem_euclid(every) == 0;
                    let roads: [Option<f32>; 4] =
                        std::array::from_fn(|lane| at(lane, 3).then_some(1.75));
                    let pads: [Option<f64>; 4] =
                        std::array::from_fn(|lane| (at(lane, 5) && !at(lane, 3)).then_some(0.75));
                    let four = evaluate_four(
                        &xs, z, &bases, &roads, &pads, seams, all(), 4.0, portals, troughs,
                    );
                    let lanes = evaluate_lanes(
                        &xs, z, &bases, &roads, &pads, seams, all(), 4.0, portals, troughs,
                    );
                    for lane in 0..4 {
                        let x = xs[lane];
                        let one = evaluate(
                            x, z, bases[lane], roads[lane], pads[lane], seams, all(), 4.0,
                            portals, troughs,
                        );
                        let at = format!("({x}, {z}) {count} seams, troughs {troughs}");
                        assert_eq!(bits(&four[lane]), bits(&one), "{at}");
                        assert_eq!(bits(&lanes[lane]), bits(&one), "{at}");
                        ties += usize::from(x == 0.0 && one.nearest < 2);
                        past += usize::from(portals.is_some_and(|portals| portals.past(x, z)));
                        points += 1;
                    }
                }
            }
        }
    }
    assert!(ties > 0 && past > 0 && past < points, "{ties} ties, {past} of {points} past");
}

#[test]
fn pruned_bake_equals_every_seam_in_any_batch_order_and_worker_count() {
    let tiles = window_tiles();
    let (mut conflicts, mut second_pass) = (0, 0);
    for (name, graph, terrain) in conflict_fixtures() {
        let roadbed = compiled(&graph);
        // Every seam within the cap at every sample: all 16 tiles at `GL2`, the two tiles at
        // the junction and between the conflicting roads at `GL0`.
        let gl0 = [TileKey { x: -1, z: -1 }, TileKey { x: 0, z: 0 }];
        let (c, s) = assert_exact_pruning(&terrain, &roadbed, &NoSites, &tiles, &gl0, name);
        conflicts += c;
        second_pass += s;
    }
    assert!(conflicts > 0, "the fixtures hold conflicting cones");
    assert!(
        second_pass > 0,
        "the fixtures hold cuts the second pass finishes"
    );
}

#[test]
fn borders_and_levels_share_their_samples_bitwise() {
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        let tiles = window_tiles();
        let baked: Vec<Vec<TilePayload>> = LEVELS
            .iter()
            .map(|&level| bake(&terrain, &roadbed, &tiles, level, Evaluation::Lanes))
            .collect();
        // Every lattice point of every level and tile, by world position: equal delta, and
        // equal footprint distance once clamped to the narrowest band. A coarse level's hidden
        // samples inside its tiles keep the inside rule's arm where `GL0` continues the ground
        // beside a road edge (`TERRAIN-79`), so they are shared only within their level; its
        // tile sides take the `GL0` form and are shared with every level.
        let mut seen = std::collections::HashMap::<(u64, u64, u8), [u32; 2]>::new();
        let mut shared = 0;
        for payloads in &baked {
            for payload in payloads {
                let level = payload.level;
                let (mut xs, mut zs) = (Vec::new(), Vec::new());
                lattice(&terrain, payload.tile, level, &mut xs, &mut zs);
                for (j, &z) in zs.iter().enumerate() {
                    for (i, &x) in xs.iter().enumerate() {
                        let texel = payload.texels[j * xs.len() + i];
                        let sdf = (texel[1] as f64).clamp(-2.0, 2.0) as f32;
                        let sdf = if texel[1].is_sign_negative() {
                            -sdf.abs()
                        } else {
                            sdf.abs()
                        };
                        let value = [texel[0].to_bits(), sdf.to_bits()];
                        let side = i == 1 || i == xs.len() - 2 || j == 1 || j == zs.len() - 2;
                        let own = level != Level::Gl0 && texel[1].is_sign_negative() && !side;
                        let class = if own {
                            1 + LEVELS.iter().position(|&l| l == level).unwrap_or(0) as u8
                        } else {
                            0
                        };
                        let key = (x.to_bits(), z.to_bits(), class);
                        if let Some(previous) = seen.insert(key, value) {
                            shared += 1;
                            assert_eq!(
                                previous, value,
                                "{name}: {level:?} at ({x}, {z}) differs from another tile or level"
                            );
                        }
                    }
                }
            }
        }
        assert!(
            shared > 10_000,
            "{name}: borders, aprons and levels overlap ({shared})"
        );
    }
}

#[test]
fn coverage_equals_the_roadbed_height_query_at_every_lattice_point() {
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        for level in LEVELS {
            for payload in bake(
                &terrain,
                &roadbed,
                &window_tiles(),
                level,
                Evaluation::Lanes,
            ) {
                let (mut xs, mut zs) = (Vec::new(), Vec::new());
                lattice(&terrain, payload.tile, level, &mut xs, &mut zs);
                for (j, &z) in zs.iter().enumerate() {
                    for (i, &x) in xs.iter().enumerate() {
                        let covered = payload.texels[j * xs.len() + i][1].is_sign_negative();
                        assert_eq!(
                            covered,
                            roadbed.height_at(x as f32, z as f32).is_some(),
                            "{name} {level:?} ({x}, {z})"
                        );
                    }
                }
            }
        }
    }
}

// The raster tests only the ends of each row's held run (`ROAD-68-K23`), and still answers as
// the predicate at each point: every lattice point's road height, bit for bit, is the highest
// the per-point coverage query finds there, on every fixture and level.
#[test]
fn the_coverage_raster_equals_the_predicate_at_every_lattice_point() {
    let (mut xs, mut zs, mut pieces, mut road) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut triangles, mut ring, mut bits) = (Vec::new(), Vec::new(), Vec::new());
    let (mut grounded, mut gathered) = (GroundedPieceScratch::default(), Vec::new());
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        for level in LEVELS {
            for tile in window_tiles() {
                lattice(&terrain, tile, level, &mut xs, &mut zs);
                coverage::covering_triangles(
                    &roadbed,
                    &xs,
                    &zs,
                    level.edge_reach_m(),
                    &mut pieces,
                    &mut triangles,
                    &mut ring,
                    &mut bits,
                );
                coverage::rasterize(&triangles, &xs, &zs, &mut Vec::new(), &mut road);
                coverage::gather(
                    &roadbed,
                    [xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]],
                    &mut grounded,
                    &mut gathered,
                );
                for (j, &z) in zs.iter().enumerate() {
                    for (i, &x) in xs.iter().enumerate() {
                        let point = coverage::covered_height_at(&roadbed, x, z, &mut pieces);
                        assert_eq!(
                            coverage::covered_height_in(&gathered, x, z).map(f32::to_bits),
                            point.map(f32::to_bits),
                            "{name} gathered {level:?} ({x}, {z})"
                        );
                        assert_eq!(
                            road[j * xs.len() + i].to_bits(),
                            point.unwrap_or(f32::NEG_INFINITY).to_bits(),
                            "{name} {level:?} ({x}, {z})"
                        );
                    }
                }
            }
        }
    }
}

// Query scratch is thread-local in production and therefore outlives a simulation core. Equal
// local generations from two worlds must not reuse the first world's prepared base or inputs.
#[test]
fn query_scratch_distinguishes_indices_with_equal_generations() {
    let flat = terrain(|_, _| 0.0);
    let raised = terrain(|_, _| 400.0);
    let roadbed = RoadbedSystem::new(64.0);
    let (first_index, second_index) = (TerrainQueryIndex::default(), TerrainQueryIndex::default());
    let first = GradedSurface {
        terrain: &flat,
        roadbed: &roadbed,
        sites: &NoSites,
        query_index: Some(&first_index),
    };
    let second = GradedSurface {
        terrain: &raised,
        roadbed: &roadbed,
        sites: &NoSites,
        query_index: Some(&second_index),
    };
    let mut scratch = QueryScratch::default();
    let query = |surface: &GradedSurface<'_>, scratch: &mut QueryScratch| {
        surface.gather_near(1.0, 1.0, 1.01, scratch);
        surface.ground_height_near(1.005, 1.0, scratch)
    };
    assert_eq!(query(&first, &mut scratch).to_bits(), 0.0f64.to_bits());
    assert_eq!(query(&second, &mut scratch).to_bits(), 400.0f64.to_bits());
}

// The lattice deltas a scratch keeps for its preparation (a vehicle's contacts share them) go
// with it: two worlds read in turn through one scratch, at the same lattice points, each
// answer as a fresh scratch's.
#[test]
fn kept_lattice_deltas_go_with_their_preparation() {
    let graph = t_junction(true);
    let roadbed = compiled(&graph);
    let (sloped, tilted) = (terrain(|x, _| SLOPE * x), terrain(|_, z| 0.1 * z));
    let surfaces = [&sloped, &tilted].map(|terrain| GradedSurface {
        terrain,
        roadbed: &roadbed,
        sites: &NoSites,
        query_index: None,
    });
    let mut kept = QueryScratch::default();
    let mut differ = 0;
    for k in 0..40 {
        let (x, z) = (-30.0 + k as f64 * 1.37, 8.0 - k as f64 * 0.53);
        let mut answers = [0.0; 2];
        for (answer, surface) in answers.iter_mut().zip(&surfaces) {
            surface.gather_near(x, z, 2.5, &mut kept);
            for (dx, dz) in [(0.0, 0.0), (0.3, -0.2), (-2.2, 1.9), (2.4, 2.4)] {
                let (cx, cz) = (x + dx, z + dz);
                let near = surface.ground_height_near(cx, cz, &mut kept);
                assert_eq!(
                    near.to_bits(),
                    surface
                        .ground_height_at(cx, cz, &mut QueryScratch::default())
                        .to_bits(),
                    "({cx}, {cz})"
                );
                *answer += near;
            }
        }
        differ += usize::from(answers[0] != answers[1]);
    }
    assert!(differ > 30, "the worlds differ at the points read: {differ}");
}

#[test]
fn a_missing_node_piece_uncovers_its_gap_and_flips_no_other_region() {
    let graph = t_junction(true);
    let terrain = terrain(|x, _| SLOPE * x);
    let mut roadbed = compiled(&graph);
    let tiles = window_tiles();
    let before = bake(&terrain, &roadbed, &tiles, Level::Gl0, Evaluation::Lanes);
    let node = roadbed
        .piece_mesh(PieceId::Node(0))
        .expect("the T's node piece")
        .bounds_xz();
    roadbed.remove_piece_for_test(PieceId::Node(0));
    let after = bake(&terrain, &roadbed, &tiles, Level::Gl0, Evaluation::Lanes);
    // Two texels around the node piece: where its open chain ends lie.
    let near = [node[0] - 1.0, node[1] - 1.0, node[2] + 1.0, node[3] + 1.0];
    let mut uncovered = 0;
    for (old, new) in before.iter().zip(&after) {
        let origin = old.tile.origin();
        for (k, (a, b)) in old.texels.iter().zip(&new.texels).enumerate() {
            let (i, j) = (k % old.samples[0], k / old.samples[0]);
            let x = origin[0] + (i as f64 - 1.0) * 0.5;
            let z = origin[1] + (j as f64 - 1.0) * 0.5;
            let inside = x >= near[0] && x <= near[2] && z >= near[1] && z <= near[3];
            let (was, is) = (a[1].is_sign_negative(), b[1].is_sign_negative());
            if was != is {
                assert!(inside && was, "({x}, {z}) changed side outside the gap");
                uncovered += 1;
            }
        }
    }
    assert!(
        uncovered > 100,
        "the gap is uncovered ({uncovered} samples)"
    );
}

// T34 (b) (`TERRAIN-07-D` round 8): under the cut arm the `GL0` triangles across a straight edge
// stand at most at the seam's height on the seam, on the cut side through it and on the fill side
// below it by at most `k s / 2`, the sag the skirt covers (the fill arm ran them through the seam
// on a fill but above it where the ground beyond rose). Since `TERRAIN-79` the hidden samples
// continue the fill's falling ground: the fill bound is the edge rule's.
#[test]
fn gl0_triangles_stay_at_or_below_the_seam_height_across_straight_edges() {
    // A level road on an 8% cross slope: a cut on one side, a fill on the other.
    let mut graph = RegionGraph::new();
    let a = graph.add_node(Vector3::new(-90.0, 0.0, 0.3), NodeType::Junction);
    let b = graph.add_node(Vector3::new(90.0, 0.0, 0.3), NodeType::Junction);
    let points = (0..=9)
        .map(|i| Vector3::new(-90.0 + 20.0 * i as f32, 0.0, 0.3))
        .collect();
    graph.add_edge(road_edge(a, b, points, 7.0));
    graph.rebuild_intersection_clips();
    let roadbed = compiled(&graph);
    let terrain = terrain(|_, z| 0.08 * z);
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &NoSites,
        query_index: None,
    };
    let mut scratch = QueryScratch::default();
    let (mut pieces, mut segments) = (Vec::new(), Vec::new());
    roadbed.grounded_seams_in_bounds([-40.0, -20.0, 40.0, 20.0], &mut pieces, &mut segments);
    assert!(segments.len() >= 4);
    let (mut above, mut cut_miss, mut sag): (f64, f64, f64) = (f64::NEG_INFINITY, 0.0, 0.0);
    for [start, end] in &segments {
        if start.x.min(end.x) < -40.0 || start.x.max(end.x) > 40.0 {
            continue;
        }
        for step in 1..8 {
            let t = step as f64 / 8.0;
            let p = *start + (*end - *start) * t;
            let d = surface.ground_height_at(p.x, p.z, &mut scratch) - p.y;
            above = above.max(d);
            // The ground rises with z: the seam at the larger z is the cut's.
            if p.z > 0.3 {
                cut_miss = cut_miss.max(d.abs());
            } else {
                sag = sag.max(-d);
            }
        }
    }
    assert!(above < 1.0e-4, "the cut edge stands {above} m above the seam");
    assert!(cut_miss < 1.0e-4, "on the cut the graded ground misses the seam by {cut_miss} m");
    // The hidden samples continue the falling ground's line but never rise above the edge
    // (`TERRAIN-79`): on a lattice edge of length `L` crossing at fraction `a`, the sag is at
    // most `(g + 0.02) a (1 - a) L` for a fall `g` at most `k`, `(k + 0.02) L / 4` on the
    // diagonal (`k s / 2` before). This fill falls at the cone: 6.24 cm, as before.
    let bound = (TIE_IN_SLOPE + 0.02) * 0.5 * std::f64::consts::SQRT_2 / 4.0;
    assert!(sag > 0.0 && sag <= bound + 1.0e-4, "the fill sags {sag} m");
}

// TD7 (`T2` (c)): at every seam vertex the graded ground is at least the seam height, exactly
// the seam height outside a conflict, and above it (a wall) only in one.
#[test]
fn the_graded_ground_never_lies_below_a_seam() {
    use super::sample::evaluate;
    use super::seams::{SeamScratch, gather_road_seams};
    let mut walls = 0;
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        let (mut scratch, mut seams) = (SeamScratch::default(), Vec::new());
        gather_road_seams(
            &roadbed,
            [-200.0, -200.0, 200.0, 200.0],
            &mut scratch,
            &mut seams,
        );
        let mut base = super::sample::BaseWindow::default();
        base.fill(&terrain, [-200.0, -200.0, 200.0, 200.0]);
        for seam in seams
            .iter()
            .filter(|s| s.a[0].abs() < 100.0 && s.a[2].abs() < 100.0)
        {
            let [x, h, z] = seam.a;
            let all = (0..seams.len() as u32).map(super::sample::Listed::unbounded);
            let ground = base.at(x, z);
            let value = evaluate(x, z, ground, None, None, &seams, all, 2.0, None, false);
            assert!(
                value.height >= h,
                "{name}: ground {} below seam {h}",
                value.height
            );
            if value.conflict {
                walls += usize::from(value.height > h);
            } else {
                assert_eq!(value.height.to_bits(), h.to_bits(), "{name}: ({x}, {z})");
            }
        }
    }
    assert!(walls > 0, "the conflict fixture walls its lower road");
}

// T19 (a): the pruned queries answer bitwise as the evaluation over every seam within the cap,
// on every fixture and on the sloped T with sites, one point at a time and through the gather
// variant. On the conflict pair cut into a 0.6 slope, the lower road's cut holds the ground
// T32 (a): a ring meets exactly the closed cells it touches. A triangle touching a cell at one
// point (a vertex, or a side through its corner) meets it, the next float away does not; a cell
// inside a ring is met with no corner or side of the ring in it; a non-convex ring's notch is not.
#[test]
fn rings_meet_exactly_the_closed_cells_they_touch() {
    use super::coverage::mark_met_cells;
    let sides = [-10.0, 0.0, 10.0, 20.0];
    // Cell `(i, j)` at `j * 3 + i`.
    let marked = |ring: &[[f64; 2]]| {
        let mut out = [false; 9];
        mark_met_cells(&sides, &sides, ring, &mut out);
        out.map(u8::from)
    };
    let up = |v: f64| f64::from_bits(v.to_bits() + 1);
    assert_eq!(
        marked(&[[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]]),
        [1, 1, 1, 1, 1, 1, 1, 1, 0]
    );
    assert_eq!(
        marked(&[[1.0, 1.0], [9.0, 1.0], [1.0, 9.0]]),
        [0, 0, 0, 0, 1, 0, 0, 0, 0]
    );
    // A side on the line between two cells meets both.
    assert_eq!(
        marked(&[[10.0, 2.0], [15.0, 8.0], [10.0, 8.0]]),
        [0, 0, 0, 0, 1, 1, 0, 0, 0]
    );
    assert_eq!(
        marked(&[[up(10.0), 2.0], [15.0, 8.0], [up(10.0), 8.0]]),
        [0, 0, 0, 0, 0, 1, 0, 0, 0]
    );
    // The side `x + z = 20` passes through the corner (10, 10) alone.
    assert_eq!(
        marked(&[[0.0, 20.0], [20.0, 0.0], [20.0, 20.0]]),
        [0, 0, 1, 0, 1, 1, 1, 1, 1]
    );
    let (a, b) = (up(20.0), up(up(20.0)));
    assert_eq!(
        marked(&[[0.0, a], [a, 0.0], [b, b]]),
        [0, 0, 0, 0, 0, 1, 0, 1, 1]
    );
    assert_eq!(
        marked(&[[-100.0, -100.0], [100.0, -100.0], [0.0, 100.0]]),
        [1; 9]
    );
    let notched = [
        [-10.0, -10.0],
        [20.0, -10.0],
        [20.0, -1.0],
        [-1.0, -1.0],
        [-1.0, 20.0],
        [-10.0, 20.0],
    ];
    assert_eq!(marked(&notched), [1, 1, 1, 1, 0, 0, 1, 0, 0]);
}

// T32 (a): on the sloped T with sites and the sloped four-way, every point of a 0.5 m lattice
// that `mask_at` finds `Road` or `Pad` lies in a marked cell (every cell holding it, the sides
// shared by two cells included), and every marked cell has such a point within one lattice
// diagonal of it. The area query leaves the scratch's point queries exact.
#[test]
fn cells_met_by_roads_and_pads_hold_every_road_and_pad_point() {
    let sites = crate::simulation::terrain::graded::site_fixtures::fixture_sites();
    let cases = [
        ("t_slope_sites", t_junction(true), true),
        ("four_way_slope", hub(&[180.0, 0.0, 90.0, 270.0], true), false),
    ];
    let terrain = terrain(|x, _| SLOPE * x);
    // 7.5 m cells; their sides lie on the lattice.
    let xs: Vec<f64> = (0..=20).map(|i| -75.0 + 7.5 * f64::from(i)).collect();
    let zs: Vec<f64> = (0..=17).map(|j| -52.5 + 7.5 * f64::from(j)).collect();
    let columns = xs.len() - 1;
    for (name, graph, with_sites) in cases {
        let roadbed = compiled(&graph);
        let surface = GradedSurface {
            terrain: &terrain,
            roadbed: &roadbed,
            sites: if with_sites { &sites } else { &NoSites },
            query_index: None,
        };
        let mut scratch = QueryScratch::default();
        let mut marked = Vec::new();
        surface.mark_cells_met_by_roads_and_pads(&xs, &zs, &mut marked, &mut scratch);
        let mut near = vec![false; marked.len()];
        let (mut points, mut met) = (0, 0);
        for j in 0..=255 {
            for i in 0..=300 {
                let (x, z) = (-75.0 + 0.5 * f64::from(i), -52.5 + 0.5 * f64::from(j));
                if !matches!(
                    surface.mask_at(x, z, &mut scratch),
                    GroundClass::Road | GroundClass::Pad
                ) {
                    continue;
                }
                points += 1;
                for (cj, z_side) in zs.windows(2).enumerate() {
                    for (ci, x_side) in xs.windows(2).enumerate() {
                        let k = cj * columns + ci;
                        let holds = |side: &[f64], v: f64, pad: f64| {
                            side[0] - pad <= v && v <= side[1] + pad
                        };
                        if holds(x_side, x, 0.0) && holds(z_side, z, 0.0) {
                            assert!(marked[k], "{name}: ({x}, {z}) in unmarked cell {ci}, {cj}");
                        }
                        if holds(x_side, x, 0.71) && holds(z_side, z, 0.71) {
                            near[k] = true;
                        }
                    }
                }
            }
        }
        for (k, (&marked, &near)) in marked.iter().zip(&near).enumerate() {
            met += usize::from(marked);
            assert!(!marked || near, "{name}: cell {k} marked far from every road and pad");
        }
        assert!(points > 1_000 && met > 20, "{name}: {points} points, {met} cells");
    }
}

// below its base, and the upper road's lower bound, whose cone holds the base, lifts it: the
// second pass changes those values.
#[test]
fn pruned_queries_equal_the_evaluation_over_every_seam() {
    let sites = crate::simulation::terrain::graded::site_fixtures::fixture_sites();
    let mut cases: Vec<_> = fixtures()
        .into_iter()
        .map(|(name, graph, terrain)| (name, graph, terrain, false))
        .collect();
    cases.push((
        "t_slope_sites",
        t_junction(true),
        terrain(|x, _| SLOPE * x),
        true,
    ));
    cases.push(("conflict_cut", conflict(), terrain(|_, z| 0.6 * z), false));
    let mut lifts = 0;
    for (name, graph, terrain, with_sites) in cases {
        let roadbed = compiled(&graph);
        let surface = GradedSurface {
            terrain: &terrain,
            roadbed: &roadbed,
            sites: if with_sites { &sites } else { &NoSites },
            query_index: None,
        };
        let mut pruned = QueryScratch::default();
        let mut reference = QueryScratch::default();
        reference.unpruned = true;
        let (mut listed, mut gathered) = (0, 0);
        for i in 0..1_200 {
            let t = i as f64 * 0.618_033_988_75;
            let (x, z) = (-70.0 + t.fract() * 140.0, -45.0 + (t * 7.3).fract() * 100.0);
            let at = format!("{name} ({x}, {z})");
            let expected = surface.ground_height_at(x, z, &mut reference);
            assert_eq!(
                surface.ground_height_at(x, z, &mut pruned).to_bits(),
                expected.to_bits(),
                "ground {at}"
            );
            let (kept, all) = pruned.listed(&surface);
            (listed, gathered) = (listed + kept, gathered + all);
            let height = surface.surface_height_at(x, z, &mut pruned).to_bits();
            assert_eq!(
                height,
                surface.surface_height_at(x, z, &mut reference).to_bits(),
                "surface {at}"
            );
            assert_eq!(
                surface.mask_at(x, z, &mut pruned),
                surface.mask_at(x, z, &mut reference),
                "mask {at}"
            );
            let normal = surface.normal_at(x, z, &mut pruned).map(f64::to_bits);
            assert_eq!(
                normal,
                surface.normal_at(x, z, &mut reference).map(f64::to_bits),
                "normal {at}"
            );
            let pose = surface.surface_height_and_normal_at(x, z, &mut pruned);
            let pose_reference = surface.surface_height_and_normal_at(x, z, &mut reference);
            assert_eq!(
                (pose.0.to_bits(), pose.1.map(f64::to_bits)),
                (
                    pose_reference.0.to_bits(),
                    pose_reference.1.map(f64::to_bits)
                ),
                "surface pose {at}"
            );
            assert_eq!(pose.0.to_bits(), height);
            if roadbed.height_at(x as f32, z as f32).is_none() {
                assert_eq!(pose.1.map(f64::to_bits), normal);
            }
            // A vehicle's contacts: one gather within 2.5 m, every contact as its own query.
            surface.gather_near(x, z, 2.5, &mut pruned);
            for (dx, dz) in [(0.0, 0.0), (2.5, -2.5), (-2.4, 1.3), (0.7, 2.5)] {
                let (cx, cz) = (x + dx, z + dz);
                assert_eq!(
                    surface.surface_height_near(cx, cz, &mut pruned).to_bits(),
                    surface.surface_height_at(cx, cz, &mut reference).to_bits(),
                    "near {at} + ({dx}, {dz})"
                );
                assert_eq!(
                    surface.mask_near(cx, cz, &mut pruned),
                    surface.mask_at(cx, cz, &mut reference),
                    "mask near {at} + ({dx}, {dz})"
                );
            }
        }
        assert!(listed * 4 < gathered, "{name}: listed {listed} of {gathered}");
        lifts += pruned.lifts.get();
    }
    assert!(lifts > 0, "the second pass changes some cut point");
}

#[test]
fn queries_answer_from_the_baked_lattice() {
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        let surface = GradedSurface {
            terrain: &terrain,
            roadbed: &roadbed,
            sites: &NoSites,
            query_index: None,
        };
        let mut scratch = QueryScratch::default();
        let tile = TileKey { x: -1, z: 0 };
        let payload = &bake(&terrain, &roadbed, &[tile], Level::Gl0, Evaluation::Lanes)[0];
        let origin = tile.origin();
        for j in (1..130).step_by(7) {
            for i in (1..130).step_by(5) {
                let (x, z) = (
                    origin[0] + (i - 1) as f64 * 0.5,
                    origin[1] + (j - 1) as f64 * 0.5,
                );
                let texel = payload.texels[j * payload.samples[0] + i];
                let base = surface.base_height_at(x, z, &mut scratch);
                let ground = surface.ground_height_at(x, z, &mut scratch);
                assert_eq!(
                    ground.to_bits(),
                    (base + f64::from(texel[0])).to_bits(),
                    "{name} ({x}, {z})"
                );
                let mask = surface.mask_at(x, z, &mut scratch);
                assert_eq!(
                    mask == GroundClass::Road,
                    texel[1].is_sign_negative(),
                    "{name} ({x}, {z})"
                );
                if mask != GroundClass::Road {
                    assert_eq!(
                        mask == GroundClass::Graded,
                        texel[0] != 0.0,
                        "{name} ({x}, {z})"
                    );
                }
                let normal = surface.normal_at(x, z, &mut scratch);
                assert!(
                    (normal[0].powi(2) + normal[1].powi(2) + normal[2].powi(2) - 1.0).abs() < 1e-9
                );
            }
        }
        // A ray straight down onto bare ground hits the base, onto a road the road.
        let far = surface.raycast_surface([-100.0, 50.0, -100.0], [0.0, -1.0, 0.0], &mut scratch);
        let base = surface.base_height_at(-100.0, -100.0, &mut scratch);
        assert!(
            (far.expect("hits the ground")[1] - base).abs() < 1e-6,
            "{name}"
        );
        if let Some(height) = roadbed.height_at(-30.0, 0.0) {
            let road = surface.raycast_surface([-30.0, 50.0, 0.0], [0.0, -1.0, 0.0], &mut scratch);
            let hit = road.expect("hits the road")[1];
            assert!((hit - f64::from(height)).abs() < 1e-3, "{name}");
        }
        let oblique = surface.raycast_base([-100.0, 40.0, -100.0], [1.0, -1.0, 0.5], &mut scratch);
        let [x, y, z] = oblique.expect("hits the base");
        assert!(
            (y - surface.base_height_at(x, z, &mut scratch)).abs() < 1e-6,
            "{name}"
        );
    }
}

#[test]
fn a_gathered_quiet_surface_equals_the_bilinear_base_bitwise() {
    let terrain = terrain(|x, z| 0.013 * x * z + 0.17 * x - 0.09 * z);
    let roadbed = RoadbedSystem::new(64.0);
    let surface = GradedSurface {
        terrain: &terrain,
        roadbed: &roadbed,
        sites: &NoSites,
        query_index: None,
    };
    let mut gathered = QueryScratch::default();
    surface.gather_near(0.0, 0.0, 2.5, &mut gathered);
    for (x, z) in [(0.0, 0.0), (2.5, -2.5), (-2.4, 1.3), (0.7, 2.5)] {
        assert_eq!(
            surface.surface_height_near(x, z, &mut gathered).to_bits(),
            surface
                .surface_height_at(x, z, &mut QueryScratch::default())
                .to_bits(),
            "({x}, {z})"
        );
    }
}

#[test]
fn road_changes_select_every_tile_they_alter() {
    for (name, graph, terrain) in conflict_fixtures() {
        let roadbed = compiled(&graph);
        let tiles: Vec<TileKey> = (-3..3)
            .flat_map(|x| (-3..3).map(move |z| TileKey { x, z }))
            .collect();
        for level in [Level::Gl0, Level::Gl2] {
            let mut edited = roadbed.clone();
            drop(edited.take_terrain_changes());
            let before = bake(&terrain, &edited, &tiles, level, Evaluation::Lanes);
            edited.remove_piece_for_test(PieceId::Node(0));
            let changes = edited.take_terrain_changes();
            let mut dirty = Vec::new();
            dirty_tiles_for_road_changes(
                &terrain,
                &roadbed,
                &edited,
                &NoSites,
                &changes,
                level,
                &mut SelectScratch::default(),
                &mut dirty,
            );
            let after = bake(&terrain, &edited, &tiles, level, Evaluation::Lanes);
            let mut changed = 0;
            for (old, new) in before.iter().zip(&after) {
                if texel_bits(old) != texel_bits(new) {
                    changed += 1;
                    assert!(
                        dirty.contains(&old.tile),
                        "{name} {level:?}: {:?} changed",
                        old.tile
                    );
                }
            }
            assert!(changed > 0 && dirty.len() < tiles.len(), "{name} {level:?}");
        }
    }
}

// `TERRAIN-07-E`, T42: a selection by a camera's level rule is, at each level, the plain
// selection at that level over the tiles the rule gives that level.
#[test]
fn a_level_rule_selects_each_tile_at_its_own_level() {
    let rule = LevelRule {
        view: Some(LevelView {
            // Ends closer than the renderer's, so the fixtures' few changed tiles span levels.
            camera: [10.0, 5.0, -20.0],
            level_end_m: [48.0, 96.0, 2000.0],
            gl3_end_m: [5000.0, 12000.0, f64::INFINITY],
        }),
    };
    let mut spanning = 0;
    for (name, graph, terrain) in conflict_fixtures() {
        let roadbed = compiled(&graph);
        let mut edited = roadbed.clone();
        drop(edited.take_terrain_changes());
        edited.remove_piece_for_test(PieceId::Node(0));
        let changes = edited.take_terrain_changes();
        let mut scratch = StageScratch::default();
        let selected = scratch
            .select_road_edit(&terrain, &roadbed, &edited, &NoSites, &changes, &rule)
            .to_vec();
        let mut expected = Vec::new();
        for level in ALL_LEVELS {
            let mut dirty = Vec::new();
            dirty_tiles_for_road_changes(
                &terrain,
                &roadbed,
                &edited,
                &NoSites,
                &changes,
                level,
                &mut SelectScratch::default(),
                &mut dirty,
            );
            let own = dirty
                .into_iter()
                .filter(|&tile| rule.level_of(tile) == level);
            expected.extend(own.map(|tile| (level, tile)));
        }
        assert_eq!(selected, expected, "{name}");
        let levels: std::collections::BTreeSet<_> =
            selected.iter().map(|&(level, _)| level).collect();
        spanning += usize::from(levels.len() > 1);
    }
    assert!(spanning > 0, "some fixture's tiles span levels");
}

// `TERRAIN-07-E`: the inputs gathered without sampling are the bake's own on every fixture and
// level, and a stage adopts exactly the held tiles whose inputs are unchanged: after a node
// piece's removal every staged tile is the fresh bake, and the tiles beyond its reach are adopted.
#[test]
fn gathered_inputs_are_the_bakes_and_a_stage_adopts_by_inputs() {
    let tiles: Vec<TileKey> = (-3..3)
        .flat_map(|x| (-3..3).map(move |z| TileKey { x, z }))
        .collect();
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        for level in LEVELS {
            for payload in bake(&terrain, &roadbed, &tiles, level, Evaluation::Lanes) {
                let mut inputs = TileInputs::default();
                tile_inputs(
                    &terrain,
                    &roadbed,
                    &NoSites,
                    payload.tile,
                    level,
                    &mut inputs,
                )
                .expect("the inputs gather");
                assert_eq!(
                    inputs, payload.inputs,
                    "{name} {level:?} {:?}",
                    payload.tile
                );
            }
        }
        let wanted: Vec<(Level, TileKey)> = tiles.iter().map(|&tile| (Level::Gl0, tile)).collect();
        let mut scratch = StageScratch::default();
        let none = TileStage::default();
        let (first, stats) =
            stage_tiles(&terrain, &roadbed, &NoSites, &wanted, &none, &mut scratch).unwrap();
        assert_eq!((stats.adopted, stats.baked), (0, tiles.len()), "{name}");
        let (again, stats) =
            stage_tiles(&terrain, &roadbed, &NoSites, &wanted, &first, &mut scratch).unwrap();
        assert_eq!(
            (stats.adopted, stats.baked),
            (tiles.len(), 0),
            "{name}: equal inputs adopt"
        );
        scratch.retire(first, &again);
        let mut edited = roadbed.clone();
        edited.remove_piece_for_test(PieceId::Node(0));
        let (staged, stats) =
            stage_tiles(&terrain, &edited, &NoSites, &wanted, &again, &mut scratch).unwrap();
        let fresh = bake(&terrain, &edited, &tiles, Level::Gl0, Evaluation::Lanes);
        for (held, fresh) in staged.tiles().iter().zip(&fresh) {
            assert_same(
                &held.payload,
                fresh,
                &format!("{name}: staged after the removal"),
            );
            let kept = again.get(Level::Gl0, held.tile).unwrap();
            assert_eq!(
                Arc::ptr_eq(kept, &held.payload),
                kept.inputs == fresh.inputs,
                "{name}: {:?} is adopted exactly when its inputs are unchanged",
                held.tile
            );
        }
        assert!(stats.adopted > 0 && stats.baked > 0, "{name}: {stats:?}");
    }
}

// The reference fixtures' 16 tiles around the junction at every level on the shared pool,
// p50 and p95 of 50 warm runs, with the reach, candidates and row maxima (`T1`, `T7`), and one
// tile at a time on the calling thread. Set the workers with RAYON_NUM_THREADS.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_graded_tiles -- --ignored --nocapture"]
fn benchmark_graded_tiles() {
    let tiles = window_tiles();
    let workers = crate::thread_pools::install(rayon::current_num_threads);
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        for level in LEVELS {
            let mut out = Vec::new();
            let mut totals = Vec::new();
            for run in 0..55 {
                let start = Instant::now();
                bake_tiles(&terrain, &roadbed, &NoSites, &tiles, level, &mut out)
                    .expect("tiles bake");
                if run >= 5 {
                    totals.push(start.elapsed().as_secs_f64() * 1e3);
                }
            }
            let mut per_tile = Vec::new();
            let mut one = Vec::new();
            for &tile in &tiles {
                let start = Instant::now();
                bake_tiles_with(
                    &terrain,
                    &roadbed,
                    &NoSites,
                    &[tile],
                    level,
                    Evaluation::Lanes,
                    &mut one,
                )
                .expect("bakes");
                if one[0].graded {
                    per_tile.push(start.elapsed().as_secs_f64() * 1e3);
                }
            }
            totals.sort_by(f64::total_cmp);
            per_tile.sort_by(f64::total_cmp);
            let samples: u64 = out.iter().map(|p| p.texels.len() as u64).sum();
            let candidates: u64 = out.iter().map(|p| p.stats.candidates).sum();
            let reach_seams: usize = out.iter().map(|p| p.stats.window_seams).sum();
            let reach_sum: f64 = out.iter().map(|p| p.stats.reach_sum_m).sum();
            eprintln!(
                "GRADED_TILES {}",
                serde_json::json!({
                    "fixture": name, "level": format!("{level:?}"), "workers": workers,
                    "tiles": tiles.len(), "graded": out.iter().filter(|p| p.graded).count(),
                    "total_ms_p50": totals[totals.len() / 2],
                    "total_ms_p95": totals[totals.len() * 95 / 100],
                    "tile_ms_p50": per_tile.get(per_tile.len() / 2).copied().unwrap_or(0.0),
                    "tile_ms_max": per_tile.last().copied().unwrap_or(0.0),
                    "window_seams_max": out.iter().map(|p| p.stats.window_seams).max(),
                    "reach_mean_m": reach_sum / reach_seams.max(1) as f64,
                    "reach_max_m": out.iter().map(|p| p.stats.reach_max_m).fold(0.0, f64::max),
                    "seams_per_sample": candidates as f64 / samples.max(1) as f64,
                    "second_pass_samples": out.iter().map(|p| p.stats.second_pass_samples).sum::<u32>(),
                    "row_seams_max": out.iter().map(|p| p.seams.len()).max(),
                    "conflicts": out.iter().map(|p| p.stats.conflicts).sum::<u32>(),
                    "seam_conflicts": out.iter().map(|p| p.stats.seam_conflicts).sum::<u32>(),
                })
            );
        }
    }
}

// Point queries near the T junction: ground, surface, mask and normal, per query on the
// calling thread, median of 5 runs over 2,000 points.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_graded_point_queries -- --ignored --nocapture"]
fn benchmark_graded_point_queries() {
    for (name, graph, terrain) in fixtures() {
        let roadbed = compiled(&graph);
        let surface = GradedSurface {
            terrain: &terrain,
            roadbed: &roadbed,
            sites: &NoSites,
            query_index: None,
        };
        let mut scratch = QueryScratch::default();
        let points: Vec<(f64, f64)> = (0..2_000)
            .map(|i| {
                let t = i as f64 * 0.618_033_988_75;
                (
                    -60.0 + (t.fract() * 120.0),
                    -20.0 + ((t * 7.3).fract() * 70.0),
                )
            })
            .collect();
        let mut record = serde_json::json!({ "fixture": name });
        let mut time = |label: &str, run: &mut dyn FnMut(f64, f64) -> f64| {
            let mut runs = Vec::new();
            let mut sum = 0.0;
            for _ in 0..5 {
                let start = Instant::now();
                for &(x, z) in &points {
                    sum += run(x, z);
                }
                runs.push(start.elapsed().as_secs_f64() * 1e6 / points.len() as f64);
            }
            runs.sort_by(f64::total_cmp);
            record[format!("{label}_us")] = runs[2].into();
            std::hint::black_box(sum);
        };
        time("ground", &mut |x, z| {
            surface.ground_height_at(x, z, &mut scratch)
        });
        time("surface", &mut |x, z| {
            surface.surface_height_at(x, z, &mut scratch)
        });
        time("mask", &mut |x, z| {
            f64::from(u8::from(surface.mask_at(x, z, &mut scratch) == GroundClass::Graded))
        });
        time("normal", &mut |x, z| {
            surface.normal_at(x, z, &mut scratch)[1]
        });
        time("base", &mut |x, z| {
            surface.base_height_at(x, z, &mut scratch)
        });
        // A vehicle's four contacts within 2.5 m: one gather, per contact (T19 (a)).
        time("near4", &mut |x, z| {
            surface.gather_near(x, z, 2.5, &mut scratch);
            [(2.5, 1.0), (2.5, -1.0), (-2.5, 1.0), (-2.5, -1.0)]
                .iter()
                .map(|(dx, dz)| surface.surface_height_near(x + dx, z + dz, &mut scratch))
                .sum::<f64>()
                / 4.0
        });
        eprintln!("GRADED_QUERIES {record}");
    }
}

// Locality: a fixed T junction at the origin with a growing grid of background streets from
// 400 m out. The edit (the T's node piece dropped and rebuilt) selects and bakes the same
// tiles to the same bits at every size, at a flat cost. Background setup is not timed.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_graded_tiles_locality -- --ignored --nocapture"]
fn benchmark_graded_tiles_locality() {
    let terrain = TerrainSystem::with_chunking(2_001, 2_001, 8.0, 64, 0.0);
    // The first size's dirty tiles and their texel bits.
    type Local = (Vec<TileKey>, Vec<Vec<[u32; 4]>>);
    let mut reference: Option<Local> = None;
    for blocks in [0usize, 8, 24, 48] {
        let mut graph = t_junction(false);
        // Background: a square street grid of `blocks` x `blocks` 96 m blocks, south-east of the
        // junction from 400 m.
        let mut ids = Vec::new();
        for j in 0..=blocks {
            for i in 0..=blocks {
                let (x, z) = (400.0 + 96.0 * i as f32, 400.0 + 96.0 * j as f32);
                ids.push(graph.add_node(point(x, z, false), NodeType::Junction));
            }
        }
        let side = blocks + 1;
        for j in 0..=blocks {
            for i in 0..=blocks {
                if i < blocks {
                    connect(
                        &mut graph,
                        ids[j * side + i],
                        ids[j * side + i + 1],
                        7.0,
                        false,
                    );
                }
                if j < blocks {
                    connect(
                        &mut graph,
                        ids[j * side + i],
                        ids[(j + 1) * side + i],
                        7.0,
                        false,
                    );
                }
            }
        }
        graph.rebuild_intersection_clips();
        let roadbed = compiled(&graph);
        let edges = graph.edge_count();
        let mut times = Vec::new();
        let (mut dirty, mut out) = (Vec::new(), Vec::new());
        let mut scratch = SelectScratch::default();
        for run in 0..12 {
            let mut edited = roadbed.clone();
            drop(edited.take_terrain_changes());
            edited.remove_piece_for_test(PieceId::Node(0));
            let changes = edited.take_terrain_changes();
            let start = Instant::now();
            dirty_tiles_for_road_changes(
                &terrain,
                &roadbed,
                &edited,
                &NoSites,
                &changes,
                Level::Gl0,
                &mut scratch,
                &mut dirty,
            );
            bake_tiles(&terrain, &edited, &NoSites, &dirty, Level::Gl0, &mut out).expect("bakes");
            if run >= 2 {
                times.push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        times.sort_by(f64::total_cmp);
        let bits: Vec<Vec<[u32; 4]>> = out.iter().map(texel_bits).collect();
        match &reference {
            None => reference = Some((dirty.clone(), bits)),
            Some((tiles, texels)) => {
                assert_eq!(&dirty, tiles, "the same tiles at {edges} edges");
                assert!(texels == &bits, "the same bits at {edges} edges");
            }
        }
        eprintln!(
            "GRADED_LOCALITY {}",
            serde_json::json!({
                "edges": edges, "pieces": roadbed.pieces_in_bounds([-1.0e7, -1.0e7, 1.0e7, 1.0e7]).count(), "tiles": dirty.len(),
                "workers": crate::thread_pools::install(rayon::current_num_threads),
                "stage_ms_p50": times[times.len() / 2], "stage_ms_max": times[times.len() - 1],
            })
        );
    }
}

// Locality of a bridge deck's edit (`TERRAIN-90`): a fixed low deck lying on the ground at the
// origin (its span the edit, dropped and rebuilt) with a growing grid of background streets from
// 400 m out, every third background street a deck too. The edit selects and bakes the same
// tiles to the same bits at every size, at a flat cost. Background setup is not timed.
#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_graded_deck_locality -- --ignored --nocapture"]
fn benchmark_graded_deck_locality() {
    use crate::simulation::network::types::EdgeClass;
    let terrain = TerrainSystem::with_chunking(2_001, 2_001, 8.0, 64, 0.0);
    type Local = (Vec<TileKey>, Vec<Vec<[u32; 4]>>);
    let mut reference: Option<Local> = None;
    for blocks in [0usize, 8, 24, 48] {
        let mut graph = RegionGraph::new();
        let ends = [-60.0f32, 60.0].map(|x| graph.add_node(point(x, 0.0, false), NodeType::Junction));
        let span = connect(&mut graph, ends[0], ends[1], 7.0, false);
        graph.edge_mut(span).class = EdgeClass::Bridge;
        let mut ids = Vec::new();
        for j in 0..=blocks {
            for i in 0..=blocks {
                let (x, z) = (400.0 + 96.0 * i as f32, 400.0 + 96.0 * j as f32);
                ids.push(graph.add_node(point(x, z, false), NodeType::Junction));
            }
        }
        let side = blocks + 1;
        for j in 0..=blocks {
            for i in 0..=blocks {
                let pairs = [(i < blocks, j * side + i + 1), (j < blocks, (j + 1) * side + i)];
                for (present, other) in pairs {
                    if present {
                        let edge = connect(&mut graph, ids[j * side + i], ids[other], 7.0, false);
                        if edge.is_multiple_of(3) {
                            graph.edge_mut(edge).class = EdgeClass::Bridge;
                        }
                    }
                }
            }
        }
        graph.rebuild_intersection_clips();
        let roadbed = compiled(&graph);
        let edges = graph.edge_count();
        let mut times = Vec::new();
        let (mut dirty, mut out) = (Vec::new(), Vec::new());
        let mut scratch = SelectScratch::default();
        for run in 0..12 {
            let mut edited = roadbed.clone();
            drop(edited.take_terrain_changes());
            edited.remove_piece_for_test(PieceId::Span(span));
            let changes = edited.take_terrain_changes();
            let start = Instant::now();
            dirty_tiles_for_road_changes(
                &terrain,
                &roadbed,
                &edited,
                &NoSites,
                &changes,
                Level::Gl0,
                &mut scratch,
                &mut dirty,
            );
            bake_tiles(&terrain, &edited, &NoSites, &dirty, Level::Gl0, &mut out).expect("bakes");
            if run >= 2 {
                times.push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        times.sort_by(f64::total_cmp);
        let bits: Vec<Vec<[u32; 4]>> = out.iter().map(texel_bits).collect();
        // The deck changed the ground under it: its tiles are dirty.
        assert!(!dirty.is_empty(), "the deck's edit dirties its tiles");
        match &reference {
            None => reference = Some((dirty.clone(), bits)),
            Some((tiles, texels)) => {
                assert_eq!(&dirty, tiles, "the same tiles at {edges} edges");
                assert!(texels == &bits, "the same bits at {edges} edges");
            }
        }
        eprintln!(
            "GRADED_DECK_LOCALITY {}",
            serde_json::json!({
                "edges": edges, "pieces": roadbed.pieces_in_bounds([-1.0e7, -1.0e7, 1.0e7, 1.0e7]).count(), "tiles": dirty.len(),
                "workers": crate::thread_pools::install(rayon::current_num_threads),
                "stage_ms_p50": times[times.len() / 2], "stage_ms_max": times[times.len() - 1],
            })
        );
    }
}
