// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `split` that other test modules use too.

use crate::simulation::network::roadbed::fixtures::{point, road_edge};
use crate::simulation::parcels::blocks::RoadBlocks;
use crate::simulation::parcels::blocks::tests::Layout;
use crate::simulation::parcels::blocks::tests::holes_fixtures::{
    grid_town, layout_of, lone_road_in_a_block, positive_world, ring_and_road_in_a_block, ring_road,
    square_block, two_roads_in_a_block,
};
use crate::simulation::parcels::blocks::tests::paths_fixtures::{
    border_cap, footpath_cap, roundabout_beside_a_block, tunnel_approach,
};
use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
use crate::simulation::parcels::types::Profile;

/// The three profiles the box split serves.
pub(super) const BOX_PROFILES: [(&str, Profile); 3] = [
    ("city", Profile::CITY),
    ("industry", RECORDED_INDUSTRY),
    ("shops", Profile::SHOPS),
];

// The twelve layouts both methods are run on, each with its blocks.
pub(super) fn split_layouts() -> Vec<(&'static str, RoadBlocks)> {
    let (deep, deep_roads) = square_block(400.0);
    let mut layouts: Vec<(&str, RoadBlocks)> = vec![
        ("four streets", crate::simulation::parcels::blocks::tests::closed_fixtures::four_streets().blocks()),
        (
            "a lone road in a block",
            lone_road_in_a_block(false).blocks(),
        ),
        (
            "a ring road alone",
            ring_road(false).blocks_in(&positive_world()),
        ),
        ("a grid town", grid_town(false).blocks_in(&positive_world())),
        (
            "a block of 400 m",
            layout_of(&deep, &deep_roads, false).blocks(),
        ),
        (
            "a ring road and a road in a block",
            ring_and_road_in_a_block(false).blocks(),
        ),
    ];
    layouts.extend([
        ("two roads in a block", two_roads_in_a_block(false).blocks()),
        (
            "a tunnel's approach",
            tunnel_approach().blocks_in(&positive_world()),
        ),
        ("a cap at a border node", border_cap().blocks()),
        ("a cap with a footpath", footpath_cap().blocks()),
        (
            "a roundabout beside a block",
            roundabout_beside_a_block().blocks(),
        ),
        ("a town with bends", bends_town().blocks()),
    ]);
    layouts
}

/// Ring radii of [`bends_town`] in metres.
const TOWN_RINGS: [f64; 4] = [110.0, 190.0, 270.0, 350.0];

/// Radial streets of [`bends_town`]: one every 30 degrees, the first at 7 degrees.
const TOWN_RADIALS: u32 = 12;

/// The town's centre in metres: off the world's cell lines, so that they cut its land askew.
const TOWN_CENTRE: [f64; 2] = [37.0, -23.0];

// The point at `radius` metres and `degrees` from the town's centre.
pub(super) fn town_point(radius: f64, degrees: f64) -> (f64, f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (TOWN_CENTRE[0] + radius * cos, TOWN_CENTRE[1] + radius * sin)
}

// A two-lane road with sidewalks from node `a` to node `b` through `between` (metres), as a
// drawn curve is stored: one edge with a knot at every point.
fn curve(l: &mut Layout, a: u32, b: u32, between: &[(f64, f64)]) -> usize {
    let mut line = vec![l.graph.node(a).pos];
    line.extend(
        between
            .iter()
            .map(|&(x, z)| point(x as f32, z as f32, false)),
    );
    line.push(l.graph.node(b).pos);
    let mut edge = road_edge(a, b, line, 7.0);
    edge.fwd_lanes = 1;
    edge.bkw_lanes = 1;
    l.graph.add_edge(edge)
}

// The points of an arc of `radius` about the town's centre strictly between `from` and `to`
// degrees, in steps of at most 4 m.
fn arc_between(radius: f64, from: f64, to: f64) -> Vec<(f64, f64)> {
    let length = radius * (to - from).abs().to_radians();
    let steps = (length / 4.0).ceil() as u32;
    (1..steps)
        .map(|i| town_point(radius, from + (to - from) * f64::from(i) / f64::from(steps)))
        .collect()
}

/// A town with bends: four ring streets (radii 110 to 350 m) and twelve radial streets round
/// a centre, 38 closed blocks, in four world cells.
///
/// - Every ring street is an arc drawn in steps of at most 4 m: curbs inside and outside a
///   bend, at four radii.
/// - In the outer band every second radial street has a kink of 33 degrees at a node of its
///   own: a bend with a round join on its outside.
/// - In the middle band every second radial street swings 8 m to one side and back.
/// - Four dead-end roads run from the second ring into the blocks of the inner band, and one
///   from the first ring into the middle: caps in closed blocks.
/// - A curved road stands alone in the middle (a hole), and the land round the town is large
///   land cut by the cell lines.
pub(super) fn bends_town() -> Layout {
    let mut l = Layout::new();
    let node_at = |ring: usize, radial: u32| 1 + ring as u32 * TOWN_RADIALS + radial % TOWN_RADIALS;
    let degrees = |radial: u32| 7.0 + 30.0 * f64::from(radial);
    for (ring, &radius) in TOWN_RINGS.iter().enumerate() {
        for radial in 0..TOWN_RADIALS {
            let (x, z) = town_point(radius, degrees(radial));
            l.node(node_at(ring, radial), x as f32, z as f32);
        }
    }
    let mut next = 1 + TOWN_RINGS.len() as u32 * TOWN_RADIALS;
    let mut add = |l: &mut Layout, at: (f64, f64)| {
        next += 1;
        l.node(next - 1, at.0 as f32, at.1 as f32)
    };
    // the ring streets; the second ring's arcs 1, 4, 7 and 10 are split at their middles, where
    // a dead-end road of 35 m leaves towards the centre
    for (ring, &radius) in TOWN_RINGS.iter().enumerate() {
        for radial in 0..TOWN_RADIALS {
            let (from, to) = (degrees(radial), degrees(radial + 1));
            let (a, b) = (node_at(ring, radial), node_at(ring, radial + 1));
            if ring == 1 && radial % 3 == 1 {
                let middle = (from + to) / 2.0;
                let split = add(&mut l, town_point(radius, middle));
                let end = add(&mut l, town_point(radius - 35.0, middle));
                curve(&mut l, a, split, &arc_between(radius, from, middle));
                curve(&mut l, split, b, &arc_between(radius, middle, to));
                l.road(split, end);
            } else {
                curve(&mut l, a, b, &arc_between(radius, from, to));
            }
        }
    }
    // the radial streets, band by band
    for band in 0..TOWN_RINGS.len() - 1 {
        let (inner, outer) = (TOWN_RINGS[band], TOWN_RINGS[band + 1]);
        for radial in 0..TOWN_RADIALS {
            let (a, b) = (node_at(band, radial), node_at(band + 1, radial));
            let at = degrees(radial);
            match (band, radial % 2) {
                // a swing of 8 m to one side and back, in steps of 4 m
                (1, 1) => {
                    let between: Vec<(f64, f64)> = (1..20)
                        .map(|i| {
                            let t = f64::from(i) / 20.0;
                            let radius = inner + (outer - inner) * t;
                            let swing = 8.0 * (std::f64::consts::PI * t).sin().powi(2);
                            town_point(radius, at + (swing / radius).to_degrees())
                        })
                        .collect();
                    curve(&mut l, a, b, &between);
                }
                // a kink: two straight roads that meet 12 m to one side of the radial line
                (2, 0) => {
                    let middle = (inner + outer) / 2.0;
                    let kink = add(
                        &mut l,
                        town_point(middle, at + (12.0 / middle).to_degrees()),
                    );
                    l.road(a, kink);
                    l.road(kink, b);
                }
                _ => {
                    l.road(a, b);
                }
            }
        }
    }
    // the middle: a dead-end road of 50 m from the first ring, and a curved road alone
    let end = add(&mut l, town_point(TOWN_RINGS[0] - 50.0, degrees(9)));
    l.road(node_at(0, 9), end);
    let (from, to) = (20.0, 160.0);
    let first = add(&mut l, town_point(50.0, from));
    let last = add(&mut l, town_point(50.0, to));
    curve(&mut l, first, last, &arc_between(50.0, from, to));
    l
}
