// SPDX-License-Identifier: GPL-3.0-or-later

//! Turning circles (`ROAD-149`): a cul-de-sac's open paved disc at a road's end, placed by the
//! player and never by the game. A circle is one attribute of the road end's node, its surface
//! radius (`Node::turning_circle`); it adds no node, edge or lane. This module owns its sizes and
//! the rule of which node may hold one; the road end's layout draws it
//! (`roadbed::CircleRim`). `docs/roads.md` ("Turning circles") owns the contract.

use super::graph::{Edge, RegionGraph};
use super::roadbed::{MIN_MOUTH_STATION_M, RoadProfile, sole_edge};
use super::types::{EdgeClass, NodeType, TransitFlags, TransitType};

/// The smallest and the largest diameter between the kerbs, metres.
pub(crate) const DIAMETER_RANGE_M: [f32; 2] = [18.0, 36.0];
// From the rim in to the path a vehicle's middle takes round the circle.
const RIM_TO_PATH_M: f32 = 3.0;
// Beyond the mouth of an exactly straight stem, for the rounding of its knots.
const RESERVE_SLACK_M: f64 = 0.01;

/// Radius of the path round a circle of surface radius `radius_m`, and of the fillets that lead
/// the road's edges into its rim.
pub(crate) fn path_radius_m(radius_m: f64) -> f64 {
    radius_m - f64::from(RIM_TO_PATH_M)
}

/// The nearest a circle's mouth may lie to its centre: a lane on the axis then shifts onto the
/// path on two arcs of the path's own radius.
pub(crate) fn lead_in_m(radius_m: f64) -> f64 {
    path_radius_m(radius_m) * 3.0_f64.sqrt()
}

/// What a circle of `radius_m` takes of its road `edge` at most, from the node to beyond its mouth:
/// the budget of the circle's own layout and the reserve the road's other end leaves it. The
/// farther of the lead-in and the foot of the narrower side's fillet on a straight road, and the
/// metre a mouth keeps from the last run that ends short of it. `O(1)`.
pub(crate) fn mouth_reserve_m(edge: &Edge, radius_m: f64) -> f64 {
    let profile = RoadProfile::for_edge(edge);
    let half_m = [true, false].map(|side| f64::from(profile.side_half_widths_m(side).0));
    let path_m = path_radius_m(radius_m);
    let (reach_m, across_m) = (radius_m + path_m, half_m[0].min(half_m[1]) + path_m);
    let fillet_m = (reach_m * reach_m - across_m * across_m).max(0.0).sqrt();
    fillet_m.max(lead_in_m(radius_m)) + MIN_MOUTH_STATION_M + RESERVE_SLACK_M
}

/// The diameters a circle at the end of `edge` may have, `[min, max]`: every lane lies inside the
/// path, so a wide road's floor is its carriageway and 6 m. Empty (`min > max`) for a road too
/// wide. `O(1)`.
pub(crate) fn diameter_range_m(edge: &Edge) -> [f32; 2] {
    let profile = RoadProfile::for_edge(edge);
    let half_m = [true, false].map(|side| profile.side_half_widths_m(side).0);
    let floor_m = 2.0 * (half_m[0].max(half_m[1]) + RIM_TO_PATH_M);
    [DIAMETER_RANGE_M[0].max(floor_m), DIAMETER_RANGE_M[1]]
}

/// Whether `node` may hold a circle of surface radius `radius_m`: the end of exactly one road, on
/// the ground, with lanes both ways, no border connection, and a diameter in
/// [`diameter_range_m`]. The error is the refusal's key. The load refuses a circle by it; whether
/// the road is long enough is the node layout's answer. `O(degree)`.
pub(crate) fn validate_turning_circle(
    graph: &RegionGraph,
    node: u32,
    radius_m: f32,
) -> Result<(), &'static str> {
    if graph.get_valid_node(node) != node || graph.node(node).node_type != NodeType::Junction {
        return Err("turning_circle_needs_road_end");
    }
    let edge = sole_edge(graph, node, None).ok_or("turning_circle_needs_road_end")?;
    let edge = graph.edge(edge);
    if edge.primary_type != TransitType::Road || edge.allowed_types & TransitFlags::CAR == 0 {
        return Err("turning_circle_footpath");
    }
    if edge.class != EdgeClass::Standard {
        return Err("turning_circle_needs_ground");
    }
    if edge.fwd_lanes == 0 || edge.bkw_lanes == 0 {
        return Err("turning_circle_one_way");
    }
    let [min_m, max_m] = diameter_range_m(edge);
    if min_m > max_m {
        return Err("turning_circle_road_too_wide");
    }
    if !(min_m..=max_m).contains(&(2.0 * radius_m)) {
        return Err("turning_circle_size");
    }
    Ok(())
}
