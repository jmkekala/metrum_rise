// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_gravel_level` that other test modules use too.

use crate::nodes::sim::core::{SimCore, pedestrian_lane_surface_height};
use crate::nodes::sim::render::lane_pose::sample_lane_pose;
use godot::prelude::{Vector2, Vector3};

// The worst difference between where a walker on lane `id` is drawn and the surface of the lane's
// own piece under it (under the end of a road's lane, the node's piece), every 5 cm, millimetres.
// Without the steps over a kerb: between the end of a crossing on the carriageway and the pavement
// beside it, where the walker's line is a ramp, and the 2 cm across a raised corner's face.
pub(super) fn walker_off_surface_mm(core: &SimCore, id: usize) -> f32 {
    let lane = &core.transit_network.lane_system.lanes[id];
    let roadbed = &core.transit_network.roadbed;
    let query = roadbed.lane_query(lane.edge_id, lane.node_id, false);
    let mut kerb_ends = Vec::new();
    if lane.edge_id == usize::MAX {
        roadbed.for_each_crossing(&core.region_graph, lane.node_id as u32, |_, kerbs| {
            kerb_ends.extend(kerbs.map(|kerb| (kerb.x.to_bits(), kerb.z.to_bits())));
        });
    }
    let at_kerb = |point: Vector3| kerb_ends.contains(&(point.x.to_bits(), point.z.to_bits()));
    let mut worst = 0.0_f32;
    let steps = (lane.length / 0.05) as usize;
    for step in 1..steps {
        let at = step as f32 * 0.05;
        let next = lane.cum_dist.partition_point(|&d| d < at).max(1);
        let (from, to) = (lane.geometry[next - 1], lane.geometry[next]);
        let steps = at_kerb(from) != at_kerb(to)
            || Vector2::new(from.x - to.x, from.z - to.z).length() < 0.03;
        if steps && (from.y - to.y).abs() > 0.05 {
            continue;
        }
        let (pos, _) = sample_lane_pose(lane, at).expect("a pose");
        let drawn = pedestrian_lane_surface_height(lane, pos.y);
        let surface = (query.height_at(pos.x, pos.z)).or_else(|| roadbed.height_at(pos.x, pos.z));
        if let Some(surface) = surface {
            worst = worst.max((drawn - surface).abs() * 1000.0);
        }
    }
    worst
}
