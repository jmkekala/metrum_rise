// SPDX-License-Identifier: GPL-3.0-or-later

//! A corner asset's two streets (`ZONE-15` round C2): the main entrance opens onto the side street
//! with `street = "side"`; a Driveway on the side street's lot edge serves that street, its bays
//! reached from it; no kerb cut reaches into a junction, at placement, in the lot proof and in the
//! asset editor's lot check alike.


// A right-hand 2 x 2 corner asset, local -z its front and -x its side street: a car Driveway on
// the side edge at local z `drive_z`, one parking spot straight in from it, paving between them,
// and its main entrance on `door` ("front" or "side").
fn corner_drive(drive_z: f32, door: &str) -> String {
    let door = match door {
        "side" => "position = [-10, 0, 0]\nforward = [-1, 0, 0]\nstreet = \"side\"",
        _ => "position = [0, 0, -10]\nforward = [0, 0, -1]",
    };
    format!(
        r#"
asset_id = "building.residential.corner_drive"
display_name = "Corner Drive"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0, 0, -1]
level = 1
household_capacity = 1
flat_size_m2 = 100.0
corner_side = "right"

[[mesh_parts]]
name = "walls"
position = [0, 0, 0]
rotation_degrees = [0, 0, 0]
scale = 1

[[mesh_parts.lods]]
file = "building-type-b.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
{door}

[[anchors]]
type = "driveway"
name = "side"
position = [-10, 0, {drive_z}]
forward = [1, 0, 0]
width_m = 3
vehicle_class = "car"

[[anchors]]
type = "parking"
position = [-2, 0, {drive_z}]
forward = [1, 0, 0]
width_m = 2.5
length_m = 5

[[site_surfaces]]
material = "asphalt"
vertices = [[-10, -10], [4, -10], [4, 10], [-10, 10]]
"#
    )
}

// A side Driveway or a side-street door needs a corner asset, and only the main entrance names a
// street.
#[test]
fn side_street_anchors_need_a_corner_asset() {
    let refused = |toml: String, says: &str| {
        let manifest: crate::assets::AssetManifest = toml::from_str(&toml).unwrap();
        let error = manifest.validate().unwrap_err().to_string();
        assert!(error.contains(says), "{error}");
    };
    let ordinary = corner_drive(0.0, "front").replace("corner_side = \"right\"\n", "");
    refused(ordinary, "must lie on the road-facing frontage edge");
    let door = corner_drive(0.0, "side")
        .replace("corner_side = \"right\"\n", "")
        .replace(
            "position = [-10, 0, 0]\nforward = [1, 0, 0]",
            "position = [0, 0, -10]\nforward = [0, 0, 1]",
        );
    refused(door, "needs the building's corner_side");
    let driveway = corner_drive(0.0, "front").replace(
        "width_m = 3\nvehicle_class",
        "width_m = 3\nstreet = \"side\"\nvehicle_class",
    );
    refused(driveway, "only the main entrance carries");
}
