// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `simulation_node::tests` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::city_books::CityTreasury;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::water::WaterSystem;
use godot::prelude::*;

pub(super) fn test_snap_graph() -> crate::simulation::network::graph::RegionGraph {
    use crate::simulation::network::graph::Edge;
    use crate::simulation::network::types::{
        EdgeClass, NodeType, TransitFlags, TransitType, VehicleFrontageAccess,
    };

    let mut graph = crate::simulation::network::graph::RegionGraph::new();
    let start = graph.add_node(Vector3::ZERO, NodeType::Junction);
    let end = graph.add_node(Vector3::new(20.0, 0.0, 0.0), NodeType::Junction);
    graph.add_edge(Edge {
        sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
        parking: Default::default(),
        start_node: start,
        end_node: end,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 50.0,
        base_cost: 0.0,
        physical_length: 20.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: vec![Vector3::ZERO, Vector3::new(20.0, 0.0, 0.0)],
        physical_geometry: vec![Vector3::ZERO, Vector3::new(20.0, 0.0, 0.0)],
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        gravel: false,
        vehicle_frontage_access: VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });
    graph
}

pub(super) fn test_core_with_flat_terrain(height_m: f32) -> SimCore {
    let config = WorldConfig::default();
    let mut core = SimCore {
        heightmap: TerrainSystem::with_chunking(8, 8, 10.0, 4, height_m),
        treasury: CityTreasury::new(0.0),
        terrain_dirty: false,
        water_dirty: false,
        ..SimCore::new(config)
    };
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    core
}

// A flat, empty 2.56 km world shared by the vegetation generator and edit regressions.
pub(super) fn vegetation_test_core(
    config: crate::simulation::vegetation::VegetationConfig,
) -> SimCore {
    let mut core = test_core_with_flat_terrain(400.0);
    // 2,560 m at 8 m with 512 m patches (A2's aligned grid; it was 10 m with 640 m patches).
    core.config = WorldConfig::new(2560.0, 2560.0, 40.0, 10.0).with_base_elevation(400.0);
    core.heightmap = TerrainSystem::from_world_config(&core.config);
    core.watermap = WaterSystem::from_world_config(&core.config);
    core.vegetation =
        crate::simulation::vegetation::VegetationGenerator::resolve(config, &core.config);
    core
}
