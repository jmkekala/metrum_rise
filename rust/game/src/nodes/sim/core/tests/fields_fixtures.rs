// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `fields` that other test modules use too.

use crate::assets::asset::{BuildingFieldData, PlacementMode};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::{register_test_asset, test_core};
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use crate::simulation::network::types::EdgeClass;
use crate::simulation::zoning::ZoneType;
use godot::prelude::{Vector2, Vector3};

pub(super) fn rectangle(x: f32, z: f32, width: f32, depth: f32) -> Vec<Vector2> {
    vec![
        Vector2::new(x, z),
        Vector2::new(x + width, z),
        Vector2::new(x + width, z + depth),
        Vector2::new(x, z + depth),
    ]
}

/// Shared occupied-world fixture for field lifecycle and city accounting regressions.
pub(in crate::nodes::sim::core) fn farm_fixture() -> (SimCore, usize, Vec<Vector2>) {
    farm_fixture_with(|_| {})
}

/// [`farm_fixture`] with `prepare` run on the world before the farm is placed.
pub(in crate::nodes::sim::core) fn farm_fixture_with(
    prepare: impl FnOnce(&mut SimCore),
) -> (SimCore, usize, Vec<Vector2>) {
    let mut core = test_core();
    core.transit_network.add_road(
        &mut core.region_graph,
        vec![
            Vector3::new(-500.0, 0.0, 0.0),
            Vector3::new(500.0, 0.0, 0.0),
        ],
        1,
        1,
        EdgeClass::Standard,
        core.config.zone_cell_m,
        &mut core.allocator,
    );
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let id = register_test_asset(&mut core.allocator, "field_test", ZoneType::Industrial);
    let mut manifest = core.allocator.registry.get(&id).unwrap().manifest.clone();
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.economy_profile = Some("grain_farm_basic".into());
    building.field = Some(BuildingFieldData {
        resource: "grain".into(),
        area_mode: "player_polygon".into(),
    });
    core.allocator
        .registry
        .register("test", manifest, String::new());
    prepare(&mut core);
    let farm = core
        .place_industry_building_internal(&id, 0.0, 8.0)
        .unwrap();
    let site = &core.allocator.building_sites[farm];
    let back = site
        .footprint_world
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max);
    (core, farm, rectangle(-8.0, back + 1.0, 400.0, 500.0))
}

/// Adds one mixed-age family and assigns its adults to the farm.
pub(in crate::nodes::sim::core) fn add_farm_household(core: &mut SimCore, farm: usize) -> usize {
    use crate::simulation::economy::agents::{age_group_can_work, household_member_age_group};
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = crate::simulation::economy::definitions::load_runtime_economy_tuning().unwrap();
    let household = core.households.admit_immigrant_household(
        &catalog,
        &tuning,
        farm,
        4,
        crate::simulation::economy::agents::household_age_composition(
            farm,
            core.households.households.len(),
            4,
        ),
    );
    core.allocator.claim_vacancy(farm);
    for member in 0..4 {
        let age = household_member_age_group(farm, household, member, 4);
        let agent = core
            .agents
            .spawn_housed_agent_with_age_group(farm, 0.0, 8.0, age);
        core.agents.assign_household_id(agent, household);
        if age_group_can_work(age) {
            core.agents.assign_work_building(agent, farm, 0);
            core.allocator.buildings[farm].worker_count += 1;
        }
    }
    household
}
