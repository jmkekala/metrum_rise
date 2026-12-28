// SPDX-License-Identifier: GPL-3.0-or-later

//! Walkers set on a street scene's buildings (`PARK-40` rounds W2 and W3): a resident leaving
//! its door or arriving at its kerb on the walked way, and a dropped-off household member on a
//! bay's walk across the yard to the door. The walker tests' setup, shared with the
//! `metrum-game` tool's staging (`TOOLS-54`) so the two cannot drift. Nothing in the game calls
//! this module.

use super::super::SimCore;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{
    ACCESS_PLAN_VALID, MODE_WALK, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS,
};
use crate::simulation::parking::{ParkingTrip, ParkingTripPhase, Place};
use godot::prelude::Vector2;

/// A walker of building `idx` at the start of its leg: leaving its door (`egress`) or arriving
/// at its kerb point, planned onto or off the entrance's forward sidewalk there, with a whole
/// trip's plan (leave by this sidewalk and come back off it). Returns the agent.
pub(crate) fn door_walker(core: &mut SimCore, idx: usize, egress: bool) -> usize {
    let entrance = core.allocator.entrances[idx].clone();
    let lane_id = entrance.foot_lane_fwd;
    let lane = &core.transit_network.lane_system.lanes[lane_id];
    let lane_d =
        BuildingAllocator::project_point_to_polyline_s(&lane.geometry, entrance.curb_pos);
    let start = if egress {
        entrance.door_pos
    } else {
        entrance.curb_pos
    };
    let id = core.agents.spawn_housed_agent(idx, start.x, start.y);
    let a = &mut core.agents;
    a.transit_mode[id] = MODE_WALK;
    a.access_flags[id] = ACCESS_PLAN_VALID;
    let (start_node, end_node) = {
        let edge = core.region_graph.edge(lane.edge_id);
        (edge.start_node, edge.end_node)
    };
    a.target_building[id] = idx;
    a.planned_detach_lane_id[id] = lane_id as u32;
    a.planned_detach_lane_d[id] = lane_d;
    a.planned_detach_node[id] = if lane.is_fwd { start_node } else { end_node };
    if egress {
        a.transit[id] = TRANSIT_ACCESS_EGRESS;
        a.current_building[id] = idx;
        a.planned_attach_lane_id[id] = lane_id as u32;
        a.planned_attach_lane_d[id] = lane_d;
        a.planned_attach_node[id] = if lane.is_fwd { end_node } else { start_node };
    } else {
        a.transit[id] = TRANSIT_ACCESS_INGRESS;
        a.current_building[id] = usize::MAX;
    }
    id
}

/// Building `idx`'s door leg as walked: its way from the door to the kerb point, or the straight
/// line between them where it has none.
pub(crate) fn door_line(core: &SimCore, idx: usize) -> Vec<Vector2> {
    let way = core.allocator.walk_ways.way(idx);
    if way.is_empty() {
        let entrance = &core.allocator.entrances[idx];
        vec![entrance.door_pos, entrance.curb_pos]
    } else {
        way.to_vec()
    }
}

/// Building `idx`'s car places with a yard way, in source order.
pub(crate) fn yard_places(core: &SimCore, idx: usize) -> Vec<Handle<Place>> {
    let handle = core.allocator.building_handles.handle(idx).to_bits();
    core.parking
        .building_places(handle)
        .into_iter()
        .filter(|&p| core.parking.yard_metres(p, handle).is_some())
        .collect()
}

/// A member of a household dropped off at building `idx`'s place `place` (`PARK-34`: a save
/// holds only real households' cars, and a drop-off holds none), standing at `at` and set off on
/// its walk across the yard to the door. Returns the agent, or `None` when the walk cannot be
/// planned.
pub(crate) fn drop_off_walker(
    core: &mut SimCore,
    idx: usize,
    place: Handle<Place>,
    at: Vector2,
) -> Option<usize> {
    let id = core.agents.spawn_housed_agent(idx, at.x, at.y);
    core.agents.agents.parking_trip[id] = ParkingTrip {
        destination: place,
        target: core.allocator.building_handles.handle(idx).to_bits(),
        phase: ParkingTripPhase::WalkToDoor,
        drop_off: true,
        ..Default::default()
    };
    core.agents
        .start_parking_walk(
            id,
            idx,
            &core.parking,
            &core.allocator,
            &core.transit_network,
            &core.region_graph,
        )
        .map(|_| id)
}

/// The point `t` of `line` along it (0 its start, 1 its end). O(points).
pub(crate) fn point_along(line: &[Vector2], t: f32) -> Vector2 {
    let total: f32 = line.windows(2).map(|w| w[0].distance_to(w[1])).sum();
    let mut left = total * t;
    for w in line.windows(2) {
        let leg = w[0].distance_to(w[1]);
        if left <= leg && leg > 0.0 {
            return w[0] + (w[1] - w[0]) * (left / leg);
        }
        left -= leg;
    }
    line[line.len() - 1]
}

/// How far along `line` the point `p` lies, projected onto its nearest segment. O(points).
pub(crate) fn along_line(p: Vector2, line: &[Vector2]) -> f32 {
    let mut before = 0.0;
    let mut best = (f32::INFINITY, 0.0);
    for w in line.windows(2) {
        let ab = w[1] - w[0];
        let t = ((p - w[0]).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
        let d = p.distance_to(w[0] + ab * t);
        if d < best.0 {
            best = (d, before + ab.length() * t);
        }
        before += ab.length();
    }
    best.1
}
