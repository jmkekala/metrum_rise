// SPDX-License-Identifier: GPL-3.0-or-later

//! Asset manifest parsing and validation regression tests.

use super::*;

// ── Building ────────────────────────────────────────────────────────────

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

#[test]
fn window_brightness_rejects_nonfinite_and_defaults_for_existing_assets() {
    let manifest = AssetManifest::from_str(BUILDING_TOML).unwrap();
    assert_eq!(manifest.building.unwrap().window_brightness, 3.0);
    for value in ["nan", "inf", "-inf", "-1", "11"] {
        let source = BUILDING_TOML.replace(
            "[building]",
            &format!("[building]\nwindow_brightness = {value}"),
        );
        assert!(AssetManifest::from_str(&source).is_err(), "{value}");
    }
}

#[test]
fn building_manifest_round_trip() {
    let m = AssetManifest::from_str(BUILDING_TOML).expect("parse failed");
    assert_eq!(m.asset_id, "building.residential.lowrise_corner");
    assert_eq!(m.display_name, "Low-rise Corner Building");
    assert_eq!(m.class().unwrap(), AssetClass::Building);
    let b = m.building.as_ref().unwrap();
    assert_eq!(b.zone_type, Some(ZoneClass::Residential));
    assert_eq!(b.placement_mode, PlacementMode::ZonedPrivate);
    assert_eq!(b.lot_width_cells, 3);
    assert_eq!(b.lot_depth_cells, 3);
    assert_eq!(b.household_capacity, Some(12));
    assert_eq!(b.economy_profile.as_deref(), Some("residential_basic"));
    assert_eq!(m.lods.len(), 0);
    assert_eq!(m.mesh_parts.len(), 1);
    assert_eq!(m.mesh_parts[0].name, "main");
    assert_eq!(m.mesh_parts[0].lods.len(), 2);
    assert_eq!(m.anchors.len(), 2);
    assert_eq!(m.anchors[0].anchor_type, AnchorType::Entrance);
    assert_eq!(m.anchors[0].position, [0.0, 0.0, 4.5]);
    assert_eq!(m.anchors[1].anchor_type, AnchorType::Parking);
    assert_eq!(m.anchors[1].name, "");
    assert_eq!(m.anchors[1].width_m, Some(2.5));
    assert_eq!(m.anchors[1].length_m, Some(5.0));
    assert_eq!(m.anchors[1].vehicle_class.as_deref(), Some("car"));
    assert_eq!(m.site_surfaces.len(), 1);
    assert_eq!(m.site_surfaces[0].material, SiteSurfaceMaterial::Concrete);
    assert_eq!(m.site_surfaces[0].name, "front_walk");
    assert_eq!(m.site_surfaces[0].vertices.len(), 4);
}

#[test]
fn building_frontage_forward_defaults_to_main_entrance_forward() {
    let m = BUILDING_TOML
        .parse::<AssetManifest>()
        .expect("parse failed");
    assert_eq!(m.building_frontage_forward(), [0.0, 0.0, 1.0]);
}

#[test]
fn building_frontage_forward_defaults_to_legacy_driveway_when_present() {
    let toml = r#"
asset_id = "building.industrial.legacy_driveway"
display_name = "Legacy Driveway"
[building]
placement_mode = "zoned_private"
zone_type = "industrial"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
worker_capacity = 4

[[anchors]]
type = "entrance"
name = "main"
position = [2.0, 0.0, 3.0]
forward = [-1.0, 0.0, 0.0]

[[anchors]]
type = "driveway"
position = [0.0, 0.0, -10.0]
forward = [0.0, 0.0, 1.0]
width_m = 3.0

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#;
    let m = toml.parse::<AssetManifest>().expect("parse failed");
    assert_eq!(m.building_frontage_forward(), [0.0, 0.0, -1.0]);
}

#[test]
fn building_frontage_forward_can_differ_from_entrance_forward() {
    let toml = BUILDING_TOML
        .replace(
            "lot_depth_cells = 3",
            "lot_depth_cells = 3\nfrontage_forward = [1.0, 0.0, 0.0]",
        )
        .replace(
            "name = \"main\"\nposition = [0.0, 0.0, 4.5]\nforward = [0.0, 0.0, 1.0]",
            "name = \"main\"\nposition = [0.0, 0.0, 4.5]\nforward = [0.0, 0.0, -1.0]",
        );
    let m = toml.parse::<AssetManifest>().expect("parse failed");
    assert_eq!(m.building_frontage_forward(), [1.0, 0.0, 0.0]);
    assert_eq!(m.anchors[0].forward, [0.0, 0.0, -1.0]);
}

#[test]
fn building_rejects_top_level_lods() {
    let toml = r#"
asset_id = "building.residential.bad"
display_name = "Bad"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
household_capacity = 1

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, 2.0]
forward = [0.0, 0.0, 1.0]

[[lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#;
    assert!(toml.parse::<AssetManifest>().is_err());
}

#[test]
fn building_rejects_unknown_top_level_manifest_field() {
    let toml = BUILDING_TOML.replace(
        "display_name = \"Low-rise Corner Building\"",
        "display_name = \"Low-rise Corner Building\"\nlegacy_field = true",
    );
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("unknown field"),
        "expected unknown-field parse error, got: {err}"
    );
}

// `car_routes`, `PARK-24`'s straight-path pin, was removed with `PARK-43`: a manifest still
// naming it is refused as any unknown key is, and the scanner skips it with that warning.
#[test]
fn building_refuses_the_removed_car_routes_key() {
    let toml = BUILDING_TOML.replace(
        "economy_profile = \"residential_basic\"",
        "economy_profile = \"residential_basic\"\ncar_routes = \"direct\"",
    );
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("unknown field `car_routes`"),
        "{err}"
    );
}

#[test]
fn building_rejects_unknown_anchor_field() {
    let toml = BUILDING_TOML.replace(
        "vehicle_class = \"car\"",
        "vehicle_class = \"car\"\npurpose = \"resident\"",
    );
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("unknown field"),
        "expected unknown-field parse error, got: {err}"
    );
}

// An anchor's `street`, retired with the corner lot's side street (`PARCEL-12` round ZA1b), still
// parses on any anchor, `"side"` without a `corner_side` included, and changes nothing: the
// anchors and the walk plan read as the same manifest's without the key.
#[test]
fn an_old_manifests_anchor_street_loads_and_is_read_by_nothing() {
    let plain = AssetManifest::from_str(BUILDING_TOML).unwrap();
    let toml = BUILDING_TOML
        .replacen("name = \"main\"\n", "name = \"main\"\nstreet = \"side\"\n", 1)
        .replace("vehicle_class = \"car\"", "vehicle_class = \"car\"\nstreet = \"front\"");
    let old = AssetManifest::from_str(&toml).expect("an old manifest's anchor street loads");
    let streets: Vec<_> = old.anchors.iter().map(|a| a.street).collect();
    assert_eq!(streets, [Some(AnchorStreet::Side), Some(AnchorStreet::Front)]);
    let read = |m: &AssetManifest| {
        let anchors: Vec<_> = (m.anchors.iter())
            .map(|a| format!("{:?}", Anchor { street: None, ..a.clone() }))
            .collect();
        (anchors, format!("{:?}", crate::simulation::buildings::walk_plan::asset_ways(m)))
    };
    assert_eq!(read(&old), read(&plain));
}

// The building's retired keys (`PARCEL-12`): `min_zone_*` and `corner_side` are parsed and read by
// no check, so a zero minimum and a corner side on an explicit building load, as any value does.
#[test]
fn a_buildings_retired_keys_are_checked_by_nothing() {
    let base = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    let mut zoned = base.clone();
    let building = zoned.building.as_mut().unwrap();
    building.min_zone_width_cells = Some(0);
    building.min_zone_depth_cells = Some(0);
    building.corner_side = Some(crate::assets::CornerSide::Left);
    zoned.validate().expect("a zoned building with the retired keys loads");

    let mut explicit = base;
    let building = explicit.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.zone_type = None;
    building.density = None;
    explicit.validate().expect("the explicit building loads without the key");
    explicit.building.as_mut().unwrap().corner_side = Some(crate::assets::CornerSide::Right);
    explicit.validate().expect("and with it");
}

// `PARCEL-82`: industry has one land use, at low density; an industrial asset declaring medium or
// high is refused, a commercial one is not.
#[test]
fn an_industrial_building_must_be_low_density() {
    let industrial = BUILDING_TOML
        .replace("zone_type = \"residential\"", "zone_type = \"industrial\"")
        .replace("household_capacity = 12", "worker_capacity = 12")
        .replace("economy_profile = \"residential_basic\"\n", "");
    industrial.parse::<AssetManifest>().expect("industrial low loads");
    for density in ["medium", "high"] {
        let err = (industrial.replace("density = \"low\"", &format!("density = \"{density}\"")))
            .parse::<AssetManifest>()
            .unwrap_err();
        assert!(err.to_string().contains("must use density \"low\""), "{err}");
        let commercial =
            industrial.replace("zone_type = \"industrial\"", "zone_type = \"commercial\"");
        (commercial.replace("density = \"low\"", &format!("density = \"{density}\"")))
            .parse::<AssetManifest>()
            .expect("commercial keeps its densities");
    }
}

#[test]
fn building_rejects_unknown_site_surface_field() {
    let toml = BUILDING_TOML.replace("y_m = 0.01", "y_m = 0.01\nwidth_m = 1.4");
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("unknown field"),
        "expected unknown-field parse error, got: {err}"
    );
}

#[test]
fn building_qualified_id() {
    let m = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    assert_eq!(
        m.qualified_id("kenney-city-pack"),
        "kenney-city-pack:building.residential.lowrise_corner"
    );
}

#[test]
fn building_rejects_zero_lot_cells() {
    let base = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    for (width, depth) in [(0, 3), (3, 0)] {
        let mut manifest = base.clone();
        let building = manifest.building.as_mut().unwrap();
        building.lot_width_cells = width;
        building.lot_depth_cells = depth;
        let error = manifest.validate().unwrap_err();
        assert!(
            error
                .to_string()
                .contains("lot_width_cells and lot_depth_cells"),
            "wrong validation: {error}"
        );
    }
}

#[test]
fn building_requires_exactly_one_main_entrance() {
    let base = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    for main_count in [0, 2] {
        let mut manifest = base.clone();
        let main = manifest.anchors.remove(0);
        manifest
            .anchors
            .extend(std::iter::repeat_n(main, main_count));
        let error = manifest.validate().unwrap_err();
        assert!(
            error.to_string().contains("require exactly one"),
            "wrong validation: {error}"
        );
    }
}

#[test]
fn building_takes_a_dwellings_entrance_but_not_on_a_single_dwelling() {
    // `PARCEL-13` round P13f: a building of several dwellings states one entrance a dwelling
    // (this one holds 12 households); a building of one dwelling states the main one alone.
    let mut manifest = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    let mut secondary = manifest.anchors[0].clone();
    secondary.name = "rear".to_owned();
    manifest.anchors.push(secondary);
    manifest.validate().unwrap();
    manifest.building.as_mut().unwrap().household_capacity = Some(1);
    let error = manifest.validate().unwrap_err();
    assert!(
        error.to_string().contains("unless it holds several dwellings"),
        "wrong validation: {error}"
    );
}

#[test]
fn building_rejects_anchor_outside_lot() {
    let toml = BUILDING_TOML.replace("position = [-2.5, 0.0, 1.0]", "position = [16.0, 0.0, 1.0]");
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("outside the building lot bounds"),
        "expected outside-lot validation error, got: {err}"
    );
}

#[test]
fn building_rejects_site_anchor_footprint_outside_lot() {
    let toml = BUILDING_TOML.replace(
        "position = [-2.5, 0.0, 1.0]",
        "position = [-2.5, 0.0, 12.0]",
    );
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("site footprint"),
        "expected footprint validation error, got: {err}"
    );
}

#[test]
fn building_rejects_site_surface_vertex_outside_lot() {
    let toml = BUILDING_TOML.replace(
        "vertices = [[-0.7, 1.0], [0.7, 1.0], [0.7, 7.0], [-0.7, 7.0]]",
        "vertices = [[-0.7, 1.0], [16.0, 1.0], [0.7, 7.0], [-0.7, 7.0]]",
    );
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("crosses the building lot bounds"),
        "expected site-surface bounds validation error, got: {err}"
    );
}

// `BUILD-05`: a setback surface reaches the lot's front line (within 0.25 m), so its ramp starts
// at the road.
#[test]
fn building_setback_surface_reaches_the_front_line() {
    let walk = concat!(
        "name = \"front_walk\"\ny_m = 0.01\n",
        "vertices = [[-0.7, 1.0], [0.7, 1.0], [0.7, 7.0], [-0.7, 7.0]]"
    );
    assert!(BUILDING_TOML.contains(walk));
    let short = BUILDING_TOML.replace(walk, &walk.replace("y_m = 0.01", "setback = true"));
    let err = short.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("must reach the lot's front line"),
        "expected the setback reach error, got: {err}"
    );
    let reaching = short.replace("[0.7, 7.0], [-0.7, 7.0]", "[0.7, 14.8], [-0.7, 14.8]");
    let manifest = reaching.parse::<AssetManifest>().unwrap();
    assert!(manifest.site_surfaces[0].setback);
    assert!(!BUILDING_TOML.parse::<AssetManifest>().unwrap().site_surfaces[0].setback);
}

// `BUILD-05` round L2: a setback surface reaches at least 3 m behind the lot's front line; a
// shorter one lies on the front strip's ramp and is refused, in the editor and at pack load.
#[test]
fn building_setback_surface_reaches_three_metres_behind_the_front_line() {
    let walk = "vertices = [[-0.7, 1.0], [0.7, 1.0], [0.7, 7.0], [-0.7, 7.0]]";
    let marked = BUILDING_TOML.replace("name = \"front_walk\"\ny_m = 0.01", "name = \"front_walk\"\nsetback = true");
    let lot_line = |behind: f32| {
        let z = 15.0 - behind;
        marked.replace(walk, &format!("vertices = [[-0.7, {z}], [0.7, {z}], [0.7, 15.0], [-0.7, 15.0]]"))
    };
    let err = lot_line(2.9).parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("reaches only 2.90 m behind the lot's front line"),
        "expected the 3 m minimum error, got: {err}"
    );
    assert!(lot_line(3.0).parse::<AssetManifest>().unwrap().site_surfaces[0].setback);
}

#[test]
fn building_rejects_site_surface_self_intersection() {
    let toml = BUILDING_TOML.replace(
        "vertices = [[-0.7, 1.0], [0.7, 1.0], [0.7, 7.0], [-0.7, 7.0]]",
        "vertices = [[-2.0, 0.0], [2.0, 0.0], [-2.0, 2.0], [2.0, 2.0], [2.0, 4.0], [-2.0, 4.0]]",
    );
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("polygon self-intersects"),
        "expected site-surface self-intersection validation error, got: {err}"
    );
}

#[test]
fn building_accepts_driveway_on_frontage_edge() {
    let toml = r#"
asset_id = "building.residential.good"
display_name = "Good"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0.0, 0.0, -1.0]
household_capacity = 1

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, -10.0]
forward = [0.0, 0.0, -1.0]

[[anchors]]
type = "driveway"
position = [0.0, 0.0, -10.0]
forward = [0.0, 0.0, 1.0]
width_m = 3.0

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#;
    toml.parse::<AssetManifest>().unwrap();
}

#[test]
fn building_accepts_driveway_with_legacy_edge_drift() {
    let toml = r#"
asset_id = "building.residential.good"
display_name = "Good"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
household_capacity = 1

[[anchors]]
type = "entrance"
name = "main"
position = [4.0, 0.0, -2.7]
forward = [0.0, 0.0, -1.0]

[[anchors]]
type = "driveway"
position = [0.76, 0.0, -9.97]
forward = [0.0, 0.0, 1.0]
width_m = 3.0

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#;
    toml.parse::<AssetManifest>().unwrap();
}

#[test]
fn building_rejects_driveway_away_from_frontage_edge() {
    let toml = r#"
asset_id = "building.residential.bad"
display_name = "Bad"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0.0, 0.0, -1.0]
household_capacity = 1

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, -10.0]
forward = [0.0, 0.0, -1.0]

[[anchors]]
type = "driveway"
position = [0.0, 0.0, 0.0]
forward = [0.0, 0.0, 1.0]
width_m = 3.0

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#;
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("frontage edge"),
        "expected driveway frontage-edge validation error, got: {err}"
    );
}

#[test]
fn building_rejects_driveway_forward_away_from_lot() {
    let toml = r#"
asset_id = "building.residential.bad"
display_name = "Bad"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0.0, 0.0, -1.0]
household_capacity = 1

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, -10.0]
forward = [0.0, 0.0, -1.0]

[[anchors]]
type = "driveway"
position = [0.0, 0.0, -10.0]
forward = [0.0, 0.0, -1.0]
width_m = 3.0

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#;
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("point inward"),
        "expected driveway inward-direction validation error, got: {err}"
    );
}

#[test]
fn building_rejects_driveway_with_diagonal_frontage() {
    let toml = r#"
asset_id = "building.residential.bad"
display_name = "Bad"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0.70710677, 0.0, 0.70710677]
household_capacity = 1

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, 10.0]
forward = [0.0, 0.0, 1.0]

[[anchors]]
type = "driveway"
position = [0.0, 0.0, 10.0]
forward = [0.0, 0.0, -1.0]
width_m = 3.0

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#;
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("cardinal"),
        "expected driveway cardinal-frontage validation error, got: {err}"
    );
}

#[test]
fn building_rejects_driveway_footprint_outside_lot() {
    let toml = r#"
asset_id = "building.residential.bad"
display_name = "Bad"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 2
lot_depth_cells = 2
household_capacity = 1

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, -10.0]
forward = [0.0, 0.0, -1.0]

[[anchors]]
type = "driveway"
position = [0.0, 0.0, -10.0]
forward = [0.0, 0.0, 1.0]
width_m = 25.0

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#;
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("site footprint"),
        "expected driveway footprint validation error, got: {err}"
    );
}

#[test]
fn building_rejects_zero_anchor_forward() {
    let toml = BUILDING_TOML.replace("forward = [0.0, 0.0, 1.0]", "forward = [0.0, 0.0, 0.0]");
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("must be a non-zero unit vector"),
        "expected forward-vector validation error, got: {err}"
    );
}

#[test]
fn building_rejects_non_unit_anchor_forward() {
    let toml = BUILDING_TOML.replace("forward = [0.0, 0.0, 1.0]", "forward = [0.0, 0.0, 2.0]");
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("must be a non-zero unit vector"),
        "expected forward-vector validation error, got: {err}"
    );
}

#[test]
fn building_rejects_invalid_anchor_vehicle_class() {
    let toml = BUILDING_TOML.replace("vehicle_class = \"car\"", "vehicle_class = \"hovercraft\"");
    let err = toml.parse::<AssetManifest>().unwrap_err();
    assert!(
        err.to_string().contains("invalid vehicle_class"),
        "expected vehicle-class validation error, got: {err}"
    );
}

// `PARK-49`: the class of a truck and trailer's dock, and of nothing else.
#[test]
fn only_a_loading_bay_takes_the_combination_class() {
    let with = |kind: &str| {
        format!(
            "{BUILDING_TOML}\n[[anchors]]\ntype = \"{kind}\"\nname = \"lane\"\nposition = [-3.0, 0.0, 4.0]\nforward = [0.0, 0.0, -1.0]\nwidth_m = 3.5\nlength_m = 10.0\nvehicle_class = \"combination\"\n"
        )
        .parse::<AssetManifest>()
    };
    with("loading_bay").unwrap();
    for kind in ["driveway", "parking"] {
        let error = with(kind).unwrap_err().to_string();
        assert!(error.contains("'combination', which only a loading_bay may carry"), "{error}");
    }
}

#[test]
fn a_loading_bay_names_its_exit_and_carries_waypoints_and_nothing_else_does() {
    // `PARK-21`: the drive-through fields on a loading bay, with two freight Driveways.
    let gates = r#"
[[anchors]]
type = "driveway"
name = "truck_in"
position = [-3.0, 0.0, 15.0]
forward = [0.0, 0.0, -1.0]
width_m = 6.0
vehicle_class = "freight"

[[anchors]]
type = "driveway"
name = "truck_out"
position = [3.0, 0.0, 15.0]
forward = [0.0, 0.0, -1.0]
width_m = 6.0
vehicle_class = "freight"
"#;
    let bay = |fields: &str| {
        format!(
            "{BUILDING_TOML}{gates}\n[[anchors]]\ntype = \"loading_bay\"\nname = \"bay\"\nposition = [-3.0, 0.0, 4.0]\nforward = [0.0, 0.0, -1.0]\nwidth_m = 3.5\nlength_m = 8.0\nvehicle_class = \"freight\"\n{fields}\n"
        )
    };
    let parse = |fields: &str| bay(fields).parse::<AssetManifest>().map_err(|e| e.to_string());
    let manifest = parse(
        "exit = \"truck_out\"\nroute_in = [[-3.0, 8.0]]\nroute_out = [[-3.0, -6.0], [3.0, -6.0]]",
    )
    .expect("a drive-through bay parses");
    let dock = manifest.anchors.last().expect("the bay");
    assert_eq!(dock.exit.as_deref(), Some("truck_out"));
    assert_eq!(dock.route_in, [[-3.0, 8.0]]);
    assert_eq!(dock.route_out, [[-3.0, -6.0], [3.0, -6.0]]);
    let refused = |fields: &str, words: &str| {
        let error = parse(fields).expect_err(fields);
        assert!(error.contains(words), "{fields}: {error}");
    };
    refused("route_out = [[0.0, 0.0]]", "route_out without an exit");
    refused("exit = \"gate\"", "exit 'gate' names no Driveway");
    let many: Vec<_> = (0..22).map(|i| format!("[{i}.0, 0.0]")).collect();
    refused(&format!("route_in = [{}]", many.join(", ")), "22 route_in waypoints; at most 21");
    refused("exit = \"truck_in\"\nexit_m = 1", "unknown field");
    let on_driveway = format!("{BUILDING_TOML}{gates}").replace(
        "vehicle_class = \"freight\"\n",
        "vehicle_class = \"freight\"\nroute_in = [[0.0, 0.0]]\n",
    );
    let error = on_driveway.parse::<AssetManifest>().expect_err("a Driveway carries no route");
    assert!(error.to_string().contains("only a loading_bay"), "{error}");

    // `PARK-23`: a stand, `nose_in` by default; a bay a truck backs into names no exit, and an
    // unknown stand or one on another anchor is refused.
    assert!(!parse("").unwrap().anchors.last().unwrap().backs_in());
    let nose = parse("stand = \"nose_in\"").expect("nose in parses");
    assert_eq!(nose.anchors.last().unwrap().stand, Some(super::BayStand::NoseIn));
    let tail = parse("stand = \"tail_in\"\nroute_in = [[-3.0, 8.0]]").expect("tail in parses");
    assert!(tail.anchors.last().unwrap().backs_in());
    refused("stand = \"tail_out\"", "unknown variant `tail_out`");
    refused("stand = \"tail_in\"\nexit = \"truck_out\"", "the bay names no exit");
    let on_driveway = format!("{BUILDING_TOML}{gates}").replace(
        "vehicle_class = \"freight\"\n",
        "vehicle_class = \"freight\"\nstand = \"tail_in\"\n",
    );
    let error = on_driveway.parse::<AssetManifest>().expect_err("a Driveway has no stand");
    assert!(error.to_string().contains("has a stand, which only a loading_bay"), "{error}");
}

// ── Prop ────────────────────────────────────────────────────────────────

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

#[test]
fn prop_manifest_round_trip() {
    let m = PROP_TOML.parse::<AssetManifest>().expect("parse failed");
    assert_eq!(m.class().unwrap(), AssetClass::Prop);
    let p = m.prop.as_ref().unwrap();
    assert_eq!(p.category, "street_furniture");
    assert_eq!(p.snap_mode, SnapMode::Edge);
    assert_eq!(p.terrain_behavior, TerrainBehavior::FlatGround);
    assert_eq!(p.bounding_size_m, [1.5, 0.9, 0.6]);
    assert_eq!(m.lods[0].distance_max_m, None);
    let mut flat = m.clone();
    flat.prop.as_mut().unwrap().bounding_size_m[1] = 0.0;
    flat.validate()
        .expect("planar props retain zero-height bounds");
    for invalid in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for axis in 0..3 {
            let mut manifest = m.clone();
            manifest.prop.as_mut().unwrap().bounding_size_m[axis] = invalid;
            assert!(
                manifest.validate().is_err(),
                "prop axis {axis} accepted {invalid}"
            );
        }
    }
}

// ── Vehicle ─────────────────────────────────────────────────────────────

const VEHICLE_TOML: &str = r#"
asset_id = "vehicle.civil.estate_compact"
display_name = "Estate Compact"

[[lods]]
file = "lod0.glb"
distance_min_m = 0.0
distance_max_m = 30.0

[[lods]]
file = "lod1.glb"
distance_min_m = 30.0
distance_max_m = 100.0

[[lods]]
file = "lod2.glb"
distance_min_m = 100.0
distance_max_m = 400.0

[[lods]]
file = "lod3.glb"
distance_min_m = 400.0

[vehicle]
vehicle_class = "civil"
vehicle_family = "estate"
body_class = "car"
length_m = 4.48
width_m = 1.79
height_m = 1.468
seats = 5
orm = "orm.png"
emission = "emission.png"

[[vehicle.variants]]
name = "plain"
albedo = "albedo_plain.png"
paint = true

[[vehicle.paints]]
colour = [0.8, 0.1, 0.1]
weight = 2.0

[[vehicle.wheels]]
part = 1
side = "left"
centre = [0.77, 0.32, 1.38]
radius_m = 0.32
width_m = 0.207
steer = true

[[vehicle.wheels]]
part = 2
side = "right"
centre = [-0.77, 0.32, 1.38]
radius_m = 0.32
width_m = 0.207
steer = true

[[vehicle.wheels]]
part = 3
side = "left"
centre = [0.77, 0.32, -1.27]
radius_m = 0.32
width_m = 0.207
steer = false

[[vehicle.wheels]]
part = 4
side = "right"
centre = [-0.77, 0.32, -1.27]
radius_m = 0.32
width_m = 0.207
steer = false
"#;

// The lenses every vehicle needs, one each, appended as TOML.
fn with_lamps(toml: &str, groups: &[(&str, u8)]) -> String {
    let mut text = toml.to_owned();
    for (group, id) in groups {
        text += &format!(
            "\n[[vehicle.lamps]]\ngroup = \"{group}\"\nlamp = {id}\nside = \"left\"\n\
             position = \"front\"\ncolour = \"white\"\ncentre = [0.5, 0.7, 2.0]\n\
             facing = [0.0, 0.6, 0.8]\nwidth_m = 0.2\nheight_m = 0.1\n"
        );
    }
    text
}

const CAR_LAMPS: [(&str, u8); 8] = [
    ("brake", 2),
    ("tail_brake", 3),
    ("indicator_left", 4),
    ("indicator_right", 5),
    ("reverse", 6),
    ("low_beam", 7),
    ("high_beam", 8),
    ("daytime", 9),
];

fn vehicle_manifest() -> AssetManifest {
    with_lamps(VEHICLE_TOML, &CAR_LAMPS).parse().expect("parse failed")
}

#[test]
fn vehicle_manifest_round_trip() {
    let m = vehicle_manifest();
    assert_eq!(m.class().unwrap(), AssetClass::Vehicle);
    let v = m.vehicle.as_ref().unwrap();
    assert_eq!(v.vehicle_class, VehicleClass::Civil);
    assert_eq!(v.vehicle_family, VehicleFamily::Estate);
    assert_eq!(v.body_class, BodyClass::Car);
    assert_eq!(v.spawn_weight, 1.0);
    assert_eq!((v.wheels.len(), v.lamps.len(), v.paints.len()), (4, 8, 1));
    assert_eq!(v.lamps[1].group, LampGroup::TailBrake);
    assert_eq!(
        v.textures().collect::<Vec<_>>(),
        ["orm.png", "emission.png", "albedo_plain.png"]
    );
}

#[test]
fn vehicle_rejects_invalid_dimensions_and_the_class_box() {
    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY, 4.6] {
        let mut manifest = vehicle_manifest();
        manifest.vehicle.as_mut().unwrap().length_m = invalid;
        assert!(manifest.validate().is_err(), "length {invalid} accepted");
    }
    let mut manifest = vehicle_manifest();
    manifest.vehicle.as_mut().unwrap().body_class = BodyClass::Van;
    manifest.vehicle.as_mut().unwrap().length_m = 5.9;
    manifest.validate().expect("a van box takes 5.9 m");
}

#[test]
fn vehicle_rejects_missing_lamps_wheels_and_tiers() {
    // No high-mounted brake lamp on a car, and no tail at all.
    for skip in ["brake", "tail_brake", "low_beam"] {
        let lamps: Vec<_> = CAR_LAMPS.iter().copied().filter(|(g, _)| *g != skip).collect();
        let text = with_lamps(VEHICLE_TOML, &lamps);
        assert!(text.parse::<AssetManifest>().is_err(), "{skip} missing accepted");
    }
    // A lamp id that disagrees with its group.
    let text = with_lamps(VEHICLE_TOML, &CAR_LAMPS).replace("lamp = 7", "lamp = 8");
    assert!(text.parse::<AssetManifest>().is_err());
    // A buried wheel, wheels out of part order.
    let mut manifest = vehicle_manifest();
    manifest.vehicle.as_mut().unwrap().wheels[0].centre[1] = 0.2;
    assert!(manifest.validate().is_err());
    let mut manifest = vehicle_manifest();
    manifest.vehicle.as_mut().unwrap().wheels.swap(0, 1);
    assert!(manifest.validate().is_err());
    // Three tiers; a gap between tiers.
    let mut manifest = vehicle_manifest();
    manifest.lods.pop();
    assert!(manifest.validate().is_err());
    let mut manifest = vehicle_manifest();
    manifest.lods[1].distance_min_m = 35.0;
    assert!(manifest.validate().is_err());
    // A bad paint.
    let mut manifest = vehicle_manifest();
    manifest.vehicle.as_mut().unwrap().paints[0].weight = 0.0;
    assert!(manifest.validate().is_err());
}

// ── Character ────────────────────────────────────────────────────────────

const CHARACTER_TOML: &str = r#"
asset_id = "character.pedestrian.adult_male_01"
display_name = "Adult Male Pedestrian"
tags = ["pedestrian", "adult"]

[character]
archetype_family = "adult_male"
age_group = "adult"
body_type = "average"

[[character.skin_variants]]
name = "default"
albedo_file = "textures/skin_default.png"

[[character.skin_variants]]
name = "summer"
albedo_file = "textures/skin_summer.png"
"#;

#[test]
fn character_manifest_round_trip() {
    let m = CHARACTER_TOML
        .parse::<AssetManifest>()
        .expect("parse failed");
    assert_eq!(m.class().unwrap(), AssetClass::Character);
    let c = m.character.as_ref().unwrap();
    assert_eq!(c.archetype_family, ArchetypeFamily::AdultMale);
    assert_eq!(c.age_group.as_deref(), Some("adult"));
    assert_eq!(c.skin_variants.len(), 2);
    assert_eq!(c.skin_variants[1].name, "summer");
}

// ── Validation ────────────────────────────────────────────────────────────

#[test]
fn rejects_no_class_section() {
    let toml = r#"
asset_id = "building.residential.no_class"
display_name = "No Class"
"#;
    assert!(toml.parse::<AssetManifest>().is_err());
}

#[test]
fn rejects_two_class_sections() {
    let toml = r#"
asset_id = "building.residential.two_classes"
display_name = "Two Classes"
[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 3
lot_depth_cells = 3
[prop]
category = "street_furniture"
bounding_size_m = [1.0, 1.0, 1.0]
snap_mode = "free"
terrain_behavior = "flat_ground"
"#;
    assert!(toml.parse::<AssetManifest>().is_err());
}

#[test]
fn explicit_building_manifest_round_trip() {
    let toml = r#"
asset_id = "building.service.water_tower"
display_name = "Water Tower"

[building]
placement_mode = "explicit"
lot_width_cells = 4
lot_depth_cells = 4
service_class = "water"
worker_capacity = 6

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, 2.0]
forward = [0.0, 0.0, 1.0]

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "water_tower.glb"
distance_min_m = 0.0
"#;
    let manifest = toml
        .parse::<AssetManifest>()
        .expect("explicit parse failed");
    let building = manifest.building.as_ref().unwrap();
    assert_eq!(building.placement_mode, PlacementMode::Explicit);
    assert_eq!(building.zone_type, None);
    assert_eq!(building.density, None);
    assert_eq!(building.service_class.as_deref(), Some("water"));
}

#[test]
fn explicit_building_rejects_zone_fields() {
    let mut manifest = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    manifest.building.as_mut().unwrap().placement_mode = PlacementMode::Explicit;
    let error = manifest.validate().unwrap_err();
    assert!(
        error
            .to_string()
            .contains("must not declare zone_type or density"),
        "wrong validation: {error}"
    );
}

// `ECON-66`: the key stands beside explicit placement and a profile, alone.
#[test]
fn private_business_is_an_explicit_building_on_its_profile_alone() {
    let mut manifest = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    assert!(!manifest.building.as_ref().unwrap().private_business);
    manifest.asset_set = None;
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.zone_type = None;
    building.density = None;
    building.household_capacity = None;
    building.service_class = None;
    building.economy_profile = Some("sawmill_basic".into());
    building.private_business = true;
    manifest.validate().unwrap();
    let edits: [fn(&mut AssetManifest); 5] = [
        |m| m.building.as_mut().unwrap().economy_profile = None,
        |m| m.building.as_mut().unwrap().service_class = Some("power".into()),
        |m| m.asset_set = Some("mills".into()),
        |m| {
            m.building.as_mut().unwrap().extractor = Some(BuildingExtractorData {
                resource: "coal".into(),
                area_mode: "player_polygon".into(),
            })
        },
        |m| {
            m.building.as_mut().unwrap().field = Some(BuildingFieldData {
                resource: "grain".into(),
                area_mode: "player_polygon".into(),
            })
        },
    ];
    for (index, edit) in edits.into_iter().enumerate() {
        let mut changed = manifest.clone();
        edit(&mut changed);
        let error = changed.validate().unwrap_err().to_string();
        assert!(error.contains("private_business requires"), "{index}: {error}");
    }
    let mut zoned = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    zoned.building.as_mut().unwrap().private_business = true;
    let error = zoned.validate().unwrap_err().to_string();
    assert!(error.contains("private_business requires"), "{error}");
}

#[test]
fn rejects_invalid_asset_id() {
    let toml = r#"
asset_id = "Bad.Asset.ID"
display_name = "Bad"
[prop]
category = "test"
bounding_size_m = [1.0, 1.0, 1.0]
snap_mode = "free"
terrain_behavior = "flat_ground"
"#;
    assert!(toml.parse::<AssetManifest>().is_err());
}

#[test]
fn building_rejects_non_finite_mesh_transforms() {
    let base = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for part in [
            MeshPart {
                position: [invalid, 0.0, 0.0],
                ..base.mesh_parts[0].clone()
            },
            MeshPart {
                rotation_degrees: [0.0, invalid, 0.0],
                ..base.mesh_parts[0].clone()
            },
            MeshPart {
                pivot_offset: Some([0.0, invalid, 0.0]),
                ..base.mesh_parts[0].clone()
            },
        ] {
            let mut manifest = base.clone();
            manifest.mesh_parts[0] = part;
            assert!(
                manifest.validate().is_err(),
                "non-finite mesh transform accepted: {:?}",
                manifest.mesh_parts[0]
            );
        }
    }
}

#[test]
fn building_rejects_invalid_living_area() {
    let mut manifest = BUILDING_TOML.parse::<AssetManifest>().unwrap();
    for area in [0.0, 120.0] {
        manifest.building.as_mut().unwrap().flat_size_m2 = Some(area);
        manifest.validate().unwrap();
    }
    for invalid in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        manifest.building.as_mut().unwrap().flat_size_m2 = Some(invalid);
        assert!(
            manifest.validate().is_err(),
            "living area accepted {invalid}"
        );
    }
}

#[test]
fn declared_lods_share_validation_across_asset_classes() {
    let valid_lod = LodEntry {
        file: "lod0.glb".to_owned(),
        distance_min_m: 0.0,
        distance_max_m: None,
    };
    let vehicle = with_lamps(VEHICLE_TOML, &CAR_LAMPS);
    for source in [BUILDING_TOML, PROP_TOML, vehicle.as_str(), CHARACTER_TOML] {
        let base = source.parse::<AssetManifest>().unwrap();
        for invalid_lods in [
            vec![LodEntry {
                file: String::new(),
                ..valid_lod.clone()
            }],
            vec![LodEntry {
                distance_min_m: -1.0,
                ..valid_lod.clone()
            }],
            vec![LodEntry {
                distance_min_m: f32::NAN,
                ..valid_lod.clone()
            }],
            vec![LodEntry {
                distance_min_m: f32::INFINITY,
                ..valid_lod.clone()
            }],
            vec![LodEntry {
                distance_max_m: Some(0.0),
                ..valid_lod.clone()
            }],
            vec![LodEntry {
                distance_max_m: Some(f32::INFINITY),
                ..valid_lod.clone()
            }],
            vec![
                LodEntry {
                    distance_min_m: 100.0,
                    ..valid_lod.clone()
                },
                valid_lod.clone(),
            ],
        ] {
            let mut manifest = base.clone();
            if manifest.building.is_some() {
                manifest.mesh_parts[0].lods = invalid_lods;
            } else {
                manifest.lods = invalid_lods;
            }
            assert!(
                manifest.validate().is_err(),
                "invalid LODs accepted for {:?}",
                manifest.class().unwrap()
            );
        }
    }
}

#[test]
fn building_parses_a_passage_and_refuses_a_bad_one() {
    let passage = r#"
[[mesh_parts.passages]]
name = "loading_lane"
position = [0.0, 0.0, 4.0]
forward = [0.0, 0.0, -1.0]
width_m = 5.0
length_m = 8.0
clear_height_m = 4.6
through = true
"#;
    let manifest = format!("{BUILDING_TOML}{passage}").parse::<AssetManifest>().unwrap();
    let parsed = &manifest.mesh_parts[0].passages[0];
    assert_eq!((parsed.name.as_str(), parsed.width_m, parsed.through), ("loading_lane", 5.0, true));
    for (from, to) in [
        ("forward = [0.0, 0.0, -1.0]", "forward = [0.0, 0.0, -2.0]"),
        ("forward = [0.0, 0.0, -1.0]", "forward = [0.6, 0.0, -0.8]"),
        ("width_m = 5.0", "width_m = 0.0"),
        ("length_m = 8.0", "length_m = -1.0"),
        ("clear_height_m = 4.6", "clear_height_m = nan"),
        ("name = \"loading_lane\"", "name = \"\""),
    ] {
        let toml = format!("{BUILDING_TOML}{}", passage.replace(from, to));
        assert!(toml.parse::<AssetManifest>().is_err(), "{to} accepted");
    }
}
