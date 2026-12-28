// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `pull_over` that other test modules use too.

use crate::assets::AssetManifest;
use crate::assets::asset::PullOver;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{add_road, blank_world, plane};
use crate::nodes::sim::render::vehicle_catalogue::VehicleCatalogue;
use crate::simulation::network::road_types::RoadAttributes;
use godot::prelude::Vector2;

const STRIP: PullOver = PullOver { min: [-23.5, 6.5], max: [35.0, 10.0] };

const LANDING: &str = r#"
asset_id = "building.industrial.LOT"
display_name = "Landing"
[building]
placement_mode = "explicit"
service_class = "police"
lot_width_cells = 7
lot_depth_cells = 2
frontage_forward = [0, 0, 1]
[[mesh_parts]]
name = "hut"
position = [-28, 0, -3]
[[mesh_parts.lods]]
file = "hut.glb"
distance_min_m = 0
[[anchors]]
type = "entrance"
name = "main"
position = [-28, 0, 0]
forward = [0, 0, 1]
"#;

// A landing with a strip on side `side` (1 or -1 along z) of a road along x that climbs `climb`,
// on gravel or not, and at its east end a second lot without one, on the same side.
pub(super) fn landing(gravel: bool, side: f32, climb: f32) -> SimCore {
    let mut core = blank_world(|c| plane(c, Vector2::new(climb, 0.0)));
    let ends = [Vector2::new(-250.0, 0.0), Vector2::new(250.0, 0.0)];
    add_road(&mut core, &ends, RoadAttributes::DEFAULT.on_gravel(gravel)).unwrap();
    for (name, strip, x) in [("landing", Some(STRIP), -20.0), ("mill", None, 170.0)] {
        let toml = LANDING.replace("LOT", name);
        let mut manifest = AssetManifest::from_str(&toml).unwrap_or_else(|e| panic!("{e}: {toml}"));
        // Set past the manifest's check, which wants a pile bed and with it a forestry business.
        manifest.building.as_mut().unwrap().pull_over = strip;
        manifest.mesh_parts[0].imported_bounds = Some([[-2.0, 0.0, -2.0], [2.0, 3.0, 2.0]]);
        let id = manifest.qualified_id("test");
        core.allocator.registry.register("test", manifest, String::new());
        core.place_service_building_internal(&id, x, side * 20.0)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    }
    core.publish_pending_building_site_changes();
    core.publish_road_tool_view();
    core.time.speed_multiplier = 1.0;
    let mut vehicles = crate::assets::AssetRegistry::new();
    for asset in crate::assets::authoring::model_draft::vehicle::fixtures::timber_assets() {
        vehicles.register("vehicles", asset, String::new());
    }
    core.vehicle_catalogue = VehicleCatalogue::from_registry(&vehicles);
    core
}
