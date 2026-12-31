// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `drive_through` that other test modules use too.

use crate::simulation::buildings::allocator::{BuildingAllocator, FreightGate};
use crate::simulation::economy::agents::tests::freight_yards::{GATE_OFFSET, Yard};
use crate::simulation::parking::{Bay, DockRoute, DockWay};
use godot::prelude::Vector2;

// The exit gate's road connection: 16 m east of the arrival gate's.
pub(super) const EXIT_OFFSET: f32 = 16.0;

// [`publish_drive_through`] with the stop `depth` metres into the yard from the gate (more than
// 14): its way in holds `floor((depth - 4) / 9)` trucks waiting behind the bay (`PARK-36`), one
// for 20 m.
pub(super) fn publish_drive_through_deep(yard: &mut Yard, building: usize, depth: f32) -> DockWay {
    let k = yard.allocator.entrances[building].curb_pos.y;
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
        back_to: 0,
    };
    publish_ways(yard, building, &[way]);
    way
}

// Building `building`'s `count` docks side by side, 4 m apart from the gate's line westward, each
// left in reverse (`PARK-61`): the stop 30 m into the yard, back 14 m along the bay, and forward
// from there round a half circle of 13 chords to the exit gate. Returns their ways.
pub(super) fn publish_backing_out(yard: &mut Yard, building: usize, count: usize) -> Vec<DockWay> {
    let k = yard.allocator.entrances[building].curb_pos.y;
    let g = yard.allocator.buildings[building].center_x + GATE_OFFSET;
    let e = g + EXIT_OFFSET;
    let ways: Vec<_> = (0..count)
        .map(|bay| {
            let x = g - 4.0 * bay as f32;
            let radius = (e - x) * 0.5;
            let mut route_out = vec![[x, k + 30.0]];
            route_out.extend((0..=13).map(|c| {
                let (sin, cos) = (std::f32::consts::PI * c as f32 / 13.0).sin_cos();
                [x + radius * (1.0 - cos), k + 16.0 + radius * sin]
            }));
            route_out.extend([[e, k + 4.25], [e, k]]);
            DockWay {
                route_in: DockRoute::new(&[[g, k], [g, k + 4.25], [x, k + 21.75], [x, k + 30.0]]).unwrap(),
                route_out: DockRoute::new(&route_out).unwrap(),
                back_to: 1,
            }
        })
        .collect();
    publish_ways(yard, building, &ways);
    ways
}

// Docks of building `building` with the drives `ways`, in at the gate and out at the exit, with
// their access and the gate record.
fn publish_ways(yard: &mut Yard, building: usize, ways: &[DockWay]) {
    let handle = yard.allocator.building_handles.handle(building).to_bits();
    let entrance = yard.allocator.entrances[building].clone();
    let g = yard.allocator.buildings[building].center_x + GATE_OFFSET;
    let docks: Vec<_> = (0u32..)
        .zip(ways)
        .map(|(anchor, way)| {
            let path: [[f32; 2]; 4] = way.route_in.as_slice().try_into().unwrap();
            let bay = Bay {
                identity: [handle, u64::from(anchor)],
                position: [path[3][0], 0.0, path[3][1]],
                path,
                heading: 0.0,
                width: 3.5,
                length: 8.0,
            };
            (anchor, bay)
        })
        .collect();
    let ways: Vec<_> = (0u32..).zip(ways.iter().copied()).collect();
    yard.parking.replace_docks(handle, &docks, &ways, &[]);
    yard.parking
        .refresh_dock_access(handle, &yard.allocator, &yard.network, &yard.graph);
    let b = &yard.allocator.buildings[building];
    let access = |x: f32| {
        BuildingAllocator::parking_access_at(
            entrance.door_pos,
            Vector2::new(x, entrance.curb_pos.y),
            b.edge_idx,
            b.side,
            &yard.graph,
            &yard.network.lane_system,
        )
    };
    let gate = FreightGate {
        arrive: access(g),
        leave: access(g + EXIT_OFFSET),
        elsewhere: Vec::new(),
        combination: false,
    };
    yard.allocator.freight_gates.insert(handle, gate);
}
