// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `forest_areas` that other test modules use too.

use crate::assets::asset::{BuildingExtractorData, BuildingFieldData};
use crate::assets::asset::pile_bed::fixtures::register_landing;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::fields_fixtures::farm_fixture;
use crate::simulation::network::types::EdgeClass;
use crate::simulation::vegetation::{VegetationConfig, VegetationGenerator};
use godot::prelude::{Vector2, Vector3};

pub(super) fn rectangle(x: f32, z: f32, width: f32, depth: f32) -> Vec<Vector2> {
    let corner = Vector2::new(x, z);
    [(0.0, 0.0), (width, 0.0), (width, depth), (0.0, depth)]
        .map(|(x, z)| corner + Vector2::new(x, z))
        .to_vec()
}

pub(super) fn grow_forest(core: &mut SimCore, coverage: f32) {
    let config = VegetationConfig {
        coverage,
        ..VegetationConfig::default()
    };
    core.vegetation = VegetationGenerator::resolve(config, &core.config);
}

pub(super) fn lay_road(core: &mut SimCore, from: (f32, f32), to: (f32, f32), class: EdgeClass) {
    let points = [from, to].map(|(x, z)| Vector3::new(x, 0.0, z)).to_vec();
    let cell = core.config.zone_cell_m;
    core.transit_network.add_road(
        &mut core.region_graph,
        points,
        1,
        1,
        class,
        cell,
        &mut core.allocator,
    );
    core.transit_network.roadbed.compile_dirty(&core.region_graph);
}

// The farm's fixture under forest everywhere, its farm at x 0 and a landing at x -300 on the
// same street, which runs from x -500 to 500 at z 0; with the z just behind their lots.
pub(super) fn landing_fixture() -> (SimCore, usize, usize, f32) {
    let (mut core, farm, _) = farm_fixture();
    grow_forest(&mut core, 1.0);
    let farm_id = core.allocator.buildings[farm].asset_id.clone();
    let grain = core.allocator.registry.get(&farm_id).unwrap().manifest.clone();
    let mut landing = grain.clone();
    landing.asset_id = "landing_test".to_owned();
    let building = landing.building.as_mut().unwrap();
    building.economy_profile = Some("forestry_basic".into());
    building.field = Some(BuildingFieldData {
        resource: "logs".into(),
        area_mode: "player_polygon".into(),
    });
    let mut mine = grain;
    mine.asset_id = "mine_test".to_owned();
    let building = mine.building.as_mut().unwrap();
    building.economy_profile = Some("coal_mine_basic".into());
    building.field = None;
    building.extractor = Some(BuildingExtractorData {
        resource: "coal".into(),
        area_mode: "player_polygon".into(),
    });
    register_landing(&mut core.allocator.registry, "test", landing, 9);
    (core.allocator.registry).register("test", mine, String::new());
    let landing = core
        .place_industry_building_internal("test:landing_test", -300.0, 8.0)
        .unwrap();
    let lots = [farm, landing].map(|idx| core.allocator.building_sites[idx].lot_footprint_world);
    let back = lots.iter().flatten().map(|corner| corner.y).fold(f32::MIN, f32::max) + 1.0;
    (core, farm, landing, back)
}
