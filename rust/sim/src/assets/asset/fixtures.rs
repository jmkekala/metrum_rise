// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `asset::tests` that other test modules use too.

pub(super) const BUILDING_TOML: &str = r#"
asset_id = "building.residential.lowrise_corner"
display_name = "Low-rise Corner Building"
tags = ["residential", "corner"]
asset_set = "lowrise_residential"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 3
lot_depth_cells = 3
household_capacity = 12
service_class = "standard"
economy_profile = "residential_basic"

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, 4.5]
forward = [0.0, 0.0, 1.0]

[[anchors]]
type = "parking"
position = [-2.5, 0.0, 1.0]
forward = [0.0, 0.0, 1.0]
width_m = 2.5
length_m = 5.0
vehicle_class = "car"

[[site_surfaces]]
material = "concrete"
name = "front_walk"
y_m = 0.01
vertices = [[-0.7, 1.0], [0.7, 1.0], [0.7, 7.0], [-0.7, 7.0]]

[[mesh_parts]]
name = "main"
position = [0.0, 0.0, 0.0]
rotation_degrees = [0.0, 0.0, 0.0]
scale = 1.0

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
distance_max_m = 150.0

[[mesh_parts.lods]]
file = "lod1.glb"
distance_min_m = 150.0
distance_max_m = 600.0
"#;

pub(super) const PROP_TOML: &str = r#"
asset_id = "prop.street.bench_01"
display_name = "Street Bench"
tags = ["street_furniture"]

[prop]
category = "street_furniture"
bounding_size_m = [1.5, 0.9, 0.6]
snap_mode = "edge"
terrain_behavior = "flat_ground"

[[lods]]
file = "bench.glb"
distance_min_m = 0.0
"#;
