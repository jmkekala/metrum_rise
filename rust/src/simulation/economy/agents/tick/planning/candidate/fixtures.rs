// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `candidate::tests` that other test modules use too.

use crate::simulation::network::graph::Edge;
use crate::simulation::network::types::{EdgeClass, TransitFlags, TransitType};
use godot::prelude::Vector3;

pub(super) fn test_edge(start_node: u32, end_node: u32, start_x: f32, end_x: f32) -> Edge {
    Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node,
        end_node,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 14.0,
        base_cost: 1.0,
        physical_length: (end_x - start_x).abs(),
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![
            Vector3::new(start_x, 0.0, 0.0),
            Vector3::new(end_x, 0.0, 0.0),
        ],
        physical_geometry: vec![
            Vector3::new(start_x, 0.0, 0.0),
            Vector3::new(end_x, 0.0, 0.0),
        ],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access:
            crate::simulation::network::types::VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    }
}
