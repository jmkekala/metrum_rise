// SPDX-License-Identifier: GPL-3.0-or-later

//! Undo and render snapshots produced from authoritative simulation state.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

mod agents;
mod clear_poles;
mod door_steps;
mod frame_queries;
mod gyms;
mod street_way;
mod wait_lines;

pub(crate) use agents::AgentPoseScratch;
pub(crate) use door_steps::DoorsNear;
pub(crate) use frame_queries::{BuildingsKey, FrameQueries, FrameQueriesPublisher, GroundAsked, SurfaceView};
pub(crate) use gyms::Gyms;

use super::state::SimCore;
use crate::simulation::economy::city_books::PendingDemandSpawnAction;
use crate::nodes::sim::render::mist::MistSlot;
#[cfg(test)]
use crate::nodes::sim::render::vehicle_ground::ground_vehicle_basis;
use crate::simulation::agriculture::FieldSite;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator, BuildingSiteClient};
use crate::simulation::core::sparse_chunk_grid::SparseChunkGrid;
use crate::simulation::core::weather::{WeatherSample, WeatherState};
use crate::simulation::economy::agents::tick::GridlockReport;
use crate::simulation::economy::agents::{
    Agent, MODE_CAR, is_combination, is_freight_carrier,
};
use crate::simulation::economy::households::HouseholdBuildingUndo;
use crate::simulation::economy::logistics::ShipmentBuildingUndo;
use crate::simulation::extraction::ExtractorSite;
use crate::simulation::network::graph::RegionGraphUndoDelta;
use crate::simulation::network::lanes::Lane;
use crate::simulation::network::render::NetworkMeshData;
use crate::simulation::network::roadbed::SurfaceChunkKey;
use crate::simulation::vegetation::edits::{CellEdit, VegetationCell};
use godot::prelude::{Vector2, Vector3};

const AGENT_SURFACE_CLEARANCE_M: f32 = 0.02;

/// Resolves the same planar access destination for snapshot orientation and debug overlays.
pub(crate) fn access_phase_target(
    core: &SimCore,
    agent_idx: usize,
    egress: bool,
) -> Option<Vector3> {
    let trip = core.agents.parking_trip[agent_idx];
    if trip.phase == crate::simulation::parking::ParkingTripPhase::AtDock {
        // A truck standing in its bay faces along its route's last leg, into the bay
        // (`PARK-20`): a point one leg beyond the stop. `access_phase_direction` turns it about
        // for a dock the truck backs into (`PARK-23`).
        let [_, _, [ax, az], [sx, sz]] = core.parking.dock_route(trip.destination)?;
        return Some(Vector3::new(2.0 * sx - ax, 0.0, 2.0 * sz - az));
    }
    // A truck waiting on a drive-through dock's way in (`PARK-36`) faces along it, as pulling in.
    let pulling = matches!(trip.phase, crate::simulation::parking::ParkingTripPhase::PullOut | crate::simulation::parking::ParkingTripPhase::PullIn)
        || (trip.phase == crate::simulation::parking::ParkingTripPhase::AtKerb
            && trip.freight_gate
            && !trip.destination.is_none());
    // A truck off its dock's route: pulling over to a kerb stop, standing there, pulling out
    // of it, or at its gate's lane point (`PARK-36`).
    let truck_at_kerb = !pulling
        && is_freight_carrier(core.agents.vehicle_type[agent_idx])
        && core.agents.transit_mode[agent_idx] == MODE_CAR;
    if truck_at_kerb
        || (pulling && !trip.freight_gate && (if egress { trip.source } else { trip.destination }).is_none())
    {
        // A drop-off car pulling over to its kerb stop or out of it (`PARK-34`), a driver's own car
        // pulling over at its home's (`TRAFFIC-64`), and a truck at
        // a kerb stop (`PARK-36`), keep facing along the lane they left or join: one step ahead
        // along that lane.
        let (lane, d) = if egress {
            (core.agents.planned_attach_lane_id[agent_idx], core.agents.planned_attach_lane_d[agent_idx])
        } else {
            (core.agents.planned_detach_lane_id[agent_idx], core.agents.planned_detach_lane_d[agent_idx])
        };
        let lane = core.transit_network.lane_system.lanes.get(lane as usize)?;
        let t = BuildingAllocator::sample_tangent_on_polyline(&lane.geometry, lane.length, d);
        let (x, z) = (core.agents.pos_x[agent_idx], core.agents.pos_y[agent_idx]);
        return Some(Vector3::new(x + t.x, 0.0, z + t.y));
    }
    if pulling {
        let (_, path) = pulling_maneuver(core, agent_idx, egress)?;
        let (path, _) = core.parking.driven_stretch(&trip, path.as_slice());
        let current=godot::prelude::Vector2::new(core.agents.pos_x[agent_idx],core.agents.pos_y[agent_idx]);
        // A truck granted a dock at the kerb before its gate pulls in from beside its polyline,
        // heading for the second point first (`PARK-36`, `step_out_along_local_access_path`).
        let target=crate::simulation::economy::agents::tick::parking_path_target_segment(current,path).map(|i| path[i])
            .or_else(|| (path.len()>1 && current.distance_to(path[path.len()-1])>0.05).then(|| path[1]))?;
        return Some(Vector3::new(target.x,0.0,target.y));
    }
    // A walker crossing the yard (`PARK-40` round W3) faces its way's next point.
    if let Some(path) = crate::simulation::economy::agents::tick::yard_walk_path(&core.agents, agent_idx, &core.parking) {
        let path = path.as_slice();
        let current = godot::prelude::Vector2::new(core.agents.pos_x[agent_idx], core.agents.pos_y[agent_idx]);
        // Beside the car it left, before it is on the way, it heads for the second point.
        let target = crate::simulation::economy::agents::tick::parking_path_target_segment(current, path)
            .map_or(path[1.min(path.len() - 1)], |k| path[k]);
        return Some(Vector3::new(target.x, 0.0, target.y));
    }
    if matches!(trip.phase, crate::simulation::parking::ParkingTripPhase::WalkToCar | crate::simulation::parking::ParkingTripPhase::WalkToDoor) {
        let entrance = core.parking.trip_entrance(trip, egress, &core.allocator, &core.transit_network, &core.region_graph)?;
        let point = if egress { entrance.curb_pos } else { entrance.door_pos };
        return Some(Vector3::new(point.x, 0.0, point.y));
    }
    let building_id = if egress {
        core.agents.current_building[agent_idx]
    } else {
        core.agents.target_building[agent_idx]
    };
    let entrance = core.allocator.entrances.get(building_id)?;
    // A walker on its door's paved way (`PARK-40`) faces the way's next point.
    let way = core.allocator.walk_ways.way(building_id);
    if core.agents.transit_mode[agent_idx] != MODE_CAR && entrance.walk_m > 0.0 && way.len() >= 2 {
        let current = godot::prelude::Vector2::new(core.agents.pos_x[agent_idx], core.agents.pos_y[agent_idx]);
        let mut reversed = [godot::prelude::Vector2::ZERO; crate::simulation::economy::agents::tick::MANEUVER_POINTS];
        let path = if egress {
            way
        } else {
            for (slot, &p) in reversed.iter_mut().zip(way.iter().rev()) {
                *slot = p;
            }
            &reversed[..way.len()]
        };
        let target = crate::simulation::economy::agents::tick::parking_path_target_segment(current, path)
            .map_or(path[path.len() - 1], |k| path[k]);
        return Some(Vector3::new(target.x, 0.0, target.y));
    }
    if egress {
        if core.agents.transit_mode[agent_idx] == MODE_CAR {
            let lane_id = core.agents.planned_attach_lane_id[agent_idx] as usize;
            let lane_d = core.agents.planned_attach_lane_d[agent_idx];
            let lane = core.transit_network.lane_system.lanes.get(lane_id)?;
            let lane_pos = BuildingAllocator::sample_pos_on_lane(lane, lane_d);
            Some(Vector3::new(lane_pos.x, 0.0, lane_pos.y))
        } else {
            Some(Vector3::new(entrance.curb_pos.x, 0.0, entrance.curb_pos.y))
        }
    } else {
        Some(Vector3::new(entrance.door_pos.x, 0.0, entrance.door_pos.y))
    }
}

// The place and polyline of the manoeuvre agent `agent_idx` pulls in or out along
// (`ParkingSystem::maneuver_path`); `egress` for a pull-out. O(its points), on the stack.
fn pulling_maneuver(
    core: &SimCore,
    agent_idx: usize,
    egress: bool,
) -> Option<(
    crate::simulation::core::handles::Handle<crate::simulation::parking::Place>,
    crate::simulation::economy::agents::tick::ManeuverPath,
)> {
    let trip = core.agents.parking_trip[agent_idx];
    let (place, lane, distance) = if egress {
        (trip.source,core.agents.planned_attach_lane_id[agent_idx],core.agents.planned_attach_lane_d[agent_idx])
    } else { (trip.destination,core.agents.planned_detach_lane_id[agent_idx],core.agents.planned_detach_lane_d[agent_idx]) };
    let path=core.parking.maneuver_path(place,lane as usize,distance,&core.transit_network,!egress,trip.freight_gate)?;
    Some((place, path))
}

// Whether agent `agent_idx` is in an access phase, and which: `Some(true)` leaving a building or
// a bay, `Some(false)` arriving.
fn access_egress(core: &SimCore, agent_idx: usize) -> Option<bool> {
    use crate::simulation::economy::agents::{TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS};
    match core.agents.transit[agent_idx] {
        TRANSIT_ACCESS_EGRESS => Some(true),
        TRANSIT_ACCESS_INGRESS => Some(false),
        _ => None,
    }
}

// The facing of agent `agent_idx` from its travel `direction` on the ground plane, unit length.
fn facing(core: &SimCore, agent_idx: usize, mut direction: Vector3) -> Option<Vector3> {
    let trip = &core.agents.parking_trip[agent_idx];
    if trip.freight_gate && core.parking.yard_pose_reversed(trip) {
        // A truck backs out of its dock (owner decision 2, `PARK-20`): its nose points back
        // along the route, into the bay. One with a way out drives it forward (`PARK-21`). One
        // that backs into its dock (`PARK-23`) points its tail along the way in and at the bay's
        // far end while it stands, and drives out forward.
        direction = -direction;
    }
    (direction.length_squared() > 1e-6).then(|| direction.normalized())
}

pub(super) fn access_phase_direction(
    core: &SimCore,
    agent_idx: usize,
    world_x: f32,
    world_z: f32,
) -> Option<Vector3> {
    let target = access_phase_target(core, agent_idx, access_egress(core, agent_idx)?)?;
    facing(core, agent_idx, Vector3::new(target.x - world_x, 0.0, target.z - world_z))
}

/// The drawn ground position and facing of car `agent_idx` off every lane, from its simulated
/// position (`world_x`, `world_z`): [`off_lane_car_drawn`] without the turn. For tests.
#[cfg(test)]
pub(crate) fn off_lane_car_pose(
    core: &SimCore,
    agent_idx: usize,
    world_x: f32,
    world_z: f32,
) -> (f32, f32, Option<Vector3>) {
    let drawn = off_lane_car_drawn(core, agent_idx, world_x, world_z);
    (drawn.x, drawn.z, drawn.facing)
}

/// How a car off every lane is drawn ([`off_lane_car_drawn`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OffLaneDrawn {
    pub(crate) x: f32,
    pub(crate) z: f32,
    /// Unit nose direction on the ground plane, if any.
    pub(crate) facing: Option<Vector3>,
    /// The curvature of its drawn travel, 1/m, positive to the driver's left of travel; 0 on a
    /// straight part (`RENDER-66`: the steered wheels).
    pub(crate) curvature: f32,
}

/// The drawn ground position, facing and turn of car `agent_idx` off every lane, from its
/// simulated position (`world_x`, `world_z`). A car or truck pulling into or out of a lot place
/// or a dock is drawn round each bend of its manoeuvre on an arc (`PARK-29`,
/// [`turns`](crate::simulation::parking::turns)), facing along it, and between the lane point and
/// the lot on its gate turn (`PARK-31`), as is a freight carrier leaving a door, a truck waiting
/// at its yard's gate for a dock and a car held at its attach point; anywhere else it is drawn at
/// its position facing [`access_phase_direction`], as before. The drawn position lies within
/// [`MAX_DRAWN_OFFSET_M`](crate::simulation::parking::turns::MAX_DRAWN_OFFSET_M) of the
/// simulated one. O(manoeuvre points) for the leg scan the facing always made, then O(1); no
/// allocation.
pub(crate) fn off_lane_car_drawn(
    core: &SimCore,
    agent_idx: usize,
    world_x: f32,
    world_z: f32,
) -> OffLaneDrawn {
    use crate::simulation::economy::agents::tick::parking_path_target_segment;
    use crate::simulation::parking::ParkingTripPhase::{PullIn, PullOut};
    use crate::simulation::parking::turns::{drawn_arc, turned_at_stop};
    let trip = &core.agents.parking_trip[agent_idx];
    let at = |x, z, facing, curvature| OffLaneDrawn {
        x,
        z,
        facing,
        curvature,
    };
    let posed = |(point, travel, curvature): DrawnPose| {
        let nose = facing(core, agent_idx, Vector3::new(travel.x, 0.0, travel.y));
        at(point.x, point.y, nose, curvature)
    };
    let current = Vector2::new(world_x, world_z);
    let egress = access_egress(core, agent_idx);
    if let Some(egress) = egress
        && matches!(trip.phase, PullOut | PullIn)
        && let Some((place, path)) = pulling_maneuver(core, agent_idx, egress)
    {
        let whole = path.as_slice();
        let (path, on) = core.parking.driven_stretch(trip, whole);
        let backing = on > 0.0;
        // Held within the walker's 5 cm of where it stops backing, it is on its last leg there.
        let target = parking_path_target_segment(current, path).or(backing.then(|| path.len() - 1));
        let radius = core.parking.maneuver_turn_radius(place, trip.freight_gate);
        // On the leg to or from the stop between backing out and driving forward (`PARK-61`).
        if path.len() < whole.len()
            && let Some(radius) = radius
            && target == Some(if backing { path.len() - 1 } else { 1 })
        {
            let stop = if backing { path.len() - 1 } else { whole.len() - path.len() };
            let around = [whole[stop - 1], whole[stop], whole[stop + 1]];
            if let Some((nose, curvature)) = turned_at_stop(around, current, backing, radius) {
                return at(world_x, world_z, Some(Vector3::new(nose.x, 0.0, nose.y)), curvature);
            }
        }
        // The gate turn next to the lane point, then the bends inside the lot. At the end of
        // its path (no leg left within the walker's 5 cm) a car pulling out is at its lane point.
        // One that still backs out is short of the gate.
        if !backing
            && let Some(target) = target.or((egress && path.len() > 1).then(|| path.len() - 1))
            && turns_at_gate(core, agent_idx, egress, false)
            && let Some(gate) = gate_lane(core, agent_idx, egress)
            && let Some(pose) = gate.on_hop(path, radius, current, target)
        {
            return posed(pose);
        }
        if let (Some(target), Some(radius)) = (target, radius)
            && let Some(pose) = drawn_arc(path, target, current, radius)
        {
            return posed(pose);
        }
        // On a straight part: facing the leg's end, as `access_phase_direction` does.
        let nose = target.and_then(|target| {
            let from = if backing { path[target - 1] } else { current };
            facing(core, agent_idx, Vector3::new(path[target].x - from.x, 0.0, path[target].y - from.y))
        });
        return at(world_x, world_z, nose, 0.0);
    }
    if let Some(drawn) = egress.and_then(|egress| at_pull_over(core, agent_idx, egress, current)) {
        return drawn;
    }
    if let Some(drawn) = gate_stand(core, agent_idx, world_x, world_z) {
        return drawn;
    }
    // A freight carrier leaving a door turns onto its lane on the gate turn too: on its lane it
    // cannot be told from one that left a yard (`after_freight_pull_out` keeps no dock, only the
    // side it joined from).
    if egress == Some(true)
        && turns_at_gate(core, agent_idx, true, false)
        && let Some(entrance) = core.allocator.entrances.get(core.agents.current_building[agent_idx])
        && let Some(path) = crate::simulation::economy::agents::tick::local_access_path(
            MODE_CAR,
            entrance,
            &[],
            core.agents.planned_attach_lane_id[agent_idx] as usize,
            core.agents.planned_attach_lane_d[agent_idx],
            &core.transit_network,
            &core.region_graph,
            false,
        )
        && let Some(target) = parking_path_target_segment(current, path.as_slice())
        && let Some(gate) = gate_lane(core, agent_idx, true)
        && let Some(pose) = gate.on_hop(path.as_slice(), None, current, target)
    {
        return posed(pose);
    }
    at(world_x, world_z, access_phase_direction(core, agent_idx, world_x, world_z), 0.0)
}

type DrawnPose = (Vector2, Vector2, f32);

// A freight carrier on the pull-over of its building (`ECON-82`) or on its swing there or back:
// drawn where it is, facing along the swing. One leaving the kerb behind the strip is drawn on its
// straight way, with no gate turn off its lane or on it (`joined_from_pull_over`). `None` for any
// other car: one flag test in a city without a pull-over, else O(lane points) for a truck off its
// lane at a building with one.
fn at_pull_over(core: &SimCore, agent_idx: usize, egress: bool, at: Vector2) -> Option<OffLaneDrawn> {
    use crate::simulation::economy::agents::tick::{heading_on_pull_over, pull_over_stand};
    use crate::simulation::parking::ParkingTripPhase::{AtKerb, None as OnTrip};
    let agents = &core.agents;
    if !core.allocator.registry.has_pull_over() || !is_freight_carrier(agents.vehicle_type[agent_idx]) {
        return None;
    }
    let trip = &agents.parking_trip[agent_idx];
    if trip.freight_gate || !matches!(trip.phase, OnTrip | AtKerb) {
        return None;
    }
    let (building, lane, d) = if egress {
        (
            agents.current_building[agent_idx],
            agents.planned_attach_lane_id[agent_idx],
            agents.planned_attach_lane_d[agent_idx],
        )
    } else {
        (
            agents.target_building[agent_idx],
            agents.planned_detach_lane_id[agent_idx],
            agents.planned_detach_lane_d[agent_idx],
        )
    };
    let network = &core.transit_network;
    // Its plan dropped by a road edit, it stands on or drives on to the stand without one.
    if !egress && lane == u32::MAX {
        let stands = trip.phase == AtKerb;
        return heading_on_pull_over(building, at, &core.allocator, network, stands).map(|nose| OffLaneDrawn {
            x: at.x,
            z: at.y,
            facing: Some(Vector3::new(nose.x, 0.0, nose.y)),
            curvature: 0.0,
        });
    }
    let stand = pull_over_stand(building, &core.allocator, network)
        .filter(|stand| stand.lane == lane as usize)?;
    let (facing, curvature) = match stand.way(lane as usize, d, egress, network) {
        Some(way) => {
            let (nose, curvature) = way.pose(at);
            (Some(Vector3::new(nose.x, 0.0, nose.y)), curvature)
        }
        None if egress => (access_phase_direction(core, agent_idx, at.x, at.y), 0.0),
        None => return None,
    };
    Some(OffLaneDrawn { x: at.x, z: at.y, facing, curvature })
}

// A car standing off its lane at its lane point: held for a clear attach slot, or a truck at
// its yard's gate before the parking phase gives it a dock. On the gate turn, at the arc's middle
// facing along it (`PARK-31`); any other held car at its position facing its lane, where it
// faced a fixed world direction before. `None` for any other car. O(1).
fn gate_stand(core: &SimCore, agent_idx: usize, world_x: f32, world_z: f32) -> Option<OffLaneDrawn> {
    use crate::simulation::economy::agents::TRANSIT_ACCESS_INGRESS;
    let agents = &core.agents;
    let trip = &agents.parking_trip[agent_idx];
    let held = agents.pending_lane_attach(agent_idx).is_some();
    let at_gate = agents.transit[agent_idx] == TRANSIT_ACCESS_INGRESS
        && trip.phase == crate::simulation::parking::ParkingTripPhase::None
        && trip.freight_gate
        && is_freight_carrier(agents.vehicle_type[agent_idx]);
    if !held && !at_gate {
        return None;
    }
    // Either stands in the state it has on its lane: held past its pull-out, the truck before
    // its pull-in.
    let gate = gate_lane(core, agent_idx, held)?;
    if !turns_at_gate(core, agent_idx, held, true) {
        let nose = Vector3::new(gate.along.x, 0.0, gate.along.y);
        return Some(OffLaneDrawn {
            x: world_x,
            z: world_z,
            facing: Some(nose),
            curvature: 0.0,
        });
    }
    let (point, travel, curvature) = gate.at_lane_point();
    Some(OffLaneDrawn {
        x: point.x,
        z: point.y,
        facing: Some(Vector3::new(travel.x, 0.0, travel.y)),
        curvature,
    })
}

// The radius a truck and trailer is drawn joining or leaving its lane with, metres (`RENDER-101`):
// wider than a rigid truck's, for the trailer's cut. Drawn only.
pub(super) const COMBINATION_GATE_RADIUS_M: f32 = 10.0;
// `GATE_LANE_OFFSET_M` and `GATE_HOP_OFFSET_M` for that radius, for the camera cull:
// `(√2 - 1) R` and `2.71 R + 18`, rounded up.
pub(super) const COMBINATION_GATE_LANE_OFFSET_M: f32 = 4.15;
const COMBINATION_GATE_HOP_OFFSET_M: f32 = 45.1;

// The gate turn's radius for car `agent_idx` by its body class, as both sides of the lane point
// read it (`PARK-31`).
fn gate_radius(core: &SimCore, agent_idx: usize) -> f32 {
    use crate::simulation::parking::turns::{CAR_GATE_RADIUS_M, FREIGHT_GATE_RADIUS_M};
    if is_combination(core.agents.vehicle_type[agent_idx]) {
        COMBINATION_GATE_RADIUS_M
    } else if is_freight_carrier(core.agents.vehicle_type[agent_idx]) {
        FREIGHT_GATE_RADIUS_M
    } else {
        CAR_GATE_RADIUS_M
    }
}

// Whether car `agent_idx` turns between its lane and its lot or yard on the gate turn (`PARK-31`),
// leaving the lane (`egress` false) or joining it, read on the lane (`on_lane`: before the detach,
// after the attach) or off it. Both readings agree for the same car on either side of the switch:
// a car into or out of any lot place but a kerbside one (`PARK-05`, drawn as walked), a freight
// carrier into a yard, and a freight carrier out of anywhere, whose trip keeps no record of the
// dock it left once it is on its lane (`after_freight_pull_out`), so its door egress turns too;
// but not out of a pull-over, whose swing is drawn as driven (`ECON-82`, `at_pull_over`), nor on a
// turning circle's rim (`ROAD-149`), reached straight across the disc. O(1).
fn turns_at_gate(core: &SimCore, agent_idx: usize, egress: bool, on_lane: bool) -> bool {
    use crate::simulation::parking::ParkingTripPhase::{Drive, None, PullIn, PullOut};
    let trip = &core.agents.parking_trip[agent_idx];
    if is_freight_carrier(core.agents.vehicle_type[agent_idx]) {
        let building = if egress {
            core.agents.current_building[agent_idx]
        } else {
            core.agents.target_building[agent_idx]
        };
        if core.allocator.entrances.get(building).is_some_and(|door| door.on_rim()) {
            return false;
        }
        return match (egress, on_lane) {
            (false, true) => trip.phase == None && trip.freight_gate,
            (false, false) => trip.phase == PullIn && trip.freight_gate,
            (true, true) => trip.phase == None && !trip.joined_from_pull_over,
            (true, false) => trip.phase == None || (trip.phase == PullOut && trip.freight_gate),
        };
    }
    let (phase, place) = match (egress, on_lane) {
        (false, true) => (Drive, trip.destination),
        (false, false) => (PullIn, trip.destination),
        (true, true) => (Drive, trip.source),
        (true, false) => (PullOut, trip.source),
    };
    trip.phase == phase
        && core.parking.maneuver_turn_radius(place, false).is_some()
        && !core.parking.place_on_rim(place)
}

// Where car `agent_idx`'s gate turn meets its lane: its planned attach point (`egress`) or detach
// point, as the lane pose draws it. O(log lane points).
fn gate_lane(
    core: &SimCore,
    agent_idx: usize,
    egress: bool,
) -> Option<crate::simulation::parking::turns::GateLane> {
    let agents = &core.agents;
    let (lane, distance) = if egress {
        (agents.planned_attach_lane_id[agent_idx], agents.planned_attach_lane_d[agent_idx])
    } else {
        (agents.planned_detach_lane_id[agent_idx], agents.planned_detach_lane_d[agent_idx])
    };
    let lane = core.transit_network.lane_system.lanes.get(lane as usize)?;
    let (point, tangent) = crate::nodes::sim::render::lane_pose::sample_lane_pose(lane, distance)?;
    let point = Vector2::new(point.x, point.z);
    let along = Vector2::new(tangent.x, tangent.z).try_normalized()?;
    Some(crate::simulation::parking::turns::GateLane {
        point,
        along,
        hand: gate_hand(core, agent_idx, egress, point, along),
        radius: gate_radius(core, agent_idx),
        egress,
    })
}

// The side of its lane's travel car `agent_idx`'s access lies on (`PARK-32`): +1 for the lot on
// its right ([`LOT_HAND`](crate::simulation::parking::turns::LOT_HAND)), -1 for one across the road
// on its left. Read from where the access meets the road: a car's place's kerb, a truck's door,
// whose kerb stop and gate lie on its side. A truck that has joined its lane (or stands held at
// its lane point) no longer has its building: it reads the side its trip kept when it reached
// the lane point (`joined_from_left`, `PARK-41`). O(1).
fn gate_hand(core: &SimCore, agent_idx: usize, egress: bool, point: Vector2, along: Vector2) -> f32 {
    use crate::simulation::parking::turns::LOT_HAND;
    let agents = &core.agents;
    let trip = &agents.parking_trip[agent_idx];
    let access = if is_freight_carrier(agents.vehicle_type[agent_idx]) {
        let building = if egress {
            agents.current_building[agent_idx]
        } else {
            agents.target_building[agent_idx]
        };
        match core.allocator.entrances.get(building) {
            Some(door) => Some(door.door_pos),
            None if egress && trip.joined_from_left => return -LOT_HAND,
            None => None,
        }
    } else {
        core.parking.place_curb(if egress { trip.source } else { trip.destination })
    };
    match access {
        Some(access) if (access - point).dot(Vector2::new(-along.y, along.x)) < 0.0 => -LOT_HAND,
        _ => LOT_HAND,
    }
}

/// Lane car `agent_idx`'s drawn pose from its lane pose (`point`, unit `tangent`) on its gate turn
/// (`PARK-31`): within the arc's reach before the point it leaves its lane at (its planned detach
/// on the route's last visit) or past the one it joined it at (its planned attach on the route's
/// first lane), the lane pose offset onto the arc in its own frame, with the arc's curvature;
/// `None` elsewhere, where it is drawn at its lane pose. `changing` while blended from its source
/// lane, which may be the lane it joined. The test every lane car takes is two column reads and
/// compares against its lane; only within reach of its own lane point does it read its trip and
/// route. O(1), no allocation.
pub(super) fn lane_car_gate_pose(
    core: &SimCore,
    agent_idx: usize,
    changing: bool,
    point: Vector3,
    tangent: Vector3,
) -> Option<(Vector3, Vector3, f32)> {
    use crate::simulation::economy::agents::ACCESS_PLAN_VALID;
    let agents = &core.agents;
    let lane = agents.current_lane_id[agent_idx];
    let leaves = agents.planned_detach_lane_id[agent_idx] as usize == lane;
    let attach = agents.planned_attach_lane_id[agent_idx];
    let joined = attach as usize == lane
        || (changing && agents.lane_change_from_lane_id[agent_idx] == attach);
    if !leaves && !joined {
        return None;
    }
    let d = agents.lane_distance[agent_idx];
    let radius = gate_radius(core, agent_idx);
    let reach = 0.0..=radius;
    let (egress, x) = if leaves
        && reach.contains(&(agents.planned_detach_lane_d[agent_idx] - d))
        && agents.access_flags[agent_idx] & ACCESS_PLAN_VALID != 0
        && turns_at_gate(core, agent_idx, false, true)
        && agents.route_ends_on_lane(agent_idx, lane, &core.transit_network, &core.region_graph)
    {
        (false, agents.planned_detach_lane_d[agent_idx] - d)
    } else if joined
        && reach.contains(&(d - agents.planned_attach_lane_d[agent_idx]))
        && agents.current_path_index[agent_idx] <= 1
        && turns_at_gate(core, agent_idx, true, true)
    {
        (true, d - agents.planned_attach_lane_d[agent_idx])
    } else {
        return None;
    };
    let level = Vector2::new(tangent.x, tangent.z);
    let along = level.try_normalized()?;
    let (drawn, travel, curvature) = crate::simulation::parking::turns::gate_on_lane(
        radius,
        gate_hand(core, agent_idx, egress, Vector2::new(point.x, point.z), along),
        egress,
        x,
        Vector2::new(point.x, point.z),
        along,
    )?;
    // The lane's grade stays: the turn is in the ground plane.
    let travel = travel * level.length();
    Some((
        Vector3::new(drawn.x, point.y, drawn.y),
        Vector3::new(travel.x, tangent.y, travel.y).normalized(),
        curvature,
    ))
}

fn model_basis(basis_z: Vector3) -> [Vector3; 3] {
    let mut basis_x = Vector3::RIGHT;
    let mut basis_y = Vector3::UP;
    let right = Vector3::UP.cross(basis_z);
    if right.length_squared() > 1e-6 {
        basis_x = right.normalized();
        basis_y = basis_z.cross(basis_x).normalized();
    }
    [basis_x, basis_y, basis_z]
}

fn default_model_basis() -> [Vector3; 3] {
    [Vector3::RIGHT, Vector3::UP, Vector3::BACK]
}

// Row-major 3x4 `Transform3D` floats, the MultiMesh instance layout.
fn transform_floats(basis: [Vector3; 3], origin: Vector3) -> [f32; 12] {
    let [basis_x, basis_y, basis_z] = basis;
    [
        basis_x.x, basis_y.x, basis_z.x, origin.x, basis_x.y, basis_y.y, basis_z.y, origin.y,
        basis_x.z, basis_y.z, basis_z.z, origin.z,
    ]
}

#[cfg(test)]
fn push_transform(buffer: &mut Vec<f32>, basis: [Vector3; 3], origin: Vector3) {
    buffer.extend_from_slice(&transform_floats(basis, origin));
}

// Where a walker on `lane` stands at the lane height `lane_y`: on the lane's walkway
// (`Lane::walk_level`). `O(1)`, no graph read.
pub(super) fn pedestrian_lane_surface_height(lane: &Lane, lane_y: f32) -> f32 {
    lane_y + lane.walk_level.offset_m()
}

/// Full water runtime snapshot for undo history.
pub(crate) struct WaterRuntimeSnapshot {
    /// Flat authored or loaded baseline water depth above terrain: the live grid's `Arc`, shared
    /// until the live water's next write (`WaterSystem::baseline_depth_snapshot`).
    pub baseline_depth: Arc<SparseChunkGrid<f32>>,
}

/// Operation-local runtime state retained by one undo entry.
pub(crate) enum SimulationRuntimeSnapshot {
    /// Delayed demand spawns captured by isolated runtime tests/tools.
    PendingDemandSpawns(VecDeque<PendingDemandSpawnAction>),
    /// Records changed by one building bulldoze operation.
    BuildingRemoval(Box<BuildingRemovalUndo>),
    /// A gameplay terrain stroke whose inverse can also be traversed forward.
    TerrainStroke(Box<crate::nodes::sim::editing::TerrainStrokeHeights>),
    /// Cells changed by one vegetation brush stroke.
    VegetationEdit(VegetationEditUndo),
    /// Samples changed by one biome brush stroke (`VEG-53`).
    BiomeEdit(crate::nodes::sim::editing::BiomeEditUndo),
    /// The buildings and occupancy a turn pocket edit moved between its pair of edges
    /// (`ROAD-95`), restored after its graph checkpoint.
    RoadDependents(crate::simulation::network::pockets::PocketDependentsUndo),
    /// The old support heights of the buildings a "Roads follow" stroke re-seated
    /// (`TERRAIN-75`), by stable handle, restored between the stroke's terrain and its roads.
    BuildingSupports(Vec<(crate::nodes::sim::editing::BuildingHandle, f32)>),
    /// One committed parcel paint gesture (`PARCEL-09` part 2): undo writes its values before
    /// back and leaves it for redo, which writes its values after again.
    ParcelPaint(crate::nodes::sim::paint::PaintStep),
}

/// Bounded inverse journal for one vegetation brush stroke.
///
/// Storage is O(changed cells): one entry per cell the stroke touched, holding that cell's
/// delta as it stood before the stroke. A cell the generator still owned stores `None` and
/// allocates nothing, which is the whole of a clear-cut over unedited forest.
#[derive(Default)]
pub(crate) struct VegetationEditUndo {
    // Keyed by cell so a dragged stroke merges in expected O(1) per cell and the first
    // recorded state of a cell wins, which is the state the stroke started from.
    cells: HashMap<VegetationCell, Option<CellEdit>>,
    patch_keys: HashSet<i64>,
    // The gesture that produced this entry. A stamp may only fold into the entry of its own
    // stroke: a stamp that changed nothing journals nothing, so "not the first stamp" is not
    // enough to prove the entry on top of the stack belongs to the same gesture. Zero is a
    // standalone edit and matches no stroke, including another zero.
    stroke: i64,
}

impl VegetationEditUndo {
    /// Opens a journal for one brush gesture, or for a standalone edit at stroke zero.
    pub(crate) fn for_stroke(stroke: i64) -> Self {
        Self {
            stroke,
            ..Self::default()
        }
    }

    /// Whether a stamp of this stroke may fold into this journal instead of opening one.
    pub(crate) fn accepts(&self, stroke: i64) -> bool {
        stroke != 0 && stroke == self.stroke
    }

    /// Records one cell's pre-edit delta, keeping the earliest record of a repeated cell.
    pub(crate) fn record_cell(&mut self, cell: VegetationCell, prior: Option<CellEdit>) {
        self.cells.entry(cell).or_insert(prior);
    }

    /// Captures a cell only on its first change, avoiding repeated clones in dense brushes.
    pub(crate) fn record_cell_with(
        &mut self,
        cell: VegetationCell,
        prior: impl FnOnce() -> Option<CellEdit>,
    ) {
        self.cells.entry(cell).or_insert_with(prior);
    }

    /// Records a render patch whose revision must advance again when this stroke is undone.
    pub(crate) fn record_patch(&mut self, key: i64) {
        self.patch_keys.insert(key);
    }

    /// The gesture this journal belongs to, or zero for a standalone edit.
    pub(crate) fn stroke(&self) -> i64 {
        self.stroke
    }

    /// Whether the stroke changed nothing and needs no undo entry.
    pub(crate) fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Folds a later stamp of the same stroke in, preserving each cell's earliest record.
    pub(crate) fn merge(&mut self, later: Self) {
        for (cell, prior) in later.cells {
            self.cells.entry(cell).or_insert(prior);
        }
        self.patch_keys.extend(later.patch_keys);
    }

    /// Consumes the journal into its cell records and the patches to re-stale.
    pub(crate) fn into_parts(self) -> (HashMap<VegetationCell, Option<CellEdit>>, HashSet<i64>) {
        (self.cells, self.patch_keys)
    }
}

/// Bounded inverse journal for one building deletion.
pub(crate) struct BuildingRemovalUndo {
    /// Freight refunds and final utility payments posted by deletion, reversed on undo.
    pub(crate) treasury_refund: f64,
    /// Fiscal day of the journal; closed utility bills cannot be reopened by later undo.
    pub(crate) day_index: u32,
    pub(crate) building_idx: usize,
    pub(crate) original_building_count: usize,
    pub(crate) expected_post_building_ref_revision: u64,
    pub(crate) original_site_count: usize,
    pub(crate) original_agent_count: usize,
    pub(crate) original_household_count: usize,
    pub(crate) buildings: Vec<(usize, Building)>,
    pub(crate) sites: Vec<(usize, BuildingSiteClient)>,
    pub(crate) agents: Vec<(usize, Agent)>,
    pub(crate) removed_carriers: Vec<(usize, Agent)>,
    pub(crate) households: HouseholdBuildingUndo,
    pub(crate) logistics: ShipmentBuildingUndo,
    pub(crate) extractor_sites: Vec<ExtractorSite>,
    pub(crate) field_sites: Vec<FieldSite>,
    pub(crate) dirty_bounds: Option<(f32, f32, f32, f32)>,
    /// The built parcel of the parcel book the deletion released (`docs/parcels.md` section
    /// 19.3), with its id, record and placing rectangle: undo puts it back under its id.
    pub(crate) built_parcel: Option<(
        u64,
        crate::simulation::parcels::book::BuiltRecord,
        Option<crate::simulation::parcels::place::SavedSite>,
    )>,
    /// The blocks whose release counts that built parcel's release advanced, when the removal
    /// released it at once under roads its edit then changed (a road's take, `PARCEL-10`): the
    /// undo takes those counts back. `None` for a bulldoze, whose release is taken back on the
    /// blocks as they stand.
    pub(crate) released_from: Option<Vec<u64>>,
}

/// A snapshot of simulation state for undo history.
pub(crate) struct SimulationSnapshot {
    /// The source terrain as a shared clone of its chunks (`TerrainSystem::source_snapshot`):
    /// undo restores it.
    pub(crate) terrain: Option<SparseChunkGrid<f32>>,
    /// Water runtime state.
    pub(crate) water: Option<WaterRuntimeSnapshot>,
    /// Road network graph state.
    pub(crate) trans_graph: Option<RegionGraphUndoDelta>,
    /// The roadbed pieces the edit's install replaced; undo swaps them back (`ROAD-68-E`).
    pub(crate) roadbed: Option<crate::simulation::network::roadbed::RoadbedRestore>,
    /// The graded tiles the edit replaced; undo adopts those still current (`TERRAIN-07-E`).
    pub(crate) graded: Option<super::GradedUndo>,
    /// Building/economy runtime state.
    pub(crate) runtime: Option<SimulationRuntimeSnapshot>,
    /// The undo group (`ROAD-112` round F): one undo restores every record of the newest group,
    /// newest first, and the history's cap counts groups. Assigned by `push_undo_snapshot`; a
    /// batch commit's strokes share one.
    pub(crate) group: u64,
    /// The build cost the edit charged the treasury, which undo refunds (decision U5); zero when
    /// it charged nothing.
    pub(crate) charged: f64,
    /// The buildings on built parcels a road edit took (`PARCEL-10`); empty for every other
    /// record.
    pub(crate) taken: TakenBuildings,
}

/// The buildings on built parcels a road edit took (`PARCEL-10`), each with its removal's
/// journal, in the order removed: the residents, jobs, freight and built parcel a bulldoze's
/// journal holds. Undo checks the newest against the city as it stands and restores them newest
/// first, before the edit's graph, so the city before the edit comes back whole.
#[derive(Default)]
pub(crate) struct TakenBuildings {
    /// The journals, in the order the buildings were removed.
    pub(crate) journals: Vec<BuildingRemovalUndo>,
    /// Whether the edit that took them may still change the buildings: the newest journal is
    /// sealed when it has finished (`SimCore::seal_road_take`).
    pub(crate) open: bool,
}

/// Pre-computed rendering data written by the sim thread and read by the render thread.
///
/// Contains only pure Rust types so the struct is `Send + Sync` without unsafe.
/// The Godot main thread converts these `Vec<f32>` buffers to `PackedFloat32Array`
/// when the `#[func]` render getters are called.
pub struct RenderSnapshot {
    /// Parked chunks of the custody state `car_transforms` was built from: a car entering or
    /// leaving a bay is in exactly one of them, in every snapshot.
    pub(crate) parked: crate::simulation::parking::ParkedPublication,
    /// The bay paint of every lot (`PARK-30`), with the vehicle world epoch below.
    pub(crate) lot_paint: crate::simulation::parking::PaintPublication,
    /// The paving edges of every lot (`RENDER-83`), with the vehicle world epoch below.
    pub(crate) lot_edges: crate::simulation::buildings::lot_rows::RowsPublication,
    /// The fences of industrial plots (`PARCEL-13` round P13v), with the vehicle world epoch.
    pub(crate) lot_fences: crate::simulation::buildings::lot_rows::RowsPublication,
    /// World identity of the coherent vehicle frame.
    pub(crate) vehicle_world_epoch: u64,
    /// What a drawn car's ground solve depends on besides its pose and the camera: the world,
    /// [`SimCore::vehicle_ground_generation`] and the full-detail radius's bits (`RENDER-28`).
    pub(crate) vehicle_ground_key: [u64; 3],
    /// The vehicle catalogue revision its car and parked buckets are keyed by (`RENDER-65`).
    pub(crate) vehicle_catalogue_revision: u64,
    /// The wheel radius each car bucket's model rolls its wheels with, metres, by bucket key; 0
    /// for a key without wheels (`RENDER-66`).
    pub(crate) car_wheel_radius_m: Vec<f32>,
    /// The vehicle catalogue's trains when a truck of one is drawn, else `None` (`RENDER-101`):
    /// the frame job draws their followers behind it.
    pub(crate) car_trains: Option<Arc<Vec<crate::nodes::sim::render::train_follow::Train>>>,
    /// Per `pedestrian_type` → flat 12-float `Transform3D` buffer.
    pub pedestrian_transforms: HashMap<u8, Vec<f32>>,
    /// Per car bucket (`look * 4 + tier`, `RENDER-65`) → flat 12-float `Transform3D` buffer.
    pub car_transforms: HashMap<u8, Vec<f32>>,
    /// Per car bucket → instance custom data, 4 floats a car in `car_transforms` order
    /// ([`crate::nodes::sim::render::vehicle_catalogue::DrawnVehicle::custom`]).
    pub(crate) car_custom: HashMap<u8, Vec<f32>>,
    /// Per car transform bucket → render IDs matching `car_transforms` instance order.
    pub car_render_ids: HashMap<u8, Vec<i64>>,
    /// Off-lane support flags, aligned with each car transform/identity bucket.
    pub car_ground_flags: HashMap<u8, Vec<u8>>,
    /// Walkers and cars inside the camera's rectangle that their draw distance cut (`RENDER-28`).
    pub(crate) agent_draw_cut: [u32; 2],
    /// Microseconds this snapshot spent on its agent instances: cull, pose, buckets and the
    /// off-lane cars' ground solve (`RENDER-28`, the perf channel).
    pub(crate) agent_instances_us: u32,
    /// Sorted dirty terrain patch keys paired with their authoritative payload revisions.
    pub terrain_dirty_patch_states: Arc<Vec<(usize, usize, u64)>>,
    /// Terrain revision applying to every patch.
    pub terrain_payload_global_generation: u64,
    /// Patch-local terrain revisions newer than the global revision.
    pub terrain_payload_patch_generations: Arc<HashMap<(usize, usize), u64>>,
    /// Sorted dirty water patch keys paired with their authoritative payload revisions.
    pub water_dirty_patch_states: Arc<Vec<(usize, usize, u64)>>,
    /// Current source revision shared by water payloads.
    pub water_payload_generation: u64,
    /// Visible water depths along the world-edge terrain loop.
    pub water_border_depths: Arc<Vec<f32>>,
    /// Where morning mist can lie and the water level it lies on, rebuilt with the water or the
    /// visual terrain; shared with the core, so a finished rebuild shows at once.
    pub mist_map: Arc<MistSlot>,
    /// Mirrors `SimCore::network_dirty` until the published generation is acknowledged.
    pub network_dirty: bool,
    /// Authoritative road-surface revision consumed by the network renderer.
    pub network_generation: u64,
    /// Road-mesh upserts accumulated for the unacknowledged render revision.
    pub road_mesh_chunks: Arc<BTreeMap<SurfaceChunkKey, Arc<NetworkMeshData>>>,
    /// Every committed road chunk, uploaded or not: what queries on the drawn surface read.
    pub(crate) road_surface_chunks: crate::simulation::network::render::RoadChunkMap,
    /// Changed or removed chunks accumulated for the unacknowledged revision.
    pub pending_road_mesh_chunks: Arc<BTreeSet<SurfaceChunkKey>>,
    /// Whether the next upload must discard every previously rendered road chunk.
    pub road_mesh_full_replace: bool,
    /// World-space span used to partition committed road render meshes.
    pub road_mesh_chunk_span_m: f32,
    /// World-space X origin used to resolve committed road chunk keys.
    pub road_mesh_chunk_origin_x_m: f32,
    /// World-space Z origin used to resolve committed road chunk keys.
    pub road_mesh_chunk_origin_z_m: f32,
    /// Current simulation day.
    pub current_day: u32,
    /// Current minute since operational midnight.
    pub current_minute_of_day: u16,
    /// Position inside the current operational day in `0.0..1.0`, midnight to midnight.
    ///
    /// Carries the partial minute in progress so the renderer's day/night cycle is continuous.
    pub current_day_fraction: f32,
    /// Render-facing weather for this frame, sampled from the same core state as the clock.
    pub weather: WeatherSample,
    /// Duration of the last daily tick in milliseconds.
    pub last_tick_ms: f64,
    /// Duration of the last agent tick in microseconds.
    pub last_agent_tick_us: u64,
    /// Number of CCH pathfinding calls since the last daily tick reset.
    pub pathfind_count: u32,
    /// Total number of live agents.
    pub agent_count: i32,
    /// Current city treasury balance in currency units.
    pub treasury_balance: f64,
    // The last gridlock check's report (`TRAFFIC-14`), its junction list left empty, and its
    // live junctions with their positions, so the notice reads it without locking `SimCore`.
    // Copied into the recycled buffers each frame: O(reported junctions), no allocation once
    // their capacity holds the list.
    pub(crate) gridlock: GridlockReport,
    pub(crate) gridlock_junctions: Vec<(u32, Vector3)>,
    // The last stranded-walker report (`ROAD-74`): `(walkers, position)` per place where walkers
    // wait with no route home, on the ground there, copied likewise.
    pub(crate) stranded_places: Vec<(u32, Vector3)>,
    // Walkers waiting on the road for their household's next home (`TRAFFIC-19`), same report.
    pub(crate) waiting_for_home: u32,
    // Yesterday's dead the city warns of (`Graveyards::warnings`, `ECON-74`), copied likewise.
    pub(crate) burial_warnings: [u32; 2],
    // Yesterday's schooling the city warns of (`SchoolingReport::warnings`, `ECON-78`), likewise.
    pub(crate) schooling_warnings: [u32; 2],
    // Yesterday's ill the city warns of (`HouseholdSystem::care_warnings`, `CIV-04`), likewise.
    pub(crate) care_warnings: [u32; 2],
    /// Heightmap width in cells (for CSV logging on the main thread).
    pub heightmap_width: usize,
    /// Heightmap height in cells (for CSV logging on the main thread).
    pub heightmap_height: usize,
    /// Terrain world extent in metres, cached so Godot tools do not lock `SimCore` per frame.
    pub terrain_world_size: godot::prelude::Vector2,
    /// Terrain render-patch columns.
    pub terrain_patch_cols: usize,
    /// Terrain render-patch rows.
    pub terrain_patch_rows: usize,
    /// Owned sample intervals per terrain render patch.
    pub terrain_patch_interval_cells: usize,
    /// Terrain sample spacing in metres.
    pub terrain_cell_m: f32,
    /// The biome map (`VEG-53`), so the renderer's patch textures never wait for the core;
    /// `None` only in a snapshot never built.
    pub(crate) biome_map: Option<Arc<crate::simulation::biome::BiomeMap>>,
    /// Terrain storage chunk span in metres.
    pub terrain_chunk_span_m: f32,
    /// Current terrain border top loop.
    pub terrain_border_loop: Arc<Vec<godot::prelude::Vector3>>,
    /// Revision of committed agricultural field visuals, read lock-free by the road tool's hover
    /// checks (`ROAD-55`).
    pub agriculture_field_revision: u64,
    /// The ground of the forest areas' bare compartments (`ECON-82`), which changes at a day's
    /// close: from here its upload never waits for the core.
    pub(crate) felled_ground: Arc<crate::simulation::agriculture::felling::ground::FelledGround>,
    /// What Godot's per-frame queries read (`CODE-26`): land cover revisions, the coal pit
    /// revision, the growth summary and the visible surface, never older than this snapshot.
    pub(crate) queries: FrameQueries,
}

impl Default for RenderSnapshot {
    fn default() -> Self {
        Self {
            parked: Default::default(),
            lot_paint: Default::default(),
            lot_edges: Default::default(),
            lot_fences: Default::default(),
            vehicle_world_epoch: 0,
            vehicle_ground_key: [0; 3],
            vehicle_catalogue_revision: 0,
            car_wheel_radius_m: Vec::new(),
            car_trains: None,
            pedestrian_transforms: HashMap::new(),
            car_transforms: HashMap::new(),
            car_custom: HashMap::new(),
            car_render_ids: HashMap::new(),
            car_ground_flags: HashMap::new(),
            agent_draw_cut: [0; 2],
            agent_instances_us: 0,
            terrain_dirty_patch_states: Arc::new(Vec::new()),
            terrain_payload_global_generation: 0,
            terrain_payload_patch_generations: Arc::new(HashMap::new()),
            water_dirty_patch_states: Arc::new(Vec::new()),
            water_payload_generation: 0,
            water_border_depths: Arc::new(Vec::new()),
            mist_map: Arc::default(),
            network_dirty: false,
            network_generation: 0,
            road_mesh_chunks: Arc::new(BTreeMap::new()),
            road_surface_chunks: Default::default(),
            pending_road_mesh_chunks: Arc::new(BTreeSet::new()),
            road_mesh_full_replace: true,
            road_mesh_chunk_span_m: 0.0,
            road_mesh_chunk_origin_x_m: 0.0,
            road_mesh_chunk_origin_z_m: 0.0,
            current_day: 1,
            current_minute_of_day: 0,
            current_day_fraction: 0.0,
            weather: WeatherState::default().sample(),
            last_tick_ms: 0.0,
            last_agent_tick_us: 0,
            pathfind_count: 0,
            agent_count: 0,
            treasury_balance: 0.0,
            gridlock: GridlockReport::default(),
            gridlock_junctions: Vec::new(),
            stranded_places: Vec::new(),
            waiting_for_home: 0,
            burial_warnings: [0; 2],
            schooling_warnings: [0; 2],
            care_warnings: [0; 2],
            heightmap_width: 0,
            terrain_world_size: godot::prelude::Vector2::ZERO,
            terrain_patch_cols: 0,
            terrain_patch_rows: 0,
            terrain_patch_interval_cells: 0,
            terrain_cell_m: 0.0,
            biome_map: None,
            terrain_chunk_span_m: 0.0,
            terrain_border_loop: Arc::new(Vec::new()),
            agriculture_field_revision: 0,
            felled_ground: Default::default(),
            queries: FrameQueries::default(),
            heightmap_height: 0,
        }
    }
}

impl RenderSnapshot {
    /// Installs this snapshot as the published one and returns the snapshot it replaces. A
    /// newer publication of the per-frame queries already installed (by a main-thread edit
    /// after this snapshot was built) is kept, so readers never step back (`CODE-26`).
    pub(crate) fn install(mut self, slot: &std::sync::RwLock<RenderSnapshot>) -> RenderSnapshot {
        let mut current = slot.write().expect("render snapshot lock poisoned");
        if current.queries.newer(&self.queries) {
            self.queries = current.queries.clone();
        }
        std::mem::replace(&mut *current, self)
    }

    pub(crate) fn terrain_payload_generation_for_patch(
        &self,
        patch_x: usize,
        patch_z: usize,
    ) -> u64 {
        self.terrain_payload_patch_generations
            .get(&(patch_x, patch_z))
            .copied()
            .unwrap_or(0)
            .max(self.terrain_payload_global_generation)
    }
}

#[cfg(test)]
impl SimCore {
    /// Builds only the agent instances of `culled` by the snapshot's path and of `full_pose` by
    /// the serial full-pose reference, from the same state. Both are cleared first.
    pub(in crate::nodes::sim::core) fn agent_instances_both_ways(
        &mut self,
        culled: &mut RenderSnapshot,
        full_pose: &mut RenderSnapshot,
    ) -> (std::time::Duration, std::time::Duration) {
        crate::thread_pools::install(|| {
            self.prepare_site_queries();
            for snapshot in [&mut *culled, &mut *full_pose] {
                snapshot
                    .pedestrian_transforms
                    .values_mut()
                    .for_each(Vec::clear);
                snapshot.car_transforms.values_mut().for_each(Vec::clear);
                snapshot.car_custom.values_mut().for_each(Vec::clear);
                snapshot.car_render_ids.values_mut().for_each(Vec::clear);
                snapshot.car_ground_flags.values_mut().for_each(Vec::clear);
            }
            let started = std::time::Instant::now();
            self.build_agent_instances(culled);
            let culled_time = started.elapsed();
            let started = std::time::Instant::now();
            self.build_agent_instances_full_pose(full_pose);
            (culled_time, started.elapsed())
        })
    }
}

impl SimCore {
    /// Pre-computes all per-frame rendering data into a `RenderSnapshot`.
    ///
    /// Called from the background thread at the end of every movement tick.
    /// Uses only pure Rust types so the resulting snapshot is `Send`.
    pub fn build_snapshot(&mut self) -> RenderSnapshot {
        self.build_snapshot_reusing(RenderSnapshot::default())
    }

    /// Publishes which terrain patches are to be drawn anew, and every patch's revision.
    pub(crate) fn publish_terrain_render_state(&self, snapshot: &mut RenderSnapshot) {
        snapshot.terrain_dirty_patch_states = Arc::new(self.terrain_dirty_patch_states());
        snapshot.terrain_payload_global_generation = self.terrain_payload_global_generation;
        snapshot.terrain_payload_patch_generations =
            Arc::new(self.terrain_payload_patch_generations.clone());
    }

    /// Publishes which water patches are to be drawn anew, and the water's revision.
    pub(crate) fn publish_water_render_state(&self, snapshot: &mut RenderSnapshot) {
        snapshot.water_dirty_patch_states = Arc::new(self.watermap.dirty_render_patch_states());
        let generation = self.watermap.render_generation();
        if snapshot.water_border_depths.is_empty() || snapshot.water_payload_generation != generation {
            snapshot.water_border_depths = Arc::new(self.watermap.border_loop_depths());
        }
        snapshot.water_payload_generation = generation;
    }

    /// Publishes the road meshes to be drawn anew and their revision.
    pub(crate) fn publish_network_render_state(&self, snapshot: &mut RenderSnapshot) {
        snapshot.network_dirty = self.network_dirty;
        snapshot.network_generation = self.cached_road_mesh_generation;
        snapshot.road_mesh_chunks = Arc::clone(&self.published_road_mesh_chunks);
        snapshot.pending_road_mesh_chunks = Arc::clone(&self.pending_road_mesh_chunks);
        snapshot.road_mesh_full_replace = self.road_mesh_full_replace;
        snapshot.road_mesh_chunk_span_m = self.transit_network.roadbed.chunk_span_m();
        (snapshot.road_mesh_chunk_origin_x_m, snapshot.road_mesh_chunk_origin_z_m) =
            self.transit_network.roadbed.chunk_origin_m();
    }

    pub(super) fn build_snapshot_reusing(&mut self, snapshot: RenderSnapshot) -> RenderSnapshot {
        // The site-index repair and vehicle solves are parallel; the sim thread, Godot's main
        // thread and tests all build in the shared pool (CODE-17).
        crate::thread_pools::install(|| self.build_snapshot_in_pool(snapshot))
    }

    fn build_snapshot_in_pool(&mut self, mut snapshot: RenderSnapshot) -> RenderSnapshot {
        // Repair derived site/index state once, never via a full-store fallback per agent. The
        // snapshot is built outside the simulation's order (after every frame and edit in the
        // game, never headless): only the site part of a stale index (`ALLOC-05`).
        self.prepare_site_queries();
        for buffer in snapshot.pedestrian_transforms.values_mut() {
            buffer.clear();
        }
        for buffer in snapshot.car_transforms.values_mut() {
            buffer.clear();
        }
        for buffer in snapshot.car_custom.values_mut() {
            buffer.clear();
        }
        for ids in snapshot.car_render_ids.values_mut() {
            ids.clear();
        }
        for flags in snapshot.car_ground_flags.values_mut() {
            flags.clear();
        }

        // Cull, pose and bucket the agents in parallel; instance order stays agent order, the
        // interpolation identity contract (`SIM-02-K`).
        let agents_started = std::time::Instant::now();
        self.build_agent_instances(&mut snapshot);
        snapshot.agent_instances_us =
            u32::try_from(agents_started.elapsed().as_micros()).unwrap_or(u32::MAX);
        self.show_changed_yards();
        self.publish_parked_chunks(&mut snapshot.parked);
        self.build_lot_paint();
        snapshot.lot_paint = self.parking.paint_publication();
        self.build_lot_edges();
        snapshot.lot_edges = self.lot_edges.publication();
        self.build_lot_fences();
        snapshot.lot_fences = self.lot_fences.publication();
        snapshot.vehicle_world_epoch = self.world_epoch;
        snapshot.vehicle_catalogue_revision = self.vehicle_catalogue.revision;
        self.vehicle_catalogue
            .fill_wheel_radii(&mut snapshot.car_wheel_radius_m);
        snapshot.car_trains = self.vehicle_catalogue.trains_drawn(&snapshot.car_render_ids);
        snapshot.vehicle_ground_key = [
            self.world_epoch,
            self.vehicle_ground_generation,
            u64::from(self.vehicle_ground_full_detail_m.to_bits()),
        ];

        let (terrain_world_w, terrain_world_h) = self.heightmap.world_size();

        let terrain_dirty_patch_states = self.terrain_dirty_patch_states();
        let patch_cols = self.heightmap.render_patch_cols();
        let patch_rows = self.heightmap.render_patch_rows();
        let border_dirty = snapshot.terrain_border_loop.is_empty()
            || terrain_dirty_patch_states
                .iter()
                .any(|&(patch_x, patch_z, _)| {
                    patch_x == 0
                        || patch_z == 0
                        || patch_x + 1 == patch_cols
                        || patch_z + 1 == patch_rows
                });
        snapshot.terrain_dirty_patch_states = Arc::new(terrain_dirty_patch_states);
        // The per-frame queries' publication (`CODE-26`); its terrain payload revisions are
        // the snapshot's, shared instead of copied every frame.
        self.refresh_frame_queries();
        snapshot.queries = self.frame_queries().clone();
        snapshot.terrain_payload_global_generation =
            snapshot.queries.terrain_payload_global_generation;
        snapshot.terrain_payload_patch_generations =
            Arc::clone(&snapshot.queries.terrain_payload_patch_generations);
        self.publish_water_render_state(&mut snapshot);
        self.refresh_mist_map();
        snapshot.mist_map = Arc::clone(&self.mist_map);
        self.publish_network_render_state(&mut snapshot);
        // A persistent map: shared in O(1).
        snapshot.road_surface_chunks = self.cached_road_mesh_chunks.clone();
        snapshot.current_day = self.time.day_index;
        snapshot.current_minute_of_day = self.time.minute_of_day;
        snapshot.current_day_fraction = self.time.day_fraction();
        snapshot.weather = self.weather.sample();
        snapshot.last_tick_ms = self.last_tick_duration;
        snapshot.last_agent_tick_us = self.last_agent_tick_us;
        snapshot.pathfind_count = self
            .agents
            .pathfind_count
            .load(std::sync::atomic::Ordering::Relaxed);
        snapshot.agent_count = self.agents.len() as i32;
        snapshot.treasury_balance = self.treasury.balance;
        let gridlock = self.agents.gridlock.report();
        snapshot.gridlock = GridlockReport {
            junctions: Vec::new(),
            ..*gridlock
        };
        snapshot.gridlock_junctions.clear();
        snapshot.gridlock_junctions.extend(
            gridlock
                .junctions
                .iter()
                .filter(|&&node| (node as usize) < self.region_graph.node_count())
                .map(|&node| (node, self.region_graph.node(node).pos)),
        );
        snapshot.stranded_places.clear();
        snapshot.stranded_places.extend(
            self.agents
                .stranded_report()
                .places
                .iter()
                .map(|&([x, z], walkers)| {
                    (walkers, Vector3::new(x, self.heightmap.sample_height_world(x, z), z))
                }),
        );
        snapshot.waiting_for_home = self.agents.stranded_report().waiting_for_home;
        snapshot.burial_warnings = self.households.graveyards.warnings(self.time.day_index);
        snapshot.schooling_warnings = self.households.schooling.warnings();
        snapshot.care_warnings = self.households.care_warnings();
        snapshot.heightmap_width = self.heightmap.width;
        snapshot.heightmap_height = self.heightmap.height;
        snapshot.terrain_world_size =
            godot::prelude::Vector2::new(terrain_world_w, terrain_world_h);
        snapshot.terrain_patch_cols = patch_cols;
        snapshot.terrain_patch_rows = patch_rows;
        snapshot.terrain_patch_interval_cells = self.heightmap.render_patch_interval_cells();
        snapshot.terrain_cell_m = self.config.terrain_cell_m;
        snapshot.biome_map = Some(Arc::clone(&self.biome_map));
        snapshot.terrain_chunk_span_m = self.heightmap.chunk_span_m();
        if border_dirty {
            snapshot.terrain_border_loop = Arc::new(self.heightmap.border_loop_positions());
        }
        snapshot.agriculture_field_revision = self.agriculture.visual_revision();
        snapshot.felled_ground = Arc::clone(&self.felled_ground);
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use godot::prelude::Vector2;

    #[test]
    fn ground_vehicle_basis_preserves_yaw_and_follows_pitch_and_roll() {
        for normal in [
            Vector3::UP,
            Vector3::new(-0.4, 1.0, 0.2).normalized(),
            Vector3::new(0.3, 1.0, -0.5).normalized(),
        ] {
            for heading in [
                Vector3::BACK,
                Vector3::FORWARD,
                Vector3::RIGHT,
                Vector3::LEFT,
                Vector3::new(1.0, 0.0, 1.0).normalized(),
            ] {
                let [x, y, z] = ground_vehicle_basis(heading, normal);
                assert!(y.distance_to(normal) < 1e-6);
                assert!(
                    Vector2::new(z.x, z.z)
                        .normalized()
                        .distance_to(Vector2::new(heading.x, heading.z))
                        < 1e-6
                );
                for axis in [x, y, z] {
                    assert!((axis.length() - 1.0).abs() < 1e-6);
                }
                assert!(x.cross(y).distance_to(z) < 1e-6);
                assert!(z.dot(normal).abs() < 1e-6);
            }
        }
    }
}
