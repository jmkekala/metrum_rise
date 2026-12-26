// SPDX-License-Identifier: GPL-3.0-or-later

//! The standing forest and the roads under a log landing's drawn area (`ECON-82`).
//!
//! Forest is not stored: the vegetation generator answers "in a stand" for a position. An area is
//! surveyed when it is drawn or edited, and its productive area is saved with it, so no tick, load
//! or road edit reads this module.

use super::PolygonFootprint;
use super::felling::COMPARTMENT_M;
use super::spurs::Spur;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::vegetation::VegetationGenerator;
use crate::simulation::water::WaterSystem;
use godot::prelude::{Vector2, Vector3};
use rayon::prelude::*;

/// The side of the cells the forest is counted in, metres: the default canopy grid's.
pub(crate) const FOREST_CELL_M: f32 = 16.0;
/// How far a forwarder carries logs to a road: the greatest distance from a compartment's centre
/// to the centre line of a road vehicles drive.
pub(crate) const FORWARDING_REACH_M: f32 = 400.0;

/// What a forest area's survey reads of the world.
#[derive(Clone, Copy)]
pub(crate) struct ForestGround<'a> {
    /// Where the stands are.
    pub(crate) vegetation: &'a VegetationGenerator,
    /// Lakes and ponds, on which no forest is counted.
    pub(crate) water: &'a WaterSystem,
    /// The roads the logs are carried to.
    pub(crate) graph: &'a RegionGraph,
    /// Roads that count beside the graph's: none, or those an offer would build
    /// ([`super::spurs`]). `None` asks for no road at all.
    pub(crate) laid: Option<&'a [Spur]>,
}

impl ForestGround<'_> {
    /// The part of an area of `area_m2` inside `footprint` that is forest: its share of the
    /// 16 m cells centred in it whose centre is in a stand and on dry land. An area without a
    /// gap gives `area_m2` exactly. O(cells in the bounds * vertices), over the Rayon pool.
    pub(super) fn productive_m2(&self, footprint: &PolygonFootprint, area_m2: f32) -> f32 {
        let in_row = |row| {
            centres(footprint, FOREST_CELL_M, row).fold((0_u32, 0_u32), |(cells, forest), at| {
                let stands = forest_stands_at(self.vegetation, self.water, at);
                (cells + 1, forest + u32::from(stands))
            })
        };
        // The preview asks on Godot's main thread (`CODE-17`).
        let (cells, forest) = crate::thread_pools::install(|| {
            (rows(footprint, FOREST_CELL_M).into_par_iter())
                .map(in_row)
                .reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
        });
        if forest == cells {
            // Every cell is forest; an area too small to hold a cell's centre has none.
            return if cells > 0 { area_m2 } else { 0.0 };
        }
        (f64::from(area_m2) * f64::from(forest) / f64::from(cells)) as f32
    }

    /// The hectares of `footprint`'s 64 m compartments with forest ([`Self::holds_forest`]), by
    /// their centres, that lie farther than [`FORWARDING_REACH_M`] from every road vehicles drive.
    /// Ground without forest gives no logs to carry and needs no road. O(compartments in the
    /// bounds * (vertices + log edges + the points of the edges near each)), over the Rayon pool;
    /// the first edge in reach ends a compartment's search, and only one out of reach is asked for
    /// its forest.
    pub(crate) fn hectares_out_of_reach(&self, footprint: &PolygonFootprint) -> f32 {
        if self.laid.is_none() {
            return 0.0;
        }
        let in_row = |row| {
            centres(footprint, COMPARTMENT_M, row)
                .filter(|&at| !self.road_in_reach(at) && self.holds_forest(footprint, at))
                .count() as u32
        };
        let far: u32 = crate::thread_pools::install(|| {
            (rows(footprint, COMPARTMENT_M).into_par_iter()).map(in_row).sum()
        });
        far as f32 * COMPARTMENT_M * COMPARTMENT_M / 10_000.0
    }

    /// Whether the compartment centred at `centre` is one with forest: a stand grows on dry land at
    /// the centre of one of its 16 m cells inside the area, the cells the productive area counts.
    /// Read as the area is drawn or edited; trees that come later count at the next edit. O(16
    /// cells * vertices).
    pub(super) fn holds_forest(&self, footprint: &PolygonFootprint, centre: Vector2) -> bool {
        let side = (COMPARTMENT_M / FOREST_CELL_M) as i32;
        let corner = centre - Vector2::splat(COMPARTMENT_M * 0.5);
        (0..side * side).any(|cell| {
            let step = Vector2::new((cell % side) as f32 + 0.5, (cell / side) as f32 + 0.5);
            let at = corner + step * FOREST_CELL_M;
            footprint.contains_point(at) && forest_stands_at(self.vegetation, self.water, at)
        })
    }

    pub(super) fn road_in_reach(&self, at: Vector2) -> bool {
        if self.laid.is_some_and(|laid| laid.iter().any(|spur| spur.in_reach(at))) {
            return true;
        }
        let reach = Vector3::new(FORWARDING_REACH_M, 0.0, FORWARDING_REACH_M);
        let centre = Vector3::new(at.x, 0.0, at.y);
        self.graph.any_edge_near_aabb(centre - reach, centre + reach, |idx| {
            let edge = self.graph.edge(idx);
            !edge.deleted
                && edge.allowed_types & TransitFlags::CAR != 0
                && edge.geometry.windows(2).any(|pair| {
                    let start = Vector2::new(pair[0].x, pair[0].z);
                    let along = Vector2::new(pair[1].x, pair[1].z) - start;
                    let t = (at - start).dot(along) / along.length_squared().max(f32::EPSILON);
                    at.distance_to(start + along * t.clamp(0.0, 1.0)) <= FORWARDING_REACH_M
                })
        })
    }
}

/// Whether the forest's stands grow at a world point, on dry land.
pub(crate) fn forest_stands_at(
    vegetation: &VegetationGenerator,
    water: &WaterSystem,
    at: Vector2,
) -> bool {
    vegetation.in_stand(at.x, at.y) && !water.visible_water_at(at.x, at.y)
}

// The rows of the world grid of `side`-metre cells whose centres may lie in `footprint`.
pub(super) fn rows(footprint: &PolygonFootprint, side: f32) -> std::ops::Range<i32> {
    let (first, last) = (footprint.min.y / side, footprint.max.y / side);
    first.floor() as i32..last.ceil() as i32
}

// The centres of row `row`'s cells of the same grid that lie in `footprint`.
pub(super) fn centres<'a>(
    footprint: &'a PolygonFootprint,
    side: f32,
    row: i32,
) -> impl Iterator<Item = Vector2> + 'a {
    let (first, last) = (footprint.min.x / side, footprint.max.x / side);
    (first.floor() as i32..last.ceil() as i32)
        .map(move |column| (Vector2::new(column as f32, row as f32) + Vector2::splat(0.5)) * side)
        .filter(|&at| footprint.contains_point(at))
}
