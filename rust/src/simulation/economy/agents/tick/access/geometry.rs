// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared local access geometry helpers.

use super::super::super::{MODE_CAR, MODE_WALK};
use crate::simulation::buildings::allocator::{BuildingAllocator, BuildingEntrance, RimEnd};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use godot::prelude::Vector2;

pub(super) fn segment_distance(a: Vector2, b: Vector2) -> f32 {
    (a - b).length()
}

pub(super) fn entrance_edge_pos(
    entrance: &BuildingEntrance,
    graph: &RegionGraph,
) -> Option<Vector2> {
    if entrance.edge_idx >= graph.edge_count() {
        return None;
    }
    let edge = graph.edge(entrance.edge_idx);
    if edge.deleted || edge.physical_length <= 1e-6 {
        return None;
    }
    Some(BuildingAllocator::sample_pos_on_edge(
        graph,
        entrance.edge_idx,
        entrance.entrance_s_m / edge.physical_length,
    ))
}

pub(super) fn entrance_edge_normal(
    entrance: &BuildingEntrance,
    graph: &RegionGraph,
) -> Option<Vector2> {
    if entrance.edge_idx >= graph.edge_count() {
        return None;
    }
    let edge = graph.edge(entrance.edge_idx);
    if edge.deleted || edge.physical_length <= 1e-6 {
        return None;
    }
    let tangent = BuildingAllocator::sample_tangent_on_edge(
        graph,
        entrance.edge_idx,
        entrance.entrance_s_m / edge.physical_length,
    );
    Some(Vector2::new(tangent.y, -tangent.x) * entrance.side as f32)
}

/// How far inside the kerb a drop-off car's kerb stop puts the car's centre (`PARK-34`): half a
/// car's width (1.8 m, the car row of the lot proof) and a little room.
pub(crate) const DROP_OFF_KERB_INSET_M: f32 = 1.0;

/// How far inside the kerb a freight truck's kerb stop puts the truck's centre (`PARK-36`): half
/// a truck's width (2.6 m, the truck row of the lot proof) and the same room as a car's.
pub(crate) const FREIGHT_KERB_INSET_M: f32 = 1.4;

/// The kerb stop at `entrance`'s door (`PARK-34`, `PARK-36`): the door's own entrance with its
/// door point moved to `inset` inside the door side's kerb, on the door's road connection
/// ([`DROP_OFF_KERB_INSET_M`] for a drop-off car, [`FREIGHT_KERB_INSET_M`] for a truck). A
/// vehicle's access path to it is then the door's: from the lane point (across the road from
/// the far lane of a two-sided frontage) to the stop, and back. `None` when the door's road is
/// gone. On a turning circle's rim (`ROAD-149`) the stop lies inside the rim's kerb towards the
/// door, beside its lot. O(edge points).
pub(crate) fn kerb_stop_entrance(
    entrance: &BuildingEntrance,
    graph: &RegionGraph,
    inset: f32,
) -> Option<BuildingEntrance> {
    if entrance.on_rim() {
        let edge = graph.get_edge(entrance.edge_idx).filter(|edge| !edge.deleted)?;
        // a place of a line back along the road (`kerb_queue_entrance`) is the same stop
        let t = (entrance.entrance_s_m / edge.physical_length.max(f32::MIN_POSITIVE)).round();
        let rim = RimEnd::at(graph, entrance.edge_idx, t)?;
        return Some(BuildingEntrance {
            door_pos: rim.inside_kerb(entrance.door_pos, inset),
            walk_m: 0.0,
            ..entrance.clone()
        });
    }
    let edge_pos = entrance_edge_pos(entrance, graph)?;
    let normal = entrance_edge_normal(entrance, graph)?;
    let kerb = graph.edge(entrance.edge_idx).frontage_half_width_m(entrance.side);
    // A vehicle's stop: no walker walks the door's paved way from it (`PARK-40`).
    Some(BuildingEntrance {
        door_pos: edge_pos + normal * (kerb - inset).max(0.0),
        walk_m: 0.0,
        ..entrance.clone()
    })
}

/// The spacing of the trucks waiting in a line at a kerb stop for a dock (`PARK-36`): a truck's
/// 8 m body and 1 m between bodies.
pub(crate) const KERB_QUEUE_SPACING_M: f32 = crate::config::TRUCK_BODY_LENGTH_M + 1.0;

/// The places of a line of vehicles waiting for a dock (`PARK-36`), one spacing for all of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LinePlaces {
    /// Metres between the points of two neighbours: a body of the longest class and 1 m.
    pub spacing: f32,
    /// How far that body reaches behind its point.
    pub rear: f32,
}

impl LinePlaces {
    /// The line for a rigid truck's docks.
    pub(crate) const TRUCK: Self = Self {
        spacing: KERB_QUEUE_SPACING_M,
        rear: crate::config::TRUCK_BODY_LENGTH_M * 0.5,
    };
    /// The line for a dock a truck and trailer may use (`PARK-49`): 26 m, whoever stands in it.
    pub(crate) const COMBINATION: Self = Self {
        spacing: crate::config::COMBINATION_BODY_LENGTH_M + 1.0,
        rear: crate::config::COMBINATION_BODY_LENGTH_M - crate::config::COMBINATION_LEAD_M,
    };

    /// The line's places by whether its dock, or a dock of its building, takes a truck and trailer.
    pub(crate) const fn of(combination: bool) -> Self {
        if combination { Self::COMBINATION } else { Self::TRUCK }
    }
}

/// Place `slot` of the line of trucks started together at `entrance`'s kerb stop, dispatched at
/// one moment from a building without a dock (`PARK-36`): the kerb stop moved `slot` spacings
/// ([`KERB_QUEUE_SPACING_M`]) back along the door side's kerb, against the near lane's travel. A
/// place would leave the road's edge: it stops half a body short of the edge's end, where every
/// further truck stands too. Slot 0 is the kerb stop. O(edge points).
pub(crate) fn kerb_queue_entrance(
    entrance: &BuildingEntrance,
    graph: &RegionGraph,
    slot: usize,
) -> Option<BuildingEntrance> {
    let edge = graph.get_edge(entrance.edge_idx)?;
    // The near lane runs along the edge for a door on its side -1 (`same_side_car_lane`).
    let back = if entrance.side == -1 { -1.0 } else { 1.0 };
    let half = crate::config::TRUCK_BODY_LENGTH_M * 0.5;
    let door = entrance.entrance_s_m;
    let s = door + back * slot as f32 * KERB_QUEUE_SPACING_M;
    let s = s.clamp(half.min(door), (edge.physical_length - half).max(door));
    kerb_stop_entrance(
        &BuildingEntrance {
            entrance_s_m: s,
            ..entrance.clone()
        },
        graph,
        FREIGHT_KERB_INSET_M,
    )
}

/// The lane distance, on a freight gate's near lane, of place `slot` of the line of trucks waiting
/// for a dock before the gate (`PARK-36`), for a gate whose lane point lies `gate_d` along that
/// lane: `slot + 1` spacings of `places` (for trucks 9 m, a body and 1 m) back from the lane point,
/// against the lane's travel. The gate's mouth keeps the first spacing: the first waiting truck's
/// centre stands 9 m short of the lane point, its front 5 m short (9 m less half its 8 m body), so
/// a gate up to 10 m wide stays clear and a truck turning in has room; a truck and trailer's front
/// stands 21 m short of its 16 m gate's lane point (`PARK-49`). Places stop a body's rear past the
/// lane's start, where the road leaves its junction: every further truck stands there too. O(1).
pub(crate) fn gate_line_d(gate_d: f32, slot: usize, places: LinePlaces) -> f32 {
    (gate_d - (slot + 1) as f32 * places.spacing).max(places.rear.min(gate_d))
}

/// The kerb stop beside `point`, a lane point of `entrance`'s road (`PARK-36`): the kerb stop of
/// `entrance` moved along its road to where `point` projects. A truck waiting for a dock stands
/// at the kerb beside its lane point in the line before the gate, and one sent to the line at a
/// kerb stop by a save from before the line moved there leaves its lane beside its place, so its
/// access path ends at it. O(edge points).
pub(crate) fn kerb_stop_beside(
    entrance: &BuildingEntrance,
    graph: &RegionGraph,
    point: Vector2,
) -> Option<BuildingEntrance> {
    let edge = graph.get_edge(entrance.edge_idx)?;
    let s = BuildingAllocator::project_point_to_polyline_s(&edge.physical_geometry, point);
    kerb_stop_entrance(
        &BuildingEntrance {
            entrance_s_m: s,
            ..entrance.clone()
        },
        graph,
        FREIGHT_KERB_INSET_M,
    )
}

/// Projects an entrance onto a lane and returns the lane distance in meters.
pub(in crate::simulation::economy::agents::tick) fn projected_lane_distance_for_entrance(
    entrance: &BuildingEntrance,
    lane_id: usize,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<f32> {
    let edge_pos = entrance_edge_pos(entrance, graph)?;
    let lane = transit_network.lane_system.lanes.get(lane_id)?;
    Some(BuildingAllocator::project_point_to_polyline_s(
        &lane.geometry,
        edge_pos,
    ))
}

/// Whether `entrance` has moved along lane `lane_id` since a trip planned to join or leave the
/// lane for it at `planned_d` (`BUILD-09`: its building changed level). The plan for one that
/// has not stands to the bit. O(points of the lane).
pub(in crate::simulation::economy::agents::tick) fn entrance_moved_along(
    entrance: &BuildingEntrance,
    lane_id: usize,
    planned_d: f32,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> bool {
    projected_lane_distance_for_entrance(entrance, lane_id, transit_network, graph)
        .is_some_and(|d| (d - planned_d).abs() > 0.05)
}

/// Returns the world-space access point on a lane or curb for a building entrance.
pub(in crate::simulation::economy::agents::tick) fn local_access_point(
    mode: u8,
    entrance: &BuildingEntrance,
    lane_id: usize,
    lane_d: f32,
    transit_network: &TransitNetwork,
) -> Option<Vector2> {
    if mode == MODE_WALK {
        Some(entrance.curb_pos)
    } else {
        let lane = transit_network.lane_system.lanes.get(lane_id)?;
        Some(BuildingAllocator::sample_pos_on_lane(lane, lane_d))
    }
}

pub(in crate::simulation::economy::agents::tick) fn same_side_car_lane(entrance: &BuildingEntrance) -> usize {
    if entrance.side == -1 {
        entrance.car_lane_fwd
    } else {
        entrance.car_lane_bkw
    }
}

pub(in crate::simulation::economy::agents::tick) fn opposite_side_car_lane(entrance: &BuildingEntrance) -> usize {
    if entrance.side == -1 {
        entrance.car_lane_bkw
    } else {
        entrance.car_lane_fwd
    }
}

pub(super) fn entrance_allows_lane(mode: u8, entrance: &BuildingEntrance, lane_id: usize) -> bool {
    if mode == MODE_CAR {
        lane_id == entrance.car_lane_fwd || lane_id == entrance.car_lane_bkw
    } else {
        lane_id == entrance.foot_lane_fwd || lane_id == entrance.foot_lane_bkw
    }
}

/// Returns a compact label for access-side debug logging.
pub(in crate::simulation::economy::agents::tick) fn local_access_side_label(
    mode: u8,
    entrance: &BuildingEntrance,
    lane_id: usize,
) -> &'static str {
    if mode != MODE_CAR {
        return "curb";
    }
    if lane_id == same_side_car_lane(entrance) {
        "same-side"
    } else if lane_id == opposite_side_car_lane(entrance) {
        "opposite-side"
    } else {
        "unknown-side"
    }
}

/// Whether `entrance` lies on the left of lane `lane_id`'s travel (`PARK-41`): its road side
/// (`1` left of the road's geometry, `-1` right) against the lane's direction along that road.
/// A same-side access lies on the right of its lane; the far lane across the road (`PARK-32`) or
/// a one-way road's lane by its left kerb has it on the left. False for a lane off the
/// entrance's road. O(1).
pub(in crate::simulation::economy::agents::tick) fn access_left_of_lane(
    entrance: &BuildingEntrance,
    lane_id: usize,
    network: &TransitNetwork,
) -> bool {
    network.lane_system.lanes.get(lane_id).is_some_and(|lane| {
        lane.edge_id == entrance.edge_idx
            && match entrance.side {
                1 => lane.is_fwd,
                -1 => !lane.is_fwd,
                _ => false,
            }
    })
}
