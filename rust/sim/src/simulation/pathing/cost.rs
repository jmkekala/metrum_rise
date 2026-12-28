// SPDX-License-Identifier: GPL-3.0-or-later

//! Edge traversal cost calculation for the pathfinding system.
//!
//! Cost is expressed in **time** (seconds), not distance, so that roads with
//! higher speed limits are correctly preferred over shorter but slower roads.
//! Grade adds nothing (`TRAFFIC-46`): neither vehicles nor walkers move slower on a slope, so
//! the route cost is the time the trip takes, length over speed.

use crate::simulation::network::graph::Edge;

use crate::config::{AGENT_WALK_SPEED_MS, MIN_ROUTE_SPEED_MS};

/// Stateless helper that computes traversal costs for a single [`Edge`].
pub struct CostCalculator;

impl CostCalculator {
    /// Calculates the baseline intrinsic cost of traversing an edge: its 3D length over its
    /// speed limit (clamped to `MIN_ROUTE_SPEED_MS`), in seconds.
    /// Returns (base_cost, physical_length)
    pub fn calculate_costs(edge: &Edge) -> (f32, f32) {
        let points = if edge.physical_geometry.len() >= 2 {
            &edge.physical_geometry
        } else {
            &edge.geometry
        };
        if points.len() < 2 {
            return (0.0, 0.0);
        }

        let mut total_distance = 0.0;
        for pair in points.windows(2) {
            total_distance += pair[0].distance_to(pair[1]);
        }

        let speed = edge.speed_limit.max(MIN_ROUTE_SPEED_MS);
        (total_distance / speed, total_distance)
    }

    /// Time to walk an edge: its length at walking pace, whatever the edge's speed limit.
    /// Recovered from `base_cost`, which is the length over the clamped speed limit.
    pub fn walk_cost_s(edge: &Edge) -> f32 {
        edge.base_cost * edge.speed_limit.max(MIN_ROUTE_SPEED_MS) / AGENT_WALK_SPEED_MS
    }
}
