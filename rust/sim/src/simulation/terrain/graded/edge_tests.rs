// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-79` acceptance: the drawn `GL0` terrain against the road top along every seam of a
//! straight street on ground at its kerb line, at angles off the lattice, level and climbing.

use super::edge_census_fixtures::gaps_in;
use super::fixtures::{compiled, terrain, window_tiles};
use super::tile::lattice;
use super::*;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::CURB_STEP_HEIGHT_M;
use crate::simulation::network::roadbed::fixtures::road_edge;
use crate::simulation::network::types::NodeType;
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector3;

// A straight 7 m street `degrees` off the lattice, 180 m long, climbing at `grade` along itself,
// and the plane through its kerb line (`TERRAIN-77`: ground at the kerb line) plus `cross` times
// the distance across it, with that plane's gradient.
fn street(degrees: f32, grade: f32, cross: f32) -> (RegionGraph, TerrainSystem, [f64; 2]) {
    let (s, c) = degrees.to_radians().sin_cos();
    let mut graph = RegionGraph::new();
    let at = |d: f32| Vector3::new(d * c + 0.37, grade * d, d * s + 0.21);
    let a = graph.add_node(at(-90.0), NodeType::Junction);
    let b = graph.add_node(at(90.0), NodeType::Junction);
    let points = (0..=9).map(|i| at(-90.0 + 20.0 * i as f32)).collect();
    graph.add_edge(road_edge(a, b, points, 7.0));
    graph.rebuild_intersection_clips();
    let ground = terrain(move |x, z| {
        let (along, across) = (
            (x - 0.37) * c + (z - 0.21) * s,
            (z - 0.21) * c - (x - 0.37) * s,
        );
        grade * along + cross * across + CURB_STEP_HEIGHT_M
    });
    let gradient = [
        f64::from(grade * c - cross * s),
        f64::from(grade * s + cross * c),
    ];
    (graph, ground, gradient)
}

// The drawn terrain less the road top at the ends of every seam part inside a `GL0` triangle,
// split by whether the ground beside that seam is level with or rises from the road edge
// (`[lowest, highest]` each), and over all.
#[derive(Debug)]
struct Census {
    level_or_rising: [f64; 2],
    falling: [f64; 2],
    ends: usize,
}

fn census(graph: &RegionGraph, ground: &TerrainSystem, gradient: [f64; 2]) -> Census {
    let roadbed = compiled(graph);
    let mut out = Vec::new();
    bake_tiles(
        ground,
        &roadbed,
        &NoSites,
        &window_tiles(),
        Level::Gl0,
        &mut out,
    )
    .expect("tiles bake");
    let mut result = Census {
        level_or_rising: [f64::INFINITY, f64::NEG_INFINITY],
        falling: [f64::INFINITY, f64::NEG_INFINITY],
        ends: 0,
    };
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    let mut base = sample::BaseWindow::default();
    for payload in &out {
        lattice(ground, payload.tile, Level::Gl0, &mut xs, &mut zs);
        base.fill(ground, [xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]]);
        let width = xs.len();
        let drawn = |i: usize, j: usize| {
            base.at(xs[i], zs[j]) + f64::from(payload.texels[j * width + i][0])
        };
        let origin = payload.tile.origin();
        for (row, seam) in payload.seams.iter().enumerate() {
            let [ax, az, bx, bz] = seam.map(f64::from);
            let [ha, hb] = payload.seam_heights[row].map(f64::from);
            let (a, b) = (
                [ax + origin[0], az + origin[1]],
                [bx + origin[0], bz + origin[1]],
            );
            // The ground's side: a point 0.3 m off the seam's middle that no road covers.
            let (mx, mz) = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            if length == 0.0 {
                continue;
            }
            let normal = [(b[1] - a[1]) / length, -(b[0] - a[0]) / length];
            let outward = if roadbed
                .height_at((mx + 0.3 * normal[0]) as f32, (mz + 0.3 * normal[1]) as f32)
                .is_none()
            {
                normal
            } else {
                [-normal[0], -normal[1]]
            };
            let rising = gradient[0] * outward[0] + gradient[1] * outward[1] >= -1.0e-9;
            // The tile's own squares that the seam's box meets.
            let span = |lines: &[f64], lo: f64, hi: f64| {
                let first = lines.partition_point(|&v| v < lo).saturating_sub(1).max(1);
                let last = lines.partition_point(|&v| v <= hi).min(lines.len() - 2);
                first..last
            };
            for j in span(&zs, a[1].min(b[1]), a[1].max(b[1])) {
                for i in span(&xs, a[0].min(b[0]), a[0].max(b[0])) {
                    let corner = |i: usize, j: usize| [xs[i], zs[j], drawn(i, j)];
                    let (p00, p10, p01, p11) = (
                        corner(i, j),
                        corner(i + 1, j),
                        corner(i, j + 1),
                        corner(i + 1, j + 1),
                    );
                    for triangle in [[p00, p10, p11], [p00, p11, p01]] {
                        for gap in gaps_in(&triangle, a, b, [ha, hb]).into_iter().flatten() {
                            let bucket = if rising {
                                &mut result.level_or_rising
                            } else {
                                &mut result.falling
                            };
                            *bucket = [bucket[0].min(gap), bucket[1].max(gap)];
                            result.ends += 1;
                        }
                    }
                }
            }
        }
    }
    result
}

// `TERRAIN-79` bar 1: on a street whose ground lies at its kerb line, along every seam the `GL0`
// triangles lie at most 0.5 cm below the road top where the ground is level with or rises from
// the edge (8.8 cm before), and never above it beyond the road-top tolerance; falling ground (the
// low end of a climbing street, the fill side of a cross slope) is reported.
#[test]
fn gl0_terrain_meets_a_seated_street_edge_within_half_a_centimetre() {
    let mut level_ends = 0;
    for grade in [0.0, 0.08] {
        for degrees in [0.0, 5.2, 17.0, 31.0, 45.0] {
            let (graph, ground, gradient) = street(degrees, grade, 0.0);
            let census = census(&graph, &ground, gradient);
            eprintln!(
                "TERRAIN79 street {degrees:4} deg climbing {grade}: level or rising {:.2} cm \
                 below, {:.3} cm above; falling {:.2} cm below, {:.3} cm above ({} ends)",
                -census.level_or_rising[0] * 100.0,
                census.level_or_rising[1] * 100.0,
                -census.falling[0] * 100.0,
                census.falling[1] * 100.0,
                census.ends,
            );
            assert!(
                census.level_or_rising[0] >= -0.005,
                "{degrees} deg, {grade}: {} m below the road top",
                -census.level_or_rising[0]
            );
            let above = census.level_or_rising[1].max(census.falling[1]);
            assert!(
                above <= 5.0e-4,
                "{degrees} deg, {grade}: {above} m above the road top"
            );
            level_ends += census.ends;
        }
    }
    assert!(
        level_ends > 10_000,
        "the seams cross the lattice ({level_ends} ends)"
    );
    // A level street on a 10 % cross slope, a cut on one side and a fill on the other, reported:
    // its rise over the road top is held to dev's by the census (`TERRAIN-79` bar 3).
    let (graph, ground, gradient) = street(5.2, 0.0, 0.10);
    let census = census(&graph, &ground, gradient);
    eprintln!(
        "TERRAIN79 street 5.2 deg on a 10 % cross slope: rising {:.2} cm below, falling {:.2} cm \
         below, {:.3} cm above",
        -census.level_or_rising[0] * 100.0,
        -census.falling[0] * 100.0,
        census.level_or_rising[1].max(census.falling[1]) * 100.0,
    );
}
