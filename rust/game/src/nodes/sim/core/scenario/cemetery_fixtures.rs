// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `cemetery_cases` that other test modules use too.

use crate::assets::asset::AssetManifest;
use crate::assets::asset::grave_row::fixtures::row_toml;
use crate::nodes::sim::core::scenario::{GrowthScenario, commit_road};
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::agents::VEHICLE_HEARSE;
use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};

pub(super) const CHURCHYARD: &str = "graves:churchyard";

// Where the town's two churchyards stand: on the trunk west of the homes, and on a street of
// their own north-east of them.
pub(super) const YARDS_AT: [(f32, f32); 2] = [(-450.0, 8.0), (208.0, 550.0)];

// A churchyard of one line of three grave rows on a 30 x 30 m lot, or without its bed.
pub(super) fn churchyard(bed: bool) -> AssetManifest {
    // A cemetery is placed only with a freight bay (`ECON-74`); [`cemetery`] states its own two.
    let toml = churchyard_toml(bed)
        + "\n[[anchors]]\ntype = \"loading_bay\"\nposition = [10, 0, 6]\nforward = [-1, 0, 0]\n\
           width_m = 3\nlength_m = 8\nvehicle_class = \"freight\"\n";
    let mut manifest: AssetManifest = toml.parse().unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    manifest
}

fn churchyard_toml(bed: bool) -> String {
    let bed = if bed {
        r#"
[[building.grave_beds]]
min = [-9.5, -12]
max = [9.5, -8]
lines = "x"
rows = ["prop.grave.hautarivi_1"]
"#
    } else {
        ""
    };
    format!(
        r#"asset_id = "churchyard"
display_name = "Churchyard"

[building]
placement_mode = "explicit"
service_class = "cemetery"
economy_profile = "churchyard_test"
lot_width_cells = 3
lot_depth_cells = 3
frontage_forward = [0, 0, 1]
worker_capacity = 5
household_capacity = 0
window_brightness = 0
{bed}
[[mesh_parts]]
name = "chapel"
position = [0, 0, 5]
scale = 1
[[mesh_parts.lods]]
file = "chapel.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, 7.1]
forward = [0, 0, 1]
"#
    )
}

// The churchyard on a paved 40 x 40 m lot with two stands for hearses behind each other, across
// the yard between a gate in and a gate out: each drives in, stands and leaves forwards.
pub(super) fn cemetery() -> AssetManifest {
    use crate::simulation::parking::validation::{ProofClass, arc_waypoints};
    use godot::prelude::Vector2;
    let limit = ProofClass::Freight.proof().bend_limit_deg;
    // A left quarter turn on 7 m from `start`, `start` included.
    let turn = |start: Vector2, heading: Vector2| -> Vec<[f32; 2]> {
        std::iter::once(start)
            .chain(arc_waypoints(start, heading, 7.0, 90.0, true, limit).unwrap())
            .map(|p| [p.x, p.y].map(|v| (v * 10_000.0).round() / 10_000.0))
            .collect()
    };
    // The chapel stands at the street between the gates, the graves behind the stands.
    let mut toml = churchyard_toml(true)
        .replace("\"churchyard\"", "\"cemetery\"")
        .replace("_cells = 3", "_cells = 4")
        .replace("position = [0, 0, 5]", "position = [0, 0, 14]")
        .replace("position = [0, 0, 7.1]", "position = [0, 0, 16.1]");
    for (name, x) in [("hearse_in", 14.0), ("hearse_out", -14.0)] {
        toml += &format!(
            "\n[[anchors]]\ntype = \"driveway\"\nname = \"{name}\"\nposition = [{x:.1}, 0.0, 20.0]\n\
             forward = [0.0, 0.0, -1.0]\nwidth_m = 6.0\nvehicle_class = \"freight\"\n"
        );
    }
    for (name, z) in [("stand_1", 2.0), ("stand_2", -2.5)] {
        let route_in = turn(Vector2::new(14.0, z + 7.0), Vector2::new(0.0, -1.0));
        let route_out = turn(Vector2::new(-7.0, z), Vector2::new(-1.0, 0.0));
        toml += &format!(
            "\n[[anchors]]\ntype = \"loading_bay\"\nname = \"{name}\"\nposition = [0.0, 0.0, {z:.1}]\n\
             forward = [-1.0, 0.0, 0.0]\nwidth_m = 3.5\nlength_m = 8.0\nvehicle_class = \"freight\"\n\
             exit = \"hearse_out\"\nroute_in = {route_in:?}\nroute_out = {route_out:?}\n"
        );
    }
    toml += "\n[[site_surfaces]]\nmaterial = \"asphalt\"\n\
             vertices = [[-20.0, -7.0], [20.0, -7.0], [20.0, 20.0], [-20.0, 20.0]]\n";
    let mut manifest: AssetManifest = toml.parse().unwrap();
    manifest.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    manifest
}

pub(super) fn register(core: &mut SimCore, bed: bool) {
    let registry = &mut core.allocator.registry;
    registry.register("graves", cemetery(), String::new());
    registry.register("graves", row_toml(1).parse().unwrap(), String::new());
    registry.register("graves", churchyard(bed), String::new());
    core.refresh_after_asset_registry();
}

// The starter town whose registry holds the churchyard.
pub(super) fn town() -> GrowthScenario {
    town_on(TestEconomy::Churchyard)
}

pub(super) fn town_on(economy: TestEconomy) -> GrowthScenario {
    stand_on_test_economy(economy);
    let mut town = GrowthScenario::starter_town();
    register(&mut town.core, true);
    town
}

pub(super) fn with_yards(mut town: GrowthScenario, asset: &str) -> GrowthScenario {
    commit_road(&mut town.core, (200.0, 400.0), (200.0, 700.0));
    for (x, z) in YARDS_AT {
        town.core.place_service_building_internal(asset, x, z).unwrap();
    }
    assert_eq!(graves(&town.core), [(0, 0, 15), (1, 0, 15)]);
    town
}

// Each yard's building, graves taken and graves.
pub(super) fn graves(core: &SimCore) -> Vec<(usize, u32, u32)> {
    (core.households.graveyards.yards().iter())
        .map(|yard| (yard.building, yard.used(), yard.graves()))
        .collect()
}

// Registers a churchyard that hands out food aid.
pub(super) fn register_church(core: &mut SimCore) {
    register_yard(core, churchyard(true));
}

// Registers `yard` as the churchyard that hands out food aid.
pub(super) fn register_yard(core: &mut SimCore, mut yard: AssetManifest) {
    yard.building.as_mut().unwrap().economy_profile = Some("churchyard_basic".to_owned());
    let registry = &mut core.allocator.registry;
    registry.register("graves", row_toml(1).parse().unwrap(), String::new());
    registry.register("graves", yard, String::new());
    core.refresh_after_asset_registry();
}

pub(super) fn hearses(core: &SimCore) -> Vec<usize> {
    (0..core.agents.len()).filter(|&i| core.agents.vehicle_type[i] == VEHICLE_HEARSE).collect()
}
