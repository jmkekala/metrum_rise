// SPDX-License-Identifier: GPL-3.0-or-later

//! What a sensibly built scenario town has besides its zoned land, so that its families lack
//! nothing the player could give them (`CIV-03`, `docs/happiness.md`): a school, a churchyard
//! with its food aid and the bundled waste station; and a hospital (`CIV-04`) for the towns that
//! have one.

use super::school;
use crate::assets::asset::AssetManifest;
use crate::nodes::sim::core::state::SimCore;

const WASTE_STATION: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../godot/bootstrap/mods/upkeep/assets/building.government.jateasema/asset.toml"
));

// A church on a lot of 50 x 100 m with 270 graves behind it and a bay for its hearse. A grave is
// free again after 25 days, so it takes ten dead a day.
const CHURCHYARD: &str = r#"asset_id = "churchyard"
display_name = "Churchyard"

[building]
placement_mode = "explicit"
service_class = "cemetery"
economy_profile = "churchyard_basic"
lot_width_cells = 5
lot_depth_cells = 10
frontage_forward = [0, 0, 1]
worker_capacity = 5
household_capacity = 0
window_brightness = 0

[[building.grave_beds]]
min = [-18, -48]
max = [18, -18]
lines = "x"
rows = ["prop.grave.row"]

[[mesh_parts]]
name = "church"
position = [0, 0, 40]
scale = 1
[[mesh_parts.lods]]
file = "church.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, 42.1]
forward = [0, 0, 1]

[[anchors]]
type = "loading_bay"
position = [10, 0, 41]
forward = [-1, 0, 0]
width_m = 3
length_m = 8
vehicle_class = "freight"
"#;

const GRAVE_ROW: &str = r#"asset_id = "prop.grave.row"
display_name = "Row"

[prop]
category = "cemetery"
bounding_size_m = [5.83, 1.26, 0.74]
snap_mode = "free"
terrain_behavior = "conform_to_surface"

[prop.grave_row]
graves = 5
cell_m = [6.0, 2.5]
pivot_m = [0.0, -0.78]
variants = ["mixed_granite"]

[[lods]]
file = "row.glb"
distance_min_m = 0
"#;

#[cfg(test)]
pub(super) const HOSPITAL: &str = "hospitals:city";

/// Registers the hospital of 60 beds on the lot of the school.
#[cfg(test)]
pub(super) fn register_hospital(core: &mut SimCore) {
    let hospital = school("city", "healthcare", Some(("hospital_city", 60)));
    core.allocator.registry.register("hospitals", hospital, String::new());
    core.refresh_after_asset_registry();
}

/// Places a hospital beside the street nearest to (`x`, `z`). Panics on a refused placement.
#[cfg(test)]
pub(super) fn place_hospital(core: &mut SimCore, (x, z): (f32, f32)) {
    register_hospital(core);
    core.place_service_building_internal(HOSPITAL, x, z)
        .unwrap_or_else(|why| panic!("{HOSPITAL} at {x}, {z}: {why:?}"));
}

/// Registers the three services and places them beside the streets nearest to `at`: the school,
/// the churchyard, the waste station. Panics on a refused placement.
pub(super) fn place(core: &mut SimCore, at: [(f32, f32); 3]) {
    let parse = |toml: &str| -> AssetManifest { toml.parse().unwrap() };
    let mut church = parse(CHURCHYARD);
    church.mesh_parts[0].imported_bounds = Some([[-4.0, 0.0, -2.0], [4.0, 5.0, 2.0]]);
    let registry = &mut core.allocator.registry;
    for (pack, manifest) in [
        ("schools", school("town", "education", Some(("school_town", 15)))),
        ("graves", parse(GRAVE_ROW)),
        ("graves", church),
        ("upkeep", parse(WASTE_STATION)),
    ] {
        registry.register(pack, manifest, String::new());
    }
    core.refresh_after_asset_registry();
    let assets = ["schools:town", "graves:churchyard", "upkeep:building.government.jateasema"];
    for (asset, (x, z)) in assets.into_iter().zip(at) {
        core.place_service_building_internal(asset, x, z)
            .unwrap_or_else(|why| panic!("{asset} at {x}, {z}: {why:?}"));
    }
    assert_eq!(core.waste_stations().count(), 1);
    assert_eq!(core.households.graveyards.yards().iter().map(|yard| yard.graves()).sum::<u32>(), 270);
}
