// SPDX-License-Identifier: GPL-3.0-or-later

//! The gravel roads that would bring a forest area within reach of a road (`ECON-82` round F5):
//! pure geometry in plan, the same for the same area, forest and roads. Which of them the road
//! tool would build, and at what price, is the core's to say (`nodes/sim/core/forest_roads.rs`).
//!
//! While a compartment that holds forest lies out of reach, a straight stroke runs from the point
//! of a road nearest to the farthest one (ties: lowest z, then x) towards its centre and ends as
//! soon as every compartment its whole length would bring within reach is; that stroke then counts
//! as a road. Runs when the player sets a corner of an area, never by the tick.

use super::PolygonFootprint;
use super::felling::COMPARTMENT_M;
use super::forest::{FOREST_CELL_M, FORWARDING_REACH_M, ForestGround, centres, forest_stands_at, rows};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::{EdgeClass, TransitFlags};
use godot::prelude::{Vector2, Vector3};
use rayon::prelude::*;

/// The most roads one area is offered.
pub(crate) const MAX_SPURS: usize = 8;
// A spur's end reaches this far, a metre inside the rule, so the built road's rounding never
// leaves a compartment out.
const SPUR_REACH_M: f32 = FORWARDING_REACH_M - 1.0;
// The shortest spur: less would end inside its own junction.
const SPUR_MIN_M: f32 = 50.0;
// The half side of the first box a nearest road is looked for in, and the last's, past any world's.
const SEARCH_M: [f32; 2] = [512.0, 65_536.0];

/// One straight road in plan, world metres, from the road it leaves to its free end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spur {
    /// The point on the road it joins.
    pub(crate) from: Vector2,
    /// Its free end.
    pub(crate) to: Vector2,
}

impl Spur {
    // The spur's point nearest to `at`.
    fn nearest(&self, at: Vector2) -> Vector2 {
        nearest_on(self.from, self.to, at)
    }

    /// Whether logs can be carried from `at` to this road.
    pub(super) fn in_reach(&self, at: Vector2) -> bool {
        self.nearest(at).distance_to(at) <= FORWARDING_REACH_M
    }
}

// A compartment out of reach: its centre, whether forest stands in its part of the area, and the
// nearest point of a road.
#[derive(Clone, Copy)]
struct Far {
    centre: Vector2,
    forest: bool,
    road: Vector2,
    distance_m: f32,
}

impl ForestGround<'_> {
    /// The roads that bring every compartment of `footprint` with forest within reach, in the
    /// order they are laid; empty where all are, `None` where the map has no road to start from or
    /// [`MAX_SPURS`] are not enough. `O(K (log edges + edges near each) + MAX_SPURS K)` for the `K`
    /// compartments out of reach, over the Rayon pool.
    pub(crate) fn spurs(&self, footprint: &PolygonFootprint) -> Option<Vec<Spur>> {
        let in_row = |row| -> Vec<Option<Far>> {
            centres(footprint, COMPARTMENT_M, row)
                .filter(|&at| !self.road_in_reach(at))
                .map(|centre| {
                    let (distance_m, road) = nearest_road(self.graph, centre)?;
                    let forest = self.holds_forest(footprint, centre);
                    Some(Far { centre, forest, road, distance_m })
                })
                .collect()
        };
        // Row by row and west to east, so the first of equals is the one with the lowest z, then x.
        let mut far: Vec<Far> = crate::thread_pools::install(|| {
            (rows(footprint, COMPARTMENT_M).into_par_iter()).flat_map_iter(in_row).collect::<Option<_>>()
        })?;
        let mut spurs = Vec::new();
        while let Some(goal) = farthest(&far) {
            if spurs.len() == MAX_SPURS {
                return None;
            }
            let spur = spur_towards(goal, &far);
            far.retain_mut(|at| {
                let road = spur.nearest(at.centre);
                let distance_m = road.distance_to(at.centre);
                if distance_m < at.distance_m {
                    (at.road, at.distance_m) = (road, distance_m);
                }
                distance_m > SPUR_REACH_M
            });
            spurs.push(spur);
        }
        Some(spurs)
    }

    // Whether forest stands in the part of the compartment centred at `centre` that lies in the
    // area: one of its 16 m cells' centres, as the productive area counts them.
    fn holds_forest(&self, footprint: &PolygonFootprint, centre: Vector2) -> bool {
        let side = (COMPARTMENT_M / FOREST_CELL_M) as i32;
        let corner = centre - Vector2::splat(COMPARTMENT_M * 0.5);
        (0..side * side).any(|cell| {
            let step = Vector2::new((cell % side) as f32 + 0.5, (cell / side) as f32 + 0.5);
            let at = corner + step * FOREST_CELL_M;
            footprint.contains_point(at) && forest_stands_at(self.vegetation, self.water, at)
        })
    }
}

// The compartment with forest farthest from its road, the first of equals.
fn farthest(far: &[Far]) -> Option<Far> {
    (far.iter().filter(|at| at.forest))
        .fold(None, |best: Option<&Far>, at| match best {
            Some(best) if best.distance_m >= at.distance_m => Some(best),
            _ => Some(at),
        })
        .copied()
}

// The stroke from `goal`'s nearest road towards its centre, no longer than the compartments it
// brings within reach need, in whole metres.
fn spur_towards(goal: Far, far: &[Far]) -> Spur {
    let from = goal.road;
    let whole_m = goal.distance_m;
    let along = (goal.centre - from) / whole_m;
    let needed_m = (far.iter())
        .filter_map(|at| {
            // Where the stroke's end enters the circle of reach round the compartment.
            let offset = at.centre - from;
            let station_m = offset.dot(along);
            let aside_m = offset.cross(along).abs();
            let half_m = (SPUR_REACH_M * SPUR_REACH_M - aside_m * aside_m).sqrt();
            let enters_m = station_m - half_m;
            (enters_m > 0.0 && enters_m <= whole_m).then_some(enters_m)
        })
        .fold(SPUR_MIN_M, f32::max);
    let length_m = needed_m.ceil().min(whole_m);
    Spur { from, to: from + along * length_m }
}

fn nearest_on(start: Vector2, end: Vector2, at: Vector2) -> Vector2 {
    let along = end - start;
    let t = (at - start).dot(along) / along.length_squared().max(f32::EPSILON);
    start + along * t.clamp(0.0, 1.0)
}

// The nearest point of a road on the ground that vehicles drive, with its distance; of equals the
// lowest edge's. The box doubles until it holds the nearest one.
fn nearest_road(graph: &RegionGraph, at: Vector2) -> Option<(f32, Vector2)> {
    let centre = Vector3::new(at.x, 0.0, at.y);
    let mut half_m = SEARCH_M[0];
    while half_m <= SEARCH_M[1] {
        let mut best: Option<(f32, usize, Vector2)> = None;
        let half = Vector3::new(half_m, 0.0, half_m);
        graph.visit_edges_near_aabb(centre - half, centre + half, |idx| {
            let edge = graph.edge(idx);
            if edge.deleted
                || edge.class != EdgeClass::Standard
                || edge.allowed_types & TransitFlags::CAR == 0
            {
                return;
            }
            for pair in edge.geometry.windows(2) {
                let [start, end] = [pair[0], pair[1]].map(|p| Vector2::new(p.x, p.z));
                let point = nearest_on(start, end, at);
                let distance_m = point.distance_to(at);
                if best.is_none_or(|(least, lowest, _)| (distance_m, idx) < (least, lowest)) {
                    best = Some((distance_m, idx, point));
                }
            }
        });
        if let Some((distance_m, _, point)) = best.filter(|best| best.0 <= half_m) {
            return Some((distance_m, point));
        }
        half_m *= 2.0;
    }
    None
}
