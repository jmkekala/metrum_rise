// SPDX-License-Identifier: GPL-3.0-or-later

//! Lane-by-lane route an agent will follow from where it is now, for the agent inspector.
//!
//! The walk uses the movement tick's own rules: it steps the path index as `handle_lane_end`
//! does, continues straight at pass-through nodes and enters the zero-hop connector to the
//! planned detach lane. Among equally short connectors it takes the stable pick, which is the
//! connector a car takes when the junction is free. A car waiting for a busy connector can
//! take another one, and overtaking or returning to the outer lane changes lanes; the
//! inspector redraws from the car's new lane. Reads only; nothing here runs on the tick.

use super::super::data::AgentVec;
use super::super::determinism::stable_index;
use super::super::{
    ACCESS_PLAN_VALID, MODE_CAR, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS,
    TRANSIT_INTERSECTION, TRANSIT_NETWORK,
};
use super::access::{AccessPath, local_access_path, local_access_target_segment};
use super::lane_nav::{
    collect_connector_lanes_to_edge, collect_connector_lanes_to_lane, connector_choice_seed,
    detach_lane_entry, direct_vehicle_lane_to_edge, direct_vehicle_lane_to_lane,
    junction_approach_lane, junction_approach_node, lane_origin_node, lane_terminal_node,
    preferred_entry_lanes, turn_preparation_window_m,
};
use super::traffic::{
    OVERTAKE_EDGE_BUFFER_M, lane_change_end, lane_change_length_for_speed,
    lane_change_target_toward, turn_lane_change_length,
};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use godot::prelude::Vector2;

/// One stretch of lane on the route, from `from_d` to `to_d` metres along it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteSpan {
    pub lane_id: usize,
    pub from_d: f32,
    pub to_d: f32,
}

/// Where the route stops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RouteEnd {
    /// The agent is not travelling, or its lane or plan is gone.
    #[default]
    None,
    /// Leaves the road into the destination's access path, then the door (`ingress`).
    Destination,
    /// The node path ends at `node` without a planned detach: a border, or a replan there.
    PathEnd {
        /// The last node of the path.
        node: u32,
    },
    /// No lane leads on towards `node`; the movement tick drops the path and replans here.
    NoConnection {
        /// The node that cannot be reached.
        node: u32,
    },
}

/// The route from the agent's position: driveway out, lanes, driveway in.
#[derive(Debug, Default)]
pub struct PlannedRoute {
    /// Remaining driveway points to the road while the agent leaves a building.
    pub egress: Vec<Vector2>,
    /// Lanes and connectors in driving order; the first starts at the agent.
    pub spans: Vec<RouteSpan>,
    /// Driveway points from the road to the destination door, the last one the door.
    pub ingress: Vec<Vector2>,
    /// Why it stops where it does.
    pub end: RouteEnd,
}

/// Plans agent `i`'s route. Cost is O(path nodes), plus the connectors at each junction.
pub fn planned_route(
    agents: &AgentVec,
    i: usize,
    allocator: &BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
) -> PlannedRoute {
    let mut route = PlannedRoute::default();
    let mode = agents.transit_mode[i];
    let plan_valid = agents.access_flags[i] & ACCESS_PLAN_VALID != 0;
    let here = Vector2::new(agents.pos_x[i], agents.pos_y[i]);
    let (lane_id, lane_d) = match agents.transit[i] {
        TRANSIT_NETWORK | TRANSIT_INTERSECTION => {
            (agents.current_lane_id[i], agents.lane_distance[i])
        }
        TRANSIT_ACCESS_EGRESS => {
            let attach = lane_index(agents.planned_attach_lane_id[i]);
            let attach_d = agents.planned_attach_lane_d[i];
            let building = agents.current_building[i];
            if let Some(entrance) = allocator.entrances.get(building)
                && plan_valid
                && let Some(path) = local_access_path(
                    mode,
                    entrance,
                    allocator.walk_ways.way(building),
                    attach,
                    attach_d,
                    network,
                    graph,
                    false,
                )
            {
                route.egress = remaining_access_points(here, path.as_slice());
            }
            if !plan_valid || attach == usize::MAX {
                return route;
            }
            (attach, attach_d)
        }
        TRANSIT_ACCESS_INGRESS => {
            route.ingress = ingress_points(agents, i, allocator, network, graph)
                .map(|path| remaining_access_points(here, path.as_slice()))
                .unwrap_or_default();
            route.end = RouteEnd::Destination;
            return route;
        }
        _ => return route,
    };
    walk_lanes(agents, i, lane_id, lane_d, network, graph, &mut route);
    if route.end == RouteEnd::Destination
        && let Some(path) = ingress_points(agents, i, allocator, network, graph)
    {
        route.ingress = path.as_slice().to_vec();
    }
    route
}

// Follows lanes from `lane_id` at `lane_d` the way `handle_lane_end` would.
fn walk_lanes(
    agents: &AgentVec,
    i: usize,
    mut lane_id: usize,
    mut lane_d: f32,
    network: &TransitNetwork,
    graph: &RegionGraph,
    route: &mut PlannedRoute,
) {
    let mode = agents.transit_mode[i];
    let plan_valid = agents.access_flags[i] & ACCESS_PLAN_VALID != 0;
    let path = &agents.current_path[i];
    let mut path_idx = agents.current_path_index[i];
    let detach_lane = lane_index(agents.planned_detach_lane_id[i]);
    let detach_d = agents.planned_detach_lane_d[i];
    let detach_node = agents.planned_detach_node[i];
    let detaches = plan_valid && detach_lane != usize::MAX;
    let mut connectors = Vec::new();
    // Where the car last crossed a node, as `current_node` reads on the tick: the agent's own
    // value on its first lane, then each lane's start.
    let mut current_node = agents.current_node[i];
    // Each path node adds at most one road lane and one connector, and up to three preparation
    // changes on a four-lane approach; the detach adds a few more. Read-only, off the tick.
    for _ in 0..6 * path.len() + 12 {
        let Some(lane) = network.lane_system.lanes.get(lane_id) else {
            return;
        };
        let mut span = |to_d: f32| {
            route.spans.push(RouteSpan {
                lane_id,
                from_d: lane_d.min(to_d),
                to_d,
            })
        };
        if lane.edge_id == usize::MAX {
            span(lane.length);
            match lane.next_lanes.first() {
                Some(&next) => (lane_id, lane_d) = (next, 0.0),
                None => {
                    route.end = RouteEnd::NoConnection {
                        node: lane.node_id as u32,
                    };
                    return;
                }
            }
            continue;
        }
        if mode == MODE_CAR
            && let Some(target) = preparation_change(
                agents,
                i,
                lane_id,
                lane_d,
                current_node,
                path_idx,
                network,
                graph,
            )
        {
            span(target.1);
            (lane_id, lane_d) = target;
            continue;
        }
        // The detach lane itself, or a sibling the car changes from before the detach point.
        if detaches
            && (lane_id == detach_lane || lane_d < detach_d)
            && network
                .lane_system
                .lanes
                .get(detach_lane)
                .is_some_and(|detach| {
                    detach.edge_id == lane.edge_id && detach.is_fwd == lane.is_fwd
                })
        {
            span(detach_d.min(lane.length));
            route.end = RouteEnd::Destination;
            return;
        }
        span(lane.length);

        let Some(node) = lane_terminal_node(lane_id, network, graph) else {
            return;
        };
        current_node = node;
        let before = path_idx.min(path.len());
        let hold_frontage = plan_valid && before == 1 && path.first() == Some(&node);
        let hold_tail = plan_valid && before >= path.len();
        path_idx = if hold_frontage || hold_tail {
            before
        } else {
            before + 1
        };

        if let Some(&next_node) = path.get(path_idx) {
            let Some(edge) = graph.get_edge_between_nodes(node, next_node) else {
                route.end = RouteEnd::NoConnection { node: next_node };
                return;
            };
            if let Some(direct) = direct_vehicle_lane_to_edge(lane_id, edge, network) {
                (lane_id, lane_d) = (direct, 0.0);
                continue;
            }
            // The tick's entry preference, so the preview shows the lane the tick takes.
            let prefer = (mode == MODE_CAR)
                .then(|| {
                    preferred_entry_lanes(
                        edge,
                        node,
                        path,
                        path_idx + 1,
                        agents.access_flags[i],
                        detach_node,
                        detach_lane,
                        network,
                        graph,
                    )
                })
                .flatten();
            if !collect_connector_lanes_to_edge(lane_id, edge, network, &mut connectors, prefer) {
                route.end = RouteEnd::NoConnection { node: next_node };
                return;
            }
            let seed = connector_choice_seed(i, lane_id, edge, node, path_idx);
            (lane_id, lane_d) = (connectors[stable_index(seed, connectors.len())], 0.0);
            continue;
        }

        // Zero hop: the path ends at the detach node, so cross it into the detach lane.
        if !(detaches
            && node == detach_node
            && lane_origin_node(detach_lane, network, graph) == Some(node))
        {
            route.end = RouteEnd::PathEnd { node };
            return;
        }
        if mode == MODE_CAR && direct_vehicle_lane_to_lane(lane_id, detach_lane, network) {
            (lane_id, lane_d) = (detach_lane, 0.0);
            continue;
        }
        // A lane whose lane use has no connector to the detach lane enters the detach road on
        // another lane, as the movement step does; the frontage change then reaches the lane.
        let mut seed_target = detach_lane;
        if !collect_connector_lanes_to_lane(lane_id, detach_lane, network, &mut connectors) {
            let edge = network.lane_system.lanes[detach_lane].edge_id;
            if mode != MODE_CAR
                || !collect_connector_lanes_to_edge(
                    lane_id,
                    edge,
                    network,
                    &mut connectors,
                    detach_lane_entry(detach_lane, network),
                )
            {
                route.end = RouteEnd::NoConnection { node };
                return;
            }
            seed_target = edge;
        }
        let seed = connector_choice_seed(i, lane_id, seed_target, node, path_idx);
        (lane_id, lane_d) = (connectors[stable_index(seed, connectors.len())], 0.0);
    }
}

// The next lane change car `i` makes on road lane `lane_id` from `lane_d` under the movement
// step's rules, as `(target lane, distance where the change ends)`: a frontage change toward the
// detach lane first, else a turn preparation step at the window's start (the earliest point the
// car may start it). `None` when the car stays on its lane to the end.
#[allow(clippy::too_many_arguments)]
fn preparation_change(
    agents: &AgentVec,
    i: usize,
    lane_id: usize,
    lane_d: f32,
    current_node: u32,
    path_idx: usize,
    network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<(usize, f32)> {
    let lane = &network.lane_system.lanes[lane_id];
    let edge = graph.edge(lane.edge_id);
    let count = if lane.is_fwd {
        edge.fwd_lanes
    } else {
        edge.bkw_lanes
    };
    let plan_valid = agents.access_flags[i] & ACCESS_PLAN_VALID != 0;
    let detach_lane = lane_index(agents.planned_detach_lane_id[i]);
    let detach_d = agents.planned_detach_lane_d[i];
    let frontage = (plan_valid && detach_lane != usize::MAX && lane_d < detach_d)
        .then(|| lane_change_target_toward(lane_id, detach_lane, network))
        .flatten();
    // The tick's solid approach zone: no change starts in it (`lane_change_end`).
    let change_end = lane_change_end(lane);
    if let Some(target) = frontage {
        let length = lane_change_length_for_speed(agents.speed[i]);
        return (change_end - lane_d > length + OVERTAKE_EDGE_BUFFER_M)
            .then_some((target, lane_d + length));
    }
    let start = lane_d.max(lane.length - turn_preparation_window_m(count));
    let goal = junction_approach_node(lane_id, start, network, graph).and_then(|_| {
        junction_approach_lane(
            lane_id,
            current_node,
            &agents.current_path[i],
            path_idx,
            agents.access_flags[i],
            agents.planned_detach_node[i],
            detach_lane,
            network,
            graph,
        )
    })?;
    let target = lane_change_target_toward(lane_id, goal, network)?;
    let steps = (i16::from(network.lane_system.lanes[goal].lane_idx) - i16::from(lane.lane_idx))
        .unsigned_abs();
    // As the tick: the zone extends the turn budget's 12 m end buffer.
    let available =
        lane.length - start - (lane.length - change_end - OVERTAKE_EDGE_BUFFER_M).max(0.0);
    let length = turn_lane_change_length(agents.speed[i], available, steps)?;
    (available > length + OVERTAKE_EDGE_BUFFER_M).then_some((target, start + length))
}

/// Agent `i`'s walk across the yard still ahead of it (`PARK-40` round W3), from where it stands,
/// in place of the route's ingress: `None` off such a walk, or with its way gone. O(way points).
pub fn yard_walk_points(
    agents: &AgentVec,
    i: usize,
    parking: &crate::simulation::parking::ParkingSystem,
) -> Option<Vec<Vector2>> {
    let path = yard_walk_path(agents, i, parking)?;
    let here = Vector2::new(agents.pos_x[i], agents.pos_y[i]);
    Some(remaining_access_points(here, path.as_slice()))
}

/// Agent `i`'s whole walk across the yard (`PARK-40` round W3) in travel order, on the stack:
/// `None` off such a walk, or with its way gone. O(way points), no allocation.
pub fn yard_walk_path(
    agents: &AgentVec,
    i: usize,
    parking: &crate::simulation::parking::ParkingSystem,
) -> Option<AccessPath<'static>> {
    use crate::simulation::parking::ParkingTripPhase;
    if agents.transit[i] != TRANSIT_ACCESS_INGRESS
        || !crate::simulation::economy::agents::yard_walk_plan(
            agents.access_flags[i],
            agents.planned_attach_lane_id[i],
            agents.planned_detach_lane_id[i],
        )
    {
        return None;
    }
    let trip = agents.parking_trip[i];
    match trip.phase {
        ParkingTripPhase::WalkToDoor => parking.yard_path(trip.destination, true),
        ParkingTripPhase::WalkToCar => parking.yard_path(trip.source, false),
        _ => None,
    }
}

fn ingress_points<'a>(
    agents: &AgentVec,
    i: usize,
    allocator: &'a BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<AccessPath<'a>> {
    let building = agents.target_building[i];
    let entrance = allocator.entrances.get(building)?;
    local_access_path(
        agents.transit_mode[i],
        entrance,
        allocator.walk_ways.way(building),
        lane_index(agents.planned_detach_lane_id[i]),
        agents.planned_detach_lane_d[i],
        network,
        graph,
        true,
    )
}

// The agent's position, then the access points still ahead of it.
fn remaining_access_points(here: Vector2, path: &[Vector2]) -> Vec<Vector2> {
    let count = path.len();
    let next = local_access_target_segment(here, path).unwrap_or(count.saturating_sub(1));
    let mut points = Vec::with_capacity(count + 1);
    points.push(here);
    points.extend_from_slice(&path[next.min(count)..count]);
    points
}

fn lane_index(lane_id: u32) -> usize {
    if lane_id == u32::MAX {
        usize::MAX
    } else {
        lane_id as usize
    }
}
