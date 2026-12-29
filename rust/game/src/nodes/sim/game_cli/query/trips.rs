// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE trips`: every agent under way (not in a building), its route as the agent
//! inspector plans it (`planned_route`): the way out still ahead, the lanes and their metres, the
//! way in to the door (a yard walk's way where it crosses a yard, `PARK-40` round W3), how the
//! route ends, and the leg's quote: the door way's walked metres (round W2) or the yard walk's.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::render::agent_inspection::{mode_label, transit_label};
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::TRANSIT_IN_BUILDING;
use crate::simulation::economy::agents::tick::{RouteEnd, planned_route, yard_walk_points};
use crate::simulation::parking::ParkingTripPhase;
use godot::prelude::Vector2;
use serde_json::{Value, json};

// From 0, not `sum`'s -0: an empty leg reads `0`.
fn metres(points: &[Vector2]) -> f32 {
    points.windows(2).fold(0.0, |m, w| m + w[0].distance_to(w[1]))
}

fn end(route_end: RouteEnd) -> Value {
    match route_end {
        RouteEnd::None => "none".into(),
        RouteEnd::Destination => "destination".into(),
        RouteEnd::PathEnd { node } => format!("path ends at node {node}").into(),
        RouteEnd::NoConnection { node } => format!("no lane on to node {node}").into(),
    }
}

/// A row per agent under way. O(agents + their routes' nodes).
pub(super) fn trips(core: &SimCore) -> (Vec<Value>, Value) {
    let a = &core.agents;
    let mut rows = Vec::new();
    for i in (0..a.len()).filter(|&i| a.transit[i] != TRANSIT_IN_BUILDING) {
        let mut route = planned_route(&a.agents, i, &core.allocator, &core.transit_network, &core.region_graph);
        let yard = yard_walk_points(&a.agents, i, &core.parking);
        if let Some(points) = &yard {
            route.ingress = points.clone();
        }
        let trip = a.parking_trip[i];
        let road_m = route.spans.iter().fold(0.0, |m, s| m + (s.to_d - s.from_d));
        let target = a.target_building[i];
        let mut quote = json!({});
        if let Some(entrance) = core.allocator.entrances.get(target) {
            quote["door_m"] = entrance.walked_m().into();
        }
        if yard.is_some() {
            let place = if trip.phase == ParkingTripPhase::WalkToDoor { trip.destination } else { trip.source };
            quote["yard_m"] = core.parking.yard_metres(place, trip.target).into();
        }
        let target_value = if target == usize::MAX { Value::Null } else { target.into() };
        let from = core
            .allocator
            .building_handles
            .resolve(Handle::from_bits(trip.target))
            .filter(|_| trip.phase != ParkingTripPhase::None);
        rows.push(json!({"agent": i, "state": transit_label(a.transit[i]), "mode": mode_label(a.transit_mode[i]),
            "phase": format!("{:?}", trip.phase), "target": target_value, "trip_building": from,
            "out_m": metres(&route.egress), "out": route.egress.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "lanes": route.spans.len(), "road_m": road_m,
            "in_m": metres(&route.ingress), "in": route.ingress.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "end": end(route.end), "quote": quote,
            "journey_start": a.journey_start_time[i]}));
    }
    let summary = json!({"trips": rows.len(), "agents": a.len()});
    (rows, summary)
}
