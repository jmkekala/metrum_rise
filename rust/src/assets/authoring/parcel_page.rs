// SPDX-License-Identifier: GPL-3.0-or-later

//! The asset editor's page for a building that grows on parcels (`PARCEL-13` round P13h,
//! `docs/parcels.md` sections 21.5 and 21.6): what the building is, its doors with their checks
//! in plain words, its plot on the five sample parcels of `metrum-asset plot`, and the door edits
//! the page makes. Every decision of the page is here; the editor's scripts read [`page`] and
//! draw it, and send [`edit`]'s door commands through the document (`nodes/asset_document`).
//!
//! Who lays out a building's site ([`Form`]): a recipe on a parcel for a land use in `RECIPES`,
//! else the asset's authored site. A spawned asset whose land use has a recipe and which states
//! no site of its own is in the new form: the editor shows none of the authored site's tools for
//! it. One that still carries an authored site (every asset of the installed packs today, which
//! the cell lots read until `PARCEL-12`) keeps those tools and is offered [`edit`]'s explicit
//! `drop_site`. Editor-only and read at an edit's boundary: nothing here runs in a tick.

use super::edits::{rotation_degrees, unique_name};
use super::model_draft::rules;
use super::model_draft::sidecar::{Facts, Role};
use super::model_draft::tenth_mm;
use crate::assets::asset::walls::asset_walls;
use crate::assets::asset::{DOOR_WALL_TOLERANCE_M, MAIN_ENTRANCE, YardPlantKind, wall_distance};
use crate::assets::{MeshPart, ZoneClass};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::Recipe;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;

/// A loading bay's length when it states none: the lot proof's, as `AssetManifest::loading_doors`
/// reads a bay's far end.
const DEFAULT_BAY_LENGTH_M: f64 = 5.0;
/// The width of a loading door the page adds, and of a door read from a bay that states none:
/// the asset tool's `add-anchor loading_door` default (round P13f).
const NEW_LOADING_DOOR_WIDTH_M: f64 = 3.0;

/// The five samples' names in the report's order, with the page's words for them.
const SAMPLE_LABELS: [(&str, &str); 5] = [
    ("plain", "Plain"),
    ("corner", "Corner"),
    ("curved", "Curved street"),
    ("just_large_enough", "Just large enough"),
    ("much_larger", "Much larger"),
];

/// Who lays out a building's site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// A spawned building whose land use has a recipe and which states no site of its own: the
    /// recipe lays out its plot (the new form).
    Generated(Recipe),
    /// A spawned building whose land use has a recipe and which still carries an authored site,
    /// which the cell lots read until `PARCEL-12`.
    Authored(Recipe),
    /// A spawned building whose land use has no recipe: its authored site serves.
    NoRecipe,
    /// A building the player places, or an asset that is no zoned building.
    Placed,
}

impl Form {
    fn key(self) -> &'static str {
        match self {
            Form::Generated(_) => "generated",
            Form::Authored(_) => "authored",
            Form::NoRecipe => "no_recipe",
            Form::Placed => "placed",
        }
    }

    /// Whether the editor shows the authored site's tools: for every form but the new one.
    pub(crate) fn site_tools(self) -> bool {
        !matches!(self, Form::Generated(_))
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default().trim()
}

fn recipe_name(recipe: Recipe) -> &'static str {
    match recipe {
        Recipe::House => "house",
        Recipe::Shop => "shop",
        Recipe::Industry => "industry",
        Recipe::Row => "row house",
    }
}

// The land use of a zoned building's `params`, its density none read as low (as `Recipe::serving`
// reads a manifest), or `None` for any other asset. O(1).
fn land_use(params: &Value) -> Option<LandUse> {
    let zone = match super::kind(params) {
        "residential" => ZoneClass::Residential,
        "commercial" => ZoneClass::Commercial,
        "industrial" => ZoneClass::Industrial,
        _ => return None,
    };
    let density = match text(params, "density") {
        "" => "low",
        density => density,
    };
    LandUse::of(zone, density)
}

/// What of an authored site the document `params` states, in the page's words: its Driveways,
/// places, loading bays, paving, planting, yard hedge, corner side and the entrance's street. The
/// lot's cells are not counted: every spawned asset keeps them until `PARCEL-12`. O(anchors +
/// surfaces).
pub(crate) fn authored_site(params: &Value) -> Vec<&'static str> {
    let anchors = params["anchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let any = |kind: &str| anchors.iter().any(|a| text(a, "anchor_type") == kind);
    let surfaces = params["site_surfaces"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let planting = |s: &Value| YardPlantKind::from_name(text(s, "material")).is_some();
    let mut found = Vec::new();
    for (present, words) in [
        (any("driveway"), "its Driveways"),
        (any("parking"), "its parking places"),
        (any("loading_bay"), "its loading bays"),
        (surfaces.iter().any(|s| !planting(s)), "its paving"),
        (surfaces.iter().any(planting), "its planting areas"),
        (
            !matches!(text(params, "yard_hedge"), "" | "none"),
            "its yard hedge",
        ),
        (!text(params, "corner_side").is_empty(), "its corner side"),
        (
            anchors.iter().any(|a| !text(a, "street").is_empty()),
            "its entrance's street",
        ),
    ] {
        if present {
            found.push(words);
        }
    }
    found
}

/// Who lays out the site of the document `params` (`docs/parcels.md` section 21.6). O(anchors +
/// surfaces).
pub(crate) fn form(params: &Value) -> Form {
    if text(params, "placement_mode") == "explicit" {
        return Form::Placed;
    }
    let Some(land_use) = land_use(params) else {
        return if matches!(
            super::kind(params),
            "residential" | "commercial" | "industrial"
        ) {
            Form::NoRecipe
        } else {
            Form::Placed
        };
    };
    match Recipe::of_land_use(land_use) {
        None => Form::NoRecipe,
        Some(recipe) if authored_site(params).is_empty() => Form::Generated(recipe),
        Some(recipe) => Form::Authored(recipe),
    }
}

// The page's first line: who lays out the site.
fn form_line(form: Form) -> String {
    match form {
        Form::Generated(recipe) => format!(
            "On a parcel the {} recipe lays out its plot from what it is and its doors.",
            recipe_name(recipe)
        ),
        Form::Authored(recipe) => format!(
            "On a parcel the {} recipe lays out its plot; on a lot of whole cells it still uses its authored site, edited with the site tools below.",
            recipe_name(recipe)
        ),
        Form::NoRecipe => {
            "No recipe serves its land use yet: its authored site serves, edited with the site tools below."
                .into()
        }
        Form::Placed => "Placed by the player: its authored site serves.".into(),
    }
}

// The land use in words, and the front.
fn what(params: &Value) -> Value {
    let density = match text(params, "density") {
        "" => "low",
        density => density,
    };
    let land_use = format!("{}, {density} density", capitalised(super::kind(params)));
    let front = &params["frontage_forward"];
    let axis = |v: &Value| v.as_f64().unwrap_or(0.0);
    let (x, z) = if front.is_array() {
        (axis(&front[0]), axis(&front[2]))
    } else {
        (0.0, 1.0)
    };
    let side = match (x.round() as i32, z.round() as i32) {
        _ if (x.abs() - 1.0).abs() > 1e-3 && (z.abs() - 1.0).abs() > 1e-3 => {
            format!("({x:.3}, {z:.3})")
        }
        (1, 0) => "+X".into(),
        (-1, 0) => "-X".into(),
        (0, -1) => "-Z".into(),
        _ => "+Z".into(),
    };
    json!({
        "land_use": land_use,
        "front": format!("Front: the model's {side} side faces the street."),
    })
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

// The document's mesh parts placed, each with its imported bounds (six floats a part; a box of no
// plan area for none), as Validate & export places them. O(parts).
fn placed_parts(params: &Value, part_bounds: &[f32]) -> Vec<MeshPart> {
    (params["mesh_parts"].as_array().into_iter().flatten())
        .enumerate()
        .map(|(index, part)| {
            let mut placed = super::export_issues::placed_part(part);
            if let Some(b) = part_bounds.get(index * 6..index * 6 + 6)
                && b[3] - b[0] >= 0.001
                && b[5] - b[2] >= 0.001
            {
                placed.imported_bounds = Some([[b[0], b[1], b[2]], [b[3], b[4], b[5]]]);
            }
            placed
        })
        .collect()
}

fn households(params: &Value) -> u64 {
    params["household_capacity"]
        .as_f64()
        .unwrap_or(0.0)
        .max(0.0) as u64
}

fn is_main(anchor: &Value) -> bool {
    text(anchor, "anchor_type") == "entrance" && text(anchor, "name") == MAIN_ENTRANCE
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value[key].as_f64().filter(|v| v.is_finite())
}

fn xz(value: &Value) -> [f64; 2] {
    [
        value[0].as_f64().unwrap_or(0.0),
        value[2].as_f64().unwrap_or(0.0),
    ]
}

// The plan check of a door at `point`: on the wall within the tolerance, else how far off.
fn wall_line(parts: &[MeshPart], point: [f64; 2]) -> (String, bool) {
    match wall_distance(parts, point.map(|v| v as f32)) {
        Some(d) if d <= DOOR_WALL_TOLERANCE_M => ("On the building's wall.".into(), true),
        Some(d) => (
            format!(
                "{d:.2} m off the building's wall: a door stands on its wall, within {DOOR_WALL_TOLERANCE_M} m. Put it on its wall."
            ),
            false,
        ),
        None => (
            "No wall to stand on: the model has no imported bounds yet.".into(),
            false,
        ),
    }
}

// The far end of a loading bay, where the recipes read its door, and the direction out of it.
fn bay_door(bay: &Value) -> ([f64; 2], [f64; 2]) {
    let length = number(bay, "length_m").unwrap_or(DEFAULT_BAY_LENGTH_M);
    let (p, f) = (xz(&bay["position"]), xz(&bay["forward"]));
    ([p[0] + f[0] * length, p[1] + f[1] * length], [-f[0], -f[1]])
}

fn freight(anchor: &Value) -> bool {
    matches!(text(anchor, "vehicle_class"), "" | "freight")
}

// The doors list: each entrance, service door and loading door (or, with none stated, each freight
// loading bay read as one), with its checks. O(doors × parts × wall points).
fn doors(params: &Value, parts: &[MeshPart]) -> Vec<Value> {
    let anchors = params["anchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let stated = anchors
        .iter()
        .any(|a| text(a, "anchor_type") == "loading_door");
    let least = f64::from(crate::assets::asset::validation::min_loading_door_width_m());
    let mut out = Vec::new();
    for (index, anchor) in anchors.iter().enumerate() {
        let name = text(anchor, "name");
        let (kind, label, point) = match text(anchor, "anchor_type") {
            "entrance" if name == MAIN_ENTRANCE => {
                ("main", "Main entrance".to_owned(), xz(&anchor["position"]))
            }
            "entrance" => (
                "entrance",
                format!("Entrance {name}"),
                xz(&anchor["position"]),
            ),
            "loading_door" => (
                "loading_door",
                format!("Loading door {name}"),
                xz(&anchor["position"]),
            ),
            "service_door" => (
                "service_door",
                format!("Service door {name}"),
                xz(&anchor["position"]),
            ),
            "loading_bay" if !stated && freight(anchor) => (
                "loading_bay",
                format!("Loading bay {name}, read as a loading door at its far end"),
                bay_door(anchor).0,
            ),
            _ => continue,
        };
        let (wall, mut ok) = wall_line(parts, point);
        let mut lines = vec![wall];
        if kind == "loading_door" {
            let width = number(anchor, "width_m").unwrap_or(0.0);
            if width >= least {
                lines.push(format!("{width:.2} m wide."));
            } else {
                lines.push(format!(
                    "{width:.2} m wide: a truck's tail needs at least {least:.1} m."
                ));
                ok = false;
            }
        }
        // A bay read as a door is edited with the site tools; the page edits stated doors.
        out.push(
            json!({"anchor": index, "kind": kind, "label": label, "lines": lines, "ok": ok,
            "editable": kind != "loading_bay", "width": kind == "loading_door",
            "can_mark_main": kind == "entrance"}),
        );
    }
    out
}

// The lines about the doors together: the main entrance, the entrances against the dwellings,
// the loading doors against the land use. Each `{text, ok}`.
fn door_summary(params: &Value, doors: &[Value]) -> Vec<Value> {
    let count = |kind: &str| doors.iter().filter(|d| d["kind"] == kind).count();
    let mut lines = Vec::new();
    let mut line = |text: String, ok: bool| lines.push(json!({"text": text, "ok": ok}));
    let entrances = count("main") + count("entrance");
    if count("main") == 0 {
        line("No main entrance: add one on the model.".into(), false);
    }
    let kind = super::kind(params);
    if kind == "residential" {
        let dwellings = households(params);
        if dwellings < 2 && entrances > 1 {
            line(
                "A building of one dwelling states one entrance, the main one.".into(),
                false,
            );
        } else if dwellings >= 2 && entrances > dwellings as usize {
            line(
                format!("{entrances} entrances for {dwellings} dwellings: at most one a dwelling."),
                false,
            );
        } else if dwellings >= 2 {
            line(
                format!("{entrances} of {dwellings} dwellings have an entrance of their own."),
                true,
            );
        }
        if count("loading_door") > 0 {
            line(
                "A home's loading door is read by no recipe: the house recipe makes no dock."
                    .into(),
                true,
            );
        }
    } else if count("loading_door") + count("loading_bay") == 0 {
        line(
            "No loading door: its goods are delivered at the kerb.".into(),
            true,
        );
    }
    lines
}

// The part that shows the model of `facts`: the one whose LOD0 file is the sidecar's, else the
// first, as "Loading bay at vehicle door" picks it. O(parts).
fn facts_part(params: &Value, facts: &Facts) -> usize {
    let file = facts
        .lods
        .first()
        .map(|lod| lod.file.as_str())
        .unwrap_or_default();
    (params["mesh_parts"].as_array().into_iter().flatten())
        .position(|part| part["lods"][0]["file"].as_str() == Some(file))
        .unwrap_or(0)
}

/// The doors the draft's rule (round P13f: R4 for the main entrance, `rules::other_doors` for the
/// dwellings' entrances and a workplace's loading doors) writes from the model's `facts` that the
/// document `params` does not state, in the document's frame: each door's part-local point
/// turned by its part's transform, at ground level, to 0.1 mm. A door is stated when the
/// document holds an anchor of its type and name (any main entrance for the main door).
/// O(doors × anchors).
pub(crate) fn doors_from_facts(params: &Value, facts: &Facts) -> Vec<Value> {
    let role = Role {
        pack_id: String::new(),
        asset_id: String::new(),
        display_name: String::new(),
        zone_type: text(params, "zone_type").to_owned(),
        density: match text(params, "density") {
            "" => "low".to_owned(),
            density => density.to_owned(),
        },
        level: 1,
        economy_profile: None,
        asset_set: None,
        lot_cells: None,
    };
    let mut drafted: Vec<Value> = facts
        .main_door()
        .map(|door| rules::entrance([0.0; 3], door))
        .into_iter()
        .collect();
    drafted.extend(rules::other_doors(facts, &role, [0.0; 3]).0);
    let parts = params["mesh_parts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let transform = parts
        .get(facts_part(params, facts))
        .map(|part| super::export_issues::placed_part(part).local_transform())
        .unwrap_or(glam::Affine3A::IDENTITY);
    let anchors = params["anchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let stated = |door: &Value| {
        anchors.iter().any(|a| {
            text(a, "anchor_type") == text(door, "anchor_type")
                && text(a, "name") == text(door, "name")
        })
    };
    let vector = |v: &Value| {
        glam::Vec3::new(
            v[0].as_f64().unwrap_or(0.0) as f32,
            0.0,
            v[2].as_f64().unwrap_or(0.0) as f32,
        )
    };
    drafted
        .into_iter()
        .filter(|door| !stated(door))
        .map(|mut door| {
            let point = transform.transform_point3(vector(&door["position"]));
            let out = transform
                .transform_vector3(vector(&door["forward"]))
                .normalize_or_zero();
            door["position"] = json!([
                tenth_mm(f64::from(point.x)),
                0.0,
                tenth_mm(f64::from(point.z))
            ]);
            door["forward"] = json!([unit(f64::from(out.x)), 0.0, unit(f64::from(out.z))]);
            door
        })
        .collect()
}

// A direction's component to a millionth, without a negative zero.
fn unit(v: f64) -> f64 {
    (v * 1e6).round() / 1e6 + 0.0
}

// The offer of the doors of the model's facts: how many the document does not state, and a
// line. `facts` is the asset's model draft ledger, if its pack keeps one.
fn facts_offer(params: &Value, facts: Option<Result<Facts, String>>) -> Value {
    match facts {
        None => json!({"count": 0, "line": ""}),
        Some(Err(error)) => {
            json!({"count": 0, "line": format!("The model's facts cannot be read: {error}")})
        }
        Some(Ok(facts)) => {
            let doors = doors_from_facts(params, &facts);
            let names: Vec<&str> = doors.iter().map(|d| text(d, "name")).collect();
            let line = if names.is_empty() {
                "It states every door of the model's facts.".to_owned()
            } else {
                format!(
                    "The model's facts hold {} door(s) it does not state: {}.",
                    names.len(),
                    names.join(", ")
                )
            };
            json!({"count": names.len(), "line": line})
        }
    }
}

/// The asset's model draft ledger in `pack` (`<pack>/model_sources/<asset_id>.json`): `None`
/// without one or without a pack.
pub(crate) fn ledger(params: &Value, pack: &Path) -> Option<Result<Facts, String>> {
    let id = text(params, "asset_id");
    if pack.as_os_str().is_empty() || id.is_empty() {
        return None;
    }
    super::model_draft::sidecar::read_ledger(pack, id).transpose()
}

// The editor's lot check (`editor_lot_payload`: the game's drive-in proofs of each place and dock
// on an assumed straight street flush with the lot, `PARK-18`, `PARK-19`) over a generated
// `site`: its anchors and paving with the document's parts, `R` recentred on the origin, its
// front edge the street's. The game proves a placed plot against its real street
// (`parking::lots::lot_proof`), which needs the world; this is the check the editor can make
// alone. Returns the line and whether every place and dock passes. O(the lot check).
fn proofs(params: &Value, part_bounds: &[f32], site: &Value) -> (String, bool) {
    let lot = &site["lot"];
    let at = |i: usize, c: usize| lot[i][c].as_f64().unwrap_or(0.0);
    let centre = [(at(0, 0) + at(1, 0)) * 0.5, (at(0, 1) + at(1, 1)) * 0.5];
    let shift = |p: &Value| {
        json!([
            p[0].as_f64().unwrap_or(0.0) - centre[0],
            p[1].clone(),
            p[2].as_f64().unwrap_or(0.0) - centre[1]
        ])
    };
    let shift2 = |p: &Value| {
        json!([
            p[0].as_f64().unwrap_or(0.0) - centre[0],
            p[1].as_f64().unwrap_or(0.0) - centre[1]
        ])
    };
    let anchors: Vec<Value> = (site["anchors"].as_array().into_iter().flatten())
        .map(|a| {
            let mut anchor = json!({"anchor_type": a["type"], "name": a["name"], "position": shift(&a["position"]),
                "forward": a["forward"], "width_m": a["width_m"], "length_m": a["length_m"],
                "vehicle_class": a["vehicle_class"]});
            if a["stand"].is_string() {
                anchor["stand"] = a["stand"].clone();
            }
            anchor
        })
        .collect();
    let surfaces: Vec<Value> = (site["surfaces"].as_array().into_iter().flatten())
        .map(|s| json!({"material": s["material"], "name": s["name"], "setback": s["setback"],
            "vertices": (s["vertices"].as_array().into_iter().flatten()).map(shift2).collect::<Vec<_>>()}))
        .collect();
    let parts: Vec<Value> = (params["mesh_parts"].as_array().into_iter().flatten())
        .map(|part| {
            let mut part = part.clone();
            part["position"] = shift(&part["position"]);
            part
        })
        .collect();
    // The manifest's default front, +Z, where the document states none (the lot check reads a
    // present key as the front, and normalises it).
    let front = match xz(&params["frontage_forward"]) {
        [x, z] if x.hypot(z) > 1e-6 => json!([x, 0.0, z]),
        _ => json!([0.0, 0.0, 1.0]),
    };
    let lot_params = json!({"anchors": anchors, "site_surfaces": surfaces, "mesh_parts": parts,
        "frontage_forward": front,
        "lot_half_extents": [(at(1, 0) - at(0, 0)) * 0.5, (at(1, 1) - at(0, 1)) * 0.5]});
    let payload =
        crate::simulation::parking::validation::editor_lot_payload(&lot_params, part_bounds);
    let count = |kind: &str| anchors.iter().filter(|a| a["anchor_type"] == kind).count();
    let mut failed = Vec::new();
    for key in ["rejected", "dock_rejected"] {
        for rejected in payload[key].as_array().into_iter().flatten() {
            if rejected["blocks"] == false {
                continue;
            }
            let index = rejected["anchor"].as_u64().unwrap_or(0) as usize;
            let name = anchors.get(index).map_or("", |a| text(a, "name"));
            failed.push(format!("{name}: {}", text(rejected, "reason")));
        }
    }
    if failed.is_empty() {
        let line = format!(
            "The drive-in check on a straight street passes its {} place(s) and {} dock(s).",
            count("parking"),
            count("loading_bay")
        );
        (line, true)
    } else {
        (
            format!(
                "The drive-in check on a straight street fails {}.",
                failed.join("; ")
            ),
            false,
        )
    }
}

// The plot preview: the recipe rectangle and each sample's plot in the asset's frame, or the
// refusal in words. O(`document_report`).
fn preview(state: &Value, part_bounds: &[f32]) -> Value {
    let params = &state["params"];
    let report = match crate::assets::cli::plot::document_report(
        state.clone(),
        part_bounds.to_vec(),
    ) {
        Ok(report) => report,
        Err(words) => {
            return json!({"refusal": format!("No plot until it exports: {words}"), "samples": []});
        }
    };
    if let Some(words) = report["refusal"].as_str() {
        return json!({"refusal": format!("The recipe refuses it: {words}"), "samples": []});
    }
    let need = &report["need"];
    let metres = |key: &str| need[key].as_f64().unwrap_or(0.0) / 1000.0;
    let samples: Vec<Value> = (report["samples"].as_array().into_iter().flatten())
        .map(|sample| {
            let name = text(sample, "name");
            let label = (SAMPLE_LABELS.iter())
                .find(|(key, _)| *key == name)
                .map_or(name, |(_, label)| *label);
            if sample["verdict"] != "placed" {
                return json!({"name": name, "label": label, "placed": false,
                    "line": format!("{label}: refused, {}.", text(sample, "refusal"))});
            }
            let site = &sample["site"];
            let anchors = site["anchors"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let count = |kind: &str| anchors.iter().filter(|a| a["type"] == kind).count();
            let lot = &site["lot"];
            let corner = |a: usize, b: usize| json!([lot[a][0], lot[b][1]]);
            let (proof, proven) = proofs(params, part_bounds, site);
            json!({
                "proof": proof, "proven": proven,
                "name": name, "label": label, "placed": true,
                "line": format!("{label}: {} place(s), {} dock(s), {} paved surface(s).",
                    count("parking"), count("loading_bay"),
                    site["surfaces"].as_array().map_or(0, Vec::len)),
                "parcel": sample["parcel_local"],
                "front": sample["front"],
                "lot": [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)],
                "surfaces": site["surfaces"],
                "anchors": site["anchors"],
                "door_way": site["door_way"],
                "stop_ways": (site["stop_ways"].as_array().into_iter().flatten())
                    .map(|way| way["way"].clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "recipe": report["recipe"],
        "need": format!("Its plot needs {:.2} × {:.2} m (the recipe rectangle).", metres("width_mm"), metres("depth_mm")),
        "refusal": Value::Null,
        "samples": samples,
    })
}

/// The page for the editor document `state` (`params`, `sources`), its parts' imported bounds
/// `part_bounds` (six floats a part) and the pack folder `pack` holding its model draft ledger
/// (empty for none): `{form, site_tools, line}` and, for a spawned building, `what` (land use and
/// front in words), `doors` (`[{anchor, kind, label, lines, ok, editable, width, can_mark_main}]`),
/// `door_lines` (`[{text, ok}]`), `facts` (`{count, line}`), `add` (`{entrance, loading_door}`),
/// `drop` (the authored site's words, for the old form) and, where a
/// recipe serves, `preview` (`{need, refusal, samples: [{name, label, placed, line, parcel, front,
/// lot, surfaces, anchors, door_way, stop_ways}]}`, asset-local metres). Made once a document
/// edit: O(doors × walls + the ledger + `document_report`).
pub(crate) fn page(state: &Value, part_bounds: &[f32], pack: &Path) -> Value {
    let params = &state["params"];
    let form = form(params);
    let mut out =
        json!({"form": form.key(), "site_tools": form.site_tools(), "line": form_line(form)});
    if form == Form::Placed {
        return out;
    }
    let parts = placed_parts(params, part_bounds);
    let doors = doors(params, &parts);
    out["what"] = what(params);
    out["door_lines"] = json!(door_summary(params, &doors));
    out["doors"] = json!(doors);
    out["facts"] = facts_offer(params, ledger(params, pack));
    // What the page offers to add: a dwelling's entrance while a dwelling has none, and a
    // loading door on a workplace (a home's is read by no recipe).
    out["add"] = json!({
        "entrance": new_door(params, "entrance").is_some(),
        "loading_door": matches!(super::kind(params), "commercial" | "industrial"),
    });
    if let Form::Authored(_) = form {
        out["drop"] = json!({
            "what": format!("Drops {} from this asset, as one edit you can undo; a freight loading bay is kept as a loading door at its far end.",
                authored_site(params).join(", ")),
            "after": "On a lot of whole cells it then stands as a building without a site: its door on the street, its cars and its goods at the kerb.",
        });
    }
    if matches!(form, Form::Generated(_) | Form::Authored(_)) {
        out["preview"] = preview(state, part_bounds);
    }
    out
}

/// One door edit of the page, as changes to the document's `params`: anchor fields set or
/// removed, anchors deleted and appended, top-level keys set or removed, and the anchor to
/// select after it. The bridge applies it to the document's dictionaries key by key, so nothing
/// the edit does not name is rewritten; [`apply`] applies it to JSON.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct DoorEdit {
    pub(crate) set: Vec<(usize, &'static str, Value)>,
    pub(crate) unset: Vec<(usize, &'static str)>,
    pub(crate) delete: Vec<usize>,
    pub(crate) push: Vec<Value>,
    pub(crate) keys: Vec<(&'static str, Option<Value>)>,
    /// The anchor index to select once the edit is applied.
    pub(crate) select: Option<usize>,
}

/// [`DoorEdit`] applied to JSON `params`, in the bridge's order: fields, then deletions (highest
/// index first), then appended anchors, then keys. The tests' mirror of the bridge's. O(anchors).
#[cfg(test)]
pub(crate) fn apply(params: &mut Value, edit: &DoorEdit) {
    let mut anchors = params["anchors"].as_array().cloned().unwrap_or_default();
    for (index, key, value) in &edit.set {
        anchors[*index][*key] = value.clone();
    }
    for (index, key) in &edit.unset {
        if let Some(anchor) = anchors[*index].as_object_mut() {
            anchor.remove(*key);
        }
    }
    let mut delete = edit.delete.clone();
    delete.sort_unstable_by(|a, b| b.cmp(a));
    for index in delete {
        anchors.remove(index);
    }
    anchors.extend(edit.push.iter().cloned());
    params["anchors"] = json!(anchors);
    for (key, value) in &edit.keys {
        match value {
            Some(value) => params[*key] = value.clone(),
            None => {
                if let Some(object) = params.as_object_mut() {
                    object.remove(*key);
                }
            }
        }
    }
}

/// A new door of `kind` for the create command: a `loading_door` (on the frontage, 3 m wide,
/// freight) or, beside the main entrance of a building of several dwellings that are not all
/// served, a dwelling's `entrance` named `dwelling`, `dwelling 2`, … `None` for an entrance the
/// building may not have another of (the create command's own refusal then stands). O(anchors).
pub(crate) fn new_door(params: &Value, kind: &str) -> Option<Value> {
    let front = if params["frontage_forward"].is_array() {
        params["frontage_forward"].clone()
    } else {
        json!([0.0, 0.0, 1.0])
    };
    let anchors = params["anchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    match kind {
        "loading_door" => Some(
            json!({"anchor_type": "loading_door", "name": "loading door",
            "position": [0.0, 0.0, 0.0], "forward": front,
            "width_m": NEW_LOADING_DOOR_WIDTH_M, "vehicle_class": "freight"}),
        ),
        "entrance" => {
            let entrances = anchors
                .iter()
                .filter(|a| text(a, "anchor_type") == "entrance")
                .count();
            let dwellings = households(params) as usize;
            if !anchors.iter().any(is_main) || dwellings < 2 || entrances >= dwellings {
                return None;
            }
            let mut names: HashSet<String> = (anchors.iter())
                .filter(|a| text(a, "anchor_type") == "entrance")
                .map(|a| text(a, "name").to_owned())
                .collect();
            Some(
                json!({"anchor_type": "entrance", "name": unique_name("dwelling", &mut names),
                "position": [0.0, 0.0, 0.0], "forward": front}),
            )
        }
        _ => None,
    }
}

// The nearest point on the building's outer walls to `point` and the direction out of that wall:
// each part's footprint ring 0, else its plan box, each wound positively, so the outward normal
// of an edge `a b` is `(dz, -dx)`. O(parts × wall points).
fn nearest_wall(parts: &[MeshPart], point: [f64; 2]) -> Option<([f64; 2], [f64; 2])> {
    let walls = asset_walls(parts, [0.0; 2])?;
    let rings: Vec<&[[f32; 2]]> = if walls.has_footprint() {
        walls.outer_rings().collect()
    } else {
        walls.boxes().collect()
    };
    let mut best: Option<(f64, [f64; 2], [f64; 2])> = None;
    for ring in rings {
        for i in 0..ring.len() {
            let (a, b) = (
                ring[i].map(f64::from),
                ring[(i + 1) % ring.len()].map(f64::from),
            );
            let d = [b[0] - a[0], b[1] - a[1]];
            let length2 = d[0] * d[0] + d[1] * d[1];
            if length2 <= 1e-12 {
                continue;
            }
            let t =
                (((point[0] - a[0]) * d[0] + (point[1] - a[1]) * d[1]) / length2).clamp(0.0, 1.0);
            let q = [a[0] + d[0] * t, a[1] + d[1] * t];
            let distance = (q[0] - point[0]).hypot(q[1] - point[1]);
            if best.is_none_or(|(least, _, _)| distance < least) {
                let length = length2.sqrt();
                best = Some((distance, q, [d[1] / length, -d[0] / length]));
            }
        }
    }
    best.map(|(_, q, out)| (q, out))
}

fn number_arg(args: &Value, key: &str) -> Result<f64, String> {
    args[key]
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("Expected a number for {key}"))
}

/// One door edit of the page on the document `params` (`docs/parcels.md` section 21.6), `op`:
/// - `mark_main`: entrance `target` becomes the main one, the main one taking its name;
/// - `set`: of door `target`, `field` `x` or `z` (its position), `facing` (degrees, as the
///   editor's rotation, cardinal within 4°) or `width_m` (a loading door's) to `value`;
/// - `to_wall`: door `target` onto the nearest point of the building's outer wall, facing out of
///   it (the parts' bounds `part_bounds`);
/// - `from_facts`: the doors of the model's `facts` the document does not state (the draft's
///   rule, [`doors_from_facts`]);
/// - `drop_site`: the authored site of a spawned asset whose land use has a recipe: its
///   Driveways, places and loading bays (each freight bay kept as a loading door at its far end
///   when the asset states none, as `AssetManifest::loading_doors` reads it), paving, planting,
///   yard hedge, corner side and the entrance's street. The lot's cells stay (`PARCEL-12`).
///
/// A door is an `entrance`, a `service_door` or a `loading_door`. Refused, with the reason, when
/// the edit does not apply. O(anchors + walls), once an edit.
pub(crate) fn edit(
    params: &Value,
    op: &str,
    target: Option<usize>,
    args: &Value,
    part_bounds: &[f32],
    facts: Option<&Facts>,
) -> Result<DoorEdit, String> {
    let anchors = params["anchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let door = || {
        let index = target.ok_or("Select a door first")?;
        let anchor = anchors
            .get(index)
            .ok_or("The selected door no longer exists")?;
        match text(anchor, "anchor_type") {
            "entrance" | "loading_door" | "service_door" => Ok((index, anchor)),
            _ => Err("Select an entrance, a service door or a loading door".to_owned()),
        }
    };
    let mut out = DoorEdit {
        select: target,
        ..DoorEdit::default()
    };
    match op {
        "mark_main" => {
            let (index, anchor) = door()?;
            if text(anchor, "anchor_type") != "entrance" {
                return Err("Only an entrance can be the main entrance".into());
            }
            if is_main(anchor) {
                return Err("This is already the main entrance".into());
            }
            out.set.push((index, "name", json!(MAIN_ENTRANCE)));
            if let Some(main) = anchors.iter().position(is_main) {
                out.set.push((main, "name", json!(text(anchor, "name"))));
            }
        }
        "set" => {
            let (index, anchor) = door()?;
            let value = number_arg(args, "value")?;
            match text(args, "field") {
                field @ ("x" | "z") => {
                    let mut position = anchor["position"].clone();
                    position[if field == "x" { 0 } else { 2 }] = json!(tenth_mm(value));
                    out.set.push((index, "position", position));
                }
                "facing" => {
                    let yaw = f64::from(rotation_degrees(value as f32)).to_radians();
                    out.set.push((
                        index,
                        "forward",
                        json!([unit(yaw.sin()), 0.0, unit(yaw.cos())]),
                    ));
                }
                "width_m" if text(anchor, "anchor_type") == "loading_door" => {
                    if value <= 0.0 {
                        return Err("A door's width must be greater than zero".into());
                    }
                    out.set.push((index, "width_m", json!(value)));
                }
                _ => return Err("Unsupported door field".into()),
            }
        }
        "to_wall" => {
            let (index, anchor) = door()?;
            let parts = placed_parts(params, part_bounds);
            let (point, outward) = nearest_wall(&parts, xz(&anchor["position"]))
                .ok_or("The model has no imported bounds yet: there is no wall to stand on")?;
            let y = anchor["position"][1].as_f64().unwrap_or(0.0);
            out.set.push((
                index,
                "position",
                json!([tenth_mm(point[0]), y, tenth_mm(point[1])]),
            ));
            out.set.push((
                index,
                "forward",
                json!([unit(outward[0]), 0.0, unit(outward[1])]),
            ));
        }
        "from_facts" => {
            let facts = facts.ok_or("This asset's pack keeps no model facts for it")?;
            out.push = doors_from_facts(params, facts);
            if out.push.is_empty() {
                return Err("It already states every door of the model's facts".into());
            }
            out.select = Some(anchors.len() + out.push.len() - 1);
        }
        "drop_site" => {
            if !matches!(form(params), Form::Authored(_)) {
                return Err(
                    "Only a spawned building whose land use has a recipe drops its authored site"
                        .into(),
                );
            }
            let stated = anchors
                .iter()
                .any(|a| text(a, "anchor_type") == "loading_door");
            let mut names: HashSet<String> = (anchors.iter())
                .filter(|a| text(a, "anchor_type") == "loading_door")
                .map(|a| text(a, "name").to_owned())
                .collect();
            for (index, anchor) in anchors.iter().enumerate() {
                match text(anchor, "anchor_type") {
                    "driveway" | "parking" => out.delete.push(index),
                    "loading_bay" => {
                        out.delete.push(index);
                        if !stated && freight(anchor) {
                            let (point, outward) = bay_door(anchor);
                            out.push.push(json!({"anchor_type": "loading_door",
                                "name": unique_name(text(anchor, "name"), &mut names),
                                "position": [tenth_mm(point[0]), 0.0, tenth_mm(point[1])],
                                "forward": [unit(outward[0]), 0.0, unit(outward[1])],
                                "width_m": number(anchor, "width_m").unwrap_or(NEW_LOADING_DOOR_WIDTH_M),
                                "vehicle_class": "freight"}));
                        }
                    }
                    "entrance" if anchor.get("street").is_some() => {
                        out.unset.push((index, "street"))
                    }
                    _ => {}
                }
            }
            if params.get("site_surfaces").is_some() {
                out.keys.push(("site_surfaces", Some(json!([]))));
            }
            for key in ["yard_hedge", "yard_hedge_edges", "corner_side"] {
                if params.get(key).is_some() {
                    out.keys.push((key, None));
                }
            }
            out.select = None;
        }
        _ => return Err("Unsupported door edit".into()),
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
