// SPDX-License-Identifier: GPL-3.0-or-later

//! `{"op":"walk"}`: agent movement alone, ticked in the walker tests' 0.1 s steps with the
//! parking phase (the clock stands), until every agent that was on a door leg or a yard walk at
//! the start has left it, or `seconds` pass. Each such leg is reported with the length walked
//! along its way (from where the agent stood to where it left the way, as the `PARK-40` tests
//! measure it), the way's length and the leg's quote.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{along_line, door_line};
use crate::simulation::economy::agents::tick::yard_walk_path;
use crate::simulation::economy::agents::{
    TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING,
};
use crate::simulation::parking::ParkingTripPhase;
use godot::prelude::Vector2;
use serde_json::{Value, json};

// The walker tests' tick.
const DELTA_S: f32 = 0.1;

// One leg followed: its agent, kind, building, way in travel order, quote and progress.
struct Leg {
    agent: usize,
    kind: &'static str,
    building: usize,
    line: Vec<Vector2>,
    quoted: Option<f32>,
    transit: u8,
    phase: ParkingTripPhase,
    from: Vector2,
    to: Option<Vector2>,
    ticks: u32,
}

fn position(core: &SimCore, i: usize) -> Vector2 {
    Vector2::new(core.agents.pos_x[i], core.agents.pos_y[i])
}

// Agent `i`'s leg, when it is on a yard walk or a door leg.
fn leg_of(core: &SimCore, i: usize) -> Option<Leg> {
    let agents = &core.agents;
    let transit = agents.transit[i];
    if transit != TRANSIT_ACCESS_EGRESS && transit != TRANSIT_ACCESS_INGRESS {
        return None;
    }
    let trip = agents.parking_trip[i];
    let (kind, building, line, quoted) = if let Some(path) = yard_walk_path(&agents.agents, i, &core.parking) {
        let to_door = trip.phase == ParkingTripPhase::WalkToDoor;
        let place = if to_door { trip.destination } else { trip.source };
        let building = core
            .allocator
            .building_handles
            .resolve(crate::simulation::core::handles::Handle::from_bits(trip.target))?;
        let quoted = core.parking.yard_metres(place, trip.target);
        (if to_door { "yard to door" } else { "yard to car" }, building, path.as_slice().to_vec(), quoted)
    } else if transit == TRANSIT_ACCESS_EGRESS {
        let building = agents.current_building[i];
        let entrance = core.allocator.entrances.get(building)?;
        ("door out", building, door_line(core, building), Some(entrance.walked_m()))
    } else {
        let building = agents.target_building[i];
        let entrance = core.allocator.entrances.get(building)?;
        let mut line = door_line(core, building);
        line.reverse();
        ("door in", building, line, Some(entrance.walked_m()))
    };
    Some(Leg {
        agent: i,
        kind,
        building,
        line,
        quoted,
        transit,
        phase: trip.phase,
        from: position(core, i),
        to: None,
        ticks: 0,
    })
}

/// Ticks movement until every leg under way at the start has ended, or `seconds`; a row per leg.
/// O(ticks × the movement tick).
pub(super) fn walk(core: &mut SimCore, seconds: f32) -> Vec<Value> {
    let mut legs: Vec<Leg> = (0..core.agents.len()).filter_map(|i| leg_of(core, i)).collect();
    let steps = (seconds / DELTA_S).ceil() as u32;
    let mut ticks = 0;
    while ticks < steps && legs.iter().any(|leg| leg.to.is_none()) {
        core.agents.tick_with_parking(
            &core.allocator,
            &mut core.transit_network,
            &mut core.region_graph,
            DELTA_S,
            &core.time,
            &mut core.parking,
        );
        ticks += 1;
        for leg in legs.iter_mut().filter(|leg| leg.to.is_none()) {
            let i = leg.agent;
            let (transit, phase) = (core.agents.transit[i], core.agents.parking_trip[i].phase);
            if transit == leg.transit && phase == leg.phase {
                continue;
            }
            leg.ticks = ticks;
            // In the building at the end of a yard walk: at its door, the way's end.
            leg.to = Some(if leg.kind == "yard to door" && transit == TRANSIT_IN_BUILDING {
                leg.line[leg.line.len() - 1]
            } else {
                position(core, i)
            });
        }
    }
    legs.iter()
        .map(|leg| {
            let way_m = leg.line.windows(2).fold(0.0, |m, w| m + w[0].distance_to(w[1]));
            let mut row = json!({"op": "walk", "agent": leg.agent, "leg": leg.kind, "building": leg.building,
                "points": leg.line.len(), "way_m": way_m, "quoted_m": leg.quoted, "ended": leg.to.is_some(),
                "ticks": if leg.to.is_some() { leg.ticks } else { ticks }});
            let end = leg.to.unwrap_or_else(|| position(core, leg.agent));
            row["walked_m"] = (along_line(end, &leg.line) - along_line(leg.from, &leg.line)).into();
            row
        })
        .collect()
}
