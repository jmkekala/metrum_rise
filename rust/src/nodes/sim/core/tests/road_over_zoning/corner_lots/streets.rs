// SPDX-License-Identifier: GPL-3.0-or-later

//! A corner asset's two streets (`ZONE-15` round C2): the main entrance opens onto the side street
//! with `street = "side"`; a Driveway on the side street's lot edge serves that street, its bays
//! reached from it; no kerb cut reaches into a junction, at placement, in the lot proof and in the
//! asset editor's lot check alike.

use super::*;
use crate::simulation::parking::validation::{editor_lot_payload, editor_params};
use crate::simulation::parking::{KERB_CUT_IN_JUNCTION, lots::lot_proof};

// Walls in the lot's east half, clear of the drive along local x.
const EAST_WALLS: [[f32; 3]; 2] = [[5.0, 0.0, -6.0], [9.0, 6.0, 6.0]];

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

// The distance from `p` to the centreline of `edge`, one of the T's two straight streets: the side
// street along x = 0 or the street along z = 0.
fn distance_to(core: &SimCore, edge: usize, p: [f32; 2]) -> f32 {
    if edge == side_street(core) {
        p[0].abs()
    } else {
        p[1].abs()
    }
}

// A side-street Driveway serves the side street: its bay is reached from it, the lot proof says
// so, and a door with `street = "side"` opens onto it. Both corner lots of the T take the asset.
#[test]
fn a_side_driveway_and_door_serve_the_side_street() {
    let (mut core, grown) = grown_t(&[corner_drive(0.0, "side")], EAST_WALLS, Some(&SIDE));
    assert_eq!(grown.len(), 2, "both corner lots");
    core.publish_pending_building_site_changes();
    for &b in &grown {
        let building = &core.allocator.buildings[b];
        let side = building.side_road.expect("a side street");
        assert_eq!(
            core.allocator.entrances[b].edge_idx,
            side.edge_idx(),
            "the door's street"
        );
        let proof = lot_proof(
            &core.allocator,
            b,
            &core.region_graph,
            &core.transit_network.roadbed,
        );
        assert_eq!(proof.bays.len(), 1, "{:?}", proof.issues);
        assert_eq!(proof.side_street, vec![2]);
        // The bay's road connection lies on the side street, not the front one.
        let kerb = proof.bays[0].1.path[0];
        let (to_side, to_front) = (
            distance_to(&core, side.edge_idx(), kerb),
            distance_to(&core, building.edge_idx, kerb),
        );
        assert!(to_side < 5.0 && to_front > 9.0, "{kerb:?}");
    }
}

// The door's street is the creator's choice: without `street` it opens onto the front street,
// while the side Driveway still serves the side street.
#[test]
fn a_corner_door_opens_onto_the_front_street_by_default() {
    let (mut core, grown) = grown_t(&[corner_drive(0.0, "front")], EAST_WALLS, Some(&SIDE));
    assert_eq!(grown.len(), 2);
    core.publish_pending_building_site_changes();
    for &b in &grown {
        let building = &core.allocator.buildings[b];
        assert_eq!(core.allocator.entrances[b].edge_idx, building.edge_idx);
        let proof = lot_proof(
            &core.allocator,
            b,
            &core.region_graph,
            &core.transit_network.roadbed,
        );
        assert_eq!(proof.side_street, vec![2]);
    }
}

// The junction rule: a kerb cut wholly between the junction mouths. A side Driveway 3 m from the
// lot's street corner reaches into the junction, so placement refuses the asset on every corner
// lot; the editor's lot check refuses it in the placed proof's words, and passes the one in the
// middle of the side edge, whose spot it proves as the placed game does.
#[test]
fn a_kerb_cut_in_the_junction_is_refused_at_placement_and_in_the_editor() {
    let (core, grown) = grown_t(&[corner_drive(-7.0, "front")], EAST_WALLS, Some(&SIDE));
    assert!(grown.is_empty(), "{grown:?}");
    drop(core);

    let editor = |toml: String| {
        let manifest: crate::assets::AssetManifest = toml::from_str(&toml).unwrap();
        manifest.validate().unwrap();
        editor_lot_payload(&editor_params(&manifest).unwrap(), &[])
    };
    let near = editor(corner_drive(-7.0, "front"));
    let reasons: Vec<_> = near["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["reason"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        reasons.iter().any(|r| r == KERB_CUT_IN_JUNCTION),
        "{reasons:?}"
    );
    let clear = editor(corner_drive(0.0, "front"));
    assert!(clear["rejected"].as_array().unwrap().is_empty(), "{clear}");
    assert_eq!(clear["spots"].as_array().unwrap().len(), 1, "{clear}");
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

// A right-hand 2 x 2 corner yard: a freight Driveway on the side street's edge and one loading bay
// straight in from it, its walls in the lot's east half.
const CORNER_YARD: &str = r#"
asset_id = "building.residential.corner_yard"
display_name = "Corner Yard"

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
position = [0, 0, -10]
forward = [0, 0, -1]

[[anchors]]
type = "driveway"
name = "truck_in"
position = [-10, 0, 0]
forward = [1, 0, 0]
width_m = 4
vehicle_class = "freight"

[[anchors]]
type = "loading_bay"
name = "bay"
position = [-1.5, 0, 0]
forward = [1, 0, 0]
width_m = 3.5
length_m = 8
vehicle_class = "freight"

[[site_surfaces]]
material = "asphalt"
vertices = [[-10, -10], [7, -10], [7, 10], [-10, 10]]
"#;

// The yard's walls: a block in its far corner, clear of the truck's way.
const YARD_WALLS: [[f32; 3]; 2] = [[7.5, 0.0, 6.0], [9.5, 6.0, 9.5]];

// A dock reached through a side-street gate: the lot proof says so, and its access and the
// building's freight gate stand on the side street, as they are published.
#[test]
fn a_side_street_gate_brings_trucks_from_the_side_street() {
    let (mut core, grown) = grown_t(&[CORNER_YARD.to_owned()], YARD_WALLS, Some(&SIDE));
    assert_eq!(grown.len(), 2, "both corner lots");
    core.publish_pending_building_site_changes();
    for &b in &grown {
        core.complete_construction_site(b);
    }
    for &b in &grown {
        let side = core.allocator.buildings[b]
            .side_road
            .expect("a side street");
        let proof = lot_proof(
            &core.allocator,
            b,
            &core.region_graph,
            &core.transit_network.roadbed,
        );
        assert_eq!(proof.docks.len(), 1, "{:?}", proof.dock_issues);
        assert_eq!(proof.side_street, vec![2]);
        let handle = core.allocator.building_handles.handle(b).to_bits();
        let gate = core
            .allocator
            .freight_gates
            .get(&handle)
            .expect("a freight gate");
        assert_eq!(
            (gate.arrive.edge_idx, gate.leave.edge_idx),
            (side.edge_idx(), side.edge_idx())
        );
        let dock = core
            .parking
            .building_docks(handle)
            .next()
            .expect("a published dock");
        let access = core
            .parking
            .place_entrance(
                dock,
                &core.allocator,
                &core.transit_network,
                &core.region_graph,
            )
            .expect("dock access");
        assert_eq!(access.edge_idx, side.edge_idx());
    }
}

// Save format 132 keeps a place's street: a loaded city's doors, bays, docks and freight gates on
// the side street equal the continuous city's, at the load and over the frames after it.
#[test]
fn side_street_access_saves_and_loads() {
    for (asset, walls) in [
        (corner_drive(0.0, "side"), EAST_WALLS),
        (CORNER_YARD.to_owned(), YARD_WALLS),
    ] {
        let (mut core, grown) = grown_t(&[asset], walls, Some(&SIDE));
        assert_eq!(grown.len(), 2);
        core.publish_pending_building_site_changes();
        for &b in &grown {
            core.complete_construction_site(b);
        }
        let products = |core: &SimCore| {
            let doors: Vec<_> = core
                .allocator
                .entrances
                .iter()
                .map(crate::simulation::buildings::allocator::BuildingEntranceKey::new)
                .collect();
            let mut gates: Vec<_> = core
                .allocator
                .freight_gates
                .iter()
                .map(|(handle, gate)| {
                    let at = |e: &crate::simulation::buildings::allocator::BuildingEntrance| {
                        (
                            e.edge_idx,
                            e.side,
                            e.curb_pos.x.to_bits(),
                            e.curb_pos.y.to_bits(),
                        )
                    };
                    (*handle, at(&gate.arrive), at(&gate.leave))
                })
                .collect();
            gates.sort_unstable();
            (doors, core.parking.place_product_hash(), gates)
        };
        let before = products(&core);
        let save = temp_save_path("zone15_side_street_access");
        core.save_game_settled_at(save.to_str().unwrap(), None, 0)
            .unwrap();
        let mut loaded = test_core();
        loaded.allocator.registry = core.allocator.registry.clone();
        let result = loaded.load_game_internal(save.to_str().unwrap());
        let _ = std::fs::remove_file(&save);
        result.unwrap();
        assert_eq!(products(&loaded), before);
        // Loaded equals continuous: both games run on alike, frame by frame.
        loaded.time.speed_multiplier = core.time.speed_multiplier;
        for frame in 0..600 {
            core.step_frame(crate::nodes::sim::core::frame::FRAME_DT_S);
            loaded.step_frame(crate::nodes::sim::core::frame::FRAME_DT_S);
            if frame % 60 == 0 {
                assert_eq!(products(&loaded), products(&core), "frame {frame}");
            }
        }
        assert_eq!(products(&loaded), products(&core));
        assert_eq!(
            loaded.allocator.buildings.len(),
            core.allocator.buildings.len()
        );
    }
}

// A right-hand 4 x 2 corner yard driven through between its streets: trucks arrive by the front
// gate, stop in the bay and leave forward by a left quarter turn (radius 5 m, seven chords) to the
// side street's gate.
const THROUGH_YARD: &str = r#"
asset_id = "building.residential.through_yard"
display_name = "Through Yard"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = 4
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
position = [10, 0, -10]
forward = [0, 0, -1]

[[anchors]]
type = "driveway"
name = "truck_in"
position = [-2, 0, -10]
forward = [0, 0, 1]
width_m = 6
vehicle_class = "freight"

[[anchors]]
type = "driveway"
name = "truck_out"
position = [-20, 0, 6.2]
forward = [1, 0, 0]
width_m = 4
vehicle_class = "freight"

[[anchors]]
type = "loading_bay"
name = "bay"
position = [-2, 0, -1.3]
forward = [0, 0, 1]
width_m = 3.5
length_m = 8
vehicle_class = "freight"
exit = "truck_out"
route_out = [ROUTE]

[[site_surfaces]]
material = "asphalt"
vertices = [[-20, -10], [20, -10], [20, 10], [-20, 10]]
"#;

// A drive-through between a corner lot's streets: the truck arrives from the front street and
// leaves by the side street, in the placed proof and its freight gate as in the editor's check.
#[test]
fn a_drive_through_arrives_by_the_front_and_leaves_by_the_side_street() {
    let yard = THROUGH_YARD.replace("ROUTE", "[-2.0878, 3.4788], [-2.3466, 4.2186], [-2.7636, 4.8822], [-3.3178, 5.4364], [-3.9814, 5.8534], [-4.7212, 6.1122], [-5.5000, 6.2000]");
    let manifest: crate::assets::AssetManifest = toml::from_str(&yard).unwrap();
    manifest.validate().unwrap();
    // The editor sends each anchor's name and a loading bay's drive (`PARK-21`) too.
    let mut params = editor_params(&manifest).unwrap();
    for (sent, anchor) in params["anchors"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(&manifest.anchors)
    {
        sent["name"] = serde_json::json!(anchor.name);
        sent["exit"] = serde_json::json!(anchor.exit);
        sent["route_out"] = serde_json::json!(anchor.route_out);
    }
    let payload = editor_lot_payload(&params, &[]);
    assert_eq!(payload["dock_rejected"], serde_json::json!([]), "{payload}");
    let dock = &payload["docks"][0];
    assert_eq!(
        (dock["arrive"].as_str(), dock["leave"].as_str()),
        (Some("truck_in"), Some("truck_out"))
    );

    let walls = [[10.0, 0.0, -6.0], [18.0, 6.0, 6.0]];
    let (mut core, grown) = grown_t(&[yard], walls, Some(&SIDE));
    assert!(!grown.is_empty(), "the west corner lot takes the yard");
    core.publish_pending_building_site_changes();
    for &b in &grown {
        core.complete_construction_site(b);
    }
    for &b in &grown {
        let building = &core.allocator.buildings[b];
        let side = building.side_road.expect("a side street");
        let proof = lot_proof(
            &core.allocator,
            b,
            &core.region_graph,
            &core.transit_network.roadbed,
        );
        assert_eq!(proof.docks.len(), 1, "{:?}", proof.dock_issues);
        assert!(
            proof.side_street.is_empty(),
            "it arrives from the front street"
        );
        let handle = core.allocator.building_handles.handle(b).to_bits();
        let gate = core
            .allocator
            .freight_gates
            .get(&handle)
            .expect("a freight gate");
        assert_eq!(gate.arrive.edge_idx, building.edge_idx);
        assert_eq!(gate.leave.edge_idx, side.edge_idx());
        let dock = core
            .parking
            .building_docks(handle)
            .next()
            .expect("a published dock");
        let leave = core
            .parking
            .dock_departure(dock, &core.transit_network, &core.region_graph)
            .expect("its way out");
        assert_eq!(leave.edge_idx, side.edge_idx());
    }
}
