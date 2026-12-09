// SPDX-License-Identifier: GPL-3.0-or-later

//! The asset editor's parcel page (round P13h): the forms, the door edits with their undo, the
//! doors of the model's facts, dropping the authored site, and the preview following a door.

use super::*;
use crate::assets::AssetManifest;
use crate::assets::authoring::document::Document;
use crate::nodes::sim::asset_export::manifest_document;
use crate::nodes::sim::core::street_scene::{
    DOORS_PACK, TEST_PACK, doors_entries, test_pack_manifest,
};
use std::path::PathBuf;

fn mods() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../godot/tests/mods")
}

// The editor document of a manifest whose parts carry their imported bounds, and those bounds
// as the editor's loaded meshes give them (six floats a part).
fn document(pack: &str, manifest: &AssetManifest) -> (Value, Vec<f32>) {
    let bounds = (manifest.mesh_parts.iter())
        .flat_map(|part| {
            let [lo, hi] = part.imported_bounds.unwrap();
            [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
        })
        .collect();
    let mut params = manifest_document(pack, manifest);
    params["pack_name"] = json!(pack);
    params["pack_author"] = json!("");
    let dir = mods().join(pack).join("assets").join(&manifest.asset_id);
    let colours = crate::assets::authoring::colours::exported_sources(&params, &dir).unwrap();
    (
        json!({"params": params, "sources": [], "colour_sources": colours}),
        bounds,
    )
}

fn doors_asset(id: &str) -> (Value, Vec<f32>) {
    let entries = doors_entries().unwrap();
    let (_, manifest, _) = entries.iter().find(|(_, m, _)| m.asset_id == id).unwrap();
    document(DOORS_PACK, manifest)
}

fn frozen_asset(id: &str) -> (Value, Vec<f32>) {
    document(TEST_PACK, &test_pack_manifest(id))
}

fn anchors(params: &Value) -> &Vec<Value> {
    params["anchors"].as_array().unwrap()
}

fn index_of(params: &Value, kind: &str, name: &str) -> usize {
    anchors(params)
        .iter()
        .position(|a| text(a, "anchor_type") == kind && text(a, "name") == name)
        .unwrap()
}

#[test]
fn the_page_tells_the_forms_apart() {
    // the doors pack is the new form; the frozen pack still carries authored sites
    for (id, recipe) in [
        ("building.residential.house_1", Recipe::House),
        ("building.commercial.grocery_store_1", Recipe::Shop),
        ("building.industrial.machinery_factory_1", Recipe::Industry),
    ] {
        assert_eq!(
            form(&doors_asset(id).0["params"]),
            Form::Generated(recipe),
            "{id}"
        );
        assert_eq!(
            form(&frozen_asset(id).0["params"]),
            Form::Authored(recipe),
            "{id}"
        );
    }
    let (rows, _) = doors_asset("building.residential.rowhouse_1");
    let rows_form = form(&rows["params"]);
    assert!(
        matches!(rows_form, Form::NoRecipe | Form::Generated(_)),
        "the row house: {rows_form:?}"
    );
    let (mine, _) = frozen_asset("building.industrial.coal_mine_1");
    assert_eq!(form(&mine["params"]), Form::Placed);
    assert!(Form::Authored(Recipe::House).site_tools() && Form::Placed.site_tools());
    assert!(!Form::Generated(Recipe::House).site_tools());
    // the page of a placed building says only who lays out its site
    let page = page(&mine, &[], Path::new(""));
    assert_eq!(page["site_tools"], true);
    assert!(page.get("doors").is_none() && page.get("preview").is_none());
}

/// The doors pack's grocery: its doors on the wall with their widths, the plot previewed on the
/// five samples, and no authored site to drop.
#[test]
fn the_page_lists_the_doors_and_previews_the_plot() {
    let (state, bounds) = doors_asset("building.commercial.grocery_store_1");
    let page = page(&state, &bounds, Path::new(""));
    assert_eq!(page["form"], "generated");
    assert_eq!(page["site_tools"], false);
    assert!(page.get("drop").is_none());
    let doors = page["doors"].as_array().unwrap();
    let kinds: Vec<&str> = doors.iter().map(|d| d["kind"].as_str().unwrap()).collect();
    // the facts' staff doors since round P13m: service doors, listed between them
    assert_eq!(
        kinds,
        ["main", "service_door", "service_door", "loading_door"],
        "{page:#}"
    );
    for door in doors {
        assert_eq!(door["ok"], true, "{door:#}");
    }
    let preview = &page["preview"];
    assert!(preview["refusal"].is_null(), "{preview:#}");
    let samples = preview["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 5);
    for sample in samples {
        assert_eq!(sample["placed"], true, "{sample:#}");
        let docks = (sample["anchors"].as_array().unwrap().iter())
            .filter(|a| a["type"] == "loading_bay")
            .count();
        assert_eq!(docks, 1, "{}", sample["name"]);
        // the plot's rectangle stands inside its parcel, drawn in the asset's frame
        let parcel: Vec<[f64; 2]> = serde_json::from_value(sample["parcel"].clone()).unwrap();
        let lot: Vec<[f64; 2]> = serde_json::from_value(sample["lot"].clone()).unwrap();
        for corner in lot {
            assert!(
                inside(&parcel, corner),
                "{}: {corner:?} in {parcel:?}",
                sample["name"]
            );
        }
    }
}

// Whether `p` lies inside `polygon` or within a millimetre of its edge.
fn inside(polygon: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut crossings = false;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]))
            .clamp(0.0, 1.0);
        if (a[0] + d[0] * t - p[0]).hypot(a[1] + d[1] * t - p[1]) < 1e-3 {
            return true;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * d[0] {
            crossings = !crossings;
        }
    }
    crossings
}

/// A door edit is one document command and undoes to the document before it; moving the
/// grocery's loading door moves its dock in the preview.
#[test]
fn a_door_edit_moves_the_plot_and_undoes() {
    let (state, bounds) = doors_asset("building.commercial.grocery_store_1");
    let door = index_of(&state["params"], "loading_door", "loading");
    let mut history = Document::<Value>::default();
    history.reset(state.clone(), true);
    let docks = |state: &Value| -> Vec<Value> {
        let preview = &page(state, &bounds, Path::new(""))["preview"];
        (preview["samples"].as_array().unwrap().iter())
            .map(|s| {
                (s["anchors"].as_array().unwrap().iter())
                    .find(|a| a["type"] == "loading_bay")
                    .map(|a| a["position"].clone())
                    .unwrap_or(Value::Null)
            })
            .collect()
    };
    let before = docks(&state);
    assert_eq!(before.len(), 5);
    // the door slides 2 m along its wall, then back onto it
    let along = |field: &str, by: f64, state: &Value| {
        let position = &anchors(&state["params"])[door]["position"];
        let value = position[if field == "x" { 0 } else { 2 }].as_f64().unwrap() + by;
        edit(
            &state["params"],
            "set",
            Some(door),
            &json!({"field": field, "value": value}),
            &bounds,
            None,
        )
        .unwrap()
    };
    let forward = xz(&anchors(&state["params"])[door]["forward"]);
    let field = if forward[0].abs() > 0.5 { "z" } else { "x" };
    let change = along(field, -2.0, &state);
    assert_eq!(change.set.len(), 1);
    let mut next = state.clone();
    apply(&mut next["params"], &change);
    assert!(history.apply(next.clone(), "Set door".into()));
    let after = docks(&next);
    assert_ne!(before, after, "the dock follows its door");
    assert!(history.undo());
    assert_eq!(history.data(), &state, "undo restores the document");
    assert_eq!(docks(history.data()), before);
}

#[test]
fn doors_are_added_marked_set_and_put_on_their_wall() {
    // a house of one dwelling takes no second entrance; a loading door is always offered
    let (house, bounds) = doors_asset("building.residential.house_1");
    assert!(new_door(&house["params"], "entrance").is_none());
    let door = new_door(&house["params"], "loading_door").unwrap();
    assert_eq!(
        (door["width_m"].as_f64(), text(&door, "vehicle_class")),
        (Some(3.0), "freight")
    );
    // the row house's six dwellings hold six entrances; one less makes room for one
    let (rows, _) = doors_asset("building.residential.rowhouse_1");
    assert!(new_door(&rows["params"], "entrance").is_none());
    let mut fewer = rows["params"].clone();
    let unit = index_of(&fewer, "entrance", "unit_6");
    fewer["anchors"].as_array_mut().unwrap().remove(unit);
    let added = new_door(&fewer, "entrance").unwrap();
    assert_eq!(text(&added, "name"), "dwelling");
    // mark main swaps the names
    let unit = index_of(&rows["params"], "entrance", "unit_2");
    let main = index_of(&rows["params"], "entrance", "main");
    let change = edit(
        &rows["params"],
        "mark_main",
        Some(unit),
        &json!({}),
        &[],
        None,
    )
    .unwrap();
    let mut marked = rows["params"].clone();
    apply(&mut marked, &change);
    assert_eq!(text(&anchors(&marked)[unit], "name"), "main");
    assert_eq!(text(&anchors(&marked)[main], "name"), "unit_2");
    assert!(edit(&marked, "mark_main", Some(unit), &json!({}), &[], None).is_err());
    // facing and width
    let mut params = house["params"].clone();
    params["anchors"].as_array_mut().unwrap().push(door);
    let index = anchors(&params).len() - 1;
    let facing = edit(
        &params,
        "set",
        Some(index),
        &json!({"field": "facing", "value": 91.0}),
        &[],
        None,
    )
    .unwrap();
    assert_eq!(facing.set[0], (index, "forward", json!([1.0, 0.0, 0.0])));
    assert!(
        edit(
            &params,
            "set",
            Some(index),
            &json!({"field": "width_m", "value": 0.0}),
            &[],
            None
        )
        .is_err()
    );
    // the door at the origin is off the wall; put on its wall it stands on it, facing out
    let page_of = |params: &Value| page(&json!({"params": params}), &bounds, Path::new(""));
    let door_of = |page: &Value| {
        page["doors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["anchor"] == index)
            .cloned()
            .unwrap()
    };
    assert_eq!(door_of(&page_of(&params))["ok"], false);
    let change = edit(&params, "to_wall", Some(index), &json!({}), &bounds, None).unwrap();
    apply(&mut params, &change);
    let door = door_of(&page_of(&params));
    assert_eq!(door["ok"], true, "{door:#}");
    let parts = placed_parts(&params, &bounds);
    let point = xz(&anchors(&params)[index]["position"]);
    let out = xz(&anchors(&params)[index]["forward"]);
    let outside = [point[0] + out[0], point[1] + out[1]];
    let inward = [point[0] - out[0], point[1] - out[1]];
    let distance = |p: [f64; 2]| f64::from(wall_distance(&parts, p.map(|v| v as f32)).unwrap());
    assert!(
        distance(outside) > 0.9 && distance(inward) > 0.9,
        "a door faces straight out of its wall"
    );
    // a door needs a target of its kind
    let driveless = edit(
        &params,
        "set",
        Some(index + 1),
        &json!({"field": "x", "value": 1.0}),
        &[],
        None,
    );
    assert!(driveless.is_err());
}

/// "Doors from the model's facts" on the frozen grocery, which carries its authored site and no
/// stated loading door: the facts' goods door comes in as the draft writes it, once.
#[test]
fn doors_come_in_from_the_models_facts() {
    let pack = mods().join(TEST_PACK);
    for id in [
        "building.commercial.grocery_store_1",
        "building.residential.rowhouse_1",
    ] {
        let (state, bounds) = frozen_asset(id);
        let facts = ledger(&state["params"], &pack).unwrap().unwrap();
        let offered = page(&state, &bounds, &pack)["facts"]["count"]
            .as_u64()
            .unwrap();
        let change = edit(
            &state["params"],
            "from_facts",
            None,
            &json!({}),
            &bounds,
            Some(&facts),
        )
        .unwrap();
        assert_eq!(change.push.len() as u64, offered, "{id}");
        assert!(offered > 0, "{id}");
        let mut params = state["params"].clone();
        apply(&mut params, &change);
        // the doors drafted into the doors pack are the ones taken in, where the frozen part
        // stands where the draft puts it
        let (drafted, _) = doors_asset(id);
        for door in &change.push {
            let twin = (anchors(&drafted["params"]).iter())
                .find(|a| a["anchor_type"] == door["anchor_type"] && a["name"] == door["name"])
                .unwrap_or_else(|| panic!("{id}: {door}"));
            assert_eq!(twin["forward"], door["forward"], "{id}");
        }
        assert_eq!(
            page(&json!({"params": params}), &bounds, &pack)["facts"]["count"],
            0,
            "{id}"
        );
        assert!(
            edit(
                &params,
                "from_facts",
                None,
                &json!({}),
                &bounds,
                Some(&facts)
            )
            .is_err()
        );
    }
}

/// Dropping the frozen grocery's authored site: one edit that leaves the new form, its freight
/// loading bay kept as a loading door at the bay's far end, undone by the document.
#[test]
fn dropping_the_authored_site_is_one_edit_that_undoes() {
    let (state, bounds) = frozen_asset("building.commercial.grocery_store_1");
    let params = &state["params"];
    assert!(matches!(form(params), Form::Authored(Recipe::Shop)));
    let page_before = page(&state, &bounds, Path::new(""));
    assert!(
        page_before["drop"]["what"]
            .as_str()
            .unwrap()
            .contains("its loading bays")
    );
    let bay = anchors(params)
        .iter()
        .find(|a| a["anchor_type"] == "loading_bay")
        .unwrap()
        .clone();
    let change = edit(params, "drop_site", None, &json!({}), &bounds, None).unwrap();
    let mut next = state.clone();
    apply(&mut next["params"], &change);
    assert_eq!(form(&next["params"]), Form::Generated(Recipe::Shop));
    let kinds: Vec<&str> = anchors(&next["params"])
        .iter()
        .map(|a| text(a, "anchor_type"))
        .collect();
    assert_eq!(
        kinds.iter().filter(|k| **k == "loading_door").count(),
        1,
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .all(|k| matches!(*k, "entrance" | "loading_door")),
        "{kinds:?}"
    );
    // the door the recipes read from the bay before is the door it reads now, so the plot is
    // the one the asset had on a parcel
    let door = anchors(&next["params"])
        .iter()
        .find(|a| a["anchor_type"] == "loading_door")
        .unwrap();
    let (point, out) = bay_door(&bay);
    assert!(
        (xz(&door["position"])[0] - point[0]).abs() < 1e-4
            && (xz(&door["position"])[1] - point[1]).abs() < 1e-4
    );
    assert_eq!(xz(&door["forward"]), out.map(unit));
    let samples = |state: &Value| page(state, &bounds, Path::new(""))["preview"]["samples"].clone();
    let (before, after) = (samples(&state), samples(&next));
    assert_eq!(before.as_array().map(Vec::len), Some(5), "{before:#}");
    for (a, b) in before
        .as_array()
        .unwrap()
        .iter()
        .zip(after.as_array().unwrap())
    {
        assert_eq!(a["lot"], b["lot"], "{}", a["name"]);
        assert_eq!(a["line"], b["line"], "{}", a["name"]);
    }
    assert!(
        edit(
            &next["params"],
            "drop_site",
            None,
            &json!({}),
            &bounds,
            None
        )
        .is_err()
    );
    let mut history = Document::<Value>::default();
    history.reset(state.clone(), true);
    assert!(history.apply(next, "Drop the authored site".into()));
    assert!(history.undo());
    assert_eq!(history.data(), &state);
}

/// Item 5 of the round: the editor's New asset preset of each land use with a recipe holds no
/// site, so it opens in the new form; a player-placed preset keeps the authored site's tools.
#[test]
fn a_new_spawned_preset_holds_no_site() {
    for (kind, recipe) in [
        ("residential", Recipe::House),
        ("commercial", Recipe::Shop),
        ("industrial", Recipe::Industry),
    ] {
        let preset =
            crate::assets::authoring::conversion(&json!({}), kind, "").unwrap()["document"].clone();
        assert!(authored_site(&preset).is_empty(), "{kind}");
        assert_eq!(form(&preset), Form::Generated(recipe), "{kind}");
    }
    let placed =
        crate::assets::authoring::conversion(&json!({}), "explicit", "").unwrap()["document"]
            .clone();
    assert!(form(&placed).site_tools());
}

/// The drive-in check the editor makes alone (the game's proofs on a straight street flush with
/// the plot's rectangle) passes every place and dock of the doors pack's plots on each sample.
#[test]
fn the_previewed_places_and_docks_pass_the_drive_in_check() {
    for id in [
        "building.residential.house_1",
        "building.commercial.pharmacy_1",
        "building.commercial.grocery_store_1",
        "building.industrial.machinery_factory_1",
        "building.industrial.food_processing_factory_1",
    ] {
        let (state, bounds) = doors_asset(id);
        let page = page(&state, &bounds, Path::new(""));
        for sample in page["preview"]["samples"].as_array().unwrap() {
            assert_eq!(
                sample["proven"], true,
                "{id} {}: {}",
                sample["name"], sample["proof"]
            );
        }
    }
}

/// The drive-in check is not vacuous: a place moved into the building fails it, in words.
#[test]
fn a_place_inside_the_building_fails_the_drive_in_check() {
    let (state, bounds) = doors_asset("building.commercial.grocery_store_1");
    let page = page(&state, &bounds, Path::new(""));
    let sample = &page["preview"]["samples"][0];
    let mut site = json!({"lot": [sample["lot"][0], sample["lot"][2]],
        "anchors": sample["anchors"], "surfaces": sample["surfaces"]});
    assert!(proofs(&state["params"], &bounds, &site).1);
    let place = (site["anchors"].as_array().unwrap().iter())
        .position(|a| a["type"] == "parking")
        .unwrap();
    site["anchors"][place]["position"] = json!([0.0, 0.0, 0.0]);
    let (line, proven) = proofs(&state["params"], &bounds, &site);
    assert!(!proven && line.contains("fails"), "{line}");
}

/// A document that states no front (an editor draft before its frontage is set) is checked with
/// the manifest's default front, +Z, as the game reads it.
#[test]
fn a_document_without_a_front_takes_the_default() {
    let (mut state, bounds) = doors_asset("building.residential.house_1");
    let front = state["params"]["frontage_forward"].clone();
    let proofs_of = |state: &Value| page(state, &bounds, Path::new(""))["preview"]["samples"][0]["proof"].clone();
    let stated = proofs_of(&state);
    state["params"].as_object_mut().unwrap().remove("frontage_forward");
    assert_eq!(front, json!([0.0, 0.0, 1.0]));
    assert_eq!(proofs_of(&state), stated);
}
