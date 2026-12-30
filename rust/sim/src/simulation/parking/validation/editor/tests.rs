// SPDX-License-Identifier: GPL-3.0-or-later

//! The asset editor's lot check against the placed proof's rules.

use super::*;

#[test]
fn editor_payload_reports_missing_driveway_and_accepts_clear_asset() {
    let mut params = json!({"anchors":[{"anchor_type":"parking", "position":[0,0,8],
        "forward":[0,0,1], "width_m":2.5, "length_m":5.0}],
        "site_surfaces":[{"material":"asphalt", "vertices":[[-20,-20],[20,-20],[20,20],[-20,20]]}]});
    assert_eq!(
        editor_payload(&params, &[])["rejected"][0]["reason"],
        "needs a Driveway point, or put the spot's front edge on the street edge pointing into the lot"
    );
    params["anchors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"anchor_type":"driveway",
        "position":[0,0,-10], "forward":[0,0,1]}));
    assert_eq!(editor_payload(&params, &[])["rejected"], json!([]));
}

#[test]
fn only_a_real_turn_needs_a_turning_envelope_and_the_rejection_names_it() {
    // Two end-on spots beside a shallow forecourt (the Kenney pharmacy layout).
    let params = json!({"frontage_forward":[0,0,-1], "lot_half_extents":[10,10],
        "anchors":[
        {"anchor_type":"parking", "position":[-3.71,0,-7.89], "forward":[-1,0,0],
            "width_m":2.5, "length_m":5.0},
        {"anchor_type":"parking", "position":[-3.78,0,-4.53], "forward":[-1,0,0],
            "width_m":2.5, "length_m":5.0},
        {"anchor_type":"driveway", "position":[0.68,0,-10], "forward":[0,0,1], "width_m":3.0}],
        "site_surfaces":[{"material":"asphalt",
        "vertices":[[-10,-10],[5.39,-10],[5.53,-2.69],[-10,-2.77]]}]});
    let rejected = editor_payload(&params, &[])["rejected"].clone();
    // The first spot's way in bends by about 12° at the aisle: no envelope there, whose
    // square would cross the street edge.
    assert_eq!(rejected.as_array().unwrap().len(), 1, "{rejected}");
    assert_eq!(rejected[0]["anchor"], 1);
    // The second is reached diagonally right under the shop front.
    assert_eq!(
        rejected[0]["reason"],
        "no way to drive to this spot: straight from the Driveway, the way to the front of the spot leaves the paved yard, and no way along the row or straight down from the Driveway is clear (a car needs a 1.8 m strip of clear paving to drive on and about 5 m by 5 m of it where it turns): clear the way, move the spot, or draw this spot's own route (Edit this route)"
    );
    assert_eq!(rejected[0]["shape"].as_array().unwrap().len(), 4);
}

#[test]
fn a_spot_needs_room_in_front_to_line_up_and_the_rejection_says_so() {
    // A shop-front row (the K-market layout): spots face the shop, the street runs behind.
    let mut params = json!({"frontage_forward":[0,0,1], "lot_half_extents":[20,15],
        "anchors":[
        {"anchor_type":"parking", "position":[-2.5,0,11.42], "forward":[0,0,-1],
            "width_m":2.5, "length_m":5.0},
        {"anchor_type":"driveway", "position":[-18.5,0,15], "forward":[0,0,-1], "width_m":3.0}],
        "site_surfaces":[{"material":"asphalt",
        "vertices":[[-20,-15],[20,-15],[20,15],[-20,15]]}]});
    let reason = "no way to drive to this spot: straight from the Driveway, the way to the front of the spot leaves the paved yard, and no way along the row or straight down from the Driveway is clear (a car needs a 1.8 m strip of clear paving to drive on and about 5 m by 5 m of it where it turns): clear the way, move the spot, or draw this spot's own route (Edit this route)";
    // Its open end is 1 m from the street edge, with no paving for the car to line up on.
    assert_eq!(
        editor_payload(&params, &[])["rejected"][0]["reason"],
        reason
    );
    // Moved towards the shop, it still cannot be reached from a Driveway in the lot's corner.
    params["anchors"][0]["position"] = json!([-2.5, 0, 7.5]);
    assert_eq!(
        editor_payload(&params, &[])["rejected"][0]["reason"],
        reason
    );
    params["anchors"][1]["position"] = json!([-17.0, 0, 15]);
    assert_eq!(editor_payload(&params, &[])["rejected"], json!([]));
}

#[test]
fn a_bay_opening_onto_the_street_needs_no_driveway() {
    // A detached-house layout: the bay's front edge is the lot's street edge.
    let mut params = json!({"frontage_forward":[0,0,1], "lot_half_extents":[10,15],
        "anchors":[{"anchor_type":"parking", "position":[-4.2,0,15],
        "forward":[0,0,-1], "width_m":2.5, "length_m":4.6}],
        "site_surfaces":[{"material":"asphalt",
        "vertices":[[-6.9,8.07],[4.18,8],[4.2,14.98],[-6.86,14.98]]}]});
    assert_eq!(editor_payload(&params, &[])["rejected"], json!([]));
    // Set back from the street edge, the same bay needs a Driveway.
    params["anchors"][0]["position"] = json!([-4.2, 0, 13]);
    params["anchors"][0]["length_m"] = json!(4.5);
    assert_eq!(
        editor_payload(&params, &[])["rejected"][0]["reason"],
        "needs a Driveway point, or put the spot's front edge on the street edge pointing into the lot"
    );
}

// A 20 m by 30 m lot facing +z (street edge z = 15), a car Driveway at its street edge, one
// spot inside, paved up to `paving_front`.
fn driveway_lot(paving_front: f32) -> Value {
    json!({"frontage_forward":[0,0,1], "lot_half_extents":[10,15],
        "anchors":[
        {"anchor_type":"parking", "position":[0,0,0], "forward":[0,0,-1],
            "width_m":2.5, "length_m":5.0},
        {"anchor_type":"driveway", "position":[0,0,15], "forward":[0,0,-1], "width_m":3.0}],
        "site_surfaces":[{"material":"asphalt",
        "vertices":[[-10,-15],[10,-15],[10,paving_front],[-10,paving_front]]}]})
}

#[test]
fn paving_short_of_the_street_edge_rejects_the_way_in_from_the_driveway() {
    assert_eq!(editor_payload(&driveway_lot(15.0), &[])["rejected"], json!([]));
    // Two centimetres short, as authored surfaces often stop (`PARK-18`).
    let rejected = editor_payload(&driveway_lot(14.98), &[])["rejected"].clone();
    assert_eq!(
        rejected[0]["reason"],
        "no way to drive to this spot: straight from the Driveway, the way in from the Driveway leaves the paved yard, and no way along the row or straight down from the Driveway is clear (a car needs a 1.8 m strip of clear paving to drive on and about 5 m by 5 m of it where it turns): clear the way, move the spot, or draw this spot's own route (Edit this route)"
    );
}

// A 30 m by 40 m yard facing +z, paved whole: a 12 m by 16 m bunker on the west with its
// lane at x -10..-5, a loading bay under it reached from a gate above the lane, and a car
// spot opening onto the street. As the placed yard of the dock tests.
fn yard(gate: Value, passage: bool) -> (Value, Vec<f32>) {
    let mut bunker = json!({"name":"bunker", "position":[-7.5,0,0],
        "rotation_degrees":[0,0,0], "scale":1.0});
    if passage {
        bunker["passages"] = json!([{"name":"lane", "position":[0,0,8], "forward":[0,0,-1],
            "width_m":5.0, "length_m":16.0, "clear_height_m":4.6, "through":true}]);
    }
    let params = json!({"frontage_forward":[0,0,1], "lot_half_extents":[15,20],
        "mesh_parts":[bunker],
        "anchors":[
        {"anchor_type":"parking", "position":[8,0,20], "forward":[0,0,-1],
            "width_m":2.5, "length_m":5.0},
        gate,
        {"anchor_type":"loading_bay", "position":[-7.5,0,6], "forward":[0,0,-1],
            "width_m":3.5, "length_m":8.0, "vehicle_class":"freight"}],
        "site_surfaces":[{"material":"asphalt",
        "vertices":[[-15,-20],[15,-20],[15,20],[-15,20]]}]});
    (params, vec![-4.0, 0.0, -8.0, 4.0, 10.0, 8.0])
}

// Whether a JSON `[x, z]` lies within a millimetre of `expected`.
fn at(point: &Value, expected: [f64; 2]) -> bool {
    (0..2).all(|i| point[i].as_f64().is_some_and(|v| (v - expected[i]).abs() < 1e-3))
}

fn gate(width: f32, class: &str) -> Value {
    json!({"anchor_type":"driveway", "position":[-7.5,0,20], "forward":[0,0,-1],
        "width_m":width, "vehicle_class":class})
}

#[test]
fn a_loading_bay_blocks_export_only_with_a_gate_and_its_dock_route_is_drawn() {
    // No freight Driveway: a note, and the car payload is the payload of before.
    let (params, bounds) = yard(gate(6.0, "car"), true);
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(payload["dock_rejected"][0]["reason"], "unused: no freight Driveway");
    assert_eq!(payload["dock_rejected"][0]["blocks"], false);
    assert_eq!(payload["rejected"], editor_payload(&params, &bounds)["rejected"]);
    // A freight Driveway under 4 m: the narrow gate is reported, still as a note.
    let (params, bounds) = yard(gate(3.5, "freight"), true);
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(
        payload["dock_rejected"][0]["reason"],
        "needs a freight Driveway at least 4 m wide: trucks use no car Driveway"
    );
    assert_eq!(payload["dock_rejected"][0]["blocks"], false);
    // A gate without the passage: the bay is inside the bunker and blocks export.
    let (params, bounds) = yard(gate(6.0, "freight"), false);
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(
        payload["dock_rejected"][0]["reason"],
        "inside the building: mark the lane as a Passage on its mesh part"
    );
    assert_eq!(payload["dock_rejected"][0]["blocks"], true);
    // With the passage the dock proves straight in from the gate's road connection.
    let (params, bounds) = yard(gate(6.0, "freight"), true);
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(payload["dock_rejected"], json!([]), "{payload}");
    assert_eq!(payload["docks"][0]["anchor"], 2);
    let route = &payload["docks"][0]["route"];
    assert!(at(&route[0], [-7.5, 20.05]), "on the street edge, 5 cm into the street: {route}");
    assert!(at(&route[3], [-7.5, 2.0]), "the bay's centre: {route}");
    let passage = &payload["passages"][0];
    assert!(at(&passage["mouth"], [-7.5, 8.0]) && at(&passage["far"], [-7.5, -8.0]), "{passage}");
    assert_eq!(payload["passage_issues"], json!([]));
}

#[test]
fn an_asset_without_a_loading_bay_or_passage_gets_the_car_payload_alone() {
    let params = driveway_lot(15.0);
    let mut payload = editor_lot_payload(&params, &[]);
    // Beside the car payload, the accepted spot's route (`PARK-24`) and its bay paint, two
    // sides and a head (`PARK-30`).
    let spots = payload.as_object_mut().unwrap().remove("spots").unwrap();
    assert_eq!(spots[0]["kind"], "straight");
    let paint = payload.as_object_mut().unwrap().remove("paint_rows").unwrap();
    assert_eq!(paint.as_array().unwrap().len(), 3 * 12);
    // And its paving edges' rows (`RENDER-83`), 16 floats a piece.
    let edges = payload.as_object_mut().unwrap().remove("edge_rows").unwrap();
    assert_eq!(edges.as_array().unwrap().len() % 16, 0);
    assert_eq!(payload, editor_payload(&params, &[]));
}

// `RENDER-108`: the preview of a home's yard has neither kerb nor bay lines; its spots, and all
// of a house of two households, stay as they were.
#[test]
fn a_homes_preview_has_neither_kerb_nor_bay_lines() {
    let mut params = driveway_lot(15.0);
    let plain = editor_lot_payload(&params, &[]);
    assert!(!plain["edge_rows"].as_array().unwrap().is_empty());
    params["zone_type"] = json!("residential");
    params["household_capacity"] = json!(2);
    assert_eq!(editor_lot_payload(&params, &[]), plain);
    params["household_capacity"] = json!(1);
    let mut home = plain.clone();
    home["edge_rows"] = json!([]);
    home["paint_rows"] = json!([]);
    assert_eq!(editor_lot_payload(&params, &[]), home);
}

#[test]
fn a_passage_leaving_its_part_is_an_issue() {
    let (mut params, bounds) = yard(gate(6.0, "freight"), true);
    params["mesh_parts"][0]["passages"][0]["position"] = json!([0, 0, 10]);
    let payload = editor_lot_payload(&params, &bounds);
    let message = payload["passage_issues"][0]["message"].as_str().unwrap_or_default();
    assert!(message.contains("leaves the part's bounds"), "{payload}");
}


// `PARK-21`: the yard with an exit gate `truck_out` at x 7.5 and a way out laid as the editor's
// arc helper lays it: straight through the lane to its far end at z -8, then a half circle of
// 7.5 m turning right behind the bunker, which ends heading for the exit.
#[test]
fn the_arc_helper_lays_a_drive_through_that_proves_without_an_envelope() {
    let (mut params, bounds) = yard(gate(6.0, "freight"), true);
    let anchors = params["anchors"].as_array_mut().unwrap();
    anchors[1]["name"] = json!("truck_in");
    anchors.push(json!({"anchor_type":"driveway", "name":"truck_out", "position":[7.5,0,20],
        "forward":[0,0,-1], "width_m":6.0, "vehicle_class":"freight"}));
    // The car spot off the exit's line.
    anchors[0]["position"] = json!([12, 0, 20]);
    anchors[2]["exit"] = json!("truck_out");
    anchors[2]["route_out"] = json!([[-7.5, -8.0]]);
    let (at_index, arc) = route_arc(&params, 2, false, None, 7.5, 180.0, false).unwrap();
    assert_eq!((at_index, arc.len()), (1, 13), "13 chords for a half circle");
    let end = arc[12];
    assert!((end[0] - 7.5).abs() < 1e-3 && (end[1] + 8.0).abs() < 1e-3, "{end:?}");
    // Every point on the circle about (0, -8), the first chord turning half a step.
    for p in &arc {
        assert!((p[0].hypot(p[1] + 8.0) - 7.5).abs() < 1e-3, "{p:?}");
    }
    let mut out = params["anchors"][2]["route_out"].as_array().unwrap().clone();
    out.extend(arc.iter().map(|p| json!(p)));
    params["anchors"][2]["route_out"] = json!(out);
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(payload["dock_rejected"], json!([]), "{payload}");
    let dock = &payload["docks"][0];
    assert_eq!((dock["arrive"].as_str(), dock["leave"].as_str()), (Some("truck_in"), Some("truck_out")));
    assert_eq!(dock["route_out"].as_array().unwrap().len(), 17, "stop, 14 waypoints, the exit's two");
    assert_eq!(dock["envelopes"], json!([]), "no bend reaches 15°");
    // A way in laid from the arrival gate's approach, not the exit's: a quarter turn of 7
    // chords left from the approach heading -z.
    let (at_index, arc) = route_arc(&params, 2, true, None, 10.0, 90.0, true).unwrap();
    assert_eq!((at_index, arc.len()), (0, 7));
    let approach = &dock["route_in"][1];
    let first = arc[0];
    assert!(
        (first[0] as f64 - approach[0].as_f64().unwrap()) < 0.0,
        "it turns left (to -x) from the approach at {approach}: {first:?}"
    );
    // An arc on a way out needs the exit; a sharp first leg is rejected on its leg.
    params["anchors"][2]["route_out"] = json!([[-3.0, -8.0]]);
    let payload = editor_lot_payload(&params, &bounds);
    let rejected = &payload["dock_rejected"][0];
    assert!(rejected["reason"].as_str().unwrap().contains("off the spot's direction"), "{rejected}");
    assert!(at(&rejected["leg"][1], [-3.0, -8.0]), "{rejected}");
}

// Found authoring the power plant: with one freight gate that is also the bay's exit, "Add arc"
// on the way in found no arrival gate. The proof arrives through any usable gate, the exit
// included, so the arc starts from that gate's approach.
#[test]
fn the_way_ins_arc_starts_at_the_one_gate_even_when_it_is_the_exit() {
    let (mut params, _) = yard(gate(6.0, "freight"), true);
    params["anchors"][1]["name"] = json!("truck_gate");
    let before = route_arc(&params, 2, true, None, 10.0, 90.0, true).unwrap();
    params["anchors"][2]["exit"] = json!("truck_gate");
    let after = route_arc(&params, 2, true, None, 10.0, 90.0, true)
        .expect("the exit is the only gate, so the way in arrives through it");
    assert_eq!(after, before, "the same gate's approach, whether or not it is the exit");
    // With a second gate, the way in still starts at the gate that is not the exit.
    params["anchors"].as_array_mut().unwrap().push(json!({"anchor_type":"driveway",
        "name":"truck_out", "position":[7.5,0,20], "forward":[0,0,-1], "width_m":6.0,
        "vehicle_class":"freight"}));
    params["anchors"][2]["exit"] = json!("truck_out");
    assert_eq!(route_arc(&params, 2, true, None, 10.0, 90.0, true).unwrap(), before);
    params["anchors"][2]["exit"] = json!("truck_gate");
    let other = route_arc(&params, 2, true, None, 10.0, 90.0, true).unwrap();
    assert_ne!(other, before, "the way in arrives by truck_out when truck_gate is the exit");
}

#[test]
fn an_arc_bends_under_fifteen_degrees_at_every_chord() {
    use super::super::route::arc_waypoints;
    let start = Vector2::new(0.0, 0.0);
    let heading = Vector2::new(0.0, -1.0);
    for (angle, chords) in [(180.0, 13), (90.0, 7), (15.0, 2), (14.9, 1), (360.0, 25)] {
        let arc = arc_waypoints(start, heading, 5.0, angle, true, 15);
        if chords > 21 {
            assert!(arc.is_err(), "{angle}");
            continue;
        }
        let arc = arc.unwrap();
        assert_eq!(arc.len(), chords, "{angle}");
        let mut points = vec![start - heading, start];
        points.extend(arc.iter().copied());
        let last = *points.last().unwrap();
        let turned = heading.rotated(-angle.to_radians());
        points.push(last + turned);
        for w in points.windows(3) {
            let (a, b) = ((w[1] - w[0]).normalized(), (w[2] - w[1]).normalized());
            assert!(a.dot(b) > 15f32.to_radians().cos(), "{angle}: {w:?}");
        }
    }
    assert!(arc_waypoints(start, heading, 0.0, 90.0, true, 15).is_err());
}

// A place in line behind a 3 m drive (`PARK-24`): the straight path's square just inside the
// gate leaves the drive, the drive-line route needs none.
#[test]
fn the_editor_routes_along_the_drive_lines() {
    let mut params = json!({"frontage_forward":[0,0,1], "lot_half_extents":[10,15],
        "anchors":[
        {"anchor_type":"parking", "position":[0,0,0], "forward":[0,0,-1],
            "width_m":2.5, "length_m":5.0},
        {"anchor_type":"driveway", "position":[0,0,15], "forward":[0,0,-1], "width_m":3.0}],
        "site_surfaces":[{"material":"asphalt",
        "vertices":[[-1.5,-15],[1.5,-15],[1.5,15],[-1.5,15]]}]});
    let routed = editor_lot_payload(&params, &[]);
    assert_eq!(routed["rejected"], json!([]));
    assert_eq!(routed["spots"][0]["kind"], "auto");
    assert_eq!(routed["spots"][0]["gate"], 0);
    // Straight down the drive: no bend, no envelope.
    assert_eq!(routed["spots"][0]["envelopes"], json!([]));
    assert_eq!(routed["spots"][0]["route"][3], json!([0.0, -2.5]));
    // A spot painted across the drive: no way reaches the first one. The rejection names the
    // straight way's failure and carries the drive-line route it was last tried along, with the
    // shape that blocked it.
    params["anchors"].as_array_mut().unwrap().push(json!({"anchor_type":"parking",
        "position":[-1.25,0,8], "forward":[1,0,0], "width_m":2.5, "length_m":5.0}));
    let blocked = editor_lot_payload(&params, &[]);
    let first = &blocked["rejected"][0];
    assert_eq!(first["anchor"], 0);
    assert_eq!(
        first["reason"],
        "no way to drive to this spot: straight from the Driveway, the way to the front of the spot crosses another parking spot, and no way along the row or straight down from the Driveway is clear (a car needs a 1.8 m strip of clear paving to drive on and about 5 m by 5 m of it where it turns): clear the way, move the spot, or draw this spot's own route (Edit this route)"
    );
    assert_eq!(first["route"][1][0], 0.0, "down the drive: {first}");
    assert_eq!(first["shape"].as_array().unwrap().len(), 4);
}

// The fixture packs the editor tests read, by folder under the repository: the city packs and the
// frozen test pack (`TOOLS-57` TP2), each once.
fn fixture_pack_folders() -> std::collections::BTreeSet<String> {
    crate::assets::test_pack::city_pack_folders()
        .chain(["godot/tests/mods/kuopio-test".to_owned()])
        .collect()
}

// "Edit this route" and "Back to automatic" (`PARK-26`) on every fixture-pack building: every
// spot reached from a Driveway pins its shown route as its own, which proves as `yours` along the
// same points (to the 0.1 mm the pin rounds to); with the route removed again the payload is the
// automatic one exactly. A street spot has no route
// to pin; a spot on a route its asset authored has its own already.
#[test]
fn every_shown_route_pins_as_its_own_and_back_to_automatic_restores_it() {
    use std::path::Path;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot");
    let (mut pinned, mut authored) = (0, 0);
    for pack in fixture_pack_folders() {
        let mut stack = vec![root.join("..").join(pack)];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.file_name().is_none_or(|n| n != "asset.toml") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let manifest = crate::assets::AssetManifest::from_str(&text).unwrap();
                let Some(params) = editor_params(&manifest) else {
                    continue;
                };
                let automatic = editor_lot_payload(&params, &[]);
                for spot in automatic["spots"].as_array().unwrap() {
                    let anchor = spot["anchor"].as_u64().unwrap() as usize;
                    let pin = car_route_to_pin(&params, &[], anchor);
                    if spot["kind"] == "street" {
                        assert!(pin.unwrap_err().contains("opens onto the street"));
                        continue;
                    }
                    // A route its asset authored (the frozen pack's, `TOOLS-57` TP2) is its own
                    // already.
                    if spot["kind"] == "yours" {
                        assert!(pin.unwrap_err().contains("already"), "{}", manifest.asset_id);
                        authored += 1;
                        continue;
                    }
                    let mut own = params.clone();
                    own["anchors"][anchor]["route_in"] = json!(pin.unwrap());
                    let payload = editor_lot_payload(&own, &[]);
                    let yours = payload["spots"].as_array().unwrap().iter()
                        .find(|s| s["anchor"] == anchor)
                        .unwrap_or_else(|| panic!("{} anchor {anchor}: {}", manifest.asset_id, payload["rejected"]));
                    assert_eq!(yours["kind"], "yours");
                    let points = |s: &Value| -> Vec<f64> {
                        s["route"].as_array().unwrap().iter()
                            .flat_map(|p| p.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()))
                            .collect()
                    };
                    let (a, b) = (points(spot), points(yours));
                    assert_eq!(a.len(), b.len());
                    assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-4), "{a:?} {b:?}");
                    assert!(car_route_to_pin(&own, &[], anchor).unwrap_err().contains("already"));
                    own["anchors"][anchor].as_object_mut().unwrap().remove("route_in");
                    assert_eq!(editor_lot_payload(&own, &[]), automatic);
                    pinned += 1;
                }
            }
        }
    }
    assert!(pinned > 40, "{pinned}");
    assert!(authored > 0, "{authored}");
}

// A drive lot: its own route of three waypoints proves as `yours`, drawn whole with its two
// squares; an arc continues it in 30° chords; a failing one is rejected with
// the hint and the whole route it was tried along.
#[test]
fn an_own_route_is_drawn_whole_and_its_arc_bends_under_thirty_degrees() {
    let mut params = json!({"frontage_forward":[0,0,1], "lot_half_extents":[10,15],
        "anchors":[
        {"anchor_type":"parking", "position":[5,0,0], "forward":[0,0,-1],
            "width_m":2.5, "length_m":5.0,
            "route_in":[[0,10],[0,4.0],[2.5,4.2],[5,4.0]]},
        {"anchor_type":"driveway", "position":[0,0,15], "forward":[0,0,-1], "width_m":3.0}],
        "site_surfaces":[{"material":"asphalt",
        "vertices":[[-10,-15],[10,-15],[10,15],[-10,15]]}]});
    let payload = editor_lot_payload(&params, &[]);
    assert_eq!(payload["rejected"], json!([]));
    let spot = &payload["spots"][0];
    assert_eq!((spot["kind"].as_str(), spot["route"].as_array().unwrap().len()), (Some("yours"), 6));
    assert_eq!(spot["envelopes"].as_array().unwrap().len(), 2, "{spot}");
    let (at, arc) = route_arc(&params, 0, true, Some(1), 5.0, 90.0, true).unwrap();
    assert_eq!((at, arc.len()), (2, 4), "a quarter turn in four chords");
    assert!(route_arc(&params, 0, false, None, 5.0, 90.0, true).is_err());
    params["anchors"][0]["route_in"] = json!([[0,10],[2,-2.5]]);
    let rejected = &editor_lot_payload(&params, &[])["rejected"][0];
    assert!(rejected["reason"].as_str().unwrap().ends_with("or choose Back to automatic"), "{rejected}");
    assert_eq!(rejected["route"].as_array().unwrap().len(), 4);
}

// An ordinary 50 m lot facing +z (the right side at x 25, seen from the street) with one 6 m
// freight Driveway named `gate` on the street edge at `x` (`TOOLS-50`).
fn freight_gate_lot(x: f32) -> Value {
    json!({"frontage_forward":[0,0,1], "lot_half_extents":[25,15],
        "anchors":[{"anchor_type":"driveway", "name":"gate", "position":[x,0,15],
            "forward":[0,0,-1], "width_m":6.0, "vehicle_class":"freight"}],
        "site_surfaces":[{"material":"asphalt", "vertices":[[-25,-15],[25,-15],[25,15],[-25,15]]}]})
}

// The side-edge entries of a lot check, as (anchor, level, reason).
fn side_notes(params: &Value) -> Vec<(u64, String, String)> {
    editor_lot_payload(params, &[])["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry.get("level").is_some())
        .inspect(|entry| assert_eq!(entry["blocks"], false, "{entry}"))
        .map(|entry| {
            let text = |key: &str| entry[key].as_str().unwrap().to_owned();
            (entry["anchor"].as_u64().unwrap(), text("level"), text("reason"))
        })
        .collect()
}

#[test]
fn a_freight_driveway_by_a_side_edge_is_warned_of_by_band_on_both_sides() {
    // (distance of the kerb cut or road connection from the side edge, gate centre from that
    // edge, expected level): a cut 3 m from the edge lies in a corner lot's junction (`ZONE-23`);
    // a cut exactly 5.0 m from it touches the mouth and is clear, its connection 8 m from it is
    // same-side only (`PARK-37`), as is one 10 m from it; 15 m and mid-frontage are clear.
    let bands = [
        (6.0, Some("warning")),
        (8.0, Some("note")),
        (10.0, Some("note")),
        (15.0, None),
        (25.0, None),
    ];
    for (side, sign) in [("right", 1.0), ("left", -1.0)] {
        for (centre, level) in bands {
            let notes = side_notes(&freight_gate_lot(sign * (25.0 - centre)));
            match level {
                None => assert!(notes.is_empty(), "{side} {centre}: {notes:?}"),
                Some(level) => {
                    assert_eq!(notes.len(), 1, "{side} {centre}: {notes:?}");
                    let (anchor, found, reason) = &notes[0];
                    assert_eq!((*anchor, found.as_str()), (0, level), "{side} {centre}: {reason}");
                    assert!(reason.starts_with("Truck driveway 'gate' is within"), "{reason}");
                    assert!(reason.contains(&format!("the lot's {side} side")), "{reason}");
                }
            }
        }
    }
    let (_, _, warning) = &side_notes(&freight_gate_lot(19.0))[0];
    assert_eq!(
        warning,
        "Truck driveway 'gate' is within 5 m of the lot's right side (its kerb cut 3.0 m from \
         it): on a corner lot where that side meets a junction the kerb cut lies in the junction, \
         and the game will not build this asset there (ZONE-23)"
    );
    let (_, _, note) = &side_notes(&freight_gate_lot(-15.0))[0];
    assert_eq!(
        note,
        "Truck driveway 'gate' is within 13 m of the lot's left side (its road connection 10.0 m \
         from it): on a corner lot where that side meets a junction, vehicles can only turn right \
         into and out of it (PARK-37)"
    );
    // A car Driveway is not tested (`ZONE-19`), and the notes stay out of the car digest's half.
    let mut car = freight_gate_lot(19.0);
    car["anchors"][0]["vehicle_class"] = json!("car");
    assert!(side_notes(&car).is_empty());
    let params = freight_gate_lot(19.0);
    assert_eq!(editor_payload(&params, &[])["rejected"], json!([]));
}

// The Kuopio `machinery_factory_1`'s lot (from a copy of the installed pack, 2026-11-27): five
// cells by three facing +z, its 6 m truck gate at x 20, its kerb cut 2 m from the right side.
#[test]
fn the_kuopio_machinery_factorys_truck_gate_is_warned_of() {
    let params = json!({"frontage_forward":[0,0,1], "lot_half_extents":[25,15],
        "anchors":[{"anchor_type":"driveway", "name":"truck_gate", "position":[20,0,15],
            "forward":[0,0,-1], "width_m":6.0, "vehicle_class":"freight"}]});
    let notes = side_notes(&params);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].1, "warning");
    let expected = "Truck driveway 'truck_gate' is within 5 m of the lot's right side (its kerb cut 2.0 m";
    assert!(notes[0].2.starts_with(expected), "{}", notes[0].2);
}

// `PARK-39`: the machinery factory's backed-in dock is proven along its authored way in, as the
// editor sends it, so the editor accepts the dock the placed game accepts (the setback version's
// since `BUILD-07` removed the shipped design; its dock's way in is the same quarter turn). Without the bay's
// waypoints and stand (what `editor_params` sent before `TOOLS-52`) its straight strip ends
// behind the yard and the dock reads as rejected: the bug was the test helper's, not the editor's.
#[test]
fn the_factorys_dock_is_proven_along_its_own_way_in() {
    let manifest = crate::assets::test_pack::test_pack_manifest(
        "building.industrial.machinery_factory_1",
    );
    let bounds: Vec<f32> = manifest
        .mesh_parts
        .iter()
        .flat_map(|part| part.imported_bounds.unwrap().concat())
        .collect();
    let params = editor_params(&manifest).unwrap();
    let dock = params["anchors"]
        .as_array()
        .unwrap()
        .iter()
        .position(|a| a["anchor_type"] == "loading_bay")
        .unwrap();
    assert!(params["anchors"][dock]["route_in"].is_array() && params["anchors"][dock]["stand"] == "tail_in");
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(payload["dock_rejected"], json!([]), "{}", payload["dock_rejected"]);
    assert_eq!(payload["docks"][0]["anchor"], json!(dock));
    let mut dropped = params.clone();
    let bay = dropped["anchors"][dock].as_object_mut().unwrap();
    bay.remove("route_in");
    bay.remove("stand");
    let payload = editor_lot_payload(&dropped, &bounds);
    assert_eq!(payload["dock_rejected"][0]["anchor"], json!(dock), "{payload}");
}

// `BUILD-06`: a part's footprint is its wall for the lot check; its box no longer is.
#[test]
fn a_footprint_opens_the_lawn_its_box_covered_and_its_issues_are_reported() {
    let mut params = json!({"anchors":[{"anchor_type":"parking", "position":[0,0,8],
        "forward":[0,0,1], "width_m":2.5, "length_m":5.0},
        {"anchor_type":"driveway", "position":[0,0,-10], "forward":[0,0,1]}],
        "site_surfaces":[{"material":"asphalt", "vertices":[[-20,-20],[20,-20],[20,20],[-20,20]]}],
        "mesh_parts":[{"name":"hall", "position":[0,0,0]}]});
    // The part's box x -5..5, z -2..12 stands over the spot and its way.
    let bounds = [-5.0, 0.0, -2.0, 5.0, 6.0, 12.0];
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(payload["rejected"].as_array().unwrap().len(), 1, "{payload}");
    assert!(payload.get("footprints").is_none() && payload.get("wall_issues").is_none());
    // Its footprint is a shed in the box's south-west corner: the spot is clear.
    params["mesh_parts"][0]["footprint"] = json!([[[-5, -2], [-3, -2], [-3, 0], [-5, 0]]]);
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(payload["rejected"], json!([]), "{payload}");
    assert_eq!(payload["footprints"][0]["rings"][0][2], json!([-3.0, 0.0]));
    // A footprint past its box blocks export; a passage over the open lawn gets a note.
    params["mesh_parts"][0]["footprint"] = json!([[[-5.5, -2], [-3, -2], [-3, 0], [-5, 0]]]);
    params["mesh_parts"][0]["passages"] = json!([{"name":"lawn", "position":[3,0,12],
        "forward":[0,0,-1], "width_m":2.0, "length_m":4.0, "clear_height_m":4.5}]);
    let payload = editor_lot_payload(&params, &bounds);
    let issue = payload["wall_issues"][0]["message"].as_str().unwrap_or_default();
    assert!(issue.contains("leaves the part's bounds"), "{payload}");
    let note = payload["wall_notes"][0]["message"].as_str().unwrap_or_default();
    assert!(note.contains("passage 'lawn' cuts none"), "{payload}");
}

// `TOOLS-53`: round L2's bay 1 of the setback machinery factory, against the hall's east wall
// (its part's box), is rejected along the automatic route; L2 drew its own route by hand. The
// proposal is accepted by the lot check, every bend under 30°, the same twice.
#[test]
fn a_proposed_route_solves_l2s_bay_1() {
    let manifest = crate::assets::test_pack::test_pack_manifest(
        "building.industrial.machinery_factory_1",
    );
    let bounds: Vec<f32> = manifest
        .mesh_parts
        .iter()
        .flat_map(|part| part.imported_bounds.unwrap().concat())
        .collect();
    let mut params = editor_params(&manifest).unwrap();
    let bay = params["anchors"]
        .as_array()
        .unwrap()
        .iter()
        .position(|a| a["name"] == "parking")
        .unwrap();
    assert!(params["anchors"][bay]["route_in"].is_array(), "L2's own route is in the fixture");
    params["anchors"][bay].as_object_mut().unwrap().remove("route_in");
    let payload = editor_lot_payload(&params, &bounds);
    assert_eq!(payload["rejected"][0]["anchor"], json!(bay), "{}", payload["rejected"]);
    let proposal = propose_car_route(&params, &bounds, bay).unwrap();
    assert_eq!(proposal.driveway, "truck_gate");
    let again = propose_car_route(&params, &bounds, bay).unwrap();
    assert_eq!(again.waypoints, proposal.waypoints);
    params["anchors"][bay]["route_in"] = json!(proposal.waypoints);
    let payload = editor_lot_payload(&params, &bounds);
    let rejected = payload["rejected"].as_array().unwrap();
    assert!(!rejected.iter().any(|r| r["anchor"] == json!(bay)), "{rejected:?}");
    let spot = payload["spots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["anchor"] == json!(bay))
        .unwrap();
    assert_eq!(spot["kind"], "yours");
    // No bend of the whole route (connection, waypoints, stop) needs a turn square.
    let route: Vec<Vector2> = spot["route"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Vector2::new(p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32))
        .collect();
    for w in route.windows(3) {
        let bend = (w[1] - w[0]).normalized().dot((w[2] - w[1]).normalized());
        assert!(bend >= 30f32.to_radians().cos(), "{route:?}");
    }
    assert_eq!(spot["envelopes"], json!([]), "{spot}");
    // An accepted spot gets no proposal; nor does one the lot rejects for itself.
    let error = propose_car_route(&params, &bounds, bay).err().unwrap();
    assert!(error.contains("accepted along its own route"), "{error}");
    params["anchors"][bay]["position"] = json!([0, 0, 0]);
    let error = propose_car_route(&params, &bounds, bay).err().unwrap();
    assert!(error.contains("The spot itself is rejected"), "{error}");
}

// `PARK-49`: the log yard module on an 80 m by 60 m lot facing +z: a 16 m gate in at x 30 and one
// out at x -30, a quarter turn of 12 m in 7 chords each way, and between them a lane past a 10 m
// bay of class `combination` whose stop, at x -14, has 32 m of it behind it. The paving is the
// module's own: the two drives and the yard.
fn log_yard() -> Value {
    let gate = |name: &str, x: f32| {
        json!({"anchor_type":"driveway", "name":name, "position":[x,0,30], "forward":[0,0,-1],
            "width_m":16.0, "vehicle_class":"freight"})
    };
    // The quarter turn from the gate's line on to the lane, as the arc helper lays it.
    let arc = [
        [30.0, 18.0], [29.6991, 15.3297], [28.8116, 12.7934], [27.382, 10.5181],
        [25.4819, 8.618], [23.2066, 7.1884], [20.6703, 6.3009], [18.0, 6.0],
    ];
    let out: Vec<_> = arc.iter().rev().map(|p| [-p[0], p[1]]).collect();
    json!({"frontage_forward":[0,0,1], "lot_half_extents":[40,30], "mesh_parts":[],
        "anchors":[
        gate("log_gate_in", 30.0),
        gate("log_gate_out", -30.0),
        {"anchor_type":"loading_bay", "name":"log_lane", "position":[-9,0,6], "forward":[-1,0,0],
            "width_m":3.5, "length_m":10.0, "vehicle_class":"combination",
            "exit":"log_gate_out", "route_in":arc, "route_out":out}],
        "site_surfaces":[
        {"material":"asphalt", "vertices":[[22,20],[38,20],[38,30],[22,30]]},
        {"material":"asphalt", "vertices":[[-38,20],[-22,20],[-22,30],[-38,30]]},
        {"material":"asphalt", "vertices":[[-37,20],[39.2,20],[39.2,-29.15],[28.9,-29.15],
            [28.9,-12],[-37,-12]]}]})
}

// The one rejection of `params`' dock: its reason, and its leg.
fn refused(params: &Value, bounds: &[f32]) -> (String, Value) {
    let payload = editor_lot_payload(params, bounds);
    assert_eq!(payload["docks"], json!([]), "{payload}");
    let rejected = &payload["dock_rejected"][0];
    assert_eq!(rejected["blocks"], true, "{rejected}");
    (rejected["reason"].as_str().unwrap().to_owned(), rejected["leg"].clone())
}

#[test]
fn a_log_yard_proves_for_a_truck_and_trailer() {
    let payload = editor_lot_payload(&log_yard(), &[]);
    assert_eq!(payload["dock_rejected"], json!([]), "{payload}");
    let dock = &payload["docks"][0];
    assert_eq!(dock["class"], "combination");
    assert_eq!(
        (dock["arrive"].as_str(), dock["leave"].as_str()),
        (Some("log_gate_in"), Some("log_gate_out"))
    );
    assert_eq!(dock["envelopes"], json!([]), "it turns on no spot");
    // The same bay of class `freight` proves too, on a truck's row, and says no class.
    let mut truck = log_yard();
    truck["anchors"][2]["vehicle_class"] = json!("freight");
    let payload = editor_lot_payload(&truck, &[]);
    assert_eq!(payload["dock_rejected"], json!([]), "{payload}");
    assert!(payload["docks"][0].get("class").is_none());
}

#[test]
fn a_log_yard_is_refused_with_the_leg_or_part_a_truck_and_trailer_cannot_take() {
    // A gate of 10 m, in or out.
    for (gate, part) in [(0, "the way in from the Driveway"), (1, "the way out through the exit Driveway")] {
        let mut params = log_yard();
        params["anchors"][gate]["width_m"] = json!(10.0);
        let (reason, leg) = refused(&params, &[]);
        assert_eq!(
            reason,
            format!("no way to drive to this spot: {part} passes a 10 m gate: a truck and trailer needs a freight Driveway at least 16 m wide")
                .trim_start_matches(if reason.starts_with("no way") { "" } else { "no way to drive to this spot: " })
        );
        assert!(leg.is_array(), "{reason}");
    }
    // No exit.
    let mut params = log_yard();
    let bay = params["anchors"][2].as_object_mut().unwrap();
    bay.remove("exit");
    bay.remove("route_out");
    let (reason, _) = refused(&params, &[]);
    assert!(reason.contains("never backs, so it needs an exit"), "{reason}");
    // A half circle of 7 m on the way out: 14 chords, each within 15°.
    let mut params = log_yard();
    let mut out = vec![[-18.0, 6.0]];
    out.extend((0..=14).map(|k| {
        let angle = std::f32::consts::PI * k as f32 / 14.0;
        [-23.0 - 7.0 * angle.sin(), 13.0 - 7.0 * angle.cos()]
    }));
    params["anchors"][2]["route_out"] = json!(out);
    let (reason, leg) = refused(&params, &[]);
    assert!(reason.contains("turns on a 7.0 m radius: a truck and trailer needs at least 12 m"), "{reason}");
    assert!(leg.is_array());
    // A way in that comes on to the bay's line 10 m before the stop, 20° askew.
    let mut params = log_yard();
    let (sin, cos) = 20.0_f32.to_radians().sin_cos();
    params["anchors"][2]["route_in"] =
        json!([[-4.0 + 12.0 * cos, 6.0 + 12.0 * sin], [-4.0, 6.0]]);
    let (reason, leg) = refused(&params, &[]);
    assert!(reason.contains("20° off the spot's direction 10.0 m before the stop"), "{reason}");
    assert!(at(&leg[1], [-4.0, 6.0]), "{leg}");
    // A corner on the way out.
    let mut params = log_yard();
    params["anchors"][2]["route_out"] = json!([[-30.0, 6.0]]);
    let (reason, leg) = refused(&params, &[]);
    assert!(reason.contains("bends by 90°"), "{reason}");
    assert!(at(&leg[0], [-30.0, 6.0]), "{leg}");
}

// A gantry over the lane: 4.2 m clear lets a rigid truck under, 4.5 m a truck and trailer too.
#[test]
fn a_log_yards_gantry_is_clear_for_a_truck_and_trailer_from_four_and_a_half_metres() {
    let under = |clear: f32, class: &str| {
        let mut params = log_yard();
        params["anchors"][2]["vehicle_class"] = json!(class);
        params["mesh_parts"] = json!([{"name":"gantry", "position":[5,0,6],
            "rotation_degrees":[0,0,0], "scale":1.0,
            "passages":[{"name":"lane", "position":[2,0,0], "forward":[-1,0,0], "width_m":10.0,
                "length_m":4.0, "clear_height_m":clear, "through":true}]}]);
        (params, [-2.0, 0.0, -7.0, 2.0, 8.0, 7.0])
    };
    let (params, bounds) = under(4.2, "freight");
    assert_eq!(editor_lot_payload(&params, &bounds)["dock_rejected"], json!([]));
    let (params, bounds) = under(4.2, "combination");
    let (reason, _) = refused(&params, &bounds);
    assert!(reason.contains("the way into the spot from waypoint 8 hits the building"), "{reason}");
    assert!(reason.contains("4.5 m high"), "{reason}");
    let (params, bounds) = under(4.5, "combination");
    assert_eq!(editor_lot_payload(&params, &bounds)["dock_rejected"], json!([]));
}
