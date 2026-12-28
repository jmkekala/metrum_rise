// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `drive_through` that other test modules use too.

use crate::simulation::buildings::allocator::{BuildingAllocator, FreightGate};
use crate::simulation::economy::agents::tests::freight_yards::{
    GATE_OFFSET, Yard,
};
use crate::simulation::parking::{Bay, DockRoute, DockWay};
use godot::prelude::Vector2;

// The exit gate's road connection: 16 m east of the arrival gate's.
pub(super) const EXIT_OFFSET: f32 = 16.0;

// [`publish_drive_through`] with the stop `depth` metres into the yard from the gate (more than
// 14): its way in holds `floor((depth - 4) / 9)` trucks waiting behind the bay (`PARK-36`), one
// for 20 m.
pub(super) fn publish_drive_through_deep(yard: &mut Yard, building: usize, depth: f32) -> DockWay {
    let handle = yard.allocator.building_handles.handle(building).to_bits();
    let entrance = yard.allocator.entrances[building].clone();
    let k = entrance.curb_pos.y;
    let g = yard.allocator.buildings[building].center_x + GATE_OFFSET;
    let e = g + EXIT_OFFSET;
    let d = depth;
    let route_in = [[g, k], [g, k + 4.25], [g, k + 14.0], [g, k + d]];
    let route_out = [
        [g, k + d],
        [g, k + d + 8.0],
        [g + 4.0, k + d + 12.0],
        [g + 12.0, k + d + 12.0],
        [e, k + d + 8.0],
        [e, k + 4.25],
        [e, k],
    ];
    let way = DockWay {
        route_in: DockRoute::new(&route_in).unwrap(),
        route_out: DockRoute::new(&route_out).unwrap(),
    };
    let bay = Bay {
        identity: [handle, 0],
        position: [g, 0.0, k + d],
        path: route_in,
        heading: 0.0,
        width: 3.5,
        length: 8.0,
    };
    yard.parking.replace_docks(handle, &[(0, bay)], &[(0, way)], &[]);
    yard.parking
        .refresh_dock_access(handle, &yard.allocator, &yard.network, &yard.graph);
    let b = &yard.allocator.buildings[building];
    let access = |x: f32| {
        BuildingAllocator::parking_access_at(
            entrance.door_pos,
            Vector2::new(x, k),
            b.edge_idx,
            b.side,
            &yard.graph,
            &yard.network.lane_system,
        )
    };
    let gate = FreightGate {
        arrive: access(g),
        leave: access(e),
        elsewhere: Vec::new(),
        combination: false,
    };
    yard.allocator.freight_gates.insert(handle, gate);
    way
}
